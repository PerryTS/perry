//! WeakRef and FinalizationRegistry on a host heap (host version 3).
//!
//! The host enumerates these holders through the weak-collection adapter while
//! it traces (`perry_gc_visit_weak_collection_v2`: weak slots weak, everything
//! else strong) and runs [`clear_dead_slots`] for each after its ephemeron
//! fixed point, before any sweep. The weak slots are the ones
//! [`is_weak_target_trace_slot`] names, and the tombstone / enqueue steps are
//! the standalone collector's own, over [`HostLiveness`]. No holder list is
//! walked here.
use super::*;
use std::cell::Cell;

/// Is `header` a holder the host weak pass enumerates: a WeakRef, a
/// finalization record (weak target and token), or a registry (no weak slot;
/// its clear pass queues the cleanup jobs of its collected records)?
///
/// # Safety
/// `header` is a readable host-owned GC header.
pub(crate) unsafe fn is_host_weak_holder(header: *mut crate::gc::GcHeader) -> bool {
    if crate::gc_type_is_not_object!((*header).obj_type) {
        return false;
    }
    let obj = (header as *mut u8).add(crate::gc::GC_HEADER_SIZE) as *const ObjectHeader;
    matches!(
        (*obj).class_id,
        CLASS_ID_WEAKREF | CLASS_ID_FINALIZATION_RECORD | CLASS_ID_FINALIZATION_REGISTRY
    )
}

/// Final liveness from the host query: 1 alive, 2 dead, anything else unknown.
/// A weak slot names a host-owned cell or an immortal key (admission,
/// `host_weak_key_is_valid`), decided before the query; an unknown answer is
/// a protocol error.
struct HostLiveness<'a> {
    query: &'a dyn Fn(usize) -> u32,
    cleared: Cell<u32>,
    failed: Cell<bool>,
}

impl HostLiveness<'_> {
    fn live_address(&self, bits: u64) -> Option<usize> {
        if bits & TAG_MASK != POINTER_TAG {
            return None;
        }
        let address = (bits & POINTER_MASK) as usize;
        if (self.query)(address) != 1 {
            self.failed.set(true);
            return None;
        }
        let current = crate::value::resolve_forwarding(address);
        if current != address && (self.query)(current) != 1 {
            self.failed.set(true);
            return None;
        }
        Some(current)
    }
}

impl WeakLiveness for HostLiveness<'_> {
    fn target_should_clear(&self, target_bits: u64) -> bool {
        if target_bits & TAG_MASK != POINTER_TAG {
            return false;
        }
        let address = (target_bits & POINTER_MASK) as usize;
        // An immortal target is live by construction: decided here, never
        // asked (the host cannot attribute an image cell or a permanent
        // symbol).
        if crate::gc::immortal_weak_key(address) {
            return false;
        }
        match (self.query)(address) {
            1 => false,
            2 => {
                self.cleared.set(self.cleared.get() + 1);
                true
            }
            _ => {
                self.failed.set(true);
                false
            }
        }
    }
    /// The slot stays as it is. An array that grew has two addresses on a
    /// host heap, and the host keeps both while either is live: the stub
    /// traces the array, and the growth's `transfer` made the array trace its
    /// source (`gc::external::array_growth`). The stub's liveness is the
    /// array's, and no cycle frees the stub under a kept slot.
    fn current_target(&self, target_bits: u64) -> u64 {
        target_bits
    }
    unsafe fn as_live_array(&self, bits: u64) -> Option<*mut ArrayHeader> {
        let address = self.live_address(bits)?;
        let header = crate::gc::host_header(address)?;
        crate::gc_type_is_array!((*header.as_ptr()).obj_type).then_some(address as *mut ArrayHeader)
    }
    unsafe fn as_live_object_with_class(
        &self,
        bits: u64,
        class_id: u32,
    ) -> Option<*mut ObjectHeader> {
        let address = self.live_address(bits)?;
        let header = crate::gc::host_header(address)?;
        if crate::gc_type_is_not_object!((*header.as_ptr()).obj_type) {
            return None;
        }
        let obj = address as *mut ObjectHeader;
        ((*obj).class_id == class_id).then_some(obj)
    }
}

/// Tombstone the dead weak slots of a live holder and, for a registry, queue
/// the cleanup jobs of its collected records. Returns the number of slots
/// cleared, or `None` when a weak slot's liveness is unknown (the host must
/// stop before sweeping). Allocates no managed payload and runs no JS.
///
/// # Safety
/// `header` is a live host-owned holder ([`is_host_weak_holder`]) in the
/// host's post-fixed-point weak phase; `query` is its synchronous liveness.
pub(crate) unsafe fn clear_dead_slots(
    header: *mut crate::gc::GcHeader,
    query: &dyn Fn(usize) -> u32,
) -> Option<u32> {
    let liveness = HostLiveness {
        query,
        cleared: Cell::new(0),
        failed: Cell::new(false),
    };
    let obj = (header as *mut u8).add(crate::gc::GC_HEADER_SIZE) as *mut ObjectHeader;
    match (*obj).class_id {
        CLASS_ID_WEAKREF => process_weakref_after_mark(obj, &liveness),
        CLASS_ID_FINALIZATION_RECORD => {
            // The registry's own pass enqueues; a record only tombstones.
            let undefined = f64::from_bits(TAG_UNDEFINED);
            process_finreg_record_after_mark(undefined, obj, &liveness, false);
        }
        _ => process_finreg_after_mark(obj, &liveness, true),
    }
    (!liveness.failed.get()).then(|| liveness.cleared.get())
}
