//! Repsel #7480: the per-array **homogeneous element-shape invariant** —
//! "every element of this array is an object of class `C`".
//!
//! ## Why this layer exists
//!
//! `keep[j].v` measures 6.2× vs node on the pure shape (#7480). The cost is
//! two *stacked* inline guard diamonds per access: the element-read tier
//! proves `keep[j]` is an in-bounds slot of a real array, then the field-read
//! precheck re-proves that the value it produced is an object of the right
//! shape. Both candidate fixes — extending the #5093 versioned-loop clone
//! (hoist ONE whole-array guard into the preheader) and full element
//! `Ptr<Shape>` representation — need the *same* missing fact: an O(1),
//! array-level answer to "are all the elements the same shape?". The only
//! array-level invariants that existed before this module were the numeric
//! ones (`GC_ARRAY_RAW_F64_LAYOUT` / `_HOLES`).
//!
//! **This module is the invariant only.** Nothing consumes it yet, by
//! design: #6377's lesson is that every added proof un-gates latent fast
//! paths its own microbench never exercises, so the proof lands and is
//! tested on its own before a consumer reads it. No emitted code changes.
//!
//! ## Storage — deliberately the same shape as Phase 4a's dense bit
//!
//! 4a's `GC_ARRAY_RAW_F64_LAYOUT` is a bit in `GcHeader._reserved` plus a
//! rebuild-on-demand scan, and it works because the collector copies the
//! whole `_reserved` word when it moves an object — the invariant survives a
//! copying minor with no side-table walk and no per-move bookkeeping. This
//! module mirrors that, point for point:
//!
//! | | 4a (`RAW_F64_LAYOUT`) | here (`ELEMENT_SHAPE`) |
//! |---|---|---|
//! | fast proof | `_reserved` bit 7 | `_reserved` bit 11 |
//! | rides a move | yes (`_reserved` is copied) | yes (same word) |
//! | self-heals by rescan | `ensure_array_numeric_raw_f64` | [`ensure_element_shape`] |
//! | move fixup | none — the bit IS the record | [`transfer_element_shape`] |
//! | clear funnel | `clear_array_numeric_layout` | [`clear_element_shape`] |
//!
//! The one thing 4a does not need is a *payload*: "raw f64" is the whole
//! fact, so the bit is the whole record. A shape id does not fit in a bit,
//! so it lives in `ELEMENT_SHAPES`, keyed by the array's user address and
//! moved by [`transfer_element_shape`] from inside `layout_transfer` —
//! exactly how `TYPED_LAYOUTS` is moved. **The bit stays the authority.** A
//! fresh allocation's `_reserved` is zero, so a stale record left at a
//! recycled address is unreachable, and a missing record fails closed.
//!
//! The two are mutually exclusive by construction: an element-shape array's
//! slots are NaN-boxed pointers, which no raw-f64 layout admits, so
//! `set_array_numeric_layout` clears this bit and vice versa.
//!
//! ## The record holds no heap pointer
//!
//! [`ElementShapeRecord`] is four plain integers. It is **not** a cache of a
//! raw heap pointer, so it is deliberately NOT registered with
//! `gc_register_mutable_root_scanner` — there is nothing in it for the
//! collector to mark or rewrite. The `class_id` is a registry index; the key
//! is only ever compared, never dereferenced. Dead keys are dropped by
//! [`prune_dead_element_shape_owners`] on the same collection hook that
//! prunes the other address-keyed records — a footprint concern only, since the bit on a
//! recycled allocation's fresh `_reserved` is zero.
//!
//! ## Two counters, two different questions
//!
//! * [`element_shape_epoch`] — monotone, bumped on **every** clear or
//!   invalidation, of any array. This is the word a consumer's hoisted guard
//!   re-reads: "has anything that could retire any element-shape proof
//!   happened since the preheader?" One relaxed load, one compare, no
//!   side-table probe, no rescan. Deliberately coarse — an unrelated array's
//!   clear deopts a running loop, which errs in the safe direction.
//! * `CLASS_SHAPE_GENERATION` — bumped only when a live instance's
//!   `[[Prototype]]` is replaced. A record installed under an older
//!   generation is retired lazily on its next query, so one relink retires
//!   every outstanding record at O(1) without enumerating arrays. A write to
//!   a prototype object retires nothing: a proof is about the elements' own
//!   fields, which no prototype member can shadow.
//!
//! A third counter, `ELEMENT_SHAPE_PROOF_SEQ`, is not an invalidation signal
//! but an identity source: every *established* proof takes the next value and
//! carries it unchanged while it is kept or extended. Because identities are
//! never reused and are never read back from the table, a record that
//! outlives its array — left by a fail-closed transfer, or by a death whose
//! prune has not run yet — cannot donate its identity to whatever is
//! established at that recycled address next.
//!
//! Both follow the crate's convention for invalidation counters (`AtomicU64`
//! starting at 1, such as `PROP_PLAN_EPOCH`), not a per-thread
//! `Cell`: the class registry a generation bump answers to is process-wide.
//!
//! ## Verified length: the structural half of the invalidation matrix
//!
//! The record pins the `length` it was verified against, and a query
//! requires the array's current `length` to still match. Every operation
//! that changes `length` outside the store funnels — `pop`, `shift`,
//! `splice`, `length = n`, sparse extend, codegen's inline append — is
//! therefore invalidated *automatically* on the next query, with no call
//! site of its own. That is what keeps the invalidation matrix small enough
//! to enumerate.

