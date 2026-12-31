use super::*;

#[path = "mark/field_word.rs"]
mod field_word;
pub(in crate::gc) use field_word::FieldWord;

#[path = "mark/leaf_objects.rs"]
mod leaf_objects;
#[cfg(test)]
pub(crate) use leaf_objects::sabotage as leaf_object_sabotage;

#[path = "mark/mark_slots.rs"]
mod mark_slots;
#[cfg(test)]
pub(crate) use mark_slots::{mark_hoist_sabotage, remembered_mark_sabotage};
pub(super) use mark_slots::{
    trace_heap_rewrite_slots, trace_heap_rewrite_slots_in, trace_heap_rewrite_slots_keeping,
    trace_heap_rewrite_slots_remembering,
};

#[cold]
fn note_forwarded_stub_membership_recovery() {
    GC_STATS.with(|stats| {
        let mut stats = stats.borrow_mut();
        stats.forwarded_stub_membership_recoveries =
            stats.forwarded_stub_membership_recoveries.saturating_add(1);
    });
}

/// Running count of array-growth forwarding stubs the classifier recovered into
/// a budgeted valid-pointer set (#9717). A test that plants a stub-only-
/// referenced array can assert this moved.
pub(crate) fn forwarded_stub_membership_recoveries() -> u64 {
    GC_STATS.with(|stats| stats.borrow().forwarded_stub_membership_recoveries)
}

/// #6179 membership classifier: is `addr` a plausible live GC object start?
/// UNION of the two backends — exact membership in the malloc registry OR a
/// plausible arena header on an arena-classified page — deliberately NOT the
/// exclusive generation branch of `current_heap_header_for_user_ptr`: malloc
/// allocations can sit inside address ranges the page metadata attributes to
/// an arena generation, and an exclusive branch then never consults the
/// (exact) malloc registry, leaving live malloc roots unmarked.
///
/// The arena term is evaluated first. A union does not depend on the order of
/// its terms, and every term only reads, so the answer is the same in either
/// order. The cost is not: this runs once per traced edge of a budgeted cycle,
/// arena objects are nearly every edge, and the malloc term is a hash probe of
/// the registry. An arena-first order answers those edges from the page map
/// and the header itself. A malloc object never satisfies the arena term,
/// because its header lacks `GC_FLAG_ARENA`, so it still reaches the registry.
/// The registry is still asked for an address whose page is `Unknown`, which
/// is where a malloc allocation outside every arena range lives; only the two
/// header reads are gated on a known page, as before.
#[inline]
pub(super) fn classifier_valid_object_start(addr: usize) -> bool {
    if addr < GC_HEADER_SIZE + 0x1000 {
        return false;
    }
    let header = unsafe { header_from_user_ptr(addr as *const u8) };
    // One page-heap lookup answers for every address inside this thread's
    // page heap: an object only at the start of an allocated cell (exact,
    // from the page) whose header is an arena object's or a forwarding
    // stub's. A malloc object is never inside a page-heap mapping (the
    // mapping is the reservation's own), so the registry is not asked there.
    match crate::pheap::place_of(header as usize) {
        crate::pheap::Place::Outside => classifier_outside_page_heap(addr, header),
        crate::pheap::Place::NoCell => false,
        crate::pheap::Place::Cell(_) => unsafe { paged_cell_header_is_object(header) },
    }
}

/// The header test of [`classifier_valid_object_start`] for the start of an
/// allocated page-heap cell: a plausible arena header, or an array-growth
/// forwarding stub (#9717, see the general form below).
///
/// The two tests share one gate and differ only in `GC_FLAG_FORWARDED`, so
/// the gate is evaluated once. Their null test is the caller's: both callers
/// return before the lookup for an address below `GC_HEADER_SIZE + 0x1000`.
#[inline(always)]
unsafe fn paged_cell_header_is_object(header: *mut GcHeader) -> bool {
    match super::barrier::plausible_arena_header_flags(header) {
        None => false,
        Some(flags) => {
            if flags & GC_FLAG_FORWARDED != 0 {
                note_forwarded_stub_membership_recovery();
            }
            true
        }
    }
}

/// [`classifier_valid_object_start`] for an address whose header is outside
/// this thread's page heap: main's union, unchanged.
fn classifier_outside_page_heap(addr: usize, header: *mut GcHeader) -> bool {
    // A page-heap address is an object only at the
    // start of an allocated cell (exact, from the page); a word that names a
    // free cell or the inside of one is not marked.
    let arena_page = !matches!(
        crate::arena::classify_heap_generation(addr),
        crate::arena::HeapGeneration::Unknown
    ) && (!crate::pheap::contains(addr)
        || crate::pheap::is_cell_start(addr - GC_HEADER_SIZE));
    if arena_page && unsafe { super::barrier::plausible_arena_user_ptr_header(header).is_some() } {
        return true;
    }
    if super::gc_malloc_header_is_tracked(header) {
        return true;
    }
    if !arena_page {
        return false;
    }
    // #9717: an array-growth forwarding stub is a real censused arena object a
    // live slot can still point directly at (references are never rewritten,
    // #6228). The census path admits it (record_arena_header pushes every arena
    // object), so this classifier -- which contains() uses for a budgeted,
    // non-moving cycle and which must be a census SUPERSET -- has to admit it
    // too. plausible_arena_user_ptr_header rejects FORWARDED headers by design
    // (a metadata key whose object may have died and been recycled with the bit
    // set), so the stub was silently dropped: mark_field_into_worklist failed
    // membership, never marked the stub, and the FORWARDED-follow in
    // trace_one_worklist_header never ran -- so the live post-growth array,
    // reachable only through the field to stub edge, was swept. That is the
    // idle-time (budgeted full) reclaim turning a private-field array empty.
    if unsafe { super::barrier::plausible_forwarded_arena_stub(header).is_some() } {
        note_forwarded_stub_membership_recovery();
        return true;
    }
    false
}

crate::perry_thread_local! {
    pub(super) static MARK_SEEDS: std::cell::UnsafeCell<Vec<*mut GcHeader>> =
        const { std::cell::UnsafeCell::new(Vec::new()) };
}

/// The membership oracle a cycle traces through.
///
/// Every precise edge (a traced field, a precise root, a rewrite) asks
/// [`classifier_valid_object_start`]: the page map names the generation and
/// the header itself proves the start. There is no heap census: the exact
/// set the synchronous cycles used to build first (a whole-arena header walk
/// into per-block start bitmaps, a malloc B-tree, block fences) is gone, and
/// with it the O(heap) phase in front of every synchronous full. The
/// classifier was proven a census superset across the whole suite (#6179) and
/// has carried every budgeted cycle since.
///
/// Conservative words (native stack, registers) are the one place where a
/// plausible header is not proof enough: a traced false positive would trace
/// garbage. They are resolved exactly by [`mark_conservative_words`], which
/// walks only the blocks the words land in.
pub(crate) struct ValidPointerSet {
    _membership_is_the_classifier: (),
    /// This cycle is a minor that sweeps the malloc-tracked objects: one it
    /// leaves unmarked is freed by it (`oldgen::malloc_sweep_frees`), so weak
    /// references to it are cleared with it. A full judges malloc objects by
    /// their mark bit already.
    malloc_swept: bool,
}

