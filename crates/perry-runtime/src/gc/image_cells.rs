//! The realm image's remembered set (WRT step 1, DESIGN §2.3).
//!
//! Image cells (`value::addr_class::realm`) are immortal and never move:
//! marking stops at the image boundary (no valid-pointer set holds them), and
//! sweep, compaction and the copying collector never visit the range. Their
//! edges into the heap come only from program stores, and every such store
//! reaches the write barrier: an image header has no `GC_FLAG_ARENA`, so the
//! emitted #7511 gate and `newborn_parent_needs_barrier` both take it.
//!
//! The barrier classifies an image parent like an old one
//! (`RememberingParent::Image`), but what it remembers differs in two ways,
//! because no collector ever traces an image cell:
//!
//! * every collectable child is remembered, not only young and malloc ones: a
//!   full collection does not mark from the regular remembered set (#9629: it
//!   traces old parents instead), so an image→old edge has to be a root;
//! * the entry is the cell, and it is kept across collections: the regular
//!   set is cleared after every cycle and rebuilt from children that are still
//!   young, which would drop the edge to a child a minor just promoted.
//!
//! Every collection therefore treats each remembered cell as a root object: a
//! minor marks or copies its young and malloc children, a full marks all of
//! them, a moving collection rewrites its slots, and the verifiers check every
//! image cell. A full trace also visits the realm cells whose shape record is
//! not static image data; a program cell is visited iff it is remembered, so
//! every event that makes one need a visit remembers it ([`root_cells`]).
//! The set is bounded by the image's
//! cell count. Stores made before #7187's lazy arming are recovered by the
//! arming reconstruct, which walks the image.
//!
//! The image is two sections: the realm (`value::addr_class::realm`, static
//! cells shared by every agent) and the CTEVAL program image
//! (`value::addr_class::program_image`, the primary agent's module values,
//! which programs write and grow). Both are immortal and never move, so this
//! file treats them alike ([`is_image_cell`], [`for_each_image_cell`]).
//!
//! The set is per agent (thread). The primary agent uses the image in place;
//! a worker agent never reaches it: its realm is an evacuated copy of the
//! realm section alone ([`evacuate_realm_image`]), and it never gets program
//! cells (CTEVAL images no program that may start an agent; a worker
//! evaluates its modules itself).
use super::*;

/// Is `addr` (a user address) an image cell of either section? Range tests,
/// no load.
#[inline]
pub(crate) fn is_image_cell(addr: usize) -> bool {
    crate::value::addr_class::realm::is_image_object(addr)
        || crate::value::addr_class::program_image::contains(addr)
}

crate::perry_thread_local! {
    /// Header addresses of the image cells that have held a collectable child
    /// on this agent. Never cleared: an entry lives as long as its cell.
    static IMAGE_REMEMBERED: RefCell<crate::fast_hash::PtrHashSet<usize>> =
        RefCell::new(crate::fast_hash::new_ptr_hash_set());
}

/// Every image path visits a cell's slots through this one out-of-line,
/// non-generic entry into the shared rewrite-slot decoder. The paths are cold
/// (bounded by the image) and sit inside hot collector functions; a generic
/// visitor inlined at each of them grew `.text` by about 20 KB.
///
/// A forwarded cell (an image Array that grew past its capacity,
/// [`install_image_forwarding`]) has one slot: its forwarding word, a raw
/// pointer to the live head. The layout decoder yields nothing for a
/// forwarded header (its payload is no longer the layout's), so without this
/// arm every image path would lose the head: no root, no copy, no rewrite.
#[inline(never)]
pub(super) unsafe fn visit_cell_slots(header: *mut GcHeader, visit: &mut dyn FnMut(GcMutableSlot)) {
    if let Some(slot) = forwarded_cell_slot(header) {
        visit(slot);
        return;
    }
    visit_gc_rewrite_slots_shared::<{ cfg!(test) }>(header, visit);
}

/// The forwarding word of a forwarded image cell as a parent-owned raw
/// pointer slot, or `None` for a cell that is not forwarded.
#[inline]
pub(super) unsafe fn forwarded_cell_slot(header: *mut GcHeader) -> Option<GcMutableSlot> {
    if (*header).gc_flags & GC_FLAG_FORWARDED == 0 {
        return None;
    }
    debug_assert!(crate::gc_type_is_array!((*header).obj_type));
    Some(GcMutableSlot::pointer(
        (header as *mut u8).add(GC_HEADER_SIZE) as *mut usize,
    ))
}

