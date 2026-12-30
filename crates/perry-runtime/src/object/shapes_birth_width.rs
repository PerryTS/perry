//! #10905: in-object slack tracking, owned by the BIRTH shape.
//!
//! An object born with no keys (`Object.create(P)`) used to get the
//! allocator's two-slot floor whatever its program went on to store, so its
//! third own key and every later one lived in overflow storage for the
//! object's whole life (overflow is permanent: nothing moves a spilled value
//! back inline). A spilled store measured ~220 instructions over an inline
//! one and a spilled read ~100.
//!
//! The fix is V8's in-object slack tracking, expressed as a fact of the
//! shape. `Object.create(P)` is born on the keyless shape `(P, [])` — the
//! BIRTH shape of every object created from P, one per prototype because the
//! prototype is part of shape identity (#11342). That record, and nothing
//! else, carries two numbers in bits its word already reserved:
//!
//! * the WIDTH its descendants grow to: the largest key count of any shape
//!   minted with prototype P (every shape of the transition tree below the
//!   birth shape is minted exactly once, so this is the tree's maximum, which
//!   is what V8 computes when tracking completes), raised further by any
//!   descendant that spills past its inline slots;
//! * a count of the births served while tracking.
//!
//! The first [`TRACKING_BIRTHS`] births are allocated [`TRACKING_WIDTH`] slots
//! wide (or wider, if the width learned so far is larger), so the objects a
//! program creates first — often the only ones — keep their fields inline.
//! Every later birth is allocated at exactly the learned width, and at the
//! allocator's floor when nothing grew. The width is capacity only: the keys
//! stay authoritative, and a birth at width `w` is stamped with the shape
//! `(P, [], live w)`, the same "(keys, width) birth ShapeId" a class born
//! wide gets (`js_object_layout_for_class_keys_live`, #11360).
//!
//! Objects already allocated keep working: a key past their inline slots
//! spills exactly as before, and that spill is what teaches the record.
//! Nothing here is consulted by a read or a write; only the allocation of a
//! keyless birth asks, and only the mint and spill paths teach.
//!
//! Polymorphic growth takes the MAXIMUM: descendants of one birth shape that
//! grow to different widths are all born at the widest, capped at
//! [`LEARNED_WIDTH_MAX`] slots. That is the memory cost, and it is bounded:
//! an object smaller than the maximum carries at most the difference in
//! unused inline slots, against the 16-slot overflow array (plus header) the
//! narrow birth allocates on its first spill.
//!
//! Lifetime: the facts live exactly as long as the record. The record is
//! kept through a full collection when a birth asked it during the epoch
//! before ([`RECORD_FLAG_BIRTH_OWNER`], cleared by the epoch rotation), and
//! pruned like any uncarried shape otherwise — a prototype nobody creates
//! from any more forgets its width and relearns it on its next births.

use super::shapes_store::{self, RECORD_FLAG_BIRTH_OWNER, RECORD_FLAG_FACTS_INDEXED, ShapeRecord};
use super::{PROTO_ID_CLASS, PROTO_ID_DEFAULT, ShapeObjectKind, ShapeTableInner};
use crate::object::shapes::LayoutFacts;

use crate::codegen_abi::LayoutWord;
/// How many births of a keyless birth shape are served while tracking.
pub(crate) const TRACKING_BIRTHS: u32 = 8;
/// The width a birth is served while tracking (unless more was learned).
pub(crate) const TRACKING_WIDTH: u32 = 8;
/// The largest learned width a birth is ever served. Also bounds the byte
/// the width is stored in.
pub(crate) const LEARNED_WIDTH_MAX: u32 = 64;

/// Is `proto_id` a recorded prototype OBJECT's serial — the identity
/// `Object.create(P)` gives its result, and the only band whose keyless
/// birth shape is ever consulted? Excludes the default `Object.prototype`
/// (0: literals), a null prototype, and the class/mixed/unique bands.
#[inline]
pub(super) fn is_prototype_serial(proto_id: u64) -> bool {
    proto_id != PROTO_ID_DEFAULT && proto_id < PROTO_ID_CLASS
}

