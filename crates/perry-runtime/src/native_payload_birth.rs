//! An instance born in its construction's final shape.
//!
//! Every instance an [`alloc_with_state`](super::alloc_with_state) call site
//! makes gets the same own keys in the same order with the same attributes:
//! the private payload key, the site's own data keys, the hidden JS-state
//! key, then the family's own
//! accessors (node's per-instance getters such as `StatementSync`'s
//! `sourceSQL`). Its JS state object, a null-prototype object, likewise gets
//! the site's state keys. So both shapes are facts of the call site. The
//! site's first birth in an agent builds them key by key through the ordinary
//! define paths and records the two ShapeIds the objects reached in the site's
//! [`BirthMemo`]; every later birth allocates each object directly in its
//! recorded shape and fills the slots: no key-add transition, no by-name
//! store, no accessor install. Each record is re-validated on every use
//! (`shapes::shape_is_filled_birth` and its attributed form), and ShapeIds
//! are never reused, so a record that no longer names those facts simply
//! stops replaying.

use super::*;
use crate::codegen_abi::LayoutWord;

/// One own accessor an instance is born with. The getter and setter are the
/// per-realm singleton closures of `get` / `set`.
#[derive(Clone, Copy)]
pub struct OwnAccessor {
    pub name: &'static str,
    pub get: *const crate::closure::JsFunctionInfo,
    pub set: Option<*const crate::closure::JsFunctionInfo>,
    pub enumerable: bool,
    pub configurable: bool,
}

/// A call site's recorded final shapes: the instance's ShapeId in the high
/// half, its JS state's in the low half (0 = none recorded). Per agent, like
/// ShapeIds. Declare one with [`birth_memo!`](crate::birth_memo).
pub type BirthMemo = std::thread::LocalKey<std::cell::Cell<u64>>;

/// Declare a [`BirthMemo`]: `birth_memo!(static STMT_BIRTH);`.
#[macro_export]
macro_rules! birth_memo {
    ($vis:vis static $name:ident) => {
        ::std::thread_local! {
            $vis static $name: ::std::cell::Cell<u64> = const { ::std::cell::Cell::new(0) };
        }
    };
}

/// The site's instance with its JS state, born in the recorded final shapes
/// when the memo still names them, else built key by key and recorded.
pub(super) fn alloc_born<T: 'static>(
    family: &'static NativePayloadFamily,
    payload: T,
    external_bytes: usize,
    own: &[(&[u8], f64)],
    state: &[(&[u8], f64)],
    accessors: &[OwnAccessor],
    memo: &'static BirthMemo,
) -> f64 {
    if family_prototype(family).is_null() {
        return undefined();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let values: crate::gc::RootedSlice<'_> = own
        .iter()
        .chain(state)
        .map(|&(_, value)| scope.root_nanbox_f64(value))
        .collect();
    let (own_values, state_values) = values.split_at(own.len());
    // The cell first: both births store it as the instance's slot 0.
    let cell = new_cell(family, Some(payload), plain_vtable::<T>()).root(&scope);
    let recorded = memo.with(std::cell::Cell::get);
    if recorded != 0 {
        if let Some(obj) = unsafe {
            born_final(
                family,
                recorded,
                cell.get(),
                own_values,
                state_values,
                accessors,
            )
        } {
            let obj = scope.root_raw_mut_ptr(obj);
            link_cell(&obj, cell.get(), external_bytes);
            return obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
                crate::value::js_nanbox_pointer(obj as i64)
            });
        }
    }
    // The site's first birth (or a record that no longer replays): the
    // ordinary sequence, then record what it reached.
    // Sized to its keys, so the recorded shape's live slots are its keys.
    let state_obj = crate::object::js_object_alloc_null_proto(0, state.len() as u32);
    if state_obj.is_null() {
        return undefined();
    }
    let state_obj = scope.root_raw_mut_ptr(state_obj);
    for (&(key, _), value) in state.iter().zip(state_values) {
        set_own(&scope, &state_obj, key, value.get_nanbox_f64());
    }
    let state_value =
        state_obj.with_mut_ptr::<ObjectHeader, _>(|o| crate::value::js_nanbox_pointer(o as i64));
    let mut all: Vec<(&[u8], f64)> = own
        .iter()
        .zip(own_values)
        .map(|(&(key, _), value)| (key, value.get_nanbox_f64()))
        .collect();
    all.push((JS_STATE_KEY, state_value));
    let slots = all.len() + accessors.len();
    // Read after the replay attempt and the state record: both allocate and can move it.
    let proto = family_prototype(family);
    let value = scope.root_nanbox_f64(alloc_with_cell(
        family,
        &cell,
        external_bytes,
        &all,
        slots,
        proto,
    ));
    for accessor in accessors {
        define_own_accessor(
            value.get_nanbox_f64(),
            accessor.name,
            accessor.get,
            accessor.set,
            accessor.enumerable,
            accessor.configurable,
        );
    }
    let obj = crate::JSValue::from_bits(value.get_nanbox_u64()).as_pointer::<ObjectHeader>();
    let state_obj = state_obj.with_mut_ptr::<ObjectHeader, _>(|o| o);
    unsafe {
        let instance = crate::object::shapes::object_shape_stamp(obj);
        let state_shape = crate::object::shapes::object_shape_stamp(state_obj);
        // Every later birth validates the record before it replays it.
        memo.with(|m| m.set(u64::from(instance.0) << 32 | u64::from(state_shape.0)));
    }
    value.get_nanbox_f64()
}

