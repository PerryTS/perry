//! A named `delete o.k` of a plain object as a SHAPE STEP (DYNP2 step 6):
//! the receiver moves from its shape S to S' = S without key position `p`,
//! the values of slots `p + 1 ..` move down by one, and the result is an
//! ordinary hole-free record (positional, coloured, enumerable like any
//! add-minted one).
//!
//! The edge `S --(-p)--> S'` lives on S (`ShapeSteps::delete`), is
//! written by the first such delete (the mutation, never a read) and is
//! weak: a use checks that S' is present and mints it again if not. The edge
//! holds S''s layout word. A ShapeId is never reused, and a dense row freed
//! by a retired shape is reused only at the next generation of its word (on
//! 32-bit targets), which the checked read compares: a present word is the
//! record the edge named.
//!
//! Only named deletes take the step (the key is in the program text, so the
//! records minted are bounded by the shapes times the named keys deleted).
//! A computed-key delete keeps the last-key rollback and dictionary mode.
//!
//! Admission: the receiver is one `delete_last_key` admits (class-less,
//! ordinary, no meta record, so not a prototype, realm object, accessor or
//! element holder, and no spill buffer), with no overflow table; its shape
//! is an ordinary layout with every key a default data property (so the
//! delete always succeeds), no holes, no integrity level, no brands, at most
//! [`field_rep::REP_SLOTS`] keys, every key at its own inline slot, and no
//! learned lane deprecation. Slots past the keys are admitted while their
//! lanes are `Any`. Anything else takes the full path unchanged.
//!
//! S' keeps the inline slots of S: the object still has them, and the next key
//! goes into one of them. A layout with fewer slots belongs to narrower
//! objects, and a key added to it is placed for the object that added it.

use super::*;
use crate::object::shapes::LaneFacts;
use crate::object::shapes::LayoutFacts;

use crate::codegen_abi::LayoutWord;
use crate::object::field_rep;

/// The outcome of [`try_delete_named_step`].
pub(crate) enum NamedDelete {
    /// The key was deleted (`[[Delete]]` returned true).
    Done(i32),
    /// Not admitted; nothing changed and nothing was allocated.
    Declined,
    /// Not admitted after a mint that may have collected: the full path
    /// continues with these post-collection addresses.
    Moved(*mut crate::object::ObjectHeader, *const crate::StringHeader),
}

/// The key count of an admitted shape (module docs), else `None`.
#[inline]
fn step_key_count(r: &ShapeRecord) -> Option<u32> {
    let n = r.logical_key_count;
    let admitted = matches!(
        r.object_kind(),
        ShapeObjectKind::Ordinary | ShapeObjectKind::OrdinaryUnmarked
    ) && n != 0
        && n <= field_rep::REP_SLOTS
        && r.live_inline_slot_count >= n
        // A slot past the keys holds no value to move, so no lane either.
        && (n == field_rep::REP_SLOTS || r.rep >> (2 * n) == 0)
        && r.position_bound_raw() == n
        && r.summary() == 0
        && r.hole_count == 0
        && r.integrity_flags() == 0
        && r.brands().is_empty()
        && !field_rep::has_deprecated_lane(r.rep)
        && !r.deprecation_pending();
    admitted.then_some(n)
}

/// The position of `key` among the `n` keys of `r`, or `None` (also for a
/// key the shape does not list: the full path answers that).
#[inline]
unsafe fn step_key_position(
    record: ShapeRecordRef,
    r: &ShapeRecord,
    n: u32,
    key: *const crate::StringHeader,
) -> Option<u32> {
    let (slots, len) =
        crate::object::keys_array_dense_slots_resolved(r.keys as usize as *const ArrayHeader);
    if slots.is_null() || len < n as usize {
        return None;
    }
    let heap = crate::value::js_nanbox_string(key as i64).to_bits();
    let bytes =
        std::slice::from_raw_parts(crate::string::string_data(key), (*key).byte_len as usize);
    let sso = crate::JSValue::try_short_string(bytes).map_or(heap, |v| v.bits());
    if let Some(p) = (0..n as usize).position(|i| {
        let bits = (*slots.add(i)).to_bits();
        bits == heap || bits == sso
    }) {
        return Some(p as u32);
    }
    record.own_data_position_of_value(heap, bytes)?
}

