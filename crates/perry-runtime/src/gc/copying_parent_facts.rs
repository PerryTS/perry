//! The per-parent weak-holder fact the copying minor's slot visit reads, the
//! slot visit itself, and its single decode of the visited word. Split out of
//! `gc/copying.rs` for the 2000-line lint.

use super::*;

/// Is this parent one of the weak-holder classes whose weak slots the copying
/// minor must not evacuate through?
///
/// The question is a property of the PARENT's class, but the collector asked
/// the per-SLOT question (`weakref::is_weak_target_trace_slot`) for every slot
/// of every object — an out-of-line call that re-reads `obj_type` and
/// `class_id` and then rejects on class. #10182 gave the full mark the
/// per-object read (`gc/trace.rs`); the copying minor never got it.
///
/// Read LAZILY by the callers: once per object is right only for objects that
/// actually have a slot to visit. See `scan_object_fields`.
///
/// Null-safe: `is_weak_holder_header` answers false for a null header, which
/// is the same answer the per-slot question gave.
#[inline]
pub(super) unsafe fn weak_holder_fact(header: *mut GcHeader) -> bool {
    #[cfg(test)]
    if copy_hoist_sabotage::forgetting_weak() {
        return false;
    }
    crate::weakref::is_weak_holder_header(header)
}

/// `barrier_parent_needs_remembering`, decided once per traced object instead
/// of once per slot.
///
/// The predicate reads only the parent's address and header, which do not
/// change while that object's slots are visited (the visit moves CHILDREN).
/// `skip_remembering` — a per-cycle proof that no entry can be created —
/// folds into `Never`, so a whole-block promoting cycle classifies no parent
/// at all.
///
/// A malloc parent is `Always`: its slots all lie outside the old arena, so
/// a per-slot `external` test could only answer yes.
///
/// Witness: `gc::tests::copy_slot_hoists::the_per_object_remembering_fact_*`,
/// which checks it against `barrier_parent_needs_remembering` itself, with a
/// sabotaged twin that must disagree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ParentRemembering {
    Never,
    Always,
}

impl ParentRemembering {
    #[inline]
    pub(super) unsafe fn of(parent_header: *mut GcHeader, skip_remembering: bool) -> Self {
        if parent_header.is_null() || skip_remembering {
            return Self::Never;
        }
        let parent = (parent_header as *mut u8).add(GC_HEADER_SIZE) as usize;
        #[cfg(test)]
        if copy_hoist_sabotage::forgetting_remembering() {
            return Self::Never;
        }
        if super::barrier::barrier_parent_needs_remembering(parent) {
            Self::Always
        } else {
            Self::Never
        }
    }

    #[inline(always)]
    pub(super) fn for_slot(self, _slot: GcMutableSlot) -> bool {
        self == Self::Always
    }
}

/// Test-only sabotage for [`weak_holder_fact`]: forgetting the per-object fact
/// must change what the collector does, or the hoist is documentation
/// (CLAUDE.md, a gate that cannot fail). Its witness is
/// `gc::tests::copy_slot_hoists`.
#[cfg(test)]
pub(crate) mod copy_hoist_sabotage {
    use std::cell::Cell;

    thread_local! {
        static FORGET_WEAK: Cell<bool> = const { Cell::new(false) };
        static FORGET_REMEMBERING: Cell<bool> = const { Cell::new(false) };
    }

    #[inline]
    pub(crate) fn forgetting_weak() -> bool {
        FORGET_WEAK.with(Cell::get)
    }

    /// `ParentRemembering::of` answers `Never` for every parent.
    #[inline]
    pub(crate) fn forgetting_remembering() -> bool {
        FORGET_REMEMBERING.with(Cell::get)
    }

    pub(crate) struct RememberingGuard(bool);

    impl RememberingGuard {
        pub(crate) fn arm() -> Self {
            Self(FORGET_REMEMBERING.with(|s| s.replace(true)))
        }
    }

    impl Drop for RememberingGuard {
        fn drop(&mut self) {
            FORGET_REMEMBERING.with(|s| s.set(self.0));
        }
    }

    pub(crate) struct WeakGuard(bool);

    impl WeakGuard {
        pub(crate) fn arm() -> Self {
            Self(FORGET_WEAK.with(|s| s.replace(true)))
        }
    }