/// [`alloc_born`] for an instance with no own key but its payload and no JS
/// state: the memo's high half records the instance's ShapeId.
pub(super) fn alloc_payload_only<T: 'static>(
    family: &'static NativePayloadFamily,
    payload: T,
    external_bytes: usize,
    memo: &'static BirthMemo,
) -> f64 {
    if family_prototype(family).is_null() {
        return undefined();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let cell = new_cell(family, Some(payload), plain_vtable::<T>()).root(&scope);
    let recorded = (memo.with(std::cell::Cell::get) >> 32) as u32;
    if recorded != 0 {
        if let Some(obj) = unsafe { born_payload_only(family, recorded, cell.get()) } {
            let obj = scope.root_raw_mut_ptr(obj);
            link_cell(&obj, cell.get(), external_bytes);
            return obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
                crate::value::js_nanbox_pointer(obj as i64)
            });
        }
    }
    // Read after the replay attempt: its allocation can move the prototype.
    let proto = family_prototype(family);
    let value = scope.root_nanbox_f64(alloc_with_cell(
        family,
        &cell,
        external_bytes,
        &[],
        0,
        proto,
    ));
    let js = crate::JSValue::from_bits(value.get_nanbox_u64());
    if js.is_pointer() {
        let instance =
            unsafe { crate::object::shapes::object_shape_stamp(js.as_pointer::<ObjectHeader>()) };
        memo.with(|m| m.set(u64::from(instance.0) << 32));
    }
    value.get_nanbox_f64()
}

/// [`alloc_payload_only`] for a family whose instances are exotic read
/// receivers (`proto_validity::mark_exotic_read_receiver`). The memo's low
/// half records the shape that mark reaches from the recorded birth shape, so
/// a later birth is stamped with it instead of transitioning to it.
pub(super) fn alloc_payload_only_exotic_read<T: 'static>(
    family: &'static NativePayloadFamily,
    payload: T,
    external_bytes: usize,
    memo: &'static BirthMemo,
) -> f64 {
    let value = alloc_payload_only(family, payload, external_bytes, memo);
    let js = crate::JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        return value;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let restamp = |obj: *mut ObjectHeader| {
        let recorded = memo.with(std::cell::Cell::get);
        let born = unsafe { crate::object::shapes::object_shape_stamp(obj) };
        if born.0 != (recorded >> 32) as u32 {
            unsafe { crate::object::shapes::restamp_object_proto_id(obj) };
            return;
        }
        let marked = LayoutWord(recorded as u32);
        if unsafe { marked_shape_replays(obj, born, marked) } {
            unsafe { stamp(obj, marked) };
        } else {
            let reached = unsafe { crate::object::shapes::restamp_object_proto_id(obj) };
            memo.with(|m| m.set(recorded & !0xFFFF_FFFF | u64::from(reached)));
        }
    };
    unsafe {
        crate::object::proto_validity::mark_exotic_read_receiver_then(
            js.as_pointer::<ObjectHeader>() as usize,
            restamp,
        )
    };
    value.get_nanbox_f64()
}

