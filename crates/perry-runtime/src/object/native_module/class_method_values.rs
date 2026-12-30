pub(crate) fn class_evaluation_method_value_for_name(
    owner_class_id: u32,
    method_name: &str,
    evaluation_brand: f64,
) -> f64 {
    // The method's home is this evaluation's prototype object, the value a
    // `C.prototype` read of `evaluation_brand` returns. Building it fills
    // every method value of the evaluation (`finish_class_evaluation_prototype`,
    // which passes the prototype it is filling), so the read below finds the
    // value that fill made.
    let scope = crate::gc::RuntimeHandleScope::new();
    let brand = scope.root_nanbox_f64(evaluation_brand);
    let home = scope.root_nanbox_f64(evaluation_method_home(owner_class_id, evaluation_brand));
    class_evaluation_method_value_for_name_bytes(
        owner_class_id,
        method_name.as_bytes(),
        brand.get_nanbox_f64(),
        home.get_nanbox_f64(),
    )
}

/// The prototype object a method of `owner_class_id`'s evaluation
/// `evaluation_brand` belongs to: that evaluation's prototype when the brand
/// is its class object, else the declared prototype (what B2's `prototype`
/// read returns for the class).
fn evaluation_method_home(owner_class_id: u32, evaluation_brand: f64) -> f64 {
    if class_registry::is_class_object_value(evaluation_brand) {
        let class = JSValue::from_bits(evaluation_brand.to_bits()).as_pointer::<ObjectHeader>();
        if !class.is_null() && crate::object::object_member_class_id(class) == owner_class_id {
            // SAFETY: a live class object of `owner_class_id`.
            let proto =
                unsafe { crate::object::field_get_set::class_object_prototype_value(class) };
            return f64::from_bits(proto.bits());
        }
    }
    class_registry::class_decl_prototype_value(owner_class_id)
}

