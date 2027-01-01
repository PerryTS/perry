//! The emitter's shape-answered property access: its state keys and
//! `_events`' keys through the objects' own key lists, with no `[[Get]]` / `[[Set]]` walk when the
//! shapes answer.

use super::*;
use crate::codegen_abi::LayoutWord;

/// `value` as a live ordinary object: an arena cell whose header says an
/// unforwarded `GC_TYPE_OBJECT`, with its header's object flags.
pub(super) fn ordinary_object(value: f64) -> Option<(*mut crate::object::ObjectHeader, u16)> {
    let header = crate::value::addr_class::pointer_value_header(value.to_bits())?;
    let addr = (value.to_bits() & crate::value::POINTER_MASK) as usize;
    (crate::gc_type_is_object!(header.obj_type)
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0)
        .then_some((addr as *mut crate::object::ObjectHeader, header._reserved))
}

/// The bits inline slot `slot` of `obj` holds.
///
/// # Safety
/// `obj` is a live object with at least `slot + 1` inline slots.
#[inline]
pub(super) unsafe fn slot_bits(obj: *const crate::object::ObjectHeader, slot: u32) -> u64 {
    let fields = crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj as *mut _));
    std::ptr::read((fields as *const u64).add(slot as usize))
}

/// What `obj`'s shape says about its own key `key`: an inline data slot, or
/// absent from a `[[Prototype]]`-null object (a definite miss), or nothing
/// (the full `[[Get]]` / `[[Set]]` answers).
pub(super) enum OwnKey {
    Slot(*mut crate::object::ObjectHeader, u32),
    Absent,
    Unknown,
}

/// `target`'s own data property named by the string value `key_bits`
/// (`bytes`), answered by its shape's own key list alone: attributes that
/// live in that list (an identity fact of the shape), no indexed elements or
/// accessor record, an ordinary-band ShapeId. `Some((obj, flags, None))` when
/// the own list lacks the key. Reads no key other than the list's and
/// allocates nothing.
pub(super) fn own_slot_of(
    target: f64,
    key_bits: u64,
    bytes: &[u8],
) -> Option<(*mut crate::object::ObjectHeader, u16, Option<u32>)> {
    let (obj, flags) = ordinary_object(target)?;
    own_slot_in(obj, flags, key_bits, bytes).map(|found| (obj, flags, found))
}

/// [`own_slot_of`] for an object [`ordinary_object`] already validated
/// (`flags` its header's object flags), with nothing allocated since.
pub(super) fn own_slot_in(
    obj: *mut crate::object::ObjectHeader,
    flags: u16,
    key_bits: u64,
    bytes: &[u8],
) -> Option<Option<u32>> {
    // SAFETY: a live ordinary object the caller validated.
    if flags & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0
        && !unsafe { crate::object::key_attrs::attrs_live_in_keys(obj as usize) }
    {
        return None;
    }
    // SAFETY: as above; the shape record and its key list are read
    // immediately, with no allocation in between.
    unsafe {
        // A1_UNPROVEN: record-first: stream object layout word (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        if (!meta.is_null() && (*meta).elements != 0)
            || crate::object::key_attrs::object_summary(obj)
                & crate::object::key_attrs::SUMMARY_ACCESSOR
                != 0
        {
            return None;
        }
        let id = (*obj).shape_word();
        if !crate::object::shapes::is_site_matchable_layout_word(id) {
            return None;
        }
        // A family object: its layout's index answers, and a slot holding
        // the hole is an absent key.
        if let Some(found) = crate::object::layout_desc::family_own_key(obj, bytes) {
            return match found {
                None => Some(None),
                Some((_, slot)) if slot >= crate::object::object_live_slot_count(obj) => None,
                Some((_, slot)) if slot_bits(obj, slot) == crate::value::TAG_HOLE => Some(None),
                Some((_, slot)) => Some(Some(slot)),
            };
        }
        let record = crate::object::shapes::shape_record_for_word(LayoutWord(id))?;
        match record.own_data_slot_of_value(key_bits, bytes)? {
            Some(slot) if slot_bits(obj, slot) == crate::value::TAG_HOLE => None,
            found => Some(found),
        }
    }
}

/// `target`'s `[[Prototype]]` as its shape names it, when that is an object.
#[cfg(test)]
pub(super) fn shape_prototype(obj: *const crate::object::ObjectHeader) -> Option<f64> {
    // SAFETY: a live ordinary object the caller validated.
    let word = unsafe { crate::object::shapes::object_prototype_word(obj) };
    let value = JSValue::from_bits(word);
    (word != 0 && value.is_pointer()).then_some(f64::from_bits(word))
}

/// Is `obj`'s `[[Prototype]]` null?
pub(super) fn null_prototype(obj: *const crate::object::ObjectHeader, flags: u16) -> bool {
    // SAFETY: a live ordinary object the caller validated.
    let word = unsafe { crate::object::shapes::object_prototype_word(obj) };
    let _ = flags;
    word == crate::value::TAG_NULL
}

/// What `target`'s shape says about its own key `key` ([`own_slot_of`]); a
/// miss is definite only on a null `[[Prototype]]` (an emitter's `_events`).
pub(super) fn own_key(target: f64, key_bits: u64, bytes: &[u8]) -> OwnKey {
    match own_slot_of(target, key_bits, bytes) {
        Some((obj, _, Some(slot))) => OwnKey::Slot(obj, slot),
        Some((obj, flags, None)) if null_prototype(obj, flags) => OwnKey::Absent,
        _ => OwnKey::Unknown,
    }
}

/// `recv[name]` when the shapes answer it as an own data property of the
/// `[[Prototype]]` `recv`'s shape names while `recv`'s own list lacks it
/// (every emitter's). `None` otherwise.
#[cfg(test)]
pub(in crate::node_stream) fn shape_method(recv: f64, key: i64, name: &[u8]) -> Option<f64> {
    let _ = key;
    let (obj, _) = ordinary_object(recv)?;
    let (_, _, own) = own_slot_of(recv, 0, name)?;
    if own.is_some() {
        return None;
    }
    let proto = shape_prototype(obj)?;
    let (holder, _, slot) = own_slot_of(proto, 0, name)?;
    let slot = slot?;
    // SAFETY: `own_slot_of` resolved `slot` on the live holder.
    Some(f64::from_bits(unsafe { slot_bits(holder, slot) }))
}

/// `target[name]` for a name fixed in this file, when `target`'s shape
/// answers it ([`own_key`]); `None` otherwise.
pub(super) fn own_get(target: f64, key_bits: u64, bytes: &[u8]) -> Option<f64> {
    match own_key(target, key_bits, bytes) {
        // SAFETY: `own_key` resolved `slot` from the live object's shape.
        OwnKey::Slot(obj, slot) => Some(f64::from_bits(unsafe { slot_bits(obj, slot) })),
        OwnKey::Absent => Some(undefined_value()),
        OwnKey::Unknown => None,
    }
}

/// `target[key]` when the shape of `target` answers it as an own data
/// property ([`own_get`]). Allocates nothing and runs no code.
pub(crate) fn own_plain_value(target: f64, key: f64) -> Option<f64> {
    with_string_bytes(key, |bytes| own_get(target, key.to_bits(), bytes))?
}