impl ValidPointerSet {
    /// The membership oracle of a cycle whose sweep frees unmarked malloc
    /// objects when `malloc_swept`.
    pub(super) fn for_cycle(malloc_swept: bool) -> Self {
        Self {
            _membership_is_the_classifier: (),
            malloc_swept,
        }
    }

    #[inline]
    pub(crate) fn sweeps_malloc(&self) -> bool {
        self.malloc_swept
    }

    #[inline]
    pub(crate) fn contains(&self, ptr: &usize) -> bool {
        classifier_valid_object_start(*ptr)
    }

    #[cfg(test)]
    pub(super) fn new() -> Self {
        Self::for_cycle(false)
    }
}

/// Test oracle: which addresses are objects the heap holds now.
///
/// [`ValidPointerSet`] is the classifier, which accepts any plausible header
/// (a swept or evacuated object can still look like one), so a test asking
/// "was it reclaimed" reads this instead: an arena object start found by the
/// exact block parse [`enclosing_arena_objects`] uses for conservative words,
/// or a tracked malloc object.
#[cfg(test)]
pub(crate) struct HeapObjects(());

#[cfg(test)]
impl HeapObjects {
    pub(crate) fn contains(&self, addr: &usize) -> bool {
        let addr = *addr;
        if addr < GC_HEADER_SIZE + 0x1000 {
            return false;
        }
        let mut out = [0usize];
        enclosing_arena_objects(&[addr], &mut out);
        out[0] == addr
            || super::gc_malloc_header_is_tracked(unsafe {
                header_from_user_ptr(addr as *const u8)
            })
    }
}

#[cfg(test)]
pub(crate) fn heap_objects() -> HeapObjects {
    HeapObjects(())
}

/// Exact enclosing arena objects for conservative candidate addresses.
///
/// `addrs` is ascending and duplicate-free; `out[i]` becomes the user pointer
/// of the arena object whose user range `[user, header + size)` holds
/// `addrs[i]`, or stays 0. One pass over the arena's blocks in address order;
/// only a block that holds a candidate is entered, and it is parsed from its
/// first header exactly as the allocator laid it out (8-aligned headers, a
/// size of 0 or past the block ends the block, non-walkable cells are skipped
/// but still advance), so a word that points into a payload, a free cell or
/// past the bump offset resolves to no object, or to the object it is inside.
pub(super) fn enclosing_arena_objects(addrs: &[usize], out: &mut [usize]) {
    debug_assert_eq!(addrs.len(), out.len());
    debug_assert!(addrs.windows(2).all(|pair| pair[0] < pair[1]));
    if addrs.is_empty() {
        return;
    }
    // Every arena cell is a page-heap cell; the cell
    // that holds a word is found from its page (`pheap::cell_of`), not by
    // parsing a block. A free cell, a page header or an unwritten finalize
    // cell resolves to no object.
    for (i, &addr) in addrs.iter().enumerate() {
        if !crate::pheap::contains(addr) {
            continue;
        }
        let Some(cell) = crate::pheap::cell_of(addr) else {
            continue;
        };
        let header = cell.header as *const GcHeader;
        let user = cell.header as usize + GC_HEADER_SIZE;
        let (total, obj_type) = unsafe { ((*header).size as usize, (*header).obj_type) };
        if addr >= user
            && addr < cell.header as usize + total.max(GC_HEADER_SIZE + 1)
            && crate::gc::gc_type_is_arena_walkable(obj_type)
        {
            out[i] = user;
        }
    }
    let mut cursor = crate::arena::ArenaObjectCursor::new(crate::arena::ArenaWalkOrder::Address);
    while let Some((_block_idx, data, offset, size)) = cursor.next_whole_block() {
        let lo = addrs.partition_point(|&addr| addr < data);
        let hi = addrs.partition_point(|&addr| addr < data + offset);
        let mut i = lo;
        let mut at = 0usize;
        while i < hi && at < offset {
            let aligned = (at + 7) & !7;
            if aligned >= offset {
                break;
            }
            let header = (data + aligned) as *const GcHeader;
            let (total, obj_type) = unsafe { ((*header).size as usize, (*header).obj_type) };
            if total == 0 || total > size {
                break;
            }
            at = aligned + total;
            let user = data + aligned + GC_HEADER_SIZE;
            let end = data + at;
            while i < hi && addrs[i] < user {
                i += 1;
            }
            let walkable = crate::gc::gc_type_is_arena_walkable(obj_type);
            while i < hi && addrs[i] < end {
                if walkable {
                    out[i] = user;
                }
                i += 1;
            }
        }
    }
}

/// The object a conservative word names, if any: a NaN-boxed heap word names
/// an object start; a raw word in the user address space may also point
/// inside an object (#73: runtime helpers hold `arr + 8` across callbacks).
#[inline]
fn conservative_candidate(word: u64) -> Option<(usize, bool)> {
    if crate::value::is_heap_ref_bits(word) {
        let ptr = crate::value::heap_ref_addr(word);
        return (ptr != 0).then_some((ptr, false));
    }
    (0x1000..=0x0000_FFFF_FFFF_FFFF)
        .contains(&word)
        .then_some((word as usize, true))
}

