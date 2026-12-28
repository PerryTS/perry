use super::to_json_provably_absent;
use crate::object::exotic_expando::test_define_exotic_property;

/// A Map, a Set or a Promise without a `toJSON` of its own, a getter included,
/// and with its intrinsic prototype skips the lookup. Every other one takes it.
#[test]
fn a_collection_without_to_json_skips_its_lookup() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_gc = crate::gc::GcSuppressScope::new();
    let makes: [fn() -> usize; 3] = [
        || crate::map::js_map_alloc(0) as usize,
        || crate::set::js_set_alloc(0) as usize,
        || crate::promise::js_promise_new() as usize,
    ];
    let absent = |addr: usize| unsafe { to_json_provably_absent(addr as *const u8) };
    let one = 1.0f64.to_bits();
    for make in makes {
        let plain = make();
        assert!(absent(plain));
        test_define_exotic_property(plain, "a", one);
        assert!(absent(plain));
        test_define_exotic_property(plain, "toJSON", one);
        assert!(!absent(plain));

        let getter = make();
        crate::object::descriptor_state::set_accessor_descriptor(
            getter,
            "toJSON".to_string(),
            crate::object::descriptor_state::AccessorDescriptor {
                get: crate::value::JSValue::pointer(0x1000 as *const u8).bits(),
                set: 0,
            },
        );
        assert!(!absent(getter));
    }
    // An Error takes the lookup: its class can give it one.
    assert!(!absent(crate::error::js_error_new() as usize));
}
