//! A fresh object stamped straight into its final, linked shape.
//!
//! The ordinary way an object reaches a shape is one transition per change:
//! a key-add per key, an attribute edit per non-default key, a prototype
//! transition for its link, a lane relearn for the closures it holds. An
//! object whose final keys, attributes, prototype and slot values are all
//! known before it escapes can skip every intermediate shape: this mints the
//! final one from those facts by exact-facts interning (the same record any
//! ordinary path reaching the same facts gets) and stamps it once.

use super::*;
use crate::codegen_abi::LayoutWord;
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;
use crate::object::shapes::StaticBirth;

/// Stamp fresh, unobserved `obj` with the shape of `keys[0..count]` (a
/// canonical list carrying its attribute entries), [[Prototype]] identity
/// `proto_id` naming `proto_bits`, and a ConstFn lane on each slot below
/// `count` that `lane` selects and whose value is a closure of one permanent
/// body. Every slot below `count` already holds its value, inline. `obj` has
/// no meta record, so the shape alone records its [[Prototype]]. Returns
/// false, leaving `obj` on its birth shape, when the facts are refused.
///
/// # Safety
/// `obj` is a live, fresh `ObjectHeader` with at least `count` inline slots;
/// `keys` is a live canonical keys array with `count` keys; nothing
/// allocates between the caller's slot stores and this call.
pub(crate) unsafe fn stamp_linked_final_shape(
    obj: *mut crate::object::ObjectHeader,
    keys: impl Into<super::ShapeKeys>,
    count: u32,
    proto_id: u64,
    proto_bits: u64,
    lane: impl Fn(u32) -> bool,
) -> bool {
    stamp_linked_final_shape_requested(obj, keys, count, proto_id, proto_bits, lane, None)
}

/// The declaration's private holder identity has already been marked.
/// Requested ids are validated against the complete shape facts.
pub(crate) unsafe fn stamp_linked_final_shape_requested(
    obj: *mut crate::object::ObjectHeader,
    keys: impl Into<super::ShapeKeys>,
    count: u32,
    proto_id: u64,
    proto_bits: u64,
    lane: impl Fn(u32) -> bool,
    requested: Option<crate::codegen_abi::PublishedShape>,
) -> bool {
    let shape_keys: super::ShapeKeys = keys.into();
    let keys = shape_keys.arr();
    if obj.is_null()
        || keys.is_null()
        || count == 0
        || (requested.is_none()
            && !crate::meta_read!(crate::meta_obj_from_kind!(obj as *mut _, proto_id)).is_null())
        || !shape_word_is_writable(obj)
    {
        return false;
    }
    let Some(birth) = object_shape_descriptor(obj) else {
        return false;
    };
    let base = (obj as *const u8).add(std::mem::size_of::<crate::object::ObjectHeader>());
    let mut infos: Vec<shapes_store::ConstFnSlotInfo> = Vec::new();
    let mut rep = crate::object::field_rep::REP_ANY;
    for slot in 0..count {
        if !lane(slot) {
            continue;
        }
        let bits = std::ptr::read(base.add(slot as usize * 8) as *const u64);
        if let Some(info) = crate::object::field_rep_store::constfn_store_info(bits) {
            infos.push(shapes_store::ConstFnSlotInfo { slot, info });
            rep = crate::object::field_rep::with_special_lane(rep, slot);
        }
    }
    let summary =
        receiver_extra_summary(obj) | crate::object::key_attrs::keys_summary_checked(keys, count);
    // The identity's word names the prototype before any shape names the
    // identity, as in `transition_object_shape_prototype`.
    shapes_prototype::write_identity_word(proto_id, proto_bits);
    let Ok(id) = shape_descriptor_intern_with_special_mode(
        shape_keys,
        LayoutFacts {
            logical_key_count: count,
            live_inline_slot_count: count,
            semantic_generation: if requested.is_some() {
                (1u64 << 63) | u64::from((*obj).class_id)
            } else {
                0
            },
            object_kind: store_kind::mint_kind(birth.object_kind, obj),
            hole_count: 0,
            proto_id,
        },
        LaneFacts {
            summary,
            rep,
            infos: &infos,
            // The receiver's private brands carry over (#11791).
            brands: birth.brands(),
        },
        requested.map(|r| r.identity),
        StaticBirth {
            static_request: requested,
            static_constfn: true,
        },
        0,
    ) else {
        return false;
    };
    if !crate::meta_read!(crate::meta_obj_from_kind!(obj as *mut _, proto_id)).is_null() {
        let meta = crate::meta_read!(crate::meta_obj_from_kind!(obj as *mut _, proto_id));
        crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).prototype));
        (*meta).prototype = proto_bits;
        // GC_STORE_AUDIT(BARRIERED): the meta may have promoted while the
        // holder was marked. Its prototype slot must be rewritten by minors.
        crate::gc::runtime_write_barrier_slot(
            meta as usize,
            std::ptr::addr_of_mut!((*meta).prototype) as usize,
            proto_bits,
        );
    }
    stamp_birth_shape_id_with_carrier_note(obj, id);
    debug_assert_object_shape_parity(obj);
    true
}