/// Whether `marked` is still the shape the exotic mark takes a receiver in the
/// birth shape `born` to: the same keys, a per-object prototype identity.
unsafe fn marked_shape_replays(
    obj: *mut ObjectHeader,
    born: LayoutWord,
    marked: LayoutWord,
) -> bool {
    use crate::object::shapes::{self, PROTO_ID_PER_OBJECT};
    marked.0 != 0
        && shapes::shape_is_attributed_filled_birth(
            marked,
            PROTO_ID_PER_OBJECT,
            1,
            shapes::store_kind::receiver_ordinary_kind(obj),
        )
        && any_lanes(marked, 1)
        && shapes::shape_keys_and_proto_for_word(marked).map(|(keys, ..)| keys)
            == shapes::shape_keys_and_proto_for_word(born).map(|(keys, ..)| keys)
}

/// The payload-only instance in the recorded shape `instance_id`, or `None`
/// when the record no longer names a one-slot birth on the family prototype.
unsafe fn born_payload_only(
    family: &'static NativePayloadFamily,
    instance_id: u32,
    cell: PayloadCell,
) -> Option<*mut ObjectHeader> {
    let obj = crate::object::object_alloc_unpublished(family.class_id, 1);
    let proto_id = family_proto_id(family_prototype(family))?;
    let kind = crate::object::shapes::store_kind::receiver_ordinary_kind(obj);
    if !crate::object::shapes::shape_is_attributed_filled_birth(
        LayoutWord(instance_id),
        proto_id,
        1,
        kind,
    ) || !any_lanes(LayoutWord(instance_id), 1)
    {
        return None;
    }
    stamp(obj, LayoutWord(instance_id));
    // The cell is a malloc cell that never moves; its word is current.
    init_slot(
        obj,
        0,
        crate::object::slot_value::SlotValue::bits(cell).to_bits(),
    );
    Some(obj)
}

/// The prototype identity a family instance's shape names: its class-default
/// link to the family prototype (`born_instance`'s birth record).
unsafe fn family_proto_id(proto: *mut ObjectHeader) -> Option<u64> {
    let meta = crate::meta_read!(crate::meta_obj_runtime_born!(proto as *mut _));
    (!meta.is_null()).then(|| (*meta).proto_serial)
}

/// An unpublished state record. Its null [[Prototype]] is the identity of
/// the filled birth shape its caller stamps (`PROTO_ID_NULL`).
unsafe fn unpublished_state(count: u32) -> *mut ObjectHeader {
    crate::object::object_alloc_unpublished(0, count)
}

/// Stamp a fresh, unobserved object with `id`.
pub(super) unsafe fn stamp(obj: *mut ObjectHeader, id: LayoutWord) {
    if crate::arena::pointer_in_nursery(obj as usize) {
        // GC_STORE_AUDIT(POINTER_FREE): a ShapeId, never a heap reference.
        crate::object::layout_desc::debug_assert_word_admits(obj, 0, id);
        (*obj).parent_class_id = id.0;
        // As the funnel's stamp: during an incremental full's mark the memo
        // names `id` without carrying it, so the table may hold its keys
        // array only weakly, and a newborn born marked is never traced. Log
        // the keys slot so this cycle shades the keys array the newborn names.
        crate::object::shapes::log_stamped_shape_keys(id.0);
    } else {
        crate::object::shapes::stamp_object_shape_id_with_carrier_note(obj, id);
    }
}