/// Retire the image Array cell `header` into a forwarding stub naming
/// `new_user_addr` (array growth, or the resolver's chain compression).
///
/// An image cell is immortal and its address is the Array's identity (module
/// globals, other image cells and compiled code name it), so unlike a heap
/// growth stub this one is never freed and its forwarding word is a root:
/// every collector visits it through [`visit_cell_slots`], which keeps the
/// head alive, copies a young head and rewrites the word when the head moves.
/// The store is therefore a barriered store of a heap pointer into an image
/// cell: the SATB pre-store logs the word it replaces while a cycle marks,
/// and the write barrier's image arm remembers the cell
/// ([`remember_image_parent`]) whatever the head's generation. Before lazy
/// arming the barrier records nothing; the arming reconstruct finds the
/// forwarded cell through the same visitor.
///
/// # Safety
/// `header` is an image cell of a plain Array type and `new_user_addr` a
/// live Array head; no safepoint between the caller's admission and here.
pub(crate) unsafe fn install_image_forwarding(header: *mut GcHeader, new_user_addr: *mut u8) {
    let parent = header as usize + GC_HEADER_SIZE;
    // Only a program cell grows: a realm cell is static.
    debug_assert!(crate::value::addr_class::program_image::contains(parent));
    debug_assert!(crate::gc_type_is_array!((*header).obj_type));
    let slot = parent as *mut usize;
    satb_pre_store_ptr(slot as *const usize);
    // GC_STORE_AUDIT(BARRIERED): the forwarding word of an image stub, a
    // root of every collection once remembered just below.
    set_forwarding_address(header, new_user_addr);
    runtime_write_barrier_slot(
        parent,
        slot as usize,
        crate::value::js_nanbox_pointer(new_user_addr as i64).to_bits(),
    );
}

/// Is `child_addr` a cell some collector owns, so that an image slot holding
/// it must be a root: an arena cell of any generation, or a tracked malloc
/// cell? Image cells, image strings and other immortal cells are not.
///
/// The image extents are tested first: an image→image store (a module value
/// naming another) is common and needs neither the page map nor the malloc
/// registry, whose probe may build the registry and hashes every time.
#[inline]
pub(super) fn image_child_is_collectable(child_addr: usize) -> bool {
    if is_image_cell(child_addr) {
        return false;
    }
    if !matches!(
        crate::arena::classify_heap_generation(child_addr),
        crate::arena::HeapGeneration::Unknown
    ) {
        return true;
    }
    #[cfg(test)]
    MALLOC_PROBES.with(|probes| probes.set(probes.get() + 1));
    child_addr > GC_HEADER_SIZE
        && super::malloc::gc_malloc_header_is_tracked(
            (child_addr - GC_HEADER_SIZE) as *const GcHeader,
        )
}