/// The storage position of the state key `name` on `target`, from the
/// shape's own key list. `None` when `target`'s shape does not hold the key
/// as own plain data.
#[cfg(test)]
pub(super) fn state_slot(
    target: f64,
    name: &[u8],
) -> Option<(*mut crate::object::ObjectHeader, u32, u16)> {
    let (obj, flags) = ordinary_object(target)?;
    state_slot_in(obj, flags, name).map(|slot| (obj, slot, flags))
}

/// `state_slot` on an object that `ordinary_object` already validated.
fn state_slot_in(obj: *mut crate::object::ObjectHeader, flags: u16, name: &[u8]) -> Option<u32> {
    // A subclass's instance on its family layout: the layout names the slot.
    // SAFETY: callers pass the current object and flags together, and the
    // slot is inline and live.
    if flags & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS == 0
        && let Some(slot) = unsafe { crate::object::layout_desc::family_overwrite_slot(obj, name) }
        && unsafe { slot_bits(obj, slot) } != crate::value::TAG_HOLE
    {
        return Some(slot);
    }
    let slot = {
        // SAFETY: callers pass the current object and flags together.
        let (slot, live) = unsafe { own_data_slot(obj, flags, name) }??;
        // The shape also pins whether it resides inline or in spill storage.
        if slot >= live {
            slot | STATE_SPILL
        } else {
            slot
        }
    };
    #[cfg(test)]
    if slot & STATE_SPILL != 0 && std::env::var_os("PERRY_TEST_EMITTER_INLINE_ONLY").is_some() {
        return None;
    }
    // A spill overwrite must remain a non-collecting leaf. Refuse legacy
    // overflow storage and unmaterialized positions before admitting it.
    if slot & STATE_SPILL != 0
        && (!crate::object::spill_store_would_be_in_capacity(
            obj as usize,
            (slot & !STATE_SPILL) as usize,
        ) || crate::object::overflow_get(obj as usize, (slot & !STATE_SPILL) as usize)
            .is_none())
    {
        return None;
    }
    // SAFETY: the shape proof pins this storage position.
    (unsafe { state_bits(obj, slot) } != crate::value::TAG_HOLE).then_some(slot)
}

// Reuse the holder representation: the shape word pins both the position
// and its storage kind. No pointer or additional memo is retained.
const STATE_SPILL: u32 = 1 << 31;

/// Read a position returned by `state_slot_in`, without allocation.
#[inline]
pub(super) unsafe fn state_bits(obj: *const crate::object::ObjectHeader, slot: u32) -> u64 {
    if slot & STATE_SPILL != 0 {
        crate::object::overflow_get(obj as usize, (slot & !STATE_SPILL) as usize)
            .unwrap_or(crate::value::TAG_UNDEFINED)
    } else {
        slot_bits(obj, slot)
    }
}

/// Overwrite a position returned by `state_slot_in`, with no intervening
/// allocation. Spill admission proved its existing buffer has capacity.
#[inline]
pub(super) unsafe fn state_store(obj: *mut crate::object::ObjectHeader, slot: u32, bits: u64) {
    if slot & STATE_SPILL != 0 {
        crate::object::overflow_set(obj as usize, (slot & !STATE_SPILL) as usize, bits);
    } else {
        crate::object::store_object_field_slot(obj, slot as usize, bits);
    }
}

/// One of the emitter state keys of `target` (`_events`, `_eventsCount`,
/// `_maxListeners`): its own slot when the shape holds it, else `[[Get]]`.
pub(super) fn state_get(target: f64, key: crate::runtime_state_key::NamedStateKey) -> f64 {
    key.read_value(target)
}

/// `target.<state key> = value`: an overwrite of its own slot when the shape
/// holds it and the receiver is not frozen, else `[[Set]]`.
pub(super) fn state_set(target: f64, key: crate::runtime_state_key::NamedStateKey, value: f64) {
    match crate::object::field_get_set::runtime_read_site::object_receiver(target) {
        Some(obj) => state_set_object(target, obj, key, value),
        None => super::super::constructors::birth::ordinary_birth_set(target, key, value),
    }
}

/// Create the absent state key `name` in its slot of `obj`'s node instance
/// layout ([`create_absent`]). `false`, having changed nothing, for an object
/// on no such layout, a present key or an intercepted store.
///
/// [`create_absent`]: crate::object::native_instance_layout::create_absent
pub(super) fn layout_create(
    obj: *mut crate::object::ObjectHeader,
    name: &[u8],
    value: f64,
) -> bool {
    use crate::object::native_instance_layout as nil;
    // SAFETY: the caller's live ordinary object.
    unsafe {
        let Some(layout) = nil::instance_layout(obj) else {
            return false;
        };
        matches!(nil::instance_layout_slot(obj, name, None), Some(Some(slot))
            if nil::create_absent(obj, (*layout).layout_id, slot, value))
    }
}

/// [`state_set`] on `target`'s object header `obj`.
pub(super) fn state_set_object(
    target: f64,
    obj: *mut crate::object::ObjectHeader,
    key: crate::runtime_state_key::NamedStateKey,
    value: f64,
) {
    if unsafe { key.write_existing(obj, value) }
        || layout_create(obj, key.bytes, value)
        || unsafe { key.add_family(obj, value) }
    {
        return;
    }
    // The shared by-name store proves a plain add from the live shape and
    // performs ordinary interception on a miss; no constructor pre-vet.
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let value = scope.root_nanbox_f64(value);
    let interned = crate::string::intern_ascii_literal(key.bytes);
    if let Some(obj) =
        crate::object::field_get_set::runtime_read_site::object_receiver(target.get_nanbox_f64())
    {
        crate::object::js_object_set_field_by_name(obj, interned, value.get_nanbox_f64());
        return;
    }
    super::super::constructors::birth::ordinary_birth_set(
        target.get_nanbox_f64(),
        key,
        value.get_nanbox_f64(),
    );
}

/// `target[key] = value` answered by `target`'s shape: an overwrite of an
/// own data slot (on a receiver with no descriptor and not frozen), or, on a
/// null-prototype object whose own list lacks the key (nothing on a chain can
/// intercept the add), the transition-cache key add. `false`, having stored
/// nothing, otherwise.
pub(super) fn shape_set(target: f64, key_bits: u64, bytes: &[u8], value: f64) -> bool {
    let Some((obj, flags, found)) = own_slot_of(target, key_bits, bytes) else {
        return false;
    };
    match found {
        Some(slot) => {
            if flags & (crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_HAS_DESCRIPTORS) != 0 {
                return false;
            }
            // SAFETY: `own_slot_of` resolved the own data slot on the live
            // object; the funnel checks the representation and barriers.
            unsafe { crate::object::store_object_field_slot(obj, slot as usize, value.to_bits()) };
            true
        }
        None => {
            if !null_prototype(obj, flags) {
                return false;
            }
            // The transition cache is keyed by the interned heap string.
            let key = if crate::value::is_heap_string_bits(key_bits) {
                (key_bits & crate::value::POINTER_MASK) as *const crate::StringHeader
            } else {
                match crate::string::intern_lookup_bytes(bytes) {
                    Some(key) => key,
                    None => return false,
                }
            };
            let mut refresh = None;
            crate::object::object_set_field_by_name_transition_only_fast_value(
                obj,
                key,
                value,
                &mut refresh,
            )
            .is_some()
        }
    }
}

// ─────────────────────────────────────────────────────────────────
// The common listener operations, answered by the two shapes involved (the
// emitter's and its `_events`'), each object validated once. Every one
// returns "not handled", having changed nothing, when any step needs node's
// full algorithm (a `newListener` / `removeListener` listener, a once
// wrapper, a listener array, the last listener, a frozen or descriptor-
// carrying object, a key its shape cannot answer); the caller then runs it.
// ─────────────────────────────────────────────────────────────────

