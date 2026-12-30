//! WHATWG event classes with shared prototypes and symbol-keyed own state.
//! Public and private state uses the ordinary property shape and GC barriers.

use crate::{
    ArrayHeader, JSValue, ObjectHeader, StringHeader, js_array_alloc, js_array_get,
    js_array_length, js_array_push_f64, js_nanbox_pointer, js_object_alloc, js_object_get_field,
    js_object_get_field_by_name_f64, js_object_set_field_by_name, js_string_from_bytes,
};
#[cfg(test)]
mod birth_tests;
#[cfg(test)]
mod broadcast_channel_tests;
pub(crate) mod close_event;
pub(crate) mod error_event;
#[cfg(test)]
mod listener_tests;
pub(crate) mod message_event;
#[cfg(test)]
mod message_event_tests;
pub(crate) mod prototype;
pub(crate) mod state;

pub const CLASS_ID_EVENT: u32 = crate::native_class_ids::EVENT;
pub const CLASS_ID_CUSTOM_EVENT: u32 = crate::native_class_ids::CUSTOM_EVENT;
pub const CLASS_ID_DOM_EXCEPTION: u32 = crate::native_class_ids::DOM_EXCEPTION;
/// `EventTarget` base class. Stamped on `new EventTarget()` instances and used
/// as the PARENT class id of a user `class X extends EventTarget` (wired by
/// `js_register_class_parent_dynamic` via `global_builtin_constructor_class_id`).
/// The class chain selects native-base initialization for subclasses (#6301).
/// Instance branding follows the prototype constructor's EventTarget marker.
/// Keep in sync with perry-codegen/src/expr/instance_misc1.rs.
pub const CLASS_ID_EVENT_TARGET: u32 = crate::native_class_ids::EVENT_TARGET;

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;

fn key(bytes: &[u8]) -> *mut StringHeader {
    js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

fn boxed_ptr<T>(ptr: *mut T) -> f64 {
    js_nanbox_pointer(ptr as i64)
}

fn value_as_ptr<T>(value: f64) -> Option<*mut T> {
    let value = JSValue::from_bits(value.to_bits());
    if value.is_pointer() {
        Some(value.as_pointer::<T>() as *mut T)
    } else {
        None
    }
}

fn bool_value(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn number_value(value: f64) -> f64 {
    f64::from_bits(JSValue::number(value).bits())
}

fn undefined_value() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn null_value() -> f64 {
    f64::from_bits(TAG_NULL)
}

fn string_value(bytes: &[u8]) -> f64 {
    let s = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    crate::value::js_nanbox_string(s as i64)
}

fn is_undefined(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_undefined()
}

fn throw_missing_arg(name: &str) -> ! {
    let message = format!("The \"{name}\" argument must be specified");
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_MISSING_ARGS")
}

fn throw_invalid_event(value: f64) -> ! {
    let message = format!(
        "The \"event\" argument must be an instance of Event. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn string_from_value(value: f64) -> *mut StringHeader {
    crate::builtins::js_string_coerce(value)
}

fn optional_string_from_value(value: f64, default: &[u8]) -> *mut StringHeader {
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_undefined() {
        return js_string_from_bytes(default.as_ptr(), default.len() as u32);
    }
    string_from_value(value)
}

unsafe fn own_option_value(options: f64, name: &[u8]) -> f64 {
    let Some(opts) = value_as_ptr::<ObjectHeader>(options) else {
        return undefined_value();
    };
    if opts.is_null() {
        return undefined_value();
    }
    js_object_get_field_by_name_f64(opts, key(name))
}

unsafe fn option_bool(options: f64, name: &[u8]) -> bool {
    let value = own_option_value(options, name);
    !JSValue::from_bits(value.to_bits()).is_undefined() && crate::value::js_is_truthy(value) != 0
}

unsafe fn option_detail(options: f64) -> f64 {
    let value = own_option_value(options, b"detail");
    if JSValue::from_bits(value.to_bits()).is_undefined() {
        null_value()
    } else {
        value
    }
}

unsafe fn listener_capture(options: f64) -> bool {
    let js_value = JSValue::from_bits(options.to_bits());
    if js_value.is_undefined() || js_value.is_null() {
        return false;
    }
    if js_value.is_pointer() {
        return crate::value::js_is_truthy(own_option_value(options, b"capture")) != 0;
    }
    crate::value::js_is_truthy(options) != 0
}

unsafe fn listener_option_bool(options: f64, name: &[u8]) -> bool {
    let js_value = JSValue::from_bits(options.to_bits());
    if js_value.is_undefined() || js_value.is_null() || !js_value.is_pointer() {
        return false;
    }
    crate::value::js_is_truthy(own_option_value(options, name)) != 0
}

unsafe fn listener_signal(options: f64) -> Option<*mut ObjectHeader> {
    let js_value = JSValue::from_bits(options.to_bits());
    if js_value.is_undefined() || js_value.is_null() || !js_value.is_pointer() {
        return None;
    }
    crate::event_target::abort::abort_signal_ptr_from_value(own_option_value(options, b"signal"))
}

fn set_event_field(event: *mut ObjectHeader, name: u32, value: f64) {
    state::set(event, name, value);
}

fn event_bool_field(event: *mut ObjectHeader, name: u32) -> bool {
    if event.is_null() {
        return false;
    }
    let value = state::get(event, name);
    crate::value::js_is_truthy(value) != 0
}

extern "C" fn event_prevent_default_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this_value = this.as_f64();
    let Some(event) = value_as_ptr::<ObjectHeader>(this_value) else {
        return undefined_value();
    };
    if event_bool_field(event, state::CANCELABLE) && !event_bool_field(event, state::PASSIVE) {
        set_event_field(event, state::DEFAULT_PREVENTED, bool_value(true));
    }
    undefined_value()
}

extern "C" fn event_stop_propagation_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this_value = this.as_f64();
    if let Some(event) = value_as_ptr::<ObjectHeader>(this_value) {
        state::require_private(event, state::STOPPED);
        set_event_field(event, state::STOPPED, bool_value(true));
    }
    undefined_value()
}

extern "C" fn event_stop_immediate_propagation_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this_value = this.as_f64();
    if let Some(event) = value_as_ptr::<ObjectHeader>(this_value) {
        state::require_private(event, state::STOPPED);
        set_event_field(event, state::STOPPED, bool_value(true));
        set_event_field(event, state::IMMEDIATE_STOPPED, bool_value(true));
    }
    undefined_value()
}