    impl Drop for WeakGuard {
        fn drop(&mut self) {
            FORGET_WEAK.with(|s| s.set(self.0));
        }
    }
}

/// Test-only sabotage for the single decode per slot visit
/// (`visit_value_bits_child`). Witness: `gc::tests::copy_slot_decode`.
#[cfg(test)]
pub(crate) mod copy_decode_sabotage {
    use std::cell::Cell;

    /// The validated raw word is dropped instead of marked.
    pub(crate) const RAW_MARK: u8 = 1;
    /// The remembering arm loses the child the visit decoded.
    pub(crate) const CHILD: u8 = 2;

    thread_local! {
        static FORGET: Cell<u8> = const { Cell::new(0) };
    }

    pub(crate) fn forgetting(what: u8) -> bool {
        FORGET.with(|f| f.get() & what != 0)
    }

    pub(crate) struct Guard(u8);

    impl Guard {
        pub(crate) fn arm(what: u8) -> Self {
            Self(FORGET.with(|f| f.replace(f.get() | what)))
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            FORGET.with(|f| f.set(self.0));
        }
    }
}

/// The remembering arm's child for a word the visit rejected: the one
/// `decode_heap_addr` sees, which is what `remember_evacuated_old_to_young_slot`
/// (the coverage walk and its cross-check) decodes (#11353). NaN-boxed
/// non-pointers and ordinary doubles leave on its tag and high-bit tests.
#[inline(always)]
fn unvalidated_child(bits: u64) -> Option<usize> {
    let addr = super::barrier::decode_heap_addr(bits);
    (addr != 0).then_some(addr)
}

/// R-LEAF-NO-SCAN (MINORCOST1 S1): would the copying drain's scan of this
/// ordinary object visit no slot that this minor does not visit anyway, and
/// make no note? The header and object half is here; the shape record's half
/// is [`ShapeRecord::holds_no_minor_edge`](crate::object::shapes::ShapeRecordRef::holds_no_minor_edge).
/// Everything is read from the object's own header, meta word and shape
/// record: nothing is stored.
///
/// * not forwarded, not an arguments object (its tail is counted from the
///   header size, not the record);
/// * `meta` null (no meta edge), not a weak holder;
/// * the record: a pointer-free payload, no evaluation holder, and a keys edge
///   the shape table roots with the old-carrier note a no-op.
///
/// The [[Prototype]] edge needs no visit in a minor: every prototype word that
/// names a young object is in the young log the minor roots from (the
/// `static_scan` precedent, checked per leaf below in test and debug builds).
#[inline(always)]
unsafe fn object_is_minor_leaf(header: *mut GcHeader, copy_young: bool) -> bool {
    if (*header).gc_flags & GC_FLAG_FORWARDED != 0
        || (*header)._reserved & crate::gc::OBJ_FLAG_ARGUMENTS != 0
    {
        return false;
    }
    let obj = (header as *mut u8).add(GC_HEADER_SIZE) as *const crate::object::ObjectHeader;
    if !(*obj).meta.is_null()
        || matches!(
            (*obj).class_id,
            crate::weakref::CLASS_ID_WEAKREF | crate::weakref::CLASS_ID_FINALIZATION_RECORD
        )
    {
        return false;
    }
    crate::object::shapes::object_shape_record(obj)
        .is_some_and(|record| record.holds_no_minor_edge(copy_young))
}

