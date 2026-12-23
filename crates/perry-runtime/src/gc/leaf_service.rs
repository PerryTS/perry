//! Nonmoving collection of dedicated young pointer-free leaves, without the
//! remembered set.
//!
//! A young leaf has no outgoing edges, so every path to it ends in one final
//! edge, and each kind of final edge has its own evidence:
//!
//! * a precise root names it: the precise root visit, tested directly;
//! * an old or malloc parent received it: its own header's escape bit, set by
//!   the write barrier, the array-growth/birth replays and the remembered-set
//!   rebuilds (`leaf_escape`);
//! * a young small cell names it, reachable or not: a read-only census of the
//!   young small cells compares each declared slot value with leaf addresses.
//!
//! A leaf with none of the three is dead. Each kind is a superset of the real
//! edges, so the verdict is conservative: a dead referrer or an overwritten
//! slot only keeps a leaf one more collection (it is promoted flag-only and a
//! full frees it), never worse than births that were old before leaves were
//! young. Scratch belongs to this traversal; ownership is never a root and no
//! small cell is marked or moved.
use super::*;

struct InAlloc(u8);
impl Drop for InAlloc {
    fn drop(&mut self) {
        GC_FLAGS.with(|flags| flags.set((flags.get() & !GC_FLAG_IN_ALLOC) | self.0));
    }
}

/// The live verdict: leaves carrying `GC_FLAG_MARKED` for `finish`.
struct LeafVerdict {
    marked: Vec<*mut GcHeader>,
}

impl LeafVerdict {
    fn new() -> Self {
        Self { marked: Vec::new() }
    }
    #[inline]
    fn word(&mut self, bits: u64) {
        if (bits & crate::value::POINTER_MASK) as usize & (crate::arena::GENERATION_PAGE_SIZE - 1)
            == GC_HEADER_SIZE
        {
            if let Some(word) = decode_root_word(bits) {
                self.addr(word.addr());
            }
        }
    }
    #[inline]
    fn addr(&mut self, addr: usize) {
        if let Some(h) = crate::arena::exact_young_leaf_header(addr) {
            unsafe {
                if !crate::gc::mark_state::is_marked(h) {
                    crate::gc::mark_state::set_marked(h);
                    self.marked.push(h);
                }
            }
        }
    }
    /// Census of one young small cell: read-only, never dereferences a slot
    /// value and never follows a forwarding word.
    // Out of line: inlined, it changes its caller's code (see `repair_promoted_leaf_edges`).
    #[inline(never)]
    unsafe fn cell(&mut self, h: *mut GcHeader) {
        if (*h).gc_flags & GC_FLAG_FORWARDED != 0 {
            return;
        }
        if gc_type_rewrite_descriptor_kind((*h).obj_type) == GcRewriteDescriptorKind::Leaf {
            return;
        }
        visit_gc_rewrite_slots_shared::<false>(h, |slot| self.word(slot.read()));
    }
}

#[cfg(any(test, debug_assertions))]
mod oracle {
    //! The precise 012 service: roots + the remembered set + a young/bridge
    //! graph mark. Debug builds run it before every leaf verdict and require
    //! that every leaf it proves live is live in the real verdict.
    use super::*;

    struct PreciseTrace {
        ptrs: CopyingPointerSet,
        marked: Vec<*mut GcHeader>,
        work: Vec<*mut GcHeader>,
    }

    impl PreciseTrace {
        fn bits(&mut self, bits: u64) {
            if let Some(word) = decode_root_word(bits) {
                self.addr(word.addr());
            }
        }
        fn addr(&mut self, addr: usize) {
            let Some(ptr) = self.ptrs.classify(addr) else {
                return;
            };
            if matches!(ptr.kind, CopyingPointerKind::Old) {
                return;
            }
            unsafe {
                let h = ptr.header;
                if (*h).gc_flags & GC_FLAG_FORWARDED != 0 {
                    self.addr(forwarding_address(h) as usize);
                    return;
                }
                if crate::gc::mark_state::is_marked(h) {
                    return;
                }
                crate::gc::mark_state::set_marked(h);
                self.marked.push(h);
                if gc_type_rewrite_descriptor_kind((*h).obj_type) != GcRewriteDescriptorKind::Leaf {
                    self.work.push(h);
                }
            }
        }
        unsafe fn drain(&mut self) {
            while let Some(h) = self.work.pop() {
                visit_gc_rewrite_slots_inline::<false>(h, |slot| self.bits(slot.read()));
            }
        }
    }

