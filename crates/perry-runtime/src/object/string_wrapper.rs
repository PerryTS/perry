//! Virtual character indices for String exotic objects (#9810).
//!
//! Boxing stores the primitive and the fixed `length` property. Indices never
//! enter shapes or descriptor_state: a call with an unused string receiver
//! must not allocate one field, descriptor, and character per code unit.

use super::ObjectHeader;
use crate::{ArrayHeader, JSValue, StringHeader};

/// Consult only: no allocation, string coercion, or user code. Heap strings
/// already cache their UTF-16 length, so probes are independent of that length.
pub(super) fn length(owner: usize) -> Option<u32> {
    unsafe {
        let header = crate::value::addr_class::try_read_gc_header(owner)?;
        if crate::gc_type_is_not_object!(header.obj_type)
            || (*(owner as *const ObjectHeader)).class_id != 0xFFFF_00D1
        {
            return None;
        }
        let (_, payload) = crate::builtins::boxed_primitive_payload(
            crate::value::js_nanbox_pointer(owner as i64),
        )?;
        let value = JSValue::from_bits(payload.to_bits());
        if value.is_string() {
            let ptr = value.as_string_ptr();
            return Some(crate::string::js_string_length(ptr));
        }
        let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
        let (ptr, len) = crate::string::str_bytes_from_jsvalue(payload, &mut scratch)?;
        Some(crate::string::compute_utf16_len(ptr, len))
    }
}

pub(super) fn has_index(owner: usize, name: &str) -> bool {
    // Reject ordinary property names before probing the receiver metadata.
    let Some(index) = super::canonical_array_index(name) else {
        return false;
    };
    length(owner).is_some_and(|len| index < len)
}

pub(super) unsafe fn has_index_key(owner: usize, key: *const StringHeader) -> bool {
    crate::string::header_str_checked(key).is_some_and(|name| has_index(owner, name))
}

#[derive(Clone, Copy)]
pub(crate) enum Enumeration {
    Keys,
    Values,
    Entries,
}

/// EnumerableOwnProperties over virtual indices and ordinary expando keys.
/// Snapshot once, then recheck ownership/enumerability before each value read:
/// an expando getter can delete or hide a later property and can trigger GC.
pub(super) unsafe fn enumerate(
    obj: *const ObjectHeader,
    kind: Enumeration,
) -> Option<*mut ArrayHeader> {
    length(obj as usize)?;
    let receiver = crate::value::js_nanbox_pointer(obj as i64);
    Some(enumerate_own(receiver, kind))
}

/// EnumerableOwnProperties (ECMA-262 7.3.23) of any object, by its own names:
/// each is asked for its enumerability when its turn comes, then read by
/// `Get`. A getter can collect, so everything is read back from its root.
pub(super) unsafe fn enumerate_own(receiver: f64, kind: Enumeration) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(receiver);
    let names_h = scope.root_nanbox_f64(super::js_object_get_own_property_names(receiver));
    let result_h = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    push_enumerable(&result_h, &receiver_h, &names_h, kind);
    result_h.with_mut_ptr(|result| result)
}

/// Append what `kind` wants of each enumerable property of `receiver_h` whose
/// key is in the array `names_h`.
pub(crate) unsafe fn push_enumerable(
    result_h: &crate::gc::RuntimeHandle<'_>,
    receiver_h: &crate::gc::RuntimeHandle<'_>,
    names_h: &crate::gc::RuntimeHandle<'_>,
    kind: Enumeration,
) {
    let names =
        || crate::value::js_nanbox_get_pointer(names_h.get_nanbox_f64()) as *const ArrayHeader;
    for i in 0..crate::array::js_array_length(names()) {
        let iter_scope = crate::gc::RuntimeHandleScope::new();
        let key_h = iter_scope.root_nanbox_u64(crate::array::js_array_get(names(), i).bits());
        if !super::assign::own_property_is_enumerable(
            receiver_h.get_nanbox_f64(),
            key_h.get_nanbox_f64(),
        ) {
            continue;
        }
        let value_h = iter_scope.root_nanbox_f64(match kind {
            Enumeration::Keys => key_h.get_nanbox_f64(),
            Enumeration::Values | Enumeration::Entries => super::js_object_get_property_key(
                receiver_h.get_nanbox_f64(),
                key_h.get_nanbox_f64(),
            ),
        });
        push_enumerated(result_h, &key_h, &value_h, kind);
    }
}