const ADD_REFUSING_FLAGS: u16 = crate::gc::OBJ_FLAG_FROZEN
    | crate::gc::OBJ_FLAG_SEALED
    | crate::gc::OBJ_FLAG_NO_EXTEND
    | crate::gc::OBJ_FLAG_HAS_DESCRIPTORS;

/// An emitter's `_eventsCount` as its shape answers it.
#[derive(Clone, Copy)]
enum Count {
    /// An own plain data position ([`state_bits`] / [`state_store`]).
    Slot(u32),
    /// No own count: the hole of its node instance layout's optional slot.
    /// node reads the inherited `EventEmitter.prototype._eventsCount` (0).
    Hole,
}

/// An emitter and its `_events` as the fast operations see them.
struct EmitterView {
    target: (*mut crate::object::ObjectHeader, u16),
    /// Whether the emitter is on a node instance layout (its state keys at
    /// the layout's fixed emitter slots).
    on_layout: bool,
    count: Count,
    events: f64,
    events_obj: (*mut crate::object::ObjectHeader, u16),
}

/// The positions of `obj`'s `_events` and `_eventsCount`. On a
/// node instance layout ([`instance_layout`]: no overflow, no attribute
/// variant, so its keys name every own key's slot) they are the layout's
/// fixed emitter slots, the count's possibly the hole; otherwise the shape's
/// own key list names them. `None` when `_events` is not own plain data.
///
/// [`instance_layout`]: crate::object::native_instance_layout::instance_layout
fn emitter_state(
    obj: *mut crate::object::ObjectHeader,
    flags: u16,
) -> Option<(u32, Option<Count>, bool)> {
    use crate::object::runtime_layouts::emitter_slot;
    // SAFETY: a live ordinary object the caller validated; a layout's
    // emitter slots are inline.
    unsafe {
        if crate::object::native_instance_layout::instance_layout(obj).is_some() {
            if slot_bits(obj, emitter_slot::EVENTS) == crate::value::TAG_HOLE {
                return None;
            }
            let count = if slot_bits(obj, emitter_slot::EVENTS_COUNT) == crate::value::TAG_HOLE {
                Count::Hole
            } else {
                Count::Slot(emitter_slot::EVENTS_COUNT)
            };
            return Some((emitter_slot::EVENTS, Some(count), true));
        }
        let present = |slot| slot_bits(obj, slot) != crate::value::TAG_HOLE;
        if flags & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS == 0
            && leads_with_events(obj)
            && present(emitter_slot::EVENTS)
            && present(emitter_slot::EVENTS_COUNT)
        {
            let count = Count::Slot(emitter_slot::EVENTS_COUNT);
            return Some((emitter_slot::EVENTS, Some(count), false));
        }
    }
    let events = state_slot_in(obj, flags, EVENTS_KEY)?;
    Some((
        events,
        state_slot_in(obj, flags, EVENTS_COUNT_KEY).map(Count::Slot),
        false,
    ))
}

/// `target[kShapeMode]` of an emitter on a node instance layout, which holds
/// it at a fixed slot. `None` when that slot holds the hole.
pub(super) fn layout_shape_mode(target: f64) -> Option<f64> {
    use crate::object::runtime_layouts::emitter_slot;
    let (obj, _) = ordinary_object(target)?;
    // SAFETY: a live ordinary object; a layout's emitter slots are inline.
    let bits = unsafe {
        crate::object::native_instance_layout::instance_layout(obj)?;
        slot_bits(obj, emitter_slot::SHAPE_MODE)
    };
    (bits != crate::value::TAG_HOLE).then_some(f64::from_bits(bits))
}

/// `target` as an ordinary emitter whose state keys are own plain data (or
/// whose count is its layout's hole) and whose `_events` is an ordinary
/// object with no meta-event listener named `meta` (`newListener` /
/// `removeListener`) on it or its chain.
fn emitter_view(target: f64, meta: &[u8]) -> Option<EmitterView> {
    let (obj, flags) = ordinary_object(target)?;
    if flags & (ADD_REFUSING_FLAGS & !crate::gc::OBJ_FLAG_HAS_DESCRIPTORS) != 0 {
        return None;
    }
    let (events_slot, count, on_layout) = emitter_state(obj, flags)?;
    let count = count?;
    // SAFETY: the position was resolved on the live object.
    let events = f64::from_bits(unsafe { state_bits(obj, events_slot) });
    let (events_obj, events_flags) = ordinary_object(events)?;
    if events_flags & ADD_REFUSING_FLAGS != 0 || !meta_event_absent(events_obj, events_flags, meta)
    {
        return None;
    }
    Some(EmitterView {
        target: (obj, flags),
        on_layout,
        count,
        events,
        events_obj: (events_obj, events_flags),
    })
}

/// Does `_events` (validated, `flags` its header flags) lack the meta-event
/// key `meta`, as node's `events[meta]` reads it: its own key list lacks it,
/// and so does its chain ([`chain_lacks_meta_events`]).
fn meta_event_absent(events: *mut crate::object::ObjectHeader, flags: u16, meta: &[u8]) -> bool {
    matches!(event_place(events, flags, 0, meta), Some(None)) && chain_lacks_meta_events(events)
}

/// The chain of `_events` holds no `newListener` / `removeListener`: a null
/// `[[Prototype]]` (EventEmitter's own map), or `%Object.prototype%` (a
/// stream's preset map) while it is unwritten, which its shadow bit says
/// ([`pristine`]): the realm's `Object.prototype` defines neither key.
///
/// [`pristine`]: crate::object::builtin_proto::pristine
fn chain_lacks_meta_events(events: *const crate::object::ObjectHeader) -> bool {
    // SAFETY: a live ordinary object the caller validated.
    let word = unsafe { crate::object::shapes::object_prototype_word(events) };
    if word == crate::value::TAG_NULL {
        return true;
    }
    // A word of 0 records no link: the shape's identity is the default (the
    // realm's Object.prototype, as a literal's and a LAYOUT_PROTO_OBJECT
    // record's) or a class's declaration prototype; the identity says which.
    let object_proto = if word == 0 {
        // SAFETY: as above.
        unsafe { crate::object::shapes::object_shape_record(events) }
            .is_some_and(|record| record.proto_id() == crate::object::shapes::PROTO_ID_DEFAULT)
    } else {
        let proto = JSValue::from_bits(word);
        let object_proto = crate::agent_ptrs::intrinsic_proto(
            crate::object::builtin_proto::BuiltinProto::Object as usize,
        );
        proto.is_pointer() && std::ptr::eq(proto.as_pointer(), object_proto)
    };
    object_proto
        && crate::object::builtin_proto::pristine(
            crate::object::builtin_proto::BuiltinProto::Object,
        )
}

/// `obj[slot] = number` over a Number in a slot of any type: neither word names
/// a cell. `false`, having changed nothing, for any other slot.
///
/// # Safety
/// `slot` is an inline own writable data slot of the live ordinary `obj`.
unsafe fn overwrite_number(obj: *mut crate::object::ObjectHeader, slot: u32, number: f64) -> bool {
    unsafe {
        let plain = JSValue::from_bits(slot_bits(obj, slot)).is_number()
            && crate::object::shapes::shape_record_of_receiver((*obj).shape_word())
                .is_some_and(|record| record.lane(slot) == crate::object::field_rep::REP_ANY);
        if plain {
            // GC_STORE_AUDIT(POINTER_FREE): a Number over a Number.
            crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj))
                .cast::<u64>()
                .add(slot as usize)
                .write(number.to_bits());
        }
        plain
    }
}