use super::header::{array_elements_ptr, array_gc_header, clean_arr_ptr, clean_arr_ptr_mut};
use super::ArrayHeader;
use crate::codegen_abi::LayoutWord;
use crate::gc::GC_ARRAY_ELEMENT_SHAPE;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};

/// Same ceiling the raw-f64 rebuild walk uses — an array claiming a length
/// past this is corrupt or pathological and gets no proof.
const MAX_VERIFIED_LEN: usize = 16_000_000;

/// The side-table half of the invariant. Four integers; **no heap pointer**
/// (see the module docs on why this is not a GC root).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ElementShapeRecord {
    /// `ObjectHeader::class_id` shared by every element in `[0, length)`.
    class_id: u32,
    /// One exact ordinary-object ShapeId already validated by the complete
    /// classifier. Most homogeneous arrays also have a homogeneous exact
    /// shape, so matching stores can validate two scalar object-header words
    /// without probing the global shape table. A same-class value with a
    /// different shape still takes the complete classifier below; this word
    /// narrows no existing class-level proof.
    ordinary_shape_id: LayoutWord,
    /// The `length` this record was verified against. A query requires the
    /// array's current `length` to still equal it, so every length-changing
    /// mutation invalidates the proof without needing its own call site.
    verified_len: u32,
    /// This proof's identity, drawn from `ELEMENT_SHAPE_PROOF_SEQ` when the
    /// proof is *established*, and carried unchanged while it is merely kept
    /// or extended. Values are never reused, so a consumer that pinned
    /// `(class_id, epoch)` can never be fooled by the same array being
    /// re-proven with the same class after a break — nor by a *different*
    /// array being established at a recycled address.
    epoch: u64,
    /// `CLASS_SHAPE_GENERATION` at install time. An instance relink bumps
    /// the global and retires every record at once.
    /// Low-width snapshot keeps this hot side-table record at its original
    /// 24-byte size after adding `ordinary_shape_id`. Once the global counter
    /// exceeds `u32`, proofs simply stop establishing/fail closed; observable
    /// array behavior still uses the generic path.
    generation: u32,
}

/// What a query hands back. Deliberately not the raw record: `generation` is
/// a validity input, not a consumer-visible fact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ElementShapeProof {
    pub(crate) class_id: u32,
    /// The exact ordinary ShapeId every element carries. Meaningful for a
    /// class-keyed proof too, but it is the WHOLE identity of a `class_id == 0`
    /// one (#10123) — the element-shape loop clone keys its per-element
    /// residual check on it.
    pub(crate) ordinary_shape_id: LayoutWord,
    pub(crate) verified_len: u32,
    pub(crate) epoch: u64,
}

crate::perry_thread_local! {
    /// Address-keyed element-shape records. `PtrHashMap` for the same reason
    /// the former `ARRAY_NAMED_PROPS` did (#6386): the key is already a
    /// well-distributed address and SipHash dominates the probe.
    ///
    /// Thread-local because arenas are: an array address is only meaningful
    /// on the thread that allocated it.
    static ELEMENT_SHAPES: RefCell<crate::fast_hash::PtrHashMap<usize, ElementShapeRecord>> =
        RefCell::new(crate::fast_hash::new_ptr_hash_map());
}

#[cfg(test)]
std::thread_local! {
    static ARRAY_SUBCLASS_PREFIX_STORE_HITS: std::cell::Cell<u64> = const {
        std::cell::Cell::new(0)
    };
}

