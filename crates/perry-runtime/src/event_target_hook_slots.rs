//! Installer-selected Web events, abort objects and DOMException operations.
use crate::array::ArrayHeader;
use crate::feature_hooks::Hook;
use crate::object::ObjectHeader;
use crate::string::StringHeader;
static ABORT_DOM_EXCEPTION_VALUE: Hook<fn() -> f64> = Hook::empty();
pub(crate) fn abort_dom_exception_value() -> f64 {
    ABORT_DOM_EXCEPTION_VALUE
        .get()
        .map_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED), |run| run())
}
static INSTALL_WEB_EVENT_PROTO_METHODS: Hook<fn(&str, *mut ObjectHeader) -> ()> = Hook::empty();
pub(crate) fn install_web_event_proto_methods(name: &str, proto_obj: *mut ObjectHeader) {
    INSTALL_WEB_EVENT_PROTO_METHODS
        .get()
        .map_or((), |run| run(name, proto_obj))
}
static IS_DOM_EXCEPTION_ERROR: Hook<fn(*const crate::error::ErrorHeader) -> bool> = Hook::empty();
pub(crate) fn is_dom_exception_error(err: *const crate::error::ErrorHeader) -> bool {
    IS_DOM_EXCEPTION_ERROR.get().is_some_and(|run| run(err))
}
static IS_DOM_EXCEPTION_OBJECT: Hook<fn(*const ObjectHeader) -> bool> = Hook::empty();
pub(crate) fn is_dom_exception_object(obj: *const ObjectHeader) -> bool {
    IS_DOM_EXCEPTION_OBJECT.get().is_some_and(|run| run(obj))
}
static CONSTRUCT_MESSAGE_EVENT: Hook<fn(&[f64]) -> f64> = Hook::empty();
pub(crate) fn construct_message_event(args: &[f64]) -> f64 {
    CONSTRUCT_MESSAGE_EVENT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(args),
    )
}
static CONSTRUCT_CLOSE_EVENT: Hook<fn(&[f64]) -> f64> = Hook::empty();
pub(crate) fn construct_close_event(args: &[f64]) -> f64 {
    CONSTRUCT_CLOSE_EVENT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(args),
    )
}
static CONSTRUCT_ERROR_EVENT: Hook<fn(&[f64]) -> f64> = Hook::empty();
pub(crate) fn construct_error_event(args: &[f64]) -> f64 {
    CONSTRUCT_ERROR_EVENT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(args),
    )
}
static ERROR_EVENT: Hook<fn() -> f64> = Hook::empty();
/// The `error` event a WebSocket dispatches when its connection fails.
pub fn error_event() -> f64 {
    ERROR_EVENT
        .get()
        .map_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED), |run| run())
}
static CLOSE_EVENT: Hook<fn(bool, u16, f64) -> f64> = Hook::empty();
/// The `close` event a WebSocket dispatches.
pub fn close_event(was_clean: bool, code: u16, reason: f64) -> f64 {
    CLOSE_EVENT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(was_clean, code, reason),
    )
}
static MESSAGE_EVENT: Hook<fn(f64) -> f64> = Hook::empty();
pub fn message_event(data: f64) -> f64 {
    MESSAGE_EVENT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(data),
    )
}
static MESSAGE_EVENT_WITH_PORTS: Hook<fn(&str, f64, f64) -> f64> = Hook::empty();
pub fn message_event_with_ports(data: f64, ports: f64) -> f64 {
    named_message_event("message", data, ports)
}
pub fn named_message_event(name: &str, data: f64, ports: f64) -> f64 {
    MESSAGE_EVENT_WITH_PORTS.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(name, data, ports),
    )
}
static NODE_MESSAGE_EVENT: Hook<fn(&str, f64, f64) -> f64> = Hook::empty();
pub fn node_message_event(data: f64, ports: Option<f64>) -> f64 {
    named_node_message_event(
        "message",
        data,
        ports.unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED)),
    )
}
pub fn named_node_message_event(name: &str, data: f64, ports: f64) -> f64 {
    NODE_MESSAGE_EVENT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(name, data, ports),
    )
}
static MESSAGE_DISPATCH_STATE: Hook<fn(f64, f64, bool) -> bool> = Hook::empty();
/// Keep the existing listener queue, but use canonical Event dispatch state.
/// The runtime trap restores state even with panic=abort foreign exceptions.
pub fn with_message_event_dispatch(event: f64, target: f64, call: impl FnOnce()) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_nanbox_f64(event);
    let target = scope.root_nanbox_f64(target);
    if let Some(run) = MESSAGE_DISPATCH_STATE.get()
        && !run(event.get_nanbox_f64(), target.get_nanbox_f64(), true)
    {
        return;
    }
    let result = crate::exception::catch_thrown(call);
    let error = result.err().map(|caught| caught.root(&scope));
    if let Some(run) = MESSAGE_DISPATCH_STATE.get() {
        run(event.get_nanbox_f64(), target.get_nanbox_f64(), false);
    }
    if let Some(error) = error {
        crate::exception::rethrow_caught(error.caught());
    }
}
static JS_CUSTOM_EVENT_NEW: Hook<extern "C" fn(f64, f64, u32) -> *mut ObjectHeader> = Hook::empty();
pub(crate) extern "C" fn js_custom_event_new(
    type_value: f64,
    options: f64,
    argc: u32,
) -> *mut ObjectHeader {
    JS_CUSTOM_EVENT_NEW
        .get()
        .map_or(std::ptr::null_mut(), |run| run(type_value, options, argc))
}
static JS_DOM_EXCEPTION_NEW: Hook<extern "C" fn(f64, f64) -> *mut crate::error::ErrorHeader> =
    Hook::empty();
