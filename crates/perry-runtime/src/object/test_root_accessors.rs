//! Test-only accessors for the object module's side-table roots, split out
//! of `mod.rs` to keep it under the 2000-line cap — the same reason as
//! `own_key_probe_tests`. `use super::*` reaches the shared items.
#![cfg(test)]

use super::*;
use crate::codegen_abi::LayoutWord;

#[cfg(test)]
pub(crate) fn test_shape_cache_root(shape_id: u32) -> (usize, usize) {
    let st = crate::state::state();
    let slot = (shape_id as usize) & (SHAPE_INLINE_CACHE_SIZE - 1);
    let inline = unsafe { (*st.object_hot.shape_inline_cache.get())[slot].keys_array as usize };
    let overflow = st
        .object_hot
        .shape_cache_overflow
        .borrow()
        .get(&shape_id)
        .map(|(ptr, _, _)| *ptr as usize)
        .unwrap_or(0);
    (inline, overflow)
}

#[cfg(test)]
pub(crate) fn test_clear_transition_cache_root() {
    super::TRANSITION_CACHE_YOUNG.with(|log| log.borrow_mut().clear());
    with_transition_cache(|t| unsafe {
        for i in 0..TRANSITION_CACHE_SIZE {
            // GC_STORE_AUDIT(ROOT): test clear writes non-pointer sentinels into scanned TRANSITION_CACHE_GLOBAL roots.
            (*t)[i] = TransitionEntry {
                key_id: 0,
                next_keys: 0,
                prev_shape_id: LayoutWord(0),
                target_shape_id: LayoutWord(0),
                slot_idx: 0,
                target_len: 0,
            };
        }
    });
}
/// Test probe: address of the owner's spill buffer allocation (0 = none).
#[cfg(test)]
pub(crate) fn test_spill_buffer_addr(owner: usize) -> usize {
    unsafe {
        let obj = owner as *const ObjectHeader;
        if (*obj).meta.is_null() {
            return 0;
        }
        (*(*obj).meta).spill as usize
    }
}

/// Read object-owned spill storage in GC tests.
pub(crate) fn test_overflow_field_bits(owner: usize, index: usize) -> u64 {
    overflow_get(owner, index).unwrap_or(0)
}
