//! RSTREAM R5: the members of `ReadableStream.prototype`,
//! `ReadableStreamDefaultController.prototype` and
//! `ReadableStreamDefaultReader.prototype`, the byte-stream families
//! (`ReadableByteStreamController`, `ReadableStreamBYOBReader`,
//! `ReadableStreamBYOBRequest`), the writable families (`WritableStream`,
//! `WritableStreamDefaultWriter`, `WritableStreamDefaultController`) and the
//! transform families (`TransformStream`, `TransformStreamDefaultController`)
//! are real functions. Each probes
//! `this` through the stream registry: the right kind runs the stream
//! operation, any other receiver gets Node's error (operations that return a
//! promise reject, the rest throw). The three families are the runtime's
//! `external` families: the runtime births each prototype on first
//! observation and calls [`install`], the provider hook this module registers.

use super::*;
use perry_runtime::object::BuiltinConstructorIdentity as Family;

const READABLE_STREAM: u8 = Family::ReadableStream as u8;
const DEFAULT_CONTROLLER: u8 = Family::ReadableStreamDefaultController as u8;
const DEFAULT_READER: u8 = Family::ReadableStreamDefaultReader as u8;
const BYTE_CONTROLLER: u8 = Family::ReadableByteStreamController as u8;
const BYOB_READER: u8 = Family::ReadableStreamBYOBReader as u8;
const BYOB_REQUEST: u8 = Family::ReadableStreamBYOBRequest as u8;
const WRITABLE_STREAM: u8 = Family::WritableStream as u8;
const WRITABLE_CONTROLLER: u8 = Family::WritableStreamDefaultController as u8;
const WRITER: u8 = Family::WritableStreamDefaultWriter as u8;
const TRANSFORM_STREAM: u8 = Family::TransformStream as u8;
const TRANSFORM_CONTROLLER: u8 = Family::TransformStreamDefaultController as u8;

// The runtime's generic define primitives, through the stable C ABI: this
// archive carries its own copy of the runtime's Rust items, so a direct call
// would set that copy's hook and allocate in that copy (see `streams.rs`).
#[allow(improper_ctypes)]
unsafe extern "C" {
    fn js_runtime_provide_external_families(
        birth: extern "C" fn(u8, *mut ObjectHeader),
        construct: extern "C" fn(u8, f64, f64) -> f64,
    );
    fn js_builtin_define_method(
        target: *mut ObjectHeader,
        name_ptr: *const u8,
        name_len: usize,
        info: *const JsFunctionInfo,
        arity: u32,
        attr_bits: u8,
    ) -> f64;
    fn js_builtin_define_getter(
        target: *mut ObjectHeader,
        name_ptr: *const u8,
        name_len: usize,
        info: *const JsFunctionInfo,
        enumerable: bool,
    );
    fn js_builtin_define_symbol_method(
        target: *mut ObjectHeader,
        symbol_ptr: *const u8,
        symbol_len: usize,
        value: f64,
    );
    fn js_builtin_prototype_method_value(
        builtin_ptr: *const u8,
        builtin_len: usize,
        method_ptr: *const u8,
        method_len: usize,
    ) -> f64;
}

mod protos {
    use super::*;
    /// `{ writable, enumerable, configurable }`: WebIDL operations and
    /// `ReadableStream.from` are enumerable.
    const OPERATION: u8 = 0x07;
    /// A prototype method; returns the installed function.
    pub(super) fn method(
        target: *mut ObjectHeader,
        name: &str,
        info: *const JsFunctionInfo,
        arity: u32,
    ) -> f64 {
        unsafe {
            js_builtin_define_method(target, name.as_ptr(), name.len(), info, arity, OPERATION)
        }
    }
    /// A prototype getter: `{ get, enumerable, configurable }`.
    pub(super) fn getter(proto: *mut ObjectHeader, name: &str, info: *const JsFunctionInfo) {
        unsafe { js_builtin_define_getter(proto, name.as_ptr(), name.len(), info, true) }
    }
    /// `[Symbol.asyncIterator]`: the same function object as `value`.
    pub(super) fn async_iterator(proto: *mut ObjectHeader, value: f64) {
        let symbol = "asyncIterator";
        unsafe { js_builtin_define_symbol_method(proto, symbol.as_ptr(), symbol.len(), value) }
    }
    /// The constructor of a family prototype being born.
    pub(super) fn constructor(proto: *mut ObjectHeader) -> *mut ObjectHeader {
        let key = js_string_from_bytes(b"constructor".as_ptr(), 11);
        let ctor = js_object_get_field_by_name(proto, key);
        perry_runtime::value::js_nanbox_get_pointer(f64::from_bits(ctor.bits()))
            as *mut ObjectHeader
    }
    /// `name` read off `family`'s prototype (births it), when it holds one.
    pub(super) fn family_member(family: u8, name: &str) -> Option<f64> {
        let interface = match family {
            READABLE_STREAM => "ReadableStream",
            DEFAULT_CONTROLLER => "ReadableStreamDefaultController",
            DEFAULT_READER => "ReadableStreamDefaultReader",
            BYTE_CONTROLLER => "ReadableByteStreamController",
            BYOB_READER => "ReadableStreamBYOBReader",
            BYOB_REQUEST => "ReadableStreamBYOBRequest",
            WRITABLE_STREAM => "WritableStream",
            WRITABLE_CONTROLLER => "WritableStreamDefaultController",
            WRITER => "WritableStreamDefaultWriter",
            TRANSFORM_STREAM => "TransformStream",
            TRANSFORM_CONTROLLER => "TransformStreamDefaultController",
            _ => return None,
        };
        let value = unsafe {
            js_builtin_prototype_method_value(
                interface.as_ptr(),
                interface.len(),
                name.as_ptr(),
                name.len(),
            )
        };
        (value.to_bits() != TAG_UNDEFINED).then_some(value)
    }
}