fn construct_event(
    type_value: f64,
    options: f64,
    class_id: u32,
    detail: Option<f64>,
) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let detail = detail.map(|value| scope.root_nanbox_f64(value));
    note_constructed();
    // The constructor's reads, in node's order, before the birth: the type
    // string, then the three flags.
    let type_string = scope.root_string_ptr(string_from_value(type_value));
    let flag = |name: &[u8]| bool_value(unsafe { option_bool(options.get_nanbox_f64(), name) });
    let bubbles = flag(b"bubbles").to_bits();
    let cancelable = flag(b"cancelable").to_bits();
    let composed = flag(b"composed").to_bits();
    let birth = if class_id == CLASS_ID_CUSTOM_EVENT {
        &state::CUSTOM_EVENT_BIRTH
    } else {
        &state::EVENT_BIRTH
    };
    // Born on the family's declared layout; the two pointer slots are stored
    // through the barriered slot store once it carries its shape.
    let event = state::born_with(
        birth,
        &[crate::value::TAG_UNDEFINED, bubbles, cancelable, composed],
    );
    unsafe {
        let type_bits = type_string
            .with_const_ptr::<StringHeader, _>(|p| crate::value::js_nanbox_string(p as i64))
            .to_bits();
        crate::object::store_object_field_slot(event, state::EVENT_TYPE_SLOT, type_bits);
        if let Some(detail) = detail {
            crate::object::store_object_field_slot(
                event,
                state::EVENT_DETAIL_SLOT,
                detail.get_nanbox_u64(),
            );
        }
    }
    event
}

/// Shared Event field/method initialization, applied either to a freshly
/// allocated Event (`construct_event`) or to an existing subclass instance
/// (`js_event_subclass_init` — `super(type, options)` from
/// `class X extends Event`).
fn init_event_fields(
    event: *mut ObjectHeader,
    type_value: f64,
    options: f64,
    _constructor_name: &[u8],
    detail: Option<f64>,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_raw_mut_ptr(event);
    let options = scope.root_nanbox_f64(options);
    let detail = detail.map(|value| scope.root_nanbox_f64(value));
    let type_ptr = string_from_value(type_value);
    event.with_mut_ptr(|ptr| {
        set_event_field(
            ptr,
            state::TYPE,
            crate::value::js_nanbox_string(type_ptr as i64),
        )
    });
    for (name, slot) in [
        (b"bubbles".as_slice(), state::BUBBLES),
        (b"cancelable", state::CANCELABLE),
        (b"composed", state::COMPOSED),
    ] {
        let value = unsafe { option_bool(options.get_nanbox_f64(), name) };
        event.with_mut_ptr(|ptr| set_event_field(ptr, slot, bool_value(value)));
    }
    for (name, value) in [
        (state::DEFAULT_PREVENTED, bool_value(false)),
        (state::TARGET, null_value()),
        (state::TRUSTED, bool_value(false)),
        (state::TIMESTAMP, number_value(0.0)),
        (state::STOPPED, bool_value(false)),
        (state::DISPATCHED, bool_value(false)),
        (state::PASSIVE, bool_value(false)),
    ] {
        event.with_mut_ptr(|ptr| set_event_field(ptr, name, value));
    }
    if let Some(detail) = detail {
        event.with_mut_ptr(|ptr| set_event_field(ptr, state::DETAIL, detail.get_nanbox_f64()));
    }
}

/// `super(type, options)` from a user `class X extends Event` /
/// `extends CustomEvent`: initialize the standard Event fields and methods
/// onto the EXISTING subclass instance (`this`) instead of allocating a new
/// Event. The subclass's own class id stays on the header — the
/// `Subclass → Event` registry edge registered at class-definition time
/// keeps `instanceof Event` and dispatch acceptance working.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_subclass_init(
    this_value: f64,
    type_value: f64,
    options: f64,
    argc: u32,
    is_custom: u32,
) -> f64 {
    let Some(event) = value_as_ptr::<ObjectHeader>(this_value) else {
        return undefined_value();
    };
    if argc == 0 {
        throw_missing_arg("type");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_raw_mut_ptr(event);
    let type_value = scope.root_nanbox_f64(type_value);
    let options = scope.root_nanbox_f64(options);
    if is_custom != 0 {
        let detail = unsafe { option_detail(options.get_nanbox_f64()) };
        event.with_mut_ptr(|ptr| {
            init_event_fields(
                ptr,
                type_value.get_nanbox_f64(),
                options.get_nanbox_f64(),
                b"CustomEvent",
                Some(detail),
            )
        });
    } else {
        event.with_mut_ptr(|ptr| {
            init_event_fields(
                ptr,
                type_value.get_nanbox_f64(),
                options.get_nanbox_f64(),
                b"Event",
                None,
            )
        });
    }
    undefined_value()
}

/// Keepalive anchor for the auto-optimize whole-program build —
/// `js_event_subclass_init` is a generated-code-only callee.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_EVENT_SUBCLASS_INIT: extern "C" fn(f64, f64, f64, u32, u32) -> f64 =
    js_event_subclass_init;

/// `class X extends DOMException` — `super(message, name)` initializer
/// (undici's `WebSocketError`, and its module-init `class Test extends
/// DOMException` capability probe). The subclass instance is a registry-class
/// object, not the ErrorHeader `new DOMException(...)` allocates, so stamp the
/// DOMException surface onto `this`: `message`, `name` (default `"Error"`,
/// matching `js_dom_exception_new`), and the legacy numeric `code` for that
/// name.
#[unsafe(no_mangle)]
pub extern "C" fn js_dom_exception_subclass_init(this_value: f64, message: f64, name: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let exception = scope.root_nanbox_f64(this_value);
    let message = scope.root_nanbox_f64(message);
    let name = scope.root_nanbox_f64(name);
    if value_as_ptr::<ObjectHeader>(exception.get_nanbox_f64()).is_none() {
        return undefined_value();
    }
    let message_ptr = optional_string_from_value(message.get_nanbox_f64(), b"");
    let message_ptr = scope.root_string_ptr(message_ptr);
    let name_ptr = optional_string_from_value(name.get_nanbox_f64(), b"Error");
    let name_ptr = scope.root_string_ptr(name_ptr);
    set_event_field(
        value_as_ptr::<ObjectHeader>(exception.get_nanbox_f64()).unwrap(),
        state::DOM_MESSAGE,
        message_ptr
            .with_const_ptr::<StringHeader, _>(|ptr| crate::value::js_nanbox_string(ptr as i64)),
    );
    set_event_field(
        value_as_ptr::<ObjectHeader>(exception.get_nanbox_f64()).unwrap(),
        state::DOM_NAME,
        name_ptr
            .with_const_ptr::<StringHeader, _>(|ptr| crate::value::js_nanbox_string(ptr as i64)),
    );
    let error = js_dom_exception_new(
        message_ptr
            .with_const_ptr::<StringHeader, _>(|ptr| crate::value::js_nanbox_string(ptr as i64)),
        name_ptr
            .with_const_ptr::<StringHeader, _>(|ptr| crate::value::js_nanbox_string(ptr as i64)),
    );
    let stack = crate::error::js_error_get_stack(error);
    let _gc = crate::gc::GcSuppressScope::new();
    let obj = value_as_ptr::<ObjectHeader>(exception.get_nanbox_f64()).unwrap();
    js_object_set_field_by_name(
        obj,
        key(b"stack"),
        crate::value::js_nanbox_string(stack as i64),
    );
    crate::object::set_builtin_property_attrs(
        obj as usize,
        "stack".to_owned(),
        crate::object::PropertyAttrs::new(true, false, true),
    );
    undefined_value()
}

/// Keepalive anchor for the auto-optimize whole-program build —
/// `js_dom_exception_subclass_init` is a generated-code-only callee.
#[used(compiler)]
static KEEP_JS_DOM_EXCEPTION_SUBCLASS_INIT: extern "C" fn(f64, f64, f64) -> f64 =
    js_dom_exception_subclass_init;

fn is_event_instance(event: *const ObjectHeader) -> bool {
    let valid = unsafe { crate::object::shaped_symbols::owner(event as usize).is_some() };
    valid
        && crate::value::JSValue::from_bits(
            state::get(event as *mut ObjectHeader, state::TYPE).to_bits(),
        )
        .is_any_string()
}

/// `new Event(type, options?)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_new(type_value: f64, options: f64, argc: u32) -> *mut ObjectHeader {
    if argc == 0 {
        throw_missing_arg("type");
    }
    construct_event(type_value, options, CLASS_ID_EVENT, None)
}

