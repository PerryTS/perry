//! The global `WebSocket`: an EventTarget whose connection perry-ext-ws owns.
//!
//! An instance is an ordinary object linked to `WebSocket.prototype` holding
//! the connection id, its URL and the negotiated protocol and extensions in
//! private state slots. perry-ext-ws registers the connection operations the
//! constructor and the prototype methods call ([`js_web_socket_register_ops`])
//! and fires the connection's events on the instance.

use super::*;
use crate::event_target::state;
use std::sync::atomic::{AtomicPtr, Ordering};

const CONNECTING: f64 = 0.0;
const CLOSING: f64 = 2.0;

/// Opens a connection for `target` to the URL string `url` offering the
/// comma-joined `protocols`: the connection id, with `*out` the serialized
/// URL, or `-1` with `*out` the message of the SyntaxError to throw.
type ConnectOp = extern "C" fn(url: f64, protocols: f64, target: f64, out: *mut f64) -> f64;
type ReadyStateOp = extern "C" fn(f64) -> f64;
type BufferedAmountOp = extern "C" fn(f64) -> f64;
type SendOp = extern "C" fn(f64, f64);
type CloseOp = extern "C" fn(f64, f64, f64);

static CONNECT_OP: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static READY_STATE_OP: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static BUFFERED_AMOUNT_OP: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static SEND_OP: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static CLOSE_OP: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

/// perry-ext-ws's connection operations, keyed by the connection id.
#[unsafe(no_mangle)]
pub extern "C" fn js_web_socket_register_ops(
    connect: ConnectOp,
    ready_state: ReadyStateOp,
    buffered_amount: BufferedAmountOp,
    send: SendOp,
    close: CloseOp,
) {
    CONNECT_OP.store(connect as *mut (), Ordering::Release);
    READY_STATE_OP.store(ready_state as *mut (), Ordering::Release);
    BUFFERED_AMOUNT_OP.store(buffered_amount as *mut (), Ordering::Release);
    SEND_OP.store(send as *mut (), Ordering::Release);
    CLOSE_OP.store(close as *mut (), Ordering::Release);
}

fn string_bits(text: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    crate::value::js_nanbox_string(ptr as i64)
}

fn throw_dom_exception(message: &str, name: &str) -> ! {
    let error = crate::event_target_hook_slots::js_dom_exception_new(
        string_bits(message),
        string_bits(name),
    );
    crate::exception::throw_open(crate::value::js_nanbox_pointer(error as i64))
}

fn receiver(this: crate::closure::JsThis) -> *mut ObjectHeader {
    let value = this.as_f64();
    if crate::collection_iter::is_entry_object(value) {
        let obj = crate::value::js_nanbox_get_pointer(value) as *mut ObjectHeader;
        if state::has(obj, state::WEB_SOCKET_ID) {
            return obj;
        }
    }
    crate::fs::validate::throw_type_error_with_code("Illegal invocation", "ERR_INVALID_THIS")
}

fn connection_id(obj: *mut ObjectHeader) -> f64 {
    state::get_slot(obj, state::WEB_SOCKET_ID)
}

fn ready_state_of(id: f64) -> f64 {
    let op = READY_STATE_OP.load(Ordering::Acquire);
    if op.is_null() {
        return 3.0;
    }
    // NOT-A-JS-BODY: a native perry-ext-ws operation registered through `js_web_socket_register_ops`.
    let op: ReadyStateOp = unsafe { std::mem::transmute(op) };
    op(id)
}

fn throw_invalid_protocol() -> ! {
    throw_dom_exception("Invalid Sec-WebSocket-Protocol value", "SyntaxError")
}

/// RFC 7230 `token`: what a `Sec-WebSocket-Protocol` element may be.
fn is_protocol_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn to_string(value: f64) -> String {
    let text = crate::builtins::js_template_string_coerce(value);
    crate::value::boxed_text::get_string_content(crate::value::js_nanbox_string(text as i64))
}