// #7946: all three counters are `per_test_global!`, so a test build gives each
// libtest thread its own instance and a product build gets the plain `static`
// back, byte for byte.
//
// The records they validate (`ELEMENT_SHAPES`) are already thread-local, so a
// process-wide generation was never *reachable* by a well-formed cross-thread
// read — it only reached other tests. And it did: `CLASS_SHAPE_GENERATION` is
// bumped by `invalidate_all_element_shapes()`, i.e. by ANY test anywhere in the
// crate that swaps an instance's `[[Prototype]]` (`object::prototype_chain`).
// None of those take `ELEMENT_SHAPE_TEST_LOCK`, and asking them to would be the
// opt-in-defence the `per_test_global!` module docs exist to argue against.
// The symptom was `js_array_element_shape_class` returning **0** for an array
// this thread had just proven, 8 runs in 100 (`gc::tests::layout_trace::
// element_shape`, both cases).
per_test_global! {
    /// Bumped on every clear/invalidation. See the module docs.
    static ELEMENT_SHAPE_EPOCH: AtomicU64 = AtomicU64::new(1);

    /// Bumped only when a class stops being a reliable shape.
    static CLASS_SHAPE_GENERATION: AtomicU64 = AtomicU64::new(1);

    /// Hands out a fresh identity to every proof that is *established*. Values
    /// are never reused, which is what makes address recycling safe: a record
    /// that survives at an address its array no longer owns cannot donate its
    /// identity to whatever is established there next, because establishing
    /// always takes a new number rather than reading the old one.
    static ELEMENT_SHAPE_PROOF_SEQ: AtomicU64 = AtomicU64::new(1);
}

/// A shared serialization guard for the element-shape test files.
///
/// This is belt-and-braces, not the defence: the counters above are `per_test_global!` and
/// `ELEMENT_SHAPES` is thread-local, so a concurrent test cannot reach this test's state at
/// all. It is kept only so a case that spans several mutations still reads as ordered, and it
/// is deliberately poison-tolerant (#7492): a panicking test must not cascade into every other
/// one.
#[cfg(test)]
pub(crate) static ELEMENT_SHAPE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Take [`ELEMENT_SHAPE_TEST_LOCK`], recovering from poisoning.
///
/// Declare this guard **first** in a test, before any `…TestGuard`, so unwind
/// order drops the state-restoring guards while this one is still held.
#[cfg(test)]
pub(crate) fn test_serialize() -> std::sync::MutexGuard<'static, ()> {
    ELEMENT_SHAPE_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The consumer-facing "nothing has been retired" word. See the module docs.
#[inline]
pub(crate) fn element_shape_epoch() -> u64 {
    ELEMENT_SHAPE_EPOCH.load(Ordering::Relaxed)
}

#[inline]
fn bump_epoch() {
    ELEMENT_SHAPE_EPOCH.fetch_add(1, Ordering::Relaxed);
}

#[inline]
fn class_shape_generation() -> u64 {
    CLASS_SHAPE_GENERATION.load(Ordering::Relaxed)
}

/// Retire **every** outstanding element-shape record at O(1).
///
/// Called when a live instance's `[[Prototype]]` is swapped. Records are not
/// enumerated:
/// each carries the generation it was installed under and fails its next
/// query, which clears the bit. An array that is still homogeneous
/// self-heals on the next [`ensure_element_shape`].
pub(crate) fn invalidate_all_element_shapes() {
    CLASS_SHAPE_GENERATION.fetch_add(1, Ordering::Relaxed);
    bump_epoch();
}

/// The class id an element must have to keep the invariant, or `None` if the
/// value cannot participate at all.
///
/// Strict on purpose. `POINTER_TAG` alone is not enough: every native heap
/// cell uses it, and reading `class_id` off a non-`ObjectHeader` payload yields
/// garbage that could compare equal across unrelated arrays. Requiring the
/// authoritative object kind/marker and a nonzero class id keeps every
/// accepted value a genuine shaped instance.
/// Complete shaped-object classifier used to establish an exact fast
/// identity. The header is validated once; after that, the descriptor probe
/// supplies the authoritative ordinary-vs-class-object distinction.
#[inline]
fn element_identity_of_bits(value_bits: u64) -> Option<(u32, LayoutWord)> {
    if value_bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let addr = (value_bits & crate::value::POINTER_MASK) as usize;
    unsafe {
        // The canonical validated header read: it rejects the handle bands and
        // implausible magnitudes BEFORE touching `addr - GC_HEADER_SIZE`, and
        // it also rejects small-buffer slab addresses, which are heap-plausible
        // but carry no `GcHeader` at all.
        let Some(header) = crate::value::addr_class::try_read_gc_header(addr) else {
            return None;
        };
        if crate::gc_type_is_not_object!(header.obj_type)
            || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return None;
        }
        let obj = addr as *const crate::object::ObjectHeader;
        let shape_id = LayoutWord((*obj).shape_word());
        if !crate::object::shapes::shape_descriptor_for_word(shape_id)
            .is_some_and(|shape| shape.object_kind.is_ordinary_layout())
        {
            return None;
        }
        // #10123: a class-0 ordinary object is admitted, keyed on the exact
        // ShapeId the descriptor probe above just validated. Every
        // `JSON.parse`'d record is one (`object/json_construction.rs` stamps
        // `class_id = 0` and an ordinary birth shape), and refusing them here
        // is the reason no element-shape proof was ever established for a
        // parsed record array.
        //
        // The identity is never `(0, 0)`: `shape_descriptor_for_word` answers
        // `None` for id 0, so the `Ordinary` test above already rejected it.
        // And a class-0 proof cannot be mistaken for a class-keyed one by an
        // existing consumer, because every one of them compares against a
        // NONZERO class id — `js_array_ensure_element_shape` keeps returning
        // `class_id`, so a class-0 proof reads to them exactly as "no proof".
        // What makes the identity usable is that a class-0 record's shape is
        // compared EXACTLY (see `element_matches_record`), which is strictly
        // narrower than the class-level match.
        Some(((*obj).class_id, shape_id))
    }
}