/// A declaration holder's static parent identity answers through the existing
/// class-function link (or the realm's Object prototype). Verify that its
/// physical link still names that object before projecting the identity.
/// Mutation mints a different identity when the link changes.
pub(crate) unsafe fn declaration_parent_identity(
    obj: *const crate::object::ObjectHeader,
    recorded: u64,
) -> Option<u64> {
    let record = &*ShapeSlab::agent_record_for_receiver((object_shape_stamp(obj)).0);
    if record.semantic_generation >> 32 != 0x8000_0000 {
        return None;
    }
    let pid = record.proto_id;
    let parent = if pid == PROTO_ID_DEFAULT {
        crate::object::prototype_chain::realm_default_prototype_addr(obj as usize)
            as *const crate::object::ObjectHeader
    } else if (PROTO_ID_CLASS..PROTO_ID_MIXED).contains(&pid) {
        let word = crate::object::class_holder_word_selected(pid as u32);
        let value = crate::JSValue::from_bits(word);
        if !value.is_pointer() {
            return None;
        }
        value.as_pointer::<crate::object::ObjectHeader>()
    } else {
        return None;
    };
    if !parent.is_null() && crate::value::js_nanbox_pointer(parent as i64).to_bits() == recorded {
        Some(pid)
    } else {
        None
    }
}

/// Is ShapeId `id` a class evaluation's copy of family layout `family`: the
/// layout's own facts (key list, slots, holes, kind, attributes, lanes) at
/// the identity `MIXED | class | serial` an instance of the layout's class
/// takes when it is linked to that evaluation's prototype, or at the
/// family's own prototype identity and integrity with private brands added
/// (#11791: a class with private methods or accessors brands its instance
/// before its field definitions run, `shapes::transition_object_shape_add_brand`)?
/// Such a record is the evaluation's family layout: every slot the family
/// names is where the family puts it, and the record names the prototype the
/// instance inherits from. Two directory reads; no descriptor copy.
pub(crate) fn shape_is_evaluation_layout_of(id: LayoutWord, family: LayoutWord) -> bool {
    if id == family {
        return false;
    }
    let (Some(r), Some(f)) = (
        ShapeSlab::agent_record_for_word_present(id),
        ShapeSlab::agent_record_for_word_present(family),
    ) else {
        return false;
    };
    // SAFETY: present records of this agent, read immediately.
    unsafe {
        let (r, f) = (&*r, &*f);
        // A brand changes no slot: the branded family layout is the family's.
        let branded_family = r.proto_id == f.proto_id
            && r.integrity_flags() == f.integrity_flags()
            && r.brands() != f.brands();
        (branded_family || proto_id_links_class_instance(r.proto_id, f.proto_id))
            && r.keys == f.keys
            && r.logical_key_count == f.logical_key_count
            && r.live_inline_slot_count == f.live_inline_slot_count
            && r.hole_count == f.hole_count
            && r.same_kind_as(f)
            && r.summary() == f.summary()
            && r.special_constfn_mask() == f.special_constfn_mask()
            && r.has_tail_constfn() == f.has_tail_constfn()
            && crate::object::field_rep::identity_with_special(r.rep)
                == crate::object::field_rep::identity_with_special(f.rep)
    }
}

