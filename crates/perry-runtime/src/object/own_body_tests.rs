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
