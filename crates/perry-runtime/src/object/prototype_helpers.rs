use super::*;

/// The `prototype` of `(*obj).constructor`. Both reads can run a getter or
/// build an intrinsic, and collect: `obj` is rooted across them and written
/// back reloaded, so the caller keeps using it after a `None`.
pub(crate) fn constructor_dynamic_prototype(obj: &mut *const ObjectHeader) -> Option<f64> {
    if obj.is_null() {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let root = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(*obj as i64));
    let proto = constructor_prototype_of(&root);
    *obj = (root.get_nanbox_u64() & crate::value::POINTER_MASK) as *const ObjectHeader;
    proto
}

fn constructor_prototype_of(obj: &crate::gc::RuntimeHandle<'_>) -> Option<f64> {
    let key = crate::string::canonical_key(b"constructor");
    let address = || (obj.get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
    let constructor = js_object_get_field_by_name_f64(address() as *const ObjectHeader, key);
    let bits = constructor.to_bits();
    let top16 = bits >> 48;
    if top16 != 0x7FFD {
        return None;
    }
    let raw_addr = (bits & crate::value::POINTER_MASK) as usize;
    if raw_addr < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    let gc = unsafe { gc_header_for(raw_addr as *const ObjectHeader) };
    if unsafe { (*gc).obj_type } != crate::gc::GC_TYPE_CLOSURE {
        return None;
    }
    let proto = crate::closure::closure_get_dynamic_prop(raw_addr, "prototype");
    let proto_jsv = crate::value::JSValue::from_bits(proto.to_bits());
    if proto_jsv.is_undefined() {
        return None;
    }
    if proto_jsv.is_pointer() {
        let proto_addr = proto_jsv.as_pointer::<u8>() as usize;
        // Prototype objects commonly have `constructor` pointing back to the
        // constructor whose `.prototype` is this same object. That is not their
        // [[Prototype]]; let the caller fall back to Object.prototype/null.
        if proto_addr == address() {
            return None;
        }
    }
    Some(proto)
}

pub(crate) fn error_kind_prototype_value(kind: u32) -> Option<f64> {
    // The realm's intrinsic `%<Kind>.prototype%`, never the writable
    // `globalThis.<Kind>` binding.
    let addr = crate::array::intrinsic_prototype_addr(error_kind_identity(kind));
    (addr != 0).then(|| crate::value::js_nanbox_pointer(addr as i64))
}

/// The builtin family of an error cell of `error_kind`.
pub(crate) fn error_kind_identity(kind: u32) -> crate::object::BuiltinConstructorIdentity {
    use crate::object::BuiltinConstructorIdentity as B;
    match kind {
        crate::error::ERROR_KIND_TYPE_ERROR => B::TypeError,
        crate::error::ERROR_KIND_RANGE_ERROR => B::RangeError,
        crate::error::ERROR_KIND_REFERENCE_ERROR => B::ReferenceError,
        crate::error::ERROR_KIND_SYNTAX_ERROR => B::SyntaxError,
        crate::error::ERROR_KIND_EVAL_ERROR => B::EvalError,
        crate::error::ERROR_KIND_URI_ERROR => B::URIError,
        crate::error::ERROR_KIND_AGGREGATE_ERROR => B::AggregateError,
        _ => B::Error,
    }
}
