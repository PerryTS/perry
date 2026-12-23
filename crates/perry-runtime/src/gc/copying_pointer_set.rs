//! The copied minor's pointer classifier: what kind of heap location a
//! candidate address names, and the header plausibility test that backs it.
//!
//! A SIBLING of `copying.rs` rather than a child module so that the `super::`
//! paths in these bodies keep resolving to `gc` — this is pure code motion out
//! of a file at the 2000-line cap, not a re-scoping.

use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CopyingPointerKind {
    Eden,
    YoungLarge,
    FromSurvivor,
    ToSurvivor,
    Longlived,
    Old,
    Malloc,
    /// On a block this cycle is promoting whole, in place (#7742). Generation
    /// is already `Old` — so every barrier predicate reads old-gen semantics —
    /// but the object was young when the cycle began and therefore still owes
    /// the collector exactly one field scan.
    PromotedYoung,
}

#[derive(Clone, Copy)]
pub(crate) struct CopyingPointer {
    pub(crate) header: *mut GcHeader,
    pub(super) kind: CopyingPointerKind,
}

pub(crate) struct CopyingPointerSet {
    /// R-HEAP-CONTEXT: the identity of the heap's owner (the mutator thread
    /// that runs the minor), captured once. Classification compares region
    /// ownership with it instead of with the classifying thread.
    pub(super) owner: usize,
    pub(super) malloc_registry_available: Cell<bool>,
    pub(super) malloc_registry_empty_at_start: bool,
    pub(super) malloc_validation_lookups: Cell<usize>,
    pub(super) malloc_registry_rebuild_count_start: u64,
    /// This minor sweeps the malloc-tracked objects: one it leaves unmarked
    /// is freed by it (`oldgen::malloc_sweep_frees`), so weak references to
    /// it are cleared with it. Set once the cycle commits to copying.
    pub(super) malloc_swept: Cell<bool>,
    /// This minor traces its young set. False only for an untraced in-place
    /// promotion, whose marks mean nothing: no object dies in it
    /// (`gc::died_in_this_minor`). Set where the cycle decides.
    pub(super) traced: Cell<bool>,
}

impl CopyingPointerSet {
    pub(super) fn new() -> Self {
        let (malloc_registry_available, malloc_registry_empty_at_start) = MALLOC_STATE.with(|s| {
            let mut s = s.borrow_mut();
            // Moving-nursery mode (`PERRY_GC_MOVING_LOOP_POLLS`): eagerly build the
            // malloc registry so this copying minor can CLASSIFY malloc-tracked
            // objects and evacuate, instead of hitting
            // `MallocRegistryUnavailable` and falling back to a non-moving minor
            // (which reclaims ~nothing on reallocation-heavy async/Map/generator
            // code — measured: broad3 192 MiB / 100 fallbacks). The
            // O(malloc-objects) rebuild is paid back by the RSS win. Default
            // (non-moving) copied minors keep the lazy behavior — see
            // `ensure_set_built`'s "keep copied-minor from rebuilding" note.
            if super::gc_moving_loop_polls_enabled() && !s.objects.is_empty() {
                super::malloc::ensure_set_built(&mut s);
            }
            (s.malloc_registry_available(), s.objects.is_empty())
        });
        let malloc_registry_rebuild_count_start = MALLOC_REGISTRY_REBUILD_COUNT.with(|c| c.get());
        Self {
            owner: crate::tls_hot::thread_identity(),
            malloc_registry_available: Cell::new(malloc_registry_available),
            malloc_registry_empty_at_start,
            malloc_validation_lookups: Cell::new(0),
            malloc_registry_rebuild_count_start,
            malloc_swept: Cell::new(false),
            traced: Cell::new(true),
        }
    }

    /// [`super::died_in_this_minor`] for a pointer this set classified: the
    /// kind names the space, so no second page lookup is made.
    pub(crate) fn died_in_this_minor(&self, ptr: CopyingPointer) -> bool {
        let space = match ptr.kind {
            CopyingPointerKind::Eden | CopyingPointerKind::YoungLarge => {
                crate::arena::HeapSpace::NurseryEden
            }
            CopyingPointerKind::FromSurvivor => crate::arena::active_survivor_space(),
            CopyingPointerKind::PromotedYoung => crate::arena::HeapSpace::PromotedYoung,
            CopyingPointerKind::ToSurvivor
            | CopyingPointerKind::Longlived
            | CopyingPointerKind::Old
            | CopyingPointerKind::Malloc => return false,
        };
        #[cfg(test)]
        if super::dead_owner::died_sabotage::is(super::dead_owner::died_sabotage::MARK_IGNORED) {
            return true;
        }
        unsafe { super::died_in_this_minor(&*ptr.header, space, self.traced()) }
    }

