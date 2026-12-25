//! No-safepoint helpers for replacing array backing storage.
use super::{array_elements_ptr, ArrayHeader};
use crate::{gc, value};

/// Install an array-growth forwarding stub after `tracked_header_for` proves
/// allocator ownership of `old_user_addr`. Keeping the classifier injectable
/// makes the below-2-TiB macOS case deterministic without mapping a fixed low
/// virtual address in the test process.
///
/// # Safety
/// The classifier must return the live header for `old_user_addr`, and
/// `new_user_addr` must be a live array allocation.
#[inline]
pub(in crate::array) unsafe fn install_array_growth_forwarding_with(
    old_user_addr: usize,
    new_user_addr: *mut u8,
    tracked_header_for: impl FnOnce(usize) -> Option<std::ptr::NonNull<gc::GcHeader>>,
) -> bool {
    let Some(header) = tracked_header_for(old_user_addr) else {
        return false;
    };
    let header = header.as_ptr();
    if crate::gc_type_is_not_array!((*header).obj_type) {
        return false;
    }
    // The shape of the cell the classifier proved, not of the caller's word
    // (the injected-classifier tests hand a synthetic address).
    match growth_stub_source(header as usize + gc::GC_HEADER_SIZE) {
        GrowthStubSource::Image => {
            // An immortal image cell: the stub is a barriered root store.
            gc::image_cells::install_image_forwarding(header, new_user_addr);
            crate::array::forwarding::note_array_growth_stub();
            return true;
        }
        GrowthStubSource::Collected => {}
        GrowthStubSource::Foreign => {
            #[cfg(feature = "external-gc")]
            if gc::host_active() {
                gc::host_array_growth_transfer(old_user_addr, new_user_addr as usize);
            } else {
                return false;
            }
            #[cfg(not(feature = "external-gc"))]
            return false;
        }
    }
    // The backing becomes a growth stub: its words stop being slots while
    // they still name the moved children, so their remembered bits go with it
    // (the relocation already carried them to the replacement, or the replay
    // re-derived them there). A bit left on a stub names a word no collector
    // rewrites; once a full frees the child, the next minor would follow it
    // into reused memory.
    crate::arena::remembered_range_clear(header as usize, (*header).size as usize);
    gc::set_forwarding_address(header, new_user_addr);
    crate::array::forwarding::note_array_growth_stub();
    true
}

/// Who owns the cell a growth retires into a forwarding stub: the shape of
/// its address, never a header flag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::array) enum GrowthStubSource {
    /// A cell on an arena page (any generation): the collectors own it; the
    /// stub is retained until unreachable and its target must not be a
    /// copying-nursery cell when the source is old.
    Collected,
    /// A CTEVAL program cell (`program_image`): immortal, never moves, its
    /// forwarding word is a root of every collection
    /// (`gc::image_cells::install_image_forwarding`). A realm cell is static
    /// and never grows, so it is not one.
    Image,
    /// Anything else: an external host heap's cell (the host transfers the
    /// identity) or an allocation no growth may retire. A tracked malloc
    /// Array does not exist: Arrays are born on arena pages (young, old,
    /// young large) or in the program image; only the external host allocates
    /// them elsewhere. A realm Array that would grow lands here too.
    Foreign,
}

/// Classify a growth source by its address (see [`GrowthStubSource`]).
#[inline]
pub(in crate::array) fn growth_stub_source(user_addr: usize) -> GrowthStubSource {
    if crate::value::addr_class::program_image::contains(user_addr) {
        GrowthStubSource::Image
    } else if crate::arena::classify_heap_space_in_range(user_addr).is_some() {
        // The page proof `try_read_tracked_gc_header` admits arena storage by.
        GrowthStubSource::Collected
    } else {
        GrowthStubSource::Foreign
    }
}