/// The keyless birth record of `proto_id`, if one is present. Probe only:
/// never mints.
fn find_birth_record(
    inner: &ShapeTableInner,
    slab: &shapes_store::ShapeSlab,
    proto_id: u64,
) -> Option<(LayoutWord, *mut ShapeRecord)> {
    let facts = shapes_store::facts_key_proto(
        shapes_store::list_identity(crate::object::canonical_keys::ROOT_NODE, 0),
        LayoutFacts {
            logical_key_count: 0,
            live_inline_slot_count: 0,
            semantic_generation: 0,
            object_kind: ShapeObjectKind::Ordinary,
            hole_count: 0,
            proto_id,
        },
        0,
        0,
    );
    let ids = inner.by_facts.get(&facts)?;
    for &id in ids.as_slice() {
        let Some(record) = slab.handle_record_ptr(id) else {
            continue;
        };
        // SAFETY: a live slab record, read immediately on this agent.
        let r = unsafe { &*record };
        if r.has(RECORD_FLAG_FACTS_INDEXED)
            && r.facts_match_proto(
                0,
                LayoutFacts {
                    logical_key_count: 0,
                    live_inline_slot_count: 0,
                    semantic_generation: 0,
                    object_kind: ShapeObjectKind::Ordinary,
                    hole_count: 0,
                    proto_id,
                },
                0,
                0,
            )
        {
            return Some((id, record));
        }
    }
    None
}

/// Teach the keyless birth record of `proto_id` that a descendant reached
/// `width` inline slots. A no-op when no such record is present.
pub(super) fn note_descendant_width(
    inner: &ShapeTableInner,
    slab: &shapes_store::ShapeSlab,
    proto_id: u64,
    width: u32,
) {
    if width <= crate::object::INLINE_SLOT_FLOOR as u32 || !is_prototype_serial(proto_id) {
        return;
    }
    if let Some((_, record)) = find_birth_record(inner, slab, proto_id) {
        // SAFETY: a live slab record; single-threaded agent.
        unsafe { (*record).note_descendant_width(width.min(LEARNED_WIDTH_MAX)) };
    }
}

/// Scalar facts resolved for one keyless birth. The shape proves the zero
/// logical live bound; the width is the allocation this birth was served.
/// These may differ while tracking or after descendants grow past the floor.
pub(crate) struct KeylessBirth {
    shape: LayoutWord,
    width: u32,
    proto_id: u64,
}

impl KeylessBirth {
    /// Prototype kinds without a tracked ordinary birth resolve their shape
    /// through the same final-birth interner, without a prior shape proof.
    pub(crate) fn untracked() -> Self {
        Self {
            shape: LayoutWord(0),
            width: 0,
            proto_id: 0,
        }
    }

    pub(crate) fn width(&self) -> u32 {
        self.width
    }
}