    /// A weak target at `ptr` is collected by this minor: it died in it, or
    /// it is a malloc object this minor's malloc sweep frees (WEAKKEY2).
    pub(crate) fn weak_target_died(&self, ptr: CopyingPointer) -> bool {
        self.died_in_this_minor(ptr)
            || self.sweeps_malloc()
                && unsafe {
                    (*ptr.header).gc_flags & GC_FLAG_ARENA == 0
                        && crate::gc::malloc_sweep_frees(ptr.header)
                }
    }

    /// The classified cell at the end of `ptr`'s forwarding chain: the stubs
    /// of an array that grew and this minor's moves alike. A weak target is
    /// judged there, since a stub is never marked. A word that names nothing
    /// this set classifies ends the chain at its stub. `None`: `ptr` is not a
    /// cell of this heap.
    pub(crate) fn classify_current(&self, ptr: usize) -> Option<(usize, CopyingPointer)> {
        let mut current = ptr;
        let mut cp = self.classify(current)?;
        for _ in 0..64 {
            if unsafe { (*cp.header).gc_flags } & GC_FLAG_FORWARDED == 0 {
                break;
            }
            let next = unsafe { forwarding_address(cp.header) } as usize;
            if next == 0 || next == current {
                break;
            }
            let Some(next_cp) = self.classify(next) else {
                break;
            };
            current = next;
            cp = next_cp;
        }
        Some((current, cp))
    }

    /// See [`Self::traced`].
    #[inline]
    pub(crate) fn traced(&self) -> bool {
        self.traced.get()
    }

    /// See [`Self::malloc_swept`].
    #[inline]
    pub(crate) fn sweeps_malloc(&self) -> bool {
        self.malloc_swept.get()
    }

    #[inline]
    pub(crate) fn classify(&self, addr: usize) -> Option<CopyingPointer> {
        self.classify_arena(addr)
            .or_else(|| self.classify_malloc(addr))
    }

    #[inline]
    pub(super) fn classify_for_preflight(
        &self,
        addr: usize,
        possible_malloc: bool,
    ) -> Result<Option<CopyingPointer>, CopiedMinorFallbackReason> {
        if let Some(ptr) = self.classify_arena(addr) {
            return Ok(Some(ptr));
        }
        if possible_malloc && !self.malloc_registry_available.get() {
            // With no malloc-tracked objects, every non-arena candidate is
            // exactly rejectable without activating the lazy header registry.
            if self.malloc_registry_empty_at_start {
                return Ok(None);
            }
            return Err(CopiedMinorFallbackReason::MallocRegistryUnavailable);
        }
        Ok(self.classify_malloc(addr))
    }

    #[inline]
    pub(super) fn classify_arena(&self, addr: usize) -> Option<CopyingPointer> {
        self.classify_arena_inline(addr)
    }

    /// [`Self::classify`] inlined into its caller: the copying drain's mark
    /// (`CopyingNurseryCollector::mark_addr`), which classifies once per
    /// visited reference. Out of line, the call frame alone was a fifth of the
    /// classification. Same answer as `classify`, by construction.
    #[inline(always)]
    pub(super) fn classify_inline(&self, addr: usize) -> Option<CopyingPointer> {
        self.classify_arena_inline(addr)
            .or_else(|| self.classify_malloc(addr))
    }