impl EmitterView {
    /// node's `this._eventsCount`: the own count, or the inherited 0 when the
    /// count is the layout's hole, the chain intercepts none of the layout's
    /// keys, and the first count can be stored in place (every later key of
    /// node's order still a hole). `None` sends the caller to the full path.
    fn count(&self) -> Option<f64> {
        match self.count {
            // SAFETY: the count position of the live emitter.
            Count::Slot(slot) => {
                let count = number_of(f64::from_bits(unsafe { state_bits(self.target.0, slot) }));
                (!count.is_nan()).then_some(count)
            }
            Count::Hole => {
                use crate::object::native_instance_layout as nil;
                // SAFETY: `emitter_state` found the live emitter on a layout.
                let inherited = unsafe {
                    nil::instance_layout(self.target.0).is_some_and(|layout| {
                        nil::on_layout_with_plain_chain(self.target.0, (*layout).layout_id)
                            && nil::hole_fills_in_place(
                                self.target.0,
                                crate::object::runtime_layouts::emitter_slot::EVENTS_COUNT,
                            )
                    })
                };
                inherited.then_some(0.0)
            }
        }
    }

    /// `this._eventsCount = count` after [`Self::count`] answered: an
    /// overwrite, or node's own-property creation filling the layout's hole
    /// in place.
    fn store_count(&self, count: f64) {
        let slot = match self.count {
            Count::Slot(slot) => slot,
            Count::Hole => crate::object::runtime_layouts::emitter_slot::EVENTS_COUNT,
        };
        if self.on_layout && unsafe { overwrite_number(self.target.0, slot, count) } {
            return;
        }
        // SAFETY: an own plain data position of the live emitter, or its
        // layout's hole that `count` proved fills in place.
        unsafe { state_store(self.target.0, slot, count.to_bits()) };
    }

    /// node's `_getMaxListeners(this)`: `_maxListeners`, or the default when
    /// it is `undefined`.
    fn max_listeners(&self, target: f64) -> f64 {
        let max = if self.on_layout {
            // SAFETY: the layout's fixed inline slot of the live emitter.
            f64::from_bits(unsafe {
                slot_bits(
                    self.target.0,
                    crate::object::runtime_layouts::emitter_slot::MAX_LISTENERS,
                )
            })
        } else {
            state_get(target, crate::runtime_state_key!(MAX_LISTENERS_KEY))
        };
        if max.to_bits() == crate::value::TAG_HOLE {
            state_get(target, crate::runtime_state_key!(MAX_LISTENERS_KEY))
        } else if is_undefined(max) {
            default_max_listeners()
        } else {
            max
        }
    }
}

/// Where an event map holds an own plain data key: a slot its layout names,
/// or an entry of its overflow, which takes the keys a program adds and then
/// lists all of them.
#[derive(Clone, Copy)]
enum Place {
    Slot(u32),
    Entry(u32),
}

/// The place of the key `bytes` in the event map `map` (`flags` its header
/// flags, validated by `ordinary_object`). `Some(None)` when it has no such
/// own key, `None` when its keys cannot say so.
#[inline(always)]
fn event_place(
    map: *mut crate::object::ObjectHeader,
    flags: u16,
    key_bits: u64,
    bytes: &[u8],
) -> Option<Option<Place>> {
    // SAFETY: a live ordinary object. Without the shadow bit it has no overflow.
    if unsafe { !crate::object::overflow::shadowed(map) } {
        return own_slot_in(map, flags, key_bits, bytes).map(|slot| slot.map(Place::Slot));
    }
    overflow_place(map, flags, key_bits, bytes)
}

/// [`event_place`] of a map that can have an overflow. Out of line, so that
/// an emitter without added keys pays one test.
#[inline(never)]
fn overflow_place(
    map: *mut crate::object::ObjectHeader,
    flags: u16,
    key_bits: u64,
    bytes: &[u8],
) -> Option<Option<Place>> {
    use crate::object::overflow;
    // SAFETY: a live ordinary object; nothing here allocates.
    unsafe {
        let table = overflow::table(map);
        if table.is_null() {
            return own_slot_in(map, flags, key_bits, bytes).map(|slot| slot.map(Place::Slot));
        }
        // An index key can live outside the table.
        if flags & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0
            || bytes.first().is_some_and(u8::is_ascii_digit)
        {
            return None;
        }
        match overflow::find_text(table, key_bits, bytes) {
            None => Some(None),
            Some(entry) => {
                let attrs = overflow::entry_attrs(table as *const crate::array::ArrayHeader, entry);
                (overflow::plain_writable_value(table, entry)
                    || crate::object::key_attrs::entry_is_plain_writable_data(attrs)
                        && overflow::get_from(table, map, entry)
                            .is_some_and(|bits| bits != crate::value::TAG_HOLE))
                .then_some(Some(Place::Entry(entry)))
            }
        }
    }
}

impl Place {
    /// # Safety
    /// `event_place` named this place of the live `map`, which has not
    /// gained or lost a key since.
    unsafe fn read(self, map: *mut crate::object::ObjectHeader) -> f64 {
        f64::from_bits(match self {
            Place::Slot(slot) => slot_bits(map, slot),
            Place::Entry(entry) => {
                let table = crate::object::overflow::table(map);
                if crate::object::overflow::plain_writable_value(table, entry) {
                    *crate::object::overflow::value_at(table, entry)
                } else {
                    crate::object::overflow::get(map, entry).unwrap_or(crate::value::TAG_UNDEFINED)
                }
            }
        })
    }

    /// # Safety
    /// As [`Self::read`]; the map is not frozen.
    unsafe fn store(self, map: *mut crate::object::ObjectHeader, value: f64) {
        match self {
            Place::Slot(slot) => {
                crate::object::store_object_field_slot(map, slot as usize, value.to_bits())
            }
            Place::Entry(entry) => {
                crate::object::overflow::store_own_value_entry(map, entry, value)
            }
        }
    }
}

/// Does a key `map` lacks read `undefined` and add as an own key: a null
/// `[[Prototype]]`, or an unwritten `%Object.prototype%` without the key?
fn absent_key_is_free(map: *mut crate::object::ObjectHeader, flags: u16, event: f64) -> bool {
    null_prototype(map, flags)
        || (chain_lacks_meta_events(map)
            && with_string_bytes(event, |bytes| !names_object_prototype_key(bytes)) == Some(true))
}