/// No safepoint or user code. The replacement is unpublished and a dense
/// source's full logical length was copied before retiring its old backing.
pub(super) unsafe fn initialize_growth_slack(arr: *mut ArrayHeader, used: usize, capacity: usize) {
    let elements = array_elements_ptr(arr) as *mut u64;
    // Through `black_box` the pattern is not a constant, so the loop stays a
    // few inline vector stores instead of becoming a `memset_pattern16` call,
    // whose setup cost more than a 16- or 32-slot growth slack itself.
    let hole = std::hint::black_box(value::TAG_HOLE);
    for i in used..capacity {
        // GC_STORE_AUDIT(INIT): unpublished slack contains only TAG_HOLE.
        elements.add(i).write(hole);
    }
}

/// Lengthen `arr` where it stands when it is the most recent allocation in
/// the nursery block the inline bump state has open: bump that state by the
/// extra slots and widen the array over them. True when it did.
///
/// Elements sit at the tail of an array's allocation
/// (`storage::array_elements_ptr`: the end of the cell minus `capacity`
/// words), so growing the cell's size and `capacity` by the same number of
/// words leaves the element base, the front offset, any named-property
/// reserve and every copied slot exactly where they were. The new words are
/// filled with `TAG_HOLE`, as a fresh slack would be.
///
/// Equivalent to the copying grow it replaces for everything that can
/// observe the heap, because the extended cell is indistinguishable from a
/// fresh birth of the larger size at the same address:
/// * the bump moves exactly as `arena::try_inline_bump` would for the extra
///   bytes, under the same refusals (an open block, the permitted bound — 0
///   while births are black — no allocation sampling, the inline size cap);
/// * the object-start bitmap records starts only, and the start is unchanged;
/// * the header's `_reserved` layout facts, `length`, `named` and the EK word
///   are untouched, and address-keyed records stay valid because the address
///   does;
/// * the size stays a young, small cell (no large-object storage), and a
///   tenured, forwarded or marked header never qualifies.
///
/// No allocation, safepoint or user code.
///
/// # Safety
/// `arr` is a live, forwarding-resolved array head, `header` its GC header,
/// and `new_capacity > (*arr).capacity`.
#[inline(always)]
pub(super) unsafe fn try_extend_in_place(
    arr: *mut ArrayHeader,
    header: *mut gc::GcHeader,
    new_capacity: u32,
) -> bool {
    #[cfg(test)]
    if !IN_PLACE_IN_TESTS.with(std::cell::Cell::get) {
        return false;
    }
    let old_capacity = (*arr).capacity;
    debug_assert!(new_capacity > old_capacity);
    if crate::gc::mark_state::flags(header)
        & (gc::GC_FLAG_TENURED | gc::GC_FLAG_FORWARDED | gc::GC_FLAG_MARKED)
        != 0
        || (*header).gc_flags & gc::GC_FLAG_ARENA == 0
    {
        return false;
    }
    let old_total = (*header).size as usize;
    let extra = (new_capacity - old_capacity) as usize * std::mem::size_of::<u64>();
    let new_total = old_total + extra;
    // Same refusals as the inline bump, plus the large-object ceiling a fresh
    // birth of `new_total` bytes would have to respect.
    if new_total >= 16 * 1024
        || gc::is_large_object_total_size_for_type(new_total, gc::GC_TYPE_ARRAY)
        || !crate::arena::alloc_sample::runtime_bump_permitted()
    {
        return false;
    }
    let state = &mut *crate::arena::hot_inline_state();
    if state.data.is_null() {
        return false;
    }
    let cursor = state.data as usize + state.offset;
    if header as usize + old_total != cursor {
        return false;
    }
    let next = state.offset + extra;
    if next > state.size {
        return false;
    }
    state.offset = next;
    // GC_STORE_AUDIT(POINTER_FREE): the cell's scalar size word, widened over
    // bytes this thread's bump region just handed to it.
    (*header).size = new_total as u32;
    (*arr).capacity = new_capacity;
    // The element base is unchanged (see above); the slots past the old
    // capacity are the new words.
    initialize_growth_slack(arr, old_capacity as usize, new_capacity as usize);
    true
}