    /// R-EXACT-EDGE: the classification of a word that carries a POINTER,
    /// STRING or BIGINT tag, when it names a young object this minor moves.
    ///
    /// A tagged word in a traced slot names an object start or a cell outside
    /// this heap: NaN-boxing produces no interior tagged pointer. So the
    /// guards `classify_inline` keeps against a fabricated header (type
    /// table, size bounds, the Map start bit, the range base) have nothing to
    /// reject, and two questions remain, both answered by the heap's own
    /// state: is the region owned by this heap and published as eden or as
    /// the from-survivor, and not a large extent; and does the header carry
    /// `GC_FLAG_ARENA` (a malloc-tracked cell can sit at an address a nursery
    /// range covers, #6179). `None` is not a verdict: every other word, and
    /// every raw word, is `classify_inline`'s to answer.
    #[inline(always)]
    pub(super) fn classify_exact_young(&self, addr: usize) -> Option<CopyingPointer> {
        #[cfg(not(test))]
        let space = crate::arena::classify_small_block_space_by(addr, self.owner)?;
        #[cfg(test)]
        let space = if exact_edge_sabotage::is(exact_edge_sabotage::LARGE_AS_EDEN) {
            crate::arena::classify_heap_storage_in_range_by(addr, self.owner)?.0
        } else {
            crate::arena::classify_small_block_space_by(addr, self.owner)?
        };
        let kind = match space {
            crate::arena::HeapSpace::NurseryEden => CopyingPointerKind::Eden,
            crate::arena::HeapSpace::Survivor0 | crate::arena::HeapSpace::Survivor1
                if space == crate::arena::active_survivor_space() =>
            {
                CopyingPointerKind::FromSurvivor
            }
            _ => return None,
        };
        let header = (addr - GC_HEADER_SIZE) as *mut GcHeader;
        #[cfg(not(test))]
        let arena = unsafe { (*header).gc_flags } & GC_FLAG_ARENA != 0;
        #[cfg(test)]
        let arena = unsafe { (*header).gc_flags } & GC_FLAG_ARENA != 0
            || exact_edge_sabotage::is(exact_edge_sabotage::SKIP_ARENA);
        if !arena {
            return None;
        }
        #[cfg(test)]
        exact_edge_sabotage::note_hit();
        #[cfg(test)]
        let cross_check = !exact_edge_sabotage::is(exact_edge_sabotage::UNCHECKED);
        #[cfg(all(not(test), debug_assertions))]
        let cross_check = true;
        #[cfg(any(test, debug_assertions))]
        if cross_check {
            self.assert_exact_is_full(addr, CopyingPointer { header, kind });
        }
        Some(CopyingPointer { header, kind })
    }

    /// The premise of [`Self::classify_exact_young`], re-derived: the full
    /// classifier names the same header and the same kind. Asked for every
    /// exact answer in test and debug builds, and by the diagnostic collector
    /// under `PERRY_GC_VERIFY_EVACUATION`.
    #[inline(never)]
    pub(super) fn assert_exact_is_full(&self, addr: usize, exact: CopyingPointer) {
        let full = self.classify_inline(addr);
        assert!(
            full.is_some_and(|full| full.header == exact.header && full.kind == exact.kind),
            "R-EXACT-EDGE: the exact classification of {addr:#x} ({:?}) differs from the \
             full classifier's ({:?})",
            exact.kind,
            full.map(|full| full.kind)
        );
    }

    #[inline(always)]
    fn classify_arena_inline(&self, addr: usize) -> Option<CopyingPointer> {
        if addr < GC_HEADER_SIZE {
            return None;
        }
        // ONE range lookup answers both classifications this needs. The header
        // sits `GC_HEADER_SIZE` below the user pointer and a block always
        // begins with a header, so a real object's header is on the same
        // registered range as its user pointer; `range_base` is the guard that
        // keeps a garbage candidate sitting at the very start of a range from
        // becoming a read of the unmapped page below it.
        let Some((space, range_base, object_starts, large_storage)) =
            crate::arena::classify_heap_storage_in_range_by(addr, self.owner)
        else {
            return None;
        };
        let header_addr = addr - GC_HEADER_SIZE;
        if header_addr < range_base {
            return None;
        }
        debug_assert_eq!(
            crate::arena::classify_heap_space(header_addr),
            space,
            "an object's header and user pointer must classify identically"
        );
        if !matches!(
            space,
            crate::arena::HeapSpace::NurseryEden
                | crate::arena::HeapSpace::Survivor0
                | crate::arena::HeapSpace::Survivor1
                | crate::arena::HeapSpace::Longlived
                | crate::arena::HeapSpace::Old
                | crate::arena::HeapSpace::PromotedYoung
        ) {
            return None;
        }
        let header = header_addr as *mut GcHeader;
        if unsafe { !plausible_gc_header(header, true) } {
            return None;
        }
        // An aligned interior pointer can only fabricate an arena type whose
        // numeric tag is itself 8-aligned. Map (8) is the sole such arena
        // type, and its rewrite descriptor follows an external entries
        // pointer. Require allocation-authored boundary evidence for that
        // dangerous arm. Other arena objects need no bitmap stamp, keeping
        // their allocation path to the bump and header stores alone.
        if unsafe { (*header).obj_type == crate::gc::GC_TYPE_MAP }
            && !crate::arena::arena_header_is_object_start(header_addr, range_base, object_starts)
        {
            return None;
        }
        // The two survivor-space readings are TLS loads, and Darwin has no
        // local-exec TLS — each is a real `_tlv_get_addr` call. Reading them
        // eagerly cost two per classified pointer on workloads that never touch
        // a survivor at all (`retain.ts` classifies Eden / PromotedYoung / Old
        // and nothing else). They can only ever answer `Survivor0`, `Survivor1`
        // or `Unknown`, and `space` is already narrowed to the six accepted
        // spaces, so hoisting the non-survivor arms above them changes no
        // verdict — it just stops paying for an answer the arm does not use.
        let kind = match space {
            crate::arena::HeapSpace::NurseryEden => {
                if large_storage {
                    // A young leaf extent holds one cell, header at the base;
                    // an interior address is payload, never a reference.
                    if header_addr != range_base {
                        return None;
                    }
                    CopyingPointerKind::YoungLarge
                } else {
                    CopyingPointerKind::Eden
                }
            }
            crate::arena::HeapSpace::PromotedYoung => CopyingPointerKind::PromotedYoung,
            crate::arena::HeapSpace::Longlived => CopyingPointerKind::Longlived,
            crate::arena::HeapSpace::Old => CopyingPointerKind::Old,
            s if s == crate::arena::active_survivor_space() => CopyingPointerKind::FromSurvivor,
            s if s == crate::arena::inactive_survivor_space() => CopyingPointerKind::ToSurvivor,
            _ => return None,
        };
        Some(CopyingPointer { header, kind })
    }