/// `new CustomEvent(type, options?)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_custom_event_new(
    type_value: f64,
    options: f64,
    argc: u32,
) -> *mut ObjectHeader {
    if argc == 0 {
        throw_missing_arg("type");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let type_value = scope.root_nanbox_f64(type_value);
    let options = scope.root_nanbox_f64(options);
    let detail = unsafe { option_detail(options.get_nanbox_f64()) };
    construct_event(
        type_value.get_nanbox_f64(),
        options.get_nanbox_f64(),
        CLASS_ID_CUSTOM_EVENT,
        Some(detail),
    )
}

fn dom_exception_code(name: &str) -> f64 {
    let code = match name {
        "IndexSizeError" => 1,
        "DOMStringSizeError" => 2,
        "HierarchyRequestError" => 3,
        "WrongDocumentError" => 4,
        "InvalidCharacterError" => 5,
        "NoDataAllowedError" => 6,
        "NoModificationAllowedError" => 7,
        "NotFoundError" => 8,
        "NotSupportedError" => 9,
        "InUseAttributeError" => 10,
        "InvalidStateError" => 11,
        "SyntaxError" => 12,
        "InvalidModificationError" => 13,
        "NamespaceError" => 14,
        "InvalidAccessError" => 15,
        "ValidationError" => 16,
        "TypeMismatchError" => 17,
        "SecurityError" => 18,
        "NetworkError" => 19,
        "AbortError" => 20,
        "URLMismatchError" => 21,
        "QuotaExceededError" => 22,
        "TimeoutError" => 23,
        "InvalidNodeTypeError" => 24,
        "DataCloneError" => 25,
        _ => 0,
    };
    number_value(code as f64)
}

/// `new DOMException(message?, name?)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_dom_exception_new(message: f64, name: f64) -> *mut crate::error::ErrorHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let name = scope.root_nanbox_f64(name);
    let message_ptr = scope.root_string_ptr(optional_string_from_value(message, b""));
    let name_ptr = optional_string_from_value(name.get_nanbox_f64(), b"Error");
    let name_bytes = unsafe {
        std::slice::from_raw_parts(
            (name_ptr as *const u8).add(std::mem::size_of::<StringHeader>()),
            (*name_ptr).byte_len as usize,
        )
        .to_vec()
    };
    let err = message_ptr
        .with_mut_ptr(|ptr| crate::error::js_error_new_with_name_message_bytes(&name_bytes, ptr));
    note_constructed();
    unsafe {
        crate::error::mark_dom_exception(err);
    }
    state::link(err.cast(), "DOMException").cast()
}

pub(crate) fn is_dom_exception_error(err: *const crate::error::ErrorHeader) -> bool {
    unsafe {
        crate::value::addr_class::try_read_tracked_gc_header(err as usize)
            .is_some_and(|h| h.as_ref().obj_type == crate::gc::GC_TYPE_ERROR)
            && (*err).error_kind == crate::error::ERROR_KIND_DOM_EXCEPTION
    }
}

/// Test-only observation of a cell's own brand, with allocator ownership
/// checked first; no address registry survives the owning heap.
#[doc(hidden)]
pub fn dom_exception_has_error_brand_for_test(addr: usize) -> bool {
    is_dom_exception_error(addr as *const crate::error::ErrorHeader)
}

pub(crate) fn is_dom_exception_object(obj: *const ObjectHeader) -> bool {
    unsafe {
        if !crate::value::addr_class::try_read_tracked_gc_header(obj as usize)
            .is_some_and(|h| crate::gc_type_is_object!(h.as_ref().obj_type))
        {
            return false;
        }
        if !state::has(obj as *mut ObjectHeader, state::DOM_NAME) {
            return false;
        }
        true
    }
}

pub(crate) fn abort_dom_exception_value() -> f64 {
    let message = string_value(b"This operation was aborted");
    let name = string_value(b"AbortError");
    let err = js_dom_exception_new(message, name);
    crate::value::js_nanbox_pointer(err as i64)
}