pub extern "C" fn js_dom_exception_new(message: f64, name: f64) -> *mut crate::error::ErrorHeader {
    JS_DOM_EXCEPTION_NEW
        .get()
        .map_or(std::ptr::null_mut(), |run| run(message, name))
}
static JS_DOM_EXCEPTION_SUBCLASS_INIT: Hook<extern "C" fn(f64, f64, f64) -> f64> = Hook::empty();
pub(crate) extern "C" fn js_dom_exception_subclass_init(
    this_value: f64,
    message: f64,
    name: f64,
) -> f64 {
    JS_DOM_EXCEPTION_SUBCLASS_INIT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(this_value, message, name),
    )
}
static JS_EVENT_NEW: Hook<extern "C" fn(f64, f64, u32) -> *mut ObjectHeader> = Hook::empty();
pub extern "C" fn js_event_new(type_value: f64, options: f64, argc: u32) -> *mut ObjectHeader {
    JS_EVENT_NEW
        .get()
        .map_or(std::ptr::null_mut(), |run| run(type_value, options, argc))
}
static JS_EVENT_SUBCLASS_INIT: Hook<extern "C" fn(f64, f64, f64, u32, u32) -> f64> = Hook::empty();
pub(crate) extern "C" fn js_event_subclass_init(
    this_value: f64,
    type_value: f64,
    options: f64,
    argc: u32,
    is_custom: u32,
) -> f64 {
    JS_EVENT_SUBCLASS_INIT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(this_value, type_value, options, argc, is_custom),
    )
}
static JS_EVENT_TARGET_ADD_EVENT_LISTENER: Hook<
    unsafe extern "C" fn(*mut ObjectHeader, *const StringHeader, i64) -> (),
> = Hook::empty();
/// # Safety
/// `target` and `event_name_ptr` must be live, and `callback_ptr` a live closure or object.
pub unsafe extern "C" fn js_event_target_add_event_listener(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    callback_ptr: i64,
) {
    JS_EVENT_TARGET_ADD_EVENT_LISTENER
        .get()
        .map_or((), |run| unsafe {
            run(target, event_name_ptr, callback_ptr)
        })
}
static JS_EVENT_TARGET_GET_EVENT_LISTENERS: Hook<
    unsafe extern "C" fn(*mut ObjectHeader, *const StringHeader) -> *mut ArrayHeader,