    /// Addresses of the young leaves the precise service proves live. Clears
    /// every mark it set, so the real verdict starts from a clean heap.
    pub(super) fn live_leaves() -> Vec<usize> {
        MALLOC_STATE.with(|s| super::super::malloc::ensure_set_built(&mut s.borrow_mut()));
        let mut trace = PreciseTrace {
            ptrs: CopyingPointerSet::new(),
            marked: Vec::new(),
            work: Vec::new(),
        };
        visit_mutable_root_slots(|slot| unsafe {
            if let Some(word) = slot.pointer_word(slot.read()) {
                trace.addr(word.addr());
            }
        });
        let scanners = MUTABLE_ROOT_SCANNERS.with(|s| s.borrow().to_vec());
        {
            let mut mark = |v: f64| {
                if let Some(word) = decode_nanboxed_root_word(v.to_bits()) {
                    trace.addr(word.addr());
                }
            };
            let mut visitor = RuntimeRootVisitor::for_copy(&mut mark);
            visitor.young_scope = true;
            for entry in scanners {
                (entry.scanner)(&mut visitor);
            }
            visit_ffi_mutable_registered_roots_with_sources(&mut visitor, None);
        }
        let snapshot = remembered_dirty_snapshot::<false>();
        scan_remembered_dirty_slots_copying::<false>(&snapshot, None, |slot, _, _, _| unsafe {
            trace.bits(slot.read());
        });
        unsafe {
            super::super::image_cells::visit_leaf_service_roots(|bits| trace.bits(bits));
            trace.drain();
        }
        let leaves = trace
            .marked
            .iter()
            .filter(|&&h| {
                crate::arena::exact_young_leaf_header(h as usize + GC_HEADER_SIZE).is_some()
            })
            .map(|&h| h as usize)
            .collect();
        for &h in &trace.marked {
            unsafe { crate::gc::mark_state::clear_marked(h) };
        }
        leaves
    }
}