/// Mark (or, for a minor's old-generation hits, pin) what the conservative
/// words `words` name, exactly. Returns how many objects this newly retained.
///
/// The candidates are resolved together: sorted, then
/// [`enclosing_arena_objects`] parses each arena block holding one once.
/// Malloc-backed objects are accepted only at a tracked start. Handle words
/// keep their observation (`full_trace::observe_handle`) on a full.
pub(super) fn mark_conservative_words(
    words: &[u64],
    pin_only_old: bool,
    valid_ptrs: &ValidPointerSet,
) -> usize {
    let mut addrs: Vec<usize> = words
        .iter()
        .filter_map(|&word| conservative_candidate(word).map(|(addr, _)| addr))
        .collect();
    addrs.sort_unstable();
    addrs.dedup();
    let mut starts = vec![0usize; addrs.len()];
    enclosing_arena_objects(&addrs, &mut starts);
    let resolve = |addr: usize, interior: bool| -> Option<usize> {
        let start = starts[addrs.binary_search(&addr).ok()?];
        if start != 0 && (interior || start == addr) {
            return Some(start);
        }
        if addr >= GC_HEADER_SIZE + 0x1000
            && super::gc_malloc_header_is_tracked(unsafe {
                header_from_user_ptr(addr as *const u8)
            })
        {
            return Some(addr);
        }
        None
    };
    let mut retained = 0usize;
    for &word in words {
        let Some((addr, interior)) = conservative_candidate(word) else {
            if !pin_only_old
                && word & TAG_MASK == crate::value::HANDLE_TAG
                && super::full_trace::handle_trace_active()
            {
                super::full_trace::observe_handle(word, valid_ptrs);
            }
            continue;
        };
        if !pin_only_old
            && super::full_trace::handle_trace_active()
            && super::full_trace::observe_handle(word, valid_ptrs)
        {
            continue;
        }
        let Some(target) = resolve(addr, interior) else {
            continue;
        };
        unsafe {
            let header = header_from_user_ptr(target as *const u8);
            if crate::gc::mark_state::meet(header) & GC_FLAG_MARKED != 0
                || super::pin::pinned_counts_as_marked((*header).gc_flags)
            {
                continue;
            }
            // #5029: a minor retains an old-generation conservative hit
            // pin-only: not moved, not traced, not marked.
            if pin_only_old
                && matches!(
                    crate::arena::classify_heap_generation(target),
                    crate::arena::HeapGeneration::Old
                )
            {
                if super::roots::pin_conservative_root_header(header) {
                    retained += 1;
                }
                continue;
            }
            crate::gc::mark_state::set_marked(header);
            push_mark_seed(header);
        }
        retained += 1;
    }
    retained
}

pub(super) fn push_mark_seed(header: *mut GcHeader) {
    #[cfg(perry_gc_instruments)]
    super::life_why::marked(header as usize);
    MARK_SEEDS.with(|cell| unsafe {
        (*cell.get()).push(header);
    });
}

/// Push `headers`, in their order: the list is handed over where no seed waits.
pub(super) fn push_mark_seeds(mut headers: Vec<*mut GcHeader>) {
    #[cfg(perry_gc_instruments)]
    for &header in &headers {
        super::life_why::marked(header as usize);
    }
    MARK_SEEDS.with(|cell| unsafe {
        let seeds = &mut *cell.get();
        if seeds.is_empty() {
            *seeds = headers;
        } else {
            seeds.append(&mut headers);
        }
    });
}

#[inline]
pub(super) fn take_mark_seeds() -> Vec<*mut GcHeader> {
    MARK_SEEDS.with(|cell| unsafe { std::mem::take(&mut *cell.get()) })
}

#[inline]
pub(super) fn clear_mark_seeds() {
    super::ephemeron::clear_seeds();
    // An unfinished budgeted cycle is owned by another TLS value. During
    // thread teardown its Drop may run after MARK_SEEDS has already been
    // destroyed; at that point there is no surviving mutator that could
    // consume these seeds. `try_with` keeps normal cleanup identical while
    // making the teardown path order-independent.
    let _ = MARK_SEEDS.try_with(|cell| unsafe {
        (*cell.get()).clear();
    });
}

#[inline]
pub(crate) fn try_mark_value(value_bits: u64, valid_ptrs: &ValidPointerSet) -> bool {
    let tag = value_bits & TAG_MASK;
    // Hot-path tag rejection. POINTER_TAG / STRING_TAG / BIGINT_TAG are
    // the only NaN-tags that wrap a heap pointer; everything else
    // (UNDEFINED, NULL, FALSE, TRUE, INT32, SHORT_STRING, plain f64s,
    // raw integers) is rejected with a single non-equality cascade
    // that LLVM lowers to a switch.
    let is_heap_ptr = crate::value::is_heap_ref_bits(value_bits);
    if !is_heap_ptr {
        // An id is not a heap address, but it owns traced native edges during
        // a full collection. Observe it before the non-pointer rejection.
        if tag == crate::value::HANDLE_TAG && super::full_trace::handle_trace_active() {
            super::full_trace::observe_handle(value_bits, valid_ptrs);
        }
        return false;
    }
    let ptr_val = crate::value::heap_ref_addr(value_bits);
    if ptr_val == 0 {
        return false;
    }

    if super::full_trace::handle_trace_active()
        && super::full_trace::observe_handle(value_bits, valid_ptrs)
    {
        return false;
    }

    // Validate against known heap pointers. NaN-boxed pointers always
    // point at object starts (POINTER_TAG is stamped at box time on
    // the user pointer, never at an interior offset), so a direct
    // lookup suffices. The enclosing-object fallback lives on the
    // raw-pointer path (`try_mark_value_or_raw`) where interior
    // pointers actually occur.
    if !valid_ptrs.contains(&ptr_val) {
        return false;
    }

    // Mark it
    unsafe {
        let header = header_from_user_ptr(ptr_val as *const u8);
        let bits = crate::gc::mark_state::bits_of(header);
        let flags = crate::gc::mark_state::meet_in(bits, header);
        if flags & GC_FLAG_MARKED != 0 || super::pin::pinned_counts_as_marked(flags) {
            return false; // Already marked
        }
        crate::gc::mark_state::set_marked_in(bits, header);
        push_mark_seed(header);
        true
    }
}

#[inline]
pub(super) fn try_mark_raw_root_addr(addr: usize, valid_ptrs: &ValidPointerSet) -> bool {
    if super::full_trace::handle_trace_active()
        && super::full_trace::observe_handle(addr as u64, valid_ptrs)
    {
        return false;
    }
    if addr == 0 || !valid_ptrs.contains(&addr) {
        return false;
    }
    unsafe {
        let header = header_from_user_ptr(addr as *const u8);
        let bits = crate::gc::mark_state::bits_of(header);
        let flags = crate::gc::mark_state::meet_in(bits, header);
        if flags & GC_FLAG_MARKED != 0 || super::pin::pinned_counts_as_marked(flags) {
            return false;
        }
        crate::gc::mark_state::set_marked_in(bits, header);
        push_mark_seed(header);
        true
    }
}

/// Conservative stack scan policy wrapper. In default `auto` mode, native
/// stack/register scanning is skipped so copied-minor eligibility only depends
/// on exact mutable roots. `PERRY_CONSERVATIVE_STACK_SCAN=full` forces the
/// legacy path for debugging and makes copied-minor ineligible.
#[inline(always)]
pub(super) unsafe fn mark_field_into_worklist(
    val_bits: u64,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
    proxy_trace_active: bool,
) -> bool {
    // `proxy_trace_active` is `super::full_trace::handle_trace_active()`, read by
    // the caller once for the whole object being traced (#10182).
    if proxy_trace_active && super::full_trace::observe_handle(val_bits, valid_ptrs) {
        return false;
    }
    let Some(word) = FieldWord::decode(val_bits) else {
        return false;
    };
    mark_decoded_field_into_worklist(word.addr(), valid_ptrs, worklist, proxy_trace_active)
}

