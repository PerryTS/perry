//! Realm-owned publication of the current Promise algorithms and birth facts.
use super::super::global_this_tables::{
    alloc_builtin_constructor, constructor_identity, BuiltinConstructorIdentity,
};
use super::super::host_objects::HostObjectResult;
use super::host_core_intrinsics::{
    define_data, factory_function, get_prototype_from_constructor, intrinsic_default_prototype,
    protected,
};
use crate::{closure::JsFunctionInfo, gc::RuntimeHandleScope, value::JSValue};

const PROTOTYPE: u32 = 13;
const CONSTRUCTOR: u32 = 113;
const STATICS: [&str; 8] = [
    "resolve",
    "reject",
    "all",
    "race",
    "allSettled",
    "any",
    "withResolvers",
    "try",
];

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
fn fail(message: &[u8]) -> ! {
    super::super::object_ops::throw_object_type_error(message)
}

pub(crate) fn is_constructor_identity(identity: BuiltinConstructorIdentity) -> bool {
    cfg!(feature = "native-host-jobs") && identity == BuiltinConstructorIdentity::Promise
}

pub(crate) fn is_constructor(value: f64) -> bool {
    constructor_identity(value).is_some_and(is_constructor_identity)
}

pub(crate) fn default_constructor(owner: f64) -> f64 {
    intrinsic_default_prototype(owner, CONSTRUCTOR)
        .unwrap_or_else(|| fail(b"Promise operation lacks its creation-realm intrinsic"))
}

/// Native mode has a real @@species accessor; an absent/undefined species must
/// use the realm default, rather than standalone's compatibility emulation.
pub(crate) fn species_default(owner: f64) -> f64 {
    default_constructor(owner)
}

/// The public subclass is an ordinary object with its own class prototype;
/// only a genuine Promise cell consults the Promise realm default.
pub(crate) fn prototype_of(receiver: f64) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    if crate::promise::js_value_is_promise(receiver.get_nanbox_f64()) == 0 {
        return Some(crate::object::js_object_get_prototype_of(
            receiver.get_nanbox_f64(),
        ));
    }
    let owner = (receiver.get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
    crate::object::prototype_chain::object_static_prototype(owner)
        .map(f64::from_bits)
        .or_else(|| intrinsic_default_prototype(receiver.get_nanbox_f64(), PROTOTYPE))
}

fn own_property_value(target: f64, key: f64, receiver: f64) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    let property = unsafe {
        crate::object::descriptors::own_property(target.get_nanbox_f64(), key.get_nanbox_f64())
    }?;
    let (value, flags) = unsafe { property.value_and_flags() };
    if flags & crate::object::key_attrs::ENTRY_ACCESSOR == 0 {
        return Some(f64::from_bits(value));
    }
    if value == crate::value::TAG_UNDEFINED || value == 0 {
        return Some(undefined());
    }
    Some(f64::from_bits(
        unsafe { crate::object::invoke_accessor_getter(value, receiver.get_nanbox_f64()) }.bits(),
    ))
}

pub(crate) fn inherited_property(target: f64, key: f64, receiver: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    let prototype = prototype_of(target.get_nanbox_f64())
        .unwrap_or_else(|| fail(b"Promise property lacks its creation-realm prototype"));
    if prototype.to_bits() == crate::value::TAG_NULL {
        return undefined();
    }
    let prototype = scope.root_nanbox_f64(prototype);
    crate::proxy::js_reflect_get_with_explicit_receiver(
        prototype.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    )
}

pub(crate) fn symbol_property(target: f64, key: f64) -> f64 {
    symbol_property_with_receiver(target, key, target)
}

pub(crate) fn symbol_property_with_receiver(target: f64, key: f64, receiver: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    let key = scope.root_nanbox_f64(key);
    own_property_value(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    )
    .unwrap_or_else(|| {
        inherited_property(
            target.get_nanbox_f64(),
            key.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
        )
    })
}