pub(crate) unsafe fn is_event_target(target: *const ObjectHeader) -> bool {
    if crate::value::addr_class::try_read_tracked_gc_header(target as usize).is_none() {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_raw_mut_ptr(target as *mut ObjectHeader);
    let name = key(b"constructor");
    let constructor = scope
        .root_nanbox_f64(target.with_mut_ptr(|ptr| js_object_get_field_by_name_f64(ptr, name)));
    let description = string_value(b"nodejs.event_target");
    let marker = crate::symbol::js_symbol_for(description);
    crate::value::js_is_truthy(crate::symbol::js_object_get_symbol_property(
        constructor.get_nanbox_f64(),
        marker,
    )) != 0
}

unsafe fn listeners_bag(target: *mut ObjectHeader) -> Option<*mut ObjectHeader> {
    if !is_event_target(target) {
        return None;
    }
    let _gc = crate::gc::GcSuppressScope::new();
    if let Some(bag) = value_as_ptr::<ObjectHeader>(state::get(target, state::LISTENERS)) {
        return Some(bag);
    }
    let bag = crate::map::js_map_alloc(0).cast::<ObjectHeader>();
    state::set(target, state::LISTENERS, boxed_ptr(bag));
    Some(bag)
}

unsafe fn event_array(
    bag: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    create: bool,
) -> Option<*mut ArrayHeader> {
    if bag.is_null() || event_name_ptr.is_null() {
        return None;
    }
    let existing = crate::map::js_map_get(
        bag.cast(),
        crate::value::js_nanbox_string(event_name_ptr as i64),
    );
    if let Some(arr) = value_as_ptr::<ArrayHeader>(existing) {
        return Some(arr);
    }
    if !create {
        return None;
    }
    let arr = js_array_alloc(0);
    crate::map::js_map_set(
        bag.cast(),
        crate::value::js_nanbox_string(event_name_ptr as i64),
        boxed_ptr(arr),
    );
    Some(arr)
}

#[cfg(test)]
per_test_global! {
    static RECORDS_EXAMINED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
}
#[cfg(test)]
per_test_global! {
    static NAMED_READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
}
#[cfg(test)]
use std::sync::atomic::Ordering::Relaxed;

fn listener_record_object(record: f64) -> Option<*mut ObjectHeader> {
    let value = JSValue::from_bits(record.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let ptr = value.as_pointer::<u8>() as usize;
    if crate::closure::is_closure_ptr(ptr) {
        return None;
    }
    value_as_ptr::<ObjectHeader>(record)
}

fn listener_record_callback(record: f64) -> f64 {
    #[cfg(test)]
    NAMED_READS.fetch_add(1, Relaxed);
    let Some(record_ptr) = listener_record_object(record) else {
        return record;
    };
    let callback = js_object_get_field_by_name_f64(record_ptr, key(b"_callback"));
    if is_undefined(callback) {
        record
    } else {
        callback
    }
}

fn listener_record_once(record: f64) -> bool {
    let Some(record_ptr) = listener_record_object(record) else {
        return false;
    };
    crate::value::js_is_truthy(js_object_get_field_by_name_f64(record_ptr, key(b"_once"))) != 0
}

/// A node-style (`on`/`once`) record: its callback gets the dispatch's node
/// value instead of the event (node's kIsNodeStyleListener).
fn listener_record_node(record: f64) -> bool {
    let Some(record_ptr) = listener_record_object(record) else {
        return false;
    };
    crate::value::js_is_truthy(js_object_get_field_by_name_f64(record_ptr, key(b"_node"))) != 0
}

/// Read by slot: `make_listener_record` alone builds these private records,
/// `_callback` then `_capture`. A removed record's callback is `undefined`.
fn listener_record_matches(record: f64, listener: f64, capture: bool) -> bool {
    #[cfg(test)]
    RECORDS_EXAMINED.fetch_add(1, Relaxed);
    value_as_ptr::<ObjectHeader>(record).is_some_and(|record| {
        js_object_get_field(record, 0).bits() == listener.to_bits()
            && js_object_get_field(record, 1).bits() == JSValue::bool(capture).bits()
    })
}

fn listener_record_removed(record: f64) -> bool {
    #[cfg(test)]
    NAMED_READS.fetch_add(1, Relaxed);
    listener_record_object(record).is_some_and(|ptr| {
        crate::value::js_is_truthy(js_object_get_field_by_name_f64(ptr, key(b"_removed"))) != 0
    })
}

fn remove_listener_record(record: f64) {
    if let Some(ptr) = listener_record_object(record) {
        js_object_set_field_by_name(ptr, key(b"_removed"), bool_value(true));
        js_object_set_field_by_name(ptr, key(b"_callback"), undefined_value());
    }
}

fn make_listener_record(listener: f64, capture: bool, once: bool, node: bool) -> f64 {
    let record = js_object_alloc(0, 0);
    js_object_set_field_by_name(record, key(b"_callback"), listener);
    js_object_set_field_by_name(record, key(b"_capture"), bool_value(capture));
    js_object_set_field_by_name(record, key(b"_once"), bool_value(once));
    js_object_set_field_by_name(record, key(b"_node"), bool_value(node));
    boxed_ptr(record)
}

unsafe fn remove_event_listener_value_with_capture(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    listener: f64,
    capture: bool,
) {
    let Some(bag) = listeners_bag(target) else {
        return;
    };
    let Some(arr) = event_array(bag, event_name_ptr, false) else {
        return;
    };
    let out = js_array_alloc(0);
    let len = js_array_length(arr);
    let mut changed = false;
    let mut result = out;
    for i in 0..len {
        let current = f64::from_bits(js_array_get(arr, i).bits());
        if !changed && listener_record_matches(current, listener, capture) {
            remove_listener_record(current);
            changed = true;
            continue;
        }
        result = js_array_push_f64(result, current);
    }
    if changed {
        store_event_array(bag, event_name_ptr, result);
    }
}

/// Store a type's records; an empty list removes the type, as node deletes its
/// kEvents entry (eventNames() order: a later add appends the type again).
unsafe fn store_event_array(
    bag: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    records: *mut ArrayHeader,
) {
    let name = crate::value::js_nanbox_string(event_name_ptr as i64);
    if js_array_length(records) == 0 {
        crate::map::js_map_delete(bag.cast(), name);
    } else {
        crate::map::js_map_set(bag.cast(), name, boxed_ptr(records));
    }
}

unsafe fn remove_event_listener_with_capture(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    callback_ptr: i64,
    capture: bool,
) {
    if callback_ptr == 0 {
        return;
    }
    remove_event_listener_value_with_capture(
        target,
        event_name_ptr,
        boxed_ptr(callback_ptr as *mut u8),
        capture,
    );
}

extern "C" fn event_target_abort_remove_listener(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let target = crate::closure::closure_capture_ref(closure, 0) as *mut ObjectHeader;
    let event_name_ptr = crate::closure::closure_capture_ref(closure, 1) as *const StringHeader;
    let callback_ptr = crate::closure::closure_capture_ref(closure, 2);
    let capture =
        crate::value::js_is_truthy(crate::closure::js_closure_get_capture_f64(closure, 3)) != 0;
    unsafe {
        remove_event_listener_with_capture(target, event_name_ptr, callback_ptr, capture);
    }
    undefined_value()
}

/// `new EventTarget()`.
///
/// The instance carries `CLASS_ID_EVENT_TARGET` on its header (mirroring
/// `construct_event`'s `CLASS_ID_EVENT`), so `t instanceof EventTarget` holds
/// for the base the same way it holds for a subclass through the registered
/// parent edge. Internal listener state is traced through the instance's symbol properties.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_target_new() -> *mut ObjectHeader {
    let _gc = crate::gc::GcSuppressScope::new();
    note_constructed();
    state::born(&state::EVENT_TARGET_BIRTH)
}

/// `target.addEventListener(type, listener)`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_event_target_add_event_listener(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    callback_ptr: i64,
) {
    js_event_target_add_event_listener_with_options(
        target,
        event_name_ptr,
        callback_ptr,
        undefined_value(),
    );
}