    #[inline]
    pub(super) fn classify_malloc(&self, addr: usize) -> Option<CopyingPointer> {
        if addr < GC_HEADER_SIZE || !self.malloc_registry_available.get() {
            return None;
        }
        let header = unsafe { header_from_user_ptr(addr as *const u8) };
        self.malloc_validation_lookups
            .set(self.malloc_validation_lookups.get().saturating_add(1));
        MALLOC_STATE.with(|s| {
            let mut s = s.borrow_mut();
            if !s.set.contains(&(header as usize)) {
                s.record_copied_minor_validation_lookup(None);
                return None;
            }
            let obj_type =
                unsafe { plausible_gc_header(header, false).then_some((*header).obj_type) };
            s.record_copied_minor_validation_lookup(obj_type);
            obj_type.map(|_| CopyingPointer {
                header,
                kind: CopyingPointerKind::Malloc,
            })
        })
    }

    #[inline]
    pub(super) fn raw_pointer_candidate(bits: u64) -> bool {
        (0x1000..=POINTER_MASK).contains(&bits) && bits & 0x7 == 0
    }

    #[inline]
    pub(super) fn decode_bits(&self, bits: u64) -> Option<(usize, bool, u64)> {
        let tag = bits & TAG_MASK;
        if tag == POINTER_TAG || tag == STRING_TAG || tag == BIGINT_TAG {
            let addr = (bits & POINTER_MASK) as usize;
            return (addr != 0).then_some((addr, true, tag));
        }
        if tag >= 0x7FF8_0000_0000_0000 {
            return None;
        }
        if !Self::raw_pointer_candidate(bits) {
            return None;
        }
        let addr = bits as usize;
        self.classify(addr).map(|_| (addr, false, 0))
    }

    #[inline]
    pub(super) fn decode_bits_for_preflight(
        &self,
        bits: u64,
    ) -> Result<Option<(usize, CopyingPointer)>, CopiedMinorFallbackReason> {
        let tag = bits & TAG_MASK;
        if tag == POINTER_TAG || tag == STRING_TAG || tag == BIGINT_TAG {
            let addr = (bits & POINTER_MASK) as usize;
            if addr == 0 {
                return Ok(None);
            }
            return self
                .classify_for_preflight(addr, true)
                .map(|ptr| ptr.map(|ptr| (addr, ptr)));
        }
        if tag >= 0x7FF8_0000_0000_0000 || !Self::raw_pointer_candidate(bits) {
            return Ok(None);
        }
        let addr = bits as usize;
        self.classify_for_preflight(addr, true)
            .map(|ptr| ptr.map(|ptr| (addr, ptr)))
    }

    #[inline]
    pub(super) fn malloc_validation_lookups(&self) -> usize {
        self.malloc_validation_lookups.get()
    }

    #[inline]
    pub(super) fn malloc_registry_rebuilds(&self) -> u64 {
        MALLOC_REGISTRY_REBUILD_COUNT.with(|c| {
            c.get()
                .saturating_sub(self.malloc_registry_rebuild_count_start)
        })
    }
}

/// Test-only sabotage and a hit counter for R-EXACT-EDGE
/// (`CopyingPointerSet::classify_exact_young`). Witness: `gc::tests::exact_edge`.
#[cfg(test)]
pub(crate) mod exact_edge_sabotage {
    use std::cell::Cell;