const KIND_READABLE: u8 = 1;
const KIND_WRITABLE: u8 = 2;
const KIND_READER: u8 = 3;
const KIND_WRITER: u8 = 4;
const KIND_TRANSFORM: u8 = 5;
const KIND_DEFAULT_CONTROLLER: u8 = 6;
const KIND_TRANSFORM_CONTROLLER: u8 = 7;
const KIND_BYTE_CONTROLLER: u8 = 8;
const KIND_BYOB_READER: u8 = 9;
const KIND_BYOB_REQUEST: u8 = 10;
const KIND_WRITABLE_CONTROLLER: u8 = 11;

fn kind_of(this: f64) -> u8 {
    js_stream_handle_kind(stream_id(this))
}

/// The stream handle a receiver stands for: itself, or the one a subclass
/// instance (`class W extends WritableStreamDefaultWriter`) holds.
unsafe fn handle_of(this: JsThis) -> f64 {
    super::subclass::js_stream_unwrap_handle(this.as_f64())
}

/// `this` when it is a stream handle of `kind`, else Node's `ERR_INVALID_THIS`.
unsafe fn receiver(this: JsThis, kind: u8, interface: &str) -> f64 {
    let this = handle_of(this);
    if kind_of(this) != kind {
        throw_type_error_with_code(
            &format!("Value of \"this\" must be of type {interface}"),
            "ERR_INVALID_THIS",
        );
    }
    this
}

/// A promise operation's receiver check: a rejected promise on a wrong `this`.
unsafe fn promise_op(this: JsThis, kind: u8, interface: &str, op: impl FnOnce(f64) -> f64) -> f64 {
    let this = handle_of(this);
    if kind_of(this) == kind {
        return op(this);
    }
    box_promise(rejected_type_error_with_code(
        &format!("Value of \"this\" must be of type {interface}"),
        "ERR_INVALID_THIS",
    ))
}

unsafe fn call(this: f64, method: &str, args: &[f64]) -> f64 {
    dispatch_stream_method(this, method, args).unwrap_or(f64::from_bits(TAG_UNDEFINED))
}

/// The controller's receiver check: Node throws a plain TypeError there.
unsafe fn controller(this: JsThis) -> f64 {
    let this = handle_of(this);
    if kind_of(this) != KIND_DEFAULT_CONTROLLER {
        throw_type_error("Value of \"this\" must be of type ReadableStreamDefaultController");
    }
    this
}

const RS: &str = "ReadableStream";
const RSDR: &str = "ReadableStreamDefaultReader";

extern "C" fn rs_locked(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_readable_stream_locked(receiver(this, KIND_READABLE, RS)) }
}
pub(super) extern "C" fn rs_cancel(_: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    unsafe { promise_op(this, KIND_READABLE, RS, |s| call(s, "cancel", &[reason])) }
}
extern "C" fn rs_get_reader(_: *const ClosureHeader, this: JsThis, options: f64) -> f64 {
    unsafe { call(receiver(this, KIND_READABLE, RS), "getReader", &[options]) }
}
extern "C" fn rs_pipe_through(
    _: *const ClosureHeader,
    this: JsThis,
    pair: f64,
    options: f64,
) -> f64 {
    unsafe {
        call(
            receiver(this, KIND_READABLE, RS),
            "pipeThrough",
            &[pair, options],
        )
    }
}
extern "C" fn rs_pipe_to(_: *const ClosureHeader, this: JsThis, dest: f64, options: f64) -> f64 {
    unsafe {
        promise_op(this, KIND_READABLE, RS, |s| {
            call(s, "pipeTo", &[dest, options])
        })
    }
}
extern "C" fn rs_tee(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { call(receiver(this, KIND_READABLE, RS), "tee", &[]) }
}
extern "C" fn rs_values(_: *const ClosureHeader, this: JsThis, options: f64) -> f64 {
    unsafe { call(receiver(this, KIND_READABLE, RS), "values", &[options]) }
}