/// node's `_addListener(target, type, listener, prepend)` with no
/// `newListener` listener, answered by the two shapes: `events[type]` is an
/// own key of `_events` or absent from it. No listener yet: `events[type] = listener;
/// ++this._eventsCount`. One: the pair. Several: the list grows. The leak
/// check runs as node's does. `false`, having changed nothing, otherwise.
pub(super) fn add_listener_fast(target: f64, event: f64, listener: f64, prepend: bool) -> bool {
    let Some(view) = emitter_view(target, b"newListener") else {
        return false;
    };
    let (events_obj, events_flags) = view.events_obj;
    let key_bits = event.to_bits();
    // SAFETY: the `_events` object `emitter_view` validated.
    if unsafe { (*events_obj).class_id } != 0 {
        return false;
    }
    let Some(Some(found)) = with_string_bytes(event, |bytes| {
        event_place(events_obj, events_flags, key_bits, bytes)
    }) else {
        return false;
    };
    match found {
        Some(place) => {
            // SAFETY: `event_place` resolved the place on the live map.
            let existing = unsafe { place.read(events_obj) };
            if is_undefined(existing) {
                let Some(count) = view.count() else {
                    return false;
                };
                // SAFETY: own plain data of the live, extensible,
                // descriptor-free map; the funnel runs the barrier.
                unsafe { place.store(events_obj, listener) };
                view.store_count(count + 1.0);
                return true;
            }
            add_more_listener(target, &view, place, existing, listener, event, prepend)
        }
        None => {
            if !absent_key_is_free(events_obj, events_flags, event) {
                return false;
            }
            add_absent_listener(&view, event, listener)
        }
    }
}

/// [`add_listener_fast`] when `type`'s one listener is a function
/// (`existing`, at `place` of `_events`): node's pair
/// (`[existing, listener]`, `pair[kEmitting] = 0`) into that place, then
/// the leak check. Any other `existing` is a list to node (its `kEmitting` read,
/// its own `push`): `false`, nothing changed, for the full path.
fn add_more_listener(
    target: f64,
    view: &EmitterView,
    place: Place,
    existing: f64,
    listener: f64,
    event: f64,
    prepend: bool,
) -> bool {
    if !is_callable_value(existing) {
        return false;
    }
    let max = view.max_listeners(target);
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let events = scope.root_nanbox_f64(view.events);
    let existing = scope.root_nanbox_f64(existing);
    let event = scope.root_nanbox_f64(event);
    let (first, second) = if prepend {
        (listener, existing.get_nanbox_f64())
    } else {
        (existing.get_nanbox_f64(), listener)
    };
    let list = scope.root_nanbox_f64(new_listener_pair(first, second));
    {
        // The map moved at most (a collection keeps its keys): the same place
        // names `type`.
        let Some((events_obj, _)) = ordinary_object(events.get_nanbox_f64()) else {
            unreachable!("a rooted live map stays an ordinary object");
        };
        // SAFETY: the place `event_place` resolved on this map's unchanged keys.
        unsafe { place.store(events_obj, list.get_nanbox_f64()) };
    }
    // The pair's length is 2; a `_maxListeners` that is not a Number takes
    // node's comparisons in the full check.
    if !crate::value::JSValue::from_bits(max.to_bits()).is_number() || (max > 0.0 && 2.0 > max) {
        check_listener_limit(
            target.get_nanbox_f64(),
            event.get_nanbox_f64(),
            list.get_nanbox_f64(),
        );
    }
    true
}

/// [`add_listener_fast`] for a key absent from `_events`: the count first
/// (the add may allocate), then the key; a refused add restores the count.
fn add_absent_listener(view: &EmitterView, event: f64, listener: f64) -> bool {
    let (events_obj, events_flags) = view.events_obj;
    let key_bits = event.to_bits();
    let key = with_string_bytes(event, |bytes| {
        // The key-add edges are keyed by the interned heap string.
        let heap = crate::value::is_heap_string_bits(key_bits);
        let ptr = (key_bits & crate::value::POINTER_MASK) as *const crate::StringHeader;
        // SAFETY: a heap string value's pointer names a live string header.
        if heap && unsafe { string_is_interned(ptr) } {
            Some(ptr)
        } else {
            crate::string::intern_lookup_bytes(bytes)
        }
    });
    let key = key
        .flatten()
        .filter(|_| null_prototype(events_obj, events_flags));
    let Some(count) = view.count() else {
        return matches!(view.count, Count::Hole) && add_first_listener(view, key, event, listener);
    };
    view.store_count(count + 1.0);
    if !add_absent_key(events_obj, key, event, listener) {
        restore_count(view, count);
        return false;
    }
    true
}

/// [`add_absent_listener`] on a layout emitter whose count is absent and not
/// the next key in node's order: `_events[type] = listener`, then
/// `_eventsCount` created as [`layout_create`] orders it.
fn add_first_listener(
    view: &EmitterView,
    key: Option<*const crate::StringHeader>,
    event: f64,
    listener: f64,
) -> bool {
    let target = crate::value::js_nanbox_pointer(view.target.0 as i64);
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    if !add_absent_key(view.events_obj.0, key, event, listener) {
        return false;
    }
    super::adjust_events_count(target.get_nanbox_f64(), super::CountChange::Increment);
    true
}

/// `_events[type] = listener` for the absent key `event`: by the key-add
/// transition when a null-prototype map has one for the interned `key`, else
/// as the dynamic write that puts it in the map's overflow. `false`, having
/// changed and allocated nothing, otherwise.
fn add_absent_key(
    map: *mut crate::object::ObjectHeader,
    key: Option<*const crate::StringHeader>,
    event: f64,
    listener: f64,
) -> bool {
    // SAFETY: `emitter_view` and `add_listener_fast` proved the add's
    // preconditions: a class-less ordinary object, no frozen, sealed,
    // non-extensible or descriptor flag, the key absent.
    unsafe {
        key.is_some_and(|key| {
            crate::object::overflow::table(map).is_null()
                && crate::object::add_absent_key_to_null_proto_object(map, key, listener)
        }) || (crate::object::shapes::object_prototype_word(map) == crate::value::TAG_NULL
            && crate::object::shape_store::append_absent_key(map, event, listener))
            || crate::object::shape_store::try_dynamic_store(map, event, listener).is_some()
    }
}

/// Undo [`EmitterView::store_count`] of a refused add: the previous own
/// count, or the hole again (nothing observed the filled slot).
fn restore_count(view: &EmitterView, count: f64) {
    match view.count {
        Count::Slot(_) => view.store_count(count),
        // SAFETY: the slot `store_count` just filled in place.
        Count::Hole => unsafe {
            crate::object::store_object_field_slot(
                view.target.0,
                crate::object::runtime_layouts::emitter_slot::EVENTS_COUNT as usize,
                crate::value::TAG_HOLE,
            )
        },
    }
}

/// Is the heap string `key` the intern table's (a key-add edge's key)?
///
/// # Safety
/// `key` is a live heap string header.
unsafe fn string_is_interned(key: *const crate::StringHeader) -> bool {
    crate::value::addr_class::try_read_gc_header(key as usize).is_some_and(|header| {
        header.obj_type == crate::gc::GC_TYPE_STRING
            && header.gc_flags & crate::gc::GC_FLAG_INTERNED != 0
    })
}