pub(crate) fn species_constructor(receiver: f64, method_owner: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    // SpeciesConstructor receives the intrinsic of the builtin method's realm,
    // independently of the receiver and any explicit species constructor.
    let method_owner = scope.root_nanbox_f64(method_owner);
    let constructor = scope.root_nanbox_f64(unsafe {
        crate::value::js_dynamic_object_get_property(
            receiver.get_nanbox_f64(),
            b"constructor".as_ptr().cast(),
            11,
        )
    });
    if constructor.get_nanbox_u64() == crate::value::TAG_UNDEFINED {
        return species_default(method_owner.get_nanbox_f64());
    }
    if !unsafe { crate::object::value_is_object_like(constructor.get_nanbox_f64()) } {
        fail(b"Promise constructor property is not an object");
    }
    let symbol = crate::symbol::well_known_symbol("species");
    assert!(
        !symbol.is_null(),
        "native Promise requires actual Symbol.species"
    );
    let symbol = scope.root_nanbox_u64(JSValue::pointer(symbol.cast::<u8>()).bits());
    let species = crate::proxy::js_reflect_get_with_explicit_receiver(
        constructor.get_nanbox_f64(),
        symbol.get_nanbox_f64(),
        constructor.get_nanbox_f64(),
    );
    if matches!(
        species.to_bits(),
        crate::value::TAG_UNDEFINED | crate::value::TAG_NULL
    ) {
        return species_default(method_owner.get_nanbox_f64());
    }
    if !crate::object::js_value_is_constructor(species) {
        fail(b"Promise species is not a constructor");
    }
    species
}

/// The owner and receiver survive key creation and arbitrary prototype getters.
/// This covers all string properties, including a missing property, so callers
/// must not resume the standalone singleton fallback after this returns.
pub(crate) fn property(target: f64, name: &str) -> f64 {
    property_with_receiver(target, name, target)
}

pub(crate) fn property_with_receiver(target: f64, name: &str, receiver: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let receiver = scope.root_nanbox_f64(receiver);
    let owner = (target.get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
    if crate::promise::js_value_is_promise(target.get_nanbox_f64()) != 0 {
        if let Some(value) = unsafe {
            crate::object::exotic_expando::exotic_get_own_property(
                owner,
                crate::object::exotic_expando::ExoticKind::Promise,
                name,
                receiver.get_nanbox_f64(),
            )
        } {
            return value;
        }
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key = scope.root_nanbox_u64(JSValue::string_ptr(key).bits());
    if crate::promise::js_value_is_promise(target.get_nanbox_f64()) == 0 {
        if let Some(value) = own_property_value(
            target.get_nanbox_f64(),
            key.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
        ) {
            return value;
        }
    }
    inherited_property(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    )
}

fn prototype_methods() -> [(&'static str, &'static JsFunctionInfo, u32); 3] {
    use crate::closure::{FN_BUILTIN, FN_NON_CONSTRUCTOR};
    [
        (
            "then",
            unsafe {
                &*crate::fn_info!(crate::promise::promise_prototype_then_thunk, 2;
            with_declared(2), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR))
            },
            2,
        ),
        (
            "catch",
            unsafe {
                &*crate::fn_info!(crate::promise::promise_prototype_catch_thunk, 1;
            with_declared(1), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR))
            },
            1,
        ),
        (
            "finally",
            unsafe {
                &*crate::fn_info!(crate::promise::promise_prototype_finally_thunk, 1;
            with_declared(1), with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR))
            },
            1,
        ),
    ]
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_promise_constructor_new_v1(
    object_prototype: u64,
    function_prototype: u64,
    promise_prototype: u64,
) -> HostObjectResult {
    let scope = RuntimeHandleScope::new();
    let object_prototype = scope.root_nanbox_u64(object_prototype);
    let function_prototype = scope.root_nanbox_u64(function_prototype);
    let promise_prototype = scope.root_nanbox_u64(promise_prototype);
    let result = protected(|| {
        assert!(crate::gc::host_active());
        assert!(
            cfg!(feature = "native-host-jobs"),
            "native Promise requires host jobs integration"
        );
        assert_eq!(
            crate::object::js_object_get_prototype_of(promise_prototype.get_nanbox_f64()).to_bits(),
            object_prototype.get_nanbox_u64()
        );
        let raw = alloc_builtin_constructor(BuiltinConstructorIdentity::Promise);
        let constructor = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(raw as i64));
        crate::closure::closure_set_static_prototype(
            raw as usize,
            function_prototype.get_nanbox_u64(),
        );
        crate::object::native_module::set_bound_native_closure_metadata(raw, "Promise", 1);
        let name = crate::string::js_string_from_bytes(b"Promise".as_ptr(), 7);
        define_data(
            constructor.get_nanbox_u64(),
            "name",
            JSValue::string_ptr(name).bits(),
            false,
            false,
            true,
        );
        define_data(
            constructor.get_nanbox_u64(),
            "length",
            1.0f64.to_bits(),
            false,
            false,
            true,
        );
        define_data(
            constructor.get_nanbox_u64(),
            "prototype",
            promise_prototype.get_nanbox_u64(),
            false,
            false,
            false,
        );
        define_data(
            promise_prototype.get_nanbox_u64(),
            "constructor",
            constructor.get_nanbox_u64(),
            true,
            false,
            true,
        );
        for name in STATICS {
            let (info, length) = super::bigint_promise::promise_static_function_info(name)
                .expect("current Promise static declaration");
            let method = scope.root_nanbox_f64(factory_function(
                name,
                unsafe { &*info },
                length,
                false,
                function_prototype.get_nanbox_u64(),
            ));
            define_data(
                constructor.get_nanbox_u64(),
                name,
                method.get_nanbox_u64(),
                true,
                false,
                true,
            );
        }
        for (name, info, length) in prototype_methods() {
            let method = scope.root_nanbox_f64(factory_function(
                name,
                info,
                length,
                false,
                function_prototype.get_nanbox_u64(),
            ));
            define_data(
                promise_prototype.get_nanbox_u64(),
                name,
                method.get_nanbox_u64(),
                true,
                false,
                true,
            );
        }
        // The shared current getter already takes explicit JsThis and owns its
        // function metadata; no implicit-this shim or realm capture is needed.
        let getter = scope.root_nanbox_f64(factory_function(
            "get [Symbol.species]",
            unsafe { &*super::install_static::perry_builtin_species_getter_info_v1() },
            0,
            false,
            function_prototype.get_nanbox_u64(),
        ));
        let symbol = crate::symbol::well_known_symbol("species");
        assert!(
            !symbol.is_null(),
            "native Promise requires actual Symbol.species"
        );
        let symbol = scope.root_nanbox_u64(JSValue::pointer(symbol.cast::<u8>()).bits());
        unsafe {
            crate::symbol::set_symbol_accessor_property(
                constructor.get_nanbox_f64(),
                symbol.get_nanbox_f64(),
                getter.get_nanbox_u64(),
                0,
            );
            crate::symbol::set_symbol_property_attrs(
                crate::value::js_nanbox_get_pointer(constructor.get_nanbox_f64()) as usize,
                crate::value::js_nanbox_get_pointer(symbol.get_nanbox_f64()) as usize,
                crate::object::PropertyAttrs::new(false, false, true),
            );
        }
        crate::object::global_this::set_intrinsic_to_string_tag(
            crate::value::js_nanbox_get_pointer(promise_prototype.get_nanbox_f64())
                as *mut crate::object::ObjectHeader,
            "Promise",
        );
        constructor.get_nanbox_f64()
    });
    match result {
        Ok(value) => HostObjectResult {
            status: 0,
            reserved: 0,
            bits: value.to_bits(),
        },
        Err(reason) => HostObjectResult {
            status: 1,
            reserved: 0,
            bits: reason.to_bits(),
        },
    }
}

