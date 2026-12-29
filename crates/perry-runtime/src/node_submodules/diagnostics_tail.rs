//! Node 26 diagnostics_channel tail APIs: BoundedChannel and store scopes.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_ptr, js_closure_set_capture_ptr,
};
use crate::object::{ObjectHeader, js_object_alloc};
use crate::value::{JSValue, js_nanbox_get_pointer};

use super::diagnostics::*;

struct DiagBoundedState {
    obj: *mut ObjectHeader,
    events: [i64; 2],
}

struct DiagStoreScopeState {
    handles: Vec<i64>,
    disposed: bool,
}

thread_local! {
    static DIAG_BOUNDED_CHANNELS: RefCell<HashMap<i64, DiagBoundedState>> = RefCell::new(HashMap::new());
    static DIAG_STORE_SCOPES: RefCell<HashMap<i64, DiagStoreScopeState>> = RefCell::new(HashMap::new());
}

pub(crate) fn scan_diagnostics_tail_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    DIAG_BOUNDED_CHANNELS.with(|m| {
        for state in m.borrow_mut().values_mut() {
            visitor.visit_raw_mut_ptr_slot(&mut state.obj);
        }
    });
}

pub(crate) fn diagnostics_bounded_channel_is_instance_value(value: f64) -> bool {
    let js_value = JSValue::from_bits(value.to_bits());
    if !js_value.is_pointer() {
        return false;
    }
    let ptr = js_value.as_pointer::<ObjectHeader>();
    DIAG_BOUNDED_CHANNELS.with(|channels| {
        channels
            .borrow()
            .values()
            .any(|channel| std::ptr::eq(channel.obj, ptr))
    })
}

fn is_symbol_value(value: f64) -> bool {
    let bits = value.to_bits();
    let tag = bits & 0xFFFF_0000_0000_0000;
    tag == crate::value::POINTER_TAG && unsafe { crate::symbol::js_is_symbol(value) } != 0
}

fn store_handle(store: f64) -> Option<i64> {
    if let Some(token) = crate::async_context::token_from_storage_value(store) {
        return Some(token);
    }
    let bits = store.to_bits();
    if bits & crate::value::TAG_MASK == crate::value::POINTER_TAG {
        let raw = (bits & crate::value::POINTER_MASK) as i64;
        if raw > 0 && raw < 0x10000 {
            return Some(raw);
        }
    }
    if store.is_finite() {
        return Some(store as i64);
    }
    None
}

fn install_dispose(obj: &crate::gc::RuntimeHandle<'_>, method: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let method = scope.root_nanbox_f64(method);
    for name in ["__perry_dispose__", "@@__perry_wk_dispose"] {
        obj.with_mut_ptr(|obj| set_field_value(obj, name, method.get_nanbox_f64()));
    }
    let dispose = crate::symbol::well_known_symbol("dispose");
    if !dispose.is_null() {
        let obj_value = obj.with_const_ptr(boxed_ptr::<ObjectHeader>);
        let symbol_value = f64::from_bits(JSValue::pointer(dispose as *const u8).bits());
        unsafe {
            crate::symbol::js_object_set_symbol_property(
                obj_value,
                symbol_value,
                method.get_nanbox_f64(),
            );
        }
    }
}

pub(crate) extern "C" fn diag_store_scope_dispose(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope_id = js_closure_get_capture_ptr(closure, 0);
    let handles = DIAG_STORE_SCOPES.with(|m| {
        let mut m = m.borrow_mut();
        let Some(scope) = m.get_mut(&scope_id) else {
            return Vec::new();
        };
        if scope.disposed {
            return Vec::new();
        }
        scope.disposed = true;
        scope.handles.clone()
    });
    for handle in handles.into_iter().rev() {
        crate::async_context::pop_store(handle);
    }
    undefined()
}

