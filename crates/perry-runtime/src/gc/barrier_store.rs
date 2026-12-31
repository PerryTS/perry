//! The runtime's exact slot-store helpers — the choke point every dynamic
//! object-field and array-element write funnels through, plus the slot-form
//! write-barrier wrappers they compose with. Split out of `barrier.rs` to
//! keep it under the repo's 2000-line cap (#7630); pure move except for the
//! `use` lines.

use super::barrier::{
    bump_write_barrier_trace_counter, decode_heap_addr, malloc_gc_parent_addr,
    write_barrier_decoded_parent, write_barrier_slot_decoded, write_barriers_enabled,
};
use super::barrier_arming::barrier_remembering_armed;
use super::telemetry::BarrierTraceCounter;
use super::*;

/// Loop form of [`runtime_write_barrier_slot`] for one old-gen parent and a
/// contiguous slot run — see [`super::barrier::replay_old_parent_slot_range`].
pub(crate) fn replay_old_parent_slot_range_barriers(
    parent_addr: usize,
    slots: *mut u64,
    count: usize,
) {
    super::barrier::replay_old_parent_slot_range(parent_addr, slots, count);
}

/// `true` when [`decode_heap_addr`] answers 0 for `bits` from its shape alone:
/// every double whose high 16 bits are nonzero and every non-pointer tag
/// (int32, short string, primitive, handle). Such a store publishes no heap
/// edge, so each slot barrier below would only decode the child, shade
/// nothing and return — after two `OnceLock` probes and, on the GC-slot
/// form, a page-map classification of the parent. Everything that can name
/// a heap object still takes the full barrier.
///
/// The test is deliberately a bare shape compare: it is inlined into every
/// runtime store site, and a `PERRY_GC_TRACE` probe here grew those sites
/// enough to change LLVM's inlining of their callers. Under the trace the
/// runtime-side scalar stores skipped here no longer bump `calls` or
/// `non_pointer_child_skips` — equally, so `calls - non_pointer_child_skips`
/// (the pointer-store count the counters exist to expose) is unchanged.
#[inline(always)]
pub(crate) fn barrier_scalar_child_skips(bits: u64) -> bool {
    (bits >> 48) != 0 && !crate::value::is_heap_ref_bits(bits)
}

pub(crate) fn runtime_write_barrier_slot(parent_addr: usize, slot_addr: usize, child_bits: u64) {
    if barrier_scalar_child_skips(child_bits) {
        return;
    }
    if !write_barriers_enabled() {
        return;
    }
    write_barrier_slot_decoded(parent_addr, slot_addr, child_bits, false);
}

/// Slot barrier for a live, forwarding-resolved GC parent. The live header
/// carries the same generation proof generated stores use: an arena parent
/// without TENURED owes no remembered-set entry. An active incremental mark
/// still takes the ordinary barrier so the child is shaded even for a young
/// parent. Old and malloc parents keep the shared outlined continuation.
///
/// # Safety
/// `parent_addr` must be a live, non-forwarded GC user pointer whose header
/// obeys Old => TENURED (including born-old allocations). No safepoint may
/// intervene between the caller's admission and this call.
#[inline(always)]
pub(crate) unsafe fn runtime_write_barrier_resolved_slot(
    parent_addr: usize,
    slot_addr: usize,
    child_bits: u64,
) {
    if barrier_scalar_child_skips(child_bits) || !newborn_parent_needs_barrier(parent_addr) {
        return;
    }
    runtime_write_barrier_slot(parent_addr, slot_addr, child_bits);
}

