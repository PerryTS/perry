//! `%NodeEventTarget.prototype%`: node's internal parent of `MessagePort.prototype`
//! (lib/internal/event_target.js `NodeEventTarget`), between it and
//! `EventTarget.prototype`. It is not a global. Its node-style listeners live in
//! the receiver's one EventTarget listener list (node's kEvents), so they run in
//! registration order with `addEventListener` ones, for either port implementation.

use super::*;
use crate::closure::JsThis;
use crate::event_target_hook_slots as et;
use crate::object::js_object_alloc;

fn require_port(this: JsThis) -> *mut ObjectHeader {
    if message_port_id(this.as_f64()).is_none() {
        crate::fs::validate::throw_type_error_with_code(
            "Value of \"this\" must be of type NodeEventTarget",
            "ERR_INVALID_THIS",
        );
    }
    crate::value::js_nanbox_get_pointer(this.as_f64()) as *mut ObjectHeader
}

extern "C" fn on(_: *const ClosureHeader, this: JsThis, type_value: f64, listener: f64) -> f64 {
    let target = require_port(this);
    if crate::validators::validate_event_listener(listener, true) {
        et::add_node_style_listener(target, type_value, listener, false);
    }
    this.as_f64()
}
extern "C" fn once(_: *const ClosureHeader, this: JsThis, type_value: f64, listener: f64) -> f64 {
    let target = require_port(this);
    if crate::validators::validate_event_listener(listener, true) {
        et::add_node_style_listener(target, type_value, listener, true);
    }
    this.as_f64()
}
extern "C" fn off(_: *const ClosureHeader, this: JsThis, type_value: f64, listener: f64) -> f64 {
    let target = require_port(this);
    if crate::validators::validate_event_listener(listener, false) {
        et::remove_listener_value(target, type_value, listener);
    }
    this.as_f64()
}
extern "C" fn listener_count(_: *const ClosureHeader, this: JsThis, type_value: f64) -> f64 {
    let target = require_port(this);
    et::listener_count(target, type_value) as f64
}
extern "C" fn emit(_: *const ClosureHeader, this: JsThis, type_value: f64, arg: f64) -> f64 {
    let target = require_port(this);
    // Node-style listeners receive the value, the others an event (kHybridDispatch).
    let make_event = || {
        if is_message_type(type_value) {
            et::node_message_event(arg, None)
        } else {
            boxed_object(et::js_event_new(type_value, js_undefined(), 1))
        }
    };
    js_bool(et::hybrid_dispatch(target, type_value, arg, &make_event))
}
extern "C" fn event_names(_: *const ClosureHeader, this: JsThis) -> f64 {
    et::event_names(require_port(this))
}
extern "C" fn set_max_listeners(_: *const ClosureHeader, this: JsThis, n: f64) -> f64 {
    let target = require_port(this);
    unsafe { et::js_event_target_set_max_listeners(target, n) };
    js_undefined()
}
extern "C" fn get_max_listeners(_: *const ClosureHeader, this: JsThis) -> f64 {
    let target = require_port(this);
    unsafe { et::js_event_target_get_max_listeners(target) }
}
extern "C" fn remove_all_listeners(_: *const ClosureHeader, this: JsThis, type_value: f64) -> f64 {
    et::remove_all_listeners(require_port(this), type_value);
    this.as_f64()
}

/// node's setupPortReferencing listeners, registered at port init: an emitted
/// `newListener`/`removeListener` for `message` refs and starts the port at one
/// listener, or unrefs it at none.
extern "C" fn port_new_listener(_: *const ClosureHeader, this: JsThis, name: f64) -> f64 {
    if is_message_type(name) && message_port_id(this.as_f64()).is_some() {
        let target = crate::value::js_nanbox_get_pointer(this.as_f64()) as *mut ObjectHeader;
        if et::listener_count(target, name) == 1 {
            super::port_operations::dispatch(
                super::port_operations::MessagePortOperation::Ref,
                this,
                js_undefined(),
                js_undefined(),
            );
            super::port_operations::dispatch(
                super::port_operations::MessagePortOperation::Start,
                this,
                js_undefined(),
                js_undefined(),
            );
        }
    }
    js_undefined()
}
extern "C" fn port_remove_listener(_: *const ClosureHeader, this: JsThis, name: f64) -> f64 {
    if is_message_type(name) && message_port_id(this.as_f64()).is_some() {
        let target = crate::value::js_nanbox_get_pointer(this.as_f64()) as *mut ObjectHeader;
        if et::listener_count(target, name) == 0 {
            super::port_operations::dispatch(
                super::port_operations::MessagePortOperation::Unref,
                this,
                js_undefined(),
                js_undefined(),
            );
        }
    }
    js_undefined()
}

/// Register the two referencing listeners on a new port (node's `oninit`).
pub(super) fn setup_port_referencing(port: *mut ObjectHeader) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let port = scope.root_raw_mut_ptr(port);
    for (name, info) in [
        (
            "newListener",
            crate::fn_info!(port_new_listener, 1; with_declared(1)),
        ),
        (
            "removeListener",
            crate::fn_info!(port_remove_listener, 1; with_declared(1)),
        ),
    ] {
        let listener = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
            crate::closure::js_closure_alloc(info, 0) as i64,
        ));
        let name = scope.root_nanbox_f64(crate::value::js_nanbox_string(key(name) as i64));
        port.with_mut_ptr(|port| {
            et::add_node_style_listener(
                port,
                name.get_nanbox_f64(),
                listener.get_nanbox_f64(),
                false,
            )
        });
    }
}