/// Delete own key `key` of `obj` by the shape step (module docs).
///
/// # Safety
/// `obj` is a candidate object address (validated before any read); `key` is
/// a live string header.
pub(crate) unsafe fn try_delete_named_step(
    mut obj: *mut crate::object::ObjectHeader,
    key: *const crate::StringHeader,
) -> NamedDelete {
    let Some(record) = crate::object::delete_last_key::admitted_receiver(obj) else {
        return NamedDelete::Declined;
    };
    if crate::object::overflow::has_overflow(obj) || !shape_word_is_writable(obj) {
        return NamedDelete::Declined;
    }
    // FAM-SLOT: the step moves later slots down (or rolls the last key
    // back); an object that keeps fixed slots takes the hole instead.
    if crate::object::layout_desc::keeps_fixed_slots(record) {
        return NamedDelete::Declined;
    }
    let r = &*record.0.as_ptr();
    let Some(n) = step_key_count(r) else {
        return NamedDelete::Declined;
    };
    let Some(p) = step_key_position(record, r, n, key) else {
        return NamedDelete::Declined;
    };
    // A delete retires the read plans keyed by this receiver's keys.
    crate::object::prop_plan::prop_plan_epoch_bump_for_owner(obj as usize);
    // The last key: the recorded add parent, when there is one.
    if p + 1 == n && crate::object::delete_last_key::rollback(obj, p) {
        return NamedDelete::Done(1);
    }
    let from = r.layout_word;
    let stamp = object_shape_stamp(obj);
    let mut to = r.delete_target(p);
    if to == LayoutWord(0) || ShapeSlab::agent_record_for_word_present(to).is_none() {
        let (minted, moved, moved_key) = mint_delete_target(obj, key, from, p);
        obj = moved;
        if object_shape_stamp(obj) != stamp {
            return NamedDelete::Moved(obj, moved_key);
        }
        to = minted;
    }
    step_to(obj, p, n, to);
    NamedDelete::Done(1)
}

/// Move `obj` (shape S, `n` keys, key `p` deleted) to `to` = S'. A GC leaf:
/// no allocation, no user code, so no collection sees a half-moved object.
#[inline]
unsafe fn step_to(obj: *mut crate::object::ObjectHeader, p: u32, n: u32, to: LayoutWord) {
    crate::object::layout_desc::debug_assert_positional_delete(obj);
    let fields =
        (obj as *mut u8).add(std::mem::size_of::<crate::object::ObjectHeader>()) as *mut u64;
    let moved = (n - 1 - p) as usize;
    // GCCONC slice 3 (SATB): the deleted property's value leaves the object
    // (the run moves down over it); the moved values change slots: log the
    // deleted slot and the whole moved run.
    crate::gc::satb_log_range(fields.add(p as usize), (n - p) as usize);
    // GC_STORE_AUDIT(BARRIERED): the run moves values already held by this
    // object one slot down (no new referent); the remembered set and an
    // active mark are replayed for the moved run below.
    std::ptr::copy(fields.add(p as usize + 1), fields.add(p as usize), moved);
    // GC_STORE_AUDIT(POINTER_FREE): the vacated slot (past the keys of S')
    // takes the scalar `undefined`.
    *fields.add(n as usize - 1) = crate::value::TAG_UNDEFINED;
    stamp_object_shape_id_with_carrier_note(obj, to);
    if moved != 0 && crate::gc::newborn_parent_needs_barrier(obj as usize) {
        crate::gc::replay_old_parent_slot_range_barriers(
            obj as usize,
            fields.add(p as usize),
            moved,
        );
    }
    debug_assert_object_shape_parity(obj);
}

/// Mint S' = `from` without key position `p` and write the edge on `from`.
/// Cold: once per (S, p) while S' lives. Allocates (the canonical key list),
/// so `obj` and `key` are rooted and handed back at their new addresses.
#[cold]
#[inline(never)]
unsafe fn mint_delete_target(
    obj: *mut crate::object::ObjectHeader,
    key: *const crate::StringHeader,
    from: LayoutWord,
    p: u32,
) -> (
    LayoutWord,
    *mut crate::object::ObjectHeader,
    *const crate::StringHeader,
) {
    let d = shape_descriptor_for_word(from).expect("an admitted receiver's shape is present");
    let rep = field_rep::rep_remove_slot(d.rep, p);
    let infos: Vec<shapes_store::ConstFnSlotInfo> = d
        .constfn_infos()
        .iter()
        .filter(|info| info.slot != p)
        .map(|info| shapes_store::ConstFnSlotInfo {
            slot: if info.slot > p {
                info.slot - 1
            } else {
                info.slot
            },
            info: info.info,
        })
        .collect();
    let proof = crate::object::canonical_keys::SharedLayout::of_receiver(obj)
        .expect("an admitted receiver has no overflow table");
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_h = scope.root_raw_mut_ptr(obj);
    let key_h = scope.root_string_ptr(key);
    let keys = crate::object::canonical_keys::rebuild_removing(&proof, d.keys_view(), p);
    let (to, obj) = obj_h.across_mut::<crate::object::ObjectHeader, _>(|| {
        publish_shape_result(shape_descriptor_intern_with_special(
            keys.view(),
            LayoutFacts {
                logical_key_count: d.logical_key_count - 1,
                live_inline_slot_count: d.live_inline_slot_count,
                semantic_generation: d.semantic_generation,
                object_kind: d.object_kind,
                hole_count: 0,
                proto_id: d.proto_id,
            },
            LaneFacts {
                summary: 0,
                rep,
                infos: &infos,
                brands: &[],
            },
            None,
            0,
        ))
    });
    if let Some(record) = ShapeSlab::agent_record_for_word_present(from) {
        (*record).note_delete_target(p, d.logical_key_count, to);
    }
    let key = key_h.with_const_ptr::<crate::StringHeader, _>(|k| k);
    (to, obj, key)
}

#[cfg(test)]
#[path = "shapes_delete_step_tests.rs"]
mod tests;
