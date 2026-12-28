//! #7480: the element-shape invariant has to survive a real copying minor.
//!
//! The header bit rides `_reserved`, which the collector copies verbatim —
//! that is the whole reason the storage mirrors Phase 4a's dense bit. The
//! *record*, though, is keyed by the array's user address, so it only
//! survives because `transfer_element_shape` hangs off `layout_transfer`.
//! These tests assert the pair, and they assert the collector actually MOVED
//! something first: a copying minor that never ran would make both green
//! while proving nothing (CLAUDE.md's "the gate runs but its subject never
//! did").

use super::*;
use crate::array::{test_element_shape_record_exists, test_serialize};

const CLASS_ELEM: u32 = 0x0007_4810;

fn shaped_instance() -> f64 {
    let obj = crate::object::js_object_alloc(CLASS_ELEM, 2);
    crate::value::js_nanbox_pointer(obj as i64)
}

/// `const rows = []; rows.push(new C()); …` followed by the proof request an
/// optimized production loop emits before entering its fast clone.
fn proven_array(count: usize) -> *mut crate::array::ArrayHeader {
    let mut arr = crate::array::js_array_alloc(count as u32);
    for _ in 0..count {
        arr = crate::array::js_array_push_f64(arr, shaped_instance());
    }
    assert_ne!(
        crate::array::js_array_ensure_element_shape(arr),
        0,
        "the generated consumer must establish the invariant before the GC test starts"
    );
    assert_eq!(
        crate::array::js_array_element_shape_class(arr),
        CLASS_ELEM as i32,
        "the requested proof must be readable before the GC test starts"
    );
    arr
}