/// Newborn object slot store: canonicalize representation, demote a heap
/// string alias and publish the generational/incremental barrier. Object
/// tracing uses ShapeId rep, so no per-slot layout note is needed. The
/// returned pointer classification is retained for construction witnesses.
/// `_slot_index` named the lane an INT32-boxed Number was canonicalized for;
/// a Number has one encoding now (P3 B4b), so no store rewrites its value.
#[inline]
pub(crate) fn runtime_store_jsvalue_slot_layout_deferred(
    parent_user: usize,
    slot_addr: usize,
    _slot_index: usize,
    value_bits: u64,
) -> bool {
    unsafe {
        super::barrier::satb_pre_store(slot_addr as *const u64);
        std::ptr::write(slot_addr as *mut u64, value_bits);
    }
    // The slot write above already requires a live parent; consume its
    // header proof inline before entering the ordinary barrier.
    unsafe { runtime_write_barrier_resolved_slot(parent_user, slot_addr, value_bits) };
    super::layout::layout_pointer_bearing_bits(value_bits)
}

/// The first store into slot `slot_addr` of a newborn: the caller's birth left
/// the slot unwritten and writes it once, so there is no old word to log
/// ([`runtime_store_jsvalue_slot_layout_deferred`] reads one). The child is
/// recorded as for any store.
#[inline]
pub(crate) fn runtime_store_newborn_jsvalue_slot(
    parent_user: usize,
    slot_addr: usize,
    value_bits: u64,
) {
    unsafe {
        // GC_STORE_AUDIT(BARRIERED): the newborn's slot barrier follows.
        std::ptr::write(slot_addr as *mut u64, value_bits);
        runtime_write_barrier_resolved_slot(parent_user, slot_addr, value_bits);
    }
}

/// Object-inline owner store. Retire the numeric-prefix proof before
/// writing any bits, then perform string alias demotion and the generational
/// barrier. Object tracing reads the ShapeId rep, so it needs no layout note.
#[inline]
pub(crate) fn runtime_store_object_jsvalue_slot(
    parent_user: usize,
    slot_addr: usize,
    slot_index: usize,
    value_bits: u64,
) {
    unsafe {
        crate::array::clear_packed_subclass_numeric_proof(
            parent_user as *mut crate::object::ObjectHeader,
        );
    }
    let _ =
        runtime_store_jsvalue_slot_layout_deferred(parent_user, slot_addr, slot_index, value_bits);
}

#[inline]
pub(crate) fn runtime_store_jsvalue_slot(
    parent_user: usize,
    slot_addr: usize,
    slot_index: usize,
    value_bits: u64,
) {
    unsafe {
        super::barrier::satb_pre_store(slot_addr as *const u64);
        std::ptr::write(slot_addr as *mut u64, value_bits);
    }
    layout_note_slot(parent_user, slot_index, value_bits);
    unsafe { runtime_write_barrier_resolved_slot(parent_user, slot_addr, value_bits) };
}

/// Shade `value_bits` for an in-progress incremental mark: an edge that now
/// lives outside the heap on behalf of an owner the mark may already have
/// traced (a shape record's [[Prototype]] word, `object::shapes_prototype`).
/// The minor-collection half of such an edge is the shape table's
/// old-carrier gate, so no remembered-set entry is recorded.
pub(crate) fn runtime_shade_external_edge(value_bits: u64) {
    if barrier_scalar_child_skips(value_bits) {}
    // GCCONC slice 3: a record edge is written once, at the record's birth;
    // the value was reachable at the snapshot or born after it. Nothing owed.
}

pub(crate) fn runtime_write_barrier_external_slot(
    parent_addr: usize,
    slot_addr: usize,
    child_bits: u64,
) {
    if barrier_scalar_child_skips(child_bits) {
        return;
    }
    if !write_barriers_enabled() {
        return;
    }
    write_barrier_slot_decoded(parent_addr, slot_addr, child_bits, true);
}

