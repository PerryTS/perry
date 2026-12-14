//! Evacuating the realm image into this agent's heap (DESIGN §2.5, owner
//! decision §7.1): the mechanism a worker agent's realm is born by.
//!
//! Realm objects and function cells are copied into an ordinary heap cell of its type and size,
//! then the layout tracer visits each copy's traced slots and rewrites every
//! slot that names an image cell to the same offset in that cell's copy.
//! Pointers to image strings, `JsFunctionInfo` statics and atoms lie outside
//! the range and stay. No relocation list exists: the layouts are the
//! relocation information, so a pointer no layout describes would survive
//! the evacuation and be shared between agents. [`words_pointing_into_image`]
//! is the check for that (DESIGN §6 risk 3).
use super::*;

/// The copies one evacuation made, in image address order:
/// `(image header, size, copy header)`. The caller keeps it only to find the
/// copies of its roots (the global object); nothing retains it.
pub(crate) struct RealmEvacuation {
    cells: Vec<(usize, usize, usize)>,
}

impl RealmEvacuation {
    /// The forwarding rule: an address inside an image cell moves to the same
    /// offset inside that cell's copy. `None` outside every image cell.
    pub(crate) fn forward(&self, addr: usize) -> Option<usize> {
        let index = self
            .cells
            .partition_point(|&(header, _, _)| header <= addr)
            .checked_sub(1)?;
        let (header, size, copy) = self.cells[index];
        (addr < header + size).then(|| copy + (addr - header))
    }

    /// The copy headers, in image address order.
    pub(crate) fn copies(&self) -> impl Iterator<Item = *mut GcHeader> + '_ {
        self.cells.iter().map(|&(_, _, copy)| copy as *mut GcHeader)
    }

    pub(crate) fn cell_count(&self) -> usize {
        self.cells.len()
    }
}

/// A word naming an image address, forwarded with its tag kept: a tagged
/// pointer (object, string, bigint) or a raw pointer word.
fn forward_bits(evacuation: &RealmEvacuation, bits: u64) -> Option<u64> {
    #[cfg(test)]
    if super::image_cells::sabotage::knocked(super::image_cells::sabotage::FORWARD) {
        return None;
    }
    let tag = bits & TAG_MASK;
    let (addr, tag) = if bits >> 48 == 0 {
        (bits as usize, 0)
    } else if tag == POINTER_TAG || tag == STRING_TAG || tag == BIGINT_TAG {
        ((bits & POINTER_MASK) as usize, tag)
    } else {
        return None;
    };
    evacuation
        .forward(addr)
        .map(|new_addr| tag | new_addr as u64)
}

/// Does `bits` (a tagged pointer or a raw pointer word) name a CTEVAL program
/// cell (`value::addr_class::program_image`)?
fn names_program_cell(bits: u64) -> bool {
    let tag = bits & TAG_MASK;
    let addr = if bits >> 48 == 0 {
        bits as usize
    } else if tag == POINTER_TAG || tag == STRING_TAG || tag == BIGINT_TAG {
        (bits & POINTER_MASK) as usize
    } else {
        return false;
    };
    crate::value::addr_class::program_image::contains(addr)
}