pub(super) fn collect() {
    // R-LIMIT-COUNTS-PROMOTION: the open full's limit, asked with what this
    // service can promote, before anything below holds the collector.
    super::minor_in_cycle::ask_limit_before_minor();
    // Must precede the root scan, and runs while allocation is still legal.
    super::roots::ensure_stack_maps_built();
    let _in_alloc = InAlloc(GC_FLAGS.with(|flags| {
        let previous = flags.get();
        flags.set(previous | GC_FLAG_IN_ALLOC);
        previous & GC_FLAG_IN_ALLOC
    }));
    // R-MINOR-IN-CYCLE (TRIGFULL1): inside an open budgeted full the young
    // leaves read live through the full's young TAMS; the service judges them
    // by its own verdict, and a leaf it promotes is live for the full. Dropped
    // last, after the retirement below.
    let _open_full = super::minor_in_cycle::enter_without_malloc_sweep();
    let _step = super::allocation_pacing::CollectorStepGuard::enter();
    let _change =
        super::heap_generation::HeapChange::begin(super::heap_generation::HeapChangeKind::Sweep);
    let pre_live = crate::arena::arena_live_allocated_bytes();
    let pre_from = crate::arena::arena_live_from_space_bytes();
    let pre_large = crate::arena::young_large_in_use_bytes();
    // Containers have outgoing edges this census cannot decide: their
    // presence selects the tracing minor (`gc_safepoint_moving_minor`).
    debug_assert!(!crate::arena::young_large_containers_exist());
    // Stores made before the barrier armed were never evidence-tested: the
    // arming rebuild applies the escape test to every old and malloc slot.
    super::barrier_arming::arm_and_reconstruct_remembered_set_if_unarmed::<false>();
    #[cfg(any(test, debug_assertions))]
    let precise = oracle::live_leaves();
    let mut verdict = LeafVerdict::new();
    visit_mutable_root_slots(|slot| unsafe {
        if let Some(word) = slot.pointer_word(slot.read()) {
            verdict.addr(word.addr());
        }
    });
    let scanners = MUTABLE_ROOT_SCANNERS.with(|s| s.borrow().to_vec());
    {
        let mut mark = |v: f64| {
            if let Some(word) = decode_nanboxed_root_word(v.to_bits()) {
                verdict.addr(word.addr());
            }
        };
        let mut visitor = RuntimeRootVisitor::for_copy(&mut mark);
        visitor.young_scope = true;
        for entry in scanners {
            (entry.scanner)(&mut visitor);
        }
        visit_ffi_mutable_registered_roots_with_sources(&mut visitor, None);
    }
    unsafe {
        super::image_cells::visit_leaf_service_roots(|bits| verdict.word(bits));
        let headers = crate::arena::for_each_young_small_header(|h| verdict.cell(h));
        let mut escaped = 0usize;
        for h in crate::arena::young_leaf_headers() {
            if super::leaf_escape::has_escaped(h) {
                escaped += 1;
                if !crate::gc::mark_state::is_marked(h) {
                    crate::gc::mark_state::set_marked(h);
                    verdict.marked.push(h);
                }
            }
        }
        #[cfg(any(test, debug_assertions))]
        for &leaf in &precise {
            let live = crate::gc::mark_state::is_marked(leaf as *const GcHeader);
            assert!(
                live,
                "leaf verdict dropped a leaf the precise service proves live: leaf {leaf:#x}"
            );
        }
        // A retired extent returns to the block pool and the next young
        // large of its size takes the same address: address-keyed side
        // tables drop the dead leaves now, while the verdict's marks read.
        if crate::arena::young_leaf_headers()
            .into_iter()
            .any(|h| !crate::gc::mark_state::is_marked_or_pinned(h))
        {
            super::dead_owner::prune_dead_owner_side_tables_leaf_service();
        }
        let stats = crate::arena::finish_copied_young_large(|_| {
            unreachable!("a leaf-only collection never runs with a young container")
        });
        super::policy::credit_promoted_bytes_to_old_baseline(
            pre_large.saturating_sub(stats.reusable_bytes),
        );
        crate::arena::record_arena_live_census(
            pre_live.saturating_sub(stats.reusable_bytes),
            Some(pre_from),
        );
        // Retirement unmaps or pools dead headers before this clear; only
        // marked survivors are present here, so every address remains valid.
        for &h in &verdict.marked {
            crate::gc::mark_state::clear_marked(h);
        }
        LEAF_SERVICES.with(|c| c.set(c.get() + 1));
        if gc_trace_enabled() {
            eprintln!(
                "[gc-leaf] census_headers={headers} escaped={escaped} live={} retired_bytes={}",
                verdict.marked.len(),
                stats.reusable_bytes
            );
        }
    }
    // No small reset/flip/age/adaptation, and the remembered set is untouched.
}

