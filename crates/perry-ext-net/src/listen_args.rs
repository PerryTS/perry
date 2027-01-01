//! What `server.listen()` was asked for. The net, TLS and HTTP/2 servers read
//! their arguments here, so that they accept and refuse the same ones.

use super::{payload_events as events, payload_socket as socket, payload_transport as p};
use perry_ffi::{ErrorKind, JsThis, JsValue, RawClosureHeader, TransientRootScope};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

unsafe extern "C" {
    fn js_abort_signal_add_listener(signal: *mut u8, event: f64, listener: f64);
    fn js_abort_signal_is_aborted(signal: *mut u8) -> i32;
    fn js_abort_signal_remove_listener(signal: *mut u8, event: f64, listener: f64);
    fn js_abort_signal_resolve_ptr(value: f64) -> *mut u8;
    fn js_is_truthy(value: f64) -> i32;
    fn js_number_from_value(value: f64) -> f64;
    fn js_object_has_property(object: f64, key: f64) -> f64;
    fn js_queue_next_tick(callback: i64);
    fn js_runtime_describe_received(value: f64) -> f64;
    fn js_util_inspect(value: f64, options: f64) -> f64;
    fn js_value_typeof_tag(value: f64) -> u32;
}
unsafe extern "C-unwind" {
    fn js_native_call_method(
        object: f64,
        name: *const i8,
        name_len: usize,
        args: *const f64,
        args_len: usize,
    ) -> f64;
}

/// Node's backlog default.
const BACKLOG: u32 = 511;

#[derive(Clone)]
pub struct ListenTarget {
    /// A Unix socket or a Windows named pipe, instead of a port.
    pub path: Option<String>,
    pub host: Option<String>,
    pub port: u16,
    /// As given: 0 or `false` ask for the default.
    pub backlog: f64,
    pub exclusive: bool,
    /// Node's flags: 1 for `ipv6Only`, 2 for `reusePort`.
    pub flags: i32,
}

pub fn backlog(value: f64) -> u32 {
    if value > 0.0 { value as u32 } else { BACKLOG }
}

/// The socket file a listener created, for `close()` to remove. By then a
/// relative path can lead elsewhere, and the file can be someone else's.
pub struct SocketFile {
    path: PathBuf,
    identity: (u64, u64, Option<SystemTime>),
}

impl SocketFile {
    /// Taken right after the bind. `None` for a name that is no file.
    pub fn new(path: &str) -> Option<Self> {
        let path = std::path::absolute(path).ok()?;
        let identity = identity(&path)?;
        Some(SocketFile { path, identity })
    }

    pub fn remove(self) {
        if identity(&self.path) == Some(self.identity) {
            let _ = std::fs::remove_file(self.path);
        }
    }
}

/// An inode number is used again, so its creation time is a part of it.
#[cfg(unix)]
fn identity(path: &Path) -> Option<(u64, u64, Option<SystemTime>)> {
    use std::os::unix::fs::MetadataExt;
    let file = std::fs::symlink_metadata(path).ok()?;
    Some((file.dev(), file.ino(), file.created().ok()))
}

#[cfg(not(unix))]
fn identity(_: &Path) -> Option<(u64, u64, Option<SystemTime>)> {
    None
}

/// The callback of `listen()`: its last argument, when that is a function.
pub fn listen_callback(args: &[f64]) -> Option<f64> {
    // SAFETY: the tag of a live value.
    args.last()
        .copied()
        .filter(|&last| unsafe { js_value_typeof_tag(last) } == 5)
}

