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
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;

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

/// Is `to` a shape an object born on the family layout `own` steps to while
/// it keeps every key of the family at its slot (the runtime fact check, F4)?
/// The walk follows every such step from `own`:
///
/// * the fill-last edges;
/// * from a sibling, the steps its record proves by itself
///   ([`keeps_the_list`]): the kind twin of an object whose index keys live in
///   its elements store, a lane change, and an appended key (a symbol, an
///   index key the layout holds). From the family's own word only the steps an
///   index key makes: any other key it does not list goes to the object's
///   overflow, so a record with the word's facts alone is another layout;
/// * the prototype mark, by the edge its record holds ([`note_mark_step`]).
///
/// The edges are weak and a full trace retires a shape no object is on, so
/// check mode keeps both ends of each edge ([`keep_for_check`]); without that
/// a walk to a live object could end at a retired sibling.
pub(crate) fn family_steps_reach(own: LayoutWord, to: LayoutWord) -> bool {
    let Some(family) = ShapeSlab::agent_record_for_word_present(own) else {
        return false;
    };
    // The records a step can name: they list the family's optional keys and
    // are no family's own layout.
    let mut open: Vec<(LayoutWord, *mut ShapeRecord)> = Vec::new();
    crate::state::state()
        .shapes
        .slab()
        .for_each_handle(|word, record| {
            // SAFETY: live slab records, read under agent ownership; records
            // never move.
            let (r, f) = unsafe { (&*record, &*family) };
            if word != own
                && r.family_desc_index_plus_one() == 0
                && r.proto_id == f.proto_id
                && r.logical_key_count >= f.logical_key_count
                && crate::object::key_view::summary_may_have_holes(r.summary())
            {
                open.push((word, record));
            }
        });
    let mut reached = vec![(own, family)];
    let mut next = 0;
    while let Some(&(word, record)) = reached.get(next) {
        next += 1;
        if word == to {
            return own != to;
        }
        // SAFETY: as above.
        let r = unsafe { &*record };
        open.retain(|&(x_word, x)| {
            let x_ref = unsafe { &*x };
            let step = (0..r.logical_key_count).any(|p| r.fill_last_target(p) == x_word)
                || x_ref.rollback_parent() == word && unsafe { keeps_the_list(r, x_ref) }
                || r.semantic_generation == x_ref.semantic_generation
                    && (word != own || has_index_keys(x_ref))
                    && unsafe { keeps_the_list(r, x_ref) };
            if step {
                reached.push((x_word, x));
            }
            !step
        });
    }
    false
}

/// Is `record` a shape of an object with an index key, in its elements store
/// (the kind) or in its layout (the key list)?
fn has_index_keys(record: &ShapeRecord) -> bool {
    record.kind_is(ShapeObjectKind::OrdinaryIndexed)
        || record.enum_bits() & crate::object::key_attrs::ENUM_INDEX_KEY != 0
}

/// Does `to` hold `from`'s whole key list, each key at its position, slot and
/// attributes, followed only by keys at their own positions' slots (none of
/// them optional), with the prototype, brands and (absent) integrity level of
/// `from`? Then every key of `from` is at the same slot on `to`.
///
/// # Safety
/// Both are live slab records of this agent.
unsafe fn keeps_the_list(from: &ShapeRecord, to: &ShapeRecord) -> bool {
    use crate::object::key_attrs::{ENTRY_OPTIONAL, key_storage_slot, keys_entry};
    if !from.object_kind().is_ordinary_family()
        || !to.object_kind().is_ordinary_family()
        || from.proto_id != to.proto_id
        || from.integrity_flags() != 0
        || to.integrity_flags() != 0
        || !shapes_store::brand_lists_equal(from.brands(), to.brands())
        || to.logical_key_count < from.logical_key_count
    {
        return false;
    }
    let (a, b) = (
        from.keys as usize as *const ArrayHeader,
        to.keys as usize as *const ArrayHeader,
    );
    if a.is_null() || b.is_null() {
        return false;
    }
    let view = |keys: *const ArrayHeader, count: u32| {
        crate::object::ObjectKeys::new(keys.cast_mut(), count)
    };
    let (from_keys, to_keys) = (
        view(a, from.logical_key_count),
        view(b, to.logical_key_count),
    );
    (0..to.logical_key_count).all(|p| {
        if p < from.logical_key_count {
            from_keys.get(p).bits() == to_keys.get(p).bits()
                && key_storage_slot(a, p) == key_storage_slot(b, p)
                && keys_entry(a, p) == keys_entry(b, p)
        } else {
            key_storage_slot(b, p) == p && keys_entry(b, p) & ENTRY_OPTIONAL == 0
        }
    })
}

/// Check mode: keep the record of `word` for the life of the agent, so the
/// edge that names it (or leaves from it) outlives the objects on it. Nothing
/// outside check mode.
fn keep_for_check(word: LayoutWord) {
    if crate::layout_slot::verifying() {
        // SAFETY: sets a liveness bit of a present record.
        unsafe { note_external_carrier_of_word(word.0) };
    }
}

/// Check mode: an object on `from` with optional keys was marked as a
/// prototype and moved to `to`, the same list at a generation of its own. The
/// edge lives on `to`; the last-key rollback, the other reader of that word,
/// refuses a parent of the same key count.
#[cold]
pub(crate) fn note_mark_step(from: LayoutWord, to: LayoutWord) {
    // An object with an overflow stamps as its shadowed word.
    let layout = |w: LayoutWord| LayoutWord(crate::object::layout_desc::layout_id_of_word(w.0));
    let (from, to) = (layout(from), layout(to));
    if from == to {
        return;
    }
    let (Some(f), Some(t)) = (
        ShapeSlab::agent_record_for_word_present(from),
        ShapeSlab::agent_record_for_word_present(to),
    ) else {
        return;
    };
    // SAFETY: present slab records.
    unsafe {
        if crate::object::key_view::summary_may_have_holes((*f).summary()) {
            (*t).note_rollback_parent(from);
            keep_for_check(from);
            keep_for_check(to);
        }
    }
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
            LayoutFacts {
                logical_key_count: d.logical_key_count,
                live_inline_slot_count: d.live_inline_slot_count,
                semantic_generation: d.semantic_generation,
                object_kind: d.object_kind,
                hole_count: d.hole_count,
                proto_id: d.proto_id,
            },
            LaneFacts {
                summary: obj_h.with_const_ptr(|o| receiver_extra_summary(o))
                    | crate::object::key_attrs::keys_summary_checked(
                        keys.view().arr(),
                        d.logical_key_count,
                    ),
                rep: d.rep,
                infos: &infos,
                brands: &brands,
            },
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
        keep_for_check(from);
        keep_for_check(to);
    }
    (to, obj, value_h.get_nanbox_u64())
}
