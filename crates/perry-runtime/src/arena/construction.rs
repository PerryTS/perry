//! Allocation state for a synchronous, collection-suppressed construction.
//!
//! This bumps the page heap's own class states, the ones every other young
//! birth bumps; it reserves no slab, creates no second heap and changes no
//! object's lifetime. Regular allocations interleave because both move the
//! same cursor, and the end of the window has nothing to hand back.

pub(crate) struct ConstructionBatch {
    /// This thread's class states, looked up once for the window.
    births: crate::pheap::OpenRuns,
}

impl ConstructionBatch {
    /// Publish old-to-young edges from completed JSON slots.
    ///
    /// A cell of this window is young: nothing collects while it is open. An
    /// old parent is listed slot by slot, as the remembered set keeps them
    /// (`pheap::remset`): one remembered slot says nothing about its page.
    ///
    /// # Safety
    /// `parent` is a completed cell and `slots` its `len` initialized slots.
    #[inline]
    pub(crate) unsafe fn finish_json_slots(&self, parent: *mut u8, slots: *const u64, len: usize) {
        debug_assert!(
            !crate::gc::image_cells::is_image_cell(parent as usize),
            "finish_json_slots: image cell parent"
        );
        if crate::pheap::is_old(parent.sub(crate::gc::GC_HEADER_SIZE)) {
            crate::gc::runtime_write_barrier_newborn_slots(parent as usize, slots, len);
        }
    }

    /// The caller must keep collection suppressed, permit no user callbacks,
    /// and finish every payload before leaving that window. Refuse birth
    /// flags. An open marking cycle needs nothing here: it marks what stood at
    /// its start, and a cell handed out since then is no part of that.
    pub(crate) unsafe fn new() -> Option<Self> {
        #[cfg(feature = "external-gc")]
        if crate::gc::host_active() {
            return None;
        }
        assert!(crate::gc::gc_is_suppressed());
        if crate::gc::gc_birth_extra_flags() != 0 {
            return None;
        }
        Some(Self {
            births: crate::pheap::OpenRuns::of_thread(),
        })
    }

    /// Allocate a final, ordinary young cell from the open page of its class.
    /// Null requests the unchanged allocator: it opens the next page behind
    /// the trigger and places large cells. The successful arm has no TLS
    /// lookup, GC trigger or registration.
    ///
    /// Only JSON cell types are admitted: none of them has a finalize hook.
    #[inline]
    pub(crate) unsafe fn try_alloc(&mut self, size: usize, obj_type: u8) -> *mut u8 {
        use crate::gc::{GC_FLAG_ARENA, GC_HEADER_SIZE, GcHeader};
        debug_assert!(matches!(
            obj_type,
            crate::gc_object_type_pat!() | crate::gc_array_type_pat!() | crate::gc::GC_TYPE_STRING
        ));
        debug_assert!(!super::allocators::hook_kind(obj_type));
        let Some(total) = size.checked_add(GC_HEADER_SIZE + 7).map(|n| n & !7) else {
            return std::ptr::null_mut();
        };
        if total > crate::pheap::MAX_SMALL_BYTES {
            return std::ptr::null_mut();
        }
        let class = crate::pheap::class_of(total);
        let mut raw = self.births.bump(class);
        if raw.is_null() {
            raw = Self::from_next_run(class, total, obj_type);
            if raw.is_null() {
                return raw;
            }
        }
        // One aligned word: `GcHeader` is eight initialized bytes.
        let image = std::mem::transmute::<GcHeader, u64>(GcHeader {
            obj_type,
            gc_flags: GC_FLAG_ARENA,
            _reserved: 0,
            size: total as u32,
        });
        // GC_STORE_AUDIT(INIT): initialize a fresh GC allocation header.
        raw.cast::<u64>().write(image);
        raw.add(GC_HEADER_SIZE)
    }

    /// A cell from the next free run of the open page, or null. While the
    /// allocation sampler or the startup census counts births a run is one
    /// cell, so each birth of the window comes through here or the unchanged
    /// allocator and is counted.
    #[cold]
    #[inline(never)]
    fn from_next_run(class: u8, total: usize, obj_type: u8) -> *mut u8 {
        if !crate::pheap::next_run_of_page(crate::pheap::state_id(class, false)) {
            return std::ptr::null_mut();
        }
        super::alloc_sample::note(total, obj_type);
        let raw = crate::pheap::alloc_small(class, false);
        crate::snap_census::birth(raw, total);
        #[cfg(perry_gc_instruments)]
        super::alloc_sample::placed(raw, total, obj_type);
        raw
    }
}