    /// The header's `GC_FLAG_ARENA` is not asked.
    pub(crate) const SKIP_ARENA: u8 = 1;
    /// A large extent published as eden answers as an eden block.
    pub(crate) const LARGE_AS_EDEN: u8 = 2;
    /// Raw words are offered to the exact classification too.
    pub(crate) const RAW_FAST: u8 = 4;
    /// The cross-check against the full classifier is off, so a sabotaged
    /// answer reaches the mark.
    pub(crate) const UNCHECKED: u8 = 8;

    thread_local! {
        static MODE: Cell<u8> = const { Cell::new(0) };
        static HITS: Cell<u64> = const { Cell::new(0) };
    }

    pub(crate) fn is(what: u8) -> bool {
        MODE.with(|m| m.get() & what != 0)
    }

    pub(super) fn note_hit() {
        HITS.with(|h| h.set(h.get() + 1));
    }

    /// Exact classifications answered on this thread so far.
    pub(crate) fn hits() -> u64 {
        HITS.with(|h| h.get())
    }

    pub(crate) struct Guard(u8);

    impl Guard {
        pub(crate) fn arm(what: u8) -> Self {
            Self(MODE.with(|m| m.replace(m.get() | what)))
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            MODE.with(|m| m.set(self.0));
        }
    }
}

pub(super) unsafe fn plausible_gc_header(header: *mut GcHeader, arena: bool) -> bool {
    if header.is_null() {
        return false;
    }
    let obj_type = (*header).obj_type;
    let info = match gc_type_info(obj_type) {
        Some(info) => info,
        None => return false,
    };
    // A multiple-of-eight malloc-only type tag (currently NativePodView = 16)
    // can appear in aligned payload bytes too. It can never be a legitimate
    // arena header, so reject it before descriptor dispatch rather than
    // expanding the exact-start set beyond the one arena-resident risky type.
    if arena && matches!(info.allocation_policy, GcAllocationPolicy::Malloc) {
        return false;
    }
    let size = (*header).size as usize;
    if size < GC_HEADER_SIZE || size as u64 > (1u64 << 34) {
        return false;
    }
    // Fixed-layout types have a known, constant total allocation size
    // (header + payload). A fabricated header — produced when
    // `classify_arena` reads an interior arena pointer's preceding bytes
    // as a `GcHeader` — supplies a `size` of ~1024 (the top 32 bits of an
    // arena address near 0x400_0000_0000), which can never equal the real
    // total. This rejects the fabricated-Map corruption path at its
    // source: the only descriptor arm that derives a slot base from a
    // payload word is `GcRewriteDescriptorKind::Map` (`(*map).entries`),
    // and GC_TYPE_MAP (8) is the only valid type ID that is a multiple of
    // 8, so it is the only one an 8-aligned interior pointer can
    // fabricate.
    //
    // The invariant "GcHeader.size == fixed_total" holds for every
    // arena-allocated Map/Set because:
    //   * The nursery bump-allocator sets `size = total` (allocators.rs).
    //   * The old-gen allocator uses exact-match free-list reuse and
    //     also sets `size = total`.
    //   * The nursery free-list reuse path is inert —
    //     `hot_arena_free_list` is never populated — so the branch that
    //     would retain a stale larger `size` is dead code. That path is
    //     also fixed to set `size = total` for safety.
    if let Some(fixed_total) = fixed_layout_total_size(info) {
        if size != fixed_total {
            return false;
        }
    }
    let is_arena = (*header).gc_flags & GC_FLAG_ARENA != 0;
    is_arena == arena
}

/// Total allocation size (GcHeader + payload) for types whose payload
/// layout is fixed regardless of content. `None` for variable-size types
/// (arrays, objects, strings, closures, …) whose `size` field reflects
/// runtime content and cannot be checked against a constant.
///
/// Used by `plausible_gc_header` to reject fabricated headers: an
/// interior arena pointer read as a `GcHeader` yields a `size` of
/// ~1024 (the top 32 bits of the address), which never matches the
/// fixed total.
fn fixed_layout_total_size(info: &GcTypeInfo) -> Option<usize> {
    match info.type_id {
        crate::gc::GC_TYPE_MAP => Some(
            (GC_HEADER_SIZE + std::mem::size_of::<crate::map::MapHeader>()).next_multiple_of(8),
        ),
        crate::gc::GC_TYPE_SET => Some(
            (GC_HEADER_SIZE + std::mem::size_of::<crate::set::SetHeader>()).next_multiple_of(8),
        ),
        _ => None,
    }
}