/// Resolve the zero-live keyless birth shape of `proto_id` and choose this
/// birth's allocation width (0 means the allocator's floor). Mints the shape
/// if absent (its first birth, or its first after a prune), counts this birth
/// against the tracking window, and keeps the record through the next full
/// collection.
///
/// `prototype_shape` is the header word of the live, rooted prototype object
/// (both callers read it from the rooted prototype): the prototype carries
/// that row, so its record is read without the held-word check.
pub(crate) fn keyless_birth_width(proto_id: u64, prototype_shape: LayoutWord) -> KeylessBirth {
    if !is_prototype_serial(proto_id) {
        return KeylessBirth::untracked();
    }
    // A prototype shape names its receivers' keyless birth record. This is
    // a weak scalar relationship, not a carrier: pruning still retires the
    // birth record. Resolution validates the complete immutable facts;
    // reuse checks presence and the actual prototype serial.
    let prior = shapes_store::ShapeSlab::agent_record_for_receiver_present(prototype_shape.0)
        .map_or(LayoutWord(0), |record| unsafe {
            (*record).created_birth_shape()
        });
    let resolved = linked_birth_record(prior, proto_id);
    let Some((id, record)) = resolved.or_else(|| resolve_birth_record(proto_id)) else {
        return KeylessBirth::untracked();
    };
    // SAFETY: a live slab record validated for this use, or just resolved
    // through the sole interner. No allocating call follows before the read.
    let r = unsafe { &mut *record };
    r.set(RECORD_FLAG_BIRTH_OWNER, true);
    let learned = r.descendant_width();
    let births = r.tracked_births();
    let width = if births < TRACKING_BIRTHS {
        r.set_tracked_births(births + 1);
        learned.max(TRACKING_WIDTH)
    } else {
        learned
    };
    let width = if width <= crate::object::INLINE_SLOT_FLOOR as u32 {
        0
    } else {
        width.min(LEARNED_WIDTH_MAX)
    };
    if prior != id {
        // Resolve the producer record again after minting. The link stores
        // only a ShapeId; its extension allocation is Rust-owned metadata,
        // with no nursery allocation or collection point.
        if let Some(prototype) =
            shapes_store::ShapeSlab::agent_record_for_receiver_present(prototype_shape.0)
        {
            unsafe { (*prototype).note_created_birth_shape(id) };
        }
    }
    KeylessBirth {
        shape: id,
        width,
        proto_id,
    }
}

/// The existing relationship was published only after the complete floor
/// birth proof resolved. A ShapeId is never reused, the checked read compares
/// a reused row's generation, and those zero-key facts are immutable. A
/// shared producer layout can name another prototype's relationship, so every
/// reuse still checks the actual serial and presence.
#[inline]
fn linked_birth_record(id: LayoutWord, proto_id: u64) -> Option<(LayoutWord, *mut ShapeRecord)> {
    if id == LayoutWord(0) {
        return None;
    }
    let record = shapes_store::ShapeSlab::agent_record_for_word_present(id)?;
    // SAFETY: this agent's present, previously validated floor record.
    let r = unsafe { &*record };
    (r.has(RECORD_FLAG_FACTS_INDEXED) && r.proto_id == proto_id).then_some((id, record))
}

