//! An out-of-order fill of an optional key as a SHAPE STEP (object model
//! §3.2, key order): the receiver moves from its shape S to S' = S's key list
//! with the filled key's position `p` moved LAST, every key keeping its own
//! storage slot and attribute entry, and the value goes into the key's slot.
//!
//! A layout with optional keys (a runtime layout's optional members, a
//! family's late keys) lists them where node's constructor would create
//! them; a fill whose later keys are all holes is in order and fills the slot
//! in place (`key_view::fill_hole`, `layout_desc::fill_in_order`). With a
//! later key present, a store or definition matching the key's entry enumerates
//! it last. S' says exactly that, so no ordered overflow is needed and later
//! reads and writes keep the slot. Nothing moves: S and S' differ only in the
//! order of one list; slots, lanes, inline width, kind, prototype, brands and
//! body facts are S's. S' names no family descriptor (its positions are not
//! the descriptor's), so it is a plain hole-capable ordinary shape; the moved
//! key keeps its optional entry, so a later delete leaves a hole as before.
//!
//! The edge `S --(fill-last p)--> S'` lives on S (`ShapeSteps::fill_last`),
//! is written by the first such fill (the mutation, never a read) and is
//! weak: a use checks that S' is present and mints it again if not. The edge
//! holds S''s layout word. A ShapeId is never reused, and a dense row freed
//! by a retired shape is reused only at the next generation of its word (on
//! 32-bit targets), which the checked read compares: a present word is the
//! record the edge named. Only orders a program uses are minted: one per
//! (S, p).
//!
//! A TRAILING list (`shapes_store::EF_TRAIL`, R-HOLES-TRAIL) keeps its
//! present optional keys a prefix of its optional positions, so its fills are
//! out of order only past the hole at `p - 1`. That hole moves last instead
//! (the same `S --(fill-last p - 1)--> S'` edge) and the key fills its own
//! slot: S' lists the present keys in S's order, then `p`, then the holes.
//! S' keeps every slot, so it is slot-permuted and never trailing. No edge
//! ever names a trailing record (a cycle of moves can rebuild a family list
//! itself): such a mint takes the overflow.
//!
//! Admission: a shaped ordinary-layout receiver on its unshadowed word, no
//! overflow table, no integrity level, not a marked prototype (its writes
//! report through the overflow's shadow bit), no pending lane deprecation,
//! the key's slot inline and position `p` an optional key at that slot.
//! Anything else takes the overflow unchanged.

use super::*;

use crate::codegen_abi::LayoutWord;

/// Fill optional key position `pos` of `obj` (its storage slot `slot`, which
/// holds the hole) with `value` as the key added LAST: step to S's
/// fill-last sibling and store into the slot. `Err` changed nothing and
/// hands back the object and value at their current addresses (a mint may
/// have collected); the caller then takes the overflow.
///
/// # Safety
/// `obj` is a live ordinary object whose own list holds an optional key at
/// position `pos` with storage slot `slot` holding the hole; the caller has
/// settled the semantics of the add (including the attribute entry and, for
/// `[[Set]]`, inherited setters or read-only data) and roots other live operands across the call.
pub(crate) unsafe fn fill_last(
    obj: *mut crate::object::ObjectHeader,
    pos: u32,
    slot: u32,
    value: u64,
) -> Result<(), (*mut crate::object::ObjectHeader, u64)> {
    // The position that moves last: `pos`, or on a trailing list the hole
    // before it (EF_SLOTS: its slot is its position).
    let moved = match object_shape_record(obj) {
        Some(r)
            if r.enum_facts() & super::shapes_store::EF_TRAIL != 0
                && pos != 0
                && slot < crate::object::object_inline_capacity(obj)
                && *(obj as *const u8)
                    .add(std::mem::size_of::<crate::object::ObjectHeader>())
                    .cast::<u64>()
                    .add(pos as usize - 1)
                    == crate::value::TAG_HOLE =>
        {
            pos - 1
        }
        _ => pos,
    };
    let moved_slot = if moved == pos { slot } else { moved };
    let Some(from) = admitted(obj, moved, moved_slot) else {
        return Err((obj, value));
    };
    let Some(record) = ShapeSlab::agent_record_for_word_present(from) else {
        return Err((obj, value));
    };
    let (mut obj, mut value) = (obj, value);
    let mut to = (*record).fill_last_target(moved);
    if to == LayoutWord(0) || ShapeSlab::agent_record_for_word_present(to).is_none() {
        let (minted, moved_obj, moved_value) = mint_fill_last_target(obj, value, from, moved);
        obj = moved_obj;
        value = moved_value;
        if object_shape_stamp(obj) != from || minted == LayoutWord(0) {
            return Err((obj, value));
        }
        to = minted;
    }
    // A GC leaf from here: the stamp first, so the slot store's lane check
    // reads S' (whose lanes are S's).
    stamp_object_shape_id_with_carrier_note(obj, to);
    crate::object::store_object_field_slot(obj, slot as usize, value);
    debug_assert_object_shape_parity(obj);
    Ok(())
}