/// `target.addEventListener(type, listener, options)`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_event_target_add_event_listener_with_options(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    callback_ptr: i64,
    options: f64,
) {
    if callback_ptr == 0 {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_h = scope.root_raw_mut_ptr(target);
    let name_h = scope.root_string_ptr(event_name_ptr);
    let callback_h = scope.root_raw_mut_ptr(callback_ptr as *mut crate::closure::ClosureHeader);
    let options_h = scope.root_nanbox_f64(options);
    let capture = listener_capture(options_h.get_nanbox_f64());
    let once = listener_option_bool(options_h.get_nanbox_f64(), b"once");
    let signal = listener_signal(options_h.get_nanbox_f64());
    let signal_h = signal.map(|signal| scope.root_raw_mut_ptr(signal));
    if signal_h
        .as_ref()
        .is_some_and(|signal| signal.with_mut_ptr(crate::url::js_abort_signal_is_aborted) != 0)
    {
        return;
    }
    // Only private storage operations follow; option getters have already run.
    let _gc = crate::gc::GcSuppressScope::new();
    target_h.with_mut_ptr(|target: *mut ObjectHeader| {
        name_h.with_const_ptr(|event_name_ptr: *const StringHeader| {
            callback_h.with_mut_ptr(|callback: *mut crate::closure::ClosureHeader| {
                let callback_ptr = callback as i64;
                let listener = boxed_ptr(callback as *mut u8);
                if !push_listener_record(target, event_name_ptr, listener, capture, once, false) {
                    return;
                }
                if let Some(signal) = signal_h.as_ref() {
                    let abort_listener = crate::closure::js_closure_alloc(
                        crate::fn_info!(event_target_abort_remove_listener, 0; with_declared(0)),
                        4,
                    );
                    crate::closure::closure_set_capture_ref(abort_listener, 0, target as i64);
                    crate::closure::closure_set_capture_ref(
                        abort_listener,
                        1,
                        event_name_ptr as i64,
                    );
                    crate::closure::closure_set_capture_ref(abort_listener, 2, callback_ptr);
                    crate::closure::js_closure_set_capture_f64(
                        abort_listener,
                        3,
                        bool_value(capture),
                    );
                    signal.with_mut_ptr(|signal| {
                        add_fresh_abort_listener(signal, boxed_ptr(abort_listener))
                    });
                }
            })
        })
    });
}

/// Append a record unless a live one has the same (callback, capture), for
/// web and node-style listeners alike (node keeps both in one list).
/// The caller suppresses collection. Returns whether a record was added.
unsafe fn push_listener_record(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    listener: f64,
    capture: bool,
    once: bool,
    node: bool,
) -> bool {
    let Some(bag) = listeners_bag(target) else {
        return false;
    };
    let Some(arr) = event_array(bag, event_name_ptr, true) else {
        return false;
    };
    for i in 0..js_array_length(arr) {
        let current = f64::from_bits(js_array_get(arr, i).bits());
        if listener_record_matches(current, listener, capture) {
            return false;
        }
    }
    append_listener_record(
        target,
        bag,
        arr,
        event_name_ptr,
        listener,
        ListenerFlags {
            capture,
            once,
            node,
        },
    );
    true
}

/// [`push_listener_record`] for an `abort` listener the runtime has just
/// allocated: it cannot duplicate a record, so the list is not scanned.
unsafe fn add_fresh_abort_listener(signal: *mut ObjectHeader, listener: f64) {
    let _gc = crate::gc::GcSuppressScope::new();
    let name = key(b"abort");
    let Some(bag) = listeners_bag(signal) else {
        return;
    };
    let Some(arr) = event_array(bag, name, true) else {
        return;
    };
    append_listener_record(
        signal,
        bag,
        arr,
        name,
        listener,
        ListenerFlags {
            capture: false,
            once: false,
            node: false,
        },
    );
}

/// The options of a listener.
struct ListenerFlags {
    capture: bool,
    once: bool,
    node: bool,
}

unsafe fn append_listener_record(
    target: *mut ObjectHeader,
    bag: *mut ObjectHeader,
    arr: *mut ArrayHeader,
    event_name_ptr: *const StringHeader,
    listener: f64,
    ListenerFlags {
        capture,
        once,
        node,
    }: ListenerFlags,
) {
    let updated = js_array_push_f64(arr, make_listener_record(listener, capture, once, node));
    if updated != arr {
        crate::map::js_map_set(
            bag.cast(),
            crate::value::js_nanbox_string(event_name_ptr as i64),
            boxed_ptr(updated),
        );
    }
    notify_message_listeners(target, event_name_ptr);
}

/// `NodeEventTarget.prototype.on/once(type, listener)`: a node-style record in
/// the target's one listener list, in registration order.
pub(crate) fn add_node_style_listener(
    target: *mut ObjectHeader,
    type_value: f64,
    listener: f64,
    once: bool,
) {
    // A function or a handleEvent object (the caller validated it).
    if !JSValue::from_bits(listener.to_bits()).is_pointer() {
        return;
    }
    let _gc = crate::gc::GcSuppressScope::new();
    let name = string_from_value(type_value);
    unsafe {
        push_listener_record(target, name, listener, false, once, true);
    }
}

/// `NodeEventTarget.prototype.off(type, listener)`: removes the matching
/// (non-capture) record, node-style or not (node's Listener.same).
pub(crate) fn remove_listener_value(target: *mut ObjectHeader, type_value: f64, listener: f64) {
    let _gc = crate::gc::GcSuppressScope::new();
    let name = string_from_value(type_value);
    unsafe {
        remove_event_listener_value_with_capture(target, name, listener, false);
        notify_message_listeners(target, name);
    }
}

/// Live listeners of a type; an `on<type>` handler slot counts only while it
/// holds a callable (node's kEvents size).
pub(crate) fn listener_count(target: *mut ObjectHeader, type_value: f64) -> usize {
    let _gc = crate::gc::GcSuppressScope::new();
    let name = string_from_value(type_value);
    let live = unsafe {
        let Some(bag) = listeners_bag(target) else {
            return 0;
        };
        let Some(arr) = event_array(bag, name, false) else {
            return 0;
        };
        (0..js_array_length(arr))
            .filter(|&i| !listener_record_removed(f64::from_bits(js_array_get(arr, i).bits())))
            .count()
    };
    let text = crate::value::boxed_text::get_string_content(type_value);
    live.saturating_sub(prototype::inert_handler_count(target, text.as_bytes()))
}

/// `eventNames()`: the types that hold records, in first-registration order.
pub(crate) fn event_names(target: *mut ObjectHeader) -> f64 {
    let keys = unsafe { listeners_bag(target) }
        .map(|bag| crate::map::js_map_keys(bag.cast()))
        .unwrap_or_else(|| js_array_alloc(0));
    boxed_ptr(keys)
}

/// `removeAllListeners(type)`: drop the type's records (all types when
/// `type` is undefined), as node deletes or clears kEvents.
pub(crate) fn remove_all_listeners(target: *mut ObjectHeader, type_value: f64) {
    let _gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let Some(bag) = listeners_bag(target) else {
            return;
        };
        let names: Vec<f64> = if is_undefined(type_value) {
            let keys = crate::map::js_map_keys(bag.cast());
            (0..js_array_length(keys))
                .map(|i| f64::from_bits(js_array_get(keys, i).bits()))
                .collect()
        } else {
            vec![crate::value::js_nanbox_string(
                string_from_value(type_value) as i64,
            )]
        };
        for name in names {
            let name_ptr = crate::value::js_get_string_pointer_unified(name) as *const StringHeader;
            if let Some(arr) = event_array(bag, name_ptr, false) {
                for i in 0..js_array_length(arr) {
                    remove_listener_record(f64::from_bits(js_array_get(arr, i).bits()));
                }
            }
            crate::map::js_map_delete(bag.cast(), name);
            notify_message_listeners(target, name_ptr);
        }
    }
}

/// Node's kHybridDispatch: the listeners of `type` in registration order;
/// node-style ones get `node_value`, the others an event made only when one
/// of them is registered. Returns whether any listener was registered.
pub(crate) fn hybrid_dispatch(
    target: *mut ObjectHeader,
    type_value: f64,
    node_value: f64,
    make_event: &dyn Fn() -> f64,
) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_h = scope.root_raw_mut_ptr(target);
    let node_value = scope.root_nanbox_f64(node_value);
    let type_h = scope.root_nanbox_f64(type_value);
    let (any, any_web) = {
        let _gc = crate::gc::GcSuppressScope::new();
        let name = string_from_value(type_h.get_nanbox_f64());
        let mut any = false;
        let mut any_web = false;
        unsafe {
            if let Some(arr) = target_h
                .with_mut_ptr(|target| listeners_bag(target))
                .and_then(|bag| event_array(bag, name, false))
            {
                for i in 0..js_array_length(arr) {
                    let record = f64::from_bits(js_array_get(arr, i).bits());
                    if !listener_record_removed(record) {
                        any = true;
                        any_web |= !listener_record_node(record);
                    }
                }
            }
        }
        (any, any_web)
    };
    if !any {
        return false;
    }
    let event = any_web.then(|| scope.root_nanbox_f64(make_event()));
    let name_h = scope.root_string_ptr(string_from_value(type_h.get_nanbox_f64()));
    unsafe {
        target_h.with_mut_ptr(|target| {
            name_h.with_const_ptr(|name| {
                dispatch_records(
                    target,
                    name,
                    event.as_ref().map(|event| event.get_nanbox_f64()),
                    Some(node_value.get_nanbox_f64()),
                )
            })
        });
    }
    true
}

