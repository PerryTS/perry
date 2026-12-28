//! Per-realm Reflect namespace with immutable explicit-this entry points.
use super::host_core_intrinsics::{completion, define_data, factory_function, protected};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::{RuntimeHandle, RuntimeHandleScope},
    object::host_objects::HostObjectResult,
    value::JSValue,
};

const FLAGS: u32 =
    crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
type Method = (&'static str, &'static JsFunctionInfo, u32);
fn object(value: f64) -> bool {
    crate::builtins::arithmetic::js_value_is_object(value)
        || crate::object::class_ref_id(value).is_some()
}
fn require_object(value: f64) {
    if !object(value) {
        crate::object::throw_object_type_error(b"Reflect target must be an object");
    }
}
fn argument(arguments: &[f64], index: usize) -> f64 {
    arguments
        .get(index)
        .copied()
        .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
}
fn get(target: f64, key: f64) -> f64 {
    crate::proxy::js_reflect_get_with_explicit_receiver(target, key, target)
}
// Read each index through [[Get]], including holes and inherited accessors.
// Keep all earlier results rooted while later getters execute user code.
fn argument_list<'a>(scope: &'a RuntimeHandleScope, list: f64) -> crate::gc::RootedSlice<'a> {
    require_object(list);
    let list = scope.root_nanbox_f64(list);
    let key = crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        b"length".as_ptr(),
        6,
    ) as i64);
    let length = scope.root_nanbox_f64(get(list.get_nanbox_f64(), key));
    // ToLength step 1: ToIntegerOrInfinity(ToNumber); a BigInt length throws.
    let number = crate::builtins::js_number_coerce(length.get_nanbox_f64());
    let length = if number.is_nan() || number <= 0.0 {
        0.0
    } else {
        number.floor().min(9007199254740991.0)
    };
    if length > u32::MAX as f64 {
        crate::typedarray::throw_range_error(
            b"Reflect argument list exceeds the native argument limit",
        );
    }
    let mut result = crate::gc::RootedSlice::new();
    for index in 0..length as u32 {
        let name = index.to_string();
        let key = crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
            name.as_ptr(),
            name.len() as u32,
        ) as i64);
        result.push(scope.root_nanbox_f64(get(list.get_nanbox_f64(), key)));
    }
    result
}

// The compiler-emitted exact-arity call: `apply_with_native_invocation` over a
// fresh dense array of `arguments`, without building or reading the array.
pub(crate) fn call_with_native_invocation(target: f64, receiver: f64, arguments: &[f64]) -> f64 {
    let result = {
        let scope = RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(target);
        let receiver = scope.root_nanbox_f64(receiver);
        let list = scope.root_nanbox_f64_slice(arguments);
        if !crate::collection_iter::is_callable(target.get_nanbox_f64()) {
            crate::object::throw_object_type_error(b"Reflect.apply target is not callable");
        }
        let values: Vec<f64> = list.iter().map(|v| v.get_nanbox_f64()).collect();
        let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
        crate::object::host_global::try_call_function(
            target.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            &values,
        )
    };
    match result {
        Ok(value) => value,
        Err(reason) => crate::exception::throw_open(reason),
    }
}

// Shared with compiler-emitted apply calls and the Reflect.apply intrinsic.
pub(crate) fn apply_with_native_invocation(target: f64, receiver: f64, arguments: f64) -> f64 {
    let result = {
        let scope = RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(target);
        let receiver = scope.root_nanbox_f64(receiver);
        let arguments = scope.root_nanbox_f64(arguments);
        if !crate::collection_iter::is_callable(target.get_nanbox_f64()) {
            crate::object::throw_object_type_error(b"Reflect.apply target is not callable");
        }
        let list = argument_list(&scope, arguments.get_nanbox_f64());
        let values: Vec<f64> = list.iter().map(|v| v.get_nanbox_f64()).collect();
        let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
        crate::object::host_global::try_call_function(
            target.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
            &values,
        )
    };
    // Release native argument storage and the resolution boundary before the
    // exact abrupt completion crosses the caller's exception boundary.
    match result {
        Ok(value) => value,
        Err(reason) => crate::exception::throw_open(reason),
    }
}