/// Is `to` reached from `from` by fill-last steps (`from`'s edges, then the
/// edges of each shape they name)? Only orders a program used have edges, so
/// the walk visits the shapes its objects stepped through.
pub(crate) fn fill_last_reaches(from: LayoutWord, to: LayoutWord) -> bool {
    let mut seen = vec![from];
    let mut next = 0;
    while let Some(&word) = seen.get(next) {
        next += 1;
        let Some(record) = ShapeSlab::agent_record_for_word_present(word) else {
            continue;
        };
        // SAFETY: a present slab record; records never move.
        let count = unsafe { (*record).logical_key_count };
        for p in 0..count {
            let step = unsafe { (*record).fill_last_target(p) };
            if step == to {
                return true;
            }
            if step != LayoutWord(0) && !seen.contains(&step) {
                seen.push(step);
            }
        }
    }
    false
}

/// The receiver's shape when the step admits it (module docs), else `None`.
#[inline]
unsafe fn admitted(
    obj: *mut crate::object::ObjectHeader,
    pos: u32,
    slot: u32,
) -> Option<LayoutWord> {
    if !shape_word_is_writable(obj) || crate::object::overflow::has_overflow(obj) {
        return None;
    }
    let word = (*obj).parent_class_id;
    if !is_layout_word(word) || object_shape_stamp(obj).0 != word {
        return None;
    }
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*gc)._reserved
        & (crate::gc::OBJ_FLAG_FROZEN
            | crate::gc::OBJ_FLAG_SEALED
            | crate::gc::OBJ_FLAG_NO_EXTEND
            | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES)
        != 0
        || slot >= crate::object::object_inline_capacity(obj)
        || (crate::object::proto_validity::any_prototype_marked()
            && crate::object::proto_validity::object_is_marked_prototype(obj as usize))
    {
        return None;
    }
    let record = object_shape_record(obj)?;
    let r = &*record.0.as_ptr();
    let keys = r.keys as usize as *const ArrayHeader;
    let admitted = pos < r.logical_key_count
        && !keys.is_null()
        && r.object_kind().is_ordinary_layout()
        && r.integrity_flags() == 0
        && !r.deprecation_pending()
        && crate::object::key_attrs::key_storage_slot(keys, pos) == slot
        && crate::object::key_attrs::keys_entry(keys, pos)
            & crate::object::key_attrs::ENTRY_OPTIONAL
            != 0;
    admitted.then_some(LayoutWord(word))
}

/// Mint S' = `from`'s list with key position `p` moved last and write the
/// edge on `from`; `LayoutWord(0)` (no edge) when S' is a trailing record.
/// Cold: once per (S, p) while S' lives. Allocates (the
/// canonical key list), so `obj` and `value` are rooted and handed back at
/// their new addresses.
#[cold]
#[inline(never)]
unsafe fn mint_fill_last_target(
    obj: *mut crate::object::ObjectHeader,
    value: u64,
    from: LayoutWord,
    p: u32,
) -> (LayoutWord, *mut crate::object::ObjectHeader, u64) {
    let d = shape_descriptor_for_word(from).expect("an admitted receiver's shape is present");
    let infos = d.constfn_infos().to_vec();
    let brands = d.brands().to_vec();
    let proof = crate::object::canonical_keys::SharedLayout::of_receiver(obj)
        .expect("an admitted receiver has no overflow table");
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_mut_ptr(obj);
    let value_h = scope.root_nanbox_u64(value);
    let keys = crate::object::canonical_keys::rebuild_moving_last(&proof, d.keys_view(), p);
    let (to, obj) = obj_h.across_mut::<crate::object::ObjectHeader, _>(|| {
        publish_shape_result(shape_descriptor_intern_with_special(
            keys.view(),
            d.logical_key_count,
            d.live_inline_slot_count,
            d.semantic_generation,
            d.object_kind,
            d.hole_count,
            d.proto_id,
            obj_h.with_const_ptr(|o| receiver_extra_summary(o))
                | crate::object::key_attrs::keys_summary_checked(
                    keys.view().arr(),
                    d.logical_key_count,
                ),
            d.rep,
            &infos,
            &brands,
            None,
            0,
        ))
    });
    let to = match ShapeSlab::agent_record_for_word_present(to) {
        Some(target) if (*target).enum_facts() & super::shapes_store::EF_TRAIL != 0 => {
            LayoutWord(0)
        }
        _ => to,
    };
    if to != LayoutWord(0)
        && let Some(record) = ShapeSlab::agent_record_for_word_present(from)
    {
        (*record).note_fill_last_target(p, d.logical_key_count, to);
    }
    (to, obj, value_h.get_nanbox_u64())
}