/// The leaf decision is checked, not trusted: in test and debug builds every
/// object left unqueued is enumerated by the generic walk, which must find
/// nothing the minor does not already cover, and the old-carrier note it
/// would have made must be a no-op.
#[cfg(any(test, debug_assertions))]
unsafe fn assert_minor_leaf_has_no_edge(header: *mut GcHeader, copy_young: bool) {
    let obj = (header as *mut u8).add(GC_HEADER_SIZE) as *const crate::object::ObjectHeader;
    let record = crate::object::shapes::object_shape_record(obj);
    let in_nursery = crate::arena::pointer_in_nursery(obj as usize);
    assert!(
        !copy_young || in_nursery,
        "copying_leaf: a copy said to stay young is not in the nursery (header {header:p})"
    );
    assert!(
        !super::full_trace::full_trace_active(),
        "copying_leaf: a leaf was skipped inside a full trace (header {header:p})"
    );
    // Asked before the generic walk below, which would make the note itself.
    assert!(
        in_nursery || crate::object::shapes::old_generation_carrier_already_noted(record),
        "copying_leaf: skipping header {header:p} loses its old-carrier note"
    );
    let keys_edge = crate::object::gc_shape_keys_edge_slot(record);
    let keys_rooted = record.is_some_and(|r| r.keys_rooted_by_minor_table());
    let prototype_edge = crate::object::gc_shape_prototype_edge_slot(record, false);
    let mut lost = Vec::new();
    visit_gc_rewrite_slots::<false>(header, |slot| {
        let address = slot.slot as usize;
        if Some(address) == keys_edge.map(|w| w as usize) {
            if !keys_rooted
                && crate::gc::young_log::addr_is_minor_collectible(unsafe {
                    *(address as *const u64) as usize
                })
            {
                lost.push(("keys", address));
            }
        } else if Some(address) == prototype_edge.map(|w| w as usize) {
            if !crate::object::shapes::prototype_word_rooted_by_minor(address as *mut u64) {
                lost.push(("prototype", address));
            }
        } else {
            lost.push(("slot", address));
        }
    });
    assert!(
        lost.is_empty(),
        "copying_leaf: header {header:p} was left unqueued as a leaf, but the generic walk \
         finds edges the minor would not visit: {lost:x?}"
    );
}

impl<const PAR: bool> CopyingNurseryCollector<PAR> {
    /// A canonical leaf has no rewrite slots. Keep it in the survivor/mark
    /// lists (which clear its mark and account for survival), but do not build
    /// an empty descriptor walk in the drain. Young forwarding hops are
    /// resolved by the mark/move entry points; any other forwarded header
    /// retains its previous queueing obligation.
    ///
    /// An ordinary object is a leaf by [`object_is_minor_leaf`] (R-LEAF-NO-SCAN);
    /// `copy_young` says the object is a copy this minor just placed in
    /// to-survivor space, still in the nursery.
    #[inline(always)]
    pub(super) unsafe fn queue_child_scan<const DIAGNOSTICS: bool>(
        &mut self,
        header: *mut GcHeader,
        copy_young: bool,
    ) {
        if crate::gc_type_is_object!((*header).obj_type)
            && self.heap.skip_leaves
            && object_is_minor_leaf(header, copy_young)
        {
            #[cfg(test)]
            let cross_check = !leaf_cross_check::disabled();
            #[cfg(all(not(test), debug_assertions))]
            let cross_check = true;
            #[cfg(any(test, debug_assertions))]
            if cross_check {
                assert_minor_leaf_has_no_edge(header, copy_young);
            }
            return;
        }
        if (*header).gc_flags & GC_FLAG_FORWARDED != 0
            || (gc_type_rewrite_descriptor_kind((*header).obj_type)
                != GcRewriteDescriptorKind::Leaf
                && !gc_object_yields_no_child_slots(header))
        {
            self.worklist.push(header);
            if let Some(d) = self.survival.as_mut().filter(|_| DIAGNOSTICS) {
                d.note_worklist_push();
            }
        }
    }

    /// A producer already decoded this root's encoding. Reuse that word,
    /// retaining the mixed shadow ABI's aligned-address admission and the
    /// same pointer classifier/mark before re-encoding a moved address.
    #[inline]
    pub(super) fn visit_root_word<const DIAGNOSTICS: bool>(
        &mut self,
        word: RootWord,
    ) -> Option<u64> {
        let addr = word.addr();
        if matches!(word, RootWord::Bare { .. })
            && !CopyingPointerSet::raw_pointer_candidate(addr as u64)
        {
            return None;
        }
        let new_addr = self.mark_addr::<DIAGNOSTICS>(addr)?;
        (new_addr != addr).then(|| word.encode(new_addr))
    }