/// Validate a value against an established class proof. Exact-shape matches
/// need no descriptor-table lookup because `ordinary_shape_id` was admitted
/// only by [`element_identity_of_bits`] and ShapeIds are never reused. A
/// different shape keeps the historical same-class behavior by running the
/// complete classifier.
#[inline]
fn element_matches_record(value_bits: u64, record: ElementShapeRecord) -> bool {
    if value_bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return false;
    }
    let addr = (value_bits & crate::value::POINTER_MASK) as usize;
    unsafe {
        let Some(header) = crate::value::addr_class::try_read_gc_header(addr) else {
            return false;
        };
        if crate::gc_type_is_not_object!(header.obj_type)
            || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return false;
        }
        let obj = addr as *const crate::object::ObjectHeader;
        if (*obj).class_id != record.class_id {
            return false;
        }
        if LayoutWord((*obj).shape_word()) == record.ordinary_shape_id {
            #[cfg(test)]
            EXACT_SHAPE_STORE_HITS.with(|hits| hits.set(hits.get().wrapping_add(1)));
            return true;
        }
        // #10123: a class-0 proof is the exact ShapeId and NOTHING else. The
        // fallback below is class-level, and "same class" is vacuous for
        // class 0 — every plain object shares it — so reaching it would
        // widen a shape proof into no proof at all. It already fails closed
        // for class 0 (`element_identity_of_validated_object` requires a
        // nonzero class), and `class_zero_record_declines_a_different_shape`
        // pins that; this makes the rule local rather than a coincidence of
        // two other functions.
        if record.class_id == 0 {
            return false;
        }
        element_identity_of_validated_object(obj)
            .is_some_and(|identity| identity.0 == record.class_id)
    }
}

#[inline]
unsafe fn element_identity_of_validated_object(
    obj: *const crate::object::ObjectHeader,
) -> Option<(u32, LayoutWord)> {
    let shape_id = LayoutWord((*obj).shape_word());
    if !crate::object::shapes::shape_object_kind_for_word(shape_id)
        .is_some_and(|kind| kind.is_ordinary_layout())
    {
        return None;
    }
    let class_id = (*obj).class_id;
    (class_id != 0).then_some((class_id, shape_id))
}

#[inline]
unsafe fn header_has_bit(header: *const crate::gc::GcHeader) -> bool {
    (*header)._reserved & GC_ARRAY_ELEMENT_SHAPE != 0
}

#[inline]
unsafe fn set_bit(header: *mut crate::gc::GcHeader) {
    (*header)._reserved |= GC_ARRAY_ELEMENT_SHAPE;
}

#[inline]
unsafe fn clear_bit(header: *mut crate::gc::GcHeader) {
    (*header)._reserved &= !GC_ARRAY_ELEMENT_SHAPE;
}

/// An array carrying per-index descriptors (accessors, custom attrs) can
/// hand back a value its element slot does not hold, so no element proof is
/// admissible — the same stand-down the raw-f64 element accessors make on
/// an element descriptor in the array's layout.
#[inline]
unsafe fn array_admits_element_proof(arr: *const ArrayHeader) -> bool {
    !super::array_has_element_descriptors(arr)
}

#[inline]
fn record_for(key: usize) -> Option<ElementShapeRecord> {
    ELEMENT_SHAPES.with(|m| m.borrow().get(&key).copied())
}

/// Drop the invariant for `arr` and bump the global epoch.
///
/// Idempotent and cheap when nothing was set: the bit test short-circuits
/// before the side-table borrow, so the overwhelming majority of arrays
/// (which never carry the invariant) pay one predictable-not-taken branch.
#[inline]
pub(crate) unsafe fn clear_element_shape(arr: *const ArrayHeader) {
    let Some(header) = array_gc_header(arr) else {
        return;
    };
    if !header_has_bit(header) {
        return;
    }
    clear_bit(header);
    let key = arr as usize;
    // Drop the record outright. Keeping a retired one buys nothing —
    // identities come from `ELEMENT_SHAPE_PROOF_SEQ`, never from whatever
    // happens to sit at the address — and a record with no bit is a
    // liability: it is the thing a later establishment could read.
    ELEMENT_SHAPES.with(|m| {
        m.borrow_mut().remove(&key);
    });
    bump_epoch();
}