extern "C" fn ctl_desired_size(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_readable_stream_controller_desired_size(controller(this)) }
}
extern "C" fn ctl_close(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { call(controller(this), "close", &[]) }
}
extern "C" fn ctl_enqueue(_: *const ClosureHeader, this: JsThis, chunk: f64) -> f64 {
    unsafe { call(controller(this), "enqueue", &[chunk]) }
}
extern "C" fn ctl_error(_: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    unsafe { call(controller(this), "error", &[reason]) }
}

extern "C" fn reader_closed(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        promise_op(this, KIND_READER, RSDR, |r| {
            box_promise(js_reader_closed(r))
        })
    }
}
extern "C" fn reader_cancel(_: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    unsafe { promise_op(this, KIND_READER, RSDR, |r| call(r, "cancel", &[reason])) }
}
extern "C" fn reader_read(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { promise_op(this, KIND_READER, RSDR, |r| call(r, "read", &[])) }
}
extern "C" fn reader_release_lock(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { call(receiver(this, KIND_READER, RSDR), "releaseLock", &[]) }
}

const RBSC: &str = "ReadableByteStreamController";
const RSBYOBR: &str = "ReadableStreamBYOBReader";
const RSBYOBREQ: &str = "ReadableStreamBYOBRequest";

extern "C" fn bctl_byob_request(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        super::byob::js_readable_stream_controller_byob_request(receiver(
            this,
            KIND_BYTE_CONTROLLER,
            RBSC,
        ))
    }
}
extern "C" fn bctl_desired_size(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        js_readable_stream_controller_desired_size(receiver(this, KIND_BYTE_CONTROLLER, RBSC))
    }
}
extern "C" fn bctl_close(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { call(receiver(this, KIND_BYTE_CONTROLLER, RBSC), "close", &[]) }
}
extern "C" fn bctl_enqueue(_: *const ClosureHeader, this: JsThis, chunk: f64) -> f64 {
    unsafe {
        call(
            receiver(this, KIND_BYTE_CONTROLLER, RBSC),
            "enqueue",
            &[chunk],
        )
    }
}
extern "C" fn bctl_error(_: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    unsafe {
        call(
            receiver(this, KIND_BYTE_CONTROLLER, RBSC),
            "error",
            &[reason],
        )
    }
}

extern "C" fn byob_closed(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        promise_op(this, KIND_BYOB_READER, RSBYOBR, |r| {
            box_promise(js_reader_closed(r))
        })
    }
}
extern "C" fn byob_cancel(_: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    unsafe {
        promise_op(this, KIND_BYOB_READER, RSBYOBR, |r| {
            call(r, "cancel", &[reason])
        })
    }
}
extern "C" fn byob_read(_: *const ClosureHeader, this: JsThis, view: f64) -> f64 {
    unsafe {
        promise_op(this, KIND_BYOB_READER, RSBYOBR, |r| {
            call(r, "read", &[view])
        })
    }
}
extern "C" fn byob_release_lock(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        call(
            receiver(this, KIND_BYOB_READER, RSBYOBR),
            "releaseLock",
            &[],
        )
    }
}

/// The byte stream a BYOB request receiver belongs to.
unsafe fn request_stream(this: JsThis) -> usize {
    state::byob_request_stream(receiver(this, KIND_BYOB_REQUEST, RSBYOBREQ))
}
extern "C" fn req_view(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { super::byob::byob_request_view(receiver(this, KIND_BYOB_REQUEST, RSBYOBREQ)) }
}
extern "C" fn req_respond(_: *const ClosureHeader, this: JsThis, bytes_written: f64) -> f64 {
    unsafe {
        let request = receiver(this, KIND_BYOB_REQUEST, RSBYOBREQ);
        super::byob::byob_request_respond(request, bytes_written)
    }
}
extern "C" fn req_respond_with_new_view(_: *const ClosureHeader, this: JsThis, view: f64) -> f64 {
    unsafe { super::byob::byob_request_respond_with_new_view(request_stream(this), view) }
}

const WS: &str = "WritableStream";
const WSDW: &str = "WritableStreamDefaultWriter";
const WSDC: &str = "WritableStreamDefaultController";
const TS: &str = "TransformStream";
const TSDC: &str = "TransformStreamDefaultController";