/// The descriptor of `listen({ fd })` of a `net.Server`, which Node asks for
/// before a port or a path, and the backlog, which the options do not give.
/// It can run JS: `args` must be rooted by the caller.
pub(crate) fn listen_descriptor(args: &[f64]) -> Option<(i32, f64)> {
    let scope = TransientRootScope::enter();
    let args: Vec<_> = args.iter().map(|&arg| scope.root_nanbox(arg)).collect();
    let options = args.first()?;
    if !JsValue::from_bits(options.get().to_bits()).is_pointer()
        // SAFETY: the tag of a live value.
        || unsafe { js_value_typeof_tag(options.get()) } == 5
    {
        return None;
    }
    // SAFETY: a rooted live object.
    let fd = unsafe { crate::get_object_value_field(options.get(), "fd") }?;
    let fd = JsValue::from_bits(fd.to_bits());
    if !fd.is_number() || fd.to_number().is_nan() || fd.to_number() < 0.0 {
        return None;
    }
    let backlog = args.iter().skip(1).take(2).find_map(|arg| {
        // SAFETY: a rooted live value.
        let backlog = unsafe { js_number_from_value(arg.get()) };
        (backlog > 0.0).then_some(backlog)
    });
    Some((fd.to_number() as i32, backlog.unwrap_or(0.0)))
}

/// Throws what Node throws for arguments without a valid port or path. It can
/// run JS: `args` must be rooted by the caller.
pub fn listen_target(args: &[f64]) -> ListenTarget {
    let scope = TransientRootScope::enter();
    let at = |i| scope.root_nanbox(args.get(i).copied().unwrap_or_else(p::undefined));
    let first = at(0);
    let second = at(1);
    let third = at(2);
    // Node accepts the backlog after a path, port or host. Its first nonzero
    // numeric candidate wins, including a numeric string.
    let backlog_arg = || unsafe {
        let n = js_number_from_value(second.get());
        if n > 0.0 {
            n
        } else if args.len() < 3 {
            0.0
        } else {
            let n = js_number_from_value(third.get());
            if n >= 0.0 {
                n
            } else {
                f64::from_bits(JsValue::FALSE.bits())
            }
        }
    };
    let is_function = |value: f64| unsafe { js_value_typeof_tag(value) } == 5;
    let mut target = ListenTarget {
        path: None,
        host: None,
        port: 0,
        backlog: 0.0,
        exclusive: false,
        flags: 0,
    };
    let is_options =
        JsValue::from_bits(first.get().to_bits()).is_pointer() && !is_function(first.get());
    if !is_options {
        target.path = pipe_name(first.get());
        if !is_function(first.get()) {
            target.backlog = backlog_arg();
        }
        if target.path.is_none() {
            // SAFETY: a rooted live value.
            target.host = unsafe { crate::jsvalue_to_owned_string(second.get()) }
                .filter(|host| !host.is_empty());
            if !is_nullish(first.get()) && !is_function(first.get()) {
                target.port = valid_port(first.get());
            }
        }
        return target;
    }
    let field = |name| {
        // SAFETY: a rooted options object.
        scope.root_nanbox(
            unsafe { crate::get_object_value_field(first.get(), name) }
                .unwrap_or_else(p::undefined),
        )
    };
    let has = |name| {
        let key = scope.root_nanbox(events::string(name));
        // SAFETY: rooted live values.
        unsafe { js_object_has_property(first.get(), key.get()) }.to_bits() == JsValue::TRUE.bits()
    };
    let port = field("port");
    if is_nullish(port.get()) && !has("port") {
        target.path = pipe_name(field("path").get());
        if target.path.is_none() {
            refuse_options(first.get());
        }
    } else if !is_nullish(port.get()) {
        target.port = valid_port(port.get());
    }
    // SAFETY: rooted live values.
    unsafe {
        target.host = host_name(field("host").get());
        target.backlog = js_number_from_value(field("backlog").get());
        if target.backlog == 0.0 || target.backlog.is_nan() {
            target.backlog = backlog_arg();
        }
        let is_true = |name| field(name).get().to_bits() == JsValue::TRUE.bits();
        let reuse_port = is_true("reusePort");
        target.flags = i32::from(is_true("ipv6Only")) | (i32::from(reuse_port) << 1);
        target.exclusive = reuse_port || js_is_truthy(field("exclusive").get()) != 0;
    }
    target
}

