//! `respondWithFD()` and `respondWithFile()`, by the steps of Node's `doSendFD`
//! and `doSendFileFD`: open and stat the file, ask the program's `statCheck`,
//! then send the head and leave the body to the transport.

use perry_ffi::file::{FileReader, handle_fd, open_on_pool};
use perry_ffi::{
    ErrorKind, JsThis, JsValue, RawClosureHeader, TransientRootScope, TransientRootedNanbox,
};
use perry_ffi::{call_value, catch_throw, closure_capture_f64, throw_with_code};
use perry_ffi::{runtime_call, runtime_get, runtime_set, set_closure_capture_f64};

use super::controls::{is_nullish, numeric_value};
use super::headers::{self, ResponseHead};
use super::server_stream::{self, stream_error, transition, truthy};
use super::*;
use crate::server::types::PTR_MASK;

unsafe extern "C" {
    fn js_fs_fstat_callback(fd: f64, callback: f64, unused: f64) -> f64;
    fn js_fs_close_sync(fd: f64) -> i32;
    fn js_util_inspect(value: f64, options: f64) -> f64;
}

/// What the answer needs once the file is open: the captures of the callbacks.
struct Answer {
    stream: TransientRootedNanbox,
    headers: TransientRootedNanbox,
    offset: TransientRootedNanbox,
    length: TransientRootedNanbox,
    stat_check: TransientRootedNanbox,
    on_error: TransientRootedNanbox,
    trailers: TransientRootedNanbox,
    fd: TransientRootedNanbox,
    /// The descriptor was opened here.
    owns: TransientRootedNanbox,
}

const CAPTURES: usize = 9;

impl Answer {
    /// The captures of a callback; [`captured`] reads them in the same order.
    fn values(&self) -> [&TransientRootedNanbox; CAPTURES] {
        [
            &self.stream,
            &self.headers,
            &self.offset,
            &self.length,
            &self.stat_check,
            &self.on_error,
            &self.trailers,
            &self.fd,
            &self.owns,
        ]
    }
}

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

pub(super) fn respond(handle: i64, response: i64, from_path: bool, args: &[f64]) {
    server_stream::check_unanswered(handle, response);
    let scope = TransientRootScope::enter();
    let arg = |index| scope.root_nanbox(args.get(index).copied().unwrap_or(UNDEFINED));
    let (source, given, options) = (arg(0), arg(1), arg(2));
    let is_given = options.get().to_bits() != TAG_UNDEFINED;
    if is_given && !server_stream::is_plain_object(options.get()) {
        server_stream::throw_invalid_type("options", "of type object", options.get());
    }
    let option = |name: &'static [u8]| {
        scope.root_nanbox(match is_given {
            true => unsafe { runtime_get(options.get(), name) },
            false => UNDEFINED,
        })
    };
    let [offset, length, check] = [&b"offset"[..], b"length", b"statCheck"].map(option);
    let [on_error, trailers] = [&b"onError"[..], b"waitForTrailers"].map(option);
    for (name, value, needs_function) in [
        ("offset", &offset, false),
        ("length", &length, false),
        ("statCheck", &check, true),
    ] {
        let value = value.get();
        let fits = match needs_function {
            true => closure_arg(Some(value)) != 0,
            false => numeric_value(value).is_some(),
        };
        if value.to_bits() != TAG_UNDEFINED && !fits {
            throw_invalid_option(name, value);
        }
    }
    let fd = match numeric_value(source.get()) {
        _ if from_path => UNDEFINED,
        Some(fd) => fd,
        None => handle_fd(source.get()).unwrap_or_else(|| {
            let expected = "of type number or an instance of FileHandle";
            server_stream::throw_invalid_type("fd", expected, source.get())
        }),
    };
    server_stream::restart_timer(response);
    if given.get().to_bits() != TAG_UNDEFINED && !server_stream::is_plain_object(given.get()) {
        let expected = "an instance of Object or Array";
        server_stream::throw_invalid_type("headers", expected, given.get());
    }
    let head = headers::prepare_head(&scope, given.get());
    if matches!(head.status, 204 | 205 | 304) || server_stream::is_head_request(handle) {
        throw_with_code(
            &format!(
                "Responses with {} status must not have a payload",
                head.status
            ),
            "ERR_HTTP2_PAYLOAD_FORBIDDEN",
            ErrorKind::Error,
        );
    }
    if !from_path && check.get().to_bits() == TAG_UNDEFINED {
        let head = catch_throw(|| head.validated());
        let range = Range::new(offset.get(), length.get());
        return send(handle, response, head, truthy(trailers.get()), fd, range);
    }
    let answer = Answer {
        stream: scope.root_nanbox(handle_to_pointer_f64(handle)),
        headers: scope.root_nanbox(head.sent.into_object()),
        offset,
        length,
        stat_check: check,
        on_error,
        trailers,
        fd: scope.root_nanbox(fd),
        owns: scope.root_nanbox(bool_value(from_path)),
    };
    if from_path {
        let turn = perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(opened, 2; with_flags(perry_ffi::FN_BUILTIN)),
            CAPTURES as u32,
        );
        let turn = scope.root_nanbox(capture(turn, &answer));
        open_on_pool(source.get(), turn.get());
    } else {
        stat(&answer);
    }
}

