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
use crate::object::builtin_proto::{BuiltinProto, pristine};

/// `list` as a live plain Array whose elements no accessor and no indexed
/// prototype key diverts, with its header's object flags.
fn plain_list(list: f64) -> Option<(*mut ArrayHeader, u16)> {
    let header = crate::value::addr_class::pointer_value_header(list.to_bits())?;
    let addr = (list.to_bits() & crate::value::POINTER_MASK) as usize;
    // SAFETY: the Array header is read only on a live, unforwarded Array.
    unsafe {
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

/// The listener an emit calls at `index`, or `None` past the end of the list.
pub(super) fn next(list: &RuntimeHandle<'_>, index: u32) -> Option<f64> {
    if let Some((arr, _)) = plain_list(list.get_nanbox_f64()) {
        // SAFETY: `plain_list` answers a live dense Array.
        unsafe {
            if index >= (*arr).length {
                return None;
            }
            let held = *crate::array::array_elements_ptr(arr).add(index as usize);
            if held != crate::value::TAG_HOLE {
                return Some(f64::from_bits(held));
            }
        }
    }
    let index = f64::from(index);
    let length = length(list.get_nanbox_f64());
    // The length read can run a getter: the root is read again after it.
    (crate::builtins::js_rel_lt(index, length).to_bits() == crate::value::TAG_TRUE)
        .then(|| item(list.get_nanbox_f64(), index))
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

/// The property bag of the plain, unfrozen Array `list`: a live ordinary
/// object the runtime births.
fn bag_of(list: f64) -> Option<*mut crate::object::ObjectHeader> {
    let (arr, flags) = plain_list(list)?;
    // SAFETY: a live Array.
    let bag = unsafe { (*arr).named };
    (!bag.is_null() && flags & crate::gc::OBJ_FLAG_FROZEN == 0).then_some(bag)
}

/// The property bag of `list`, the slot of its own writable `kEmitting` and
/// the count it holds.
fn own_count(list: f64) -> Option<(*mut crate::object::ObjectHeader, u32, f64)> {
    let bag = bag_of(list)?;
    let key = (k_emitting().to_bits() & crate::value::POINTER_MASK) as usize;
    // SAFETY: a live bag and a live symbol.
    let (slot, bits) =
        unsafe { crate::object::shaped_symbols::own_writable_slot(bag, key, false) }?;
    let count = f64::from_bits(bits);
    (!count.is_nan()).then_some((bag, slot, count))
}

/// The place of `kEmitting` among the own keys of a list the emitter made: an
/// Array's bag is born with room for `@@iterator` alone.
const COUNT_KEY: u32 = 1;

/// [`own_count`] of an ordinary bag that names `kEmitting` at [`COUNT_KEY`]
/// and holds a Number in a slot of any type: [`store_number`] may write it.
fn born_count(bag: *mut crate::object::ObjectHeader) -> Option<f64> {
    // SAFETY: a live bag; its layout's key list is dense and never a table.
    unsafe {
        if crate::object::overflow::shadowed(bag) {
            return None;
        }
        let record = crate::object::shapes::shape_record_of_receiver((*bag).shape_word())?;
        let keys = record.keys() as usize as *const ArrayHeader;
        if record.logical_key_count() <= COUNT_KEY
            || record.lane(COUNT_KEY) != crate::object::field_rep::REP_ANY
            || !record.kind_is(crate::object::shapes::ShapeObjectKind::Ordinary)
            || *crate::array::array_elements_ptr(keys).add(COUNT_KEY as usize)
                != k_emitting().to_bits()
            || crate::object::key_attrs::layout_keys_entry(keys, COUNT_KEY) != 0
            || crate::object::key_attrs::key_storage_slot(keys, COUNT_KEY) != COUNT_KEY
            || record.live_inline_slot_count() <= COUNT_KEY
        {
            return None;
        }
        let bits = slot_bits(bag, COUNT_KEY);
        JSValue::from_bits(bits)
            .is_number()
            .then_some(f64::from_bits(bits))
    }
}

/// `bag[COUNT_KEY] = count` over a Number: neither word names a cell.
///
/// # Safety
/// [`born_count`] answered for the live `bag`, which still has that layout.
unsafe fn store_number(bag: *mut crate::object::ObjectHeader, count: f64) {
    // GC_STORE_AUDIT(POINTER_FREE): a Number over a Number.
    unsafe {
        crate::meta_slots_of!(crate::meta_obj_runtime_born!(bag))
            .cast::<u64>()
            .add(COUNT_KEY as usize)
            .write(count.to_bits());
    }
}

/// `list[kEmitting]`.
pub(super) fn emitting(list: f64) -> f64 {
    own_count(list).map_or_else(|| get_key(list, k_emitting()), |(_, _, count)| count)
}

/// The slot of a list's count while an emit walks it, valid for as long as
/// the list's property bag keeps the layout word it was found under: the word
/// names the key list with its attributes, and an unshadowed word proves that
/// no key lives outside it.
#[derive(Clone, Copy)]
pub(super) struct CountSlot {
    word: u32,
    slot: u32,
    /// [`born_count`] found it.
    born: bool,
}

/// node's `handler[kEmitting]++` before the walk.
pub(super) fn enter(list: &RuntimeHandle<'_>) -> Option<CountSlot> {
    if let Some(bag) = bag_of(list.get_nanbox_f64())
        && let Some(count) = born_count(bag)
    {
        // SAFETY: the count was found on the live bag.
        unsafe {
            store_number(bag, count + 1.0);
            return Some(CountSlot {
                word: (*bag).parent_class_id,
                slot: COUNT_KEY,
                born: true,
            });
        }
    }
    let Some((bag, slot, count)) = own_count(list.get_nanbox_f64()) else {
        step_generic(list, true);
        return None;
    };
    // SAFETY: the slot was found on the live bag.
    unsafe {
        let word = (*bag).parent_class_id;
        crate::object::store_object_field_slot(bag, slot as usize, (count + 1.0).to_bits());
        (word == (*bag).parent_class_id && word & crate::object::overflow::SHADOW_BIT == 0)
            .then_some(CountSlot {
                word,
                slot,
                born: false,
            })
    }
}

/// node's `handler[kEmitting]--` in the `finally` of the walk.
pub(super) fn leave(list: &RuntimeHandle<'_>, held: Option<CountSlot>) {
    let value = list.get_nanbox_f64();
    if let Some(held) = held.filter(|held| held.born)
        && let Some(bag) = bag_of(value)
    {
        // SAFETY: a live bag; under the same word it is the one `enter` found.
        unsafe {
            let bits = slot_bits(bag, COUNT_KEY);
            if (*bag).parent_class_id == held.word && JSValue::from_bits(bits).is_number() {
                store_number(bag, f64::from_bits(bits) - 1.0);
                return;
            }
        }
    }
    let found = held
        .and_then(|held| count_at(value, held))
        .or_else(|| own_count(value));
    match found {
        // SAFETY: the slot was found on the live bag.
        Some((bag, slot, count)) => unsafe {
            crate::object::store_object_field_slot(bag, slot as usize, (count - 1.0).to_bits());
        },
        None => step_generic(list, false),
    }
}

/// [`own_count`] of a list whose bag still has the layout of `held`.
fn count_at(list: f64, held: CountSlot) -> Option<(*mut crate::object::ObjectHeader, u32, f64)> {
    let bag = bag_of(list)?;
    // SAFETY: a live bag; `enter` found the slot under this word.
    let bits =
        unsafe { crate::object::shaped_symbols::held_writable_slot(bag, held.word, held.slot) }?;
    let count = f64::from_bits(bits);
    (!count.is_nan()).then_some((bag, held.slot, count))
}

/// `pair[kEmitting] = 0` on a fresh Array.
pub(super) fn start_count(pair: &RuntimeHandle<'_>) {
    if pristine(BuiltinProto::Array) {
        let arr = super::super::raw_ptr_from_value(pair.get_nanbox_f64()) as *mut ArrayHeader;
        // SAFETY: the rooted fresh Array; the bag is used before anything
        // else allocates.
        let stored = unsafe {
            let bag = crate::array::array_property_bag_ensure_with_room(arr);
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

/// The same step on any other value, by its property operations.
fn step_generic(list: &RuntimeHandle<'_>, increment: bool) {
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

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn listener(_: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
        undefined_value()
    }

    /// A list the emitter made counts its walks in an inline slot, found once per
    /// walk, and a change during a walk is a change of a copy.
    #[test]
    fn a_walk_counts_in_the_slot_it_found() {
        crate::gc::initialize_runtime_fixture();
        let scope = crate::gc::RuntimeHandleScope::new();
        let emitter = scope.root_nanbox_f64(crate::node_stream::js_event_emitter_object_new(
            undefined_value(),
        ));
        let event = scope.root_nanbox_f64(name_key(b"x"));
        let on = || {
            let callback = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
                crate::fn_info!(listener, 0),
                0,
            ) as i64);
            super::super::super::js_node_stream_method_on(
                super::super::super::raw_ptr_from_value(emitter.get_nanbox_f64()) as i64,
                event.get_nanbox_f64(),
                callback,
            );
        };
        let list = || listeners_of_fast(emitter.get_nanbox_f64(), event.get_nanbox_f64()).unwrap();
        on();
        on();
        let walked = scope.root_nanbox_f64(list());
        assert_eq!(emitting(walked.get_nanbox_f64()), 0.0);
        let bag = bag_of(walked.get_nanbox_f64()).unwrap();
        assert!(born_count(bag).is_some());
        let outer = enter(&walked);
        let inner = enter(&walked);
        assert!(outer.is_some() && inner.is_some());
        assert_eq!(emitting(walked.get_nanbox_f64()), 2.0);
        leave(&walked, inner);
        on();
        assert_ne!(list().to_bits(), walked.get_nanbox_u64());
        assert_eq!(length(walked.get_nanbox_f64()), 2.0);
        assert_eq!(length(list()), 3.0);
        leave(&walked, outer);
        assert_eq!(emitting(walked.get_nanbox_f64()), 0.0);
    }
}