/// `enumerate_own` of a function. Without a getter no user code runs between two
/// properties, so one snapshot of its bag answers for all of them.
pub(super) unsafe fn enumerate_function(function: f64, kind: Enumeration) -> *mut ArrayHeader {
    let addr = crate::value::js_nanbox_get_pointer(function) as usize;
    let enumerable = |name: &str| super::get_property_attrs(addr, name).map(|a| a.enumerable());
    if enumerable("length") == Some(true)
        || enumerable("name") == Some(true)
        || !super::accessor_descriptor_keys_for_obj(addr).is_empty()
    {
        return enumerate_own(function, kind);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut values = crate::gc::RootedSlice::new();
    let properties: Vec<_> = crate::closure::closure_dynamic_props_snapshot(addr)
        .into_iter()
        .filter(|(name, _)| {
            !matches!(name.as_str(), "length" | "name") && enumerable(name).unwrap_or(true)
        })
        .map(|(name, value)| (name, scope.root_nanbox_f64(value).held(&mut values)))
        .collect();
    let result_h = scope.root_raw_mut_ptr(crate::array::js_array_alloc(properties.len() as u32));
    let key_h = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    for (name, value_h) in &properties {
        if !matches!(kind, Enumeration::Values) {
            let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            key_h.set_nanbox_f64(crate::value::js_nanbox_string(name as i64));
        }
        let value_h = if matches!(kind, Enumeration::Keys) {
            &key_h
        } else {
            value_h
        };
        push_enumerated(&result_h, &key_h, value_h, kind);
    }
    result_h.with_mut_ptr(|result| result)
}

/// The values or entries of a primitive string: one property per UTF-16 unit.
pub(super) fn enumerate_primitive(value: f64, kind: Enumeration) -> *mut ArrayHeader {
    let units = crate::string::code_units(value);
    let scope = crate::gc::RuntimeHandleScope::new();
    let result_h = scope.root_raw_mut_ptr(crate::array::js_array_alloc(units.len() as u32));
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let key_h = scope.root_nanbox_f64(undefined);
    let value_h = scope.root_nanbox_f64(undefined);
    for (i, unit) in units.into_iter().enumerate() {
        if matches!(kind, Enumeration::Entries) {
            let name = i.to_string();
            let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            key_h.set_nanbox_f64(crate::value::js_nanbox_string(name as i64));
        }
        let unit = crate::string::string_from_code_unit(unit);
        value_h.set_nanbox_f64(crate::value::js_nanbox_string(unit as i64));
        push_enumerated(&result_h, &key_h, &value_h, kind);
    }
    result_h.with_mut_ptr(|result| result)
}

/// Append `value_h`, or the pair of `key_h` and `value_h`.
pub(crate) fn push_enumerated(
    result_h: &crate::gc::RuntimeHandle<'_>,
    key_h: &crate::gc::RuntimeHandle<'_>,
    value_h: &crate::gc::RuntimeHandle<'_>,
    kind: Enumeration,
) {
    let output = if matches!(kind, Enumeration::Entries) {
        // The pair has room for both: its pushes do not allocate.
        let pair = crate::array::js_array_alloc(2);
        let pair = crate::array::js_array_push_f64(pair, key_h.get_nanbox_f64());
        let pair = crate::array::js_array_push_f64(pair, value_h.get_nanbox_f64());
        crate::value::js_nanbox_pointer(pair as i64)
    } else {
        value_h.get_nanbox_f64()
    };
    let grown = result_h.with_mut_ptr(|result| crate::array::js_array_push_f64(result, output));
    result_h.set_raw_mut_ptr(grown);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxing_and_reflection_do_not_store_character_properties() {
        unsafe {
            let text = "a".repeat(4096);
            let string = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
            let boxed = crate::builtins::js_boxed_string_new(
                crate::value::js_nanbox_string(string as i64),
                1,
            );
            let scope = crate::gc::RuntimeHandleScope::new();
            let boxed_h = scope.root_nanbox_f64(boxed);
            let check_storage = || {
                let owner = crate::value::js_nanbox_get_pointer(boxed_h.get_nanbox_f64()) as usize;
                assert_eq!(length(owner), Some(4096));
                let physical_keys_view = crate::object::object_keys(owner as *const ObjectHeader);
                assert_eq!(physical_keys_view.count(), 1, "only length is stored");

                assert!(has_index(owner, "4095"));
                assert!(!has_index(owner, "4096"));
                assert!(!has_index(owner, "01"));
                let attrs = crate::object::get_property_attrs(owner, "4095").unwrap();
                assert!(!attrs.writable() && attrs.enumerable() && !attrs.configurable());
            };
            check_storage();
            let keys = crate::object::js_object_keys_value(boxed_h.get_nanbox_f64());
            assert_eq!(crate::array::js_array_length(keys), 4096);
            check_storage();
            let key = crate::string::js_string_from_bytes(b"4095".as_ptr(), 4);
            let descriptor = crate::object::js_object_get_own_property_descriptor(
                boxed_h.get_nanbox_f64(),
                crate::value::js_nanbox_string(key as i64),
            );
            assert!(!JSValue::from_bits(descriptor.to_bits()).is_undefined());
            check_storage();
        }
    }
}