fn throw_invalid_option(name: &str, value: f64) -> ! {
    let value = unsafe { js_util_inspect(value, UNDEFINED) };
    let value = crate::extract_string_value(value).unwrap_or_default();
    throw_with_code(
        &format!("The property 'options.{name}' is invalid. Received {value}"),
        "ERR_INVALID_ARG_VALUE",
        ErrorKind::TypeError,
    )
}

/// `closure` with the values of `answer`. Nothing collects in here.
fn capture(closure: *mut RawClosureHeader, answer: &Answer) -> f64 {
    for (index, value) in answer.values().into_iter().enumerate() {
        unsafe { set_closure_capture_f64(closure, index as u32, value.get()) };
    }
    f64::from_bits(JsValue::from_object_ptr(closure as *mut u8).bits())
}

fn captured(scope: &TransientRootScope, closure: *const RawClosureHeader) -> Answer {
    let [
        stream,
        headers,
        offset,
        length,
        stat_check,
        on_error,
        trailers,
        fd,
        owns,
    ]: [_; CAPTURES] = std::array::from_fn(|index| {
        scope.root_nanbox(unsafe { closure_capture_f64(closure, index as u32) })
    });
    Answer {
        stream,
        headers,
        offset,
        length,
        stat_check,
        on_error,
        trailers,
        fd,
        owns,
    }
}

fn stream_of(answer: &Answer) -> i64 {
    (answer.stream.get().to_bits() & PTR_MASK) as i64
}

fn stat(answer: &Answer) {
    let turn = perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(statted, 2; with_flags(perry_ffi::FN_BUILTIN)),
        CAPTURES as u32,
    );
    let scope = TransientRootScope::enter();
    let turn = scope.root_nanbox(capture(turn, answer));
    unsafe { js_fs_fstat_callback(answer.fd.get(), turn.get(), UNDEFINED) };
}

unsafe extern "C" fn opened(
    closure: *const RawClosureHeader,
    _: JsThis,
    error: f64,
    fd: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let error = scope.root_nanbox(error);
    let mut answer = captured(&scope, closure);
    if !is_nullish(error.get()) {
        refuse(&answer, error.get());
    } else if server_stream::is_closed(stream_of(&answer)) {
        close(fd);
    } else {
        answer.fd = scope.root_nanbox(fd);
        stat(&answer);
    }
    UNDEFINED
}

unsafe extern "C" fn statted(
    closure: *const RawClosureHeader,
    _: JsThis,
    error: f64,
    stat: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let error = scope.root_nanbox(error);
    let stat = scope.root_nanbox(stat);
    let answer = captured(&scope, closure);
    // Code of the program runs here, also behind the names of `Stats`.
    let told = catch_throw(|| match is_nullish(error.get()) {
        true => check_and_send(&scope, &answer, stat.get()),
        false => refuse(&answer, error.get()),
    });
    let thrown = told.err().map(|error| scope.root_nanbox(error));
    // The transport reads a duplicate.
    if truthy(answer.owns.get()) {
        close(answer.fd.get());
    }
    if let Some(error) = thrown {
        perry_ext_net::native_transport::uncaught(error.get());
    }
    UNDEFINED
}

/// A program that guessed the number may have closed it.
fn close(fd: f64) {
    let _ = catch_throw(|| unsafe { js_fs_close_sync(fd) });
}

/// The file cannot be sent: the program's `onError` answers, or nothing does.
fn refuse(answer: &Answer, error: f64) {
    let on_error = answer.on_error.get();
    if !truthy(on_error) || !truthy(answer.owns.get()) {
        return server_stream::destroy(stream_of(answer), Some(error), None);
    }
    let told = catch_throw(|| unsafe { call_value(on_error, JsThis::UNDEFINED, &[error]) });
    if let Err(error) = told {
        perry_ext_net::native_transport::uncaught(error);
    }
}