pub(crate) fn runtime_write_barrier_gc_slot(parent_addr: usize, slot_addr: usize, child_bits: u64) {
    if barrier_scalar_child_skips(child_bits) {
        return;
    }
    if !write_barriers_enabled() {
        return;
    }
    let Some(child_addr) = barrier_child_prologue(child_bits) else {
        return;
    };
    if !barrier_remembering_active() {
        return;
    }
    // An owned old arena parent is no malloc parent, and its block descriptor
    // gives the bitmap: one lookup, where the parent was classified here and
    // again for its bitmap.
    let pointer_field = super::barrier::child_may_name_pointer_field(child_bits);
    if !pointer_field {
        if super::barrier::paged_parent_store(parent_addr, slot_addr, child_addr) {
            return;
        }
        if let Some(bits) = crate::arena::remembered_bits_for_old(parent_addr) {
            super::barrier::old_arena_parent_store(bits, parent_addr, slot_addr, child_addr);
            return;
        }
    }
    let parent_is_malloc_gc = matches!(
        crate::arena::classify_heap_generation(parent_addr),
        crate::arena::HeapGeneration::Unknown
    ) && malloc_gc_parent_addr(parent_addr);
    // `write_barrier_slot_decoded`'s parent filter, then the barrier without
    // the bitmap lookup this function already made.
    if !super::barrier::barrier_parent_addr_is_dereferenceable(parent_addr) {
        bump_write_barrier_trace_counter(BarrierTraceCounter::NonPointerParentSkips);
        return;
    }
    super::barrier::write_barrier_parent_without_bits(
        parent_addr,
        slot_addr,
        child_addr,
        parent_is_malloc_gc || pointer_field,
    );
}

/// Barrier for `slot_count` capture/field slots of a NEWBORN parent that were
/// just bulk-initialized. Same observable contract as calling
/// [`runtime_write_barrier_gc_slot`] once per slot, but the parent's
/// generation/malloc classification — a page-table lookup — is resolved once
/// for the whole run instead of per slot, and when barriers are off the loop
/// reduces to the incremental-mark shade check per value.
///
/// # Safety
/// `slots` must point at `slot_count` initialized u64 slots inside `parent_addr`.
pub(crate) unsafe fn runtime_write_barrier_newborn_slots(
    parent_addr: usize,
    slots: *const u64,
    slot_count: usize,
) {
    if !write_barriers_enabled() {
        return;
    }
    let parent_is_malloc_gc = matches!(
        crate::arena::classify_heap_generation(parent_addr),
        crate::arena::HeapGeneration::Unknown
    ) && malloc_gc_parent_addr(parent_addr);
    for i in 0..slot_count {
        let slot = slots.add(i);
        write_barrier_slot_decoded(parent_addr, slot as usize, *slot, parent_is_malloc_gc);
    }
}

// --- slot-form barrier entry points (moved from `barrier/mod.rs`, #2000-line cap) ---

crate::cteval!(pure);
/// Gen-GC Phase C1: slot-aware write barrier. Called by
/// codegen-emitted store sites unless `PERRY_WRITE_BARRIERS=0`/
/// `off`/`false` disabled barrier emission at compile time.
///
/// Decode the parent + child as raw addresses. If parent's
/// GcHeader sits in the old-gen arena AND child's NaN-boxed
/// pointer (any of POINTER / STRING / BIGINT / SHORT_STRING)
/// resolves to a heap address inside the nursery, dirty the page
/// containing the written slot. A zero slot address falls back to
/// dirtying every occupied page in the parent object.
///
/// Hot-path constraints: this fires on EVERY heap store in
/// compiled code by default. Must be cheap:
/// generation checks use arena page side metadata rather than
/// scanning every arena block.
#[unsafe(no_mangle)]
pub extern "C" fn js_write_barrier_slot(parent: u64, slot_addr: u64, child: u64) {
    // SATB: called before the store, so the slot still holds the word the
    // store drops. A zero slot names no single word (page-fallback form).
    if slot_addr != 0 {
        unsafe { super::barrier::satb_pre_store(slot_addr as *const u64) };
    }
    write_barrier_slot_inner(parent, slot_addr as usize, child, false);
}

