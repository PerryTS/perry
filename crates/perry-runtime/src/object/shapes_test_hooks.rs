//! Test-only probes of this agent's shape table.

use super::{LayoutWord, ShapeDescriptor};

/// Whether a previously published ShapeId no longer names a live record in
/// this agent's shape table. ShapeIds are never reused, and a dense row freed
/// by a retired shape is reused only at the next generation of its word: a
/// retired receiver's word cannot compete with a live one in a read cache.
/// Miss paths only; hit paths validate their existing shape/holder/lane facts.
pub(crate) fn shape_is_retired(shape_id: LayoutWord) -> bool {
    // A test may retain a scalar after its owner dies. Inspect the identity
    // directory census; never dereference that retired Region address.
    let mut found = false;
    crate::state::state()
        .shapes
        .slab()
        .for_each_handle(|word, _| {
            found |= word == shape_id;
        });
    !found
}

/// Retire a layout no live object carries, as a collection does.
pub(crate) fn retire_layout(word: LayoutWord) {
    let mut inner = crate::state::state().shapes.inner.borrow_mut();
    super::remove_descriptor_and_reverse_indices(&mut inner, word);
}

/// Test-only: a word a test kept after its owner died. Production holders are
/// carriers (never retired while named), so only tests may ask this question.
pub(crate) fn test_descriptor_for_retained_word(shape_id: LayoutWord) -> Option<ShapeDescriptor> {
    if shape_is_retired(shape_id) {
        None
    } else {
        super::shape_descriptor_for_word(shape_id)
    }
}

pub(crate) fn test_worker_seed_len() -> usize {
    super::shapes_worker_seed::worker_shape_seed().test_len()
}
pub(crate) fn test_row_committed(word: u32) -> bool {
    crate::state::state()
        .shapes
        .slab()
        .region_row_committed(crate::codegen_abi::LayoutWord(word).row().0 as usize)
}
pub(crate) fn test_region_rows_per_page() -> usize {
    crate::state::state().shapes.slab().region_rows_per_page()
}
pub(crate) fn test_record_count() -> usize {
    crate::state::state().shapes.slab().len()
}