/// `ptr_val` proves only word shape. Membership remains the gate for every
/// header access, independently of the remembered-set coverage predicate.
#[inline(always)]
pub(super) unsafe fn mark_decoded_field_into_worklist(
    ptr_val: usize,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
    proxy_trace_active: bool,
) -> bool {
    mark_decoded_field_edge(ptr_val, valid_ptrs, worklist, proxy_trace_active).newly_marked
}

/// What [`mark_decoded_field_edge`] found at the end of an edge.
#[derive(Clone, Copy)]
pub(super) struct EdgeMark {
    /// The child was unmarked and is marked now.
    pub(super) newly_marked: bool,
    /// The word names the start of an allocated page-heap cell whose age bit
    /// is clear: a cell that is still young after a young collection
    /// (`pheap::stays_young`). A parent that is old after it stays listed.
    pub(super) stays_young: bool,
}

/// What one drain step, or one walked object outside a drain, reads once and
/// keeps in registers for every cell and edge.
///
/// `handles_active`, `full_trace` and `layout_scan_trace` are the three trace
/// flags the slot walk read per object. They are set where a trace begins and
/// cleared where it ends (`full_trace::begin`/`end`, `full_trace.rs`;
/// `telemetry::begin_layout_scan_trace`/its end) and nowhere in between, so a
/// step of the drain sees one value. The edge facts are `pheap::EdgeFacts`.
#[derive(Clone, Copy)]
pub(super) struct TraceFacts {
    pub(super) edge: crate::pheap::EdgeFacts,
    pub(super) handles_active: bool,
    pub(super) full_trace: bool,
    pub(super) layout_scan_trace: bool,
}

impl TraceFacts {
    #[inline]
    pub(super) fn read() -> Self {
        Self {
            edge: crate::pheap::EdgeFacts::read(),
            handles_active: super::full_trace::handle_trace_active(),
            full_trace: full_trace_active(),
            layout_scan_trace: layout_scan_trace_active(),
        }
    }
}

/// [`mark_decoded_field_edge_in`] for a caller outside the slot walk: the edge
/// facts are read here.
#[inline(always)]
pub(super) unsafe fn mark_decoded_field_edge(
    ptr_val: usize,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
    proxy_trace_active: bool,
) -> EdgeMark {
    mark_decoded_field_edge_in(
        &crate::pheap::EdgeFacts::read(),
        ptr_val,
        valid_ptrs,
        worklist,
        proxy_trace_active,
    )
}

/// THE EDGE STEP. A word that names a cell of this thread's page heap takes
/// one page lookup (`pheap::place_of_in`): "allocated cell start", the age bit
/// and the test-and-set of the mark all read the place it returns. Only an
/// address outside the page heap asks the general classifier.
///
/// A cell whose mark is already set owes nothing (the answer below is the one
/// the header test, the pin test and `Start::mark_in` each gave for it), so
/// its header is not read: the header test runs only where a mark is about to
/// be set. A marked forwarding stub is therefore no longer counted as a
/// membership recovery each time another edge names it; the edge that marked
/// it was.
///
/// The full marker (`pheap::cmark`) counts and notes what this step marks in a
/// collection that runs inside its cycle, ends it or checks it. One test here
/// tells those collections from the others, whose step has none of it.
#[inline(always)]
pub(super) unsafe fn mark_decoded_field_edge_in(
    facts: &crate::pheap::EdgeFacts,
    ptr_val: usize,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
    proxy_trace_active: bool,
) -> EdgeMark {
    if facts.marker {
        return marker_edge_step(facts, ptr_val, valid_ptrs, worklist, proxy_trace_active);
    }
    edge_step::<false>(facts, ptr_val, valid_ptrs, worklist, proxy_trace_active)
}

/// [`edge_step`] of a collection the marker counts in: one copy, out of line.
#[inline(never)]
unsafe fn marker_edge_step(
    facts: &crate::pheap::EdgeFacts,
    ptr_val: usize,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
    proxy_trace_active: bool,
) -> EdgeMark {
    edge_step::<true>(facts, ptr_val, valid_ptrs, worklist, proxy_trace_active)
}

/// The body of [`mark_decoded_field_edge_in`]. `MARKER`: see `pheap::EdgeFacts::marker`.
#[inline(always)]
unsafe fn edge_step<const MARKER: bool>(
    facts: &crate::pheap::EdgeFacts,
    ptr_val: usize,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
    proxy_trace_active: bool,
) -> EdgeMark {
    const NO_EDGE: EdgeMark = EdgeMark {
        newly_marked: false,
        stays_young: false,
    };
    // Range gate + exact lookup. No enclosing_object fallback:
    // trace-phase field words always store user pointers at object
    // starts, not interior pointers (those only arise in conservative
    // stack scanning, which uses `try_mark_value_or_raw`).
    if ptr_val < GC_HEADER_SIZE + 0x1000 {
        return NO_EDGE;
    }
    let header = header_from_user_ptr(ptr_val as *const u8);
    let (flags, stays_young, paged) =
        match crate::pheap::place_of_in::<MARKER>(facts, header as usize) {
            crate::pheap::Place::NoCell => return NO_EDGE,
            crate::pheap::Place::Cell(start) => {
                let stays_young = !start.aged();
                if start.marked() {
                    // cmark, the start rule: the starting young collection met an old cell.
                    if facts.cm_start && !stays_young {
                        facts.start_old(start, header as usize);
                    }
                    return EdgeMark {
                        newly_marked: false,
                        stays_young,
                    };
                }
                if !paged_cell_header_is_object(header) {
                    return EdgeMark {
                        newly_marked: false,
                        stays_young,
                    };
                }
                let flags = (*header).gc_flags;
                if super::pin::pinned_counts_as_marked(flags) {
                    return EdgeMark {
                        newly_marked: false,
                        stays_young,
                    };
                }
                if facts.collection_off {
                    crate::pheap::collector_only("mark_state::set_marked");
                }
                if start.mark_in::<MARKER>(facts, header as *mut u8).was_set {
                    return EdgeMark {
                        newly_marked: false,
                        stays_young,
                    };
                }
                (flags, stays_young, true)
            }
            crate::pheap::Place::Outside => {
                let _ = valid_ptrs;
                if !classifier_outside_page_heap(ptr_val, header) {
                    return NO_EDGE;
                }
                let bits = crate::gc::mark_state::bits_of(header);
                let flags = crate::gc::mark_state::meet_in(bits, header);
                if flags & GC_FLAG_MARKED != 0 || super::pin::pinned_counts_as_marked(flags) {
                    return NO_EDGE;
                }
                crate::gc::mark_state::set_marked_in(bits, header);
                (flags, false, false)
            }
        };
    #[cfg(perry_gc_instruments)]
    super::life_why::marked(header as usize);
    // #10182: tracing a pointer-free object that is not a forwarding stub does
    // nothing — `trace_one_worklist_header` would only follow a FORWARDED hop,
    // and a leaf descriptor visits no slot — so it is marked and not queued.
    // Strings are half the objects of a JSON tree.
    #[cfg(not(test))]
    let forwarded = flags & GC_FLAG_FORWARDED != 0;
    #[cfg(test)]
    let forwarded = flags & GC_FLAG_FORWARDED != 0 && !leaf_mark_sabotage::ignoring_forwarding();
    // #10362: a pointer-free array yields no slot either, and on a chain-node
    // heap it is half the traced objects — the obj_type-keyed leaf test above
    // cannot see them, because they are arrays and not the strings it was
    // written for.
    //
    // Native numeric handles still need their provider observer, including
    // pointer-free ranges. Proxies are ordinary heap edges now. Private shared
    // key/attribute storage has no handle-id words and may skip this walk.
    #[cfg(not(test))]
    let proxy_gate = proxy_trace_active;
    #[cfg(test)]
    let proxy_gate = proxy_trace_active && !zero_slot_skip_sabotage::respecting_proxy_gate();
    if !forwarded
        && (gc_type_rewrite_descriptor_kind((*header).obj_type) == GcRewriteDescriptorKind::Leaf
            || ((!proxy_gate || !super::full_trace::object_words_may_name_handles(header))
                && gc_object_yields_no_child_slots(header))
            || (paged
                && !proxy_gate
                && leaf_objects::owes_no_scan::<MARKER>(facts, header, stays_young)))
    {
        return EdgeMark {
            newly_marked: true,
            stays_young,
        };
    }
    // Push directly onto the caller's worklist. No MARK_SEEDS push —
    // that's only needed for root-phase callers that don't own a
    // worklist (mark_mutable_root_slots,
    // mark_remembered_set_roots, mark_stack_roots). The trace drain
    // already owns and consumes this worklist.
    worklist.push(header);
    EdgeMark {
        newly_marked: true,
        stays_young,
    }
}