thread_local! {
    static LEAF_SERVICES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Leaf-only services this thread has run.
#[cfg(test)]
pub(crate) fn leaf_services_run() -> u64 {
    LEAF_SERVICES.with(|c| c.get())
}

/// New old parents must retain coverage for still-young leaves. The caller
/// already parses every promoted header. Whole-cell leaves/free cells incur
/// no outgoing scan; forwarded cells supply only their forwarding edge.
// Out of line, as before the shared decoder: once it shrank, inlining it into
// its caller re-allocated the caller's registers (finish_in_place_promotion's
// per-object loop, +3.6 Ir per promoted object on binary_trees).
#[inline(never)]
pub(crate) unsafe fn repair_promoted_leaf_edges(h: *mut GcHeader) {
    if !gc_type_is_arena_walkable((*h).obj_type) {
        return;
    }
    if gc_type_info((*h).obj_type)
        .is_some_and(|i| i.rewrite_descriptor_kind == GcRewriteDescriptorKind::Leaf)
    {
        return;
    }
    if (*h).gc_flags & GC_FLAG_FORWARDED != 0 {
        let mut sticky = StickyRememberedSet::default();
        remember_evacuated_old_to_young_slot(
            &mut sticky,
            h,
            (h as *mut u8).add(GC_HEADER_SIZE).cast(),
        );
        sticky.restore();
        return;
    }
    visit_gc_rewrite_slots_shared::<false>(h, |slot| {
        let bits = slot.read();
        if let Some(word) = decode_root_word(bits) {
            if barrier::remembered_child_needs_tracking(word.addr()) {
                let mut sticky = StickyRememberedSet::default();
                remember_mutable_old_to_young_slot(&mut sticky, h, slot);
                sticky.restore();
            }
        }
    });
}

/// A young large container a cycle promoted at its unchanged address owes
/// what a copied promotion owes: every slot naming a young or malloc child is
/// remembered (a young leaf child escapes). A growth stub supplies only its
/// forwarding edge. Weak target slots follow the evacuated-copy rule.
// Out of line: inlined, it changes its caller's code (see `repair_promoted_leaf_edges`).
#[inline(never)]
pub(crate) unsafe fn remember_promoted_large_container_into<const DIAGNOSTICS: bool>(
    sticky: &mut StickyRememberedSet,
    h: *mut GcHeader,
) {
    if (*h).gc_flags & GC_FLAG_FORWARDED != 0 {
        drop_freed_stub_target(h);
        remember_evacuated_old_to_young_slot(sticky, h, (h as *mut u8).add(GC_HEADER_SIZE).cast());
        return;
    }
    if crate::gc::gc_object_yields_no_child_slots(h) {
        return;
    }
    visit_gc_rewrite_slots_shared::<DIAGNOSTICS>(h, |slot| {
        if crate::weakref::is_weak_target_trace_slot(h, slot.slot)
            && (*h).obj_type != GC_TYPE_WEAK_STORAGE
        {
            return;
        }
        if DIAGNOSTICS {
            slot.record_layout_read()
        };
        remember_mutable_old_to_young_slot(sticky, h, slot);
    });
}

/// A growth stub this cycle leaves old names a live old array, a young one
/// its remembered bit covers, or nothing. The third case is a stub the trace
/// did not reach: it stays (a promoted block keeps its dead, a full keeps the
/// stubs of the recent blocks) while the cycle frees the young large array it
/// forwards to. That storage goes back to the block pool, and the next young
/// large array may be born at the same address: the word would then name an
/// object the stub never forwarded to. Runs after the cycle's young large
/// storage is finished, so a freed target no longer classifies. A stub the
/// trace reached marked its target, so its word is never dropped.
///
/// # Safety
/// `h` is a forwarded header on an arena page.
pub(crate) unsafe fn drop_freed_stub_target(h: *mut GcHeader) {
    #[cfg(test)]
    if KEEP_FREED_STUB_TARGET.with(std::cell::Cell::get) {
        return;
    }
    let target = forwarding_address(h) as usize;
    if crate::arena::classify_heap_generation(target) == crate::arena::HeapGeneration::Unknown {
        // GC_STORE_AUDIT(POINTER_FREE): null names no object.
        set_forwarding_address(h, std::ptr::null_mut());
    }
}

// Test twin: leave the freed address in the stub's word, as before the rule.
#[cfg(test)]
thread_local! {
    pub(crate) static KEEP_FREED_STUB_TARGET: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// R-STUB-SLOT, the mutator's half: array chain compression
/// (`array::forwarding`) rewrites the first stub's forwarding word to the
/// live head. An in-place promotion leaves the stubs of an Eden chain old and
/// a young-large head young, so an old stub's word can come to name a young
/// head it did not name before: remember that word exactly as the promotion
/// rebuild does for a forwarded header (`repair_promoted_leaf_edges`). A
/// young stub owes nothing; an old head needs no bit.
pub(crate) unsafe fn remember_rewritten_growth_stub(h: *mut GcHeader) {
    if !crate::arena::pointer_in_old_gen(h as usize + GC_HEADER_SIZE) {
        return;
    }
    let mut sticky = StickyRememberedSet::default();
    remember_evacuated_old_to_young_slot(&mut sticky, h, (h as *mut u8).add(GC_HEADER_SIZE).cast());
    sticky.restore();
}

/// [`remember_promoted_large_container_into`] for a cycle that keeps the
/// remembered set (a sweep): the entries are published at once.
pub(crate) unsafe fn remember_promoted_large_container(h: *mut GcHeader) {
    let mut sticky = StickyRememberedSet::default();
    remember_promoted_large_container_into::<false>(&mut sticky, h);
    sticky.restore();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc::tests::support::*;
    unsafe fn leaf() -> usize {
        let bytes = LARGE_OBJECT_THRESHOLD_BYTES + 8;
        let p = crate::arena::arena_alloc_gc(bytes, 8, GC_TYPE_STRING);
        p.write_bytes(0, bytes);
        p as usize
    }
    #[test]
    fn selective_trace_keeps_small_objects_and_remembered_edges() {
        std::thread::spawn(|| unsafe {
            let _guard = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let parent = crate::gc::tests::support::alloc_old_test_array(20_000).0;
            let small = crate::array::js_array_alloc(2);
            let live = leaf();
            let dead = leaf();
            crate::array::js_array_set_f64_extend(
                small,
                0,
                f64::from_bits(STRING_TAG | live as u64),
            );
            crate::array::js_array_set_f64_extend(
                parent,
                0,
                f64::from_bits(POINTER_TAG | small as u64),
            );
            js_shadow_slot_set(0, POINTER_TAG | parent as u64);
            let before = crate::arena::copying_from_space_in_use_bytes();
            let small_flags = (*header_from_user_ptr(small.cast())).gc_flags;
            assert!(remembered_set_size() > 0);
            collect();
            assert_eq!(
                crate::arena::classify_heap_space(dead),
                crate::arena::HeapSpace::Unknown
            );
            assert_eq!(
                crate::arena::classify_heap_generation(live),
                crate::arena::HeapGeneration::Old
            );
            assert_eq!(
                crate::array::js_array_get_f64(small, 0).to_bits() & POINTER_MASK,
                live as u64
            );
            assert_eq!(crate::arena::copying_from_space_in_use_bytes(), before);
            assert_eq!((*header_from_user_ptr(small.cast())).gc_flags, small_flags);
            assert!(
                remembered_set_size() > 0,
                "old to small coverage must survive"
            );
        })
        .join()
        .unwrap();
    }
    #[test]
    fn selected_leaf_payload_is_never_a_graph_edge() {
        std::thread::spawn(|| unsafe {
            let _guard = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let live = leaf();
            let dead = leaf();
            *(live as *mut u64) = STRING_TAG | dead as u64;
            js_shadow_slot_set(0, STRING_TAG | live as u64);
            collect();
            assert_eq!(
                crate::arena::classify_heap_space(dead),
                crate::arena::HeapSpace::Unknown
            );
            assert_eq!(
                crate::arena::classify_heap_generation(live),
                crate::arena::HeapGeneration::Old
            );
            assert_eq!(
                u8::from(crate::gc::mark_state::is_marked(header_from_user_ptr(
                    live as *const u8
                ))),
                0
            );
        })
        .join()
        .unwrap();
    }
    /// WEAKKEY2: the service retires dead leaf extents to the block pool, and
    /// the next young large of that size takes the same address back. An
    /// address-keyed side table must not outlive its leaf: a UTF-16 index
    /// checks only the lengths, so a reused address with equal lengths would
    /// read the dead string's checkpoints.
    #[test]
    fn a_dead_leaf_leaves_no_utf16_index_behind() {
        std::thread::spawn(|| {
            let _guard = CopyingNurseryTestGuard::new(1);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            gc_register_mutable_root_scanner(crate::string::scan_utf16_index_roots_mut);
            let text = "界🦀".repeat(4096);
            let live = crate::string::js_string_from_str(&text);
            let dead = crate::string::js_string_from_str(&text);
            assert!(crate::arena::exact_young_leaf_header(dead as usize).is_some());
            js_shadow_slot_set(0, STRING_TAG | live as u64);
            for s in [live, dead] {
                assert_eq!(crate::string::js_string_char_code_at(s, 767), 0xdd80 as f64);
            }
            collect();
            assert_eq!(
                crate::arena::classify_heap_space(dead as usize),
                crate::arena::HeapSpace::Unknown,
                "premise: the unrooted leaf is retired"
            );
            let entries = crate::string::test_utf16_index_entries();
            assert!(
                !entries.iter().any(|&(owner, _)| owner == dead as usize),
                "a retired leaf must not keep its UTF-16 index"
            );
            assert!(entries.iter().any(|&(owner, _)| owner == live as usize));
        })
        .join()
        .unwrap();
    }
}