/// The `protocols` argument as WebIDL `(DOMString or sequence<DOMString>)`,
/// validated as distinct protocol tokens.
fn requested_protocols(protocols: f64) -> Vec<String> {
    if protocols.to_bits() == crate::value::TAG_UNDEFINED {
        return Vec::new();
    }
    let names = if crate::collection_iter::is_entry_object(protocols) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let iterator = crate::symbol::js_get_iterator(protocols);
        if iterator.to_bits() == protocols.to_bits() {
            throw_invalid_protocol();
        }
        let items = scope.root_raw_mut_ptr(crate::array::js_iterator_to_array(iterator));
        let len = items.with_mut_ptr(|ptr| crate::array::js_array_length(ptr));
        (0..len)
            .map(|index| {
                let item = items.with_mut_ptr(|ptr| crate::array::js_array_get_f64(ptr, index));
                to_string(item)
            })
            .collect()
    } else {
        vec![to_string(protocols)]
    };
    for (index, name) in names.iter().enumerate() {
        if !is_protocol_token(name) || names[..index].contains(name) {
            throw_invalid_protocol();
        }
    }
    names
}

/// `new WebSocket(url, protocols)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_web_socket_new(url: f64, protocols: f64, argc: u32) -> f64 {
    if argc == 0 {
        crate::collection_iter::throw_type_error(
            "WebSocket constructor: 1 argument required, but 0 found.",
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let protocols = scope.root_nanbox_f64(protocols);
    let url = scope.root_nanbox_f64(crate::value::js_nanbox_string(
        crate::builtins::js_template_string_coerce(url) as i64,
    ));
    let protocols = scope.root_nanbox_f64(string_bits(
        &requested_protocols(protocols.get_nanbox_f64()).join(","),
    ));
    let connect = CONNECT_OP.load(Ordering::Acquire);
    if connect.is_null() {
        crate::collection_iter::throw_type_error(
            "WebSocket is not available: this program does not link perry-ext-ws",
        );
    }
    let connect: ConnectOp = unsafe { std::mem::transmute(connect) };
    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    obj.with_mut_ptr(|ptr| state::link(ptr, "WebSocket"));
    obj.with_mut_ptr(|ptr| state::initialize_target(ptr, false));
    let empty = scope.root_nanbox_f64(string_bits(""));
    let null = f64::from_bits(crate::value::TAG_NULL);
    let blob = scope.root_nanbox_f64(string_bits("blob"));
    // Every private slot exists from birth: reading an absent one throws.
    obj.with_mut_ptr(|ptr| {
        state::set_slot(
            ptr,
            state::WEB_SOCKET_ID,
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
        state::set_slot(ptr, state::WEB_SOCKET_URL, empty.get_nanbox_f64());
        state::set_slot(ptr, state::WEB_SOCKET_PROTOCOL, empty.get_nanbox_f64());
        state::set_slot(ptr, state::WEB_SOCKET_EXTENSIONS, empty.get_nanbox_f64());
        state::set_slot(ptr, state::WEB_SOCKET_BINARY_TYPE, blob.get_nanbox_f64());
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        state::set_slot(ptr, state::WEB_SOCKET_CLOSED_BUFFERED, undefined);
        for slot in [
            state::WEB_SOCKET_ONOPEN,
            state::WEB_SOCKET_ONERROR,
            state::WEB_SOCKET_ONCLOSE,
            state::WEB_SOCKET_ONMESSAGE,
        ] {
            state::set_slot(ptr, slot, null);
        }
    });
    let target =
        obj.with_mut_ptr(|ptr: *mut ObjectHeader| crate::value::js_nanbox_pointer(ptr as i64));
    let mut out = f64::from_bits(crate::value::TAG_UNDEFINED);
    let id = connect(
        url.get_nanbox_f64(),
        protocols.get_nanbox_f64(),
        target,
        &mut out,
    );
    let out = scope.root_nanbox_f64(out);
    if id < 0.0 {
        throw_dom_exception(&to_string(out.get_nanbox_f64()), "SyntaxError");
    }
    obj.with_mut_ptr(|ptr| {
        state::set_slot(ptr, state::WEB_SOCKET_ID, id);
        state::set_slot(ptr, state::WEB_SOCKET_URL, out.get_nanbox_f64());
    });
    obj.with_mut_ptr(|ptr: *mut ObjectHeader| crate::value::js_nanbox_pointer(ptr as i64))
}

fn dispatch(target: f64, event: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let event = scope.root_nanbox_f64(event);
    let ptr = crate::value::js_nanbox_get_pointer(target.get_nanbox_f64()) as *mut ObjectHeader;
    unsafe {
        crate::event_target_hook_slots::dispatch_event(ptr, event.get_nanbox_f64());
    }
}

fn plain_event(name: &str) -> f64 {
    let event = crate::event_target_hook_slots::js_event_new(
        string_bits(name),
        f64::from_bits(crate::value::TAG_UNDEFINED),
        1,
    );
    crate::value::js_nanbox_pointer(event as i64)
}

/// The connection opened with `protocol` and `extensions` negotiated.
#[unsafe(no_mangle)]
pub extern "C" fn js_web_socket_fire_open(target: f64, protocol: f64, extensions: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let ptr = crate::value::js_nanbox_get_pointer(target.get_nanbox_f64()) as *mut ObjectHeader;
    state::set_slot(ptr, state::WEB_SOCKET_PROTOCOL, protocol);
    state::set_slot(ptr, state::WEB_SOCKET_EXTENSIONS, extensions);
    let event = scope.root_nanbox_f64(plain_event("open"));
    dispatch(target.get_nanbox_f64(), event.get_nanbox_f64());
}

/// A message arrived from `origin` (the URL's origin) carrying `data`.
#[unsafe(no_mangle)]
pub extern "C" fn js_web_socket_fire_message(target: f64, data: f64, origin: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let origin = scope.root_nanbox_f64(origin);
    let event = scope.root_nanbox_f64(crate::event_target_hook_slots::message_event(data));
    let event_ptr =
        crate::value::js_nanbox_get_pointer(event.get_nanbox_f64()) as *mut ObjectHeader;
    state::set_slot(event_ptr, state::MESSAGE_ORIGIN, origin.get_nanbox_f64());
    dispatch(target.get_nanbox_f64(), event.get_nanbox_f64());
}

/// A binary message: its `data` is an ArrayBuffer of `len` bytes at `bytes`,
/// or a Blob of them, as the instance's `binaryType` says.
#[unsafe(no_mangle)]
pub extern "C" fn js_web_socket_fire_binary_message(
    target: f64,
    bytes: *const u8,
    len: usize,
    origin: f64,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let origin = scope.root_nanbox_f64(origin);
    let input = if bytes.is_null() {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(bytes, len) }
    };
    let data = scope.root_nanbox_f64(crate::buffer::bytes::from_slice(
        crate::buffer::bytes::Brand::ArrayBuffer,
        input,
    ));
    let ptr = crate::value::js_nanbox_get_pointer(target.get_nanbox_f64()) as *mut ObjectHeader;
    let binary_type = to_string(state::get_slot(ptr, state::WEB_SOCKET_BINARY_TYPE));
    let data = if binary_type == "blob" {
        let array_of = |value: &crate::gc::RuntimeHandle| {
            let array = scope.root_raw_mut_ptr(crate::array::js_array_alloc(1));
            scope.root_nanbox_f64(array.with_mut_ptr(|array| {
                let array = crate::array::js_array_push_f64(array, value.get_nanbox_f64());
                crate::value::js_nanbox_pointer(array as i64)
            }))
        };
        // The one argument is the sequence of parts.
        let args = array_of(&array_of(&data));
        let blob = scope.root_nanbox_f64(crate::object::builtin_constructor_value("Blob"));
        scope.root_nanbox_f64(crate::proxy::js_reflect_construct(
            blob.get_nanbox_f64(),
            args.get_nanbox_f64(),
            blob.get_nanbox_f64(),
        ))
    } else {
        data
    };
    js_web_socket_fire_message(
        target.get_nanbox_f64(),
        data.get_nanbox_f64(),
        origin.get_nanbox_f64(),
    );
}

/// The connection is gone with `amount` payload bytes never written:
/// `bufferedAmount` keeps reporting them, as the spec requires after close.
#[unsafe(no_mangle)]
pub extern "C" fn js_web_socket_retain_buffered_amount(target: f64, amount: f64) {
    let ptr = crate::value::js_nanbox_get_pointer(target) as *mut ObjectHeader;
    state::set_slot(ptr, state::WEB_SOCKET_CLOSED_BUFFERED, amount);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_web_socket_fire_error(target: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let event = scope.root_nanbox_f64(crate::event_target_hook_slots::error_event());
    dispatch(target.get_nanbox_f64(), event.get_nanbox_f64());
}

#[unsafe(no_mangle)]
pub extern "C" fn js_web_socket_fire_close(target: f64, was_clean: i32, code: f64, reason: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let event = scope.root_nanbox_f64(crate::event_target_hook_slots::close_event(
        was_clean != 0,
        code as u16,
        reason,
    ));
    dispatch(target.get_nanbox_f64(), event.get_nanbox_f64());
}

/// A Blob's bytes as an ArrayBuffer. `send()` counts a Blob synchronously, as
/// Node does, so this relies on `arrayBuffer()` returning an already-fulfilled
/// promise: Perry's Blobs hold their bytes. A Blob that stops holding them
/// must change this to send once the promise settles.
fn blob_bytes(blob: f64) -> f64 {
    let name = b"arrayBuffer";
    let promise = unsafe {
        crate::object::js_native_call_method(
            blob,
            name.as_ptr().cast(),
            name.len(),
            std::ptr::null(),
            0,
        )
    };
    let promise = crate::value::js_nanbox_get_pointer(promise) as *const crate::promise::Promise;
    if !promise.is_null() && unsafe { (*promise).state } == crate::promise::PromiseState::Fulfilled
    {
        return unsafe { (*promise).value };
    }
    debug_assert!(false, "Blob.arrayBuffer() must settle synchronously");
    crate::collection_iter::throw_type_error("WebSocket.send: the Blob's bytes are not available")
}

fn buffered_amount_of(obj: *mut ObjectHeader) -> f64 {
    let closed = state::get_slot(obj, state::WEB_SOCKET_CLOSED_BUFFERED);
    if closed.to_bits() != crate::value::TAG_UNDEFINED {
        return closed;
    }
    let op = BUFFERED_AMOUNT_OP.load(Ordering::Acquire);
    if op.is_null() {
        return 0.0;
    }
    // NOT-A-JS-BODY: a native perry-ext-ws operation registered through `js_web_socket_register_ops`.
    let op: BufferedAmountOp = unsafe { std::mem::transmute(op) };
    op(connection_id(obj))
}

pub(super) extern "C" fn web_socket_send_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    data: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    let id = connection_id(receiver(this));
    let state = ready_state_of(id);
    if state == CONNECTING {
        throw_dom_exception("Sent before connected.", "InvalidStateError");
    }
    // WebIDL `(BufferSource or Blob or USVString)`: a Blob is sent as its
    // bytes, and anything that is neither bytes nor a string as its string
    // conversion (`send(null)` sends "null").
    let value = data.get_nanbox_f64();
    let blob = scope.root_nanbox_f64(crate::object::builtin_constructor_value("Blob"));
    let payload = if crate::value::JSValue::from_bits(value.to_bits()).is_any_string()
        || crate::buffer::bytes::span(value, false).is_ok()
    {
        value
    } else if crate::value::js_is_truthy(crate::object::instanceof::js_instanceof_dynamic(
        value,
        blob.get_nanbox_f64(),
    )) != 0
    {
        blob_bytes(value)
    } else {
        crate::value::js_nanbox_string(crate::builtins::js_template_string_coerce(value) as i64)
    };
    let payload = scope.root_nanbox_f64(payload);
    let op = SEND_OP.load(Ordering::Acquire);
    if state < CLOSING && !op.is_null() {
        let op: SendOp = unsafe { std::mem::transmute(op) };
        op(id, payload.get_nanbox_f64());
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// WebIDL `[Clamp] unsigned short`: NaN is 0, out-of-range values clamp, and
/// a half rounds to the even neighbour (`4999.5` is `5000`).
fn clamp_unsigned_short(number: f64) -> f64 {
    if number.is_nan() {
        return 0.0;
    }
    number.clamp(0.0, 65535.0).round_ties_even()
}

pub(super) extern "C" fn web_socket_close_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    code: f64,
    reason: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(receiver(this));
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let code = if code.to_bits() == crate::value::TAG_UNDEFINED {
        undefined
    } else {
        let number = clamp_unsigned_short(crate::builtins::js_number_coerce(code));
        if !(number == 1000.0 || (3000.0..=4999.0).contains(&number)) {
            throw_dom_exception("invalid code", "InvalidAccessError");
        }
        number
    };
    let reason = if reason.to_bits() == crate::value::TAG_UNDEFINED {
        scope.root_nanbox_f64(undefined)
    } else {
        let text = crate::builtins::js_template_string_coerce(reason);
        let bytes = unsafe { (*text).byte_len } as usize;
        if bytes > 123 {
            throw_dom_exception(
                &format!("Reason must be less than 123 bytes; received {bytes}"),
                "SyntaxError",
            );
        }
        scope.root_nanbox_f64(crate::value::js_nanbox_string(text as i64))
    };
    let id = obj.with_mut_ptr(connection_id);
    let op = CLOSE_OP.load(Ordering::Acquire);
    if ready_state_of(id) < CLOSING && !op.is_null() {
        let op: CloseOp = unsafe { std::mem::transmute(op) };
        op(id, code, reason.get_nanbox_f64());
    }
    undefined
}

macro_rules! web_socket_getter {
    ($name:ident, |$obj:ident| $body:expr_2021) => {
        pub(super) extern "C" fn $name(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
        ) -> f64 {
            let $obj = receiver(this);
            $body
        }
    };
}
web_socket_getter!(ready_state_getter, |obj| ready_state_of(connection_id(obj)));
web_socket_getter!(buffered_amount_getter, |obj| buffered_amount_of(obj));
web_socket_getter!(binary_type_getter, |obj| state::get_slot(
    obj,
    state::WEB_SOCKET_BINARY_TYPE
));
web_socket_getter!(url_getter, |obj| state::get_slot(
    obj,
    state::WEB_SOCKET_URL
));
web_socket_getter!(protocol_getter, |obj| state::get_slot(
    obj,
    state::WEB_SOCKET_PROTOCOL
));
web_socket_getter!(extensions_getter, |obj| state::get_slot(
    obj,
    state::WEB_SOCKET_EXTENSIONS
));

/// Node's WebSocket handler attributes: a handler is an ordinary listener, so
/// assigning one removes the previous handler's listener and adds the new one
/// last, and a non-function clears it.
fn set_handler(this: crate::closure::JsThis, slot: u32, event: &[u8], value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let target = scope.root_raw_mut_ptr(receiver(this));
    let previous = scope.root_nanbox_f64(target.with_mut_ptr(|ptr| state::get_slot(ptr, slot)));
    let name = scope.root_string_ptr(crate::string::js_string_from_bytes(
        event.as_ptr(),
        event.len() as u32,
    ));
    let listener = |value: f64| crate::value::js_nanbox_get_pointer(value);
    if crate::proxy::is_callable_function(previous.get_nanbox_f64()) {
        target.with_mut_ptr(|ptr| unsafe {
            crate::event_target_hook_slots::js_event_target_remove_event_listener(
                ptr,
                name.with_const_ptr(|name| name),
                listener(previous.get_nanbox_f64()),
            )
        });
    }
    if crate::proxy::is_callable_function(value.get_nanbox_f64()) {
        target.with_mut_ptr(|ptr| state::set_slot(ptr, slot, value.get_nanbox_f64()));
        target.with_mut_ptr(|ptr| unsafe {
            crate::event_target_hook_slots::js_event_target_add_event_listener(
                ptr,
                name.with_const_ptr(|name| name),
                listener(value.get_nanbox_f64()),
            )
        });
    } else {
        let null = f64::from_bits(crate::value::TAG_NULL);
        target.with_mut_ptr(|ptr| state::set_slot(ptr, slot, null));
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `binaryType` is an enumerated attribute: a value other than "blob" or
/// "arraybuffer" leaves it unchanged.
pub(super) extern "C" fn binary_type_setter(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_raw_mut_ptr(receiver(this));
    let text = scope.root_string_ptr(crate::builtins::js_template_string_coerce(value));
    let name = text.with_const_ptr(|text: *const crate::string::StringHeader| {
        crate::value::boxed_text::get_string_content(crate::value::js_nanbox_string(text as i64))
    });
    if name == "blob" || name == "arraybuffer" {
        let value = text.with_const_ptr(|text: *const crate::string::StringHeader| {
            crate::value::js_nanbox_string(text as i64)
        });
        target.with_mut_ptr(|ptr| state::set_slot(ptr, state::WEB_SOCKET_BINARY_TYPE, value));
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn get_handler(this: crate::closure::JsThis, slot: u32) -> f64 {
    let handler = state::get_slot(receiver(this), slot);
    if crate::proxy::is_callable_function(handler) {
        handler
    } else {
        f64::from_bits(crate::value::TAG_NULL)
    }
}

macro_rules! web_socket_handler {
    ($get:ident, $set:ident, $slot:expr_2021, $event:literal) => {
        pub(super) extern "C" fn $get(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
        ) -> f64 {
            get_handler(this, $slot)
        }
        pub(super) extern "C" fn $set(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            value: f64,
        ) -> f64 {
            set_handler(this, $slot, $event, value)
        }
    };
}
web_socket_handler!(
    onopen_getter,
    onopen_setter,
    state::WEB_SOCKET_ONOPEN,
    b"open"
);
web_socket_handler!(
    onerror_getter,
    onerror_setter,
    state::WEB_SOCKET_ONERROR,
    b"error"
);
web_socket_handler!(
    onclose_getter,
    onclose_setter,
    state::WEB_SOCKET_ONCLOSE,
    b"close"
);
web_socket_handler!(
    onmessage_getter,
    onmessage_setter,
    state::WEB_SOCKET_ONMESSAGE,
    b"message"
);

fn install_data_property(
    obj: *mut ObjectHeader,
    name: &str,
    value: f64,
    attrs: super::PropertyAttrs,
) {
    if obj.is_null() {
        return;
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    super::define_builtin_data_property(obj, key, value, name.to_string(), attrs);
}

pub(super) fn install_constructor_shape(
    ctor: *mut crate::closure::ClosureHeader,
    proto_obj: *mut ObjectHeader,
) {
    if ctor.is_null() || proto_obj.is_null() {
        return;
    }
    let ctor_value = crate::value::js_nanbox_pointer(ctor as i64);
    install_data_property(
        proto_obj,
        "constructor",
        ctor_value,
        super::PropertyAttrs::new(true, false, true),
    );

    let const_attrs = super::PropertyAttrs::new(false, true, false);
    for (name, value) in [
        ("CONNECTING", 0.0),
        ("OPEN", 1.0),
        ("CLOSING", 2.0),
        ("CLOSED", 3.0),
    ] {
        install_data_property(ctor as *mut ObjectHeader, name, value, const_attrs);
        install_data_property(proto_obj, name, value, const_attrs);
    }
}

pub(super) fn install_proto_methods(proto_obj: *mut ObjectHeader) {
    use super::global_this::install_proto_method;
    let _gc = crate::gc::GcSuppressScope::new();
    install_proto_method(
        proto_obj,
        "close",
        crate::fn_info!(#[realm(WebSocket.prototype.close, spec = {length = 0}, emit = metadata(realm_websocket_prototype_close_metadata))] export crate::object::websocket_global::web_socket_close_thunk, 2),
        realm_websocket_prototype_close_metadata!(length),
    );
    install_proto_method(
        proto_obj,
        "send",
        crate::fn_info!(#[realm(WebSocket.prototype.send)] export crate::object::websocket_global::web_socket_send_thunk, 1),
        1,
    );
    for name in ["close", "send"] {
        super::set_builtin_property_attrs(
            proto_obj as usize,
            name.to_string(),
            super::PropertyAttrs::new(true, true, true),
        );
    }
    use crate::event_target::prototype::accessor;
    accessor(proto_obj, "readyState", crate::fn_info!(#[realm("WebSocket.prototype.readyState.<get>", effects = { returns(prim(num)) })] export crate::object::websocket_global::ready_state_getter, 0; with_name("get readyState")), None, true);
    accessor(proto_obj, "bufferedAmount", crate::fn_info!(#[realm("WebSocket.prototype.bufferedAmount.<get>", effects = { returns(prim(num)) })] export crate::object::websocket_global::buffered_amount_getter, 0; with_name("get bufferedAmount")), None, true);
    accessor(proto_obj, "url", crate::fn_info!(#[realm("WebSocket.prototype.url.<get>", effects = { returns(prim(str)) })] export crate::object::websocket_global::url_getter, 0; with_name("get url")), None, true);
    accessor(proto_obj, "extensions", crate::fn_info!(#[realm("WebSocket.prototype.extensions.<get>", effects = { returns(prim(str)) })] export crate::object::websocket_global::extensions_getter, 0; with_name("get extensions")), None, true);
    accessor(proto_obj, "protocol", crate::fn_info!(#[realm("WebSocket.prototype.protocol.<get>", effects = { returns(prim(str)) })] export crate::object::websocket_global::protocol_getter, 0; with_name("get protocol")), None, true);
    accessor(proto_obj, "onopen", crate::fn_info!(#[realm("WebSocket.prototype.onopen.<get>", effects = { returns(islot(this, onopen) | prim(null)) })] export crate::object::websocket_global::onopen_getter, 0; with_name("get onopen")),
        Some(crate::fn_info!(#[realm("WebSocket.prototype.onopen.<set>")] export crate::object::websocket_global::onopen_setter, 1; with_name("set onopen"))), true);
    accessor(proto_obj, "onerror", crate::fn_info!(#[realm("WebSocket.prototype.onerror.<get>", effects = { returns(islot(this, onerror) | prim(null)) })] export crate::object::websocket_global::onerror_getter, 0; with_name("get onerror")),
        Some(crate::fn_info!(#[realm("WebSocket.prototype.onerror.<set>")] export crate::object::websocket_global::onerror_setter, 1; with_name("set onerror"))), true);
    accessor(proto_obj, "onclose", crate::fn_info!(#[realm("WebSocket.prototype.onclose.<get>", effects = { returns(islot(this, onclose) | prim(null)) })] export crate::object::websocket_global::onclose_getter, 0; with_name("get onclose")),
        Some(crate::fn_info!(#[realm("WebSocket.prototype.onclose.<set>")] export crate::object::websocket_global::onclose_setter, 1; with_name("set onclose"))), true);
    accessor(proto_obj, "onmessage", crate::fn_info!(#[realm("WebSocket.prototype.onmessage.<get>", effects = { returns(islot(this, onmessage) | prim(null)) })] export crate::object::websocket_global::onmessage_getter, 0; with_name("get onmessage")),
        Some(crate::fn_info!(#[realm("WebSocket.prototype.onmessage.<set>")] export crate::object::websocket_global::onmessage_setter, 1; with_name("set onmessage"))), true);
    accessor(proto_obj, "binaryType", crate::fn_info!(#[realm("WebSocket.prototype.binaryType.<get>", effects = { returns(prim(str)) })] export crate::object::websocket_global::binary_type_getter, 0; with_name("get binaryType")),
        Some(crate::fn_info!(#[realm("WebSocket.prototype.binaryType.<set>")] export crate::object::websocket_global::binary_type_setter, 1; with_name("set binaryType"))), true);
}

#[cfg(test)]
mod tests {
    use super::clamp_unsigned_short;

    #[test]
    fn close_codes_clamp_and_round_half_to_even() {
        assert_eq!(clamp_unsigned_short(4999.6), 5000.0);
        assert_eq!(clamp_unsigned_short(4998.5), 4998.0);
        assert_eq!(clamp_unsigned_short(4999.5), 5000.0);
        assert_eq!(clamp_unsigned_short(-1.0), 0.0);
        assert_eq!(clamp_unsigned_short(70000.0), 65535.0);
        assert_eq!(clamp_unsigned_short(f64::NAN), 0.0);
    }
}