/// `target.removeEventListener(type, listener)`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_event_target_remove_event_listener(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    callback_ptr: i64,
) {
    js_event_target_remove_event_listener_with_options(
        target,
        event_name_ptr,
        callback_ptr,
        undefined_value(),
    );
}

/// `target.removeEventListener(type, listener, options)`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_event_target_remove_event_listener_with_options(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    callback_ptr: i64,
    options: f64,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_raw_mut_ptr(target);
    let name = scope.root_string_ptr(event_name_ptr);
    let callback = scope.root_raw_mut_ptr(callback_ptr as *mut crate::closure::ClosureHeader);
    let capture = listener_capture(options);
    let _gc = crate::gc::GcSuppressScope::new();
    target.with_mut_ptr(|target_ptr| {
        name.with_const_ptr(|name_ptr| {
            callback.with_mut_ptr::<crate::closure::ClosureHeader, _>(|callback_ptr| {
                remove_event_listener_with_capture(
                    target_ptr,
                    name_ptr,
                    callback_ptr as i64,
                    capture,
                )
            })
        })
    });
    target.with_mut_ptr(|target_ptr| {
        name.with_const_ptr(|name_ptr| notify_message_listeners(target_ptr, name_ptr))
    });
}

/// A `message` listener added to or removed from a MessagePort references and
/// starts it, or unreferences it (node: `setupPortReferencing`).
unsafe fn notify_message_listeners(target: *mut ObjectHeader, name: *const StringHeader) {
    if name.is_null() {
        return;
    }
    let is_message = crate::node_submodules::diagnostics::decode_string_value(
        crate::value::js_nanbox_string(name as i64),
    )
    .is_some_and(|name| name == "message");
    if is_message {
        crate::messaging_hook_slots::message_listeners_changed(target);
    }
}

/// Live `message` listeners, counting the `onmessage` handler slot only while
/// it holds a callable (node's kEvents size).
pub(crate) fn message_listener_count(target: *mut ObjectHeader) -> usize {
    listener_count(target, string_value(b"message"))
}

fn event_type_ptr(event: f64) -> Option<*const StringHeader> {
    let event_ptr = value_as_ptr::<ObjectHeader>(event)?;
    let type_box = state::get(event_ptr, state::TYPE);
    let ptr = crate::value::js_get_string_pointer_unified(type_box) as *const StringHeader;
    (!ptr.is_null()).then_some(ptr)
}

// The caller suppresses collection while these private storage pointers are borrowed.
unsafe fn compact_removed_listeners(target: *mut ObjectHeader, name: *const StringHeader) {
    let Some(bag) = value_as_ptr::<ObjectHeader>(state::get(target, state::LISTENERS)) else {
        return;
    };
    let Some(array) = event_array(bag, name, false) else {
        return;
    };
    if !(0..js_array_length(array))
        .any(|i| listener_record_removed(f64::from_bits(js_array_get(array, i).bits())))
    {
        return;
    }
    let mut live = js_array_alloc(0);
    for i in 0..js_array_length(array) {
        let record = f64::from_bits(js_array_get(array, i).bits());
        if !listener_record_removed(record) {
            live = js_array_push_f64(live, record);
        }
    }
    store_event_array(bag, name, live);
}

/// `target.dispatchEvent(event)`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_event_target_dispatch_event(
    target: *mut ObjectHeader,
    event: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_h = scope.root_raw_mut_ptr(target);
    let event_h = scope.root_nanbox_f64(event);
    if !target_h.with_const_ptr::<ObjectHeader, _>(|target| is_event_target(target)) {
        return bool_value(true);
    }
    let Some(event_ptr) = value_as_ptr::<ObjectHeader>(event_h.get_nanbox_f64()) else {
        if is_undefined(event_h.get_nanbox_f64()) {
            throw_missing_arg("event");
        }
        throw_invalid_event(event_h.get_nanbox_f64());
    };
    if !is_event_instance(event_ptr) {
        throw_invalid_event(event_h.get_nanbox_f64());
    }
    let event_ptr = value_as_ptr::<ObjectHeader>(event_h.get_nanbox_f64()).unwrap();
    if event_bool_field(event_ptr, state::DISPATCHED) {
        let name = crate::value::boxed_text::get_string_content(state::get(event_ptr, state::TYPE));
        crate::fs::validate::throw_error_with_code(
            &format!("The event \"{name}\" is already being dispatched"),
            "ERR_EVENT_RECURSION",
        );
    }
    let Some(event_name) = event_type_ptr(event_h.get_nanbox_f64()) else {
        return bool_value(true);
    };
    target_h.with_mut_ptr(|target| {
        dispatch_records(target, event_name, Some(event_h.get_nanbox_f64()), None)
    });
    bool_value(
        !(event_bool_field(
            crate::value::js_nanbox_get_pointer(event_h.get_nanbox_f64()) as *mut ObjectHeader,
            state::CANCELABLE,
        ) && event_bool_field(
            crate::value::js_nanbox_get_pointer(event_h.get_nanbox_f64()) as *mut ObjectHeader,
            state::DEFAULT_PREVENTED,
        )),
    )
}

