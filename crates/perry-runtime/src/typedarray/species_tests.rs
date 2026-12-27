//! The species shortcut of a typed-array kind whose family is unborn.

use super::species::realm_default;
use super::KIND_FLOAT32;
use crate::array::intrinsic_pair_addr_if_bound;
use crate::object::BuiltinConstructorIdentity::Float32Array;
use crate::value::js_nanbox_pointer;

/// On a fresh thread without the realm global, which would bind every kind.
#[test]
fn a_replaced_typed_array_species_counts_for_an_unborn_kind() {
    let _lock = crate::gc::global_side_table_test_lock();
    let body = || unsafe {
        crate::gc::initialize_runtime_fixture();
        let _no_move = crate::gc::GcSuppressScope::new();
        crate::object::builtin_prototype_value("Uint32Array");
        let typed_array =
            crate::object::TYPED_ARRAY_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire);
        assert_ne!(typed_array, 0, "the birth of one kind builds %TypedArray%");
        assert!(realm_default(KIND_FLOAT32));

        let descriptor = crate::object::js_object_alloc(0, 0);
        crate::object::js_object_set_field_by_name(
            descriptor,
            crate::string::js_string_from_bytes(b"value".as_ptr(), 5),
            crate::object::builtin_constructor_value("Uint16Array"),
        );
        crate::object::js_object_define_property(
            js_nanbox_pointer(typed_array),
            js_nanbox_pointer(crate::symbol::well_known_symbol("species") as i64),
            js_nanbox_pointer(descriptor as i64),
        );
        assert_eq!(intrinsic_pair_addr_if_bound(Float32Array), (0, 0));
        assert!(!realm_default(KIND_FLOAT32));
    };
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(body)
        .unwrap()
        .join()
        .unwrap();
}
