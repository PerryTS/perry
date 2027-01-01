use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
};
use crate::object::native_this_alias::on_client_request;
use crate::object::property_ops::primitive_base::{PrimitiveBase, put_on_primitive};
use crate::value::JSValue;

#[path = "node_stream_event_emitter_shape.rs"]
mod shape;
pub(crate) use shape::own_plain_value;
#[cfg(test)]
pub(super) use shape::shape_method;
use shape::*;

pub(super) extern "C" fn ns_set_max_listeners(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    set_stream_max_listeners(super::emitter_this_value(closure, this), value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_set_max_listeners(stream_handle: i64, value: f64) -> f64 {
    set_stream_max_listeners(super::stream_value_from_handle(stream_handle), value)
}

#[path = "node_stream_event_emitter/max_listeners.rs"]
mod max_listeners;
use max_listeners::set_stream_max_listeners;
use max_listeners::stream_max_listeners;
pub use max_listeners::validate_max_listeners;

pub(super) extern "C" fn ns_get_max_listeners(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    stream_max_listeners(super::emitter_receiver(closure, this, "_maxListeners"))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_get_max_listeners(stream_handle: i64) -> f64 {
    stream_max_listeners(super::stream_value_from_handle(stream_handle))
}

/// `EventEmitter.defaultMaxListeners`, which a program may reassign. Until
/// the `EventEmitter` export exists nothing can have reassigned it, so a
/// stream-only program reads the default without minting it.
fn default_max_listeners() -> f64 {
    let number = number_of(emitter_constructor_property("defaultMaxListeners"));
    if number.is_nan() {
        DEFAULT_MAX_LISTENERS
    } else {
        number
    }
}
/// Mutable constructor properties live in the constructor's existing property
/// bag. No process flag can stand in for that observable source of truth.
fn emitter_constructor_property(name: &str) -> f64 {
    let Some(ctor) =
        crate::object::native_module::minted_native_callable_export("events\0EventEmitter")
    else {
        return undefined_value();
    };
    let jsval = JSValue::from_bits(ctor.to_bits());
    if jsval.is_pointer() {
        return crate::closure::closure_get_dynamic_prop(jsval.as_pointer::<u8>() as usize, name);
    }
    undefined_value()
}

pub(super) extern "C" fn ns_on2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    cb: f64,
) -> f64 {
    if let Some(result) = on_client_request(this.as_f64(), "on", &[event, cb]) {
        return result;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(super::emitter_this_value(closure, this));
    register_listener(stream.get_nanbox_f64(), event, cb, false);
    stream.get_nanbox_f64()
}

pub(super) extern "C" fn ns_readable_on(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    cb: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cb = scope.root_nanbox_f64(cb);
    let event = scope.root_nanbox_f64(event);
    let stream = scope.root_nanbox_f64(super::emitter_this_value(closure, this));
    let proto = super::stream_prototype_value("Stream");
    let on = scope.root_nanbox_f64(crate::runtime_state_key!(b"on").read_value(proto));
    // SAFETY: `on` is a live value.
    let direct = unsafe { crate::object::call_enters(on.get_nanbox_f64(), ns_on2 as *const u8) };
    let result = if direct {
        // node's `Stream.prototype.on.call(this, ev, fn)` with neither part
        // replaced: its own function, entered with this receiver.
        ns_on2(
            crate::value::JSValue::from_bits(on.get_nanbox_u64()).as_pointer(),
            crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
            event.get_nanbox_f64(),
            cb.get_nanbox_f64(),
        )
    } else {
        let call = crate::runtime_state_key!(b"call").read_value(on.get_nanbox_f64());
        let args = [
            stream.get_nanbox_f64(),
            event.get_nanbox_f64(),
            cb.get_nanbox_f64(),
        ];
        unsafe {
            crate::closure::native_call_value_this(
                call,
                crate::closure::JsThis::from_f64(on.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            )
        }
    };
    let result = scope.root_nanbox_f64(result);
    listener_added(stream.get_nanbox_f64(), event.get_nanbox_f64());
    result.get_nanbox_f64()
}

pub(super) extern "C" fn ns_once2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    cb: f64,
) -> f64 {
    if let Some(result) = on_client_request(this.as_f64(), "once", &[event, cb]) {
        return result;
    }
    let stream = super::emitter_this_value(closure, this);
    register_once(stream, event, cb, crate::runtime_state_key!(b"on"))
}

pub(super) extern "C" fn ns_prepend_listener2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    cb: f64,
) -> f64 {
    if let Some(result) = on_client_request(this.as_f64(), "prependListener", &[event, cb]) {
        return result;
    }
    let stream = super::emitter_this_value(closure, this);
    register_listener(stream, event, cb, true);
    stream
}

pub(super) extern "C" fn ns_prepend_once_listener2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    cb: f64,
) -> f64 {
    if let Some(result) = on_client_request(this.as_f64(), "prependOnceListener", &[event, cb]) {
        return result;
    }
    let stream = super::emitter_this_value(closure, this);
    register_once(
        stream,
        event,
        cb,
        crate::runtime_state_key!(b"prependListener"),
    )
}

pub(super) extern "C" fn ns_remove_listener2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    cb: f64,
) -> f64 {
    if let Some(result) = on_client_request(this.as_f64(), "removeListener", &[event, cb]) {
        return result;
    }
    let stream = super::emitter_receiver(closure, this, "_events");
    remove_stream_listener_for_event(stream, event, cb);
    stream
}