pub(crate) extern "C" fn diag_channel_with_store_scope(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    data: f64,
) -> f64 {
    let id = method_id(closure);
    let stores = DIAG_CHANNELS.with(|m| {
        m.borrow()
            .get(&id)
            .map(|c| c.stores.clone())
            .unwrap_or_default()
    });
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    let mut handles = Vec::new();
    // The list of handles is no memory a collection reads.
    let _held = hold_stores(&stores);
    for (store, transform) in root_stores(&scope, stores) {
        let Some(context) = store_context(&transform, &data) else {
            continue;
        };
        if let Some(handle) = store_handle(store.get_nanbox_f64()) {
            crate::async_context::push_store(handle, context);
            handles.push(handle);
        }
    }

    let scope_id = next_diag_id();
    DIAG_STORE_SCOPES.with(|m| {
        m.borrow_mut().insert(
            scope_id,
            DiagStoreScopeState {
                handles,
                disposed: false,
            },
        );
    });
    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 3));
    let dispose = js_closure_alloc(
        crate::fn_info!(diag_store_scope_dispose, 0; with_declared(0)),
        1,
    );
    crate::closure::closure_set_capture_word(dispose, 0, scope_id);
    let dispose_value = boxed_ptr(dispose);
    install_dispose(&obj, dispose_value);
    obj.with_const_ptr(boxed_ptr::<ObjectHeader>)
}

fn bounded_events(id: i64) -> [i64; 2] {
    DIAG_BOUNDED_CHANNELS.with(|m| {
        m.borrow()
            .get(&id)
            .map(|bounded| bounded.events)
            .unwrap_or([0; 2])
    })
}

fn bounded_active(events: [i64; 2]) -> bool {
    // The field read allocates its key: no borrow of the map is held there.
    events.iter().copied().any(|id| {
        let channel = DIAG_CHANNELS.with(|channels| {
            channels.borrow().get(&id).map(|channel| {
                let used = !channel.subscribers.is_empty() || !channel.stores.is_empty();
                (channel.obj, used)
            })
        });
        channel.is_some_and(|(obj, used)| {
            used || get_field_value(obj, "hasSubscribers").to_bits() == TAG_TRUE
        })
    })
}

pub(crate) fn update_all_bounded_active() {
    // No borrow of the map is held at a read or a store (see
    // `update_channel_active`).
    let channels: Vec<_> = DIAG_BOUNDED_CHANNELS.with(|bounded| {
        bounded
            .borrow()
            .values()
            .map(|state| (state.obj, state.events))
            .collect()
    });
    for (obj, events) in channels {
        set_field_value(obj, "hasSubscribers", bool_value(bounded_active(events)));
    }
}

pub(crate) extern "C" fn diag_bounded_subscribe(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    handlers: f64,
) -> f64 {
    let events = bounded_events(method_id(closure));
    for (idx, name) in ["start", "end"].iter().enumerate() {
        let h = get_field_value(js_nanbox_get_pointer(handlers) as *mut ObjectHeader, name);
        let h_bits = h.to_bits();
        if h_bits == TAG_UNDEFINED || h_bits == crate::value::TAG_NULL {
            continue;
        }
        if !valid_closure_value(h) {
            throw_invalid_arg();
        }
        add_subscriber(events[idx], h);
    }
    undefined()
}

pub(crate) extern "C" fn diag_bounded_unsubscribe(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    handlers: f64,
) -> f64 {
    let events = bounded_events(method_id(closure));
    let mut ok = true;
    for (idx, name) in ["start", "end"].iter().enumerate() {
        let h = get_field_value(js_nanbox_get_pointer(handlers) as *mut ObjectHeader, name);
        if valid_closure_value(h) && !remove_subscriber(events[idx], h) {
            ok = false;
        }
    }
    bool_value(ok)
}