/// The bytes to send, by Node's numbers: a negative offset reads where the file
/// stands, and a negative length to its end.
struct Range {
    offset: f64,
    length: f64,
}

impl Range {
    fn new(offset: f64, length: f64) -> Self {
        Self {
            offset: numeric_value(offset).unwrap_or(0.0).trunc(),
            length: numeric_value(length).unwrap_or(-1.0).trunc(),
        }
    }
}

fn check_and_send(scope: &TransientRootScope, answer: &Answer, stat: f64) {
    let handle = stream_of(answer);
    let stat = scope.root_nanbox(stat);
    let owns = truthy(answer.owns.get());
    let is = |method: &'static [u8]| truthy(unsafe { runtime_call(stat.get(), method, &[]) });
    let is_file = is(b"isFile");
    let mut range = Range::new(answer.offset.get(), answer.length.get());
    if owns && !is_file {
        let is_directory = is(b"isDirectory");
        let is_part = [&answer.offset, &answer.length].map(|value| value.get().to_bits());
        if is_directory || is_part != [TAG_UNDEFINED; 2] {
            let (message, code) = match is_directory {
                true => ("Directories cannot be sent", "ERR_HTTP2_SEND_FILE"),
                false => (
                    "Offset or length can only be specified for regular files",
                    "ERR_HTTP2_SEND_FILE_NOSEEK",
                ),
            };
            return refuse(answer, stream_error(message, code));
        }
        range.offset = -1.0;
    }
    if server_stream::is_closed(handle) {
        let error = stream_error("The stream has been destroyed", "ERR_HTTP2_INVALID_STREAM");
        return server_stream::destroy(handle, Some(error), None);
    }
    if answer.stat_check.get().to_bits() != TAG_UNDEFINED {
        let part = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        unsafe {
            runtime_set(part.get(), b"offset", range.offset);
            runtime_set(part.get(), b"length", range.length);
        }
        let args = [stat.get(), answer.headers.get(), part.get()];
        let args = &args[..if owns { 2 } else { 3 }];
        let this = JsThis::from_f64(answer.stream.get());
        let goes = catch_throw(|| unsafe { call_value(answer.stat_check.get(), this, args) });
        match goes {
            Err(error) => return perry_ext_net::native_transport::uncaught(error),
            Ok(goes) if goes.to_bits() == JsValue::FALSE.bits() => return,
            Ok(_) => {}
        }
        if !owns {
            let [offset, length] = [&b"offset"[..], b"length"]
                .map(|name| scope.root_nanbox(unsafe { runtime_get(part.get(), name) }));
            range = Range::new(offset.get(), length.get());
        }
    }
    // The program's check may have answered, or closed the stream.
    if server_stream::head_is_sent(handle) || server_stream::is_closed(handle) {
        return;
    }
    if owns && is_file {
        let size = unsafe { runtime_get(stat.get(), b"size") };
        let rest = numeric_value(size).unwrap_or(0.0) - range.offset;
        range.length = match range.length < 0.0 {
            true => rest,
            false => rest.min(range.length),
        };
        unsafe { runtime_set(answer.headers.get(), b"content-length", range.length) };
    }
    let head = catch_throw(|| headers::prepare_head(scope, answer.headers.get()).validated());
    let trailers = truthy(answer.trailers.get());
    let response = server_stream::writer(handle);
    send(handle, response, head, trailers, answer.fd.get(), range);
}

/// The head goes out, and the writable side ends as if there were no body.
fn send(
    handle: i64,
    response: i64,
    head: Result<ResponseHead, f64>,
    trailers: bool,
    fd: f64,
    range: Range,
) {
    let head = match head {
        Ok(head) => head,
        Err(error) => return server_stream::destroy(handle, Some(error), None),
    };
    let bodyless = crate::server::turnloop_h2::stream::body_forbidden(head.status, false);
    server_stream::take_head(handle, response, head);
    if bodyless {
        return server_stream::end_with_head(handle, response);
    }
    let source = FileReader::new(fd);
    server_stream::send_head(handle, response, trailers);
    transition(handle, |state| state.sending = true);
    server_stream::end_request(handle);
    if let Some((target, id)) = turnloop_target_of_stream(handle) {
        let from = |number: f64| (number >= 0.0).then_some(number as u64);
        crate::server::turnloop_h2::file_body::send_file(
            target,
            id,
            source,
            from(range.offset),
            from(range.length),
        );
    }
}