> = Hook::empty();
/// # Safety
/// `target` and `event_name_ptr` must be null or live.
pub unsafe extern "C" fn js_event_target_get_event_listeners(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
) -> *mut ArrayHeader {
    JS_EVENT_TARGET_GET_EVENT_LISTENERS
        .get()
        .map_or(std::ptr::null_mut(), |run| unsafe {
            run(target, event_name_ptr)
        })
}
static JS_EVENT_TARGET_GET_MAX_LISTENERS: Hook<unsafe extern "C" fn(*mut ObjectHeader) -> f64> =
    Hook::empty();
/// # Safety
/// `target` must be null or live.
pub unsafe extern "C" fn js_event_target_get_max_listeners(target: *mut ObjectHeader) -> f64 {
    JS_EVENT_TARGET_GET_MAX_LISTENERS.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| unsafe { run(target) },
    )
}
static JS_EVENT_TARGET_IS_EVENT_TARGET: Hook<unsafe extern "C" fn(*const ObjectHeader) -> i32> =
    Hook::empty();
/// # Safety
/// `target` must be null or a live object.
pub unsafe extern "C" fn js_event_target_is_event_target(target: *const ObjectHeader) -> i32 {
    JS_EVENT_TARGET_IS_EVENT_TARGET
        .get()
        .map_or(0, |run| unsafe { run(target) })
}
static INITIALIZE_TARGET: Hook<fn(*mut ObjectHeader, bool)> = Hook::empty();
pub fn initialize_target(target: *mut ObjectHeader, signal: bool) {
    if let Some(run) = INITIALIZE_TARGET.get() {
        run(target, signal);
    }
}
static DISPATCH_EVENT: Hook<unsafe extern "C" fn(*mut ObjectHeader, f64) -> f64> = Hook::empty();
/// # Safety
/// `event` must be a live JavaScript value, and `target` must be null or live.
pub unsafe fn dispatch_event(target: *mut ObjectHeader, event: f64) -> f64 {
    DISPATCH_EVENT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_TRUE),
        |run| unsafe { run(target, event) },
    )
}
static JS_EVENT_TARGET_NEW: Hook<extern "C" fn() -> *mut ObjectHeader> = Hook::empty();
pub(crate) extern "C" fn js_event_target_new() -> *mut ObjectHeader {
    JS_EVENT_TARGET_NEW
        .get()
        .map_or(std::ptr::null_mut(), |run| run())
}
static JS_EVENT_TARGET_REMOVE_EVENT_LISTENER: Hook<
    unsafe extern "C" fn(*mut ObjectHeader, *const StringHeader, i64) -> (),
> = Hook::empty();
/// # Safety
/// `target` and `event_name_ptr` must be live, and `callback_ptr` a live closure or object.
pub unsafe extern "C" fn js_event_target_remove_event_listener(
    target: *mut ObjectHeader,
    event_name_ptr: *const StringHeader,
    callback_ptr: i64,
) {
    JS_EVENT_TARGET_REMOVE_EVENT_LISTENER
        .get()
        .map_or((), |run| unsafe {
            run(target, event_name_ptr, callback_ptr)
        })
}
static JS_EVENT_TARGET_SET_MAX_LISTENERS: Hook<
    unsafe extern "C" fn(*mut ObjectHeader, f64) -> i32,