pub(crate) extern "C" fn diag_bounded_run(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    all_args: f64,
) -> f64 {
    let all = unbox_arg_array(all_args);
    let undef = undefined();
    let context = all.first().copied().unwrap_or(undef);
    let fn_value = all.get(1).copied().unwrap_or(undef);
    let this_arg = all.get(2).copied().unwrap_or(undef);
    let args: Vec<f64> = if all.len() > 3 {
        all[3..].to_vec()
    } else {
        Vec::new()
    };
    if !valid_closure_value(fn_value) {
        crate::closure::throw_not_callable();
    }
    let events = bounded_events(method_id(closure));
    let scope = crate::gc::RuntimeHandleScope::new();
    let traced = TracedCall::new(&scope, fn_value, context, this_arg, &args);
    traced.publish(events[0]);
    match catch_js(|| traced.call()) {
        Ok(result) => {
            let result = scope.root_nanbox_f64(result);
            traced.publish(events[1]);
            result.get_nanbox_f64()
        }
        Err(err) => {
            let err = err.root(&scope);
            traced.publish(events[1]);
            crate::exception::rethrow_caught(err.caught())
        }
    }
}

pub(crate) extern "C" fn diag_bounded_scope_dispose(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if js_closure_get_capture_ptr(closure, 2) != 0 {
        return undefined();
    }
    let end = js_closure_get_capture_ptr(closure, 0);
    let context = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    crate::closure::closure_set_capture_word(closure as *mut ClosureHeader, 2, 1);
    publish_channel(end, context);
    undefined()
}

pub(crate) extern "C" fn diag_bounded_with_scope(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    context: f64,
) -> f64 {
    let events = bounded_events(method_id(closure));
    let scope = crate::gc::RuntimeHandleScope::new();
    let context = scope.root_nanbox_f64(context);
    publish_channel(events[0], context.get_nanbox_f64());
    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 3));
    let dispose = js_closure_alloc(
        crate::fn_info!(diag_bounded_scope_dispose, 0; with_declared(0)),
        3,
    );
    crate::closure::closure_set_capture_word(dispose, 0, events[1]);
    js_closure_set_capture_ptr(dispose, 1, context.get_nanbox_u64() as i64);
    crate::closure::closure_set_capture_word(dispose, 2, 0);
    let dispose_value = boxed_ptr(dispose);
    install_dispose(&obj, dispose_value);
    obj.with_const_ptr(boxed_ptr::<ObjectHeader>)
}

fn bounded_run_method_closure(id: i64) -> f64 {
    let c = js_closure_alloc(
        crate::fn_info!(diag_bounded_run, 1; with_rest_kind(0, crate::closure::FN_REST_SYNTHETIC_ARGUMENTS)),
        1,
    );
    crate::closure::closure_set_capture_word(c, 0, id);
    boxed_ptr(c)
}

pub(crate) extern "C" fn thunk_diag_bounded_channel(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    name_or_channels: f64,
) -> f64 {
    if is_symbol_value(name_or_channels) {
        throw_invalid_arg();
    }
    let events = if decode_string_value(name_or_channels).is_some() {
        [
            ensure_channel(tracing_event_name(name_or_channels, "start")),
            ensure_channel(tracing_event_name(name_or_channels, "end")),
        ]
    } else if (name_or_channels.to_bits() & crate::value::TAG_MASK) == crate::value::POINTER_TAG {
        [
            channel_from_object_property(name_or_channels, "start"),
            channel_from_object_property(name_or_channels, "end"),
        ]
    } else {
        throw_invalid_arg();
    };
    let id = next_diag_id();
    let obj = js_object_alloc(0, 7);
    set_field_value(obj, "start", channel_obj(events[0]));
    set_field_value(obj, "end", channel_obj(events[1]));
    set_field_value(obj, "hasSubscribers", bool_value(bounded_active(events)));
    set_field_value(
        obj,
        "subscribe",
        method_closure(
            crate::fn_info!(diag_bounded_subscribe, 1; with_declared(1)),
            id,
        ),
    );
    set_field_value(
        obj,
        "unsubscribe",
        method_closure(
            crate::fn_info!(diag_bounded_unsubscribe, 1; with_declared(1)),
            id,
        ),
    );
    set_field_value(obj, "run", bounded_run_method_closure(id));
    set_field_value(
        obj,
        "withScope",
        method_closure(
            crate::fn_info!(diag_bounded_with_scope, 1; with_declared(1)),
            id,
        ),
    );
    DIAG_BOUNDED_CHANNELS.with(|m| {
        m.borrow_mut().insert(id, DiagBoundedState { obj, events });
    });
    boxed_ptr(obj)
}