// R-HELD (ii): it calls the members of these held keys; a realm body that
// reaches it declares a call of one of them (`perry-gc-effects held`).
crate::realm_decl! { dispatch = { islot(listeners) | islot(nodelisteners) | islot(onabort) | islot(onmessage) | islot(onmessageerror) } }
/// Run the listeners of one type in registration order. With an event it is
/// marked target/dispatched for the run; node-style records get `node_value`
/// (the event when there is none). A thrown listener error is rethrown after.
#[inline(never)]
unsafe fn dispatch_records(
    target: *mut ObjectHeader,
    event_name: *const StringHeader,
    event: Option<f64>,
    node_value: Option<f64>,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_h = scope.root_raw_mut_ptr(target);
    let name_h = scope.root_string_ptr(event_name);
    let event_h = event.map(|event| scope.root_nanbox_f64(event));
    let node_value = node_value.map(|value| scope.root_nanbox_f64(value));
    let event_object = |event: &crate::gc::RuntimeHandle<'_>| {
        crate::value::js_nanbox_get_pointer(event.get_nanbox_f64()) as *mut ObjectHeader
    };
    if let Some(event) = event_h.as_ref() {
        set_event_field(
            event_object(event),
            state::TARGET,
            target_h.with_mut_ptr::<ObjectHeader, _>(boxed_ptr),
        );
        set_event_field(event_object(event), state::DISPATCHED, bool_value(true));
    }
    let mut result = Ok(());
    // Native callback checkpoints must not report errors inside this dispatch.
    crate::node_submodules::diagnostics::suppress_uncaught_drain(|| {
        result = crate::exception::catch_thrown(|| {
            // Outlives the walk below: a listener can remove a later record,
            // which then nothing else holds.
            let mut callbacks_keep = crate::gc::RootedSlice::new();
            let callbacks = {
                let _gc = crate::gc::GcSuppressScope::new();
                let mut callbacks = Vec::new();
                let bag = value_as_ptr::<ObjectHeader>(target_h.with_mut_ptr::<ObjectHeader, _>(
                    |target_h_ptr| state::get(target_h_ptr, state::LISTENERS),
                ));
                if let Some(arr) = bag.and_then(|bag| {
                    name_h.with_const_ptr(|name_h_ptr| event_array(bag, name_h_ptr, false))
                }) {
                    for i in 0..js_array_length(arr) {
                        let record = f64::from_bits(js_array_get(arr, i).bits());
                        if !listener_record_removed(record) {
                            callbacks.push((
                                scope.root_nanbox_f64(record).held(&mut callbacks_keep),
                                scope
                                    .root_nanbox_f64(listener_record_callback(record))
                                    .held(&mut callbacks_keep),
                                listener_record_once(record),
                                listener_record_node(record),
                            ));
                        }
                    }
                }
                callbacks
            };
            for (record, callback, once, node) in callbacks {
                {
                    let _gc = crate::gc::GcSuppressScope::new();
                    if listener_record_removed(record.get_nanbox_f64()) {
                        continue;
                    }
                    // The snapshot and live array share record identity, even after remove/re-add.
                    if once {
                        remove_listener_record(record.get_nanbox_f64());
                    }
                }
                // node removes a once listener (and recounts the port's
                // references) before calling it.
                if once {
                    target_h.with_mut_ptr::<ObjectHeader, _>(|target| {
                        name_h.with_const_ptr::<StringHeader, _>(|name| {
                            notify_message_listeners(target, name)
                        })
                    });
                }
                let invocation = crate::exception::catch_thrown(|| {
                    let listener = callback.get_nanbox_f64();
                    let (function, receiver) = if crate::proxy::is_callable_function(listener) {
                        (
                            listener,
                            target_h.with_mut_ptr::<ObjectHeader, _>(|target_h_ptr| {
                                boxed_ptr(target_h_ptr)
                            }),
                        )
                    } else if value_as_ptr::<ObjectHeader>(listener).is_some() {
                        let name = key(b"handleEvent");
                        let function = scope.root_nanbox_f64(js_object_get_field_by_name_f64(
                            value_as_ptr::<ObjectHeader>(callback.get_nanbox_f64()).unwrap(),
                            name,
                        ));
                        if !crate::proxy::is_callable_function(function.get_nanbox_f64()) {
                            return;
                        }
                        (function.get_nanbox_f64(), callback.get_nanbox_f64())
                    } else {
                        return;
                    };
                    let function = scope.root_nanbox_f64(function);
                    let receiver = scope.root_nanbox_f64(receiver);
                    let arg = if node {
                        node_value.as_ref().or(event_h.as_ref())
                    } else {
                        event_h.as_ref()
                    };
                    let args = [arg.map_or_else(undefined_value, |arg| arg.get_nanbox_f64())];
                    crate::closure::js_native_call_value(
                        function.get_nanbox_f64(),
                        crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
                        args.as_ptr(),
                        1,
                    );
                });
                if let Err(error) = invocation {
                    crate::node_submodules::diagnostics::schedule_uncaught(
                        crate::node_submodules::diagnostics::UncaughtError::Caught(error),
                    );
                }
                if event_h.as_ref().is_some_and(|event| {
                    event_bool_field(event_object(event), state::IMMEDIATE_STOPPED)
                }) {
                    break;
                }
            }
        });
        undefined_value()
    });
    let error = result.err().map(|caught| caught.root(&scope));
    {
        let _gc = crate::gc::GcSuppressScope::new();
        target_h.with_mut_ptr::<ObjectHeader, _>(|target| {
            name_h
                .with_const_ptr::<StringHeader, _>(|name| compact_removed_listeners(target, name));
        });
    }
    if let Some(event) = event_h.as_ref() {
        set_event_field(event_object(event), state::DISPATCHED, bool_value(false));
    }
    if let Some(error) = error {
        crate::exception::rethrow_caught(error.caught());
    }
}

/// Runtime predicate used by the Node `events` module helpers.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_event_target_is_event_target(
    target: *const ObjectHeader,
) -> i32 {
    if is_event_target(target) { 1 } else { 0 }
}

/// `events.getEventListeners(target, type)` for EventTarget receivers.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_event_target_get_event_listeners(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
) -> *mut ArrayHeader {
    // Only unreachable private records are read; no user callback can run.
    let _gc = crate::gc::GcSuppressScope::new();
    let out = js_array_alloc(0);
    let Some(bag) = listeners_bag(target) else {
        return out;
    };
    let Some(arr) = event_array(bag, event_name_ptr, false) else {
        return out;
    };
    let len = js_array_length(arr);
    let mut result = out;
    for i in 0..len {
        let current = js_array_get(arr, i);
        if listener_record_removed(f64::from_bits(current.bits())) {
            continue;
        }
        result = js_array_push_f64(
            result,
            listener_record_callback(f64::from_bits(current.bits())),
        );
    }
    result
}

/// `events.getMaxListeners(target)` for EventTarget receivers.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_event_target_get_max_listeners(
    target: *mut ObjectHeader,
) -> f64 {
    if !is_event_target(target) {
        return 10.0;
    }
    let value = state::get(target, state::MAX_LISTENERS);
    if JSValue::from_bits(value.to_bits()).is_number() {
        value
    } else {
        10.0
    }
}

/// `events.setMaxListeners(n, target)` for EventTarget receivers.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_event_target_set_max_listeners(
    target: *mut ObjectHeader,
    n: f64,
) -> i32 {
    if !is_event_target(target) {
        return 0;
    }
    state::set(target, state::MAX_LISTENERS, n);
    1
}

/// Brand-check the receiver of a shared EventTarget method.
unsafe fn bound_event_target(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(this.as_f64());
    if let Some(target) = value_as_ptr::<ObjectHeader>(receiver.get_nanbox_f64())
        && is_event_target(target)
    {
        return value_as_ptr::<ObjectHeader>(receiver.get_nanbox_f64()).unwrap();
    }
    crate::fs::validate::throw_type_error_with_code(
        "Value of \"this\" must be of type EventTarget",
        "ERR_INVALID_THIS",
    )
}

fn event_proto_receiver(this: crate::closure::JsThis) -> *mut ObjectHeader {
    let receiver = this.as_f64();
    if let Some(event) = value_as_ptr::<ObjectHeader>(receiver) {
        let valid = unsafe {
            crate::value::addr_class::try_read_tracked_gc_header(event as usize)
                .is_some_and(|h| crate::gc_type_is_object!(h.as_ref().obj_type))
        };
        if valid && is_event_instance(event) {
            return event;
        }
    }
    let msg = b"Value of this must be an Event";
    let text = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(text))
}