/// Forget everything about an address, bit included. Used when an allocation
/// dies and its address may be recycled (`layout_clear_for_ptr`).
pub(crate) fn forget_element_shape(user_ptr: usize) {
    if user_ptr == 0 {
        return;
    }
    unsafe { clear_element_shape(user_ptr as *const ArrayHeader) };
    ELEMENT_SHAPES.with(|m| {
        m.borrow_mut().remove(&user_ptr);
    });
}

/// Full-sweep death pruning already removed every dead owner's record.
/// Preserve the header/epoch invalidation without repeating its table lookup.
/// The collector must prove that the full death-prune fan-out has completed.
pub(crate) unsafe fn forget_element_shape_after_full_prune(user_ptr: usize) {
    #[cfg(any(test, debug_assertions))]
    assert!(
        !ELEMENT_SHAPES.with(|m| m.borrow().contains_key(&user_ptr)),
        "full death prune left an element-shape record for a swept owner"
    );
    if let Some(header) = array_gc_header(user_ptr as *const ArrayHeader) {
        if header_has_bit(header) {
            clear_bit(header);
            bump_epoch();
        }
    }
}

/// **Establish** the invariant for `arr` at `class_id`, verified over
/// `[0, verified_len)`, under a brand-new proof identity.
///
/// The identity is drawn from `ELEMENT_SHAPE_PROOF_SEQ` rather than read back
/// from whatever record happens to sit at this address. That is the whole
/// defence against address recycling: a survivor record — left by a
/// fail-closed transfer, a dead array whose prune has not run yet — can never
/// donate its identity to the array established here next.
unsafe fn establish(
    arr: *mut ArrayHeader,
    class_id: u32,
    ordinary_shape_id: LayoutWord,
    verified_len: u32,
) {
    let Some(header) = array_gc_header(arr) else {
        return;
    };
    let Ok(generation) = u32::try_from(class_shape_generation()) else {
        return;
    };
    let record = ElementShapeRecord {
        class_id,
        ordinary_shape_id,
        verified_len,
        epoch: ELEMENT_SHAPE_PROOF_SEQ.fetch_add(1, Ordering::Relaxed),
        generation,
    };
    ELEMENT_SHAPES.with(|m| {
        m.borrow_mut().insert(arr as usize, record);
    });
    set_bit(header);
}

/// The O(1) query: does `arr` still carry a homogeneous element-shape proof?
///
/// Self-healing in the invalidating direction — a record that lost its
/// generation, or whose `verified_len` no longer matches the array's
/// `length`, clears the bit here rather than lingering as a lie. Never
/// *establishes* anything; that is [`ensure_element_shape`].
#[inline]
pub(crate) unsafe fn element_shape_proof(arr: *const ArrayHeader) -> Option<ElementShapeProof> {
    let arr = clean_arr_ptr(arr);
    let header = array_gc_header(arr)?;
    if !header_has_bit(header) {
        return None;
    }
    let Some(record) = record_for(arr as usize) else {
        // Fail closed: the bit rode a move `layout_transfer` did not fix up,
        // or the record was pruned. Clearing keeps the halves in agreement.
        clear_bit(header);
        bump_epoch();
        return None;
    };
    if u64::from(record.generation) != class_shape_generation()
        || record.verified_len != (*arr).length
        || !array_admits_element_proof(arr)
    {
        clear_element_shape(arr);
        return None;
    }
    // Why `verified_len == length` is a proof. Under the bit, every slot below
    // min(length, verified_len) matches the record. A shrink (pop, shift,
    // splice, `length = n`) only lowers that bound; a noted store either keeps
    // it (the value matches, `note_element_store_*`) or clears the proof. So
    // `length == verified_len` can come back only through slots that were each
    // noted. The rule this rests on: every path that writes an element slot
    // or raises `length` (an add, an OVERWRITE, a bulk kernel such as the strided
    // fill) either notes the store or tests the bit and misses
    // to a store that does (the rep-keyed add tests 0x2800; the guarded store
    // and `layout_note_slot_aware` note an add over a hole; `length = n` and a
    // sparse index set that write no slot clear the proof). It also relies on
    // every slot in `[length, capacity)` being a hole (`array_truncate_length`,
    // allocation and growth keep that), so an add that raises `length` never
    // exposes a stale value. Debug and test builds re-check both below by
    // scanning the proven prefix and the hole tail; release builds trust them.
    #[cfg(debug_assertions)]
    {
        let length = (*arr).length as usize;
        assert!(
            length <= (*arr).capacity as usize,
            "element-shape proof over a length past the capacity"
        );
        let elements = array_elements_ptr(arr);
        for i in 0..length {
            let bits = *elements.add(i);
            assert!(
                element_matches_record(bits, record),
                "element-shape proof is stale: slot {i} of {length} holds {bits:#018x}, \
                 not an object of class {}",
                record.class_id
            );
        }
        for i in length..(*arr).capacity as usize {
            let bits = *elements.add(i);
            assert!(
                bits == crate::value::TAG_HOLE,
                "element-shape proof over a non-hole tail: slot {i} (length {length}) holds {bits:#018x}"
            );
        }
    }
    Some(ElementShapeProof {
        class_id: record.class_id,
        ordinary_shape_id: record.ordinary_shape_id,
        verified_len: record.verified_len,
        epoch: record.epoch,
    })
}