/// Sabotage switches for the zero-slot skip (#10362). Test builds only.
///
/// `respecting_proxy_gate` DISARMS the handle-observer term, i.e. makes the
/// full mark skip a pointer-free payload even while a handle observer is
/// active. That is the defect the gate exists to prevent; the observer gate
/// tests require it to strand the payload.
#[cfg(test)]
pub(crate) mod zero_slot_skip_sabotage {
    use std::cell::Cell;

    thread_local! {
        static IGNORE_PROXY_GATE: Cell<bool> = const { Cell::new(false) };
    }

    #[inline]
    pub(crate) fn respecting_proxy_gate() -> bool {
        IGNORE_PROXY_GATE.with(Cell::get)
    }

    pub(crate) struct Guard(bool);

    impl Guard {
        pub(crate) fn arm() -> Self {
            Self(IGNORE_PROXY_GATE.with(|s| s.replace(true)))
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            let prior = self.0;
            IGNORE_PROXY_GATE.with(|s| s.set(prior));
        }
    }
}

/// Sabotage switch for the leaf-mark test: a forwarded pointer-free object is
/// not queued either, so its forwarding hop is never followed. Test builds
/// only.
#[cfg(test)]
pub(crate) mod leaf_mark_sabotage {
    use std::cell::Cell;

    thread_local! {
        static IGNORE_FORWARDING: Cell<bool> = const { Cell::new(false) };
    }

    #[inline]
    pub(crate) fn ignoring_forwarding() -> bool {
        IGNORE_FORWARDING.with(Cell::get)
    }

    pub(crate) struct Guard(bool);

    impl Guard {
        pub(crate) fn arm() -> Self {
            Self(IGNORE_FORWARDING.with(|s| s.replace(true)))
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            IGNORE_FORWARDING.with(|s| s.set(self.0));
        }
    }
}

pub(super) fn try_mark_young_value_as_seed(value_bits: u64, valid_ptrs: &ValidPointerSet) -> bool {
    let ptr = decode_heap_addr(value_bits);
    try_mark_young_user_ptr_as_seed(ptr, valid_ptrs)
}

pub(super) fn try_mark_young_user_ptr_as_seed(
    ptr_val: usize,
    valid_ptrs: &ValidPointerSet,
) -> bool {
    if ptr_val == 0 || !valid_ptrs.contains(&ptr_val) {
        return false;
    }
    match crate::arena::classify_heap_generation(ptr_val) {
        crate::arena::HeapGeneration::Nursery => {}
        // Non-arena member of the valid-pointer set = malloc-GC object.
        // Minors sweep the malloc registry, and malloc objects are NOT
        // black-leafed in minor traces (they can hold nursery children),
        // so an RS-reachable malloc child must be seeded and traced
        // exactly like a nursery one — otherwise the malloc sweep frees
        // it while its only referrer is a clean old parent.
        crate::arena::HeapGeneration::Unknown => {}
        crate::arena::HeapGeneration::Old | crate::arena::HeapGeneration::Longlived => {
            return false;
        }
    }
    unsafe {
        let header = header_from_user_ptr(ptr_val as *const u8);
        let bits = crate::gc::mark_state::bits_of(header);
        let flags = crate::gc::mark_state::meet_in(bits, header);
        if flags & GC_FLAG_MARKED != 0 || super::pin::pinned_counts_as_marked(flags) {
            return false;
        }
        crate::gc::mark_state::set_marked_in(bits, header);
        push_mark_seed(header);
    }
    true
}

/// Process a worklist of already-marked headers: follow references iteratively,
/// marking newly-reached objects and pushing them onto the worklist.
///
/// Gen-GC Phase C3b: when `minor_only` is true, skip tracing the
/// fields of objects whose user address is in the old-gen arena.
/// The RS already records every old→young edge written since the
/// last collection, and `mark_remembered_set_roots` enqueued the
/// relevant old-parents — they're marked live but their children
/// are NOT recursively traced. This is the time-win core of the
/// generational design: minor GC's transitive closure is bounded
/// by `O(young live set + RS roots)` instead of `O(all live)`.
#[cfg(test)]
pub(super) fn drain_trace_worklist<const DIAGNOSTICS: bool>(
    worklist: &mut Vec<*mut GcHeader>,
    valid_ptrs: &ValidPointerSet,
) {
    drain_trace_worklist_inner::<DIAGNOSTICS>(worklist, valid_ptrs, false);
}

#[cfg(test)]
pub(super) fn drain_trace_worklist_inner<const DIAGNOSTICS: bool>(
    worklist: &mut Vec<*mut GcHeader>,
    valid_ptrs: &ValidPointerSet,
    minor_only: bool,
) {
    let mut cursor = 0;
    while !drain_trace_worklist_step::<DIAGNOSTICS>(
        worklist,
        &mut cursor,
        valid_ptrs,
        minor_only,
        usize::MAX,
    ) {}
}