#[cfg(test)]
thread_local! {
    // Test-only observation; it cannot steer a production birth or retain data.
    static COMPLETE_BIRTH_PROOFS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Validate the prototype shape's weak birth relationship now. Width and
/// tracking state remain solely on the referenced live birth record.
#[cold]
#[inline(never)]
fn birth_record_for_prototype(
    id: LayoutWord,
    proto_id: u64,
) -> Option<(LayoutWord, *mut ShapeRecord)> {
    #[cfg(test)]
    COMPLETE_BIRTH_PROOFS.with(|n| n.set(n.get() + 1));
    if id == LayoutWord(0) {
        return None;
    }
    let record = shapes_store::ShapeSlab::agent_record_for_word_present(id)?;
    // SAFETY: this agent's present record, consumed without a safepoint.
    let r = unsafe { &*record };
    (r.has(RECORD_FLAG_FACTS_INDEXED)
        && r.facts_match_proto(
            0,
            LayoutFacts {
                logical_key_count: 0,
                live_inline_slot_count: 0,
                semantic_generation: 0,
                object_kind: ShapeObjectKind::Ordinary,
                hole_count: 0,
                proto_id,
            },
            0,
            0,
        ))
    .then_some((id, record))
}

/// An absent or retired birth relationship resolves through the existing
/// exact index/interner. No second index or allocation path is introduced.
#[cold]
#[inline(never)]
fn resolve_birth_record(proto_id: u64) -> Option<(LayoutWord, *mut ShapeRecord)> {
    let table = &crate::state::state().shapes;
    let resolved = {
        let inner = table.inner.borrow();
        find_birth_record(&inner, table.slab(), proto_id)
    };
    let resolved = resolved.or_else(|| {
        let id = super::publish_shape_result(super::shape_descriptor_ensure_with_generation(
            std::ptr::null(),
            0,
            0,
            0,
            ShapeObjectKind::Ordinary,
            proto_id,
            super::ReceiverFacts::NONE,
        ));
        Some((id, table.slab().handle_record_ptr(id)?))
    })?;
    // Publish the relationship only after its complete immutable proof has
    // resolved. Subsequent uses read the live learner through that proof.
    birth_record_for_prototype(resolved.0, proto_id)
}

/// Resolve an ordinary keyless birth on its final prototype, including the
/// slack slots this birth was served. The identity word is an edge of its
/// carriers, not a permanent root; the caller roots the prototype until the
/// newborn carries this shape.
pub(crate) fn created_birth_shape(
    proto_id: u64,
    proto_bits: u64,
    birth: &KeylessBirth,
    recorded: LayoutWord,
) -> u32 {
    // An identity names one prototype for its lifetime. GC rewrites its word;
    // another birth need not write it or append another young-log entry.
    if super::shapes_prototype::identity_prototype_word(proto_id) != proto_bits {
        super::shapes_prototype::write_identity_word(proto_id, proto_bits);
    }
    // A floor birth already resolved these exact facts while selecting its
    // allocation width. Tracking/wider births require a different live bound.
    // The proof was resolved from the complete immutable facts above. A
    // ShapeId is never reused and the checked read compares a reused row's
    // generation: only its presence and the requested prototype identity
    // need checking here, rather than comparing that tuple again.
    // A full collection can retire an uncarried shape between uses.
    if birth.width == 0
        && birth.proto_id == proto_id
        && shapes_store::ShapeSlab::agent_record_for_word_present(birth.shape).is_some()
    {
        return birth.shape.0;
    }
    // An ordinary function already recorded its final-width birth shape.
    // Consume that proof here, before allocation, instead of validating it
    // again in a second replay allocator. Width still comes from the live
    // learner, and the actual serial remains part of this complete check.
    if recorded != LayoutWord(0)
        && super::shape_is_keyless_birth_of(
            recorded,
            proto_id,
            birth.width,
            ShapeObjectKind::Ordinary,
        )
    {
        return recorded.0;
    }
    super::publish_shape_result(super::shape_descriptor_ensure_with_generation(
        std::ptr::null(),
        0,
        birth.width,
        0,
        ShapeObjectKind::Ordinary,
        proto_id,
        super::ReceiverFacts::NONE,
    ))
    .0
}

/// A spill at `width` slots on `obj` teaches its keyless birth record, so a
/// lineage whose shapes were all minted before the record existed (a prune
/// in between) still learns from the objects that outgrow it.
///
/// Out of line and cold: its caller is the spill store, whose in-capacity
/// fast path must not pay for it.
///
/// # Safety
/// `obj` is a live shaped `ObjectHeader`.
#[cold]
#[inline(never)]
pub(crate) unsafe fn note_spill_width(obj: *const crate::object::ObjectHeader, width: u32) {
    if width <= crate::object::INLINE_SLOT_FLOOR as u32 {
        return;
    }
    let table = &crate::state::state().shapes;
    let slab = table.slab();
    let Some(record) = slab.handle_record_ptr(super::object_shape_stamp(obj)) else {
        return;
    };
    let r = &*record;
    if !r.object_kind().is_ordinary_layout()
        || r.semantic_generation != 0
        || !is_prototype_serial(r.proto_id)
    {
        return;
    }
    let proto_id = r.proto_id;
    let Ok(inner) = table.inner.try_borrow() else {
        return;
    };
    note_descendant_width(&inner, slab, proto_id, width);
}

#[cfg(test)]
#[path = "shapes_birth_width_tests.rs"]
mod tests;