#[cfg(test)]
thread_local! {
    static MALLOC_PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Test-only: malloc-registry probes made by [`image_child_is_collectable`]
/// on this thread since the last call.
#[cfg(test)]
pub(crate) fn take_malloc_probes_for_tests() -> usize {
    MALLOC_PROBES.with(|probes| probes.replace(0))
}

/// Does a bulk slot rewrite of `parent_addr` (fill, reverse, a layout
/// rebuild after raw slot writes) owe the barrier a replay over its slots?
/// An old parent does, and so does an image cell: no collector traces one,
/// so its children are roots only once the replay remembers it. A young
/// parent pays the range test only after the old-generation test misses.
#[inline]
pub(crate) fn bulk_store_parent_owes_barriers(parent_addr: usize) -> bool {
    #[cfg(test)]
    if sabotage::bulk_knocked() {
        // The old gate: an old-generation parent only.
        return crate::arena::pointer_in_old_gen(parent_addr);
    }
    crate::arena::pointer_in_old_gen(parent_addr) || is_image_cell(parent_addr)
}

/// The barrier's image arm: a store into the image cell `parent_addr` (a user
/// address) published `child_addr`. Returns whether the cell is newly
/// remembered.
#[cold]
#[optimize(size)]
#[inline(never)]
pub(super) fn remember_image_parent(parent_addr: usize, child_addr: usize) -> bool {
    if !image_child_is_collectable(child_addr) {
        return false;
    }
    remember_image_cell(parent_addr)
}

/// Remember the image cell `parent_addr` (a user address) unconditionally:
/// the span and relocation funnels know a run of its slots was written but
/// not what each holds. An extra entry costs one cell scan per collection.
#[cold]
#[inline(never)]
pub(super) fn remember_image_cell(parent_addr: usize) -> bool {
    #[cfg(test)]
    if sabotage::knocked(sabotage::BARRIER) {
        return false;
    }
    // A program cell is the primary agent's: no other agent stores into one.
    debug_assert!(
        !crate::value::addr_class::program_image::contains(parent_addr) || agent_uses_image(),
        "a non-primary agent stored into program cell {parent_addr:#x}"
    );
    let header = parent_addr - GC_HEADER_SIZE;
    IMAGE_REMEMBERED.with(|set| set.borrow_mut().insert(header))
}

/// Does the image cell hold a collectable child in a slot it owns? A shared
/// runtime-root word the layout also yields (a shape record's keys) has its
/// own root scanner; remembering and the old→young gate skip it the same way.
unsafe fn cell_holds_collectable_child(header: *mut GcHeader) -> bool {
    let mut holds = false;
    visit_cell_slots(header, &mut |slot| {
        if !holds && slot.is_parent_owned() {
            let child = decode_heap_addr(slot.read());
            holds = child != 0 && image_child_is_collectable(child);
        }
    });
    holds
}

/// The arming reconstruct's image half (#7187): before the first collection
/// arms it, the barrier records nothing, so every cell that already holds a
/// collectable child is remembered by one walk of the image. A program cell
/// whose shape needs a full trace visit ([`program_cell_shape_needs_visit`])
/// is remembered too: the image may hold it so, and a stamp made before this
/// walk is in the same state. Returns the number of cells it added.
#[cold]
#[inline(never)]
pub(super) fn reconstruct_image_remembered_set() -> usize {
    #[cfg(test)]
    if sabotage::knocked(sabotage::RECONSTRUCT) {
        return 0;
    }
    let mut added = 0usize;
    for_each_image_cell(|header| unsafe {
        let user = header as usize + GC_HEADER_SIZE;
        if (cell_holds_collectable_child(header)
            || (crate::value::addr_class::program_image::contains(user)
                && program_cell_shape_needs_visit(header)))
            && IMAGE_REMEMBERED.with(|set| set.borrow_mut().insert(header as usize))
        {
            added += 1;
        }
    });
    added
}

/// Does this agent use the realm image in place? The primary agent does; a
/// worker agent's realm is an evacuated copy in its own heap, and the image's
/// shape words and heap pointers mean nothing to its collector, so a worker
/// collection neither roots, rewrites nor verifies image cells.
///
/// Every libtest thread is a primary agent, but the runtime tests' image is
/// one process-wide fixture: there the image belongs to the thread holding it
/// (`gc::tests::image_cells::ImageFixture`), so concurrent collections in
/// unrelated tests leave it alone.
#[inline]
pub(super) fn agent_uses_image() -> bool {
    #[cfg(test)]
    return TEST_IMAGE_HOLDER.with(std::cell::Cell::get);
    // A program without objects stores nothing in an image cell.
    #[cfg(target_family = "wasm")]
    if !object_support::linked() {
        return false;
    }
    #[cfg(not(test))]
    return crate::agent::current_agent() == crate::agent::PRIMARY_AGENT;
}

#[cfg(test)]
thread_local! {
    static TEST_IMAGE_HOLDER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test-only: the calling thread takes (or releases) the process-wide image.
#[cfg(test)]
pub(crate) fn hold_image_for_tests(holds: bool) {
    TEST_IMAGE_HOLDER.with(|holder| holder.set(holds));
}

/// The remembered image cells, copied out so a visit may allocate or store.
pub(super) fn image_remembered_headers() -> Vec<*mut GcHeader> {
    if !agent_uses_image() {
        return Vec::new();
    }
    IMAGE_REMEMBERED.with(|set| {
        set.borrow()
            .iter()
            .map(|&header| header as *mut GcHeader)
            .collect()
    })
}

/// Is the image cell `header` remembered on this agent?
pub(crate) fn image_cell_remembered(header: *const GcHeader) -> bool {
    IMAGE_REMEMBERED.with(|set| set.borrow().contains(&(header as usize)))
}

/// The cells a collection visits as root objects. A minor needs only the
/// remembered ones: a cell holding no collectable child has nothing young to
/// keep. A full trace also visits the cells whose shape is not static image
/// data ([`cell_shape_needs_visit`]), because visiting an object does more
/// than mark its slots: the layout visitor notes the object as its shape's
/// carrier and emits the shape record's keys edge
/// (`visit_gc_layout_slot_descriptors_inline`). Shape records are weak with
/// respect to receivers, so an image object no trace visited would lose its
/// shape's keys (and the record) at the first full collection, even with no
/// heap child of its own. A static record with image keys (WRT step 2) is
/// never pruned and its keys never die, so a cell on it needs no visit.
///
/// That walk covers the realm only. A program cell is visited iff it is
/// remembered: every event that makes one need a visit remembers it where it
/// happens: a collectable child stored (the barrier's image arm, including
/// the span, relocation and growth-stub paths), a shape stamp onto a record
/// that needs a carrier ([`note_program_cell_restamped`]), overflow storage
/// (linked through the object's meta record, a barriered child), and the
/// image's own state at arming ([`reconstruct_image_remembered_set`]). A
/// program Array of numbers is never visited. `IMAGE_REMEMBERED` only grows:
/// nothing outside tests (`forget_for_tests`) removes a cell, which is what
/// makes "visited iff remembered" sound once a cell is remembered.
fn root_cells(minor_only: bool) -> Vec<*mut GcHeader> {
    let mut cells = image_remembered_headers();
    if minor_only || !agent_uses_image() {
        return cells;
    }
    crate::value::addr_class::realm::for_each_cell(&mut |header| {
        if !image_cell_remembered(header) && unsafe { cell_shape_needs_visit(header) } {
            cells.push(header);
        }
    });
    cells
}

/// Does a full trace have to visit the program cell `header` for its shape's
/// sake? Only an object carries a shape record the layout visitor notes
/// (`gc_type_is_object`); every other heap word of any cell is a slot the
/// barrier remembers when it is stored. A closure's ShapeId is never traced
/// through the closure (its visit is captures and `props`): a keyed Function
/// shape is an external carrier the shape table roots (`closure::shape`'s
/// mint), and its own values and keys live in its bag, installed with the
/// barrier.
unsafe fn program_cell_shape_needs_visit(header: *mut GcHeader) -> bool {
    crate::gc_type_is_object!((*header).obj_type) && cell_shape_needs_visit(header)
}

/// A shape stamp on the live object at `addr` (the stamp funnels' old-carrier
/// branch): a program cell now on a record that needs a carrier is
/// remembered, so every full trace visits it ([`root_cells`]). One range test
/// for any other receiver. The old-carrier note roots the keys from the next
/// cycle on; the current open cycle relies on the SATB pre-store and the
/// carrier-candidate shade.
#[inline]
pub(crate) fn note_program_cell_restamped(addr: usize) {
    if crate::value::addr_class::program_image::contains(addr) {
        remember_restamped_program_cell(addr);
    }
}

#[cold]
#[inline(never)]
fn remember_restamped_program_cell(addr: usize) {
    if unsafe { program_cell_shape_needs_visit((addr - GC_HEADER_SIZE) as *mut GcHeader) } {
        remember_image_cell(addr);
    }
}

/// Does a full trace have to visit this cell for its shape's sake? Not when
/// the shape record is static and its keys are image data (or it has none):
/// such a record and its keys outlive every trace without a carrier. Every
/// other case (a dynamic shape with heap keys, a static record whose keys
/// are a heap list, an unknown word) is visited.
unsafe fn cell_shape_needs_visit(header: *mut GcHeader) -> bool {
    #[cfg(test)]
    if sabotage::knocked(sabotage::DYNAMIC) {
        return false;
    }
    if crate::gc_type_is_array!((*header).obj_type)
        && (*header).gc_flags & GC_FLAG_SHAPE_SHARED != 0
    {
        return false;
    }
    if crate::gc_type_is_not_object!((*header).obj_type) {
        return true;
    }
    let object = (header as *mut u8).add(GC_HEADER_SIZE) as *const crate::object::ObjectHeader;
    let word = crate::codegen_abi::LayoutWord((*object).parent_class_id);
    match crate::object::shapes::shape_record_for_word(word) {
        Some(record) => {
            let keys = record.keys();
            !(record.is_static_record()
                && (keys == 0 || crate::value::addr_class::realm::is_image_object(keys as usize)))
        }
        None => true,
    }
}

/// Test-only: the cells a full trace visits as roots.
#[cfg(test)]
pub(crate) fn full_trace_roots() -> Vec<*mut GcHeader> {
    root_cells(false)
}

/// Mark the children of the root cells ([`root_cells`]). A minor marks young
/// and malloc children only (an old child marked by a minor would keep a
/// stray mark that the minor's sweep never clears); a full marks every child
/// and observes native handles, as tracing any object does. Returns the
/// number of newly marked children.
#[cold]
#[inline(never)]
pub(super) fn mark_image_roots(valid_ptrs: &ValidPointerSet, minor_only: bool) -> usize {
    #[cfg(test)]
    if sabotage::knocked(sabotage::ROOTS) {
        return 0;
    }
    let mut marked = 0usize;
    for header in root_cells(minor_only) {
        unsafe {
            visit_cell_slots(header, &mut |slot| {
                let bits = slot.read();
                let newly = if minor_only {
                    try_mark_young_value_as_seed(bits, valid_ptrs)
                } else if bits >> 48 == 0 {
                    // A raw pointer word (a closure's `props`, a meta record):
                    // exact membership decides, as for a raw root.
                    bits != 0 && try_mark_raw_root_addr(bits as usize, valid_ptrs)
                } else {
                    try_mark_value(bits, valid_ptrs)
                };
                marked += usize::from(newly);
            });
        }
    }
    marked
}

/// The copying minor's root pass over the remembered image cells: each young
/// child is copied and the slot rewritten; nothing is re-remembered (the cell
/// stays in this set). Returns the number of slots that changed.
#[cold]
#[inline(never)]
pub(super) unsafe fn visit_image_roots_copying<const DIAGNOSTICS: bool>(
    collector: &mut CopyingNurseryCollector,
) -> usize {
    #[cfg(test)]
    if sabotage::knocked(sabotage::COPY) {
        return 0;
    }
    let mut rewritten = 0usize;
    for header in image_remembered_headers() {
        let mut changed = false;
        visit_cell_slots(header, &mut |slot| {
            let before = slot.read();
            collector.visit_image_root_slot::<DIAGNOSTICS>(slot, header);
            changed |= slot.read() != before;
            rewritten += usize::from(slot.read() != before);
        });
        if changed && (*header).gc_flags & GC_FLAG_FORWARDED == 0 {
            run_gc_rewrite_hook(
                (*header).obj_type,
                (header as *mut u8).add(GC_HEADER_SIZE) as usize,
            );
        }
    }
    rewritten
}

/// The copying minor's pinned-young preflight over the same slots.
#[cold]
#[inline(never)]
pub(super) unsafe fn preflight_image_roots(checker: &mut CopyingNurseryPreflight) {
    for header in image_remembered_headers() {
        visit_cell_slots(header, &mut |slot| checker.check_bits(slot.read()));
    }
}

/// After a collection that moved objects without the copying minor's own
/// rewrite (evacuating cycles, old-generation defragmentation, idle
/// compaction): rewrite the forwarded slots of the cells a full trace visits
/// ([`root_cells`]): the visit also rewrites the shape record's keys
/// word an image object may be the only carrier of.
#[cold]
#[inline(never)]
pub(super) fn rewrite_image_roots(valid_ptrs: &ValidPointerSet) {
    #[cfg(test)]
    if sabotage::knocked(sabotage::REWRITE) {
        return;
    }
    for header in root_cells(false) {
        unsafe {
            // `rewrite_heap_object_fields` skips a forwarded header (a heap
            // original is dead); a forwarded image cell is a live root whose
            // forwarding word must follow its head.
            match forwarded_cell_slot(header) {
                Some(slot) => rewrite_mutable_slot(slot, valid_ptrs),
                None => rewrite_heap_object_fields::<{ cfg!(test) }>(header, valid_ptrs),
            }
        }
    }
}

/// Every image cell, remembered or not, for the verifiers: a verifier must
/// not trust the set it checks.
pub(super) fn for_each_image_cell(mut visit: impl FnMut(*mut GcHeader)) {
    if agent_uses_image() {
        crate::value::addr_class::realm::for_each_cell(&mut visit);
        crate::value::addr_class::program_image::for_each_cell(&mut visit);
    }
}

/// The sabotage gate (`PERRY_GC_VERIFY_EVACUATION`'s old→young check): every
/// image cell holding a collectable child must be remembered, whatever the
/// child's generation. A store that bypassed the barrier leaves its cell out.
#[cold]
#[optimize(size)]
#[inline(never)]
pub(super) fn verify_image_cells_remembered(stats: &mut OldYoungEdgeVerifyStats) {
    for_each_image_cell(|header| unsafe {
        stats.checked_old_objects = stats.checked_old_objects.saturating_add(1);
        let remembered = image_cell_remembered(header);
        visit_cell_slots(header, &mut |slot| {
            if !slot.is_parent_owned() {
                return;
            }
            let child = decode_heap_addr(slot.read());
            if child == 0 || !image_child_is_collectable(child) {
                return;
            }
            stats.checked_old_to_young_edges = stats.checked_old_to_young_edges.saturating_add(1);
            if !remembered {
                let child_type = (*header_from_user_ptr(child as *const u8)).obj_type;
                stats.record_missing_diag(
                    header as usize,
                    slot.slot as usize,
                    child,
                    (*header).obj_type,
                    child_type,
                    false,
                    true,
                );
            }
        });
    });
}

/// Test-only: forget this agent's remembered image cells (the image is
/// process-wide and the tests restore its cells between them).
#[cfg(test)]
pub(crate) fn forget_for_tests() {
    IMAGE_REMEMBERED.with(|set| set.borrow_mut().clear());
}

/// Test-only knockouts: each disables one clause of the image contract so its
/// test can show the failure the clause prevents (a test must be able to
/// fail).
#[cfg(test)]
pub(crate) mod sabotage {
    use std::cell::Cell;

    pub(crate) const BARRIER: u8 = 1 << 0;
    pub(crate) const ROOTS: u8 = 1 << 1;
    pub(crate) const COPY: u8 = 1 << 2;
    pub(crate) const REWRITE: u8 = 1 << 3;
    pub(crate) const RECONSTRUCT: u8 = 1 << 4;
    pub(crate) const FORWARD: u8 = 1 << 5;
    /// The full trace's shape selection: no cell is visited for its shape.
    pub(crate) const DYNAMIC: u8 = 1 << 6;
    /// The weak target rule (`weakref::weak_target_is_immortal`): back to
    /// the old predicate, which kept only a well-known symbol.
    pub(crate) const WEAK: u8 = 1 << 7;

    thread_local! {
        static KNOCKED: Cell<u8> = const { Cell::new(0) };
    }

    thread_local! {
        static BULK_KNOCKED: Cell<bool> = const { Cell::new(false) };
    }

    /// The bulk-rewrite gate (`bulk_store_parent_owes_barriers`): back to the
    /// old-generation-only test.
    pub(crate) fn bulk_knocked() -> bool {
        BULK_KNOCKED.with(Cell::get)
    }

    pub(crate) struct BulkGuard(bool);

    impl BulkGuard {
        pub(crate) fn arm() -> Self {
            Self(BULK_KNOCKED.with(|k| k.replace(true)))
        }
    }

    impl Drop for BulkGuard {
        fn drop(&mut self) {
            BULK_KNOCKED.with(|k| k.set(self.0));
        }
    }

    pub(crate) fn knocked(clause: u8) -> bool {
        KNOCKED.with(Cell::get) & clause != 0
    }

    pub(crate) struct Guard(u8);

    impl Guard {
        pub(crate) fn arm(clauses: u8) -> Self {
            Self(KNOCKED.with(|k| k.replace(k.get() | clauses)))
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            let prior = self.0;
            KNOCKED.with(|k| k.set(prior));
        }
    }
}

pub(super) unsafe fn visit_leaf_service_roots(mut visit: impl FnMut(u64)) {
    for header in image_remembered_headers() {
        visit_cell_slots(header, &mut |slot| visit(slot.read()));
    }
}

/// Visit only the words owned by the image cell, by offset from its header.
/// Shape and prototype roots live outside the bytes copied into the image.
///
/// # Safety
/// `header` addresses a live cell and the visitor must not collect.
pub(crate) unsafe fn visit_own_slots(header: usize, mut visit: impl FnMut(usize, u64)) {
    unsafe {
        visit_cell_slots_raw(header as *mut GcHeader, &mut |slot, bits, own| {
            if own {
                visit(slot - header, bits);
            }
        });
    }
}

/// The traced slots of `header` as (slot address, word, parent owned), for
/// the image run. A slot that is not parent owned is a runtime root the
/// receiver's tracing also emits (its shape record's keys and prototype
/// words): it lives in that record, outside the cell.
pub(crate) unsafe fn visit_cell_slots_raw(
    header: *mut GcHeader,
    visit: &mut dyn FnMut(usize, u64, bool),
) {
    unsafe {
        visit_cell_slots(header, &mut |slot| {
            visit(slot.slot as usize, slot.read(), slot.is_parent_owned())
        })
    }
}