#[cfg(test)]
pub(super) fn drain_trace_worklist_step<const DIAGNOSTICS: bool>(
    worklist: &mut Vec<*mut GcHeader>,
    cursor: &mut usize,
    valid_ptrs: &ValidPointerSet,
    minor_only: bool,
    budget: usize,
) -> bool {
    drain_trace_worklist_step_impl::<DIAGNOSTICS, false>(
        worklist, cursor, valid_ptrs, minor_only, budget, None,
    )
}

pub(super) fn drain_trace_worklist_step_remembering<const DIAGNOSTICS: bool>(
    worklist: &mut Vec<*mut GcHeader>,
    cursor: &mut usize,
    valid_ptrs: &ValidPointerSet,
    minor_only: bool,
    budget: usize,
    sticky: Option<&mut StickyRememberedSet>,
) -> bool {
    // Choose once per drain, rather than adding a remembering-mode branch to
    // every young object in a minor's existing mark traversal.
    if let Some(sticky) = sticky {
        drain_trace_worklist_step_impl::<DIAGNOSTICS, true>(
            worklist,
            cursor,
            valid_ptrs,
            minor_only,
            budget,
            Some(sticky),
        )
    } else {
        drain_trace_worklist_step_impl::<DIAGNOSTICS, false>(
            worklist, cursor, valid_ptrs, minor_only, budget, None,
        )
    }
}

fn drain_trace_worklist_step_impl<const DIAGNOSTICS: bool, const REMEMBER: bool>(
    worklist: &mut Vec<*mut GcHeader>,
    cursor: &mut usize,
    valid_ptrs: &ValidPointerSet,
    minor_only: bool,
    budget: usize,
    mut sticky: Option<&mut StickyRememberedSet>,
) -> bool {
    let mut remaining = budget;
    // Read once per step: nothing a step runs begins or ends a trace, changes
    // the heap's mode or moves the reservation (see `TraceFacts`).
    let facts = TraceFacts::read();
    let first = *cursor;
    while remaining > 0 && *cursor < worklist.len() {
        let header = worklist[*cursor];
        // #10182: the drain visits headers in queue order and each one is a
        // cold DRAM read on a heap larger than the cache (a 20 MB JSON tree);
        // start the read of the entry a few places ahead, as the copying
        // minor's drain already does. A prefetch cannot fault.
        if let Some(&ahead) = worklist.get(*cursor + super::prefetch::PREFETCH_DISTANCE) {
            super::prefetch::prefetch_read(ahead as usize);
        }
        *cursor += 1;
        #[cfg(perry_gc_instruments)]
        super::life_why::parent(header as usize);
        if facts.edge.parents {
            facts.edge.cm_parent(header as usize);
        }
        trace_one_worklist_header::<DIAGNOSTICS, REMEMBER>(
            &facts,
            header,
            valid_ptrs,
            worklist,
            minor_only,
            sticky.as_deref_mut(),
        );
        #[cfg(perry_gc_instruments)]
        super::life_why::parent(0);
        if facts.edge.parents {
            facts.edge.cm_parent(0);
        }
        remaining -= 1;
    }
    // One cell per header taken (`pheap::note_traced_cell`).
    facts.edge.note_traced_cells(*cursor - first);
    *cursor >= worklist.len()
}

/// In line: it is the body of the drain, once per cell.
#[inline(always)]
fn trace_one_worklist_header<const DIAGNOSTICS: bool, const REMEMBER: bool>(
    facts: &TraceFacts,
    header: *mut GcHeader,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
    minor_only: bool,
    sticky: Option<&mut StickyRememberedSet>,
) {
    unsafe {
        let user_ptr = (header as *mut u8).add(GC_HEADER_SIZE);
        // #6228: a FORWARDED header (array growth installs PERMANENT
        // forwarding stubs — types.rs set_forwarding_address — so stale
        // pre-growth pointers keep resolving for reads) must propagate
        // liveness to its target instead of tracing as zero-children. The
        // deforestation pass manufactures exactly such a stale pointer as
        // the ONLY reference (direct-call `var b = build(n)`), and without
        // this hop the live post-growth array would be swept: length 0 / NaN
        // reads past 32 MiB. Mirrors the trace_array path, plus MARKING the target — worklist
        // membership alone does not protect it from the sweep.
        if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
            let new_user = forwarding_address(header) as usize;
            if new_user >= 0x1000 && valid_ptrs.contains(&new_user) {
                let new_header = header_from_user_ptr(new_user as *const u8);
                if crate::gc::mark_state::meet(new_header) & GC_FLAG_MARKED == 0 {
                    crate::gc::mark_state::set_marked(new_header);
                    #[cfg(perry_gc_instruments)]
                    super::life_why::marked(new_header as usize);
                    worklist.push(new_header);
                }
            }
            if minor_only {
                // A stub that is old after this young
                // collection keeps its young target through the list.
                super::pheap_cycle::repair_after_scan(header);
            }
            return;
        }
        // C3b/C4 generational skip: in minor mode, an object
        // is treated as a black leaf when it lives in OLD_ARENA
        // (Phase B physical region) OR carries GC_FLAG_TENURED
        // (Phase C4 logical promotion — non-moving generational).
        // Either way its fields aren't recursively visited;
        // young children it holds reach the worklist via the
        // remembered set scan from C3a. False-positive RS
        // entries (parent whose write has since been overwritten)
        // are correctness-safe — extra young objects stay alive
        // for one cycle, swept on the next.
        if minor_only {
            // Skip tracing only when the object is BOTH tenured AND
            // physically in old-gen arena. Tenured-in-nursery
            // objects (until the evacuation policy moves them) still
            // hold pointers to young-gen children, and skipping their
            // fields without a write barrier on every store leaves those
            // children unmarked.
            // A page-heap cell on this worklist was
            // unmarked when the young collection reached it, so it was young
            // (an old cell carries its mark and is never queued). If it has
            // TENURED now, `pheap::set_mark` promoted it a moment ago and it
            // owes its one scan. Only non-arena headers take main's test.
            let paged = (*header).gc_flags & crate::gc::GC_FLAG_ARENA != 0;
            let is_old_arena = !paged && crate::arena::pointer_in_old_gen(user_ptr as usize);
            let is_tenured = (*header).gc_flags & GC_FLAG_TENURED != 0;
            if is_tenured && is_old_arena {
                return;
            }
        }
        if REMEMBER {
            trace_heap_rewrite_slots_remembering::<DIAGNOSTICS>(
                facts, header, valid_ptrs, worklist, sticky,
            );
        } else if minor_only && super::pheap_cycle::owes_repair(header) {
            // Promotion repair in the scan itself: a
            // cell that is old after this collection is listed by the slot
            // that reaches a cell which stays young. The kinds the walk
            // cannot answer for (it says so) take the second walk.
            if !trace_heap_rewrite_slots_keeping::<DIAGNOSTICS>(
                facts,
                header,
                valid_ptrs,
                worklist,
                &crate::pheap::DueSlots::ALL,
            ) {
                super::pheap_cycle::keep_young_children(header, 0, usize::MAX);
            }
            return;
        } else {
            trace_heap_rewrite_slots_in::<DIAGNOSTICS>(facts, header, valid_ptrs, worklist);
        }
        if minor_only {
            // Promotion repair (see the callee).
            super::pheap_cycle::repair_after_scan(header);
        }
    }
}

