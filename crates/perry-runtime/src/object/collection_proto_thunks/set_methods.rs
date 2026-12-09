use crate::closure::{ClosureHeader, JsFunctionInfo, JsThis};

// A Set-producing method closes over the intrinsic prototype at installation.
pub(crate) fn methods() -> [(&'static str, *const JsFunctionInfo, bool); 7] {
    [
        ("union", crate::fn_info!(
            #[realm(Set.prototype.union, capture = [ref(Set.prototype)], effects = {
                    reads(field(arg(0), size));
                    coerce(field(arg(0), size), ToPrimitive);
                    reads(field(arg(0), has), field(arg(0), keys));
                    calls(field(arg(0), keys), this = arg(0), args = []);
                    calls(field(returned(0), next), this = returned(0), args = []);
                    reads(field(returned(1), done), field(returned(1), value));
                    identity(field(returned(1), value));
                    stores(fresh);
                    identity(islot(this, SetData));
                    returns(fresh(Set.prototype, elems = [islot(this, SetData), field(returned(1), value)]))
            })]
            export unwind crate::object::collection_proto_thunks::set_methods::union, 1;
            with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT)
        ), true),
        ("intersection", crate::fn_info!(
            #[realm(Set.prototype.intersection, capture = [ref(Set.prototype)], effects = {
                    reads(field(arg(0), size));
                    coerce(field(arg(0), size), ToPrimitive);
                    reads(field(arg(0), has), field(arg(0), keys));
                    calls(field(arg(0), has), this = arg(0), args = [islot(this, SetData)]);
                    calls(field(arg(0), keys), this = arg(0), args = []);
                    calls(field(returned(1), next), this = returned(1), args = []);
                    reads(field(returned(2), done), field(returned(2), value));
                    identity(field(returned(2), value));
                    stores(fresh);
                    identity(islot(this, SetData));
                    returns(fresh(Set.prototype, elems = [islot(this, SetData), field(returned(2), value)]))
            })]
            export unwind crate::object::collection_proto_thunks::set_methods::intersection, 1;
            with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT)
        ), true),
        ("difference", crate::fn_info!(
            #[realm(Set.prototype.difference, capture = [ref(Set.prototype)], effects = {
                    reads(field(arg(0), size));
                    coerce(field(arg(0), size), ToPrimitive);
                    reads(field(arg(0), has), field(arg(0), keys));
                    calls(field(arg(0), has), this = arg(0), args = [islot(this, SetData)]);
                    calls(field(arg(0), keys), this = arg(0), args = []);
                    calls(field(returned(1), next), this = returned(1), args = []);
                    reads(field(returned(2), done), field(returned(2), value));
                    identity(field(returned(2), value));
                    stores(fresh);
                    identity(islot(this, SetData));
                    returns(fresh(Set.prototype, elems = [islot(this, SetData)]))
            })]
            export unwind crate::object::collection_proto_thunks::set_methods::difference, 1;
            with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT)
        ), true),
        ("symmetricDifference", crate::fn_info!(
            #[realm(Set.prototype.symmetricDifference, capture = [ref(Set.prototype)], effects = {
                    reads(field(arg(0), size));
                    coerce(field(arg(0), size), ToPrimitive);
                    reads(field(arg(0), has), field(arg(0), keys));
                    calls(field(arg(0), keys), this = arg(0), args = []);
                    calls(field(returned(0), next), this = returned(0), args = []);
                    reads(field(returned(1), done), field(returned(1), value));
                    identity(field(returned(1), value));
                    stores(fresh);
                    identity(islot(this, SetData));
                    returns(fresh(Set.prototype, elems = [islot(this, SetData), field(returned(1), value)]))
            })]
            export unwind crate::object::collection_proto_thunks::set_methods::symmetric_difference, 1;
            with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT)
        ), true),
        ("isSubsetOf", crate::fn_info!(
            #[realm(Set.prototype.isSubsetOf, effects = {
                    reads(field(arg(0), size));
                    coerce(field(arg(0), size), ToPrimitive);
                    reads(field(arg(0), has), field(arg(0), keys));
                    calls(field(arg(0), has), this = arg(0), args = [islot(this, SetData)]);
                    returns(prim(bool))
            })]
            export unwind crate::object::collection_proto_thunks::set_methods::is_subset_of, 1;
            with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT)
        ), false),
        ("isSupersetOf", crate::fn_info!(
            #[realm(Set.prototype.isSupersetOf, effects = {
                    reads(field(arg(0), size));
                    coerce(field(arg(0), size), ToPrimitive);
                    reads(field(arg(0), has), field(arg(0), keys));
                    calls(field(arg(0), keys), this = arg(0), args = []);
                    calls(field(returned(0), next), this = returned(0), args = []);
                    reads(field(returned(1), done), field(returned(1), value));
                    identity(field(returned(1), value));
                    calls(field(returned(0), "return"), this = returned(0), args = []);
                    returns(prim(bool))
            })]
            export unwind crate::object::collection_proto_thunks::set_methods::is_superset_of, 1;
            with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT)
        ), false),
        ("isDisjointFrom", crate::fn_info!(
            #[realm(Set.prototype.isDisjointFrom, effects = {
                    reads(field(arg(0), size));
                    coerce(field(arg(0), size), ToPrimitive);
                    reads(field(arg(0), has), field(arg(0), keys));
                    calls(field(arg(0), has), this = arg(0), args = [islot(this, SetData)]);
                    calls(field(arg(0), keys), this = arg(0), args = []);
                    calls(field(returned(1), next), this = returned(1), args = []);
                    reads(field(returned(2), done), field(returned(2), value));
                    identity(field(returned(2), value));
                    calls(field(returned(1), "return"), this = returned(1), args = []);
                    returns(prim(bool))
            })]
            export unwind crate::object::collection_proto_thunks::set_methods::is_disjoint_from, 1;
            with_declared(1), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR | crate::closure::FN_STRICT)
        ), false),
    ]
}