/// node's `removeListener(type, listener)` when `type`'s one listener is
/// `listener` itself: decrement the count, then reset an empty map or
/// delete the key while another event keeps the map.
pub(super) fn remove_only_listener_fast(target: f64, event: f64, listener: f64) -> bool {
    // Shape mode (a stream's preset map) keeps the removed key, holding
    // `undefined`.
    let shape_mode = keeps_removed_keys(target);
    let Some(view) = emitter_view(target, b"removeListener") else {
        return false;
    };
    let (events_obj, events_flags) = view.events_obj;
    let key_bits = event.to_bits();
    let place = with_string_bytes(event, |bytes| {
        event_place(events_obj, events_flags, key_bits, bytes)
    });
    let Some(Some(Some(place))) = place else {
        return false;
    };
    // SAFETY: the place was resolved on the live map just validated.
    let list = unsafe { place.read(events_obj) }.to_bits();
    let Count::Slot(_) = view.count else {
        return false;
    };
    let Some(count) = view.count() else {
        return false;
    };
    if list != listener.to_bits() || count.is_nan() || count < 1.0 {
        return false;
    }
    view.store_count(count - 1.0);
    if shape_mode {
        // node: `events[type] = undefined`, an overwrite of the own slot.
        // SAFETY: own data of the live, descriptor-free map.
        unsafe { place.store(events_obj, undefined_value()) };
        return true;
    }
    if count == 1.0 {
        // No removeListener callback can observe the reset (emitter_view
        // proved it absent). Root before the fresh map can collect, and
        // never reuse this view's raw pointers after that allocation.
        reset_events(target);
        return true;
    }
    // `delete events[type]`: the last-added key's rollback when it is one
    // (`object::delete_last_key`), else the full delete. Nothing reads the
    // emitter after it.
    let deleted = match place {
        // SAFETY: `_events` is the live object validated above, `slot` its
        // key's slot on its current shape; the delete re-validates the receiver.
        Place::Slot(slot) => unsafe {
            crate::object::delete_last_key::try_delete_last_added_key_at(events_obj, slot)
        },
        Place::Entry(_) => None,
    };
    if deleted.is_none() {
        let _ = crate::object::delete_dynamic_value(view.events, event);
    }
    true
}

/// The live map, not the emitter, determines which preset slots exist.
fn preset_listener_slot(word: u32, event: &[u8]) -> Option<u32> {
    use crate::object::runtime_layouts::{
        STREAM_EVENTS_OUTGOING as out, STREAM_EVENTS_READABLE as read,
    };
    use crate::object::slot_value::LayoutKey;
    Some(match (word, event) {
        (read::WORD, b"close") => read::SE_ATOM_CLOSE::SLOT,
        (read::WORD, b"error") => read::SE_ATOM_ERROR::SLOT,
        (read::WORD, b"data") => read::SE_ATOM_DATA::SLOT,
        (read::WORD, b"end") => read::NP_ATOM_END::SLOT,
        (read::WORD, b"readable") => read::NP_ATOM_READABLE::SLOT,
        (out::WORD, b"close") => out::SE_ATOM_CLOSE::SLOT,
        (out::WORD, b"error") => out::SE_ATOM_ERROR::SLOT,
        (out::WORD, b"finish") => out::SE_ATOM_FINISH::SLOT,
        (out::WORD, b"prefinish") => out::SE_ATOM_PREFINISH::SLOT,
        (out::WORD, b"drain") => out::SE_ATOM_DRAIN::SLOT,
        _ => return None,
    })
}

/// Is `_events` the first key of `obj`, a plain value in its first slot? That
/// is how the objects are born that take more keys than an emitter layout has.
///
/// # Safety
/// `obj` is a live ordinary object.
unsafe fn leads_with_events(obj: *const crate::object::ObjectHeader) -> bool {
    use crate::object::key_attrs::{entry_is_plain_writable_data, keys_entry};
    use crate::object::runtime_layouts::{EVENT_EMITTER, NP_ATOM_U_EVENTS};
    if crate::object::overflow::shadowed(obj) || (*obj).class_id != 0 {
        return false;
    }
    let keys = crate::object::object_keys(obj);
    keys.count() as usize > EVENT_EMITTER::SLOT_COUNT
        && keys.storage_slot(0) == 0
        && keys.get(0).is_string()
        && keys.get(0).as_string_ptr().cast::<u8>() == NP_ATOM_U_EVENTS.string.cast()
        && entry_is_plain_writable_data(keys_entry(keys.arr(), 0))
}

/// `this._events[type]` for an emitter whose shapes answer it: the stored
/// listener (a function or an array of them), `Some(undefined)` when none.
pub(super) fn listeners_of_fast(target: f64, event: f64) -> Option<f64> {
    use crate::object::runtime_layouts::{
        EVENT_EMITTER, INCOMING_MESSAGE, SERVER_RESPONSE, emitter_slot,
    };
    let (obj, flags) = ordinary_object(target)?;
    // SAFETY: the live emitter needs no count. HTTP layout descendants retain its
    // own data slot even after a program adds unrelated keys.
    let events = unsafe {
        let word = (*obj).parent_class_id;
        if word == EVENT_EMITTER::WORD
            || matches!(
                crate::object::shapes::runtime_base_of_word(word),
                INCOMING_MESSAGE::WORD | SERVER_RESPONSE::WORD
            )
            || leads_with_events(obj)
            || crate::object::native_instance_layout::instance_layout(obj).is_some()
        {
            slot_bits(obj, emitter_slot::EVENTS)
        } else {
            state_bits(obj, state_slot_in(obj, flags, EVENTS_KEY)?)
        }
    };
    if events == crate::value::TAG_HOLE {
        return None;
    }
    let (map, flags) = ordinary_object(f64::from_bits(events))?;
    with_string_bytes(event, |bytes| {
        // SAFETY: no safepoint since validating the current map. Only an
        // exact, unshadowed preset has these inline data slots.
        if flags & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS == 0
            && let Some(slot) = preset_listener_slot(unsafe { (*map).parent_class_id }, bytes)
        {
            let bits = unsafe { slot_bits(map, slot) };
            return (bits != crate::value::TAG_HOLE).then_some(f64::from_bits(bits));
        }
        match event_place(map, flags, event.to_bits(), bytes)? {
            Some(place) => Some(unsafe { place.read(map) }),
            None if null_prototype(map, flags) => Some(undefined_value()),
            None => (!names_object_prototype_key(bytes) && chain_lacks_meta_events(map))
                .then(undefined_value),
        }
    })?
}

/// Does the realm's unwritten `Object.prototype` define `name`?
fn names_object_prototype_key(name: &[u8]) -> bool {
    matches!(
        name,
        b"constructor"
            | b"hasOwnProperty"
            | b"isPrototypeOf"
            | b"propertyIsEnumerable"
            | b"toLocaleString"
            | b"toString"
            | b"valueOf"
    ) || name.starts_with(b"__")
}

/// Does `events`, an `_events` value, read `undefined` for the meta event
/// `meta`, by its shape alone? `false` leaves the ordinary Get to answer.
pub(super) fn lacks_meta_event(events: f64, meta: &[u8]) -> bool {
    ordinary_object(events).is_some_and(|(obj, flags)| meta_event_absent(obj, flags, meta))
}

/// `this._events = events; this._eventsCount = 0` on an emitter whose state
/// keys are own plain data slots of a receiver that is not frozen (one
/// validation for both stores). `false`, having stored nothing, otherwise.
pub(super) fn reset_events_fast(target: f64, events: f64) -> bool {
    let Some((obj, flags)) = ordinary_object(target) else {
        return false;
    };
    if flags & crate::gc::OBJ_FLAG_FROZEN != 0 {
        return false;
    }
    let Some((events_slot, Some(Count::Slot(count_slot)), _)) = emitter_state(obj, flags) else {
        return false;
    };
    // SAFETY: own plain data slots of the live emitter; the funnel checks
    // the representation and runs the barrier.
    unsafe {
        state_store(obj, events_slot, events.to_bits());
        state_store(obj, count_slot, 0f64.to_bits());
    }
    true
}

#[cfg(test)]
mod method_body_tests {
    use super::*;