/// The user address a forwarding stub names, if
/// `header` is one.
pub(super) unsafe fn forwarded_user(header: *mut GcHeader) -> Option<usize> {
    ((*header).gc_flags & GC_FLAG_FORWARDED != 0).then(|| forwarding_address(header) as usize)
}

/// Scan a remembered parent of a young collection with
/// the mark loop itself (weak slots, ephemeron storage and handle observers
/// keep their rules): every unmarked child is marked and pushed. A stub's
/// one edge is its target.
///
/// Only the reference slots `due` names are read; one that holds a cell which
/// stays young lists the parent again, in the same walk. False: the walk did
/// not answer that (a stub, a weak holder, ephemeron storage, an active
/// handle observer) and the caller asks `pheap_cycle::keep_young_children`.
pub(super) unsafe fn trace_remembered_parent(
    facts: &TraceFacts,
    header: *mut GcHeader,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
    due: &crate::pheap::DueSlots,
) -> bool {
    if let Some(new_user) = forwarded_user(header) {
        if new_user >= 0x1000 && valid_ptrs.contains(&new_user) {
            let new_header = header_from_user_ptr(new_user as *const u8);
            if !crate::gc::mark_state::is_marked(new_header) {
                crate::gc::mark_state::set_marked(new_header);
                worklist.push(new_header);
            }
        }
        return false;
    }
    trace_heap_rewrite_slots_keeping::<false>(facts, header, valid_ptrs, worklist, due)
}

/// Trace from marked objects: follow references iteratively using a worklist.
#[cfg(test)] // test scaffolding: exercised only by gc::tests::layout_trace under cfg(test)
pub(super) fn trace_marked_objects<const DIAGNOSTICS: bool>(valid_ptrs: &ValidPointerSet) {
    // Same MARK_SEEDS-based approach as the minor variant — root scans
    // populated `MARK_SEEDS` via `try_mark_value`, no need to walk arena
    // here just to gather them.
    let mut worklist = take_mark_seeds();
    drain_trace_worklist::<DIAGNOSTICS>(&mut worklist, valid_ptrs);
}

/// Block-persistence pass: arena block reset is all-or-nothing, so any arena
/// object in a block that has at least one reachable object will persist in
/// memory whether or not the object itself was reached from a root. Any
/// malloc children referenced by those persisting arena objects must therefore
/// be kept alive — otherwise they get freed by sweep and the persisting arena
/// object holds dangling pointers.
///
/// Why this matters: during `arr.push(new_obj)`, the new object is in a
/// caller-saved register between its allocation and the write into `arr`.
/// If array growth triggers GC in that window, conservative stack scanning
/// (setjmp only captures callee-saved regs) doesn't see the new object as a
/// root. The arena block containing the new object still survives (other
/// objects in that block are reachable from `arr`), so the new object's
/// memory is intact. But its malloc-allocated string fields ("Record X",
/// email, etc.) get swept, and JSON.stringify later reads freed memory.
/// Repro: issues #43 / #44.
///
/// Issue #179: the force-mark-every-adjacent-object behavior cascades
/// catastrophically when a long-lived root (e.g. a caller-level
/// 10k-record array) pins an old block: the dead iter-0 neighbors get
/// resurrected, their fields trace into later blocks, and the "live
/// set" snowballs. The register-holding scenario above is inherently
/// *recent* — by the time an object is a few GC cycles old, its register
/// has been repurposed and any surviving handle has been re-loaded from
/// a stable stack slot, so block-persist on old blocks provides no
/// additional safety. Restrict Pass 2 to the last `BLOCK_PERSIST_WINDOW`
/// general-arena blocks (matching the `keep_low = current - 4` window
/// that `arena_reset_empty_blocks` already uses — same reasoning).
/// Longlived-arena blocks (indices `>= general_block_count()`) never
/// get block-persisted either: every object in that arena is kept alive
/// by an explicit root scanner (`scan_parse_roots`,
/// `scan_shape_cache_roots`, `scan_transition_cache_roots`), so any
/// unmarked object there is genuinely unreachable — its malloc
/// children can safely be swept.
///
/// Iterates until fixed point because marking an arena object may trace a
/// child in a previously-dead block, making it live in the next round.
/// The fixed-point loop terminates faster with the restricted window
/// because cross-block trace expansion can no longer pull in dead
/// old-block neighbors as new block-persist candidates.
pub(super) const BLOCK_PERSIST_WINDOW: usize = 5;

/// Running count of `GcStats::block_persist_force_marks` on this thread. Compare
/// across a collection: an unchanged value means block persistence force-marked
/// nothing, so an object left unmarked by that collection was genuinely
/// unreachable rather than merely a neighbour of something reachable. Also
/// read by the `PERRY_GC_DIAG` block-persistence line (`window=`).
pub(crate) fn block_persist_force_mark_count() -> u64 {
    GC_STATS.with(|stats| stats.borrow().block_persist_force_marks)
}

/// Record one pass's force-mark count. BOTH arms call this: the whole-cycle
/// pass below and the budgeted `BlockPersistCycleState` in `gc::cycle`, which
/// force-marks through its own loop. A census that only counted one of them
/// would read zero on exactly the cycles that are hardest to reason about.
pub(super) fn note_block_persist_force_marks(marked: usize) {
    if marked != 0 {
        GC_STATS.with(|stats| {
            let mut stats = stats.borrow_mut();
            stats.block_persist_force_marks = stats
                .block_persist_force_marks
                .saturating_add(marked as u64);
        });
    }
}

#[allow(dead_code)] // Reference entry used by GC tests.
pub(super) fn mark_block_persisting_arena_objects<const DIAGNOSTICS: bool>(
    valid_ptrs: &ValidPointerSet,
) -> BlockPersistTraceStats {
    mark_block_persisting_arena_objects_remembering::<DIAGNOSTICS>(valid_ptrs, None)
}