fn set_result(
    closure: *const ClosureHeader,
    set: *const crate::set::SetHeader,
    other: f64,
    operation: extern "C-unwind" fn(
        *const crate::set::SetHeader,
        f64,
    ) -> *mut crate::set::SetHeader,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
    let result = scope.root_raw_mut_ptr(operation(set, other));
    crate::object::prototype_chain::object_link_created_prototype(
        result.get_raw_mut_ptr::<crate::set::SetHeader>() as usize,
        proto.get_nanbox_u64(),
    );
    crate::value::js_nanbox_pointer(result.get_raw_mut_ptr::<crate::set::SetHeader>() as i64)
}

pub(crate) extern "C-unwind" fn union(
    closure: *const ClosureHeader,
    this: JsThis,
    other: f64,
) -> f64 {
    let set = super::set_receiver_or_throw(this, "union");
    set_result(closure, set, other, crate::set::js_set_union)
}

pub(crate) extern "C-unwind" fn intersection(
    closure: *const ClosureHeader,
    this: JsThis,
    other: f64,
) -> f64 {
    let set = super::set_receiver_or_throw(this, "intersection");
    set_result(closure, set, other, crate::set::js_set_intersection)
}

pub(crate) extern "C-unwind" fn difference(
    closure: *const ClosureHeader,
    this: JsThis,
    other: f64,
) -> f64 {
    let set = super::set_receiver_or_throw(this, "difference");
    set_result(closure, set, other, crate::set::js_set_difference)
}

pub(crate) extern "C-unwind" fn symmetric_difference(
    closure: *const ClosureHeader,
    this: JsThis,
    other: f64,
) -> f64 {
    let set = super::set_receiver_or_throw(this, "symmetricDifference");
    set_result(closure, set, other, crate::set::js_set_symmetric_difference)
}

pub(crate) extern "C-unwind" fn is_subset_of(
    _closure: *const ClosureHeader,
    this: JsThis,
    other: f64,
) -> f64 {
    let set = super::set_receiver_or_throw(this, "isSubsetOf");
    f64::from_bits(
        crate::value::JSValue::bool(crate::set::js_set_is_subset_of(set, other) != 0).bits(),
    )
}

pub(crate) extern "C-unwind" fn is_superset_of(
    _closure: *const ClosureHeader,
    this: JsThis,
    other: f64,
) -> f64 {
    let set = super::set_receiver_or_throw(this, "isSupersetOf");
    f64::from_bits(
        crate::value::JSValue::bool(crate::set::js_set_is_superset_of(set, other) != 0).bits(),
    )
}

pub(crate) extern "C-unwind" fn is_disjoint_from(
    _closure: *const ClosureHeader,
    this: JsThis,
    other: f64,
) -> f64 {
    let set = super::set_receiver_or_throw(this, "isDisjointFrom");
    f64::from_bits(
        crate::value::JSValue::bool(crate::set::js_set_is_disjoint_from(set, other) != 0).bits(),
    )
}