extern "C" fn ws_locked(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { super::writable::js_writable_stream_locked(receiver(this, KIND_WRITABLE, WS)) }
}
extern "C" fn ws_abort(_: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    unsafe {
        promise_op(this, KIND_WRITABLE, WS, |s| {
            box_promise(super::writable::js_writable_stream_abort(s, reason))
        })
    }
}
extern "C" fn ws_close(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        promise_op(this, KIND_WRITABLE, WS, |s| {
            box_promise(super::writable::js_writable_stream_close(s))
        })
    }
}
extern "C" fn ws_get_writer(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { super::writable::js_writable_stream_get_writer(receiver(this, KIND_WRITABLE, WS)) }
}

extern "C" fn writer_closed(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        promise_op(this, KIND_WRITER, WSDW, |w| {
            box_promise(super::writable::js_writer_closed(w))
        })
    }
}
extern "C" fn writer_desired_size(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { super::writable::js_writer_desired_size(receiver(this, KIND_WRITER, WSDW)) }
}
extern "C" fn writer_ready(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        promise_op(this, KIND_WRITER, WSDW, |w| {
            box_promise(super::writable::js_writer_ready(w))
        })
    }
}
extern "C" fn writer_abort(_: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    unsafe {
        promise_op(this, KIND_WRITER, WSDW, |w| {
            box_promise(super::writable::js_writer_abort(w, reason))
        })
    }
}
extern "C" fn writer_close(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        promise_op(this, KIND_WRITER, WSDW, |w| {
            box_promise(super::writable::js_writer_close(w))
        })
    }
}
extern "C" fn writer_release_lock(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { super::writable::js_writer_release_lock(receiver(this, KIND_WRITER, WSDW)) }
}
extern "C" fn writer_write(_: *const ClosureHeader, this: JsThis, chunk: f64) -> f64 {
    unsafe {
        promise_op(this, KIND_WRITER, WSDW, |w| {
            box_promise(super::writable::js_writer_write(w, chunk))
        })
    }
}

/// The writable stream a WritableStreamDefaultController receiver controls.
unsafe fn writable_controlled(this: JsThis) -> usize {
    state::writable_controller_stream(receiver(this, KIND_WRITABLE_CONTROLLER, WSDC))
}
extern "C" fn wctl_signal(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { super::writable::writable_controller_signal(writable_controlled(this)) }
}
extern "C" fn wctl_error(_: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    unsafe { super::writable::writable_controller_error(writable_controlled(this), reason) }
}

extern "C" fn ts_readable(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_transform_stream_readable(receiver(this, KIND_TRANSFORM, TS)) }
}
extern "C" fn ts_writable(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_transform_stream_writable(receiver(this, KIND_TRANSFORM, TS)) }
}

extern "C" fn tctl_desired_size(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        js_readable_stream_controller_desired_size(receiver(this, KIND_TRANSFORM_CONTROLLER, TSDC))
    }
}
extern "C" fn tctl_enqueue(_: *const ClosureHeader, this: JsThis, chunk: f64) -> f64 {
    unsafe {
        call(
            receiver(this, KIND_TRANSFORM_CONTROLLER, TSDC),
            "enqueue",
            &[chunk],
        )
    }
}
extern "C" fn tctl_error(_: *const ClosureHeader, this: JsThis, reason: f64) -> f64 {
    unsafe {
        call(
            receiver(this, KIND_TRANSFORM_CONTROLLER, TSDC),
            "error",
            &[reason],
        )
    }
}
extern "C" fn tctl_terminate(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe {
        call(
            receiver(this, KIND_TRANSFORM_CONTROLLER, TSDC),
            "terminate",
            &[],
        )
    }
}

