//! `node:util/types` predicate runtime entry points
//! (`util.types.isPromise`, `isMap`, `isDate`, `isRegExp`, etc.).
//!
//! Each predicate but `isGeneratorObject` tests the brand, class id or
//! kind of its one argument: it reads no property, converts nothing, keeps
//! and calls nothing, and returns a boolean. Its `realm_decl!` says so at
//! the body the `node:util/types` dispatch arm calls. `isGeneratorObject`
//! reads the argument's `next`, `return` and `throw` fields and stays
//! undeclared.
//!
//! Split out of `object/mod.rs` (issue #1103). Pure relocation — no
//! logic changes.

use super::*;

#[inline]
fn nanbox_bool(v: bool) -> f64 {
    f64::from_bits(
        if v {
            JSValue::bool(true)
        } else {
            JSValue::bool(false)
        }
        .bits(),
    )
}

/// Candidate object address of a predicate argument; 0 for every primitive.
/// #10479: the old `tag >= 0x7FF8 ⇒ payload` decode handed an inline SSO
/// string's packed bytes to `isMapIterator`/`isSetIterator` as an address.
#[inline]
fn jsvalue_addr(v: f64) -> usize {
    crate::value::addr_class::object_ref_addr(v)
}

/// Element kind of a typed-array value (a Node `Buffer` is a `Uint8Array`).
/// #11239: answered by the shared [`super::view_brand`] classifier.
#[inline]
fn jsvalue_typed_array_kind(v: f64) -> Option<u8> {
    super::view_brand::view_brand(v).and_then(super::view_brand::ViewBrand::typed_array_kind)
}

#[inline]
fn pointer_addr(value: f64) -> Option<usize> {
    let bits = value.to_bits();
    let v = JSValue::from_bits(bits);
    if v.is_pointer() {
        Some((bits & crate::value::POINTER_MASK) as usize)
    } else {
        None
    }
}

#[inline]
fn value_is_arguments_object(value: f64) -> bool {
    let Some(addr) = pointer_addr(value) else {
        return false;
    };
    if crate::object::is_arguments_object(addr as *const ObjectHeader) {
        return true;
    }
    if crate::array::js_array_is_array(value).to_bits() != crate::value::TAG_TRUE {
        return false;
    }
    unsafe {
        crate::array::array_has_arguments_object_flag(addr as *const crate::array::ArrayHeader)
    }
}

#[inline]
fn object_class_id(value: f64) -> Option<u32> {
    let v = JSValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return None;
    }
    let ptr = v.as_pointer::<ObjectHeader>();
    if ptr.is_null() || (ptr as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    Some(unsafe { (*ptr).class_id })
}

#[inline]
fn value_is_closure(value: f64) -> bool {
    let v = JSValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return false;
    }
    let ptr = v.as_pointer::<crate::closure::ClosureHeader>();
    !crate::closure::get_valid_func_ptr(ptr).is_null()
}

#[inline]
fn object_field_is_closure(obj: *const ObjectHeader, key: &[u8]) -> bool {
    let key_ptr = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let value = crate::object::js_object_get_field_by_name_f64(obj, key_ptr);
    value_is_closure(value)
}

const CLASS_ID_BOXED_NUMBER: u32 = 0xFFFF_00D0;
const CLASS_ID_BOXED_STRING: u32 = 0xFFFF_00D1;
const CLASS_ID_BOXED_BOOLEAN: u32 = 0xFFFF_00D2;
const CLASS_ID_BOXED_BIGINT: u32 = 0xFFFF_00D3;
const CLASS_ID_BOXED_SYMBOL: u32 = 0xFFFF_00D4;