/// The hit test of the validated-parent entries, expanded into each so that
/// its `become`s are tail calls of that entry. `$miss` is the remembered-set
/// insert for a clear bit.
macro_rules! validated_parent_hit_test {
    ($parent_user:ident, $slot_addr:ident, $child:ident, $miss:path) => {{
        let (parent_user, slot_addr, child) = ($parent_user, $slot_addr, $child);
        // SATB pre-store half: one byte load while no cycle marks; the log
        // itself is out of line (`satb::satb_log_slot`).
        unsafe { super::barrier::satb_pre_store(slot_addr as *const u64) };
        let tag = child & TAG_MASK;
        if !crate::value::is_heap_ref_bits(child) {
            // `decode_heap_addr`'s non-heap arms: a double that cannot be an
            // address and the inline tags (short string, internal word,
            // primitive) owe nothing; a handle, an address-shaped word or a
            // traced store take the general path.
            let address_shaped = tag < 0x7FF8_0000_0000_0000
                && (child >> 48) == 0
                && child >= 0x10000
                && child & 0x7 == 0;
            if address_shaped
                || tag == crate::value::HANDLE_TAG
                || !super::policy::gc_trace_known_off()
            {
                // `become` needs the target's tail-call support (not wasm32).
                #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
                {
                    become validated_parent_store_general(parent_user, slot_addr, child);
                }
                #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
                {
                    return validated_parent_store_general(parent_user, slot_addr, child);
                }
            }
            return;
        }
        let child_addr = crate::value::heap_ref_addr(child);
        if child_addr == 0
            || parent_user == 0
            || !super::barrier::incremental_mark_barrier_globally_idle()
            || !super::policy::gc_trace_known_off()
            || !barrier_remembering_armed()
        {
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            {
                become validated_parent_store_general(parent_user, slot_addr, child);
            }
            #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
            {
                return validated_parent_store_general(parent_user, slot_addr, child);
            }
        }
        let settled = super::barrier::paged_store_settled(
            parent_user as usize,
            slot_addr as usize,
            child_addr,
        );
        if settled == Some(true) {
            return;
        }
        // A page-heap parent has no block bitmap: the general entry.
        let bits = match settled {
            None => crate::arena::remembered_bits_for_old(parent_user as usize),
            Some(_) => None,
        };
        let Some(bits) = bits else {
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            {
                become validated_parent_store_general(parent_user, slot_addr, child);
            }
            #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
            {
                return validated_parent_store_general(parent_user, slot_addr, child);
            }
        };
        if unsafe { bits.is_recorded(slot_addr as usize) } {
            return;
        }
        $miss(
            parent_user as usize,
            slot_addr as usize,
            child_addr,
            bits.base(),
            bits.words(),
            bits.rs(),
        )
    }};
}

/// [`js_write_barrier_slot`] for a parent the caller has ALREADY validated:
/// `parent_user` is the raw (untagged) user pointer of a live, non-forwarded
/// GC object whose header the emitted code dereferenced a few instructions
/// earlier (`emit_parent_may_need_remembering_check` reads `gc_flags`).
///
/// Skips `decode_heap_addr(parent)` — a tag dispatch, an alignment/floor
/// test and a page-generation classification that `write_barrier_decoded_parent`
/// repeats one call later — and nothing else. For every parent that meets the
/// contract the two entries decide identically: a classified arena parent
/// reaches the same `barrier_parent_needs_remembering`, and an unregistered
/// (`gc_malloc`) parent, which `decode_heap_addr` would have turned into a
/// skip, is refused there instead because an inline slot never qualifies as
/// external. On a 5k-entity ECS frame the buckets' `push` stores were
/// classifying each old parent twice per command.
///
/// The body is the hit test only, a leaf: a store that leaves nothing to do
/// (a word that is no address, or a heap child stored into an old slot whose
/// remembered bit is already set, with no cycle, trace or escape probe owed)
/// returns without a call or a register save. So does a store into a page-heap
/// parent that owes nothing, or whose record is one bit
/// ([`paged_store_settled`](super::barrier::paged_store_settled)). A clear bit goes
/// straight to the remembered-set half; every other case takes
/// [`validated_parent_store_general`], the full barrier.
#[unsafe(no_mangle)]
pub extern "C" fn js_write_barrier_slot_validated_parent(
    parent_user: u64,
    slot_addr: u64,
    child: u64,
) {
    validated_parent_hit_test!(
        parent_user,
        slot_addr,
        child,
        super::barrier::old_arena_slot_unrecorded
    )
}