    /// Decode, classify and mark one value word ONCE: the child's address as
    /// the word reads after this visit, the word's new bits if the child
    /// moved, and whether the word was raw. `None` is exactly
    /// `CopyingPointerSet::decode_bits`'s `None`: not a heap reference.
    ///
    /// A raw word is classified once: the validating classification is the one the mark uses.
    /// Every traced shaped object visits its shape record's `keys` word, a raw address, so a
    /// second classification would cost a page-table probe and header read per traced object.
    /// The memo is consulted after it.
    ///
    /// Always inlined: out of line, the extra frame and the by-memory return
    /// of the triple cost as much as the classification it saves.
    #[inline(always)]
    pub(super) fn visit_value_bits_child<const DIAGNOSTICS: bool>(
        &mut self,
        bits: u64,
    ) -> Option<(usize, Option<u64>, bool)> {
        let tag = bits & TAG_MASK;
        if tag == POINTER_TAG || tag == STRING_TAG || tag == BIGINT_TAG {
            let addr = (bits & POINTER_MASK) as usize;
            if addr == 0 {
                return None;
            }
            // An unclassifiable NaN-boxed word is still a reference to the
            // remembering arm, which never classified NaN-boxed words.
            // R-EXACT-EDGE: a tagged word names an object start, so a young
            // child this minor moves is classified from its region and its
            // ARENA flag alone. Everything else is the full classifier's.
            let marked = match self.heap.ptrs.classify_exact_young(addr) {
                Some(ptr) => {
                    if DIAGNOSTICS && self.heap.verify_exact_edges {
                        self.heap.ptrs.assert_exact_is_full(addr, ptr);
                    }
                    Some(self.mark_classified_addr::<DIAGNOSTICS>(addr, ptr))
                }
                None => self.mark_addr::<DIAGNOSTICS>(addr),
            };
            return Some(match marked {
                Some(new_addr) if new_addr != addr => {
                    let new_bits = tag | (new_addr as u64 & POINTER_MASK);
                    ((new_bits & POINTER_MASK) as usize, Some(new_bits), false)
                }
                _ => (addr, None, false),
            });
        }
        if tag >= 0x7FF8_0000_0000_0000 || !CopyingPointerSet::raw_pointer_candidate(bits) {
            return None;
        }
        let addr = bits as usize;
        // The memo holds only an address that CLASSIFIED this cycle, and a
        // classification cannot change within a cycle: its page range stays
        // registered until the from-space reset after the last trace, and the
        // header fields `plausible_gc_header` reads are not ones forwarding
        // rewrites. So a raw word naming the memo is validated already — the
        // per-object shape `keys` word hits this on every shaped receiver
        // (#11549). Test and debug builds re-derive the premise.
        if let Some(new_addr) = self.memo_hit(addr) {
            #[cfg(test)]
            if copy_decode_sabotage::forgetting(copy_decode_sabotage::RAW_MARK) {
                return None;
            }
            #[cfg(any(test, debug_assertions))]
            assert!(
                self.heap.ptrs.classify(addr).is_some(),
                "a memoized raw address stopped classifying mid-cycle: {addr:#x}"
            );
            return Some((
                new_addr,
                (new_addr != addr).then_some(new_addr as u64),
                true,
            ));
        }
        #[cfg(not(test))]
        let ptr = self.heap.ptrs.classify_inline(addr)?;
        // A raw word can be an interior address: only the full classifier
        // may answer it. The sabotaged twin offers it to the exact one.
        #[cfg(test)]
        let ptr = {
            use super::copying_pointer_set::exact_edge_sabotage as sabotage;
            let exact = if sabotage::is(sabotage::RAW_FAST) {
                self.heap.ptrs.classify_exact_young(addr)
            } else {
                None
            };
            match exact {
                Some(ptr) => ptr,
                None => self.heap.ptrs.classify_inline(addr)?,
            }
        };
        #[cfg(test)]
        if copy_decode_sabotage::forgetting(copy_decode_sabotage::RAW_MARK) {
            return None;
        }
        let new_addr = self.mark_classified_addr::<DIAGNOSTICS>(addr, ptr);
        Some((
            new_addr,
            (new_addr != addr).then_some(new_addr as u64),
            true,
        ))
    }

    /// The remembering arm's one remaining re-decode: a raw word that moved.
    /// Out of line so the rare case does not grow the slot visit it sits in.
    #[inline(never)]
    fn revalidate_moved_raw(&self, bits: u64) -> Option<usize> {
        self.heap.ptrs.decode_bits(bits).map(|(addr, _, _)| addr)
    }

