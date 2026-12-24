//! The array families' receiver proof on an array with a named layout
//! (#12607): the layout says whether the array owns the site's key.
use super::*;
use crate::array::{js_array_alloc, js_array_push_f64, ArrayHeader};

fn atom(name: &'static [u8]) -> u64 {
    JSValue::string_ptr(crate::string::static_key_atom(name)).bits()
}

unsafe fn set(arr: *mut ArrayHeader, name: &'static [u8], value: f64) -> *mut ArrayHeader {
    crate::array::named_props::array_named_property_set(
        arr,
        crate::string::static_key_atom(name),
        value,
    )
}

#[test]
fn a_named_array_is_admitted_for_every_key_it_does_not_own() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    crate::object::js_get_global_this();
    unsafe {
        let mut arr = js_array_alloc(4);
        for v in [1.0, 2.0, 3.0] {
            arr = js_array_push_f64(arr, v);
        }
        let admits =
            |arr: *mut ArrayHeader, name| array_recv(boxed_ptr(arr.cast()), atom(name)).is_some();
        assert!(admits(arr, b"map"));
        arr = set(arr, b"tag", 1.0);
        arr = set(arr, b"meta", 2.0);
        assert!(!(*arr).named.is_null());
        assert!(admits(arr, b"map") && admits(arr, b"slice"));
        assert!(!admits(arr, b"tag"));

        // An own property of the name, whatever its value, and only that name.
        arr = set(arr, b"map", UNDEFINED);
        assert!(!admits(arr, b"map") && admits(arr, b"slice"));
        assert!(crate::array::named_props::array_named_property_delete_by_name(arr, "map"));
        assert!(admits(arr, b"map"));

        // An index past the dense part is a key of the same layout: the dense
        // loops do not read it, so no key is admitted.
        let length = (*arr).length;
        (*arr).length = (*arr).capacity + 1;
        assert!(!admits(arr, b"map"));
        (*arr).length = length;
        assert!(admits(arr, b"map"));
    }
}