/// The family's shared accessor pairs, one per `accessors` entry in order:
/// a runtime-only array in its prototype's JS state (per realm, traced and
/// moved with the prototype; JS never reaches it, so a pair stays reachable
/// from JS only through an accessor slot), so every instance a birth replays holds the same pairs, as
/// every instance holds the same getter and setter closures. `None` when the
/// prototype's pairs are another accessor list's (that site then makes its
/// own pairs).
unsafe fn shared_pairs<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    proto: *mut ObjectHeader,
    accessors: &[OwnAccessor],
) -> Option<crate::gc::RuntimeHandle<'s>> {
    let held = proto_pairs(proto);
    if crate::JSValue::from_bits(held.to_bits()).is_pointer() {
        return pairs_match(held, accessors).then(|| scope.root_nanbox_f64(held));
    }
    let proto = scope.root_raw_mut_ptr(proto);
    let pairs = scope.root_raw_mut_ptr(crate::array::js_array_alloc(accessors.len() as u32));
    for accessor in accessors {
        let get = crate::closure::js_closure_alloc_singleton(accessor.get);
        let get = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(get as i64));
        let set = accessor.set.map_or(0, |info| {
            let set = crate::closure::js_closure_alloc_singleton(info);
            crate::value::js_nanbox_pointer(set as i64).to_bits()
        });
        let pair = crate::object::accessor_pair::pair_new(crate::object::accessor_pair::Accessor {
            get: get.get_nanbox_u64(),
            set,
            ..Default::default()
        });
        let next = pairs.with_mut_ptr(|pairs_ptr| {
            crate::array::js_array_push(
                pairs_ptr,
                crate::JSValue::from_bits(crate::value::js_nanbox_pointer(pair as i64).to_bits()),
            )
        });
        pairs.set_raw_mut_ptr(next);
    }
    let mut state = proto.with_mut_ptr::<ObjectHeader, _>(|p| raw_field(p, JS_STATE_KEY));
    if !crate::JSValue::from_bits(state.to_bits()).is_pointer() {
        let fresh = crate::object::js_object_alloc_null_proto(0, 1);
        state = crate::value::js_nanbox_pointer(fresh as i64);
        set_state_field(scope, &proto, JS_STATE_KEY, state);
        state = proto.with_mut_ptr::<ObjectHeader, _>(|p| raw_field(p, JS_STATE_KEY));
    }
    let state = root_pointer::<ObjectHeader>(scope, state);
    let value = pairs.with_mut_ptr::<crate::array::ArrayHeader, _>(|a| {
        crate::value::js_nanbox_pointer(a as i64)
    });
    set_state_field(scope, &state, OWN_PAIRS_KEY, value);
    Some(scope.root_nanbox_f64(value))
}

const OWN_PAIRS_KEY: &[u8] = b"ownAccessorPairs";

/// The pairs array a prototype's JS state holds (`undefined` when none).
unsafe fn proto_pairs(proto: *mut ObjectHeader) -> f64 {
    let state = raw_field(proto, JS_STATE_KEY);
    let js = crate::JSValue::from_bits(state.to_bits());
    if !js.is_pointer() {
        return undefined();
    }
    raw_field(
        js.as_pointer::<ObjectHeader>() as *mut ObjectHeader,
        OWN_PAIRS_KEY,
    )
}

/// Do `pairs` hold exactly `accessors`' functions, in order?
unsafe fn pairs_match(pairs: f64, accessors: &[OwnAccessor]) -> bool {
    let arr = crate::JSValue::from_bits(pairs.to_bits()).as_pointer::<crate::array::ArrayHeader>();
    if (*arr).length as usize != accessors.len() || (*arr).capacity < (*arr).length {
        return false;
    }
    let info_of = |bits: u64| -> *const crate::closure::JsFunctionInfo {
        if bits == 0 {
            return std::ptr::null();
        }
        let closure = (bits & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
        (*closure).info
    };
    let words = crate::array::array_elements_ptr(arr);
    accessors.iter().enumerate().all(|(i, accessor)| {
        crate::object::accessor_pair::pair_of_value(*words.add(i)).is_some_and(|pair| {
            info_of(pair.get) == accessor.get
                && info_of(pair.set) == accessor.set.unwrap_or(std::ptr::null())
        })
    })
}

/// Do the recorded shape's lanes hold any value in slots `0..count` (no
/// typed lane), so a newborn's slots take plain initializing stores?
pub(super) fn any_lanes(id: LayoutWord, count: usize) -> bool {
    let rep = crate::object::shapes::shape_rep_for_word(id);
    (0..count as u32).all(|slot| {
        crate::object::field_rep::slot_rep(rep, slot) == crate::object::field_rep::REP_ANY
    })
}

/// Initialize slot `i` of an unobserved newborn stamped with an all-`Any`
/// shape: the canonical store's string alias and barrier work; the shape's
/// rep is what traces the slot.
pub(super) unsafe fn init_slot(obj: *mut ObjectHeader, i: usize, bits: u64) {
    let fields = crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj as *mut _)) as *mut u64;
    crate::gc::runtime_store_jsvalue_slot_layout_deferred(
        obj as usize,
        fields.add(i) as usize,
        i,
        bits,
    );
}