    /// The dirty scan has already admitted an old or malloc parent and
    /// filtered weak targets. Reuse those facts instead of reclassifying the
    /// same parent and its weak-holder class for every slot.
    pub(super) unsafe fn visit_remembered_slot<const DIAGNOSTICS: bool>(
        &mut self,
        slot: GcMutableSlot,
        parent_header: *mut GcHeader,
        external: bool,
    ) {
        debug_assert!(!parent_header.is_null());
        #[cfg(test)]
        {
            assert!(barrier_parent_needs_remembering(
                (parent_header as *mut u8).add(GC_HEADER_SIZE) as usize
            ));
            assert!(!crate::weakref::is_weak_target_trace_slot(
                parent_header,
                slot.slot
            ));
        }
        let skip = self.heap.skip_remembering;
        self.visit_slot_core::<DIAGNOSTICS>(
            slot,
            parent_header,
            false,
            move || !skip,
            move || external,
        );
    }

    /// A recorded old in-body slot (`arena::remembered_slots`), its bit already
    /// taken by the walk: copy or forward the child, rewrite the word, and set
    /// the bit again only while the word still names a child a minor must
    /// keep (a nursery survivor or a tracked malloc object). A word that now
    /// holds a number, an old object or a tenured child loses its bit here.
    /// A bit is set only for a strong slot of a hook-free parent, so the visit
    /// needs no owner.
    pub(super) unsafe fn visit_remembered_bit_slot<const DIAGNOSTICS: bool>(
        &mut self,
        bits: crate::arena::RememberedBits,
        slot: *mut u64,
    ) {
        let slot = GcMutableSlot::new(slot, None);
        let word = slot.read();
        let visited = self.visit_value_bits_child::<DIAGNOSTICS>(word);
        if let Some((_, Some(new_bits), _)) = visited {
            slot.write(new_bits);
        }
        if self.heap.skip_remembering {
            return;
        }
        let child = match visited {
            Some((_, Some(new_bits), true)) => self.revalidate_moved_raw(new_bits),
            None => unvalidated_child(slot.read()),
            other => other.map(|(addr, _, _)| addr).filter(|&addr| addr != 0),
        };
        #[cfg(test)]
        let child =
            child.filter(|_| !copy_decode_sabotage::forgetting(copy_decode_sabotage::CHILD));
        if let Some(child_addr) = child {
            if crate::gc::barrier::remembered_child_needs_tracking(child_addr) {
                bits.set(slot.slot as usize);
            }
        }
    }

    /// A slot of a remembered realm-image cell (`gc::image_cells`): a root.
    /// The child is copied and the slot rewritten; nothing is re-remembered,
    /// because the image's set keeps the cell for its whole life.
    pub(super) unsafe fn visit_image_root_slot<const DIAGNOSTICS: bool>(
        &mut self,
        slot: GcMutableSlot,
        parent_header: *mut GcHeader,
    ) {
        self.visit_slot_core::<DIAGNOSTICS>(slot, parent_header, false, || false, || true);
    }

    /// [`visit_slot_with_parent`](Self::visit_slot_with_parent) with the
    /// parent's weak-holder fact supplied by the caller, so a whole object's
    /// slots pay for it once. See [`weak_holder_fact`].
    pub(super) unsafe fn visit_slot_with_weak_fact<const DIAGNOSTICS: bool>(
        &mut self,
        slot: *mut u64,
        parent_header: *mut GcHeader,
        weak_holder: bool,
        external: bool,
    ) {
        let skip_remembering = self.heap.skip_remembering;
        self.visit_slot_core::<DIAGNOSTICS>(
            GcMutableSlot::new(slot, None),
            parent_header,
            weak_holder,
            move || {
                !parent_header.is_null()
                    && !skip_remembering
                    && barrier_parent_needs_remembering(
                        (parent_header as *mut u8).add(GC_HEADER_SIZE) as usize,
                    )
            },
            move || external,
        );
    }

    /// The drain's form of [`Self::visit_slot_with_weak_fact`]: the parent's
    /// remembering question answered ONCE per traced object
    /// ([`ParentRemembering`]), and the slot's own generation classified only
    /// when an answer actually depends on it — never on a whole-block promoting
    /// cycle, where `skip_remembering` settles every slot up front.
    #[inline(always)]
    pub(super) unsafe fn visit_slot_with_parent_facts<const DIAGNOSTICS: bool>(
        &mut self,
        slot: GcMutableSlot,
        parent_header: *mut GcHeader,
        weak_holder: bool,
        remembering: ParentRemembering,
    ) {
        self.visit_slot_core::<DIAGNOSTICS>(
            slot,
            parent_header,
            weak_holder,
            move || remembering.for_slot(slot),
            move || slot.external(),
        );
    }