/// Copy every realm cell into this agent's heap and forward the copies' slots.
/// No collection runs in between: the copies are unreachable until the caller
/// roots what it needs.
pub(crate) fn evacuate_realm_image() -> RealmEvacuation {
    let _no_collection = GcSuppressScope::new();
    let mut cells = Vec::new();
    crate::value::addr_class::realm::for_each_cell(&mut |header| unsafe {
        // Canonical lists are immutable facts shared by all agents. Their
        // addresses, including prefix/interior addresses, never forward.
        if crate::gc_type_is_array!((*header).obj_type)
            && (*header).gc_flags & GC_FLAG_SHAPE_SHARED != 0
        {
            return;
        }
        // The source is a static realm cell, never a program cell: the walk is
        // the realm section's, whose cells never grow into stubs. A program
        // cell is the primary agent's (written and grown after the image), so
        // copying one would hand this agent primary-heap pointers no collector
        // of its own sees; a worker evaluates its modules itself instead.
        debug_assert!(
            !crate::value::addr_class::program_image::contains(header as usize + GC_HEADER_SIZE),
            "the realm copy reached a program cell"
        );
        debug_assert_eq!(
            (*header).gc_flags & GC_FLAG_FORWARDED,
            0,
            "a realm cell is never a forwarding stub"
        );
        let source = header;
        #[cfg(debug_assertions)]
        if crate::gc_type_is_object!((*source).obj_type) {
            crate::object::static_shapes::debug_assert_static_row_born(
                (*((source as *const u8).add(GC_HEADER_SIZE)
                    as *const crate::object::ObjectHeader))
                    .parent_class_id,
            );
        }
        let size = (*header).size as usize;
        let payload = size - GC_HEADER_SIZE;
        let user = crate::arena::arena_alloc_gc(payload, 8, (*header).obj_type);
        let copy = header_from_user_ptr(user);
        // Kind facts live in `_reserved` (an object's [[Call]] bit); the
        // allocator owns the flags and size.
        (*copy)._reserved = (*source)._reserved;
        // GC_STORE_AUDIT(INIT): an unpublished copy, filled byte for byte; its
        // pointer slots are forwarded and barriered below.
        std::ptr::copy_nonoverlapping((source as *const u8).add(GC_HEADER_SIZE), user, payload);
        if crate::gc_type_is_object!((*copy).obj_type)
            && !crate::arena::pointer_in_nursery(user as usize)
        {
            // What an old-generation birth of this layout records.
            let word = crate::codegen_abi::LayoutWord(
                (*(user as *const crate::object::ObjectHeader)).parent_class_id,
            );
            crate::object::shapes::note_old_generation_carrier(
                crate::object::shapes::shape_record_for_word(word),
            );
        }
        cells.push((header as usize, size, copy as usize));
    });
    let evacuation = RealmEvacuation { cells };
    for copy in evacuation.copies() {
        let user = unsafe { (copy as *mut u8).add(GC_HEADER_SIZE) } as usize;
        unsafe {
            visit_gc_rewrite_slots::<{ cfg!(test) }>(copy, |slot| {
                // A realm word naming a program cell was written by the
                // primary agent: copying it would hand this agent the
                // primary's module value. Cold (once per agent birth), so
                // checked in every build.
                assert!(
                    !names_program_cell(slot.read()),
                    "a worker's realm copy would name a program cell ({:#x}): a primary-written \
                     cell is never a source",
                    slot.read()
                );
                let Some(new_bits) = forward_bits(&evacuation, slot.read()) else {
                    return;
                };
                slot.write(new_bits);
                runtime_write_barrier_gc_slot(user, slot.slot as usize, new_bits);
            });
        }
    }
    evacuation
}

/// Every word of every copy, described by a layout or not, that still names an
/// address in the image range: `(word address, bits)`. Empty after a correct
/// evacuation; a non-empty answer is a pointer the layouts do not describe.
pub(crate) fn words_pointing_into_image(evacuation: &RealmEvacuation) -> Vec<(usize, u64)> {
    let (start, end) = crate::value::addr_class::realm::bounds();
    let mut found = Vec::new();
    for copy in evacuation.copies() {
        let size = unsafe { (*copy).size } as usize;
        let mut at = copy as usize + GC_HEADER_SIZE;
        while at + 8 <= copy as usize + size {
            let bits = unsafe { std::ptr::read(at as *const u64) };
            let addr = if bits >> 48 == 0 {
                bits as usize
            } else {
                (bits & POINTER_MASK) as usize
            };
            if (start..end).contains(&addr)
                && !unsafe {
                    crate::value::addr_class::realm::header(addr).is_some_and(|h| {
                        crate::gc_type_is_array!(h.as_ref().obj_type)
                            && h.as_ref().gc_flags & GC_FLAG_SHAPE_SHARED != 0
                    })
                }
            {
                found.push((at, bits));
            }
            at += 8;
        }
    }
    found
}