pub(super) fn mark_block_persisting_arena_objects_remembering<const DIAGNOSTICS: bool>(
    valid_ptrs: &ValidPointerSet,
    mut sticky: Option<&mut StickyRememberedSet>,
) -> BlockPersistTraceStats {
    let mut worklist: Vec<*mut GcHeader> = Vec::new();
    let mut stats = BlockPersistTraceStats::default();
    loop {
        stats.iterations += 1;
        let n_blocks = crate::arena::arena_block_count();
        let general_n = crate::arena::general_block_count();
        // Recent-window lower bound: same formula as the reset policy's
        // `keep_low` (issue #73) so block-persist and reset operate on
        // the same "registers might still hold handles here" definition
        // of recent.
        let persist_low = general_n.saturating_sub(BLOCK_PERSIST_WINDOW);
        let mut block_has_live: Vec<bool> = vec![false; n_blocks];

        // Pass 1: compute which blocks have any reachable (marked/pinned)
        // object. Restricted to the same recent young-arena window pass 2
        // uses — pass 1 only existed to populate the filter pass 2 reads,
        // and longlived/old/non-recent blocks would never enter pass 2's
        // mark loop anyway. With ~1.6M objects per cycle in
        // perf-comprehensive and only the last 5 general blocks within the
        // window, this collapses pass 1 from a full arena walk to a
        // handful-of-blocks walk.
        crate::arena::arena_walk_objects_filtered(
            |block_idx| block_idx >= persist_low && block_idx < general_n,
            |header_ptr, block_idx| {
                let header = header_ptr as *mut GcHeader;
                unsafe {
                    if crate::gc::mark_state::is_marked(header) && block_idx < block_has_live.len()
                    {
                        block_has_live[block_idx] = true;
                    }
                }
            },
        );
        let live_blocks_this = block_has_live.iter().filter(|&&live| live).count();
        let candidate_blocks_this = (persist_low..general_n)
            .filter(|&block_idx| block_has_live.get(block_idx).copied().unwrap_or(false))
            .count();
        stats.live_blocks += live_blocks_this;
        stats.candidate_blocks += candidate_blocks_this;

        // Pass 2: mark any unmarked arena object in a live block and enqueue.
        // Block-level pre-filter skips the object loop for dead blocks —
        // post-parse workloads can have 27 of 29 blocks containing 3M dead
        // objects, and the per-object early-return inside the callback still
        // invokes the walker for every header (issue #64 follow-up). The
        // filter drops pass 2 from ~55ms to <1ms on that workload.
        //
        // Issue #179 restriction: only persist recent general-arena blocks.
        // Longlived blocks (block_idx >= general_n) and old general blocks
        // (block_idx < persist_low) are skipped — their dead objects will
        // be naturally unmarked and their malloc children swept.
        let mut newly_marked = 0usize;
        crate::arena::arena_walk_objects_filtered(
            |block_idx| {
                block_idx < block_has_live.len()
                    && block_has_live[block_idx]
                    && block_idx >= persist_low
                    && block_idx < general_n
            },
            |header_ptr, _block_idx| {
                let header = header_ptr as *mut GcHeader;
                unsafe {
                    if !crate::gc::mark_state::is_marked(header) {
                        crate::gc::mark_state::set_marked(header);
                        worklist.push(header);
                        newly_marked += 1;
                    }
                }
            },
        );
        stats.marked_objects += newly_marked;
        note_block_persist_force_marks(newly_marked);

        if newly_marked == 0 {
            break;
        }

        // Trace newly marked; may mark children in previously-dead blocks,
        // requiring another round to pick them up (but only within the
        // recent window — old blocks' newly-traced marks don't re-enter
        // the block-persist pump).
        let mut cursor = 0;
        while !drain_trace_worklist_step_remembering::<DIAGNOSTICS>(
            &mut worklist,
            &mut cursor,
            valid_ptrs,
            false,
            usize::MAX,
            sticky.as_deref_mut(),
        ) {}
    }
    stats
}

/// Trace array elements.
/// Elements may be NaN-boxed JSValues OR raw I64 pointers (codegen stores raw I64 for
/// is_pointer/is_array/is_string typed arrays via js_array_set_jsvalue).
// #854: part of GC fallback/verification trace path (also exercised by gc/tests)
#[cfg(test)]
pub(super) unsafe fn trace_array(
    user_ptr: *mut u8,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
) {
    // Issue #233: a runtime-installed FORWARDED flag (from
    // js_array_grow) means this user_ptr's first 8 bytes hold the
    // forwarding pointer instead of length+capacity. Tracing it as
    // an array would either bail (corrupt sanity check) or scan
    // garbage as JSValues. Push the forwarding target on the
    // worklist so the live new array stays marked, and return.
    let header = (user_ptr as *const u8).sub(GC_HEADER_SIZE) as *const GcHeader;
    if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
        let new_user = forwarding_address(header) as usize;
        if new_user >= 0x1000 {
            let new_header = header_from_user_ptr(new_user as *const u8);
            worklist.push(new_header);
        }
        return;
    }

    trace_heap_rewrite_slots::<{ cfg!(test) }>(header as *mut GcHeader, valid_ptrs, worklist);
}

/// Trace object fields and keys array.
/// Fields may be NaN-boxed JSValues OR raw I64 pointers (codegen stores some fields as raw I64).
/// keys_array may be a raw pointer (*mut ArrayHeader) OR NaN-boxed (codegen may NaN-box it).
// #854: part of GC fallback/verification trace path (also exercised by gc/tests)
#[cfg(test)]
pub(super) unsafe fn trace_object(
    user_ptr: *mut u8,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
) {
    let header = (user_ptr as *const u8).sub(GC_HEADER_SIZE) as *mut GcHeader;
    trace_heap_rewrite_slots::<{ cfg!(test) }>(header, valid_ptrs, worklist);
}

/// Trace closure captures
/// Captures may be NaN-boxed JSValues OR raw I64 pointers bitcast to F64.
/// Perry's codegen stores `is_string`/`is_array`/`is_closure` captures as raw I64 in some paths.
// #854: part of GC fallback/verification trace path (also exercised by gc/tests)
#[cfg(test)]
pub(super) unsafe fn trace_closure(
    user_ptr: *mut u8,
    valid_ptrs: &ValidPointerSet,
    worklist: &mut Vec<*mut GcHeader>,
) {
    let header = (user_ptr as *const u8).sub(GC_HEADER_SIZE) as *mut GcHeader;
    trace_heap_rewrite_slots::<{ cfg!(test) }>(header, valid_ptrs, worklist);
}

/// Sweep: free unmarked malloc objects; add unmarked arena objects to free list.
/// Returns total bytes freed.
#[cfg(test)]
pub(super) fn clear_marks() {
    // Clear arena objects
    crate::arena::arena_walk_objects(|header_ptr| {
        let header = header_ptr as *mut GcHeader;
        unsafe {
            // A page-heap cell's mark is its page's
            // bit; only a collection clears it (`pheap::begin_full`).
            if (*header).gc_flags & GC_FLAG_ARENA != 0 {
                return;
            }
            crate::gc::mark_state::clear_marked(header);
        }
    });

    // Clear malloc objects
    MALLOC_STATE.with(|s| {
        let s = s.borrow();
        for &header in s.objects.iter() {
            unsafe {
                crate::gc::mark_state::clear_marked(header);
            }
        }
    });
}

// ============================================================================
// Root scanner registrations (called during module init)
// ============================================================================