/// A host that Node ignores and an `http2` server obeys: [`later_host`], or
/// `hostname` in the options. A server that asked for one address must not
/// open on all of them.
pub fn ignored_host(args: &[f64]) -> Option<String> {
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(args.first().copied()?);
    let later = later_host(args);
    if later.is_some() || !JsValue::from_bits(options.get().to_bits()).is_pointer() {
        return later;
    }
    // SAFETY: a rooted object.
    host_name(unsafe { crate::get_object_value_field(options.get(), "hostname") }?)
}

/// The last string after the first argument. One that is a number is a backlog.
pub fn later_host(args: &[f64]) -> Option<String> {
    let scope = TransientRootScope::enter();
    let args: Vec<_> = args.iter().map(|&arg| scope.root_nanbox(arg)).collect();
    args.iter()
        .skip(1)
        .rev()
        .find_map(|arg| pipe_name(arg.get()))
        .filter(|host| !host.is_empty())
}

/// `None` for a falsy host, as in Node.
fn host_name(host: f64) -> Option<String> {
    let scope = TransientRootScope::enter();
    let host = scope.root_nanbox(host);
    // SAFETY: a rooted live value.
    let (truthy, text) = unsafe {
        (
            js_is_truthy(host.get()) != 0,
            crate::jsvalue_to_owned_string(host.get()),
        )
    };
    if truthy && text.is_none() {
        perry_ffi::throw_with_code(
            &format!(
                "The \"hostname\" argument must be of type string. Received {}",
                received(host.get())
            ),
            "ERR_INVALID_ARG_TYPE",
            ErrorKind::TypeError,
        );
    }
    text.filter(|_| truthy)
}

fn is_nullish(value: f64) -> bool {
    let value = JsValue::from_bits(value.to_bits());
    value.is_undefined() || value.is_null()
}

/// Node's `isPipeName`: a string that is not a number from 0 up.
fn pipe_name(value: f64) -> Option<String> {
    // SAFETY: a live value rooted by the caller.
    unsafe {
        crate::jsvalue_to_owned_string(value).filter(|_| {
            let number = js_number_from_value(value);
            number < 0.0 || number.is_nan()
        })
    }
}

/// Node's `validatePort`.
fn valid_port(value: f64) -> u16 {
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    // SAFETY: a rooted live value.
    let text = unsafe { crate::jsvalue_to_owned_string(value.get()) };
    let is_number = JsValue::from_bits(value.get().to_bits()).is_number();
    if (is_number || text.is_some()) && text.is_none_or(|text| !text.trim().is_empty()) {
        // SAFETY: a rooted number or string.
        let port = unsafe { js_number_from_value(value.get()) };
        if port.fract() == 0.0 && (0.0..65536.0).contains(&port) {
            return port as u16;
        }
    }
    perry_ffi::throw_with_code(
        &format!(
            "options.port should be >= 0 and < 65536. Received {}.",
            received(value.get())
        ),
        "ERR_SOCKET_BAD_PORT",
        ErrorKind::RangeError,
    )
}

fn refuse_options(options: f64) -> ! {
    // SAFETY: a live value; both results are read before anything allocates.
    let shown = unsafe { crate::jsvalue_to_owned_string(js_util_inspect(options, p::undefined())) };
    perry_ffi::throw_with_code(
        &format!(
            "The argument 'options' must have the property \"port\" or \"path\". Received {}",
            shown.unwrap_or_default()
        ),
        "ERR_INVALID_ARG_VALUE",
        ErrorKind::TypeError,
    )
}

fn received(value: f64) -> String {
    // SAFETY: a live value; the string is read before anything allocates.
    unsafe { crate::jsvalue_to_owned_string(js_runtime_describe_received(value)) }
        .unwrap_or_default()
}