/// The class family layout ShapeId `id` is an evaluation copy of
/// ([`shape_is_evaluation_layout_of`]), or 0: the record's
/// `family_desc_index_plus_one` fact ([`note_evaluation_layout`]). It is written
/// only after the copy's facts were checked against the family's, and both
/// are facts of their ShapeIds (an id never comes to name other facts; a
/// family layout's record lives as long as the program), so it holds for
/// the record's life. One directory read.
#[inline]
pub(crate) fn evaluation_family_desc_index_plus_one(id: LayoutWord) -> u32 {
    match ShapeSlab::agent_record_for_word_present(id) {
        // SAFETY: a present record of this agent, read immediately.
        Some(record) => unsafe { (*record).family_desc_index_plus_one() },
        None => 0,
    }
}

/// After a prototype transition from family layout `family` (or from an
/// evaluation copy of it) reached `id`: when `id` is an evaluation copy of
/// that layout, its record names the family ([`evaluation_family_desc_index_plus_one`]).
pub(crate) fn note_evaluation_layout(id: LayoutWord, family: LayoutWord) {
    if !shape_is_evaluation_layout_of(id, family) {
        return;
    }
    if let Some(record) = ShapeSlab::agent_record_for_word_present(id) {
        // SAFETY: a present record of this agent; one word, no allocation.
        unsafe {
            (*record).set_family_desc_index_plus_one(
                (*ShapeSlab::agent_record_for_word(family)).family_desc_index_plus_one(),
            );
        }
    }
}

/// The reserved declaration identity carries complete keys, rather than an
/// out-of-shape descriptor epoch. It admits the same positional reads as zero.
#[inline]
pub(crate) fn complete_layout_generation(generation: u64) -> bool {
    generation == 0 || generation >> 32 == 0x8000_0000
}

/// Hash-based mutation epochs must never enter the declaration namespace.
#[inline]
pub(crate) fn mutation_generation(hash: u64) -> u64 {
    let generation = hash | (1u64 << 63);
    if generation >> 32 == 0x8000_0000 {
        generation ^ (1u64 << 32)
    } else {
        generation
    }
}

/// A static declaration birth still has every key its declaration supplied.
/// A key deletion leaves that reserved birth id; an Any value write need not.
#[inline]
pub(crate) unsafe fn pristine_declaration_holder(obj: *const crate::object::ObjectHeader) -> bool {
    let id = object_shape_stamp(obj);
    is_static_layout_word(id.0)
        && (*ShapeSlab::agent_record_for_word(id)).semantic_generation
            == ((1u64 << 63) | u64::from((*obj).class_id))
}

#[cfg(test)]
mod readpath_decl_class_identity_tests {
    use super::*;

    #[test]
    fn declaration_parent_uses_the_origin_already_recorded_in_the_shape() {
        let _no_move = crate::gc::GcSuppressScope::new();
        let (cid, alias) = (190_727, 190_728);
        let parent = crate::object::js_object_alloc(0, 0);
        let other = crate::object::js_object_alloc(0, 0);
        crate::object::class_registry::class_decl_prototype_object_root_store(cid, parent);
        crate::object::class_registry::class_decl_prototype_object_root_store(alias, other);
        let holder = crate::object::js_object_alloc(0, 0);
        let pid = PROTO_ID_CLASS | u64::from(cid);
        // R6: the shape's kind must agree with the receiver's own record (a
        // bare `js_object_alloc` is not born marked ordinary), so take the
        // kind from the holder rather than assuming `Ordinary`.
        let kind = unsafe { crate::object::shapes::store_kind::receiver_ordinary_kind(holder) };
        let shape = shape_descriptor_ensure_with_generation(
            std::ptr::null(),
            0,
            0,
            0x8000_0000_0000_0000,
            kind,
            pid,
            ReceiverFacts::NONE,
        )
        .unwrap();
        let recorded = crate::value::js_nanbox_pointer(parent as i64).to_bits();
        unsafe {
            stamp_object_shape_id_with_carrier_note(holder, shape);
            assert_eq!(declaration_parent_identity(holder, recorded), Some(pid));
            crate::object::js_register_class_generic_origin(cid, alias);
            assert_eq!(declaration_parent_identity(holder, recorded), Some(pid));
        }
    }
}
