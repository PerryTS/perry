//! Node tracks active emits on the listener array itself
//! (`handler[kEmitting]++` before the walk, `--` in its `finally`). A
//! listener may alias that array from another event map or inspect it
//! through a setter; `_addListener` and `removeListener` copy a list whose
//! count is above zero (`ensure_mutable_listener_array`).
//!
//! A list is almost always the plain Array node's own `_addListener` built.
//! The helpers below read and write such a list in place and leave every
//! other value (a Proxy, an array-like, a list with accessors, a written
//! `Array.prototype`) to the ordinary property operations.
use super::*;
use crate::array::ArrayHeader;
use crate::gc::RuntimeHandle;
use crate::object::builtin_proto::{pristine, BuiltinProto};

/// `list` as a live plain Array whose elements no accessor and no indexed
/// prototype key diverts, with its header's object flags.
fn plain_list(list: f64) -> Option<(*mut ArrayHeader, u16)> {
    let value = JSValue::from_bits(list.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let addr = value.as_pointer::<u8>() as usize;
    // SAFETY: the header read validates the address; the Array header is read
    // only on a live, unforwarded Array.
    unsafe {
        let header = crate::value::addr_class::try_read_gc_header(addr)?;
        if crate::gc_type_is_not_array!(header.obj_type)
            || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return None;
        }
        let arr = addr as *mut ArrayHeader;
        ((*arr).length <= (*arr).capacity
            && !crate::array::array_has_element_descriptors_resolved(arr)
            && !crate::array::array_index_fast_path_invalid_for(header._reserved))
        .then_some((arr, header._reserved))
    }
}

/// `list.length`.
pub(super) fn length(list: f64) -> f64 {
    match plain_list(list) {
        // SAFETY: `plain_list` answers a live Array.
        Some((arr, _)) => f64::from(unsafe { (*arr).length }),
        None => get_named(list, crate::runtime_state_key!(b"length")),
    }
}

/// `list[index]`.
pub(super) fn item(list: f64, index: f64) -> f64 {
    match plain_list(list) {
        Some((arr, _)) => crate::array::js_array_get_f64(arr, index as u32),
        None => crate::value::js_dyn_index_get(list, index),
    }
}

/// `list[name]` for a name neither an Array nor the realm's unwritten
/// prototypes define (`listener`, `warned`).
pub(super) fn extra(list: f64, name: crate::runtime_state_key::NamedStateKey) -> f64 {
    if lacks_own(list, name.bytes) && pristine(BuiltinProto::Array) {
        return undefined_value();
    }
    get_named(list, name)
}

/// Is `list` a plain Array without an own property `name`?
fn lacks_own(list: f64, name: &[u8]) -> bool {
    plain_list(list).is_some_and(|(arr, _)| {
        // SAFETY: a live Array; its property bag is a live ordinary object.
        let bag = unsafe { (*arr).named };
        bag.is_null()
            || own_slot_of(crate::value::js_nanbox_pointer(bag as i64), 0, name)
                .is_some_and(|(_, _, slot)| slot.is_none())
    })
}

/// The property bag of the plain Array `list` and its own `kEmitting` count.
fn own_count(list: f64) -> Option<(f64, f64)> {
    let (arr, flags) = plain_list(list)?;
    // SAFETY: a live Array; its bag, when it has one, is a live ordinary
    // object the runtime births.
    unsafe {
        let bag = (*arr).named;
        if bag.is_null() || flags & crate::gc::OBJ_FLAG_FROZEN != 0 {
            return None;
        }
        let key = (k_emitting().to_bits() & crate::value::POINTER_MASK) as usize;
        let count = f64::from_bits(crate::object::shaped_symbols::own_data_value(bag, key)?);
        (!count.is_nan()).then(|| (crate::value::js_nanbox_pointer(bag as i64), count))
    }
}

/// `list[kEmitting]`.
pub(super) fn emitting(list: f64) -> f64 {
    own_count(list).map_or_else(|| get_key(list, k_emitting()), |(_, count)| count)
}

/// `pair[kEmitting] = 0` on a fresh Array.
pub(super) fn start_count(pair: &RuntimeHandle<'_>) {
    if pristine(BuiltinProto::Array) {
        let arr = super::super::raw_ptr_from_value(pair.get_nanbox_f64()) as *mut ArrayHeader;
        // SAFETY: the rooted fresh Array; the bag is used before anything
        // else allocates.
        let stored = unsafe {
            let bag = crate::array::array_property_bag_ensure(arr);
            store_symbol(crate::value::js_nanbox_pointer(bag as i64), 0.0)
        };
        if stored {
            return;
        }
    }
    set_key(pair.get_nanbox_f64(), k_emitting(), 0.0);
}

fn store_symbol(bag: f64, count: f64) -> bool {
    // SAFETY: a live property bag and a symbol value.
    unsafe {
        crate::object::layout_probe::symbol_store(bag.to_bits(), k_emitting().to_bits(), count)
    }
}

/// `list.shift()` / `list.pop()`: the realm's method runs natively, any other
/// is called.
pub(super) fn remove_end(list: f64, first: bool) {
    let name: &[u8] = if first { b"shift" } else { b"pop" };
    if pristine(BuiltinProto::Array) && lacks_own(list, name) {
        let arr = super::super::raw_ptr_from_value(list) as *mut ArrayHeader;
        if first {
            crate::array::js_array_shift_f64(arr);
        } else {
            crate::array::js_array_pop_f64(arr);
        }
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(list);
    let method = if first {
        get_named(list.get_nanbox_f64(), crate::runtime_state_key!(b"shift"))
    } else {
        get_named(list.get_nanbox_f64(), crate::runtime_state_key!(b"pop"))
    };
    // SAFETY: a call without arguments.
    unsafe {
        crate::closure::native_call_value_this(
            method,
            crate::closure::JsThis::from_f64(list.get_nanbox_f64()),
            std::ptr::null(),
            0,
        );
    }
}

pub(super) fn step_emitting(list: &RuntimeHandle<'_>, increment: bool) {
    if let Some((bag, count)) = own_count(list.get_nanbox_f64()) {
        if store_symbol(bag, if increment { count + 1.0 } else { count - 1.0 }) {
            return;
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(k_emitting());
    unsafe {
        let count = crate::symbol::js_object_get_symbol_property(
            list.get_nanbox_f64(),
            key.get_nanbox_f64(),
        );
        let numeric = crate::value::js_to_numeric(count);
        let new_count = crate::value::js_numeric_step(numeric, i32::from(increment));
        crate::symbol::set_symbol_property_with_strictness(
            list.get_nanbox_f64(),
            key.get_nanbox_f64(),
            new_count,
            1,
        );
    }
}