> = Hook::empty();
/// # Safety
/// `n` must be a live JavaScript value, and `target` must be null or live.
pub unsafe extern "C" fn js_event_target_set_max_listeners(
    target: *mut ObjectHeader,
    n: f64,
) -> i32 {
    JS_EVENT_TARGET_SET_MAX_LISTENERS
        .get()
        .map_or(0, |run| unsafe { run(target, n) })
}
static JS_EVENT_TARGET_SUBCLASS_INIT: Hook<extern "C" fn(f64, u32) -> f64> = Hook::empty();
pub(crate) extern "C" fn js_event_target_subclass_init(this: f64, kind: u32) -> f64 {
    JS_EVENT_TARGET_SUBCLASS_INIT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(this, kind),
    )
}
static NATIVE_CLASS_NAME: Hook<fn(u32) -> Option<&'static str>> = Hook::empty();
pub(crate) fn native_class_name(class: u32) -> Option<&'static str> {
    NATIVE_CLASS_NAME.get().and_then(|run| run(class))
}
static ABORT_SIGNAL_PTR_FROM_VALUE: Hook<fn(f64) -> Option<*mut ObjectHeader>> = Hook::empty();
pub(crate) fn abort_signal_ptr_from_value(value: f64) -> Option<*mut ObjectHeader> {
    ABORT_SIGNAL_PTR_FROM_VALUE.get().and_then(|run| run(value))
}
static IS_ABORT_SIGNAL_VALUE: Hook<fn(f64) -> bool> = Hook::empty();
pub(crate) fn is_abort_signal_value(value: f64) -> bool {
    IS_ABORT_SIGNAL_VALUE.get().is_some_and(|run| run(value))
}
static JS_ABORT_CONTROLLER_NEW: Hook<extern "C" fn() -> *mut ObjectHeader> = Hook::empty();
pub extern "C" fn js_abort_controller_new() -> *mut ObjectHeader {
    JS_ABORT_CONTROLLER_NEW
        .get()
        .map_or(std::ptr::null_mut(), |run| run())
}
static JS_ABORT_CONTROLLER_SIGNAL: Hook<extern "C" fn(*mut ObjectHeader) -> *mut ObjectHeader> =
    Hook::empty();
pub extern "C" fn js_abort_controller_signal(controller: *mut ObjectHeader) -> *mut ObjectHeader {
    JS_ABORT_CONTROLLER_SIGNAL
        .get()
        .map_or(std::ptr::null_mut(), |run| run(controller))
}
static JS_ABORT_ERROR_VALUE: Hook<extern "C" fn() -> f64> = Hook::empty();
pub extern "C" fn js_abort_error_value() -> f64 {
    JS_ABORT_ERROR_VALUE
        .get()
        .map_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED), |run| run())
}
static JS_ABORT_SIGNAL_ABORT: Hook<extern "C" fn(f64) -> *mut ObjectHeader> = Hook::empty();
pub(crate) extern "C" fn js_abort_signal_abort(reason: f64) -> *mut ObjectHeader {
    JS_ABORT_SIGNAL_ABORT
        .get()
        .map_or(std::ptr::null_mut(), |run| run(reason))
}
static JS_ABORT_SIGNAL_ADD_LISTENER: Hook<extern "C" fn(*mut ObjectHeader, f64, f64) -> ()> =
    Hook::empty();
pub extern "C" fn js_abort_signal_add_listener(
    signal: *mut ObjectHeader,
    event_type: f64,
    listener: f64,
) {
    JS_ABORT_SIGNAL_ADD_LISTENER
        .get()
        .map_or((), |run| run(signal, event_type, listener))
}
static JS_ABORT_SIGNAL_ANY: Hook<extern "C" fn(f64) -> *mut ObjectHeader> = Hook::empty();
pub(crate) extern "C" fn js_abort_signal_any(signals: f64) -> *mut ObjectHeader {
    JS_ABORT_SIGNAL_ANY
        .get()
        .map_or(std::ptr::null_mut(), |run| run(signals))
}
static JS_ABORT_SIGNAL_REASON: Hook<extern "C" fn(*mut ObjectHeader) -> f64> = Hook::empty();
/// An aborted signal's `reason` (`undefined` before it aborts).
pub extern "C" fn js_abort_signal_reason(signal: *mut ObjectHeader) -> f64 {
    JS_ABORT_SIGNAL_REASON.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(signal),
    )
}
static JS_ABORT_SIGNAL_IS_ABORTED: Hook<extern "C" fn(*mut ObjectHeader) -> i32> = Hook::empty();
pub extern "C" fn js_abort_signal_is_aborted(signal: *mut ObjectHeader) -> i32 {
    JS_ABORT_SIGNAL_IS_ABORTED
        .get()
        .map_or(0, |run| run(signal))
}
static JS_ABORT_SIGNAL_LISTENER_COUNT: Hook<extern "C" fn(*mut ObjectHeader) -> f64> =
    Hook::empty();