// The call's own arguments (a native-arguments body): the four any method
// reads are rooted before anything can collect; the count is kept as a number.
fn execute(kind: u32, arguments: &[f64]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let count = arguments.len();
    let target = scope.root_nanbox_f64(argument(arguments, 0));
    let key = scope.root_nanbox_f64(argument(arguments, 1));
    let value = scope.root_nanbox_f64(argument(arguments, 2));
    let receiver = scope.root_nanbox_f64(argument(arguments, 3));
    if kind == 0 || kind == 1 {
        if kind == 0 {
            return apply_with_native_invocation(
                target.get_nanbox_f64(),
                key.get_nanbox_f64(),
                value.get_nanbox_f64(),
            );
        }
        let new_target = scope.root_nanbox_f64(if count < 3 {
            target.get_nanbox_f64()
        } else {
            value.get_nanbox_f64()
        });
        if !crate::object::js_value_is_constructor(target.get_nanbox_f64()) {
            crate::object::throw_object_type_error(
                b"Reflect.construct target is not a constructor",
            );
        }
        if !crate::object::js_value_is_constructor(new_target.get_nanbox_f64()) {
            crate::object::throw_object_type_error(
                b"Reflect.construct newTarget is not a constructor",
            );
        }
        let list = argument_list(&scope, key.get_nanbox_f64());
        let values: Vec<f64> = list.iter().map(|v| v.get_nanbox_f64()).collect();
        let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
        return unsafe {
            crate::object::js_new_function_construct_with_new_target(
                target.get_nanbox_f64(),
                values.as_ptr(),
                values.len(),
                new_target.get_nanbox_f64(),
            )
        };
    }
    require_object(target.get_nanbox_f64());
    match kind {
        2 => {
            // ToPropertyKey precedes descriptor validation and descriptor getters.
            let property = scope.root_nanbox_f64(unsafe {
                crate::object::js_to_property_key(key.get_nanbox_f64())
            });
            require_object(value.get_nanbox_f64());
            crate::proxy::js_reflect_define_property(
                target.get_nanbox_f64(),
                property.get_nanbox_f64(),
                value.get_nanbox_f64(),
            )
        }
        3 => crate::proxy::js_reflect_delete(target.get_nanbox_f64(), key.get_nanbox_f64()),
        4 => crate::proxy::js_reflect_get_with_explicit_receiver(
            target.get_nanbox_f64(),
            key.get_nanbox_f64(),
            if count < 3 {
                target.get_nanbox_f64()
            } else {
                value.get_nanbox_f64()
            },
        ),
        5 => crate::proxy::js_reflect_get_own_property_descriptor(
            target.get_nanbox_f64(),
            key.get_nanbox_f64(),
        ),
        6 => crate::proxy::js_reflect_get_prototype_of(target.get_nanbox_f64()),
        7 => crate::proxy::js_reflect_has(target.get_nanbox_f64(), key.get_nanbox_f64()),
        8 => crate::proxy::js_reflect_is_extensible(target.get_nanbox_f64()),
        9 => crate::proxy::js_reflect_own_keys(target.get_nanbox_f64()),
        10 => crate::proxy::js_reflect_prevent_extensions(target.get_nanbox_f64()),
        11 => crate::proxy::js_reflect_set_with_explicit_receiver(
            target.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
            if count < 4 {
                target.get_nanbox_f64()
            } else {
                receiver.get_nanbox_f64()
            },
        ),
        12 => {
            if key.get_nanbox_u64() != crate::value::TAG_NULL {
                require_object(key.get_nanbox_f64());
            }
            crate::proxy::js_reflect_set_prototype_of(target.get_nanbox_f64(), key.get_nanbox_f64())
        }
        _ => unreachable!(),
    }
}
macro_rules! methods {
    ($($entry:ident,$kind:literal,$name:literal,$length:literal;)*)=> {
        $(unsafe extern "C" fn $entry(_closure:*const ClosureHeader,_this:JsThis,args:*const f64,len:usize)->f64 {
            execute($kind,if len==0||args.is_null() {&[]} else {unsafe {std::slice::from_raw_parts(args,len)}})
        })*
        fn methods()->[Method;13] {[$(($name,unsafe {&*crate::fn_info!(native_args $entry,0;with_length($length),with_declared($length),with_flags(FLAGS))},$length)),*]}
    }
}
methods! {
    define_property,2,"defineProperty",3;
    delete_property,3,"deleteProperty",2;
    apply,0,"apply",3;
    construct,1,"construct",2;
    get_method,4,"get",2;
    get_own_property_descriptor,5,"getOwnPropertyDescriptor",2;
    get_prototype_of,6,"getPrototypeOf",1;
    has,7,"has",2;
    is_extensible,8,"isExtensible",1;
    own_keys,9,"ownKeys",1;
    prevent_extensions,10,"preventExtensions",1;
    set,11,"set",3;
    set_prototype_of,12,"setPrototypeOf",2;
}
pub(crate) fn is_method_info(info: &JsFunctionInfo) -> bool {
    methods().iter().any(|entry| std::ptr::eq(entry.1, info))
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_reflect_namespace_new_v1(
    object_proto: u64,
    function_proto: u64,
) -> HostObjectResult {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_u64(object_proto);
    let function = scope.root_nanbox_u64(function_proto);
    completion(protected(|| {
        let namespace = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
        // Re-read per use: every allocation below can move the namespace.
        let bits = || {
            namespace.with_mut_ptr(|raw: *mut crate::object::ObjectHeader| {
                crate::value::js_nanbox_pointer(raw as i64).to_bits()
            })
        };
        crate::object::prototype_chain::object_set_static_prototype(
            (bits() & crate::value::POINTER_MASK) as usize,
            object.get_nanbox_u64(),
        );
        for (name, info, length) in methods() {
            let method = scope.root_nanbox_f64(factory_function(
                name,
                info,
                length,
                false,
                function.get_nanbox_u64(),
            ));
            define_data(bits(), name, method.get_nanbox_u64(), true, false, true);
        }
        let tag =
            scope.root_string_ptr(crate::string::js_string_from_bytes(b"Reflect".as_ptr(), 7));
        let symbol = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
            crate::symbol::well_known_symbol("toStringTag") as i64,
        ));
        let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
        for (name, value) in [
            (
                "value",
                tag.with_mut_ptr(|raw| JSValue::string_ptr(raw).bits()),
            ),
            ("writable", crate::value::TAG_FALSE),
            ("enumerable", crate::value::TAG_FALSE),
            ("configurable", crate::value::TAG_TRUE),
        ] {
            define_data(
                descriptor.with_mut_ptr(|raw: *mut crate::object::ObjectHeader| {
                    crate::value::js_nanbox_pointer(raw as i64).to_bits()
                }),
                name,
                value,
                true,
                true,
                true,
            );
        }
        let descriptor_value = descriptor.with_mut_ptr(|raw: *mut crate::object::ObjectHeader| {
            crate::value::js_nanbox_pointer(raw as i64)
        });
        crate::object::js_object_define_property(
            f64::from_bits(bits()),
            symbol.get_nanbox_f64(),
            descriptor_value,
        );
        f64::from_bits(bits())
    }))
}