/// Called only by the authenticated native constructor dispatcher, already in
/// the function's actual creation realm, with the caller's explicit newTarget.
pub(crate) unsafe fn construct_direct(function: f64, args: &[f64], new_target: f64) -> Option<f64> {
    if !is_constructor(function) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(function);
    let new_target = scope.root_nanbox_f64(new_target);
    let executor = scope.root_nanbox_f64(args.first().copied().unwrap_or_else(undefined));
    // The public native boundary receives language values. Standalone's
    // historical raw-pointer-bits callable compatibility must not turn an
    // address-shaped numeric value into a native executor or an untraced root.
    if executor.get_nanbox_u64() & crate::value::TAG_MASK != crate::value::POINTER_TAG
        || !crate::promise::spec_combinators::is_callable_value(executor.get_nanbox_f64())
    {
        fail(b"Promise resolver is not a function");
    }
    let prototype = scope.root_nanbox_f64(get_prototype_from_constructor(
        new_target.get_nanbox_f64(),
        PROTOTYPE,
    ));
    let promise = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::promise::js_promise_new() as i64,
    ));
    crate::object::prototype_chain::object_set_static_prototype(
        crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64()) as usize,
        prototype.get_nanbox_u64(),
    );
    let result = crate::promise::combinators::execute_promise_executor(
        promise.get_nanbox_f64(),
        executor.get_nanbox_f64(),
        true,
        true,
    );
    let _ = function;
    Some(crate::value::js_nanbox_pointer(result as i64))
}

/// Body recognition supplements the existing owned function authentication;
/// only these genuine zero-capture methods qualify, never arbitrary builtins.
pub(crate) fn is_intrinsic_code(code: *const u8) -> bool {
    code == super::builtin_species_getter_thunk as *const u8
        || prototype_methods()
            .into_iter()
            .any(|(_, info, _)| info.code == code)
        || STATICS.into_iter().any(|name| {
            super::bigint_promise::promise_static_function_info(name)
                .is_some_and(|(info, _)| unsafe { (*info).code == code })
        })
}