/// Both objects in the recorded shapes, or `None` (nothing reachable was
/// made) when a record no longer names them. Each object is stamped and
/// filled before anything else allocates.
unsafe fn born_final(
    family: &'static NativePayloadFamily,
    recorded: u64,
    cell: PayloadCell,
    own: &[crate::gc::RuntimeHandle<'_>],
    state: &[crate::gc::RuntimeHandle<'_>],
    accessors: &[OwnAccessor],
) -> Option<*mut ObjectHeader> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let (instance_id, state_id) = ((recorded >> 32) as u32, recorded as u32);
    let pairs = if accessors.is_empty() {
        None
    } else {
        Some(shared_pairs(&scope, family_prototype(family), accessors)?)
    };
    let state_obj = unpublished_state(state.len() as u32);
    let kind = crate::object::shapes::store_kind::receiver_ordinary_kind(state_obj);
    if !crate::object::shapes::shape_is_filled_birth(
        LayoutWord(state_id),
        crate::object::shapes::PROTO_ID_NULL,
        state.len() as u32,
        kind,
    ) || !any_lanes(LayoutWord(state_id), state.len())
    {
        return None;
    }
    stamp(state_obj, LayoutWord(state_id));
    for (i, value) in state.iter().enumerate() {
        init_slot(state_obj, i, value.get_nanbox_u64());
    }
    let state_obj = scope.root_raw_mut_ptr(state_obj);
    // Slot 0 the payload cell, then own, the JS state, the accessors.
    let count = 1 + own.len() + 1 + accessors.len();
    let obj = crate::object::object_alloc_unpublished(family.class_id, count as u32);
    let proto_id = family_proto_id(family_prototype(family))?;
    let kind = crate::object::shapes::store_kind::receiver_ordinary_kind(obj);
    if !crate::object::shapes::shape_is_attributed_filled_birth(
        LayoutWord(instance_id),
        proto_id,
        count as u32,
        kind,
    ) || !any_lanes(LayoutWord(instance_id), count)
    {
        return None;
    }
    if !accessors.is_empty() {
        // The accessors were born in the recorded keys with their
        // attributes: the object's descriptor bit is initialized with them,
        // as a builtin install leaves it (no table entry, no process gate).
        let gc = crate::gc::header_from_trusted_user_ptr(obj.cast()).cast_mut();
        (*gc)._reserved |= crate::gc::OBJ_FLAG_HAS_DESCRIPTORS;
    }
    stamp(obj, LayoutWord(instance_id));
    // The cell is a malloc cell that never moves; its word is current.
    init_slot(
        obj,
        0,
        crate::object::slot_value::SlotValue::bits(cell).to_bits(),
    );
    for (i, value) in own.iter().enumerate() {
        init_slot(obj, 1 + i, value.get_nanbox_u64());
    }
    let state_bits = state_obj
        .with_mut_ptr::<ObjectHeader, _>(|o| crate::value::js_nanbox_pointer(o as i64).to_bits());
    init_slot(obj, 1 + own.len(), state_bits);
    if let Some(pairs) = pairs {
        let arr = crate::JSValue::from_bits(pairs.get_nanbox_u64())
            .as_pointer::<crate::array::ArrayHeader>();
        let words = crate::array::array_elements_ptr(arr);
        for i in 0..accessors.len() {
            init_slot(obj, 2 + own.len() + i, *words.add(i));
        }
    }
    Some(obj)
}

#[cfg(test)]
#[path = "native_payload_birth_tests.rs"]
mod tests;