pub extern "C" fn js_abort_signal_listener_count(signal: *mut ObjectHeader) -> f64 {
    JS_ABORT_SIGNAL_LISTENER_COUNT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(signal),
    )
}
static JS_ABORT_SIGNAL_LISTENERS_COPY: Hook<
    extern "C" fn(*mut ObjectHeader) -> *mut crate::array::ArrayHeader,
> = Hook::empty();
pub extern "C" fn js_abort_signal_listeners_copy(
    signal: *mut ObjectHeader,
) -> *mut crate::array::ArrayHeader {
    JS_ABORT_SIGNAL_LISTENERS_COPY
        .get()
        .map_or(std::ptr::null_mut(), |run| run(signal))
}
static JS_ABORT_SIGNAL_REMOVE_LISTENER: Hook<extern "C" fn(*mut ObjectHeader, f64, f64) -> ()> =
    Hook::empty();
pub extern "C" fn js_abort_signal_remove_listener(
    signal: *mut ObjectHeader,
    event_type: f64,
    listener: f64,
) {
    JS_ABORT_SIGNAL_REMOVE_LISTENER
        .get()
        .map_or((), |run| run(signal, event_type, listener))
}
static JS_ABORT_SIGNAL_RESOLVE_PTR: Hook<extern "C" fn(f64) -> *mut ObjectHeader> = Hook::empty();
pub extern "C" fn js_abort_signal_resolve_ptr(value: f64) -> *mut ObjectHeader {
    JS_ABORT_SIGNAL_RESOLVE_PTR
        .get()
        .map_or(std::ptr::null_mut(), |run| run(value))
}
static JS_ABORT_SIGNAL_TIMEOUT: Hook<extern "C" fn(f64) -> *mut ObjectHeader> = Hook::empty();
pub(crate) extern "C" fn js_abort_signal_timeout(ms: f64) -> *mut ObjectHeader {
    JS_ABORT_SIGNAL_TIMEOUT
        .get()
        .map_or(std::ptr::null_mut(), |run| run(ms))
}
static PROTOTYPE_INSTALL_CONSTRUCTOR_CONSTANTS: Hook<fn(&str, *mut ObjectHeader) -> ()> =
    Hook::empty();
pub(crate) fn prototype_install_constructor_constants(name: &str, constructor: *mut ObjectHeader) {
    PROTOTYPE_INSTALL_CONSTRUCTOR_CONSTANTS
        .get()
        .map_or((), |run| run(name, constructor))
}
static STATE_TRANSFER_FAMILY: Hook<fn(*mut ObjectHeader) -> Option<&'static str>> = Hook::empty();
pub(crate) fn state_transfer_family(owner: *mut ObjectHeader) -> Option<&'static str> {
    STATE_TRANSFER_FAMILY.get().and_then(|run| run(owner))
}
static REGISTER_ROOTS: Hook<fn()> = Hook::empty();
pub(crate) fn register_installed_roots() {
    if let Some(register) = REGISTER_ROOTS.peek() {
        register();
    }
}
fn register_roots() {
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "crate::event_target::state::scan_roots",
        crate::event_target::state::scan_roots,
    );
}

