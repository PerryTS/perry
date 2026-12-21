//! Built-in prototype methods run their own code.
use super::*;

/// No method of `Array.prototype` or `Date.prototype` has the shared no-op
/// thunk as its code: a call of the value runs the method's own body.
#[test]
fn array_and_date_prototype_methods_have_their_own_code() {
    let _global = crate::gc::global_side_table_test_lock();
    let scope = crate::gc::RuntimeHandleScope::new();
    let noop = crate::object::global_this_builtin_noop_thunk as *const u8;
    for (family, names) in [
        ("Array", &["toLocaleString", "toString", "slice"][..]),
        (
            "Date",
            &["toDateString", "toTimeString", "toString", "getTime"][..],
        ),
    ] {
        let proto = scope.root_nanbox_f64(crate::object::builtin_prototype_value(family));
        for name in names {
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            let holder = crate::value::js_nanbox_get_pointer(proto.get_nanbox_f64());
            let value = js_object_get_field_by_name(holder as *const ObjectHeader, key);
            assert!(value.is_pointer(), "{family}.prototype.{name} is missing");
            let closure = value.as_pointer::<crate::closure::ClosureHeader>();
            assert!(
                unsafe { (*closure).code() } != noop,
                "{family}.prototype.{name} is the no-op thunk"
            );
        }
    }
}

/// A method read off a byte view is the function its prototype chain holds,
/// never a closure bound to the receiver and the name.
#[test]
fn byte_view_method_read_is_the_prototype_function() {
    let _global = crate::gc::global_side_table_test_lock();
    let buffer = crate::buffer::js_buffer_alloc(3, 0);
    let view = crate::value::js_nanbox_pointer(buffer as i64);
    for name in ["set", "valueOf", "hasOwnProperty"] {
        let read = unsafe { crate::object::method_call::spec_get_value(view, name.as_bytes()) };
        let addr = crate::value::js_nanbox_get_pointer(read) as usize;
        assert!(crate::closure::is_closure_ptr(addr), "{name}");
        let code = unsafe { (*(addr as *const crate::closure::ClosureHeader)).code() };
        assert_ne!(code, crate::closure::BOUND_METHOD_FUNC_PTR, "{name}");
        let proto = crate::object::js_object_get_prototype_of(view);
        let held = unsafe { crate::object::method_call::spec_get_value(proto, name.as_bytes()) };
        assert_eq!(read.to_bits(), held.to_bits(), "{name}");
    }
}

/// The check-mode test of a typed array's member asks for the member.
#[test]
fn typed_array_member_witness_reads_the_member() {
    let _global = crate::gc::global_side_table_test_lock();
    let key = |name: &str| {
        crate::value::js_nanbox_string(crate::string::canonical_key(name.as_bytes()) as i64)
    };
    let array =
        crate::typedarray::js_typed_array_new_empty(i32::from(crate::typedarray::KIND_FLOAT64), 2);
    let array = crate::value::js_nanbox_pointer(array as i64);
    unsafe {
        use crate::object::own_override::js_typed_array_member_witness as witness;
        assert_eq!(witness(array, key("hasOwnProperty")), 1);
        assert_eq!(witness(array, key("concat")), 0);
        assert_eq!(witness(1.0, key("hasOwnProperty")), 0);
    }
}
