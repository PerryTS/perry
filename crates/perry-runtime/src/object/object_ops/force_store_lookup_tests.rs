//! `define_property_force_store_value` finds the key's position through the
//! key index: a define costs no walk over the keys before it, and the value
//! lands at the position of the public key, whatever holds the key list.
use super::*;

fn key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

unsafe fn value_of(obj: *mut ObjectHeader, name: &str) -> f64 {
    let keys = crate::object::object_keys(obj);
    let slot = crate::object::keys_find_property_slot_by_key_ptr(keys, keys.count(), key(name))
        .expect("the key was defined");
    f64::from_bits(crate::object::field_get_set::js_object_get_key_field(obj, slot).bits())
}

/// Sizes straddle the inline slots, the key index threshold and the overflow
/// table (short, long, integer-like and lone-surrogate-free names alike).
#[test]
fn force_store_reads_a_constant_number_of_keys_per_define() {
    // A list unique to its receiver may still be walked until its overflow
    // takes over; that bounded prefix is the only allowance beyond linear.
    let prefix = 2 * u64::from(crate::object::overflow::UNIQUE_RUN_TO_OVERFLOW).pow(2);
    for n in [8u32, 9, 64, 1_000, 10_000, 70_000] {
        unsafe {
            let scope = crate::gc::RuntimeHandleScope::new();
            let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
            let name = |i: u32| match i % 3 {
                0 => format!("k{i}"),
                1 => format!("{i}"),
                _ => format!("a_long_property_name_{i}"),
            };
            let before = crate::string::test_key_byte_reads();
            for i in 0..n {
                let k = key(&name(i));
                define_property_force_store_value(obj.get_raw_mut_ptr(), k, f64::from(i));
            }
            for i in (0..n).step_by(7) {
                let k = key(&name(i));
                define_property_force_store_value(obj.get_raw_mut_ptr(), k, f64::from(i + 1));
            }
            let reads = crate::string::test_key_byte_reads() - before;
            assert!(
                reads <= prefix + 100 * u64::from(n),
                "{n} defines read {reads} stored keys"
            );
            for i in 0..n {
                let want = f64::from(if i % 7 == 0 { i + 1 } else { i });
                assert_eq!(value_of(obj.get_raw_mut_ptr(), &name(i)), want, "{n}: {i}");
            }
        }
    }
}