/// Establish the invariant by scanning, if it holds — the self-healing entry
/// point, and the direct analogue of `ensure_array_numeric_raw_f64`.
///
/// Returns the existing proof without scanning when the bit is already
/// valid, so a consumer may call this unconditionally in a preheader and pay
/// O(n) only on the first visit (or after a break).
pub(crate) unsafe fn ensure_element_shape(arr: *mut ArrayHeader) -> Option<ElementShapeProof> {
    let arr = clean_arr_ptr_mut(arr);
    if arr.is_null() {
        return None;
    }
    if let Some(proof) = element_shape_proof(arr) {
        return Some(proof);
    }
    array_gc_header(arr)?;
    if !array_admits_element_proof(arr) {
        return None;
    }
    let length = (*arr).length as usize;
    let capacity = (*arr).capacity as usize;
    // An empty array has no element shape to prove: the fact would be
    // vacuous and a consumer guarding on it would licence reads that cannot
    // happen. Decline rather than install a class-less proof.
    if length == 0 || length > capacity || length > MAX_VERIFIED_LEN {
        return None;
    }
    let elements = array_elements_ptr(arr);
    let (class_id, ordinary_shape_id) = element_identity_of_bits(*elements)?;
    for i in 1..length {
        let bits = *elements.add(i);
        let Ok(generation) = u32::try_from(class_shape_generation()) else {
            return None;
        };
        let record = ElementShapeRecord {
            class_id,
            ordinary_shape_id,
            verified_len: length as u32,
            epoch: 0,
            generation,
        };
        if !element_matches_record(bits, record) {
            return None;
        }
    }
    establish(arr, class_id, ordinary_shape_id, length as u32);
    element_shape_proof(arr)
}

/// The single element-store hook, called from `gc::layout_note_slot` — the
/// one funnel **both** the runtime's element-store helpers and codegen's
/// inline element stores already pass through.
///
/// Routing it there rather than through `array::note_array_slot` is what
/// makes the invariant hold against emitted code: `array_store_needs_layout_note`
/// elides the note only when the array is *statically proven numeric and
/// pointer-free*, which an element-shape array can never be, so every
/// codegen-inlined store into a shape-proven array reaches this hook. The
/// call sits before `layout_note_slot`'s `GC_LAYOUT_UNKNOWN` early return
/// (an all-pointer array is marked unknown on its first generic write) and
/// costs a `GC_TYPE_ARRAY` compare plus a bit test on a header word that
/// line is about to read anyway.
///
/// Two cases, each with its own named test:
///
/// * **keep** — a proof exists and the value's class matches. A contiguous
///   append additionally extends `verified_len`.
/// * **clear** — anything else: a different class, a non-pointer, a
///   `TAG_HOLE` (so `delete arr[i]` and `arr.length = n`, which both funnel
///   `TAG_HOLE` stores through here, are covered with no call site of their
///   own), or a store that would leave a gap.
///
/// `arr` must already be forwarding-resolved; `layout_note_slot` chases the
/// chain before calling.
#[inline]
unsafe fn note_element_store_with_bit(
    arr: *mut ArrayHeader,
    index: usize,
    value_bits: u64,
    has_element_shape: bool,
) {
    if !has_element_shape {
        // Proofs are established on demand by `ensure_element_shape`. Eagerly
        // creating one here makes every homogeneous object array pay a TLS
        // side-table insert on construction and a lookup/update on every
        // subsequent store, even in programs whose generated code never
        // consumes an element-shape proof. Once a consumer has requested a
        // proof, the bit is set and the keep/clear paths below maintain it.
        return;
    }
    let Some(record) = record_for(arr as usize) else {
        clear_element_shape(arr);
        return;
    };
    // A store past the end of the verified prefix leaves a gap of holes.
    if index > record.verified_len as usize {
        clear_element_shape(arr);
        return;
    }
    if !element_matches_record(value_bits, record) {
        clear_element_shape(arr);
        return;
    }
    if index == record.verified_len as usize {
        // Contiguous append. Callers bump `length` immediately after the
        // store, so the record leads it for exactly the store's duration.
        ELEMENT_SHAPES.with(|m| {
            m.borrow_mut().insert(
                arr as usize,
                ElementShapeRecord {
                    verified_len: record.verified_len.saturating_add(1),
                    ..record
                },
            );
        });
    }
}

