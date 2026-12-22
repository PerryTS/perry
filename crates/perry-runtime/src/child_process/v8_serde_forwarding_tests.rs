//! A slot can name an array head that a later growth left forwarding.

use super::v8_serialize;
use crate::array::{clean_arr_ptr_mut, js_array_alloc, js_array_push_f64};

/// `const a = [1, …, 1]; a.push(a)` on a full array: the pushed element is the
/// head from before the growth. It is the same array, so it is written as a
/// back-reference to id 0, and the old head serializes as the live one.
#[test]
fn a_forwarded_head_in_a_slot_is_a_reference_to_the_live_array() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let arr = js_array_alloc(1);
        let full = (*arr).capacity as u8;
        for _ in 0..full {
            js_array_push_f64(arr, 1.0);
        }
        let original = crate::value::js_nanbox_pointer(arr as i64);
        js_array_push_f64(arr, original);
        let live = clean_arr_ptr_mut(arr);
        assert_ne!(live, arr, "fixture must exercise forwarding");
        let mut expected = vec![0xFF, 0x0F, b'A', full + 1];
        for _ in 0..full {
            expected.extend([b'I', 2]);
        }
        expected.extend([b'^', 0, b'$', 0, full + 1]);
        let bytes = v8_serialize(crate::value::js_nanbox_pointer(live as i64));
        assert_eq!(bytes, expected, "[1, …, 1, <self>]");
        assert_eq!(
            v8_serialize(original),
            expected,
            "the old head is the same array"
        );
    }
}
