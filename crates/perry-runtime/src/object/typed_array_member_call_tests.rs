//! A typed array method call runs the `%TypedArray%.prototype` builtin only
//! when `Get(recv, name)` selects it: `declared_method_receiver` (the
//! structure read behind `js_typed_array_subarray_call`, one check per link
//! against its declared layout) and the by-name
//! dispatcher's relinked-view arm (`relinked_byte_view_call`).
use super::{declared_method_receiver, js_typed_array_subarray_call, subarray_method};
use crate::typedarray::{KIND_INT16, KIND_INT32, js_typed_array_new};
use crate::value::JSValue;

fn boxed<T>(ptr: *mut T) -> f64 {
    f64::from_bits(JSValue::pointer(ptr as *mut u8).bits())
}

unsafe fn receiver(recv: f64) -> Option<*mut crate::typedarray::TypedArrayHeader> {
    declared_method_receiver(recv, &subarray_method()).map(|cell| cell.ptr())
}

#[test]
fn a_plain_typed_array_reads_the_builtin_from_structure() {
    let ta = js_typed_array_new(KIND_INT16 as i32, 4.0);
    let got = unsafe { receiver(boxed(ta)) };
    assert_eq!(got, Some(ta));
}

#[test]
fn internal_bag_keys_keep_the_structural_answer() {
    // Materializing a view's `ArrayBuffer` (any `subarray`) gives it a bag
    // that holds internal keys only: `Get(recv, "subarray")` is unchanged.
    let ta = js_typed_array_new(KIND_INT16 as i32, 4.0);
    unsafe {
        crate::buffer::store::bag_set(
            ta as usize,
            crate::buffer::store::ARRAY_BUFFER_KEY,
            1.0,
            true,
        )
    };
    assert!(!unsafe { crate::buffer::store::bag(ta as usize) }.is_null());
    let got = unsafe { receiver(boxed(ta)) };
    assert_eq!(got, Some(ta));
}

#[test]
fn an_own_key_or_a_recorded_prototype_is_no_structural_answer() {
    let own = js_typed_array_new(KIND_INT16 as i32, 4.0);
    unsafe { crate::buffer::store::bag_set(own as usize, b"subarray", 1.0, false) };
    assert_eq!(unsafe { receiver(boxed(own)) }, None);

    let relinked = js_typed_array_new(KIND_INT32 as i32, 4.0);
    let proto = boxed(crate::object::js_object_alloc(0, 0));
    unsafe {
        crate::buffer::store::bag_set(
            relinked as usize,
            crate::buffer::store::PROTOTYPE_KEY,
            proto,
            true,
        )
    };
    assert_eq!(unsafe { receiver(boxed(relinked)) }, None);
}

/// A Node `Buffer` inherits a `subarray` of its own.
#[test]
fn a_node_buffer_is_no_structural_answer() {
    let buffer = crate::buffer::js_buffer_alloc(8, 0);
    assert_eq!(unsafe { receiver(boxed(buffer)) }, None);
}

#[test]
fn other_receivers_are_no_structural_answer() {
    let object = boxed(crate::object::js_object_alloc(0, 0));
    let array = boxed(crate::array::js_array_alloc(2));
    for recv in [
        object,
        array,
        3.0,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    ] {
        assert_eq!(unsafe { receiver(recv) }, None);
    }
}

#[test]
fn the_checked_subarray_entry_builds_the_view() {
    let ta = js_typed_array_new(KIND_INT16 as i32, 5.0);
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let view = unsafe { js_typed_array_subarray_call(boxed(ta), 1.0, 3.0, 2) };
    let addr = (view.to_bits() & crate::value::POINTER_MASK) as *const _;
    assert_eq!(crate::typedarray::js_typed_array_length(addr), 2);
    let all = unsafe { js_typed_array_subarray_call(boxed(ta), undef, undef, 0) };
    let addr = (all.to_bits() & crate::value::POINTER_MASK) as *const _;
    assert_eq!(crate::typedarray::js_typed_array_length(addr), 5);
}

fn key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn object(value: f64) -> *mut crate::object::ObjectHeader {
    (value.to_bits() & crate::value::POINTER_MASK) as *mut crate::object::ObjectHeader
}

#[test]
fn the_declared_position_is_the_subarray_key() {
    use crate::object::runtime_layouts as rl;
    let position = subarray_method().position as usize;
    let (atom, ..) = rl::TYPED_ARRAY_PROTOTYPE::ATOMS[position];
    assert_eq!(
        unsafe { crate::object::layout_desc::atom_bytes(atom) },
        Some(&b"subarray"[..])
    );
    assert_eq!(
        rl::declared_key(rl::TYPED_ARRAY_PROTOTYPE::ATOMS, b"subarray"),
        rl::DeclaredKey::Method
    );
}