/// Maintain the element-shape proof of an already-resolved plain Array whose current
/// `_reserved` word was read by the caller's receiver guard. This avoids a
/// second parent-header classification on existing-slot pointer overwrites;
/// all record matching, retirement, and exact-shape adaptation is identical.
///
/// # Safety
///
/// `arr` must be a live, forwarding-resolved `GC_TYPE_ARRAY`, and `flags`
/// must be its current preceding `GcHeader::_reserved` word with no
/// intervening safepoint.
#[inline]
pub(crate) unsafe fn note_element_store_resolved_flags(
    arr: *mut ArrayHeader,
    index: usize,
    value_bits: u64,
    flags: u16,
) {
    note_element_store_with_bit(arr, index, value_bits, flags & GC_ARRAY_ELEMENT_SHAPE != 0);
}

/// Move the record when the array's storage moves — growth forwarding, a
/// copying minor, an old-gen defrag. Called from `layout_transfer`, the one
/// funnel every relocation already goes through.
///
/// `_reserved` (and with it the bit) is copied verbatim by both the
/// collector and `js_array_grow`, so the bit is normally already correct on
/// `new_user`; this sets it explicitly anyway so the two halves cannot
/// disagree if a future move path forgets the word copy.
pub(crate) fn transfer_element_shape(old_user: usize, new_user: usize) {
    if old_user == 0 || new_user == 0 || old_user == new_user {
        return;
    }
    unsafe {
        let Some(new_header) = array_gc_header(new_user as *const ArrayHeader) else {
            return;
        };
        // Decide BEFORE touching the table. Moving the record first and then
        // discovering the source had no bit would leave an ORPHAN record at
        // `new_user`: the bit is the authority so no proof is readable, but a
        // later `install` at that address inherits the orphan's `epoch` and
        // silently continues a *different* array's proof identity — which is
        // exactly the versioning a consumer guards on.
        let had_bit = array_gc_header(old_user as *const ArrayHeader)
            .is_some_and(|old_header| header_has_bit(old_header));
        // #9792: neither address advertises a proof, so there is nothing to
        // move and nothing to fail closed about — the `clear_bit` below would
        // clear a bit that is already clear. Skipping is what the siblings in
        // the residual prototype registry does with its emptiness flag, decided here from
        // the header words this function has already read rather than from a
        // side-table probe.
        //
        // What it leaves behind is a record at an address whose bit is clear,
        // and that state is already part of the design: the bit is the sole
        // authority for a read (`element_shape_proof` returns `None` without
        // touching the table), and `establish` draws every identity from
        // `ELEMENT_SHAPE_PROOF_SEQ` rather than from whatever record sits at
        // the address, precisely so a survivor cannot donate its epoch to the
        // next array established there. `prune_dead_element_shape_owners`
        // drops it on the next collection, which is the same footprint-only
        // guarantee a fail-closed transfer already relied on.
        if !had_bit && !header_has_bit(new_header) {
            return;
        }
        let moved = ELEMENT_SHAPES.with(|m| {
            let mut map = m.borrow_mut();
            map.remove(&new_user);
            if !had_bit {
                // The source proved nothing; drop its record too rather than
                // leave it addressable under a new key.
                map.remove(&old_user);
                return false;
            }
            match map.remove(&old_user) {
                Some(record) => {
                    map.insert(new_user, record);
                    true
                }
                None => false,
            }
        });
        if moved {
            set_bit(new_header);
        } else {
            // Fail closed, with no record left behind at `new_user`. The
            // epoch is deliberately NOT bumped for a plain move: no proof was
            // retired, there was never one to retire.
            clear_bit(new_header);
        }
    }
}

/// Drop records whose array owners are provably dead, on the same collection
/// hook that prunes the address-keyed side tables. Footprint only — a stale record can
/// never be *read*, because a recycled allocation's fresh `_reserved` is
/// zero.
pub(crate) fn prune_dead_element_shape_owners(is_dead_owner: &dyn Fn(usize) -> bool) {
    ELEMENT_SHAPES.with(|m| {
        m.borrow_mut().retain(|owner, _| !is_dead_owner(*owner));
    });
}

// ---------------------------------------------------------------------------
// FFI surface — the codegen-observable query. No emitted code calls these
// yet (#7480 ships the invariant without a consumer); they are the contract
// the #5093 versioned-loop clone will guard on.
// ---------------------------------------------------------------------------

/// Establish-or-confirm, returning the proven `class_id` or `0`. The
/// preheader entry point: O(n) on first visit, O(1) afterwards.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_ensure_element_shape(arr: *mut ArrayHeader) -> i32 {
    unsafe { ensure_element_shape(arr).map_or(0, |p| p.class_id as i32) }
}