/// Born with the MessagePort family: its `[[Prototype]]` is `EventTarget.prototype`.
pub(crate) fn node_event_target_prototype(event_target_proto: usize) -> usize {
    let _no_move = crate::gc::GcSuppressScope::new();
    let proto = crate::realm_decl! { birth js_object_alloc(0, 0); realm { "%NodeEventTarget.prototype%", extends = EventTarget.prototype, members = { setMaxListeners; getMaxListeners; eventNames; listenerCount; off; removeListener; on; addListener; emit; once; removeAllListeners; }; } };
    if proto.is_null() {
        return event_target_proto;
    }
    if event_target_proto != 0 {
        crate::object::prototype_chain::object_set_static_prototype(
            proto as usize,
            crate::value::js_nanbox_pointer(event_target_proto as i64).to_bits(),
        );
    }
    let methods: [(&str, *const crate::closure::JsFunctionInfo, u32); 11] = [
        ("setMaxListeners", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.setMaxListeners", effects = { coerce(arg(0), ToPrimitive); returns(prim(undefined)) })] export crate::messaging::node_event_target::set_max_listeners, 1; with_declared(1)), 1),
        ("getMaxListeners", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.getMaxListeners", effects = { returns(prim(num)) })] export crate::messaging::node_event_target::get_max_listeners, 0; with_declared(0)), 0),
        ("eventNames", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.eventNames", effects = { stores(fresh); returns(fresh(Array.prototype, elems = [prim(str)])) })] export crate::messaging::node_event_target::event_names, 0; with_declared(0)), 0),
        ("listenerCount", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.listenerCount", effects = { coerce(arg(0), ToPrimitive); returns(prim(num)) })] export crate::messaging::node_event_target::listener_count, 1; with_declared(1)), 1),
        ("off", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.off", effects = { coerce(arg(0), ToPrimitive); identity(arg(1)); returns(this) })] export crate::messaging::node_event_target::off, 2; with_declared(2)), 2),
        ("removeListener", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.removeListener", effects = { coerce(arg(0), ToPrimitive); identity(arg(1)); returns(this) })] export crate::messaging::node_event_target::remove_listener, 2; with_declared(2)), 2),
        ("on", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.on", effects = { coerce(arg(0), ToPrimitive); stores(arg(1) -> islot(this, nodelisteners)); returns(this) })] export crate::messaging::node_event_target::on, 2; with_declared(2)), 2),
        ("addListener", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.addListener", effects = { coerce(arg(0), ToPrimitive); stores(arg(1) -> islot(this, nodelisteners)); returns(this) })] export crate::messaging::node_event_target::add_listener, 2; with_declared(2)), 2),
        ("emit", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.emit", effects = { coerce(arg(0), ToPrimitive); calls(islot(this, nodelisteners), this = this, args = [arg(1)], throws = host); calls(field(islot(this, nodelisteners), handleEvent), this = islot(this, nodelisteners), args = [arg(1)], throws = host); calls(islot(this, onmessage), this = this, args = [fresh(MessageEvent.prototype, slots = {data: arg(1), target: this}) | fresh(Event.prototype, slots = {target: this})], throws = host); calls(islot(this, onmessageerror), this = this, args = [fresh(MessageEvent.prototype, slots = {data: arg(1), target: this}) | fresh(Event.prototype, slots = {target: this})], throws = host); calls(islot(this, listeners), this = this, args = [fresh(MessageEvent.prototype, slots = {data: arg(1), target: this}) | fresh(Event.prototype, slots = {target: this})], throws = host); calls(field(islot(this, listeners), handleEvent), this = islot(this, listeners), args = [fresh(MessageEvent.prototype, slots = {data: arg(1), target: this}) | fresh(Event.prototype, slots = {target: this})], throws = host); stores(fresh); returns(prim(bool)) })] export crate::messaging::node_event_target::emit, 2; with_declared(2)), 2),
        ("once", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.once", effects = { coerce(arg(0), ToPrimitive); stores(arg(1) -> islot(this, nodelisteners)); returns(this) })] export crate::messaging::node_event_target::once, 2; with_declared(2)), 2),
        ("removeAllListeners", crate::fn_info!(#[realm("%NodeEventTarget.prototype%.removeAllListeners", effects = { coerce(arg(0), ToPrimitive); identity(arg(0)); returns(this) })] export crate::messaging::node_event_target::remove_all_listeners, 1; with_declared(1)), 1),
    ];
    for (name, info, arity) in methods {
        install_method(proto, name, info, arity);
        object::set_builtin_property_attrs(
            proto as usize,
            name.to_string(),
            object::PropertyAttrs::new(true, false, true),
        );
    }
    proto as usize
}

extern "C" fn add_listener(c: *const ClosureHeader, this: JsThis, t: f64, l: f64) -> f64 {
    on(c, this, t, l)
}
extern "C" fn remove_listener(c: *const ClosureHeader, this: JsThis, t: f64, l: f64) -> f64 {
    off(c, this, t, l)
}