    /// The one slot visit. `remembering` and `external` are asked lazily, in
    /// the order the visit has always asked them: remembering before the
    /// child is decoded, the slot's generation only for a child that needs
    /// tracking.
    #[inline(always)]
    unsafe fn visit_slot_core<const DIAGNOSTICS: bool>(
        &mut self,
        slot: GcMutableSlot,
        parent_header: *mut GcHeader,
        weak_holder: bool,
        remembering: impl FnOnce() -> bool,
        external: impl FnOnce() -> bool,
    ) {
        if slot.slot.is_null() {
            return;
        }
        // Weak target edge (WeakRef referent / weak entry key / finreg
        // record target): never evacuate through it — the mark/barrier
        // paths skip these (`is_weak_target_trace_slot`), and copying
        // through them strengthened the reference, so WeakMap entries
        // never tombstoned and FinalizationRegistry never fired while
        // copied-minor was the operative cycle. Repair an already-moved
        // target's address now and queue the slot so `repair_weak_slots`
        // fixes targets evacuated after this visit; the registry pass then
        // tombstones dead ones.
        // No remembered-set entry either — the write barrier skips weak
        // slots the same way.
        if weak_holder && crate::weakref::is_weak_target_trace_slot(parent_header, slot.slot) {
            if let Some(new_bits) = self.rewrite_value_bits(slot.read()) {
                slot.write(new_bits);
            }
            self.weak_slots.push(slot.slot);
            return;
        }
        // Asked BEFORE the visit: it reads only the parent and the slot's own
        // address, never the child. Asked after, the optimizer duplicated the
        // call into both decode arms and then stopped inlining it.
        let remembering = slot.is_parent_owned() && remembering();
        let bits = slot.read();
        if slot.shared_keys_already_marked(bits) {
            return;
        }
        let visited = self.visit_value_bits_child::<DIAGNOSTICS>(bits);
        if let Some((_, Some(new_bits), _)) = visited {
            slot.write(new_bits);
        }
        if !remembering {
            return;
        }
        // The visit above already decoded this word; re-decoding `slot.read()`
        // repeated it. Only a raw word that MOVED is validated again, which is
        // all the re-decode could still reject.
        let child = match visited {
            Some((_, Some(new_bits), true)) => self.revalidate_moved_raw(new_bits),
            // #11353: the visit rejected the word. For a raw word that is the
            // copier's VALIDATING decode (the address must name a plausible
            // header), which is stricter than the predicate the post-cycle
            // coverage walk applies to the same slot — `decode_heap_addr`
            // accepts any address in a registered range. A stale raw word
            // naming nursery garbage therefore went unremembered here and
            // "needs tracking" there, while `restore_surviving_dirty_coverage`
            // skips the objects this scan covered on the strength of the two
            // agreeing. Ask the walk's own question; it is the write barrier's
            // too, so this only keeps a page the barrier itself would keep.
            None => unvalidated_child(slot.read()),
            other => other.map(|(addr, _, _)| addr).filter(|&addr| addr != 0),
        };
        #[cfg(test)]
        let child =
            child.filter(|_| !copy_decode_sabotage::forgetting(copy_decode_sabotage::CHILD));
        if let Some(child_addr) = child {
            // Keep old→malloc pages dirty alongside old→nursery: the malloc
            // child is spared by this cycle's mark (mark_addr handles
            // CopyingPointerKind::Malloc) but the NEXT minor's malloc sweep
            // needs the edge again.
            if crate::gc::barrier::remembered_child_needs_tracking(child_addr) {
                self.sticky.remember_slot(parent_header, slot, external());
            }
        }
    }
}

/// Test-only switch for the leaf cross-check: a test of what a skipped leaf
/// does in a release build (no note made) must not run it. Witness:
/// `gc::tests::copying_leaf_queue`.
#[cfg(test)]
pub(crate) mod leaf_cross_check {
    use std::cell::Cell;

    thread_local! {
        static OFF: Cell<bool> = const { Cell::new(false) };
    }

    pub(super) fn disabled() -> bool {
        OFF.with(Cell::get)
    }

    pub(crate) struct Off(bool);

    impl Off {
        pub(crate) fn arm() -> Self {
            Self(OFF.with(|c| c.replace(true)))
        }
    }

    impl Drop for Off {
        fn drop(&mut self) {
            OFF.with(|c| c.set(self.0));
        }
    }
}