pub(super) extern "C" fn ns_off2(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    cb: f64,
) -> f64 {
    ns_remove_listener2(closure, this, event, cb)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_on(stream_handle: i64, event: f64, cb: f64) -> f64 {
    let stream = super::stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_on_value(stream, event, cb, false) {
        return result;
    }
    add_stream_listener_for_event(stream, event, cb);
    stream
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_once(stream_handle: i64, event: f64, cb: f64) -> f64 {
    let stream = super::stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_on_value(stream, event, cb, true) {
        return result;
    }
    register_once(stream, event, cb, crate::runtime_state_key!(b"on"))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_prepend_listener(
    stream_handle: i64,
    event: f64,
    cb: f64,
) -> f64 {
    let stream = super::stream_value_from_handle(stream_handle);
    register_listener(stream, event, cb, true);
    stream
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_prepend_once_listener(
    stream_handle: i64,
    event: f64,
    cb: f64,
) -> f64 {
    let stream = super::stream_value_from_handle(stream_handle);
    register_once(
        stream,
        event,
        cb,
        crate::runtime_state_key!(b"prependListener"),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_remove_listener(
    stream_handle: i64,
    event: f64,
    cb: f64,
) -> f64 {
    let stream = super::stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_off_value(stream, event, cb) {
        return result;
    }
    remove_stream_listener_for_event(stream, event, cb);
    stream
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_off(stream_handle: i64, event: f64, cb: f64) -> f64 {
    js_node_stream_method_remove_listener(stream_handle, event, cb)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_remove_all_listeners(
    stream_handle: i64,
    event: f64,
) -> f64 {
    let stream = super::stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_remove_all_value(stream, event) {
        return result;
    }
    // The native 1-arg dispatch cannot observe `arguments.length`, so an
    // `undefined` here is node's omitted type and keeps removing every event.
    let all = is_undefined(event);
    remove_all_stream_listeners(stream, event, all);
    stream
}

/// node's `listenerCount(type, listener)`: with a listener, only the stored
/// entries that are it (or a once wrapper of it) count.
pub(super) extern "C" fn ns_listener_count(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    listener: f64,
) -> f64 {
    if let Some(result) = on_client_request(this.as_f64(), "listenerCount", &[event, listener]) {
        return result;
    }
    let stream = super::emitter_receiver(closure, this, "_events");
    let listener_value = JSValue::from_bits(listener.to_bits());
    if listener_value.is_undefined() || listener_value.is_null() {
        return stream_listener_count_for_event(stream, event) as f64;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let wanted = scope.root_nanbox_f64(listener);
    let stored = stored_listeners(stream, event);
    let stored = scope.root_nanbox_f64_slice(&stored);
    stored
        .iter()
        .filter(|handle| {
            let entry = handle.get_nanbox_f64();
            entry.to_bits() == wanted.get_nanbox_u64()
                || unwrap_listener(entry).to_bits() == wanted.get_nanbox_u64()
        })
        .count() as f64
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_listener_count(stream_handle: i64, event: f64) -> f64 {
    let stream = super::stream_value_from_handle(stream_handle);
    if let Some(result) = crate::fs_hook_slots::utf8_stream_listener_count_value(stream, event) {
        return result;
    }
    stream_listener_count_for_event(stream, event) as f64
}

/// Callback-free listener facts for a short native event name. A negative
/// answer asks the binding to use the ordinary accessor-aware dispatch path.
/// # Safety
/// event is readable for len bytes; stream is live for this read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_stream_listener_count_fast(
    stream: f64,
    event: *const u8,
    len: usize,
) -> i64 {
    let Some(event) = JSValue::try_short_string(std::slice::from_raw_parts(event, len)) else {
        return -1;
    };
    listeners_of_fast(stream, f64::from_bits(event.bits()))
        .map_or(-1, |list| listener_list_len(list) as i64)
}

/// Write the first `room` listeners of `event` to `out` as they are stored, a
/// `once` one as its wrapper, and return how many there are.
/// # Safety
/// `event` is readable for `len` bytes, `out` is writable for `room` values,
/// and `emitter` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_stream_listeners(
    emitter: f64,
    event: *const u8,
    len: usize,
    out: *mut f64,
    room: usize,
) -> usize {
    let name = std::slice::from_raw_parts(event, len);
    let scope = crate::gc::RuntimeHandleScope::new();
    let emitter = scope.root_nanbox_f64(emitter);
    let event = JSValue::try_short_string(name)
        .map_or_else(|| name_key(name), |event| f64::from_bits(event.bits()));
    let put = |at: usize, listener: f64| {
        if at < room {
            // GC_STORE_AUDIT(STACK): `out` is a buffer of the caller, never a heap cell.
            out.add(at).write(listener);
        }
    };
    match listeners_of_fast(emitter.get_nanbox_f64(), event) {
        Some(list) if is_undefined(list) => 0,
        Some(list) if is_callable_value(list) => {
            put(0, list);
            1
        }
        _ => {
            let stored = stored_listeners(emitter.get_nanbox_f64(), event);
            for (at, listener) in stored.iter().enumerate() {
                put(at, *listener);
            }
            stored.len()
        }
    }
}

pub(super) extern "C" fn ns_event_names(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    if let Some(result) = on_client_request(this.as_f64(), "eventNames", &[]) {
        return result;
    }
    let stream = super::emitter_receiver(closure, this, "_eventsCount");
    f64::from_bits(JSValue::pointer(stream_event_names_array(stream) as *const u8).bits())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_event_names(stream_handle: i64) -> i64 {
    stream_event_names_array(super::stream_value_from_handle(stream_handle)) as i64
}

pub(super) extern "C" fn ns_listeners(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
) -> f64 {
    if let Some(result) = on_client_request(this.as_f64(), "listeners", &[event]) {
        return result;
    }
    let stream = super::emitter_receiver(closure, this, "_events");
    f64::from_bits(
        JSValue::pointer(stream_listeners_array_for_event(stream, event, false) as *const u8)
            .bits(),
    )
}

pub(super) extern "C" fn ns_raw_listeners(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
) -> f64 {
    if let Some(result) = on_client_request(this.as_f64(), "rawListeners", &[event]) {
        return result;
    }
    let stream = super::emitter_receiver(closure, this, "_events");
    f64::from_bits(
        JSValue::pointer(stream_listeners_array_for_event(stream, event, true) as *const u8).bits(),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_listeners(stream_handle: i64, event: f64) -> i64 {
    stream_listeners_array_for_event(super::stream_value_from_handle(stream_handle), event, false)
        as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn js_node_stream_method_raw_listeners(stream_handle: i64, event: f64) -> i64 {
    stream_listeners_array_for_event(super::stream_value_from_handle(stream_handle), event, true)
        as i64
}

pub(super) fn is_callable_value(value: f64) -> bool {
    crate::proxy_hooks::proxy_wraps_callable(value)
}

pub(super) fn add_stream_listener_for_event(stream: f64, event: f64, cb: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let event = scope.root_nanbox_f64(event);
    register_listener(stream.get_nanbox_f64(), event.get_nanbox_f64(), cb, false);
    listener_added(stream.get_nanbox_f64(), event.get_nanbox_f64());
}

// ─────────────────────────────────────────────────────────────────
// Listener state is node's own (`lib/events.js`): `this._events` is a
// null-prototype object mapping each event key to ONE listener function or an
// array of them, `this._eventsCount` counts its keys, and a `once` listener is
// stored as a wrapper function whose `.listener` is the original. Every read
// and write goes through ordinary property access on the receiver, so code
// that inspects or edits `_events` directly (readable-stream's
// `prependListener`, ee-first, user code) sees and changes the same state the
// methods use, and the methods themselves live on one shared prototype
// rather than on every instance.
// ─────────────────────────────────────────────────────────────────

const EVENTS_KEY: &[u8] = b"_events";
const EVENTS_COUNT_KEY: &[u8] = b"_eventsCount";
const MAX_LISTENERS_KEY: &[u8] = b"_maxListeners";
const DEFAULT_MAX_LISTENERS: f64 = 10.0;

fn undefined_value() -> f64 {
    f64::from_bits(super::TAG_UNDEFINED)
}

fn is_undefined(value: f64) -> bool {
    value.to_bits() == super::TAG_UNDEFINED
}

use crate::string::with_string_bytes;

/// `target[name]` answered by the shapes: an ordinary data property on the
/// chain, or a definite miss at a null `[[Prototype]]`. `None` when the
/// shapes cannot answer (an accessor, an exotic receiver, a native
/// prototype), and the caller takes the full `[[Get]]`. Reads no meta and
/// allocates nothing.
fn shape_get(target: f64, name: &[u8]) -> Option<f64> {
    let value = JSValue::from_bits(target.to_bits());
    if !value.is_pointer() {
        return None;
    }
    // SAFETY: the lookup validates the address (arena membership, header)
    // before it reads anything.
    unsafe { crate::object::native_get::try_data_lookup_bytes(value, name) }
        .map(|found| found.map_or_else(undefined_value, |v| f64::from_bits(v.bits())))
}

/// `target[key] = value` for a key `target` already owns as plain writable
/// data: one key-list probe and a barriered slot store. `false` sends the
/// caller to the full `[[Set]]`.
fn shape_set_existing(target: f64, name: &[u8], value: f64) -> bool {
    let jsval = JSValue::from_bits(target.to_bits());
    if !jsval.is_pointer() {
        return false;
    }
    let addr = jsval.as_pointer::<u8>() as usize;
    if !crate::value::addr_class::is_above_handle_band(addr) {
        return false;
    }
    // SAFETY: an address above the handle band; the reader validates it.
    let Some(header) = (unsafe { crate::value::addr_class::try_read_gc_header(addr) }) else {
        return false;
    };
    // The overwrite consults the key's VALUE only to vet an own descriptor;
    // an object with none never reaches that check.
    if crate::gc_type_is_not_object!(header.obj_type)
        || header._reserved & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0
    {
        return false;
    }
    // SAFETY: a live ordinary object (checked above); the overwrite does not
    // allocate in the GC heap.
    unsafe {
        crate::object::try_existing_own_data_overwrite_by_content(
            addr as *mut crate::object::ObjectHeader,
            undefined_value(),
            name,
            value,
        )
    }
}

/// `target[key]`: the full [[Get]] (prototype chain, accessors, proxies),
/// after the shapes had their say.
fn get_key(target: f64, key: f64) -> f64 {
    if let Some(Some(found)) = with_string_bytes(key, |bytes| own_get(target, key.to_bits(), bytes))
    {
        return found;
    }
    if let Some(Some(found)) = with_string_bytes(key, |bytes| shape_get(target, bytes)) {
        return found;
    }
    crate::runtime_state_key::read_computed(target, key)
}

/// `events[name]` for one of node's meta-event names (`newListener`,
/// `removeListener`), answered by the shape when it can.
fn get_event_named(events: f64, name: crate::runtime_state_key::NamedStateKey) -> f64 {
    get_named(events, name)
}

/// `target[key] = value`: the full [[Set]], after the shapes had their say.
fn set_key(target: f64, key: f64, value: f64) {
    if with_string_bytes(key, |bytes| shape_set(target, key.to_bits(), bytes, value)) == Some(true)
    {
        return;
    }
    if with_string_bytes(key, |bytes| shape_set_existing(target, bytes, value)) == Some(true) {
        return;
    }
    // A key deleted by `off` and re-added by the next `on` refills its
    // tombstoned slot on the same shape (the lane a computed `[[Set]]` miss
    // takes first); anything else is the ordinary `[[Set]]`.
    let target_value = JSValue::from_bits(target.to_bits());
    if target_value.is_pointer() {
        let obj = target_value.as_pointer::<crate::object::ObjectHeader>() as *mut _;
        if crate::object::try_readd_stable_tombstone(obj, key, value).is_some() {
            return;
        }
    }
    unsafe {
        crate::object::js_object_set_property_key(target, key, value);
    }
}

/// A runtime-owned property name, interned: allocates only on the first use
/// per thread, then a hash probe returning the canonical (rooted) string.
fn name_key(name: &[u8]) -> f64 {
    f64::from_bits(JSValue::string_ptr(crate::string::intern_ascii_literal(name) as *mut _).bits())
}

fn get_named(target: f64, key: crate::runtime_state_key::NamedStateKey) -> f64 {
    key.read_value(target)
}

fn set_named(target: f64, name: crate::runtime_state_key::NamedStateKey, value: f64) {
    name.write_value(target, value);
}

/// `obj`'s OWN data property `name`, from its shape's key list alone (any
/// class): `Some(Some((slot, live inline bound)))` present,
/// `Some(None)` absent, `None` when the shape cannot answer (an exotic or
/// dictionary receiver, a possible own accessor for the key).
///
/// # Safety
/// `obj` and `flags` come from `ordinary_object` with no intervening safepoint.
unsafe fn own_data_slot(
    obj: *const crate::object::ObjectHeader,
    flags: u16,
    name: &[u8],
) -> Option<Option<(u32, u32)>> {
    let addr = obj as usize;

    unsafe {
        // On a node instance layout (born on it, or on its keys under a
        // derived chain): its index names the key's slot, its keys are plain
        // data, and a slot holding the hole is an absent key.
        if let Some(found) =
            crate::node_stream::instance_birth::instance_layout_slot(obj, name, None)
        {
            // A1_UNPROVEN: record-first: stream object layout word (kind-A/B question for S0f).
            let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
            if !meta.is_null() && (*meta).elements != 0 {
                return None;
            }
            let live = crate::object::object_live_slot_count(obj);
            return Some(found.and_then(|slot| {
                (crate::object::field_get_set::object_field_at_with_live(obj, slot, live).bits()
                    != crate::value::TAG_HOLE)
                    .then_some((slot, live))
            }));
        }
        // An overflow holds every present own key with its attributes
        // (object model step 4): a miss is an absent key, and a layout key's
        // entry names its fixed slot. A value the table holds itself takes
        // the generic path.
        let table = crate::object::overflow::table(obj);
        if !table.is_null() {
            let meta = crate::meta_read!(crate::meta_obj_from_storage!(obj as *mut _, table));
            if !meta.is_null() && (*meta).elements != 0 {
                return None;
            }
            let Some(entry) = crate::object::overflow::find_bytes(table, name) else {
                return Some(None);
            };
            let attrs = crate::object::overflow::entry_attrs(
                table as *const crate::array::ArrayHeader,
                entry,
            );
            if !crate::object::key_attrs::entry_is_plain_writable_data(attrs) {
                return None;
            }
            let slot = crate::object::overflow::fixed_slot_of(table, entry)?;
            let live = crate::object::object_live_slot_count(obj);
            if slot >= live {
                return None;
            }
            return Some(
                (crate::object::field_get_set::object_field_at_with_live(obj, slot, live).bits()
                    != crate::value::TAG_HOLE)
                    .then_some((slot, live)),
            );
        }
        // A descriptor for THIS key (an attribute or an accessor) is the
        // descriptor tables' to answer; other keys' descriptors do not matter.
        if flags & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0
            && !(crate::object::key_attrs::attrs_live_in_keys(addr)
                && crate::object::key_attrs::object_key_entry(obj, name) == 0)
        {
            return None;
        }
        // A1_UNPROVEN: record-first: stream object layout word (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        if (!meta.is_null() && (*meta).elements != 0)
            || crate::object::key_attrs::object_key_is_accessor(obj, name)
        {
            return None;
        }
        if crate::object::overflow::has_overflow(obj) {
            return None;
        }
        let shape = crate::object::shapes::object_shape_descriptor(obj)?;
        if !shape.object_kind.is_ordinary_layout() {
            return None;
        }
        // A family object (an `extends EventEmitter` class family leads with
        // the state keys): its layout's index answers, and a slot holding the
        // hole is an absent key.
        if let Some(found) = crate::object::layout_desc::family_own_key(obj, name) {
            return Some(found.and_then(|(_, slot)| {
                (crate::object::field_get_set::object_field_at_with_live(
                    obj,
                    slot,
                    shape.live_inline_slot_count,
                )
                .bits()
                    != crate::value::TAG_HOLE)
                    .then_some((slot, shape.live_inline_slot_count))
            }));
        }
        let keys = shape.keys as usize as *const crate::array::ArrayHeader;
        if keys.is_null() {
            return (shape.logical_key_count == 0).then_some(None);
        }
        let Some(slot) = crate::object::keys_find_slot_by_bytes_resolved(
            shape.keys_view(),
            shape.logical_key_count,
            name,
        ) else {
            return Some(None);
        };
        let slot = crate::object::key_attrs::key_storage_slot(keys, slot);
        Some(Some((slot, shape.live_inline_slot_count)))
    }
}

fn is_object_value(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_pointer() {
        return false;
    }
    let addr = jsval.as_pointer::<u8>() as usize;
    unsafe {
        crate::value::addr_class::try_read_tracked_gc_header_of_type(
            addr,
            crate::gc_object_type_pat!(),
        )
    }
    .is_some()
        || super::object_ptr_from_value(value).is_some()
}

fn is_array_value(value: f64) -> bool {
    crate::array::js_array_is_array(value).to_bits() == super::TAG_TRUE
}

fn number_of(value: f64) -> f64 {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_number() { value } else { f64::NAN }
}

/// `{ __proto__: null }`, node's empty `_events`, born with its first
/// two listener slots already live (the physical allocation floor), so a
/// rollback reinstalls the exact parent without widening on the next add.
pub(crate) fn new_events_object() -> f64 {
    crate::value::js_nanbox_pointer(crate::object::js_object_alloc_null_proto(0, 2) as i64)
}

/// Which preset `_events` a stream constructor gives its instance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StreamEvents {
    /// `Readable` (and `IncomingMessage`): close, error, data, end, readable.
    Readable,
    /// `Writable`: close, error, prefinish, finish, drain.
    Writable,
    /// `Duplex` (`Transform`, `PassThrough`, `net.Socket`): Writable's keys,
    /// then data, end, readable.
    Duplex,
    /// `OutgoingMessage` (`ServerResponse`, `ClientRequest`): close, error,
    /// finish, prefinish, drain.
    Outgoing,
}

/// node's stream constructors' `this._events ??= { close: undefined, ... }`:
/// born on its fixed layout, an ordinary object of `Object.prototype` whose
/// preset keys hold `undefined`, in node's order. Can collect.
pub(crate) fn new_stream_events_object(kind: StreamEvents) -> f64 {
    use crate::object::runtime_layouts as rl;
    let obj = match kind {
        StreamEvents::Readable => rl::STREAM_EVENTS_READABLE::build_undefined(),
        StreamEvents::Writable => rl::STREAM_EVENTS_WRITABLE::build_undefined(),
        StreamEvents::Duplex => rl::STREAM_EVENTS_DUPLEX::build_undefined(),
        StreamEvents::Outgoing => rl::STREAM_EVENTS_OUTGOING::build_undefined(),
    };
    crate::value::js_nanbox_pointer(obj as i64)
}

/// Compatibility entry point for HTTP extensions that set the response mode
/// after attaching native state.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_response_enter_shape_mode(response: f64) {
    set_shape_mode(response, true);
}

/// Read the same symbol that a program can obtain from an emitter.
pub(super) fn keeps_removed_keys(target: f64) -> bool {
    use crate::object::runtime_layouts::{NP_SYMBOL_SHAPE_MODE, runtime_symbol_value};
    if let Some(mode) = layout_shape_mode(target) {
        return crate::value::js_is_truthy(mode) != 0;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = runtime_symbol_value(&NP_SYMBOL_SHAPE_MODE);
    let mode = unsafe { crate::object::js_object_get_property_key(target.get_nanbox_f64(), key) };
    crate::value::js_is_truthy(mode) != 0
}

pub(crate) fn set_shape_mode(target: f64, on: bool) {
    use crate::object::runtime_layouts::{
        EVENT_EMITTER, NP_SYMBOL_SHAPE_MODE, emitter_slot, runtime_symbol_value,
    };
    use crate::object::slot_value::{Bool, LayoutKey, SlotValue};
    let value: <EVENT_EMITTER::NP_SYMBOL_SHAPE_MODE as LayoutKey>::Value = Bool(on);
    let value = value.bits();
    if create_emitter_slot(target, emitter_slot::SHAPE_MODE, value)
        || layout_symbol_set(target, &NP_SYMBOL_SHAPE_MODE, value)
    {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = runtime_symbol_value(&NP_SYMBOL_SHAPE_MODE);
    unsafe {
        crate::symbol::set_symbol_property_with_strictness(target.get_nanbox_f64(), key, value, 1);
    }
}

fn reset_events(target: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let events = new_events_object();
    if reset_events_fast(target.get_nanbox_f64(), events) {
        return;
    }
    state_set(
        target.get_nanbox_f64(),
        crate::runtime_state_key!(EVENTS_KEY),
        events,
    );
    state_set(
        target.get_nanbox_f64(),
        crate::runtime_state_key!(EVENTS_COUNT_KEY),
        0.0,
    );
}

#[derive(Clone, Copy)]
enum CountChange {
    Increment,
    Decrement,
    SubtractOne,
}

fn adjust_events_count(target: f64, change: CountChange) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = crate::runtime_state_key!(EVENTS_COUNT_KEY);
    let old = get_named(target.get_nanbox_f64(), key);
    let count = scope.root_nanbox_f64(unsafe {
        match change {
            CountChange::SubtractOne => crate::value::js_dynamic_sub(old, 1.0),
            CountChange::Increment | CountChange::Decrement => crate::value::js_numeric_step(
                crate::value::js_to_numeric(old),
                i32::from(matches!(change, CountChange::Increment)),
            ),
        }
    });
    let created =
        crate::object::field_get_set::runtime_read_site::object_receiver(target.get_nanbox_f64())
            .is_some_and(|obj| layout_create(obj, EVENTS_COUNT_KEY, count.get_nanbox_f64()));
    if !created {
        set_named(target.get_nanbox_f64(), key, count.get_nanbox_f64());
    }
    count.get_nanbox_f64()
}

/// The receiver's `_events` when it is an object.
fn events_of(target: f64) -> Option<f64> {
    let events = state_get(target, crate::runtime_state_key!(EVENTS_KEY));
    is_object_value(events).then_some(events)
}

/// node's `EventEmitter.init`: give the receiver its own `_events` (unless it
/// already has one that is not merely inherited), `_eventsCount` and
/// `_maxListeners`. Run by `super()` of a class extending EventEmitter and by
/// `EventEmitter.call(this)`.
pub(crate) fn init_event_emitter_state(target: f64) {
    init_event_emitter_state_with_presence(target, None);
}
/// The constructor's scalar presence proof replaces this same ordinary Get;
/// getters refuse that proof and keep the original shared initialization body.
#[inline(never)]
pub(crate) fn init_event_emitter_state_with_presence(
    target: f64,
    birth: Option<super::constructors::birth_memo::Input>,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let events_key = scope.root_string_ptr(
        crate::string::intern_ascii_literal(EVENTS_KEY) as *mut crate::StringHeader
    );
    let events_on = |holder: f64| {
        events_key.with_const_ptr(|key| {
            crate::object::field_get_set::js_object_get_field_value(holder.to_bits() as i64, key, 0)
        })
    };
    let reset = layout_events_reset(target.get_nanbox_f64()).unwrap_or_else(|| {
        is_undefined(events_on(target.get_nanbox_f64())) || {
            let own = scope.root_nanbox_f64(events_on(target.get_nanbox_f64()));
            let proto = crate::object::js_object_get_prototype_of(target.get_nanbox_f64());
            let inherited = events_on(proto);
            crate::value::js_jsvalue_equals(own.get_nanbox_f64(), inherited) != 0
        }
    });
    if reset {
        reset_events(target.get_nanbox_f64());
    }
    set_shape_mode(target.get_nanbox_f64(), !reset);
    let assign_max = birth.map(|p| p.own_max()).unwrap_or_else(|| {
        crate::value::js_is_truthy(state_get(
            target.get_nanbox_f64(),
            crate::runtime_state_key!(MAX_LISTENERS_KEY),
        )) == 0
    });
    if assign_max {
        use crate::object::slot_value::{Or, Undef};
        max_listeners::write_max_listeners(target.get_nanbox_f64(), Or::A(Undef));
    }
}

/// The reset test of `EventEmitter.init` without a lookup, when `target` is
/// on its instance layout under the sealed, unwritten chain the layout names:
/// an own slot that reads undefined needs the reset. `None` otherwise: a value
/// there can be a map copied from a prototype, which the lookup tells apart.
fn layout_events_reset(target: f64) -> Option<bool> {
    use super::instance_birth as birth;
    let obj = crate::object::field_get_set::runtime_read_site::object_receiver(target)?;
    // SAFETY: `object_receiver` names a live object; a layout slot index is
    // within the object's fields.
    unsafe {
        let layout = birth::instance_layout(obj)?;
        if !birth::on_layout_with_plain_chain(obj, (*layout).layout_id) {
            return None;
        }
        let Some(Some(slot)) = birth::instance_layout_slot(obj, EVENTS_KEY, None) else {
            return None;
        };
        let fields = (obj as *const u8).add(std::mem::size_of::<crate::object::ObjectHeader>())
            as *const u64;
        let own = *fields.add(slot as usize);
        (own == crate::value::TAG_HOLE || own == crate::value::TAG_UNDEFINED).then_some(true)
    }
}

/// The data properties node's `EventEmitter.prototype` carries ahead of its
/// methods: `_events: undefined`, `_eventsCount: 0`, `_maxListeners: undefined`.
pub(crate) fn install_event_emitter_prototype_state(proto: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(proto);
    for (index, value) in [undefined_value(), 0.0, undefined_value()]
        .into_iter()
        .enumerate()
    {
        crate::object::js_object_set_field(
            crate::value::js_nanbox_get_pointer(proto.get_nanbox_f64())
                as *mut crate::object::ObjectHeader,
            index as u32 + 1,
            crate::JSValue::from_bits(value.to_bits()),
        );
    }
}

/// Call `target[name](...args)` with `this = target`, as node's emitter does
/// for `this.emit('newListener', …)`, `this.removeListener(…)` and
/// `this.removeAllListeners(…)`, so a subclass override sees those calls.
/// `None` when the receiver has no callable `name`.
pub(super) fn call_method(
    target: f64,
    name: crate::runtime_state_key::NamedStateKey,
    args: &[f64],
) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let arg_handles = scope.root_nanbox_f64_slice(args);
    let method = get_named(target.get_nanbox_f64(), name);
    if !is_callable_value(method) {
        return None;
    }
    let live_args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arg_handles);
    Some(unsafe {
        crate::closure::native_call_value_this(
            method,
            crate::closure::JsThis::from_f64(target.get_nanbox_f64()),
            live_args.as_ptr(),
            live_args.len(),
        )
    })
}

fn emit_via_method(target: f64, args: &[f64]) {
    if call_method(target, crate::runtime_state_key!(b"emit"), args).is_none()
        && let Some((event, rest)) = args.split_first()
    {
        let _ = emit_stream_event(target, *event, rest);
    }
}

/// node's `stream.emit(event)` for an event the stream raises itself: it goes
/// through the receiver's `emit` method, so a subclass that overrides `emit`
/// (`@fastify/busboy` and its `Dicer` hold back `'finish'` until their parts
/// have ended) sees the event and decides whether it goes out.
pub(super) fn emit_stream_event_via_method(stream: f64, event: f64) {
    emit_via_method(stream, &[event]);
}

/// `listener.listener ?? listener` — a once wrapper's original.
fn unwrap_listener(listener: f64) -> f64 {
    if !is_callable_value(listener) {
        return listener;
    }
    // A function's `listener` (a once wrapper's original). An own miss reads
    // its prototype chain, which can run a getter or build a kind intrinsic
    // and collect: the listener is rooted across the read.
    let scope = crate::gc::RuntimeHandleScope::new();
    let listener = scope.root_nanbox_f64(listener);
    let inner = crate::closure::closure_get_dynamic_prop(
        super::raw_ptr_from_value(listener.get_nanbox_f64()),
        "listener",
    );
    if is_undefined(inner) || inner.to_bits() == crate::value::TAG_NULL {
        listener.get_nanbox_f64()
    } else {
        inner
    }
}

/// The body of node's `onceWrapper`: captures `[target, type, listener,
/// fired]`; the first call removes the wrapper and forwards to the listener.
unsafe extern "C" fn ns_once_wrapper(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    if closure.is_null() {
        return undefined_value();
    }
    if crate::value::js_is_truthy(js_closure_get_capture_f64(closure, 3)) != 0 {
        return undefined_value();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let wrapper = scope.root_nanbox_f64(super::box_pointer(closure as *const u8));
    let target = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let event = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    let listener = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 2));
    // The native argument ABI supplies the values directly. Root before
    // removeListener: its override may run JS and move every argument.
    let args = if argc == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(args, argc)
    };
    let arg_handles = RootedArgs::new(&scope, args);
    let method = get_named(
        target.get_nanbox_f64(),
        crate::runtime_state_key!(b"removeListener"),
    );
    if is_callable_value(method) {
        call_registration(
            method,
            target.get_nanbox_f64(),
            event.get_nanbox_f64(),
            wrapper.get_nanbox_f64(),
        );
    } else {
        remove_stream_listener_for_event(
            target.get_nanbox_f64(),
            event.get_nanbox_f64(),
            wrapper.get_nanbox_f64(),
        );
    }
    let wrapper_ptr = super::raw_ptr_from_value(wrapper.get_nanbox_f64()) as *mut ClosureHeader;
    js_closure_set_capture_f64(wrapper_ptr, 3, f64::from_bits(super::TAG_TRUE));
    if !is_callable_value(listener.get_nanbox_f64()) {
        return undefined_value();
    }
    arg_handles.with_live(|live_args| {
        call_listener_args(
            target.get_nanbox_f64(),
            listener.get_nanbox_f64(),
            live_args,
        )
    })
}

/// `method.call(target, event, listener)` for a method that adds or removes a
/// listener. The emitter's own bodies are entered as they are.
fn call_registration(method: f64, target: f64, event: f64, listener: f64) -> f64 {
    type Body = extern "C" fn(*const ClosureHeader, crate::closure::JsThis, f64, f64) -> f64;
    const OWN: [Body; 5] = [
        ns_on2,
        ns_off2,
        ns_remove_listener2,
        ns_readable_on,
        ns_prepend_listener2,
    ];
    let this = crate::closure::JsThis::from_f64(target);
    // SAFETY: a live value.
    let own = |body: &Body| unsafe { crate::object::enters_body(method, *body as *const u8) };
    if let Some(body) = OWN.into_iter().find(own) {
        return body(
            JSValue::from_bits(method.to_bits()).as_pointer(),
            this,
            event,
            listener,
        );
    }
    let args = [event, listener];
    // SAFETY: live arguments.
    unsafe { crate::closure::native_call_value_this(method, this, args.as_ptr(), args.len()) }
}

/// node's `_onceWrap(target, type, listener)`.
fn once_wrap(target: f64, event: f64, listener: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let event = scope.root_nanbox_f64(event);
    let listener = scope.root_nanbox_f64(listener);
    let wrapper = js_closure_alloc(crate::fn_info!(native_args ns_once_wrapper, 0), 4);
    // SAFETY: a fresh closure of four captures; the roots are read after its birth.
    unsafe {
        crate::closure::closure_install_boxed_captures(
            wrapper,
            &[
                target.get_nanbox_u64(),
                event.get_nanbox_u64(),
                listener.get_nanbox_u64(),
                super::TAG_FALSE,
            ],
        );
    }
    let wrapper = scope.root_nanbox_f64(super::box_pointer(wrapper as *const u8));
    // `.listener` is observable through rawListeners(): node's `function
    // wrapper` with `wrapper.listener = listener`. The bag is born whole on
    // its layout (`length` 0, `name` "wrapper", `listener`), and the closure
    // is re-stamped for it, so a read whose site saw a bag-less listener in
    // the same list still finds the wrapper's `listener`.
    use crate::object::runtime_layouts as rl;
    use crate::object::slot_value::{Arg, Num, Str, init_key, init_leaf_key};
    use rl::STREAM_ONCE_WRAPPER as layout;
    // The listener and wrapper handles span the allocation. Each typed
    // initialization uses the same nonallocating field-store funnel.
    let bag = unsafe {
        let bag = crate::object::layout_desc::perry_alloc_layout(layout::desc());
        init_leaf_key::<layout::SE_ATOM_LENGTH>(bag, Num(0.0));
        init_leaf_key::<layout::SE_ATOM_NAME>(bag, Str::new(rl::SE_ATOM_WRAPPER.string));
        init_key::<layout::SE_ATOM_LISTENER>(bag, Arg::of(listener.get_nanbox_f64()));
        bag
    };
    let installed = crate::closure::closure_install_born_bag(
        super::raw_ptr_from_value(wrapper.get_nanbox_f64()),
        bag,
    );
    debug_assert!(installed, "a fresh once wrapper has no property bag");
    wrapper.get_nanbox_f64()
}

/// Node evaluates the registration method before constructing its wrapper.
fn register_once(
    stream: f64,
    event: f64,
    cb: f64,
    key: crate::runtime_state_key::NamedStateKey,
) -> f64 {
    if !is_callable_value(cb) {
        throw_invalid_listener_type(cb);
    }
    let name = std::str::from_utf8(key.bytes).unwrap_or_default();
    super::throw_if_nullish(stream, name);
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(stream);
    let event = scope.root_nanbox_f64(event);
    let cb = scope.root_nanbox_f64(cb);
    let method = scope.root_nanbox_f64(get_named(target.get_nanbox_f64(), key));
    if !is_callable_value(method.get_nanbox_f64()) {
        crate::node_submodules::diagnostics::throw_type_error_no_code(
            format!("this.{name} is not a function").as_bytes(),
        );
    }
    let wrapper = once_wrap(
        target.get_nanbox_f64(),
        event.get_nanbox_f64(),
        cb.get_nanbox_f64(),
    );
    call_registration(
        method.get_nanbox_f64(),
        target.get_nanbox_f64(),
        event.get_nanbox_f64(),
        wrapper,
    );
    target.get_nanbox_f64()
}

fn register_listener(stream: f64, event: f64, cb: f64, prepend: bool) {
    if !is_callable_value(cb) {
        throw_invalid_listener_type(cb);
    }
    if add_listener_fast(stream, event, cb, prepend) {
        return;
    }
    super::throw_if_nullish(stream, "_events");
    if let Some(kind) = PrimitiveBase::of(stream) {
        put_on_primitive(kind, stream, name_key(EVENTS_KEY), undefined_value(), 1);
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(stream);
    let event = scope.root_nanbox_f64(event);
    let stored = scope.root_nanbox_f64(cb);

    let events_key = crate::runtime_state_key!(EVENTS_KEY);
    let events = scope.root_nanbox_f64(get_named(target.get_nanbox_f64(), events_key));
    let existing = if is_undefined(events.get_nanbox_f64()) {
        events.set_nanbox_f64(new_events_object());
        set_named(target.get_nanbox_f64(), events_key, events.get_nanbox_f64());
        set_named(
            target.get_nanbox_f64(),
            crate::runtime_state_key!(EVENTS_COUNT_KEY),
            0.0,
        );
        undefined_value()
    } else {
        if !is_undefined(get_event_named(
            events.get_nanbox_f64(),
            crate::runtime_state_key!(b"newListener"),
        )) {
            let emit = scope.root_nanbox_f64(get_named(
                target.get_nanbox_f64(),
                crate::runtime_state_key!(b"emit"),
            ));
            let original = get_named(
                stored.get_nanbox_f64(),
                crate::runtime_state_key!(b"listener"),
            );
            let announced = scope.root_nanbox_f64(
                if is_undefined(original) || original.to_bits() == crate::value::TAG_NULL {
                    stored.get_nanbox_f64()
                } else {
                    original
                },
            );
            let meta = name_key(b"newListener");
            let args = [meta, event.get_nanbox_f64(), announced.get_nanbox_f64()];
            unsafe {
                crate::closure::native_call_value_this(
                    emit.get_nanbox_f64(),
                    crate::closure::JsThis::from_f64(target.get_nanbox_f64()),
                    args.as_ptr(),
                    args.len(),
                );
            }
            events.set_nanbox_f64(get_named(target.get_nanbox_f64(), events_key));
        }
        get_key(events.get_nanbox_f64(), event.get_nanbox_f64())
    };
    let existing = scope.root_nanbox_f64(existing);
    if is_undefined(existing.get_nanbox_f64()) {
        set_key(
            events.get_nanbox_f64(),
            event.get_nanbox_f64(),
            stored.get_nanbox_f64(),
        );
        adjust_events_count(target.get_nanbox_f64(), CountChange::Increment);
    } else {
        add_to_existing_listener(
            target.get_nanbox_f64(),
            events.get_nanbox_f64(),
            event.get_nanbox_f64(),
            existing.get_nanbox_f64(),
            stored.get_nanbox_f64(),
            prepend,
        );
    }
}

/// A stream starts flowing (`data`) or reading (`readable`) once it has a
/// listener for it.
fn listener_added(target: f64, event: f64) {
    if super::string_value_eq(event, b"data") {
        super::readable_data_listener_added(target);
    } else if super::string_value_eq(event, b"readable") {
        super::readable_listener_added(target);
    }
}

/// node's `_addListener` once `existing = events[type]` is defined:
///
/// ```js
/// if (typeof existing === 'function') {
///   existing = prepend ? [listener, existing] : [existing, listener];
///   existing[kEmitting] = 0;
///   events[type] = existing;
/// } else {
///   existing = ensureMutableListenerArray(events, type, existing);
///   if (prepend) existing.unshift(listener); else existing.push(listener);
/// }
/// // then the leak check
/// ```
///
/// Anything but a function is a list to node, whatever it is (a Proxy, an
/// ordinary object): it gets the `kEmitting` read, and its own `push` /
/// `unshift`. Nothing else writes `events[type]`.
fn add_to_existing_listener(
    target: f64,
    events: f64,
    event: f64,
    existing: f64,
    listener: f64,
    prepend: bool,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let events = scope.root_nanbox_f64(events);
    let event = scope.root_nanbox_f64(event);
    let existing = scope.root_nanbox_f64(existing);
    let listener = scope.root_nanbox_f64(listener);
    let list = if is_callable_value(existing.get_nanbox_f64()) {
        let (first, second) = if prepend {
            (listener.get_nanbox_f64(), existing.get_nanbox_f64())
        } else {
            (existing.get_nanbox_f64(), listener.get_nanbox_f64())
        };
        let pair = scope.root_nanbox_f64(new_listener_pair(first, second));
        set_key(
            events.get_nanbox_f64(),
            event.get_nanbox_f64(),
            pair.get_nanbox_f64(),
        );
        pair
    } else {
        let list = scope.root_nanbox_f64(ensure_mutable_listener_array(
            events.get_nanbox_f64(),
            event.get_nanbox_f64(),
            existing.get_nanbox_f64(),
        ));
        grow_listener_list(
            events.get_nanbox_f64(),
            event.get_nanbox_f64(),
            list.get_nanbox_f64(),
            listener.get_nanbox_f64(),
            prepend,
        );
        list
    };
    check_listener_limit(
        target.get_nanbox_f64(),
        event.get_nanbox_f64(),
        list.get_nanbox_f64(),
    );
}

/// node's `kEmitting` key (`Symbol('events.emitting')`).
pub(super) fn k_emitting() -> f64 {
    crate::object::runtime_layouts::runtime_symbol_value(
        &crate::object::runtime_layouts::NP_SYMBOL_K_EMITTING,
    )
}

/// node's two-listener list: `[first, second]` with `list[kEmitting] = 0`.
pub(super) fn new_listener_pair(first: f64, second: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let first = scope.root_nanbox_f64(first);
    let second = scope.root_nanbox_f64(second);
    let mut pair = crate::array::js_array_alloc(2);
    pair = crate::array::js_array_push_f64(pair, first.get_nanbox_f64());
    pair = crate::array::js_array_push_f64(pair, second.get_nanbox_f64());
    let pair = scope.root_nanbox_f64(super::box_pointer(pair as *const u8));
    listener_array::start_count(&pair);
    pair.get_nanbox_f64()
}

/// node's `ensureMutableListenerArray(events, type, handler)`: a list an
/// emit is walking (`handler[kEmitting] > 0`) is replaced by its copy,
/// `cloneEventListenerArray`: `arrayClone(handler)` (`length`, then the
/// elements of a 2..6 long list, else the realm's `Array.prototype.slice`),
/// `copy[kEmitting] = 0`, `copy.warned = true` if the list's was, and
/// `events[type] = copy`.
fn ensure_mutable_listener_array(events: f64, event: f64, handler: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let events = scope.root_nanbox_f64(events);
    let event = scope.root_nanbox_f64(event);
    let handler = scope.root_nanbox_f64(handler);
    let emitting = listener_array::emitting(handler.get_nanbox_f64());
    if crate::value::js_is_truthy(crate::builtins::js_rel_gt(emitting, 0.0)) == 0 {
        return handler.get_nanbox_f64();
    }
    let copy = scope.root_nanbox_f64(array_clone(handler.get_nanbox_f64()));
    set_key(copy.get_nanbox_f64(), k_emitting(), 0.0);
    if crate::value::js_is_truthy(get_named(
        handler.get_nanbox_f64(),
        crate::runtime_state_key!(b"warned"),
    )) != 0
    {
        set_named(
            copy.get_nanbox_f64(),
            crate::runtime_state_key!(b"warned"),
            bool_value(true),
        );
    }
    set_key(
        events.get_nanbox_f64(),
        event.get_nanbox_f64(),
        copy.get_nanbox_f64(),
    );
    copy.get_nanbox_f64()
}

/// node's `arrayClone(arr)`: `switch (arr.length)` copies a 2..6 long list
/// element by element; any other length is `ArrayPrototypeSlice(arr)`.
fn array_clone(arr: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = scope.root_nanbox_f64(arr);
    let len = get_named(arr.get_nanbox_f64(), crate::runtime_state_key!(b"length"));
    let n = number_of(len);
    if n.fract() == 0.0 && (2.0..=6.0).contains(&n) {
        let mut items = crate::gc::RootedSlice::with_capacity(n as usize);
        for i in 0..n as u32 {
            items.push(
                scope.root_nanbox_f64(crate::object::js_object_get_index_polymorphic(
                    crate::value::addr_class::number_receiver_for_dispatch(arr.get_nanbox_f64())
                        .to_bits() as i64,
                    i as f64,
                )),
            );
        }
        let mut copy = crate::array::js_array_alloc(items.len() as u32);
        for item in &items {
            copy = crate::array::js_array_push_f64(copy, item.get_nanbox_f64());
        }
        return super::box_pointer(copy as *const u8);
    }
    crate::object::global_this::array_prototype_slice_thunk(
        std::ptr::null(),
        crate::closure::JsThis::from_f64(arr.get_nanbox_f64()),
        undefined_value(),
        undefined_value(),
    )
}

/// `list.push(listener)` / `list.unshift(listener)`: the list's own method,
/// read and called as node does. A real Array whose head the append moved
/// keeps its identity through the forwarding; the own data slot of `events`
/// that still holds the old head is pointed at the new one (the same value,
/// no `[[Set]]`).
fn grow_listener_list(events: f64, event: f64, list: f64, listener: f64, prepend: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let events = scope.root_nanbox_f64(events);
    let event = scope.root_nanbox_f64(event);
    let list = scope.root_nanbox_f64(list);
    let listener = scope.root_nanbox_f64(listener);
    let name: &[u8] = if prepend { b"unshift" } else { b"push" };
    let args = [listener.get_nanbox_f64()];
    if !is_plain_array_head(list.get_nanbox_f64()) {
        // SAFETY: the rooted list and one listener argument.
        unsafe { crate::object::builtin_proto::complete_call(list.get_nanbox_f64(), name, &args) };
        return;
    }
    // A real Array: `Get(list, name)` selects a user function (called) or the
    // realm's builtin, which runs natively here.
    // SAFETY: `args` holds one NaN-boxed value.
    if unsafe {
        crate::object::builtin_proto::redirect_call(list.get_nanbox_f64(), name, args.as_ptr(), 1)
    }
    .is_some()
    {
        return;
    }
    let arr = super::raw_ptr_from_value(list.get_nanbox_f64()) as *mut crate::array::ArrayHeader;
    let grown = if prepend {
        crate::array::js_array_unshift_f64(arr, listener.get_nanbox_f64())
    } else {
        crate::array::js_array_push_f64_spec(arr, listener.get_nanbox_f64())
    };
    let grown = scope.root_nanbox_f64(super::box_pointer(grown as *const u8));
    if grown.get_nanbox_u64() != list.get_nanbox_u64() {
        heal_moved_list(
            events.get_nanbox_f64(),
            event.get_nanbox_f64(),
            list.get_nanbox_f64(),
            grown.get_nanbox_f64(),
        );
    }
}

/// `value` is an ordinary Array head (not a Proxy, not an array-like).
fn is_plain_array_head(value: f64) -> bool {
    let v = JSValue::from_bits(value.to_bits());
    v.is_pointer()
        // SAFETY: `try_read_gc_header` validates the address before reading.
        && unsafe { crate::value::addr_class::try_read_gc_header(v.as_pointer::<u8>() as usize) }
            .is_some_and(|h| crate::gc_type_is_array!(h.obj_type))
}

/// Point the own data slot of `events` for `event` that still holds `old`
/// (a moved array head) at `new`, the same array.
fn heal_moved_list(events: f64, event: f64, old: f64, new: f64) {
    let _ = with_string_bytes(event, |bytes| {
        let Some((map, flags)) = ordinary_object(events) else {
            return;
        };
        // An overflow holds every present own key with its attributes
        // (object model step 4), the null-prototype map's keys among them:
        // its entry for `event` (a fixed-slot reference or a value the table
        // holds itself) is the own data property, read and written through
        // the table as every ordinary own data key of such an object is.
        // SAFETY: `map` is the live object validated above; nothing allocates
        // between the lookup and the store.
        unsafe {
            let table = crate::object::overflow::table(map);
            if !table.is_null() {
                let Some(entry) = crate::object::overflow::find_bytes(table, bytes) else {
                    return;
                };
                let attrs = crate::object::overflow::entry_attrs(
                    table as *const crate::array::ArrayHeader,
                    entry,
                );
                if crate::object::key_attrs::entry_is_plain_writable_data(attrs)
                    && crate::object::overflow::get_from(table, map, entry) == Some(old.to_bits())
                {
                    let _ = crate::object::overflow::store_index(map, entry, new.to_bits());
                }
                return;
            }
        }
        // SAFETY: no call since validating the map can collect.
        let Some(Some((slot, live))) = (unsafe { own_data_slot(map, flags, bytes) }) else {
            return;
        };
        // SAFETY: `own_data_slot` resolved `slot` on the live map.
        let held =
            unsafe { crate::object::field_get_set::object_field_at_with_live(map, slot, live) };
        if held.bits() == old.to_bits() {
            if slot >= live {
                // Past the inline slots: the value was read from the spill.
                crate::object::overflow_set(map as usize, slot as usize, new.to_bits());
                return;
            }
            // SAFETY: the same slot; the store funnel runs the barrier.
            unsafe { crate::object::store_object_field_slot(map, slot as usize, new.to_bits()) };
        }
    });
}

/// node's leak check after a listener joined a list:
///
/// ```js
/// m = _getMaxListeners(target);
/// if (m > 0 && existing.length > m && !existing.warned)
///   warnMaxListenersExceeded(target, type, existing, m);
/// ```
///
/// The warning goes through `process.emitWarning`, a
/// `MaxListenersExceededWarning` naming the emitter, the event and the count.
fn check_listener_limit(target: f64, event: f64, list: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let event = scope.root_nanbox_f64(event);
    let list = scope.root_nanbox_f64(list);
    let max = scope.root_nanbox_f64(stream_max_listeners(target.get_nanbox_f64()));
    if crate::value::js_is_truthy(crate::builtins::js_rel_gt(max.get_nanbox_f64(), 0.0)) == 0 {
        return;
    }
    let len = scope.root_nanbox_f64(listener_array::length(list.get_nanbox_f64()));
    if crate::value::js_is_truthy(crate::builtins::js_rel_gt(
        len.get_nanbox_f64(),
        max.get_nanbox_f64(),
    )) == 0
    {
        return;
    }
    if crate::value::js_is_truthy(listener_array::extra(
        list.get_nanbox_f64(),
        crate::runtime_state_key!(b"warned"),
    )) != 0
    {
        return;
    }
    warn_listener_limit(
        target.get_nanbox_f64(),
        event.get_nanbox_f64(),
        list.get_nanbox_f64(),
        max.get_nanbox_f64(),
    );
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn warn_listener_limit(target: f64, event: f64, list: f64, max: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let max = scope.root_nanbox_f64(max);
    let target = scope.root_nanbox_f64(target);
    let event = scope.root_nanbox_f64(event);
    let list = scope.root_nanbox_f64(list);
    set_named(
        list.get_nanbox_f64(),
        crate::runtime_state_key!(b"warned"),
        bool_value(true),
    );
    let length = get_named(list.get_nanbox_f64(), crate::runtime_state_key!(b"length"));
    let count = template_text(length);
    let type_name = value_text(event.get_nanbox_f64());
    let shown = emitter_inspect_label(target.get_nanbox_f64());
    let text = format!(
        "Possible EventEmitter memory leak detected. {count} {type_name} listeners added to {shown}. MaxListeners is {}. Use emitter.setMaxListeners() to increase limit",
        template_text(max.get_nanbox_f64())
    );
    // The count property in Node's warning options evaluates a separate Get.
    let len = scope.root_nanbox_f64(get_named(
        list.get_nanbox_f64(),
        crate::runtime_state_key!(b"length"),
    ));
    let message = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let warning = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::error::js_error_new_with_message(message) as i64,
    ));
    let name = b"MaxListenersExceededWarning";
    let name = scope.root_nanbox_f64(f64::from_bits(
        JSValue::string_ptr(crate::string::js_string_from_bytes(
            name.as_ptr(),
            name.len() as u32,
        ))
        .bits(),
    ));
    set_named(
        warning.get_nanbox_f64(),
        crate::runtime_state_key!(b"name"),
        name.get_nanbox_f64(),
    );
    set_named(
        warning.get_nanbox_f64(),
        crate::runtime_state_key!(b"emitter"),
        target.get_nanbox_f64(),
    );
    set_named(
        warning.get_nanbox_f64(),
        crate::runtime_state_key!(b"type"),
        event.get_nanbox_f64(),
    );
    set_named(
        warning.get_nanbox_f64(),
        crate::runtime_state_key!(b"count"),
        len.get_nanbox_f64(),
    );
    // node: `process.emitWarning(w)` with the Error itself, which the
    // 'warning' listeners receive as is.
    emit_process_warning(warning.get_nanbox_f64(), &scope);
}

/// node's `inspect(target, { depth: -1 })`, which is the constructor name in
/// brackets and nothing else: the value node's `getConstructorName` would find,
/// read directly.
fn emitter_inspect_label(target: f64) -> String {
    let constructor = get_key(target, name_key(b"constructor"));
    if !is_callable_value(constructor) {
        return "[Object]".to_string();
    }
    let name = value_text(get_key(constructor, name_key(b"name")));
    if name.is_empty() {
        "[Object]".to_string()
    } else {
        format!("[{name}]")
    }
}

/// Dispatch through the live process method, with the warning as its argument.
fn emit_process_warning(warning: f64, scope: &crate::gc::RuntimeHandleScope) {
    let warning = scope.root_nanbox_f64(warning);
    // The warning is raised by the runtime, not by a `process` reference in the
    // program, so no `js_nm_install_process` need have run. Install the bucket
    // the `emitWarning` property dispatches through (idempotent).
    crate::object::js_nm_install_process();
    let process = scope.root_nanbox_f64(crate::object::js_create_native_module_namespace(
        b"process".as_ptr(),
        7,
    ));
    let name = scope.root_string_ptr(crate::string::js_string_from_bytes(
        b"emitWarning".as_ptr(),
        11,
    ));
    let callback = name.with_const_ptr::<crate::string::StringHeader, _>(|name_ptr| {
        crate::object::js_object_get_field_by_name_f64(
            crate::value::js_nanbox_get_pointer(process.get_nanbox_f64())
                as *const crate::object::ObjectHeader,
            name_ptr,
        )
    });
    unsafe {
        crate::closure::native_call_value_this(
            callback,
            crate::closure::JsThis::from_f64(process.get_nanbox_f64()),
            [warning.get_nanbox_f64()].as_ptr(),
            1,
        );
    }
}

fn template_text(value: f64) -> String {
    let text = crate::value::js_jsvalue_to_string_coerce(value);
    crate::validators::received::string_header_to_string(text)
}

/// `String(value)` as Rust text (a symbol renders as `Symbol(desc)`).
fn value_text(value: f64) -> String {
    let text = if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        unsafe { crate::symbol::js_symbol_to_string(value) as *const crate::string::StringHeader }
    } else {
        crate::value::js_jsvalue_to_string(value) as *const crate::string::StringHeader
    };
    if text.is_null() {
        return String::new();
    }
    let value = f64::from_bits(JSValue::string_ptr(text as *mut _).bits());
    with_string_bytes(value, |bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_default()
}

/// node's `checkListener`: `TypeError [ERR_INVALID_ARG_TYPE]: The "listener"
/// argument must be of type function. Received …`.
#[cold]
fn throw_invalid_listener_type(listener: f64) -> ! {
    const NAME: &[u8] = b"listener";
    // SAFETY: a static ASCII name; the validator throws for a non-function.
    unsafe {
        crate::fs::validate::js_validate_event_listener(
            listener.to_bits() as i64,
            NAME.as_ptr(),
            NAME.len() as u32,
        );
    }
    // The validator accepted a value `is_callable_value` refused: still not
    // a listener this emitter can call.
    let msg = b"The \"listener\" argument must be of type function";
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code(s, "ERR_INVALID_ARG_TYPE");
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

fn emit_remove_listener_if_watched(target: f64, events: f64, event: f64, listener: f64) {
    if is_undefined(get_event_named(
        events,
        crate::runtime_state_key!(b"removeListener"),
    )) {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let event = scope.root_nanbox_f64(event);
    let listener = scope.root_nanbox_f64(listener);
    let meta = name_key(b"removeListener");
    emit_via_method(
        target.get_nanbox_f64(),
        &[meta, event.get_nanbox_f64(), listener.get_nanbox_f64()],
    );
}

/// node's `removeListener(type, listener)`. True when a listener was removed.
pub(super) fn remove_stream_listener_for_event(stream: f64, event: f64, cb: f64) -> bool {
    if !super::string_value_eq(event, b"readable") {
        return remove_listener(stream, event, cb);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let removed = remove_listener(stream.get_nanbox_f64(), event, cb);
    super::readable_from_iterator::readable_listener_removed(stream.get_nanbox_f64());
    removed
}

fn remove_listener(stream: f64, event: f64, cb: f64) -> bool {
    if !is_callable_value(cb) {
        throw_invalid_listener_type(cb);
    }
    if remove_only_listener_fast(stream, event, cb) {
        return true;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(stream);
    let event = scope.root_nanbox_f64(event);
    let cb = scope.root_nanbox_f64(cb);
    let events = scope.root_nanbox_f64(get_named(
        target.get_nanbox_f64(),
        crate::runtime_state_key!(EVENTS_KEY),
    ));
    if is_undefined(events.get_nanbox_f64()) {
        return false;
    }
    let list = scope.root_nanbox_f64(get_key(events.get_nanbox_f64(), event.get_nanbox_f64()));
    if is_undefined(list.get_nanbox_f64()) {
        return false;
    }
    let original = crate::runtime_state_key!(b"listener");
    if list.get_nanbox_u64() == cb.get_nanbox_u64()
        || listener_array::extra(list.get_nanbox_f64(), original).to_bits() == cb.get_nanbox_u64()
    {
        adjust_events_count(target.get_nanbox_f64(), CountChange::SubtractOne);
        if keeps_removed_keys(target.get_nanbox_f64()) {
            set_key(
                events.get_nanbox_f64(),
                event.get_nanbox_f64(),
                undefined_value(),
            );
        } else if get_named(
            target.get_nanbox_f64(),
            crate::runtime_state_key!(EVENTS_COUNT_KEY),
        ) == 0.0
        {
            let empty = new_events_object();
            set_named(
                target.get_nanbox_f64(),
                crate::runtime_state_key!(EVENTS_KEY),
                empty,
            );
        } else {
            crate::object::delete_dynamic_value(events.get_nanbox_f64(), event.get_nanbox_f64());
        }
        if !is_undefined(get_event_named(
            events.get_nanbox_f64(),
            crate::runtime_state_key!(b"removeListener"),
        )) {
            let value = get_named(list.get_nanbox_f64(), original);
            let announced = scope.root_nanbox_f64(if crate::value::js_is_truthy(value) != 0 {
                value
            } else {
                cb.get_nanbox_f64()
            });
            let meta = name_key(b"removeListener");
            emit_via_method(
                target.get_nanbox_f64(),
                &[meta, event.get_nanbox_f64(), announced.get_nanbox_f64()],
            );
        }
        return true;
    }
    if is_callable_value(list.get_nanbox_f64()) {
        return false;
    }
    list.set_nanbox_f64(ensure_mutable_listener_array(
        events.get_nanbox_f64(),
        event.get_nanbox_f64(),
        list.get_nanbox_f64(),
    ));
    let len = listener_array::length(list.get_nanbox_f64());
    let mut position = unsafe { crate::value::js_dynamic_sub(len, 1.0) };
    loop {
        if position.is_nan() || position < 0.0 {
            return false;
        }
        let item = listener_array::item(list.get_nanbox_f64(), position);
        if item.to_bits() == cb.get_nanbox_u64()
            || get_named(item, original).to_bits() == cb.get_nanbox_u64()
        {
            break;
        }
        position -= 1.0;
    }
    let first = position == 0.0;
    if !first {
        // Node's spliceOne reads the length on every iteration and calls
        // the receiver's pop after shifting the remaining entries.
        while crate::builtins::js_rel_lt(
            position + 1.0,
            listener_array::length(list.get_nanbox_f64()),
        )
        .to_bits()
            == crate::value::TAG_TRUE
        {
            let next = listener_array::item(list.get_nanbox_f64(), position + 1.0);
            crate::value::js_dyn_index_set_strict(list.get_nanbox_f64(), position, next, 1);
            position += 1.0;
        }
    }
    listener_array::remove_end(list.get_nanbox_f64(), first);
    if listener_array::length(list.get_nanbox_f64()) == 1.0 {
        let survivor = listener_array::item(list.get_nanbox_f64(), 0.0);
        set_key(events.get_nanbox_f64(), event.get_nanbox_f64(), survivor);
    }
    emit_remove_listener_if_watched(
        target.get_nanbox_f64(),
        events.get_nanbox_f64(),
        event.get_nanbox_f64(),
        cb.get_nanbox_f64(),
    );
    true
}

/// On a Readable's preset map, removing `data` still clears shape mode.
/// The count cannot prove either lookup: `_events` is public and the
/// `removeListener` lookup also observes the map's prototype chain.
pub(super) fn data_removal_only_clears_shape_mode(events: f64) -> bool {
    lacks_meta_event(events, b"removeListener")
        && own_get(events, 0, b"data").is_some_and(is_undefined)
}

/// node's `removeAllListeners([type])`: `all` is `arguments.length === 0`, the
/// only case that drains every event. With a `type` the name is used as given —
/// coerced by the `_events` lookup like node's `events[type]` — so an explicit
/// `undefined` removes the `"undefined"` key, not the whole emitter.
pub(super) fn remove_all_stream_listeners(stream: f64, event: f64, all: bool) {
    let readable = all || super::string_value_eq(event, b"readable");
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    remove_all_listeners(stream.get_nanbox_f64(), event, all);
    if readable {
        super::readable_from_iterator::readable_listener_removed(stream.get_nanbox_f64());
    }
}

fn remove_all_listeners(stream: f64, event: f64, all: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(stream);
    let event = scope.root_nanbox_f64(event);
    let Some(events) = events_of(target.get_nanbox_f64()) else {
        return;
    };
    let events = scope.root_nanbox_f64(events);
    if lacks_meta_event(events.get_nanbox_f64(), b"removeListener")
        || is_undefined(get_event_named(
            events.get_nanbox_f64(),
            crate::runtime_state_key!(b"removeListener"),
        ))
    {
        if all {
            reset_events(target.get_nanbox_f64());
        } else if !is_undefined(get_key(events.get_nanbox_f64(), event.get_nanbox_f64())) {
            if adjust_events_count(target.get_nanbox_f64(), CountChange::Decrement) == 0.0 {
                reset_events(target.get_nanbox_f64());
            } else {
                let _ = crate::object::delete_dynamic_value(
                    events.get_nanbox_f64(),
                    event.get_nanbox_f64(),
                );
            }
        }
        set_shape_mode(target.get_nanbox_f64(), false);
        return;
    }
    if all {
        let keys = crate::proxy::js_reflect_own_keys(events.get_nanbox_f64());
        let keys = scope.root_nanbox_f64(keys);
        let keys_arr =
            super::raw_ptr_from_value(keys.get_nanbox_f64()) as *const crate::array::ArrayHeader;
        let len = crate::array::js_array_length(keys_arr);
        for i in 0..len {
            let keys_arr = super::raw_ptr_from_value(keys.get_nanbox_f64())
                as *const crate::array::ArrayHeader;
            let key = crate::array::js_array_get_f64(keys_arr, i);
            if super::string_value_eq(key, b"removeListener") {
                continue;
            }
            remove_all_via_method(target.get_nanbox_f64(), key);
        }
        let meta = name_key(b"removeListener");
        remove_all_via_method(target.get_nanbox_f64(), meta);
        reset_events(target.get_nanbox_f64());
        set_shape_mode(target.get_nanbox_f64(), false);
        return;
    }
    let listeners = scope.root_nanbox_f64(get_key(events.get_nanbox_f64(), event.get_nanbox_f64()));
    if is_callable_value(listeners.get_nanbox_f64()) {
        remove_via_method(
            target.get_nanbox_f64(),
            event.get_nanbox_f64(),
            listeners.get_nanbox_f64(),
        );
    } else if is_array_value(listeners.get_nanbox_f64()) {
        let arr = super::raw_ptr_from_value(listeners.get_nanbox_f64())
            as *const crate::array::ArrayHeader;
        let len = crate::array::js_array_length(arr);
        for i in (0..len).rev() {
            let arr = super::raw_ptr_from_value(listeners.get_nanbox_f64())
                as *const crate::array::ArrayHeader;
            if i >= crate::array::js_array_length(arr) {
                continue;
            }
            let item = crate::array::js_array_get_f64(arr, i);
            remove_via_method(target.get_nanbox_f64(), event.get_nanbox_f64(), item);
        }
    }
}

fn remove_via_method(target: f64, event: f64, listener: f64) {
    if call_method(
        target,
        crate::runtime_state_key!(b"removeListener"),
        &[event, listener],
    )
    .is_none()
    {
        remove_stream_listener_for_event(target, event, listener);
    }
}

fn remove_all_via_method(target: f64, event: f64) {
    if call_method(
        target,
        crate::runtime_state_key!(b"removeAllListeners"),
        &[event],
    )
    .is_none()
    {
        remove_all_stream_listeners(target, event, false);
    }
}

/// The listener (functions or once wrappers) stored for `event`, in order.
fn stored_listeners(target: f64, event: f64) -> crate::gc::HeldValues {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_nanbox_f64(event);
    let Some(events) = events_of(target) else {
        return crate::gc::HeldValues::new();
    };
    let list = get_key(events, event.get_nanbox_f64());
    if is_undefined(list) {
        return crate::gc::HeldValues::new();
    }
    if is_array_value(list) {
        let arr = super::raw_ptr_from_value(list) as *const crate::array::ArrayHeader;
        let len = crate::array::js_array_length(arr);
        return (0..len)
            .map(|i| crate::array::js_array_get_f64(arr, i))
            .collect();
    }
    if is_callable_value(list) {
        return std::iter::once(list).collect();
    }
    crate::gc::HeldValues::new()
}

pub(super) fn stream_listener_count_for_event(stream: f64, event: f64) -> usize {
    if let Some(list) = listeners_of_fast(stream, event) {
        return listener_list_len(list);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_nanbox_f64(event);
    let Some(events) = events_of(stream) else {
        return 0;
    };
    listener_list_len(get_key(events, event.get_nanbox_f64()))
}

/// How many listeners one `_events` entry holds.
fn listener_list_len(list: f64) -> usize {
    if is_undefined(list) {
        0
    } else if is_callable_value(list) {
        1
    } else if is_array_value(list) {
        crate::array::js_array_length(super::raw_ptr_from_value(list) as *const _) as usize
    } else {
        0
    }
}

/// node's `eventNames()`: `Reflect.ownKeys(this._events)` while any remain.
fn stream_event_names_array(stream: f64) -> *mut crate::array::ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(stream);
    let count = number_of(state_get(
        target.get_nanbox_f64(),
        crate::runtime_state_key!(EVENTS_COUNT_KEY),
    ));
    match events_of(target.get_nanbox_f64()) {
        Some(events) if count > 0.0 => {
            let events = scope.root_nanbox_f64(events);
            let keys =
                scope.root_nanbox_f64(crate::proxy::js_reflect_own_keys(events.get_nanbox_f64()));
            // A removed listener leaves its key, `undefined`; it names no event.
            let keys_at = || super::raw_ptr_from_value(keys.get_nanbox_f64()) as *const _;
            let len = crate::array::js_array_length(keys_at());
            let names = scope.root_nanbox_f64(super::box_pointer(
                crate::array::js_array_alloc(len) as *const u8,
            ));
            for i in 0..len {
                let key = crate::array::js_array_get_f64(keys_at(), i);
                if !is_undefined(get_key(events.get_nanbox_f64(), key)) {
                    // `get_key` can run a getter whose allocation moves the key.
                    let key = crate::array::js_array_get_f64(keys_at(), i);
                    let names_ptr = super::raw_ptr_from_value(names.get_nanbox_f64())
                        as *mut crate::array::ArrayHeader;
                    // The allocation reserved `len` slots, so the push never moves it.
                    crate::array::js_array_push_f64(names_ptr, key);
                }
            }
            super::raw_ptr_from_value(names.get_nanbox_f64()) as *mut crate::array::ArrayHeader
        }
        _ => crate::array::js_array_alloc(0),
    }
}

/// `listeners(type)` (unwrapped) or `rawListeners(type)` (once wrappers kept).
fn stream_listeners_array_for_event(
    stream: f64,
    event: f64,
    raw: bool,
) -> *mut crate::array::ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stored = stored_listeners(stream, event);
    let stored = scope.root_nanbox_f64_slice(&stored);
    let mut values = crate::gc::RootedSlice::with_capacity(stored.len());
    for handle in &stored {
        let listener = handle.get_nanbox_f64();
        // Rooted as it is read: the next read can collect.
        values.push(scope.root_nanbox_f64(if raw {
            listener
        } else {
            unwrap_listener(listener)
        }));
    }
    // `js_array_alloc` reserves the capacity, so no push below allocates and
    // the rooted values stay current across the loop.
    let mut out = crate::array::js_array_alloc(values.len() as u32);
    for handle in &values {
        out = crate::array::js_array_push_f64(out, handle.get_nanbox_f64());
    }
    out
}

pub(super) fn call_listener_args(stream: f64, listener: f64, args: &[f64]) -> f64 {
    // SAFETY: the caller's live arguments.
    if let Some(result) = unsafe {
        crate::closure::call_direct_body(listener, crate::closure::JsThis::from_f64(stream), args)
    } {
        return result;
    }
    let this = crate::closure::JsThis::from_f64(stream);
    // SAFETY: a live value; the wrapper's body takes the arguments as they are.
    unsafe {
        if crate::object::enters_body(listener, ns_once_wrapper as *const u8) {
            let wrapper = JSValue::from_bits(listener.to_bits()).as_pointer();
            return ns_once_wrapper(wrapper, this, args.as_ptr(), args.len());
        }
    }
    if !is_callable_value(listener) {
        return f64::from_bits(super::TAG_UNDEFINED);
    }
    unsafe { crate::closure::native_call_value_this(listener, this, args.as_ptr(), args.len()) }
}

/// node's `emitUnhandledRejectionOrErr`: a captured listener rejection goes to
/// the emitter's `[Symbol.for('nodejs.rejection')](err, type, ...args)` when
/// it has one, else to `emit('error', err)` with capture switched off for that
/// emit. Captures `[emitter, type, argsArray]`.
pub(super) extern "C" fn ns_capture_rejection(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if closure.is_null() {
        return undefined_value();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let event = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 1));
    let args = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 2));
    let reason = scope.root_nanbox_f64(reason);
    let hook_key = unsafe { crate::symbol::js_symbol_for(name_key(b"nodejs.rejection")) };
    let hook = scope.root_nanbox_f64(get_key(stream.get_nanbox_f64(), hook_key));
    if is_callable_value(hook.get_nanbox_f64()) {
        let mut call_args = vec![reason.get_nanbox_f64(), event.get_nanbox_f64()];
        if is_array_value(args.get_nanbox_f64()) {
            let arr = super::raw_ptr_from_value(args.get_nanbox_f64())
                as *const crate::array::ArrayHeader;
            for i in 0..crate::array::js_array_length(arr) {
                call_args.push(crate::array::js_array_get_f64(arr, i));
            }
        }
        unsafe {
            crate::closure::native_call_value_this(
                hook.get_nanbox_f64(),
                crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
                call_args.as_ptr(),
                call_args.len(),
            );
        }
        return undefined_value();
    }
    set_capture_rejections(stream.get_nanbox_f64(), false);
    let error = name_key(b"error");
    emit_via_method(stream.get_nanbox_f64(), &[error, reason.get_nanbox_f64()]);
    set_capture_rejections(stream.get_nanbox_f64(), true);
    undefined_value()
}

/// [[Set]] of the emitter key in `slot`, absent from an object on its own
/// instance layout (`create_absent`): every such layout holds an emitter's
/// keys at [`emitter_slot`]. `false`, having changed nothing, otherwise.
///
/// [`emitter_slot`]: crate::object::runtime_layouts::emitter_slot
fn create_emitter_slot(target: f64, slot: u32, value: f64) -> bool {
    crate::object::field_get_set::runtime_read_site::object_receiver(target).is_some_and(|obj| {
        // SAFETY: a live ordinary object; the word names the layout checked.
        unsafe { super::instance_birth::create_absent(obj, (*obj).parent_class_id, slot, value) }
    })
}

/// [[Set]] of runtime symbol `atom` on an object born on its instance layout,
/// done in its slot: an own writable data property is overwritten; an absent
/// key of the layout is created (`create_absent`). `false`, having changed
/// nothing, for anything else.
fn layout_symbol_set(
    target: f64,
    atom: &'static crate::object::layout_desc::StaticAtom,
    value: f64,
) -> bool {
    use crate::object::shaped_symbols as sym;
    let (Some(obj), Some(symbol)) = (
        crate::object::field_get_set::runtime_read_site::object_receiver(target),
        crate::object::runtime_layouts::bound_runtime_symbol(atom),
    ) else {
        return false;
    };
    // SAFETY: `object_receiver` names a live ordinary object; one on an
    // instance layout keeps its attributes in its key list.
    unsafe {
        let Some(layout) = super::instance_birth::instance_layout(obj) else {
            return false;
        };
        sym::store_own_data(obj, symbol, value.to_bits(), false)
            || sym::listed_slot(obj, symbol).is_some_and(|slot| {
                super::instance_birth::create_absent(obj, (*layout).layout_id, slot, value)
            })
    }
}

fn write_capture(
    target: f64,
    value: <crate::object::runtime_layouts::EVENT_EMITTER::NP_SYMBOL_K_CAPTURE as crate::object::slot_value::LayoutKey>::Value,
) {
    use crate::object::runtime_layouts::{NP_SYMBOL_K_CAPTURE, emitter_slot, runtime_symbol_value};
    use crate::object::slot_value::SlotValue;
    let value = value.bits();
    if create_emitter_slot(target, emitter_slot::CAPTURE, value)
        || layout_symbol_set(target, &NP_SYMBOL_K_CAPTURE, value)
    {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let value = scope.root_nanbox_f64(value);
    let key = runtime_symbol_value(&NP_SYMBOL_K_CAPTURE);
    unsafe {
        crate::symbol::set_symbol_property_with_strictness(
            target.get_nanbox_f64(),
            key,
            value.get_nanbox_f64(),
            1,
        );
    }
}

fn set_capture_rejections(target: f64, enabled: bool) {
    use crate::object::slot_value::{Bool, Or};
    write_capture(target, Or::A(Bool(enabled)));
}

fn bool_value(value: bool) -> f64 {
    f64::from_bits(if value {
        super::TAG_TRUE
    } else {
        super::TAG_FALSE
    })
}

#[path = "node_stream_event_emitter_capture.rs"]
mod capture_default;
#[cfg(test)]
pub(crate) use capture_default::emitter_capture_default;

/// node's `EventEmitter.init(opts)` capture step: a truthy
/// `opts.captureRejections` must be a boolean, and turns capture on.
pub(crate) fn init_event_emitter_capture(target: f64, options: f64) {
    use crate::object::slot_value::Or;
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let options = scope.root_nanbox_f64(options);
    let read = || {
        get_named(
            options.get_nanbox_f64(),
            crate::runtime_state_key!(b"captureRejections"),
        )
    };
    if matches!(
        options.get_nanbox_u64(),
        super::TAG_NULL | super::TAG_UNDEFINED
    ) || crate::value::js_is_truthy(read()) == 0
    {
        let default = capture_default::read_default();
        write_capture(target.get_nanbox_f64(), Or::B(default));
        return;
    }
    let validated = read();
    if !matches!(validated.to_bits(), super::TAG_TRUE | super::TAG_FALSE) {
        let message = format!(
            "The \"options.captureRejections\" property must be of type boolean. Received {}",
            crate::fs::validate::describe_received(validated)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    let enabled = crate::value::js_is_truthy(read()) != 0;
    set_capture_rejections(target.get_nanbox_f64(), enabled);
}

fn capture_rejections_enabled(target: f64) -> bool {
    use crate::object::runtime_layouts::{NP_SYMBOL_K_CAPTURE, runtime_symbol_value};
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = runtime_symbol_value(&NP_SYMBOL_K_CAPTURE);
    let value = unsafe { crate::object::js_object_get_property_key(target.get_nanbox_f64(), key) };
    crate::value::js_is_truthy(value) != 0
}

/// Mark an async listener's returned promise handled when its rejection is to
/// be swallowed (Node's Readable `data` path), so it is not reported as an
/// unhandled rejection at program end (#1545).
fn swallow_listener_rejection(result: f64) {
    if crate::promise::js_value_is_promise(result) == 0 {
        return;
    }
    let promise = crate::value::js_nanbox_get_pointer(result) as *mut crate::promise::Promise;
    if !promise.is_null() {
        crate::promise::mark_rejection_handled(promise);
    }
}

/// node's `addCatch`: route a listener's rejected promise to
/// [`ns_capture_rejection`] with the emit's type and arguments.
fn capture_listener_rejection(stream: f64, event: f64, args: &[f64], result: f64) {
    if crate::promise::js_value_is_promise(result) == 0 {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let event = scope.root_nanbox_f64(event);
    let result = scope.root_nanbox_f64(result);
    let arg_handles = scope.root_nanbox_f64_slice(args);
    let mut arr = crate::array::js_array_alloc(arg_handles.len() as u32);
    for handle in &arg_handles {
        arr = crate::array::js_array_push_f64(arr, handle.get_nanbox_f64());
    }
    let arr = scope.root_nanbox_f64(super::box_pointer(arr as *const u8));
    let on_rejected = js_closure_alloc(
        crate::fn_info!(ns_capture_rejection, 1; with_declared(1)),
        3,
    );
    js_closure_set_capture_f64(on_rejected, 0, stream.get_nanbox_f64());
    js_closure_set_capture_f64(on_rejected, 1, event.get_nanbox_f64());
    js_closure_set_capture_f64(on_rejected, 2, arr.get_nanbox_f64());
    let promise = crate::value::js_nanbox_get_pointer(result.get_nanbox_f64())
        as *mut crate::promise::Promise;
    if promise.is_null() {
        return;
    }
    crate::promise::js_promise_then(promise, std::ptr::null(), on_rejected);
}

pub(super) fn emit_stream_event_from_array(
    stream: f64,
    event: f64,
    args_arr: *const crate::array::ArrayHeader,
) -> f64 {
    let len = if args_arr.is_null() {
        0
    } else {
        crate::array::js_array_length(args_arr)
    };
    let mut args = [undefined_value(); 4];
    if len as usize > args.len() {
        let args: crate::gc::HeldValues = (0..len)
            .map(|i| crate::array::js_array_get_f64(args_arr, i))
            .collect();
        return emit_stream_event(stream, event, &args);
    }
    for i in 0..len {
        args[i as usize] = crate::array::js_array_get_f64(args_arr, i);
    }
    emit_stream_event(stream, event, &args[..len as usize])
}

#[path = "node_stream_event_emitter/fresh_init.rs"]
mod fresh_init;
pub(crate) use fresh_init::{init_fresh_emitter, init_newborn_emitter};

#[path = "node_stream_event_emitter/listener_array.rs"]
mod listener_array;

#[path = "node_stream_event_emitter/emit.rs"]
mod emit;
pub(crate) use emit::{RootedArgs, emit_stream_event, emit_stream_event_rooted};
