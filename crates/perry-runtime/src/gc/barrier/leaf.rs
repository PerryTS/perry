//! The write barrier's leaf-path helpers — the pieces every entry point
//! inlines ahead of the outlined body. A sibling of `barrier/mod.rs` for the
//! 2000-line file-size gate; same module tree, same visibility semantics.

/// The authoritative arena lookup for an address-shaped raw word — the arm of
/// [`decode_heap_addr`] that a subnormal double reaches. Cold and out of line:
/// it is the only part of the decode that is more than a few compares.
#[cold]
#[inline(never)]
pub(in crate::gc) fn decode_raw_pointer_candidate(addr: usize) -> usize {
    if matches!(
        crate::arena::classify_heap_generation(addr),
        crate::arena::HeapGeneration::Unknown
    ) {
        0
    } else {
        addr
    }
}

/// The raw-word remembering consumer: decode_heap_addr accepts a raw word
/// only in a registered arena generation, then remembered_child_needs_tracking
/// asks the same generation again. Their conjunction is Nursery. Unknown
/// remains rejected even for an exact malloc hit; tagged words use the wider
/// arena-first nursery-or-malloc predicate instead.
#[cold]
#[inline(never)]
pub(in crate::gc) fn raw_child_needs_tracking(addr: usize) -> bool {
    matches!(
        crate::arena::classify_heap_generation(addr),
        crate::arena::HeapGeneration::Nursery
    )
}