crate::cteval!(pure);
/// [`js_write_barrier_slot_validated_parent`] for an array ELEMENT store the
/// emitted code is about to make: the slot still holds the word the store
/// drops (the hole at `length` for an append), which the SATB half logs, and
/// nothing here reads the stored child back from it. `parent_user` is a live,
/// non-forwarded `GC_TYPE_ARRAY` and `slot_addr` one of its inline elements
/// below `capacity` (the push lowering,
/// `emit_write_barrier_slot_generation_tested`).
/// Such a slot is an in-body strong word of a parent with no rewrite hook
/// that is never a weak holder, which is everything
/// `slot_takes_remembered_bit` asks of the parent. So the insert for a clear
/// bit asks only the child's generation
/// ([`old_arena_array_slot_unrecorded`](super::barrier::old_arena_array_slot_unrecorded)).
/// The hit test and every other path are those of the validated-parent entry.
#[unsafe(no_mangle)]
pub extern "C" fn js_write_barrier_slot_array_element(
    parent_user: u64,
    slot_addr: u64,
    child: u64,
) {
    validated_parent_hit_test!(
        parent_user,
        slot_addr,
        child,
        super::barrier::old_arena_array_slot_unrecorded
    )
}

/// [`js_write_barrier_slot_validated_parent`] outside its hit test: the
/// shading prologue, the trace counters, the escape probe and the parent
/// paths. Out of line and cold, so their calls give the hit test no frame.
#[cold]
#[inline(never)]
extern "C" fn validated_parent_store_general(parent_user: u64, slot_addr: u64, child: u64) {
    let Some(child_addr) = barrier_child_prologue(child) else {
        return;
    };
    if !barrier_remembering_active() {
        return;
    }
    if parent_user == 0 {
        bump_write_barrier_trace_counter(BarrierTraceCounter::NonPointerParentSkips);
        return;
    }
    let external_slot = super::barrier::child_may_name_pointer_field(child);
    write_barrier_decoded_parent(
        parent_user as usize,
        slot_addr as usize,
        child_addr,
        external_slot,
    );
}

crate::cteval!(pure);
/// The GC obligations of a slot store that compiled code made inline, for a
/// value whose bits may carry a heap pointer (codegen gates the call on
/// `emit_may_carry_heap_pointer_check`): the parent takes the slot barrier
/// unless it is an arena object outside the old generation while no
/// incremental cycle is live ([`newborn_parent_needs_barrier`]). Out of line, so a store
/// site carries one call instead of the barrier gate.
///
/// GC leaf: no allocation, no collection, no user code.
///
/// # Safety
/// `parent_user` is the raw user pointer of a live, non-forwarded
/// `GC_TYPE_OBJECT` the caller just stored into at `slot_addr` (the
/// validated-parent contract of [`js_write_barrier_slot_validated_parent`]).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_slot_store_obligations(
    parent_user: u64,
    slot_addr: u64,
    value_bits: u64,
) {
    if !newborn_parent_needs_barrier(parent_user as usize) {
        return;
    }
    js_write_barrier_slot_validated_parent(parent_user, slot_addr, value_bits);
}