/// The runtime's lazy birth of one family prototype, in Node's key order.
extern "C" fn install(family: u8, proto: *mut ObjectHeader) {
    match family {
        READABLE_STREAM => {
            protos::getter(proto, "locked", perry_runtime::fn_info!(#[realm("ReadableStream.prototype.locked.<get>", effects = { returns(prim(bool)) })] export crate::streams::prototypes::rs_locked, 0; with_name("get locked"), with_declared(0)));
            protos::method(proto, "cancel", perry_runtime::fn_info!(#[realm("ReadableStream.prototype.cancel", effects = { stores(arg(0) -> islot(this, cancelReason)); returns(promise(prim(undefined), reject = islot(this, storedError) | islot(this, cancelError) | fresh(TypeError.prototype))) })] export crate::streams::prototypes::rs_cancel, 1; with_declared(1)), 0);
            protos::method(proto, "getReader", perry_runtime::fn_info!(#[realm("ReadableStream.prototype.getReader", effects = { reads(field(arg(0), mode)); coerce(field(arg(0), mode), ToPrimitive); returns(fresh(ReadableStreamDefaultReader.prototype, slots = {stream: this}) | fresh(ReadableStreamBYOBReader.prototype, slots = {stream: this})) })] export crate::streams::prototypes::rs_get_reader, 1; with_declared(1)), 0);
            protos::method(proto, "pipeThrough", perry_runtime::fn_info!(#[realm("ReadableStream.prototype.pipeThrough")] export crate::streams::prototypes::rs_pipe_through, 2; with_declared(2)), 1);
            protos::method(proto, "pipeTo", perry_runtime::fn_info!(#[realm("ReadableStream.prototype.pipeTo")] export crate::streams::prototypes::rs_pipe_to, 2; with_declared(2)), 1);
            protos::method(proto, "tee", perry_runtime::fn_info!(#[realm("ReadableStream.prototype.tee")] export crate::streams::prototypes::rs_tee, 0; with_declared(0)), 0);
            let values = protos::method(proto, "values", perry_runtime::fn_info!(#[realm("ReadableStream.prototype.values", effects = { reads(field(arg(0), preventCancel)); stores(fresh); returns(fresh(Object.prototype, fields = {next: native("%ReadableStreamIteratorNext%"), return: native("%ReadableStreamIteratorReturn%"), "@@asyncIterator": native("%ReadableStreamIteratorSelf%")}, slots = {stream: this})) })] export crate::streams::prototypes::rs_values, 1; with_declared(0)), 0);
            protos::async_iterator(proto, values);
            // Node's own key order on the constructor: length, name, prototype, from.
            protos::method(protos::constructor(proto), "from", perry_runtime::fn_info!(#[realm(ReadableStream.from)] export crate::streams::statics::readable_stream_from_static, 1; with_declared(1)), 1);
        }
        DEFAULT_CONTROLLER => {
            protos::getter(proto, "desiredSize", perry_runtime::fn_info!(#[realm("ReadableStreamDefaultController.prototype.desiredSize.<get>", effects = { returns(prim(num | null)) })] export crate::streams::prototypes::ctl_desired_size, 0; with_name("get desiredSize"), with_declared(0)));
            protos::method(proto, "close", perry_runtime::fn_info!(#[realm("ReadableStreamDefaultController.prototype.close", effects = { returns(prim(undefined)) })] export crate::streams::prototypes::ctl_close, 0; with_declared(0)), 0);
            protos::method(proto, "enqueue", perry_runtime::fn_info!(#[realm("ReadableStreamDefaultController.prototype.enqueue", effects = { stores(arg(0) -> islot(islot(this, stream), queue)); returns(prim(undefined)) })] export crate::streams::prototypes::ctl_enqueue, 1; with_declared(1)), 0);
            protos::method(proto, "error", perry_runtime::fn_info!(#[realm("ReadableStreamDefaultController.prototype.error", effects = { stores(arg(0) -> islot(islot(this, stream), storedError)); returns(prim(undefined)) })] export crate::streams::prototypes::ctl_error, 1; with_declared(1)), 0);
        }
        DEFAULT_READER => {
            protos::method(proto, "read", perry_runtime::fn_info!(#[realm("ReadableStreamDefaultReader.prototype.read", effects = { returns(promise(fresh(Object.prototype, fields = {value: islot(islot(this, stream), queue) | prim(undefined), done: prim(bool)}), reject = islot(islot(this, stream), storedError) | fresh(TypeError.prototype))) })] export crate::streams::prototypes::reader_read, 0; with_declared(0)), 0);
            protos::method(proto, "releaseLock", perry_runtime::fn_info!(#[realm("ReadableStreamDefaultReader.prototype.releaseLock", effects = { returns(prim(undefined)) })] export crate::streams::prototypes::reader_release_lock, 0; with_declared(0)), 0);
            protos::getter(proto, "closed", perry_runtime::fn_info!(#[realm("ReadableStreamDefaultReader.prototype.closed.<get>", effects = { returns(promise(prim(undefined), reject = islot(islot(this, stream), storedError) | fresh(TypeError.prototype))) })] export crate::streams::prototypes::reader_closed, 0; with_name("get closed"), with_declared(0)));
            protos::method(proto, "cancel", perry_runtime::fn_info!(#[realm("ReadableStreamDefaultReader.prototype.cancel", effects = { stores(arg(0) -> islot(islot(this, stream), cancelReason)); returns(promise(prim(undefined), reject = islot(islot(this, stream), storedError) | islot(islot(this, stream), cancelError) | fresh(TypeError.prototype))) })] export crate::streams::prototypes::reader_cancel, 1; with_declared(1)), 0);
        }
        // Byte-stream internal slots the declarations name (the stream's live in
        // byob.rs): `queue` also holds the Uint8Arrays the runtime makes (the
        // transferred chunk enqueue queues and what a BYOB read leaves of one;
        // the constructor declares them born with the stream), `pendingView` is
        // the view a BYOB read was given, `filledView` the view
        // respondWithNewView was given (the read settles with a fresh view over
        // its transfer), the controller's `byobRequest` is the request object it
        // hands out, and the request's `view` its Uint8Array over the
        // transferred buffer.
        BYTE_CONTROLLER => {
            protos::getter(proto, "byobRequest", perry_runtime::fn_info!(#[realm("ReadableByteStreamController.prototype.byobRequest.<get>", effects = { returns(prim(null) | islot(this, byobRequest)) })] export crate::streams::prototypes::bctl_byob_request, 0; with_name("get byobRequest"), with_declared(0)));
            protos::getter(proto, "desiredSize", perry_runtime::fn_info!(#[realm("ReadableByteStreamController.prototype.desiredSize.<get>", effects = { returns(prim(num | null)) })] export crate::streams::prototypes::bctl_desired_size, 0; with_name("get desiredSize"), with_declared(0)));
            protos::method(proto, "close", perry_runtime::fn_info!(#[realm("ReadableByteStreamController.prototype.close", effects = { returns(prim(undefined)) })] export crate::streams::prototypes::bctl_close, 0; with_declared(0)), 0);
            protos::method(proto, "enqueue", perry_runtime::fn_info!(#[realm("ReadableByteStreamController.prototype.enqueue", effects = { detaches(arg(0)); stores(arg(0) -> islot(islot(this, stream), queue)); returns(prim(undefined)) })] export crate::streams::prototypes::bctl_enqueue, 1; with_declared(1)), 1);
            protos::method(proto, "error", perry_runtime::fn_info!(#[realm("ReadableByteStreamController.prototype.error", effects = { stores(arg(0) -> islot(islot(this, stream), storedError)); returns(prim(undefined)) })] export crate::streams::prototypes::bctl_error, 1; with_declared(1)), 0);
        }
        BYOB_READER => {
            protos::method(proto, "read", perry_runtime::fn_info!(#[realm("ReadableStreamBYOBReader.prototype.read", effects = { detaches(arg(0)); stores(arg(0) -> islot(islot(this, stream), pendingView)); returns(promise(fresh(Object.prototype, fields = {value: fresh(Int8Array.prototype) | fresh(Uint8Array.prototype) | fresh(Uint8ClampedArray.prototype) | fresh(Int16Array.prototype) | fresh(Uint16Array.prototype) | fresh(Int32Array.prototype) | fresh(Uint32Array.prototype) | fresh(Float16Array.prototype) | fresh(Float32Array.prototype) | fresh(Float64Array.prototype) | fresh(BigInt64Array.prototype) | fresh(BigUint64Array.prototype) | fresh(DataView.prototype) | fresh(Buffer.prototype) | islot(islot(this, stream), queue) | islot(islot(this, stream), filledView) | prim(undefined), done: prim(bool)}), reject = islot(islot(this, stream), storedError) | fresh(TypeError.prototype))) })] export crate::streams::prototypes::byob_read, 1; with_declared(1)), 1);
            protos::method(proto, "releaseLock", perry_runtime::fn_info!(#[realm("ReadableStreamBYOBReader.prototype.releaseLock", effects = { returns(prim(undefined)) })] export crate::streams::prototypes::byob_release_lock, 0; with_declared(0)), 0);
            protos::getter(proto, "closed", perry_runtime::fn_info!(#[realm("ReadableStreamBYOBReader.prototype.closed.<get>", effects = { returns(promise(prim(undefined), reject = islot(islot(this, stream), storedError) | fresh(TypeError.prototype))) })] export crate::streams::prototypes::byob_closed, 0; with_name("get closed"), with_declared(0)));
            protos::method(proto, "cancel", perry_runtime::fn_info!(#[realm("ReadableStreamBYOBReader.prototype.cancel", effects = { stores(arg(0) -> islot(islot(this, stream), cancelReason)); returns(promise(prim(undefined), reject = islot(islot(this, stream), storedError) | islot(islot(this, stream), cancelError) | fresh(TypeError.prototype))) })] export crate::streams::prototypes::byob_cancel, 1; with_declared(1)), 0);
        }
        BYOB_REQUEST => {
            protos::getter(proto, "view", perry_runtime::fn_info!(#[realm("ReadableStreamBYOBRequest.prototype.view.<get>", effects = { returns(prim(null) | islot(this, view)) })] export crate::streams::prototypes::req_view, 0; with_name("get view"), with_declared(0)));
            protos::method(proto, "respond", perry_runtime::fn_info!(#[realm("ReadableStreamBYOBRequest.prototype.respond", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::streams::prototypes::req_respond, 1; with_declared(1)), 1);
            protos::method(proto, "respondWithNewView", perry_runtime::fn_info!(#[realm("ReadableStreamBYOBRequest.prototype.respondWithNewView", effects = { detaches(arg(0)); stores(arg(0) -> islot(islot(this, stream), filledView)); returns(prim(undefined)) })] export crate::streams::prototypes::req_respond_with_new_view, 1; with_declared(1)), 1);
        }
        WRITABLE_STREAM => {
            protos::getter(proto, "locked", perry_runtime::fn_info!(#[realm("WritableStream.prototype.locked.<get>", effects = { returns(prim(bool)) })] export crate::streams::prototypes::ws_locked, 0; with_name("get locked"), with_declared(0)));
            protos::method(proto, "abort", perry_runtime::fn_info!(#[realm("WritableStream.prototype.abort")] export crate::streams::prototypes::ws_abort, 1; with_declared(1)), 0);
            protos::method(proto, "close", perry_runtime::fn_info!(#[realm("WritableStream.prototype.close")] export crate::streams::prototypes::ws_close, 0; with_declared(0)), 0);
            protos::method(proto, "getWriter", perry_runtime::fn_info!(#[realm("WritableStream.prototype.getWriter")] export crate::streams::prototypes::ws_get_writer, 0; with_declared(0)), 0);
        }
        WRITER => {
            protos::getter(proto, "closed", perry_runtime::fn_info!(#[realm("WritableStreamDefaultWriter.prototype.closed.<get>")] export crate::streams::prototypes::writer_closed, 0; with_name("get closed"), with_declared(0)));
            protos::getter(proto, "desiredSize", perry_runtime::fn_info!(#[realm("WritableStreamDefaultWriter.prototype.desiredSize.<get>", effects = { returns(prim(num | null)) })] export crate::streams::prototypes::writer_desired_size, 0; with_name("get desiredSize"), with_declared(0)));
            protos::getter(proto, "ready", perry_runtime::fn_info!(#[realm("WritableStreamDefaultWriter.prototype.ready.<get>")] export crate::streams::prototypes::writer_ready, 0; with_name("get ready"), with_declared(0)));
            protos::method(proto, "abort", perry_runtime::fn_info!(#[realm("WritableStreamDefaultWriter.prototype.abort")] export crate::streams::prototypes::writer_abort, 1; with_declared(1)), 0);
            protos::method(proto, "close", perry_runtime::fn_info!(#[realm("WritableStreamDefaultWriter.prototype.close")] export crate::streams::prototypes::writer_close, 0; with_declared(0)), 0);
            protos::method(proto, "releaseLock", perry_runtime::fn_info!(#[realm("WritableStreamDefaultWriter.prototype.releaseLock", effects = { returns(prim(undefined)) })] export crate::streams::prototypes::writer_release_lock, 0; with_declared(0)), 0);
            protos::method(proto, "write", perry_runtime::fn_info!(#[realm("WritableStreamDefaultWriter.prototype.write")] export crate::streams::prototypes::writer_write, 1; with_declared(1)), 0);
        }
        WRITABLE_CONTROLLER => {
            protos::getter(proto, "signal", perry_runtime::fn_info!(#[realm("WritableStreamDefaultController.prototype.signal.<get>")] export crate::streams::prototypes::wctl_signal, 0; with_name("get signal"), with_declared(0)));
            protos::method(proto, "error", perry_runtime::fn_info!(#[realm("WritableStreamDefaultController.prototype.error", effects = { returns(prim(undefined)) })] export crate::streams::prototypes::wctl_error, 1; with_declared(1)), 0);
        }
        TRANSFORM_STREAM => {
            protos::getter(proto, "readable", perry_runtime::fn_info!(#[realm("TransformStream.prototype.readable.<get>")] export crate::streams::prototypes::ts_readable, 0; with_name("get readable"), with_declared(0)));
            protos::getter(proto, "writable", perry_runtime::fn_info!(#[realm("TransformStream.prototype.writable.<get>")] export crate::streams::prototypes::ts_writable, 0; with_name("get writable"), with_declared(0)));
        }
        TRANSFORM_CONTROLLER => {
            protos::getter(proto, "desiredSize", perry_runtime::fn_info!(#[realm("TransformStreamDefaultController.prototype.desiredSize.<get>", effects = { returns(prim(num | null)) })] export crate::streams::prototypes::tctl_desired_size, 0; with_name("get desiredSize"), with_declared(0)));
            protos::method(proto, "enqueue", perry_runtime::fn_info!(#[realm("TransformStreamDefaultController.prototype.enqueue")] export crate::streams::prototypes::tctl_enqueue, 1; with_declared(1)), 0);
            protos::method(proto, "error", perry_runtime::fn_info!(#[realm("TransformStreamDefaultController.prototype.error")] export crate::streams::prototypes::tctl_error, 1; with_declared(1)), 0);
            protos::method(proto, "terminate", perry_runtime::fn_info!(#[realm("TransformStreamDefaultController.prototype.terminate")] export crate::streams::prototypes::tctl_terminate, 0; with_declared(0)), 0);
        }
        _ => {}
    }
}

/// The constructor steps of the constructible families:
/// `new ReadableStreamDefaultReader(stream)`, `new ReadableStreamBYOBReader(stream)`
/// (AcquireReadableStream*Reader) and `new WritableStreamDefaultWriter(stream)`
/// (AcquireWritableStreamDefaultWriter; a locked stream throws). A subclass's
/// construction hands its instance as `receiver`: it holds the acquired handle
/// and is the result; otherwise the handle is.
extern "C" fn construct_family(family: u8, stream: f64, receiver: f64) -> f64 {
    unsafe {
        // Acquisition allocates: the subclass instance is read back from its root.
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(receiver);
        let stream = super::subclass::js_stream_unwrap_handle(stream);
        let handle = if family == WRITER {
            if kind_of(stream) != KIND_WRITABLE {
                throw_invalid_arg_type(
                    "The \"stream\" argument must be an instance of WritableStream.",
                );
            }
            super::writable::js_writable_stream_get_writer(stream)
        } else {
            if kind_of(stream) != KIND_READABLE {
                throw_invalid_arg_type(
                    "The \"stream\" argument must be an instance of ReadableStream.",
                );
            }
            if family == BYOB_READER {
                super::byob::js_readable_stream_get_byob_reader(stream)
            } else {
                js_readable_stream_get_reader(stream)
            }
        };
        if receiver.get_nanbox_u64() == TAG_UNDEFINED {
            return handle;
        }
        super::subclass::attach_handle_to_this(receiver.get_nanbox_f64(), stream_id(handle));
        receiver.get_nanbox_f64()
    }
}

pub(crate) fn install_stream_prototypes() {
    unsafe { js_runtime_provide_external_families(install, construct_family) };
}

/// The member a stream handle reads off its interface's prototype
/// (`s.getReader === ReadableStream.prototype.getReader`); `None` for kinds
/// without a prototype family here or names it does not hold.
pub(crate) fn prototype_member(kind: u8, name: &str) -> Option<f64> {
    let family = match kind {
        KIND_READABLE => READABLE_STREAM,
        KIND_READER => DEFAULT_READER,
        KIND_DEFAULT_CONTROLLER => DEFAULT_CONTROLLER,
        KIND_BYTE_CONTROLLER => BYTE_CONTROLLER,
        KIND_BYOB_READER => BYOB_READER,
        KIND_BYOB_REQUEST => BYOB_REQUEST,
        KIND_WRITABLE => WRITABLE_STREAM,
        KIND_WRITER => WRITER,
        KIND_TRANSFORM => TRANSFORM_STREAM,
        KIND_TRANSFORM_CONTROLLER => TRANSFORM_CONTROLLER,
        KIND_WRITABLE_CONTROLLER => WRITABLE_CONTROLLER,
        _ => return None,
    };
    protos::family_member(family, name)
}

#[cfg(test)]
mod tests {
    use super::protos::family_member;
    use super::{
        BYOB_READER, BYOB_REQUEST, BYTE_CONTROLLER, DEFAULT_CONTROLLER, DEFAULT_READER,
        READABLE_STREAM, TRANSFORM_CONTROLLER, TRANSFORM_STREAM, WRITABLE_CONTROLLER,
        WRITABLE_STREAM, WRITER,
    };

    /// After the streams install, each family prototype holds its own
    /// methods (the realm declaration's rows) and nothing of the others.
    #[test]
    fn stream_prototypes_hold_the_declared_keys() {
        crate::test_runtime::initialize();
        super::install_stream_prototypes();
        let rows = [
            (
                READABLE_STREAM,
                &[
                    "cancel",
                    "getReader",
                    "pipeThrough",
                    "pipeTo",
                    "tee",
                    "values",
                ][..],
            ),
            (DEFAULT_CONTROLLER, &["close", "enqueue", "error"][..]),
            (DEFAULT_READER, &["cancel", "read", "releaseLock"][..]),
            (BYTE_CONTROLLER, &["close", "enqueue", "error"][..]),
            (BYOB_READER, &["cancel", "read", "releaseLock"][..]),
            (BYOB_REQUEST, &["respond", "respondWithNewView"][..]),
            (WRITABLE_STREAM, &["abort", "close", "getWriter"][..]),
            (WRITER, &["abort", "close", "releaseLock", "write"][..]),
            (WRITABLE_CONTROLLER, &["error"][..]),
            (TRANSFORM_STREAM, &[][..]),
            (TRANSFORM_CONTROLLER, &["enqueue", "error", "terminate"][..]),
        ];
        for (family, keys) in rows {
            for key in keys {
                assert!(family_member(family, key).is_some(), "{family:?}.{key}");
            }
            let owns_enqueue = family == DEFAULT_CONTROLLER
                || family == BYTE_CONTROLLER
                || family == TRANSFORM_CONTROLLER;
            assert_eq!(
                family_member(family, "enqueue").is_some(),
                owns_enqueue,
                "{family:?}"
            );
        }
    }
}