    #[test]
    fn emitter_operations_use_spilled_state_despite_unrelated_attributes() {
        let _global = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        // An ordinary emitter whose two inline slots hold other keys, so its
        // state keys spill (every stream class is born on its layout, in
        // fixed slots).
        let target =
            crate::value::js_nanbox_pointer(crate::object::js_object_alloc_plain(2) as i64);
        state_set(target, crate::runtime_state_key!(b"a"), 1.0);
        state_set(target, crate::runtime_state_key!(b"b"), 2.0);
        init_event_emitter_state(target);
        // Node inherits its initial zero count. Give this storage witness an
        // own count before asking the two-own-slot reset helper to accept it.
        state_set(target, crate::runtime_state_key!(EVENTS_COUNT_KEY), 0.0);
        let (obj, _, _) = state_slot(target, EVENTS_KEY).unwrap();
        assert!(unsafe { crate::object::object_live_slot_count(obj) } <= 2);
        let events = new_events_object();
        assert!(reset_events_fast(target, events));
        assert_eq!(
            state_get(target, crate::runtime_state_key!(EVENTS_KEY)).to_bits(),
            events.to_bits()
        );
        assert_eq!(
            state_get(target, crate::runtime_state_key!(EVENTS_COUNT_KEY)),
            0.0
        );
        // A scalar suffices to test the storage operation; the public add
        // operation validates callability before entering this helper.
        let event = name_key(b"x");
        // An event key is a computed key, which the map's overflow takes. The
        // fast helper adds it there and counts it in the spilled state.
        assert!(add_listener_fast(target, event, 17.0, false));
        assert_eq!(
            state_get(target, crate::runtime_state_key!(EVENTS_COUNT_KEY)),
            1.0
        );
        assert_eq!(get_key(events, event), 17.0);
        // A memo hit must stop answering after this key's attributes change.
        let descriptor = crate::object::js_object_alloc(0, 2);
        let descriptor = crate::value::js_nanbox_pointer(descriptor as i64);
        set_named(
            descriptor,
            crate::runtime_state_key!(b"writable"),
            f64::from_bits(crate::value::TAG_FALSE),
        );
        crate::object::js_object_define_property(target, name_key(EVENTS_COUNT_KEY), descriptor);
        assert!(state_slot(target, EVENTS_COUNT_KEY).is_none());
        assert!(!reset_events_fast(target, new_events_object()));
        assert_eq!(
            state_get(target, crate::runtime_state_key!(EVENTS_COUNT_KEY)),
            1.0
        );
    }

    /// The bytes of `obj`'s own keys, in `Reflect.ownKeys` order.
    fn own_key_names(obj: f64) -> Vec<Vec<u8>> {
        let keys = crate::proxy::js_reflect_own_keys(obj);
        let arr = crate::value::js_nanbox_get_pointer(keys) as *const crate::array::ArrayHeader;
        (0..crate::array::js_array_length(arr))
            .map(|i| {
                with_string_bytes(crate::array::js_array_get_f64(arr, i), <[u8]>::to_vec).unwrap()
            })
            .collect()
    }

    fn names(list: &[&str]) -> Vec<Vec<u8>> {
        list.iter().map(|name| name.as_bytes().to_vec()).collect()
    }