/// The write barriers of one literal birth: the `count` slots from `slots`
/// (the fields of the fresh object `parent_user`) were just stored, each
/// without its own barrier. Replays every store's barrier as
/// [`js_write_barrier_slot_validated_parent`] would have, in one call.
///
/// Bit `i` of `raw` (slots below 32) names a raw numeric lane: its bits are a
/// double, not a value, and owe no barrier. Every other slot holds a value
/// (or the hole of a slot its chunk stores later, which carries no pointer).
///
/// Same contract as the per-slot entry: `parent_user` is the raw user pointer
/// of a live, non-forwarded GC object whose header the emitted gate
/// (`emit_parent_may_need_remembering_check`) just read, and no collection
/// point lies between the stores and this call: shading and remembering after
/// the last store is what each per-slot barrier did after its own store.
#[unsafe(no_mangle)]
pub extern "C" fn js_write_barrier_birth_slots(parent_user: u64, slots: u64, count: u32, raw: u32) {
    if parent_user == 0 || slots == 0 {
        return;
    }
    let slots = slots as *mut u64;
    let count = count as usize;
    let mut start = 0;
    while start < count {
        if start < 32 && raw & (1 << start) != 0 {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < count && !(end < 32 && raw & (1 << end) != 0) {
            end += 1;
        }
        // SAFETY: `slots` addresses `count` fields of the live parent.
        let run = unsafe { slots.add(start) };
        super::barrier::replay_old_parent_slot_range(parent_user as usize, run, end - start);
        start = end;
    }
}

pub(super) fn write_barrier_slot_inner(
    parent: u64,
    slot_addr: usize,
    child: u64,
    external_slot: bool,
) {
    // Decode child first: primitive stores are the overwhelmingly common
    // case (every numeric array/field store) and need NEITHER the
    // incremental-mark probe (nothing to mark) NOR the remembered set (no
    // old→young edge) — so they must not pay the incremental barrier's
    // unconditional thread-local access, which dominated tight numeric store
    // loops (#6011: `ema[i] = <f64>` spent more time in this preamble than
    // in the store itself).
    let Some(child_addr) = barrier_child_prologue(child) else {
        return;
    };
    if !barrier_remembering_active() {
        return;
    }
    // Decode the parent — must be a NaN-boxed heap pointer.
    let parent_addr = decode_heap_addr(parent);
    if parent_addr == 0 {
        bump_write_barrier_trace_counter(BarrierTraceCounter::NonPointerParentSkips);
        return;
    }
    let external_slot = external_slot || super::barrier::child_may_name_pointer_field(child);
    write_barrier_decoded_parent(parent_addr, slot_addr, child_addr, external_slot);
}

/// The never-skippable half of the barrier: decode the stored child and shade
/// it for any in-progress incremental cycle. Returns the child's heap address,
/// or `None` when the store published no heap pointer at all (every numeric
/// array/field store — the #6011 fast path, which must stay the cheapest exit).
#[inline(always)]
pub(super) fn barrier_child_prologue(child: u64) -> Option<usize> {
    let child_addr = decode_heap_addr(child);
    bump_write_barrier_trace_counter(BarrierTraceCounter::Calls);
    if child_addr == 0 {
        // A native id names no heap object. Its store needs no offer either
        // (GCCONC slice 3): an id a slot held at the snapshot is logged when
        // that slot is overwritten (`satb_log_value` keeps HANDLE_TAG words)
        // and offered when the log drains.
        bump_write_barrier_trace_counter(BarrierTraceCounter::NonPointerChildSkips);
        return None;
    }
    // Pool and fetch ids are pointer-tagged words in the handle band. Their
    // store needs no offer (GCCONC slice 3): an id a slot held at the snapshot
    // is logged when that slot is overwritten (`satb_log_value` keeps
    // pointer-tagged words) and offered to its provider when the log drains;
    // an id born after the snapshot is never decided by the running trace
    // (both providers' young-id rule).
    Some(child_addr)
}

/// #7187: should this barrier call do remembered-set work at all?
///
/// Placed **after** [`barrier_child_prologue`] and **before** the parent
/// decode, in every entry point. Both halves of that placement are
/// load-bearing:
///
///   * After the prologue, so the #6011 fast path (any number stored into any
///     slot — the overwhelmingly common store) pays literally nothing new, and
///     so SATB/insertion shading for an in-progress incremental cycle is never
///     skipped. An incremental cycle implies a collection has run implies
///     armed, so this could not bite today; writing the order down keeps a
///     later refactor from hoisting the check above the shading.
///   * Before the parent decode, so the unarmed window also skips
///     `decode_heap_addr`'s raw-pointer arm — itself a
///     `classify_heap_generation` on the bare-`u64` entry point.
///
/// Cost once armed: one relaxed load of a `static` (`adrp`/`ldr`) plus a
/// perfectly-predicted, permanently-taken branch.
#[inline]
pub(super) fn barrier_remembering_active() -> bool {
    if barrier_remembering_armed() {
        return true;
    }
    bump_write_barrier_trace_counter(BarrierTraceCounter::UnarmedSkips);
    false
}

/// The runtime twin of codegen's `emit_parent_may_need_remembering_check`
/// (#7511): may a store into a **freshly allocated** GC parent be skipped
/// outright?
///
/// # Why this exists on the runtime side too
///
/// Every store emitted by the compiler is already gated this way — the
/// generated code reads the parent's `gc_flags` and, when the parent is an
/// arena object without `GC_FLAG_TENURED` *and* no incremental cycle is live
/// anywhere, jumps over the barrier call entirely. Runtime-Rust construction paths call
/// [`runtime_write_barrier_gc_slot`] unconditionally instead, so a native
/// header born in the nursery pays, per pointer slot: a page-map
/// classification for the malloc-parent probe, `barrier_child_prologue`, the
/// armed check, the dereferenceability test, the dirty-page-cache probe and a
/// second page-map classification in `barrier_parent_needs_remembering` —
/// all of which end at `ParentNotOldSkips` because the parent is young.
///
/// Measured on the segment-loop probe (region B, 60,000 reps, `sample`, main
/// thread): `js_regexp_new` constructs one `RegExp` per grapheme and its
/// barrier subtree — `runtime_write_barrier_gc_slot` /
/// `write_barrier_slot_decoded` / `write_barrier_decoded_parent` /
/// `mark_dirty_external_slot_page` / `remembered_child_needs_tracking` /
/// `classify_heap_generation_uncached` — is 739 of the 14,628 main-thread
/// samples, 32 % of that function's own subtree.
///
/// # Why it is sound
///
/// Exactly the two clauses the emitted gate uses, for exactly the two reasons
/// its doc comment gives:
///
///   * **`GC_FLAG_TENURED` clear and `GC_FLAG_ARENA` set** ⇒ the parent is an
///     arena object outside the old generation, which every minor reclaims or
///     traces, so no remembered-set entry can be owed. A parent with
///     `GC_FLAG_ARENA` clear is a malloc object, which owes the same entries
///     an old one does (`barrier::RememberingParent`): a large-capture
///     closure is born there, and skipping it left its young captures
///     unremembered. The flags are read LIVE at the store, not claimed
///     statically, because promotion can move an object under any static
///     proof (#7501) — a header that a collection promoted between its
///     allocation and this store reads TENURED here and takes the full
///     barrier.
///   * **While a cycle marks, too** (GCCONC slice 3, R-YOUNG-ROOT): such a
///     parent owes no SATB log, because the snapshot pause covered the young
///     space's contents (`barrier::shade_young_root_region`) and whatever is
///     stored into it later was born after the snapshot or read from the
///     snapshot graph. No insertion shading exists any more.
///
/// # Safety
///
/// Dereferences `parent_addr - GC_HEADER_SIZE`. The caller must pass a live,
/// non-forwarded GC user pointer it has just allocated (or otherwise
/// validated) — the same contract `emit_parent_may_need_remembering_check`
/// places on its caller.
#[inline]
pub(crate) unsafe fn newborn_parent_needs_barrier(parent_addr: usize) -> bool {
    parent_flags_may_need_remembering(
        (*super::layout::header_from_user_ptr(parent_addr as *const u8)).gc_flags,
    )
}

/// The header half of the #7511 parent gate, shared by the runtime twin above
/// and mirrored by codegen's `emit_parent_may_need_remembering_check`: a
/// parent may owe the remembered set an entry unless it is an arena object
/// that is not tenured. One mask and one compare:
/// `flags & (TENURED | ARENA) != ARENA`.
#[inline(always)]
pub(crate) const fn parent_flags_may_need_remembering(flags: u8) -> bool {
    flags & (GC_FLAG_TENURED | super::types::GC_FLAG_ARENA) != super::types::GC_FLAG_ARENA
}