#[cfg(test)]
thread_local! {
    static IN_PLACE_IN_TESTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Unit tests opt in to growth in place. Many runtime fixtures grow the most
/// recent birth precisely to obtain a forwarding stub (their premise is
/// "pushing past capacity reallocates"), so under `cfg(test)` growth copies
/// unless this guard is held; the in-place arm's own tests hold it.
#[cfg(test)]
pub(crate) struct GrowInPlaceTestGuard(bool);

#[cfg(test)]
impl GrowInPlaceTestGuard {
    pub(crate) fn on() -> Self {
        Self(IN_PLACE_IN_TESTS.with(|c| c.replace(true)))
    }
}

#[cfg(test)]
impl Drop for GrowInPlaceTestGuard {
    fn drop(&mut self) {
        IN_PLACE_IN_TESTS.with(|c| c.set(self.0));
    }
}

/// After a growth: the store of a formerly sparse Array (`length > capacity`
/// before) now covers indices whose elements still live in its named layout.
/// A read below `capacity` is a slot read and never consults that layout, so
/// every such element moves into its slot here; otherwise it would read as a
/// hole from now on. An index with an accessor stays where it is: the
/// descriptor path answers for it before any slot is read, and its slot only
/// says that the element is there. Attributes of a data
/// element stay with its key in the named layout, as for an element that was in
/// the store when it was defined; only its value moves.
///
/// Returns the live head (the removals from the named layout are rooted).
///
/// # Safety
/// `arr` is a live, forwarding-resolved plain Array head whose slots
/// `[0, capacity)` are initialized.
#[cold]
#[inline(never)]
pub(super) unsafe fn adopt_sparse_indices(
    arr: *mut ArrayHeader,
    old_capacity: u32,
) -> *mut ArrayHeader {
    let covered = (*arr).capacity.min((*arr).length);
    let mut adopted: Vec<u32> = crate::array::named_props::array_named_property_names(arr, false)
        .into_iter()
        .filter_map(|name| crate::object::canonical_array_index(&name))
        .filter(|&index| index < covered)
        .collect();
    if adopted.is_empty() {
        return arr;
    }
    adopted.sort_unstable();
    adopted.dedup();
    let descriptors = crate::array::array_has_element_descriptors(arr);
    let scope = gc::RuntimeHandleScope::new();
    let head = scope.root_raw_mut_ptr(arr);
    for index in adopted {
        let key = index.to_string();
        let arr = head.with_mut_ptr::<ArrayHeader, _>(|head_ptr| head_ptr);
        let attrs = if descriptors {
            // The key of an element that was in the store already carries only
            // its attributes: its value is the slot's.
            if index < old_capacity {
                continue;
            }
            if crate::object::get_accessor_descriptor(arr as usize, &key).is_some() {
                // The slot of an accessor holds `undefined`, as for one defined
                // inside the store: a hole is not listed as an own key.
                crate::array::note_array_slot(arr, index as usize, crate::value::TAG_UNDEFINED);
                continue;
            }
            crate::object::get_property_attrs(arr as usize, &key)
                .filter(|attrs| !(attrs.writable() && attrs.enumerable() && attrs.configurable()))
        } else {
            None
        };
        let Some(value) = crate::array::named_props::array_named_property_get_by_name(arr, &key)
        else {
            continue;
        };
        crate::array::note_array_slot(arr, index as usize, value.to_bits());
        if attrs.is_some() {
            // A key that is not configurable is not deleted.
            head.with_mut_ptr::<ArrayHeader, _>(|head_ptr| {
                crate::object::clear_property_attrs(head_ptr as usize, &key)
            });
        }
        head.with_mut_ptr::<ArrayHeader, _>(|head_ptr| {
            crate::array::named_props::array_named_property_delete_by_name(head_ptr, &key)
        });
        if let Some(attrs) = attrs {
            head.with_mut_ptr::<ArrayHeader, _>(|head_ptr| {
                crate::object::set_property_attrs(head_ptr as usize, key, attrs)
            });
        }
    }
    head.with_mut_ptr::<ArrayHeader, _>(|head_ptr| head_ptr)
}