crate::realm_decl! { "node:util/types.isArgumentsObject", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_arguments_object(value: f64) -> f64 {
    nanbox_bool(value_is_arguments_object(value))
}

crate::realm_decl! { "node:util/types.isBigIntObject", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_big_int_object(value: f64) -> f64 {
    nanbox_bool(object_class_id(value) == Some(CLASS_ID_BOXED_BIGINT))
}

crate::realm_decl! { "node:util/types.isSymbolObject", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_symbol_object(value: f64) -> f64 {
    nanbox_bool(object_class_id(value) == Some(CLASS_ID_BOXED_SYMBOL))
}

crate::realm_decl! { "node:util/types.isNumberObject", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_number_object(value: f64) -> f64 {
    nanbox_bool(object_class_id(value) == Some(CLASS_ID_BOXED_NUMBER))
}

crate::realm_decl! { "node:util/types.isStringObject", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_string_object(value: f64) -> f64 {
    nanbox_bool(object_class_id(value) == Some(CLASS_ID_BOXED_STRING))
}

crate::realm_decl! { "node:util/types.isBooleanObject", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_boolean_object(value: f64) -> f64 {
    nanbox_bool(object_class_id(value) == Some(CLASS_ID_BOXED_BOOLEAN))
}

crate::realm_decl! { "node:util/types.isBoxedPrimitive", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_boxed_primitive(value: f64) -> f64 {
    nanbox_bool(matches!(
        object_class_id(value),
        Some(
            CLASS_ID_BOXED_NUMBER
                | CLASS_ID_BOXED_STRING
                | CLASS_ID_BOXED_BOOLEAN
                | CLASS_ID_BOXED_BIGINT
                | CLASS_ID_BOXED_SYMBOL
        )
    ))
}

crate::realm_decl! { "node:util/types.isPromise", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_promise(value: f64) -> f64 {
    // `js_is_promise` only null-checks; `js_value_is_promise` reads the GC type.
    nanbox_bool(crate::promise::js_value_is_promise(value) != 0)
}

crate::realm_decl! { "node:util/types.isArrayBuffer", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_array_buffer(value: f64) -> f64 {
    nanbox_bool(crate::buffer::is_array_buffer(jsvalue_addr(value)))
}

crate::realm_decl! { "node:util/types.isSharedArrayBuffer", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_shared_array_buffer(value: f64) -> f64 {
    nanbox_bool(crate::buffer::is_shared_array_buffer(jsvalue_addr(value)))
}

crate::realm_decl! { "node:util/types.isAnyArrayBuffer", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_any_array_buffer(value: f64) -> f64 {
    nanbox_bool(crate::buffer::is_any_array_buffer(jsvalue_addr(value)))
}

crate::realm_decl! { "node:util/types.isArrayBufferView", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_array_buffer_view(value: f64) -> f64 {
    nanbox_bool(super::view_brand::view_brand(value).is_some())
}

crate::realm_decl! { "node:util/types.isDataView", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_data_view(value: f64) -> f64 {
    nanbox_bool(
        super::view_brand::view_brand(value)
            .is_some_and(super::view_brand::ViewBrand::is_data_view),
    )
}

crate::realm_decl! { "node:util/types.isTypedArray", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_typed_array(value: f64) -> f64 {
    nanbox_bool(
        super::view_brand::view_brand(value)
            .is_some_and(super::view_brand::ViewBrand::is_typed_array),
    )
}

crate::realm_decl! { "node:util/types.isUint8Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_uint8_array(value: f64) -> f64 {
    nanbox_bool(jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_UINT8))
}

crate::realm_decl! { "node:util/types.isInt8Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_int8_array(value: f64) -> f64 {
    nanbox_bool(jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_INT8))
}

crate::realm_decl! { "node:util/types.isInt16Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_int16_array(value: f64) -> f64 {
    nanbox_bool(jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_INT16))
}

crate::realm_decl! { "node:util/types.isUint16Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_uint16_array(value: f64) -> f64 {
    nanbox_bool(jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_UINT16))
}

crate::realm_decl! { "node:util/types.isInt32Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_int32_array(value: f64) -> f64 {
    nanbox_bool(jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_INT32))
}

crate::realm_decl! { "node:util/types.isUint32Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_uint32_array(value: f64) -> f64 {
    nanbox_bool(jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_UINT32))
}

crate::realm_decl! { "node:util/types.isFloat32Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_float32_array(value: f64) -> f64 {
    nanbox_bool(jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_FLOAT32))
}

crate::realm_decl! { "node:util/types.isFloat16Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_float16_array(value: f64) -> f64 {
    nanbox_bool(jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_FLOAT16))
}

crate::realm_decl! { "node:util/types.isFloat64Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_float64_array(value: f64) -> f64 {
    nanbox_bool(jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_FLOAT64))
}

crate::realm_decl! { "node:util/types.isUint8ClampedArray", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_uint8_clamped_array(value: f64) -> f64 {
    nanbox_bool(
        jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_UINT8_CLAMPED),
    )
}

crate::realm_decl! { "node:util/types.isBigInt64Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_big_int64_array(value: f64) -> f64 {
    nanbox_bool(
        jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_BIGINT64),
    )
}

crate::realm_decl! { "node:util/types.isBigUint64Array", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_big_uint64_array(value: f64) -> f64 {
    nanbox_bool(
        jsvalue_typed_array_kind(value) == Some(crate::typedarray_hook_slots::KIND_BIGUINT64),
    )
}

crate::realm_decl! { "node:util/types.isMap", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_map(value: f64) -> f64 {
    nanbox_bool(crate::map::is_registered_map(jsvalue_addr(value)))
}

crate::realm_decl! { "node:util/types.isWeakMap", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_weak_map(value: f64) -> f64 {
    nanbox_bool(object_class_id(value) == Some(crate::weakref::CLASS_ID_WEAKMAP))
}

crate::realm_decl! { "node:util/types.isSet", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_set(value: f64) -> f64 {
    nanbox_bool(crate::set::is_registered_set(jsvalue_addr(value)))
}

crate::realm_decl! { "node:util/types.isWeakSet", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_weak_set(value: f64) -> f64 {
    nanbox_bool(object_class_id(value) == Some(crate::weakref::CLASS_ID_WEAKSET))
}

crate::realm_decl! { "node:util/types.isDate", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_date(value: f64) -> f64 {
    nanbox_bool(crate::date::is_date_value(value))
}

crate::realm_decl! { "node:util/types.isRegExp", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_reg_exp(value: f64) -> f64 {
    let v = JSValue::from_bits(value.to_bits());
    nanbox_bool(
        v.is_pointer()
            && crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
                (v.as_pointer::<u8>()) as i64,
            ))
            .is_some(),
    )
}

crate::realm_decl! { "node:util/types.isAsyncFunction", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_async_function(value: f64) -> f64 {
    let v = JSValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return nanbox_bool(false);
    }
    let ptr = v.as_pointer::<u8>() as usize;
    if !crate::closure::is_closure_ptr(ptr) {
        return nanbox_bool(false);
    }
    let closure = ptr as *const crate::closure::ClosureHeader;
    let is_async = crate::closure::closure_info(closure)
        .is_some_and(|info| crate::closure::info_has(info, crate::closure::FN_ASYNC));
    nanbox_bool(is_async)
}

crate::realm_decl! { "node:util/types.isGeneratorFunction", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_generator_function(value: f64) -> f64 {
    let v = JSValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return nanbox_bool(false);
    }
    let closure = v.as_pointer::<crate::closure::ClosureHeader>();
    nanbox_bool(
        crate::closure::closure_info(closure)
            .is_some_and(|info| crate::closure::info_has(info, crate::closure::FN_GENERATOR)),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_generator_object(value: f64) -> f64 {
    if super::fixed_generator_state(value).is_some()
        || super::is_async_generator_instance_value(value)
    {
        return nanbox_bool(true);
    }
    let v = JSValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return nanbox_bool(false);
    }
    let obj = v.as_pointer::<ObjectHeader>();
    if obj.is_null() || crate::closure::is_closure_ptr(obj as usize) {
        return nanbox_bool(false);
    }
    if !crate::object::is_valid_obj_ptr(obj as *const u8) {
        return nanbox_bool(false);
    }
    // Perry lowers generator calls to a plain iterator-shaped object with
    // closure-valued own next/return/throw methods. Match that generated shape.
    nanbox_bool(
        object_field_is_closure(obj, b"next")
            && object_field_is_closure(obj, b"return")
            && object_field_is_closure(obj, b"throw"),
    )
}

crate::realm_decl! { "node:util/types.isNativeError", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_native_error(value: f64) -> f64 {
    let v = JSValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return nanbox_bool(false);
    }
    let ptr = v.as_pointer::<u8>();
    if ptr.is_null() || !crate::object::is_valid_obj_ptr(ptr) {
        return nanbox_bool(false);
    }
    let matches = unsafe {
        let gc_header = ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        match (*gc_header).obj_type {
            crate::gc::GC_TYPE_ERROR => true,
            crate::gc_object_type_pat!() => {
                let obj = ptr as *const ObjectHeader;
                let class_id = (*obj).class_id;
                class_id != 0 && crate::object::extends_builtin_error(class_id)
            }
            _ => false,
        }
    };
    nanbox_bool(matches)
}

crate::realm_decl! { "node:util/types.isProxy", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_proxy(value: f64) -> f64 {
    nanbox_bool(crate::proxy_hooks::proxy_is_proxy(value) != 0)
}

crate::realm_decl! { "node:util/types.isExternal", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_external(_value: f64) -> f64 {
    nanbox_bool(false)
}

crate::realm_decl! { "node:util/types.isModuleNamespaceObject", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_module_namespace_object(value: f64) -> f64 {
    let v = JSValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return nanbox_bool(false);
    }
    let ptr = v.as_pointer::<ObjectHeader>();
    if ptr.is_null()
        || !crate::object::is_valid_obj_ptr(ptr as *const u8)
        || unsafe { (*ptr).class_id } != crate::object::native_module::NATIVE_MODULE_CLASS_ID
    {
        return nanbox_bool(false);
    }
    let is_namespace = unsafe {
        crate::object::native_module::read_native_module_name(ptr)
            .is_some_and(|name| name != "util.types")
    };
    nanbox_bool(is_namespace)
}

crate::realm_decl! { "node:util/types.isKeyObject", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_key_object(value: f64) -> f64 {
    let addr = jsvalue_addr(value);
    nanbox_bool(
        crate::buffer::is_secret_key(addr) || crate::buffer::asymmetric_key_meta(addr).is_some(),
    )
}

crate::realm_decl! { "node:util/types.isCryptoKey", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_crypto_key(value: f64) -> f64 {
    nanbox_bool(crate::buffer::crypto_key_meta(jsvalue_addr(value)).is_some())
}

crate::realm_decl! { "node:util/types.isMapIterator", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_map_iterator(value: f64) -> f64 {
    let addr = jsvalue_addr(value);
    // #2856: real Map iterator objects carry a dedicated class id. The
    // legacy side-table marker on materialized arrays is kept as a fallback
    // for any path that still produces a marked array.
    nanbox_bool(
        crate::collection_iter_object::is_map_iterator_addr(addr)
            || crate::map::is_registered_map_iterator(addr),
    )
}

crate::realm_decl! { "node:util/types.isSetIterator", effects = { returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_util_types_is_set_iterator(value: f64) -> f64 {
    let addr = jsvalue_addr(value);
    nanbox_bool(
        crate::collection_iter_object::is_set_iterator_addr(addr)
            || crate::set::is_registered_set_iterator(addr),
    )
}

#[cfg(test)]
mod buffer_view_tests {
    use super::*;

    fn check_buffer(brand: crate::buffer::bytes::Brand, view: bool, typed: bool) {
        let value = crate::buffer::bytes::from_slice(brand, &[0; 4]);
        let expected_view = JSValue::bool(view).bits();
        let expected_typed = JSValue::bool(typed).bits();
        assert_eq!(
            js_util_types_is_array_buffer_view(value).to_bits(),
            expected_view
        );
        assert_eq!(
            super::super::global_this::array_buffer_is_view_thunk(
                std::ptr::null(),
                crate::closure::JsThis::UNDEFINED,
                value
            )
            .to_bits(),
            expected_view,
        );
        assert_eq!(
            js_util_types_is_typed_array(value).to_bits(),
            expected_typed
        );
        assert_eq!(
            js_util_types_is_uint8_array(value).to_bits(),
            expected_typed
        );
        assert_eq!(
            js_util_types_is_int8_array(value).to_bits(),
            crate::value::TAG_FALSE
        );
    }

    #[test]
    fn node_buffer_is_a_uint8_array_view() {
        check_buffer(crate::buffer::bytes::Brand::Buffer, true, true);
    }

    #[test]
    fn buffer_backings_keep_their_distinct_predicate_brands() {
        use crate::buffer::bytes::Brand;
        check_buffer(Brand::Uint8Array, true, true);
        check_buffer(Brand::DataView, true, false);
        check_buffer(Brand::ArrayBuffer, false, false);
        check_buffer(Brand::SharedArrayBuffer, false, false);
        check_buffer(Brand::SecretKey, false, false);
        check_buffer(Brand::CryptoKey, false, false);
    }
}