pub fn refuse_second_listen() -> ! {
    perry_ffi::throw_with_code(
        "Listen method has been called more than once without closing.",
        "ERR_SERVER_ALREADY_LISTEN",
        ErrorKind::Error,
    )
}

/// `listen({ signal })`: an abort closes `server`, which can be a handle. This
/// reads the last option: a getter of them can have opened the server, which
/// then keeps that listener.
pub fn close_on_abort(server: f64, args: &[f64]) {
    let scope = TransientRootScope::enter();
    let server = scope.root_nanbox(server);
    let options = args
        .first()
        .copied()
        .filter(|&options| JsValue::from_bits(options.to_bits()).is_pointer())
        .filter(|&options| !socket::is_callback(options));
    // SAFETY: the caller's live options object.
    let signal =
        options.and_then(|options| unsafe { crate::get_object_value_field(options, "signal") });
    let signal = scope.root_nanbox(signal.unwrap_or_else(p::undefined));
    if JsValue::from_bits(signal.get().to_bits()).is_undefined() {
        return;
    }
    let resolve = || {
        // SAFETY: a rooted live value; null when it is no AbortSignal.
        unsafe { js_abort_signal_resolve_ptr(signal.get()) }
    };
    if resolve().is_null() {
        perry_ffi::throw_with_code(
            &format!(
                "The \"options.signal\" property must be an instance of AbortSignal. Received {}",
                received(signal.get())
            ),
            "ERR_INVALID_ARG_TYPE",
            ErrorKind::TypeError,
        );
    }
    let closure = |info, captures: &[f64]| {
        let captures: Vec<_> = captures.iter().map(|&v| scope.root_nanbox(v)).collect();
        let closure = perry_ffi::alloc_closure(info, captures.len() as u32);
        for (i, value) in captures.iter().enumerate() {
            // SAFETY: one slot per capture was allocated, and nothing here allocates.
            unsafe { perry_ffi::set_closure_capture_f64(closure, i as u32, value.get()) };
        }
        scope.root_addr(closure as i64)
    };
    let close = closure(
        perry_ffi::js_function_info!(aborted, 0; with_flags(perry_ffi::FN_BUILTIN)),
        &[server.get()],
    );
    // SAFETY: `signal` and the closures are rooted, and the signal's address is
    // resolved again after each allocation.
    unsafe {
        if js_abort_signal_is_aborted(resolve()) != 0 {
            js_queue_next_tick(close.get());
            return;
        }
        let event = scope.root_nanbox(events::string("abort"));
        js_abort_signal_add_listener(resolve(), event.get(), p::boxed_addr(close.get()));
    }
    let forget = closure(
        perry_ffi::js_function_info!(closed, 0; with_flags(perry_ffi::FN_BUILTIN)),
        &[signal.get(), p::boxed_addr(close.get())],
    );
    let event = scope.root_nanbox(events::string("close"));
    call(
        server.get(),
        "once",
        &[event.get(), p::boxed_addr(forget.get())],
    );
}

fn call(server: f64, method: &str, args: &[f64]) {
    // SAFETY: live values; the call roots its receiver and arguments.
    unsafe {
        js_native_call_method(
            server,
            method.as_ptr().cast(),
            method.len(),
            args.as_ptr(),
            args.len(),
        );
    }
}

unsafe extern "C" fn aborted(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    // SAFETY: `close_on_abort` captured the server.
    call(
        unsafe { perry_ffi::closure_capture_f64(closure, 0) },
        "close",
        &[],
    );
    p::undefined()
}

unsafe extern "C" fn closed(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    // SAFETY: `close_on_abort` captured the signal and its listener.
    unsafe {
        let signal = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let listener = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        let event = scope.root_nanbox(events::string("abort"));
        js_abort_signal_remove_listener(
            js_abort_signal_resolve_ptr(signal.get()),
            event.get(),
            listener.get(),
        );
    }
    p::undefined()
}