/// Born prototypes are read at their declared positions: untouched, the
/// builtin; an own `subarray` on the kind prototype, a replaced
/// `%TypedArray%.prototype.subarray` or a key list that no longer matches the
/// declaration is no structural answer.
#[test]
fn born_prototypes_are_read_at_their_declared_positions() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| unsafe {
            crate::object::js_get_global_this();
            let scope = crate::gc::RuntimeHandleScope::new();
            let a = scope.root_nanbox_f64(boxed(js_typed_array_new(KIND_INT16 as i32, 4.0)));
            let b = scope.root_nanbox_f64(boxed(js_typed_array_new(KIND_INT32 as i32, 4.0)));
            let int16_proto = scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(
                a.get_nanbox_f64(),
            ));
            let int32_proto = crate::object::js_object_get_prototype_of(b.get_nanbox_f64());
            let ta_proto =
                scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(int32_proto));
            assert_ne!(super::kind_prototype(KIND_INT16), None, "born");
            assert_ne!(super::typed_array_prototype(), None, "born");
            let got = |recv: f64| receiver(recv).is_some();
            assert!(
                got(a.get_nanbox_f64()) && got(b.get_nanbox_f64()),
                "untouched born chain"
            );
            // Uint8Array.prototype declares four more keys (toBase64, ...).
            let c = scope.root_nanbox_f64(boxed(js_typed_array_new(
                crate::typedarray::KIND_UINT8 as i32,
                4.0,
            )));
            crate::object::js_object_get_prototype_of(c.get_nanbox_f64());
            assert!(got(c.get_nanbox_f64()), "untouched born Uint8Array chain");

            // An own `subarray` on Int16Array.prototype shadows the builtin.
            let original = crate::object::js_object_get_field_by_name(
                object(ta_proto.get_nanbox_f64()),
                key("subarray"),
            );
            let original = scope.root_nanbox_f64(f64::from_bits(original.bits()));
            crate::object::js_object_set_field_by_name(
                object(int16_proto.get_nanbox_f64()),
                key("subarray"),
                1.0,
            );
            assert!(
                !got(a.get_nanbox_f64()),
                "own subarray on the kind prototype"
            );
            assert!(got(b.get_nanbox_f64()), "another kind is untouched");
            // Deleted again: the builtin, by the generic call when the key
            // list keeps a trace of the delete.
            crate::object::js_object_delete_field(
                object(int16_proto.get_nanbox_f64()),
                key("subarray"),
            );
            let view = js_typed_array_subarray_call(a.get_nanbox_f64(), 1.0, 4.0, 2);
            let addr = (view.to_bits() & crate::value::POINTER_MASK) as *const _;
            assert_eq!(
                crate::typedarray::js_typed_array_length(addr),
                3,
                "the builtin again"
            );

            // A replaced %TypedArray%.prototype.subarray.
            crate::object::js_object_set_field_by_name(
                object(ta_proto.get_nanbox_f64()),
                key("subarray"),
                2.0,
            );
            assert!(!got(b.get_nanbox_f64()), "replaced");
            crate::object::js_object_set_field_by_name(
                object(ta_proto.get_nanbox_f64()),
                key("subarray"),
                original.get_nanbox_f64(),
            );
            assert!(got(b.get_nanbox_f64()), "the builtin again");

            // A key list that no longer matches the declaration (an earlier
            // key deleted): no structural answer; the generic call decides.
            crate::object::js_object_delete_field(
                object(ta_proto.get_nanbox_f64()),
                key("entries"),
            );
            assert!(!got(b.get_nanbox_f64()), "positions moved");
            let view = js_typed_array_subarray_call(a.get_nanbox_f64(), 1.0, 3.0, 2);
            let addr = (view.to_bits() & crate::value::POINTER_MASK) as *const _;
            assert_eq!(
                crate::typedarray::js_typed_array_length(addr),
                2,
                "the generic call"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// `typed_array_proto_thunks::method_position` names each method the by-name
/// dispatcher has a body for, at its position in the declaration.
#[test]
fn every_by_name_method_has_its_declared_position() {
    use crate::object::typed_array_proto_thunks::{TYPED_ARRAY_PROTO_METHODS, method_position};
    let first = crate::object::runtime_layouts::ta_proto_pos::FIRST_METHOD;
    for (i, &(name, _)) in TYPED_ARRAY_PROTO_METHODS.iter().enumerate() {
        let expected = (name != "toLocaleString").then_some(first + i as u32);
        assert_eq!(method_position(name), expected, "{name}");
    }
    assert_eq!(method_position("toString"), None);
}