    #[test]
    fn http_listener_reads_follow_replaced_maps_and_inherited_keys() {
        use crate::object::node_http_prototypes as http;
        let _global = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let undef = undefined_value();
        let request = unsafe { http::js_node_http_incoming_message_create(undef) };
        unsafe { http::js_node_http_incoming_message_init(request, undef) };
        let response = unsafe { http::js_node_http_server_response_birth(undef, request) };
        let events = crate::runtime_state_key!(EVENTS_KEY);
        let readable = events.read_value(request);
        let outgoing = events.read_value(response);
        let finish = name_key(b"finish");
        let end = name_key(b"end");
        let callback = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
            crate::fn_info!(native_args super::super::ns_once_wrapper, 0),
            4,
        ) as i64);
        set_key(readable, end, callback);
        set_key(outgoing, finish, callback);
        assert_eq!(stream_listener_count_for_event(request, end), 1);
        assert_eq!(stream_listener_count_for_event(response, finish), 1);

        events.write_value(request, outgoing);
        assert_eq!(stream_listener_count_for_event(request, end), 0);
        assert_eq!(stream_listener_count_for_event(request, finish), 1);
        let proto = new_events_object();
        set_key(proto, finish, callback);
        crate::object::js_object_set_prototype_of(outgoing, proto);
        let (map, _) = ordinary_object(outgoing).unwrap();
        crate::object::js_object_delete_field(map, crate::string::intern_ascii_literal(b"finish"));
        assert!(listeners_of_fast(request, finish).is_none());
        assert_eq!(stream_listener_count_for_event(request, finish), 1);
    }

    #[test]
    fn stream_preset_events_follow_node_and_adds_take_the_layout_slots() {
        use crate::object::runtime_layouts::emitter_slot;
        let _global = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let r = crate::node_stream::js_node_stream_readable_new(undefined_value());
        let w = crate::node_stream::js_node_stream_writable_new(undefined_value());
        let d = crate::node_stream::js_node_stream_duplex_new(undefined_value());
        let events = |s| state_get(s, crate::runtime_state_key!(EVENTS_KEY));
        let count = |s| state_get(s, crate::runtime_state_key!(EVENTS_COUNT_KEY));
        assert_eq!(
            own_key_names(events(r)),
            names(&["close", "error", "data", "end", "readable"])
        );
        assert_eq!(
            own_key_names(events(w)),
            names(&["close", "error", "prefinish", "finish", "drain"])
        );
        assert_eq!(
            own_key_names(events(d)),
            names(&[
                "close",
                "error",
                "prefinish",
                "finish",
                "drain",
                "data",
                "end",
                "readable"
            ])
        );
        // node's literal: Object.prototype, which (unwritten) holds no meta-event.
        let (map, map_flags) = ordinary_object(events(r)).unwrap();
        assert!(!null_prototype(map, map_flags));
        assert!(chain_lacks_meta_events(map));
        // `_eventsCount` is the layout's hole (inherited 0) until the first
        // listener, which fills it in place.
        let (obj, _) = ordinary_object(r).unwrap();
        assert!(unsafe { crate::object::native_instance_layout::instance_layout(obj) }.is_some());
        assert_eq!(
            unsafe { slot_bits(obj, emitter_slot::EVENTS_COUNT) },
            crate::value::TAG_HOLE
        );
        assert_eq!(count(r), 0.0);
        let end = name_key(b"end");
        let listener = || {
            crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
                crate::fn_info!(native_args super::super::ns_once_wrapper, 0),
                4,
            ) as i64)
        };
        let (l1, l2, l3) = (listener(), listener(), listener());
        assert!(add_listener_fast(r, end, l1, false));
        assert_eq!(
            unsafe { slot_bits(obj, emitter_slot::EVENTS_COUNT) },
            1f64.to_bits()
        );
        assert_eq!(count(r), 1.0);
        assert_eq!(get_key(events(r), end).to_bits(), l1.to_bits());
        assert_eq!(
            listeners_of_fast(r, end).map(f64::to_bits),
            Some(l1.to_bits())
        );
        // The second listener makes node's pair in the layout slot; the third,
        // a prepend onto that list, is node's list path: the full algorithm.
        // The count stays.
        assert!(add_listener_fast(r, end, l2, false));
        assert!(!add_listener_fast(r, end, l3, true));
        super::super::register_listener(r, end, l3, true);
        let list = get_key(events(r), end);
        assert!(is_array_value(list));
        let arr = crate::value::js_nanbox_get_pointer(list) as *const crate::array::ArrayHeader;
        assert_eq!(crate::array::js_array_length(arr), 3);
        assert_eq!(
            crate::array::js_array_get_f64(arr, 0).to_bits(),
            l3.to_bits()
        );
        assert_eq!(
            crate::array::js_array_get_f64(arr, 2).to_bits(),
            l2.to_bits()
        );
        assert_eq!(count(r), 1.0);
        // A key the preset lacks, on an Object.prototype map, is added too; a
        // name that Object.prototype defines takes the full path.
        let (foo, to_string) = (name_key(b"foo"), name_key(b"toString"));
        assert_eq!(
            listeners_of_fast(r, foo).map(f64::to_bits),
            Some(crate::value::TAG_UNDEFINED)
        );
        assert!(!add_listener_fast(r, to_string, l1, false));
        assert_eq!(count(r), 1.0);
        assert!(add_listener_fast(r, foo, l1, false));
        assert_eq!(
            listeners_of_fast(r, foo).map(f64::to_bits),
            Some(l1.to_bits())
        );
        assert!(listeners_of_fast(r, to_string).is_none());
        assert_eq!(count(r), 2.0);
        // Shape mode (the preset map): removing the only listener keeps the
        // key, holding undefined.
        let finish = name_key(b"finish");
        assert!(keeps_removed_keys(w));
        assert!(add_listener_fast(w, finish, l1, false));
        assert_eq!(count(w), 1.0);
        assert!(!remove_only_listener_fast(w, finish, l2));
        assert!(remove_only_listener_fast(w, finish, l1));
        assert_eq!(count(w), 0.0);
        assert_eq!(
            listeners_of_fast(w, finish).map(f64::to_bits),
            Some(crate::value::TAG_UNDEFINED)
        );
        assert_eq!(
            own_key_names(events(w)),
            names(&["close", "error", "prefinish", "finish", "drain"])
        );
        // A `newListener` listener on the map: every add takes node's full
        // algorithm (it announces the listener first).
        set_key(events(w), name_key(b"newListener"), l2);
        assert!(!add_listener_fast(w, name_key(b"drain"), l3, false));
        assert_eq!(count(w), 0.0);
    }

    #[test]
    fn outgoing_preset_and_once_wrapper_are_born_on_their_layouts() {
        let _global = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        // OutgoingMessage's preset, in node's order, of Object.prototype.
        let events = crate::node_stream::new_stream_events_object(
            crate::node_stream::StreamEvents::Outgoing,
        );
        assert_eq!(
            own_key_names(events),
            names(&["close", "error", "finish", "prefinish", "drain"])
        );
        let (map, map_flags) = ordinary_object(events).unwrap();
        assert!(!null_prototype(map, map_flags));
        assert!(chain_lacks_meta_events(map));
        assert_eq!(
            get_key(events, name_key(b"finish")).to_bits(),
            crate::value::TAG_UNDEFINED
        );
        // node's `function wrapper` with `wrapper.listener`: length 0, name
        // "wrapper", and `listener` read through the closure's keyed shape.
        let r = crate::node_stream::js_node_stream_readable_new(undefined_value());
        let listener = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
            crate::fn_info!(native_args super::super::ns_once_wrapper, 0),
            4,
        ) as i64);
        let wrapper = super::super::once_wrap(r, name_key(b"end"), listener);
        let ptr = crate::value::js_nanbox_get_pointer(wrapper) as usize;
        assert_eq!(
            crate::closure::closure_get_dynamic_prop(ptr, "listener").to_bits(),
            listener.to_bits()
        );
        assert_eq!(
            with_string_bytes(
                crate::closure::closure_get_dynamic_prop(ptr, "name"),
                <[u8]>::to_vec
            ),
            Some(b"wrapper".to_vec())
        );
        assert_eq!(crate::closure::closure_get_dynamic_prop(ptr, "length"), 0.0);
        let closure = ptr as *const crate::closure::ClosureHeader;
        assert_ne!(
            unsafe { (*closure).shape_id },
            crate::closure::shape::function_dictionary_shape(),
            "the born bag keeps the wrapper on a described (keyed) shape"
        );
    }

    #[test]
    fn spill_refusal_negative_control_rejects_the_storage_witness() {
        let test = "node_stream::event_emitter::shape::method_body_tests::emitter_operations_use_spilled_state_despite_unrelated_attributes";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("PERRY_TEST_EMITTER_INLINE_ONLY", "1")
            .output()
            .unwrap();
        assert!(
            !output.status.success(),
            "the inline-only mutation must fail the spill witness"
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("FAILED"),
            "the witness must run and fail: {stdout}"
        );
    }

    #[test]
    fn method_fast_dispatch_follows_the_resolved_body_for_aliases_and_overrides() {
        let _global = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let target = crate::node_stream::js_event_emitter_object_new(undefined_value());
        let builtin_proto = shape_prototype(ordinary_object(target).unwrap().0).unwrap();
        let emit = get_named(builtin_proto, crate::runtime_state_key!(b"emit"));
        // Keep the aliases inline on a private prototype; the realm's
        // shared prototype may already be full after another unit test.
        let proto =
            crate::value::js_nanbox_pointer(crate::object::js_object_alloc_null_proto(0, 4) as i64);
        crate::object::js_object_set_prototype_of(target, proto);
        let alias_id = crate::value::JSValue::try_short_string(b"alias")
            .unwrap()
            .bits() as i64;
        let other_id = crate::value::JSValue::try_short_string(b"other")
            .unwrap()
            .bits() as i64;
        // Static keys of the prototype's layout: a runtime-state write of a
        // NEW key is an ordinary computed-key Set, which object model step 4
        // routes to the overflow, and the shape method proof reads layouts.
        for (name, value) in [(b"alias".as_slice(), emit), (b"other".as_slice(), 42.0)] {
            crate::object::js_object_set_field_by_name(
                ordinary_object(proto).unwrap().0,
                crate::string::intern_ascii_literal(name),
                value,
            );
        }
        let args = [f64::from_bits(
            crate::value::JSValue::try_short_string(b"none")
                .unwrap()
                .bits(),
        )];
        unsafe {
            assert_eq!(
                shape_method(target, alias_id, b"alias").unwrap().to_bits(),
                emit.to_bits()
            );
            assert_eq!(shape_method(target, other_id, b"other"), Some(42.0));
            let obj = ordinary_object(target).unwrap().0;
            crate::object::js_object_set_field_by_name(
                ordinary_object(proto).unwrap().0,
                crate::string::intern_ascii_literal(b"non_static_method_id"),
                emit,
            );
            let _ = obj;
            assert_eq!(
                shape_method(target, alias_id, b"alias").unwrap().to_bits(),
                emit.to_bits()
            );
            assert_eq!(
                crate::node_stream::emitter_emit_call(target, alias_id, b"alias", args.as_ptr(), 1)
                    .map(f64::to_bits),
                Some(crate::value::TAG_FALSE)
            );
            assert_eq!(
                crate::node_stream::emitter_emit_call(target, other_id, b"other", args.as_ptr(), 1),
                None
            );
            set_named(target, crate::runtime_state_key!(b"alias"), 13.0);
            assert_eq!(
                crate::node_stream::emitter_emit_call(target, alias_id, b"alias", args.as_ptr(), 1),
                None
            );
        }
    }
}