/// #10123: establish-or-confirm for a **class-0** (plain-object) element
/// array, returning the exact ordinary ShapeId every element carries, or `0`.
///
/// The sibling above answers the class question and therefore answers `0` for
/// a `JSON.parse`'d record array — correctly, since those records have no
/// class. This entry point answers the question that array CAN answer: they
/// all carry one exact ShapeId. A class-KEYED proof deliberately reports `0`
/// here rather than its shape id: the two proofs are not interchangeable
/// (`element_matches_record` matches a class-keyed record at class level, so
/// its `ordinary_shape_id` is the shape of the first element and not a
/// per-element guarantee), and handing one out would licence a shape-keyed
/// clone on a proof that never checked shapes.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_ensure_element_shape_ordinary(arr: *mut ArrayHeader) -> i32 {
    unsafe {
        match ensure_element_shape(arr) {
            Some(proof) if proof.class_id == 0 => proof.ordinary_shape_id.0 as i32,
            _ => 0,
        }
    }
}

/// The O(1) query with no scan: the proven `class_id`, or `0`.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_element_shape_class(arr: *const ArrayHeader) -> i32 {
    unsafe { element_shape_proof(arr).map_or(0, |p| p.class_id as i32) }
}

/// The per-array proof identity a consumer pins alongside the class id.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_element_shape_version(arr: *const ArrayHeader) -> i64 {
    unsafe { element_shape_proof(arr).map_or(-1, |p| p.epoch as i64) }
}

/// The global "nothing was retired" word. One relaxed load; see module docs.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_element_shape_epoch() -> i64 {
    element_shape_epoch() as i64
}

/// Re-validate a hoisted guard without rescanning: the array still proves
/// `class_id`, and it is still the same proof (`epoch`).
#[unsafe(no_mangle)]
pub extern "C" fn js_array_element_shape_check(
    arr: *const ArrayHeader,
    class_id: i32,
    epoch: i64,
) -> i32 {
    unsafe {
        match element_shape_proof(arr) {
            Some(p) if p.class_id as i32 == class_id && p.epoch as i64 == epoch => 1,
            _ => 0,
        }
    }
}

// NOTE — anchor EXACTLY the entries codegen emits a call to, and no more.
// `keepalive-anchors` is a DEFAULT feature, so an anchor pins its symbol into
// every shipped binary: anchoring all six would be the dead-strip defeat the
// hello-size campaign traced its regression to. #5093's element-shape
// versioned-loop clone emits a call from its preheader to
// `js_array_ensure_element_shape` (the class-keyed arm) or to
// `js_array_ensure_element_shape_ordinary` (#10123's shape-keyed arm), so
// those two — and only those two — are anchored. The other four stay
// unanchored and dead-strippable until something emits a call to them.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAY_ENSURE_ELEMENT_SHAPE: extern "C" fn(*mut ArrayHeader) -> i32 =
    js_array_ensure_element_shape;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAY_ENSURE_ELEMENT_SHAPE_ORDINARY: extern "C" fn(*mut ArrayHeader) -> i32 =
    js_array_ensure_element_shape_ordinary;

#[cfg(test)]
pub(crate) fn test_element_shape_record_exists(owner: usize) -> bool {
    ELEMENT_SHAPES.with(|m| m.borrow().contains_key(&owner))
}

/// Plant a record (and its advertising bit) for `owner` without verifying any
/// elements — a fixture for the collector's side-table tests.
#[cfg(test)]
pub(crate) fn test_seed_element_shape_record(owner: usize) {
    unsafe { establish(owner as *mut ArrayHeader, 1, LayoutWord(0), 0) };
}

#[cfg(test)]
pub(crate) fn test_clear_element_shape_table() {
    ELEMENT_SHAPES.with(|m| m.borrow_mut().clear());
}

#[cfg(test)]
thread_local! {
    static EXACT_SHAPE_STORE_HITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn test_exact_shape_store_hits() -> u64 {
    EXACT_SHAPE_STORE_HITS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(crate) unsafe fn test_element_shape_bit_set(arr: *const ArrayHeader) -> bool {
    array_gc_header(arr).is_some_and(|header| header_has_bit(header))
}

/// Clear the advertising bit and leave the record in the table — the survivor
/// state a skipped [`transfer_element_shape`] produces, and the one the
/// bit-is-authority rule has to hold up under.
#[cfg(test)]
pub(crate) unsafe fn test_clear_element_shape_bit_only(arr: *mut ArrayHeader) {
    if let Some(header) = array_gc_header(arr) {
        clear_bit(header);
    }
}

#[cfg(test)]
#[path = "element_shape_tests.rs"]
mod tests;

/// The end-to-end revocation matrix: every mutator family driven through its
/// real FFI entry point. Separate from `tests` because it asserts a different
/// thing — not that the funnels work, but that the mutators *reach* them.
#[cfg(test)]
#[path = "element_shape_matrix_tests.rs"]
mod matrix_tests;