/// `home` is the method's prototype object (P3 B4a: a bound method value's
/// receiver is never the 0x7FFE prototype word; dispatch reads the owner off
/// the prototype object, `class_prototype_object_id`).
pub(crate) fn class_evaluation_method_value_for_name_bytes(
    owner_class_id: u32,
    method_name: &[u8],
    evaluation_brand: f64,
    home: f64,
) -> f64 {
    // A template compiled with method entries gives each evaluation's
    // prototype its own function object per method (`<method>__eclo`): that
    // is the evaluation's method value while the prototype still holds it.
    if let Some(value) =
        evaluation_prototype_method_value_bytes(owner_class_id, method_name, evaluation_brand)
    {
        return value;
    }
    let mut cache_key = format!("#<perry:class-evaluation-method:{owner_class_id}:").into_bytes();
    cache_key.extend_from_slice(method_name);
    cache_key.push(b'>');
    let cached = crate::object::js_object_get_own_field_or_undef(
        evaluation_brand,
        cache_key.as_ptr(),
        cache_key.len(),
    );
    if cached.to_bits() != crate::value::TAG_UNDEFINED {
        return cached;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let brand = scope.root_nanbox_f64(evaluation_brand);
    let home = scope.root_nanbox_f64(home);
    let name = intern_class_method_name_bytes(owner_class_id, method_name);
    let method = build_bound_method_closure_with_private_brand(
        home.get_nanbox_f64(),
        name.as_ptr(),
        name.len(),
        Some(brand.get_nanbox_f64()),
    );
    let method = scope.root_nanbox_f64(method);
    set_function_name_bytes(method.get_nanbox_f64(), method_name);
    let key = crate::string::js_string_from_bytes(cache_key.as_ptr(), cache_key.len() as u32);
    let key = scope.root_string_ptr(key);
    let class_obj = JSValue::from_bits(brand.get_nanbox_f64().to_bits())
        .as_pointer::<ObjectHeader>() as *mut ObjectHeader;
    let class_obj = scope.root_raw_mut_ptr(class_obj);
    class_obj.with_mut_ptr::<ObjectHeader, _>(|class_obj| {
        key.with_const_ptr::<crate::StringHeader, _>(|key| {
            crate::object::descriptor_state::define_builtin_data_property_bytes(
                class_obj,
                key,
                method.get_nanbox_f64(),
                &cache_key,
                crate::object::PropertyAttrs::new(true, true, true),
            );
        });
    });
    method.get_nanbox_f64()
}

pub(crate) fn set_function_name_bytes(function: f64, name: &[u8]) {
    let value = crate::JSValue::from_bits(function.to_bits());
    if !value.is_pointer() {
        return;
    }
    // R1: a body whose static info names it so needs no `name` bag.
    let closure = value.as_pointer::<crate::closure::ClosureHeader>() as usize;
    if closure != 0
        && unsafe {
            crate::closure::is_closure_ptr(closure)
                && crate::closure::props::info_states_intrinsics(closure, name, None)
        }
    {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let function = scope
        .root_raw_mut_ptr(value.as_pointer::<crate::closure::ClosureHeader>()
            as *mut crate::closure::ClosureHeader);
    let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let name = scope.root_string_ptr(name);
    function.with_mut_ptr::<crate::closure::ClosureHeader, _>(|function| {
        let value = name.with_const_ptr::<crate::StringHeader, _>(|name| {
            crate::value::js_nanbox_string(name as i64)
        });
        crate::closure::closure_define_data_with_attrs(
            function as usize,
            "name",
            value,
            crate::object::PropertyAttrs::new(false, false, true),
        );
    });
}

pub(crate) fn class_private_static_method_value_for_name(
    owner_class_id: u32,
    method_name: &str,
    evaluation_brand: f64,
) -> f64 {
    let cache_name = format!("#<perry:static-private-method:{method_name}>");
    if class_registry::is_class_object_value(evaluation_brand) {
        let cached = crate::object::js_object_get_own_field_or_undef(
            evaluation_brand,
            cache_name.as_ptr(),
            cache_name.len(),
        );
        if cached.to_bits() != crate::value::TAG_UNDEFINED {
            return cached;
        }

        let scope = crate::gc::RuntimeHandleScope::new();
        let brand = scope.root_nanbox_f64(evaluation_brand);
        let method = private_static_method_function(owner_class_id, method_name, evaluation_brand);
        let method = scope.root_nanbox_f64(method);
        let key = crate::string::js_string_from_bytes(cache_name.as_ptr(), cache_name.len() as u32);
        let key = scope.root_string_ptr(key);
        let class_obj = JSValue::from_bits(brand.get_nanbox_f64().to_bits())
            .as_pointer::<ObjectHeader>() as *mut ObjectHeader;
        let class_obj = scope.root_raw_mut_ptr(class_obj);
        class_obj.with_mut_ptr::<ObjectHeader, _>(|class_obj| {
            key.with_const_ptr::<crate::StringHeader, _>(|key| {
                crate::object::define_builtin_data_property(
                    class_obj,
                    key,
                    method.get_nanbox_f64(),
                    cache_name.clone(),
                    crate::object::PropertyAttrs::new(true, true, true),
                );
            })
        });
        return method.get_nanbox_f64();
    }

    use crate::object::class_registry::{
        ClassDeclarationValueKind, class_declaration_value, class_declaration_value_store,
    };
    let kind = ClassDeclarationValueKind::PrivateStaticMethod;
    if let Some(bits) = class_declaration_value(owner_class_id, kind, method_name) {
        return f64::from_bits(bits);
    }
    let method = private_static_method_function(owner_class_id, method_name, evaluation_brand);
    class_declaration_value_store(owner_class_id, kind, method_name, method.to_bits());
    method
}

/// A new function object for private static method `name`. It runs the
/// declaration's own entry, as a public static method's does, so its kind, its
/// `length` and a generator's `prototype` are the declaration's. Its home is the
/// evaluation `brand`, or the function object of a class evaluated once. Only a
/// declaration without an entry is a stub that dispatches by name.
fn private_static_method_function(class_id: u32, name: &str, brand: f64) -> f64 {
    let Some(code) = class_registry::class_own_static_method_code(class_id, name) else {
        let name = intern_class_method_name(class_id, name);
        return build_bound_method_closure_with_private_brand(
            class_constructor_ref_value(class_id),
            name.as_ptr(),
            name.len(),
            Some(brand),
        );
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let home = scope.root_nanbox_f64(if class_registry::is_class_object_value(brand) {
        brand
    } else {
        class_constructor_ref_value(class_id)
    });
    // SAFETY: `code` is this declaration's `JsFunctionInfo`, and the home goes
    // into the closure before anything else can allocate.
    let method = unsafe {
        let closure = crate::object::field_get_set::static_method_value(code);
        crate::object::field_get_set::set_static_method_home(closure, home.get_nanbox_f64());
        scope.root_nanbox_f64(crate::value::js_nanbox_pointer(closure as i64))
    };
    set_function_name_bytes(method.get_nanbox_f64(), name.as_bytes());
    method.get_nanbox_f64()
}
type NameBytes = &'static [u8];
type Interner<T> = OnceLock<RwLock<T>>;

static CLASS_METHOD_NAME_INTERNER: Interner<HashMap<(u32, Vec<u8>), NameBytes>> = OnceLock::new();

/// Stable storage for the method-name pointer captured by bound-method
/// closures. The key set is bounded by the program's declared class methods,
/// even when one class expression is evaluated arbitrarily many times.
pub(super) fn intern_class_method_name(class_id: u32, method_name: &str) -> &'static [u8] {
    intern_class_method_name_bytes(class_id, method_name.as_bytes())
}

pub(super) fn intern_class_method_name_bytes(class_id: u32, method_name: &[u8]) -> &'static [u8] {
    let interner =
        crate::once_init::get_or_init(&CLASS_METHOD_NAME_INTERNER, || RwLock::new(HashMap::new()));
    let key = (class_id, method_name.to_vec());
    if let Ok(guard) = interner.read()
        && let Some(bytes) = guard.get(&key).copied()
    {
        return bytes;
    }
    let mut guard = interner
        .write()
        .expect("class method name interner poisoned");
    if let Some(bytes) = guard.get(&key).copied() {
        return bytes;
    }
    let bytes: &'static [u8] = method_name.to_vec().leak();
    guard.insert(key, bytes);
    bytes
}

/// Allocate a bound-method closure for the named method. Keeping this raw
/// builder separate avoids recursion through the canonical method cache.
pub(crate) fn build_bound_method_closure(
    instance: f64,
    method_name_ptr: *const u8,
    method_name_len: usize,
) -> f64 {
    build_bound_method_closure_with_private_brand(instance, method_name_ptr, method_name_len, None)
}

/// The function object evaluation `brand` (a class object of template
/// `owner_class_id`) holds for method `name` in its prototype, while that
/// prototype's own `name` is still the declaration's entry-backed function at
/// home in `brand`. `None` for a template without method entries.
fn evaluation_prototype_method_value_bytes(
    owner_class_id: u32,
    name: &[u8],
    brand: f64,
) -> Option<f64> {
    if !class_registry::is_class_object_value(brand) {
        return None;
    }
    let class = JSValue::from_bits(brand.to_bits()).as_pointer::<ObjectHeader>();
    if class.is_null() || crate::object::object_member_class_id(class) != owner_class_id {
        return None;
    }
    // This also runs while the prototype's members are being filled. Read
    // an existing holder only; asking to build it here would recurse for a
    // declaration without a closure-convention entry.
    let proto = crate::object::field_get_set::class_object_materialized_prototype(class)?;
    let value = class_registry::class_object_own_field_bytes(proto, name)?;
    let closure = JSValue::from_bits(value.to_bits());
    if !closure.is_pointer() {
        return None;
    }
    let closure = closure.as_pointer::<crate::closure::ClosureHeader>();
    unsafe {
        (crate::object::native_module::class_method_value_target(value.to_bits()).is_some()
            && crate::closure::js_closure_get_capture_bits(closure, 0) == brand.to_bits())
        .then_some(value)
    }
}
