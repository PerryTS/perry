//! `new EventEmitter(opts)` and `new EventEmitterAsyncResource(opts)` (#10508).
//!
//! An emitter is an ordinary object: `[[Prototype]]` the shared
//! `EventEmitter.prototype` (`install_event_emitter_prototype`), and node's
//! instance state (`_events`, `_eventsCount`, `_maxListeners`) as its own
//! properties. Every method is the one shared prototype closure acting on
//! its receiver, so a plain emitter and a subclass instance are the same kind
//! of value: listeners are traced JS values in `_events`, nothing about an
//! emitter lives in native memory, and the collector moves it like any other
//! object.
use super::*;
use crate::value::JSValue;

/// The export declaration owns its constructor and prototype decoration.
/// Internal instance births use the same declaration as named/member reads,
/// including when no whole events namespace has been requested.
pub fn event_emitter_constructor_value(export: &str) -> f64 {
    let minted = match export {
        "EventEmitter" => {
            crate::object::native_module::minted_native_callable_export("events\0EventEmitter")
        }
        "EventEmitterAsyncResource" => crate::object::native_module::minted_native_callable_export(
            "events\0EventEmitterAsyncResource",
        ),
        _ => None,
    };
    if let Some(ctor) = minted {
        return ctor;
    }
    match export {
        "EventEmitter" => crate::object::native_module::event_emitter_export_value(0),
        "EventEmitterAsyncResource" => {
            crate::object::native_module::event_emitter_async_resource_export_value(0)
        }
        _ => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// `<export>.prototype`, resolved exactly the way a subclass's parent edge
/// resolves it (`reserved_native_parent_prototype_bits`), so a direct
/// instance and a subclass prototype reach the same object by identity.
pub fn event_emitter_prototype_value(export: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor = scope.root_nanbox_f64(event_emitter_constructor_value(export));
    if let Some(proto) = own_prototype_by_bag(ctor.get_nanbox_f64()) {
        return proto;
    }
    crate::object::js_function_prototype_value_for_read(ctor.get_nanbox_f64())
}

/// The constructor's own `prototype` read from its property bag, where a
/// function's own data properties live (`closure::props::bag_get`), through
/// the bag's shape. A function's `prototype` is non-configurable, so no
/// accessor or deletion can stand in front of the bag's value. `None` when
/// the bag's shape does not answer (the full read then runs).
pub(crate) fn own_prototype_by_bag(ctor: f64) -> Option<f64> {
    let value = JSValue::from_bits(ctor.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let addr = value.as_pointer::<u8>() as usize;
    // SAFETY: the reader validates the address before it reads anything.
    let header = unsafe { crate::value::addr_class::try_read_gc_header(addr) }?;
    if header.obj_type != crate::gc::GC_TYPE_CLOSURE {
        return None;
    }
    // SAFETY: a live closure cell (its header says so).
    unsafe { crate::closure::props::own_data_prototype(addr) }
}

/// `Object.create(<export>.prototype)`: an ordinary object born on the
/// shared prototype, whose shape names that prototype.
fn alloc_emitter(export: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(event_emitter_prototype_value(export));
    crate::object::js_object_create(proto.get_nanbox_f64())
}

/// node's `EventEmitter.init` on a fresh object whose prototype is `proto`,
/// born on `layout` (the emitter's, or the legacy Stream's) when `proto` is
/// the sealed prototype it names and its chain is unwritten
/// (`instance_birth::sealed_chain`): `_events` a fresh null-prototype
/// object, `_eventsCount` 0, and `_maxListeners ||= undefined` reading the
/// prototype's `undefined`. Any other prototype runs the ordinary `init` on
/// `Object.create(proto)`.
fn emitter_birth(
    proto: f64,
    layout: *const crate::object::layout_desc::PerryLayoutDesc,
    initialize: impl FnOnce(*mut crate::object::ObjectHeader, f64),
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(proto);
    // SAFETY: `layout` is a registered emitter layout.
    if !unsafe { super::instance_birth::sealed_chain(proto.get_nanbox_f64(), layout) } {
        let instance =
            scope.root_nanbox_f64(crate::object::js_object_create(proto.get_nanbox_f64()));
        init_event_emitter_state(instance.get_nanbox_f64());
        return instance.get_nanbox_f64();
    }
    let events = scope.root_nanbox_f64(crate::node_stream::new_events_object());
    // SAFETY: the initializer fills the registered layout in key order.
    unsafe {
        let obj = crate::object::layout_desc::perry_alloc_layout(layout);
        initialize(obj, events.get_nanbox_f64());
        box_pointer(obj.cast())
    }
}

/// Is `init` the export `EventEmitter.init` itself, and the `call` it reads
/// the realm's? `init.call(target, options)` is then the builtin's own body.
fn call_runs_the_builtin(init: f64) -> bool {
    let minted = crate::object::native_module::minted_native_callable_export("events\0init");
    minted.is_some_and(|minted| minted.to_bits() == init.to_bits()) && {
        let closure =
            super::super::raw_ptr_from_value(init) as *const crate::closure::ClosureHeader;
        // SAFETY: the export cache holds live functions only.
        unsafe {
            (*closure)
                .info
                .as_ref()
                .is_some_and(|info| crate::object::call_enters(init, info.code.cast()))
        }
    }
}

/// The constructor reads the live initializer, including its `call` property.
/// A replaced method sees the same empty receiver that the constructor returns.
pub(super) fn call_emitter_init(target: f64, options: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let options = scope.root_nanbox_f64(options);
    let ctor = event_emitter_constructor_value("EventEmitter");
    let init = scope.root_nanbox_f64(crate::runtime_state_key!(b"init").read_value(ctor));
    if call_runs_the_builtin(init.get_nanbox_f64()) {
        super::event_emitter_init(target.get_nanbox_f64(), options.get_nanbox_f64());
        return;
    }
    let call = crate::runtime_state_key!(b"call").read_value(init.get_nanbox_f64());
    let args = [target.get_nanbox_f64(), options.get_nanbox_f64()];
    unsafe {
        crate::closure::native_call_value_this(
            call,
            crate::closure::JsThis::from_f64(init.get_nanbox_f64()),
            args.as_ptr(),
            args.len(),
        );
    }
}

pub(crate) fn new_event_emitter(proto: f64, options: f64) -> f64 {
    use crate::object::runtime_layouts::EVENT_EMITTER;
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(proto);
    let options = scope.root_nanbox_f64(options);
    let layout = EVENT_EMITTER::desc();
    // The allocator initializes each reserved slot to the absent-property hole.
    let target = if unsafe { super::instance_birth::sealed_chain(proto.get_nanbox_f64(), layout) } {
        unsafe { box_pointer(crate::object::layout_desc::perry_alloc_layout(layout).cast()) }
    } else {
        crate::object::js_object_create(proto.get_nanbox_f64())
    };
    let target = scope.root_nanbox_f64(target);
    call_emitter_init(target.get_nanbox_f64(), options.get_nanbox_f64());
    target.get_nanbox_f64()
}

pub(crate) fn new_legacy_stream(proto: f64, options: f64) -> f64 {
    use crate::object::runtime_layouts::LEGACY_STREAM as layout;
    use crate::object::slot_value::{Bool, Num, Obj, Or, Undef, init_key};
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let instance = emitter_birth(proto, layout::desc(), |obj, events| unsafe {
        init_key::<layout::NP_ATOM_U_EVENTS>(obj, Obj::of(events));
        init_key::<layout::NP_ATOM_U_EVENTS_COUNT>(obj, Num(0.0));
        init_key::<layout::NP_SYMBOL_SHAPE_MODE>(obj, Bool(false));
        init_key::<layout::NP_ATOM_U_MAX_LISTENERS>(obj, Or::A(Undef));
    });
    let instance = scope.root_nanbox_f64(instance);
    crate::node_stream::init_event_emitter_capture(
        instance.get_nanbox_f64(),
        options.get_nanbox_f64(),
    );
    instance.get_nanbox_f64()
}

// `new EventEmitter(opts)`.
crate::realm_decl! { "node:events.EventEmitter", effects = {
    get_once(field(native("node:events.EventEmitter"), init));
    get_once(field(local(0), call));
    calls(local(1), this = local(0), args = [this, arg(0)]);
    returns(prim(undefined))
} }
#[unsafe(no_mangle)]
pub extern "C" fn js_event_emitter_object_new(options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let ctor = event_emitter_constructor_value("EventEmitter");
    let proto = crate::object::constructor_prototype_bits(ctor)
        .map(f64::from_bits)
        .unwrap_or_else(|| crate::object::builtin_prototype_value("Object"));
    new_event_emitter(proto, options.get_nanbox_f64())
}
/// `new EventEmitterAsyncResource(opts)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_emitter_async_resource_object_new(options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    if !JSValue::from_bits(options.get_nanbox_u64()).is_any_string() {
        validate_async_resource_name(options.get_nanbox_f64());
    }
    let instance = alloc_emitter("EventEmitterAsyncResource");
    js_event_emitter_async_resource_subclass_init(instance, options.get_nanbox_f64())
}

/// node's constructor body for a DIRECT `new EventEmitterAsyncResource(opts)`:
/// `validateString(options?.name, 'options.name')`. A string `options` is the
/// name itself and never reaches here; for every other shape the property must
/// be a string, so a missing name (`undefined`, `{}`, `null`) throws too — the
/// `new.target.name` default applies only to subclasses, which enter through
/// `js_event_emitter_async_resource_subclass_init`.
fn validate_async_resource_name(options: f64) {
    let obj = super::object_ptr_from_value(options);
    let name = match obj {
        Some(obj) => unsafe { crate::runtime_state_key!(b"name").read_object(obj) },
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    };
    if JSValue::from_bits(name.to_bits()).is_any_string() {
        return;
    }
    let message = format!(
        "The \"options.name\" property must be of type string. Received {}",
        crate::fs::validate::describe_received(name)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

/// `EventEmitterAsyncResource(opts)` without `new`: a class constructor.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_emitter_async_resource_call(_options: f64) -> f64 {
    let message = b"Class constructor EventEmitterAsyncResource cannot be invoked without 'new'";
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}