extern "C" fn event_proto_prevent_default_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    event_proto_receiver(this);
    event_prevent_default_thunk(closure, this)
}

extern "C" fn event_proto_stop_propagation_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    event_proto_receiver(this);
    event_stop_propagation_thunk(closure, this)
}

extern "C" fn event_proto_stop_immediate_propagation_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    event_proto_receiver(this);
    event_stop_immediate_propagation_thunk(closure, this)
}

extern "C" fn event_proto_init_event_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event_type: f64,
    bubbles: f64,
    cancelable: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_raw_mut_ptr(event_proto_receiver(this));
    let event_type = scope.root_nanbox_f64(event_type);
    if event.with_mut_ptr(|ptr| event_bool_field(ptr, state::DISPATCHED)) {
        return undefined_value();
    }
    let type_string = scope.root_string_ptr(string_from_value(event_type.get_nanbox_f64()));
    let type_value =
        type_string.with_const_ptr::<StringHeader, _>(|p| crate::value::js_nanbox_string(p as i64));
    event.with_mut_ptr::<ObjectHeader, _>(|event| set_event_field(event, state::TYPE, type_value));
    event.with_mut_ptr::<ObjectHeader, _>(|event| {
        set_event_field(
            event,
            state::BUBBLES,
            bool_value(crate::value::js_is_truthy(bubbles) != 0),
        )
    });
    event.with_mut_ptr::<ObjectHeader, _>(|event| {
        set_event_field(
            event,
            state::CANCELABLE,
            bool_value(crate::value::js_is_truthy(cancelable) != 0),
        )
    });
    event.with_mut_ptr::<ObjectHeader, _>(|event| {
        set_event_field(event, state::DEFAULT_PREVENTED, bool_value(false))
    });
    undefined_value()
}

extern "C" fn event_proto_composed_path_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_raw_mut_ptr(event_proto_receiver(this));
    let current = event.with_mut_ptr(|ptr| {
        if event_bool_field(ptr, state::DISPATCHED) {
            state::get(ptr, state::TARGET)
        } else {
            null_value()
        }
    });
    let current = scope.root_nanbox_f64(current);
    let result = js_array_alloc(0);
    let result = if JSValue::from_bits(current.get_nanbox_f64().to_bits()).is_null() {
        result
    } else {
        js_array_push_f64(result, current.get_nanbox_f64())
    };
    boxed_ptr(result)
}

/// Install the WebIDL method values on EventTarget and Event prototypes.
/// CustomEvent inherits Event's methods through its prototype link.
pub(crate) fn install_web_event_proto_methods(name: &str, proto_obj: *mut ObjectHeader) {
    prototype::install(name, proto_obj);
}

/// Shared body of the add/remove listener thunks. `string_from_value` can
/// allocate (a non-string `type` is coerced), so the receiver and the value
/// arguments are rooted across it and re-read afterwards.
unsafe fn bound_listener_call(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event_type: f64,
    listener: f64,
    options: f64,
    add: bool,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target_handle = scope.root_raw_mut_ptr(bound_event_target(closure, this));
    // Node ignores a nullish listener (warning when added) and rejects a
    // non-object one.
    if !crate::validators::validate_event_listener(listener, add) {
        return undefined_value();
    }
    let listener_handle = scope.root_nanbox_f64(listener);
    let options_handle = scope.root_nanbox_f64(options);

    let name_handle = scope.root_string_ptr(string_from_value(event_type));

    let callback_ptr = crate::value::js_nanbox_get_pointer(listener_handle.get_nanbox_f64());
    let options = options_handle.get_nanbox_f64();
    target_handle.with_mut_ptr(|target: *mut ObjectHeader| {
        name_handle.with_const_ptr(|name: *const StringHeader| {
            if add {
                js_event_target_add_event_listener_with_options(
                    target,
                    name,
                    callback_ptr,
                    options,
                );
            } else {
                js_event_target_remove_event_listener_with_options(
                    target,
                    name,
                    callback_ptr,
                    options,
                );
            }
        })
    });
    undefined_value()
}

extern "C" fn event_target_add_event_listener_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event_type: f64,
    listener: f64,
    options: f64,
) -> f64 {
    unsafe { bound_listener_call(closure, this, event_type, listener, options, true) }
}

extern "C" fn event_target_remove_event_listener_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event_type: f64,
    listener: f64,
    options: f64,
) -> f64 {
    unsafe { bound_listener_call(closure, this, event_type, listener, options, false) }
}

extern "C" fn event_target_dispatch_event_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
) -> f64 {
    unsafe { js_event_target_dispatch_event(bound_event_target(closure, this), event) }
}

/// Class identity, including declared subclasses; never a property/name probe.
pub(crate) fn native_class_name(mut class: u32) -> Option<&'static str> {
    for _ in 0..64 {
        let name = match class {
            crate::native_class_ids::ABORT_CONTROLLER => Some("AbortController"),
            crate::native_class_ids::ABORT_SIGNAL => Some("AbortSignal"),
            CLASS_ID_EVENT => Some("Event"),
            CLASS_ID_CUSTOM_EVENT => Some("CustomEvent"),
            CLASS_ID_DOM_EXCEPTION => Some("DOMException"),
            CLASS_ID_EVENT_TARGET => Some("EventTarget"),
            _ => None,
        };
        if name.is_some() {
            return name;
        }
        match crate::object::get_parent_class_id(class) {
            Some(parent) if parent != 0 && parent != class => class = parent,
            _ => return None,
        }
    }
    None
}

pub(crate) fn note_constructed() {
    if crate::hot_diag::receiver_repr_on() {
        crate::hot_diag::receiver_repr_note_constructed(
            crate::hot_diag::ReceiverReprFamily::EventTarget,
        );
    }
}

#[cfg(test)]
pub(crate) mod honest_tests;

/// Initialize the native base through super(), retaining the derived shape
/// and prototype. Merely creating a class host does not run this constructor.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_target_subclass_init(this: f64, kind: u32) -> f64 {
    if kind == 2 {
        prototype::throw_receiver("AbortSignal");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner =
        scope.root_raw_mut_ptr(value_as_ptr::<ObjectHeader>(this).expect("native super receiver"));
    let class = owner.with_const_ptr::<ObjectHeader, _>(|ptr| unsafe { (*ptr).class_id });
    let proto = crate::object::class_decl_prototype_value(class);
    owner.with_mut_ptr::<ObjectHeader, _>(|ptr| {
        crate::object::prototype_chain::object_link_class_default_prototype(
            ptr as usize,
            proto.to_bits(),
        )
    });
    owner.with_mut_ptr(|owner| {
        if kind == 0 {
            state::initialize_target(owner, false);
        } else {
            state::set(owner, state::CONTROLLER_SIGNAL, undefined_value());
        }
    });
    undefined_value()
}

#[used(compiler)]
static KEEP_JS_EVENT_TARGET_SUBCLASS_INIT: extern "C" fn(f64, u32) -> f64 =
    js_event_target_subclass_init;

pub(crate) mod abort;