static MESSAGE_LISTENER_COUNT: Hook<fn(*mut ObjectHeader) -> usize> = Hook::empty();
/// Live `message` listeners of an EventTarget (0 when EventTarget is not installed).
pub fn message_listener_count(target: *mut ObjectHeader) -> usize {
    MESSAGE_LISTENER_COUNT.get().map_or(0, |run| run(target))
}
// NodeEventTarget over the one EventTarget listener list (node-style records).
static ADD_NODE_STYLE_LISTENER: Hook<fn(*mut ObjectHeader, f64, f64, bool)> = Hook::empty();
pub fn add_node_style_listener(
    target: *mut ObjectHeader,
    type_value: f64,
    listener: f64,
    once: bool,
) {
    if let Some(run) = ADD_NODE_STYLE_LISTENER.get() {
        run(target, type_value, listener, once);
    }
}
static REMOVE_LISTENER_VALUE: Hook<fn(*mut ObjectHeader, f64, f64)> = Hook::empty();
pub fn remove_listener_value(target: *mut ObjectHeader, type_value: f64, listener: f64) {
    if let Some(run) = REMOVE_LISTENER_VALUE.get() {
        run(target, type_value, listener);
    }
}
static LISTENER_COUNT: Hook<fn(*mut ObjectHeader, f64) -> usize> = Hook::empty();
pub fn listener_count(target: *mut ObjectHeader, type_value: f64) -> usize {
    LISTENER_COUNT
        .get()
        .map_or(0, |run| run(target, type_value))
}
static EVENT_NAMES: Hook<fn(*mut ObjectHeader) -> f64> = Hook::empty();
pub fn event_names(target: *mut ObjectHeader) -> f64 {
    EVENT_NAMES.get().map_or_else(
        || crate::value::js_nanbox_pointer(crate::array::js_array_alloc(0) as i64),
        |run| run(target),
    )
}
static REMOVE_ALL_LISTENERS: Hook<fn(*mut ObjectHeader, f64)> = Hook::empty();
pub fn remove_all_listeners(target: *mut ObjectHeader, type_value: f64) {
    if let Some(run) = REMOVE_ALL_LISTENERS.get() {
        run(target, type_value);
    }
}
type HybridDispatchFn = fn(*mut ObjectHeader, f64, f64, &dyn Fn() -> f64) -> bool;
static HYBRID_DISPATCH: Hook<HybridDispatchFn> = Hook::empty();
/// Node's kHybridDispatch: node-style listeners get `node_value`, the others
/// the event `make_event` builds (only when one of them is registered).
pub fn hybrid_dispatch(
    target: *mut ObjectHeader,
    type_value: f64,
    node_value: f64,
    make_event: &dyn Fn() -> f64,
) -> bool {
    HYBRID_DISPATCH
        .get()
        .is_some_and(|run| run(target, type_value, node_value, make_event))
}
pub(crate) fn install() {
    crate::perry_install_once!({
        ADD_NODE_STYLE_LISTENER.set(crate::event_target::add_node_style_listener);
        REMOVE_LISTENER_VALUE.set(crate::event_target::remove_listener_value);
        LISTENER_COUNT.set(crate::event_target::listener_count);
        EVENT_NAMES.set(crate::event_target::event_names);
        REMOVE_ALL_LISTENERS.set(crate::event_target::remove_all_listeners);
        HYBRID_DISPATCH.set(crate::event_target::hybrid_dispatch);
        MESSAGE_LISTENER_COUNT.set(crate::event_target::message_listener_count);
        CONSTRUCT_MESSAGE_EVENT.set(crate::event_target::message_event::construct);
        CONSTRUCT_CLOSE_EVENT.set(crate::event_target::close_event::construct);
        CLOSE_EVENT.set(crate::event_target::close_event::delivery);
        CONSTRUCT_ERROR_EVENT.set(crate::event_target::error_event::construct);
        ERROR_EVENT.set(crate::event_target::error_event::delivery);
        MESSAGE_EVENT.set(crate::event_target::message_event::delivery);
        MESSAGE_EVENT_WITH_PORTS.set(crate::event_target::message_event::delivery_with_ports);
        NODE_MESSAGE_EVENT.set(crate::event_target::message_event::node_delivery);
        MESSAGE_DISPATCH_STATE.set(crate::event_target::message_event::dispatch_state);
        ABORT_DOM_EXCEPTION_VALUE.set(crate::event_target::abort_dom_exception_value);
        INSTALL_WEB_EVENT_PROTO_METHODS.set(crate::event_target::install_web_event_proto_methods);
        IS_DOM_EXCEPTION_ERROR.set(crate::event_target::is_dom_exception_error);
        IS_DOM_EXCEPTION_OBJECT.set(crate::event_target::is_dom_exception_object);
        JS_CUSTOM_EVENT_NEW.set(crate::event_target::js_custom_event_new);
        JS_DOM_EXCEPTION_NEW.set(crate::event_target::js_dom_exception_new);
        JS_DOM_EXCEPTION_SUBCLASS_INIT.set(crate::event_target::js_dom_exception_subclass_init);
        JS_EVENT_NEW.set(crate::event_target::js_event_new);
        JS_EVENT_SUBCLASS_INIT.set(crate::event_target::js_event_subclass_init);
        JS_EVENT_TARGET_ADD_EVENT_LISTENER
            .set(crate::event_target::js_event_target_add_event_listener);
        JS_EVENT_TARGET_GET_EVENT_LISTENERS
            .set(crate::event_target::js_event_target_get_event_listeners);
        JS_EVENT_TARGET_GET_MAX_LISTENERS
            .set(crate::event_target::js_event_target_get_max_listeners);
        JS_EVENT_TARGET_IS_EVENT_TARGET.set(crate::event_target::js_event_target_is_event_target);
        INITIALIZE_TARGET.set(crate::event_target::state::initialize_target);
        DISPATCH_EVENT.set(crate::event_target::js_event_target_dispatch_event);
        JS_EVENT_TARGET_NEW.set(crate::event_target::js_event_target_new);
        JS_EVENT_TARGET_REMOVE_EVENT_LISTENER
            .set(crate::event_target::js_event_target_remove_event_listener);
        JS_EVENT_TARGET_SET_MAX_LISTENERS
            .set(crate::event_target::js_event_target_set_max_listeners);
        JS_EVENT_TARGET_SUBCLASS_INIT.set(crate::event_target::js_event_target_subclass_init);
        NATIVE_CLASS_NAME.set(crate::event_target::native_class_name);
        ABORT_SIGNAL_PTR_FROM_VALUE.set(crate::event_target::abort::abort_signal_ptr_from_value);
        IS_ABORT_SIGNAL_VALUE.set(crate::event_target::abort::is_abort_signal_value);
        JS_ABORT_CONTROLLER_NEW.set(crate::event_target::abort::js_abort_controller_new);
        JS_ABORT_CONTROLLER_SIGNAL.set(crate::event_target::abort::js_abort_controller_signal);
        JS_ABORT_ERROR_VALUE.set(crate::event_target::abort::js_abort_error_value);
        JS_ABORT_SIGNAL_ABORT.set(crate::event_target::abort::js_abort_signal_abort);
        JS_ABORT_SIGNAL_ADD_LISTENER.set(crate::event_target::abort::js_abort_signal_add_listener);
        JS_ABORT_SIGNAL_ANY.set(crate::event_target::abort::js_abort_signal_any);
        JS_ABORT_SIGNAL_IS_ABORTED.set(crate::event_target::abort::js_abort_signal_is_aborted);
        JS_ABORT_SIGNAL_REASON.set(crate::event_target::abort::abort_signal_reason);
        JS_ABORT_SIGNAL_LISTENER_COUNT
            .set(crate::event_target::abort::js_abort_signal_listener_count);
        JS_ABORT_SIGNAL_LISTENERS_COPY
            .set(crate::event_target::abort::js_abort_signal_listeners_copy);
        JS_ABORT_SIGNAL_REMOVE_LISTENER
            .set(crate::event_target::abort::js_abort_signal_remove_listener);
        JS_ABORT_SIGNAL_RESOLVE_PTR.set(crate::event_target::abort::js_abort_signal_resolve_ptr);
        JS_ABORT_SIGNAL_TIMEOUT.set(crate::event_target::abort::js_abort_signal_timeout);
        PROTOTYPE_INSTALL_CONSTRUCTOR_CONSTANTS
            .set(crate::event_target::prototype::install_constructor_constants);
        STATE_TRANSFER_FAMILY.set(crate::event_target::state::transfer_family);
        REGISTER_ROOTS.set(register_roots);
    });
    register_installed_roots();
}
