// Class constructor/prototype REF values and the prototype-method lookups
// keyed off them.
//
// A class constructor value is its function object (`class_value`); the
// `C.prototype` half is a `0x7FFE` word with `CLASS_PROTOTYPE_REF_FLAG` set,
// which is never an int32 number. Since P3 B2 that word is runtime-internal
// only (a method's home for super/brand lookup): a `C.prototype` read returns
// the declaration's prototype object, or `undefined` for an id with no
// declaration (`get_field_by_name.rs`, `construct.rs`), never this word. Extracted from `native_module.rs` to keep that file
// under the repository's 2000-line cap. Textually `include!`d (like
// `class_method_values.rs`), so every item keeps the module path and visibility
// it had before -- hence line comments, not `//!` inner docs, which are illegal
// away from the top of a module.

pub(crate) const CLASS_PROTOTYPE_REF_FLAG: u64 = 1u64 << 32;

/// The VALUE of class `class_id`'s constructor: its function object.
pub(crate) fn class_constructor_ref_value(class_id: u32) -> f64 {
    super::class_value::class_value(class_id)
}

/// A stable, non-moving KEY for class `class_id`'s constructor, for side
/// tables that key by value bits (the legacy immediate's bits; never a value
/// handed to user code).
pub(crate) fn class_constructor_key_bits(class_id: u32) -> u64 {
    0x7FFE_0000_0000_0000u64 | (class_id as u64 & 0xFFFF_FFFF)
}

/// A class method's home word: the capture-0 marker of a method declaration
/// value (`class_method_declaration_value_bytes`) naming the class whose
/// prototype is the method's `[[HomeObject]]`. Runtime-internal, in the 0x7FFE
/// space (R4): only `js_class_method_home` and
/// `class_method_value_target` read it, and it is never a JS value.
pub(crate) fn class_method_home_word(class_id: u32) -> f64 {
    f64::from_bits(
        0x7FFE_0000_0000_0000u64 | CLASS_PROTOTYPE_REF_FLAG | (class_id as u64 & 0xFFFF_FFFF),
    )
}

/// The class a [`class_method_home_word`] names. Only for a method's home
/// capture: a JS value is never this word.
#[inline]
pub(crate) fn class_method_home_id(value: f64) -> Option<u32> {
    let bits = value.to_bits();
    if (bits >> 48) == 0x7FFE && (bits & CLASS_PROTOTYPE_REF_FLAG) != 0 {
        let class_id = (bits & 0xFFFF_FFFF) as u32;
        if class_id != 0 && is_class_id_registered(class_id) {
            return Some(class_id);
        }
    }
    None
}

/// The class whose prototype object `value` is: its declared prototype or one
/// evaluation's (`class_id_for_decl_prototype_object`, a structural answer
/// read off the object). A bound method value whose receiver is a class's
/// prototype is that class's unbound method: dispatch runs the owner's body
/// with the call-time `this` (P3 B4a: the receiver is the prototype object,
/// never the 0x7FFE prototype word).
#[inline]
pub(crate) fn class_prototype_object_id(value: f64) -> Option<u32> {
    let value = JSValue::from_bits(value.to_bits());
    if !value.is_pointer() {
        return None;
    }
    super::class_registry::class_id_for_decl_prototype_object(value.as_pointer::<u8>() as usize)
}

/// A class constructor -> the class id: `value` is a class function object.
/// Anything else (an INT32 number, a method's home word, any other value) is
/// no class.
#[inline]
pub(crate) fn class_ref_id(value: f64) -> Option<u32> {
    super::class_value::class_value_id(value)
}

pub(crate) unsafe fn metadata_key_to_string(value: f64) -> Option<String> {
    let bytes = metadata_key_to_bytes(value)?;
    std::str::from_utf8(&bytes).ok().map(str::to_owned)
}

pub(crate) unsafe fn metadata_key_to_bytes(value: f64) -> Option<Vec<u8>> {
    let key_str = crate::builtins::js_string_coerce(value);
    if key_str.is_null() {
        return None;
    }
    let name_ptr = (key_str as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    let name_len = (*key_str).byte_len as usize;
    Some(std::slice::from_raw_parts(name_ptr, name_len).to_vec())
}

pub(crate) fn class_has_own_method(class_id: u32, method_name: &str) -> bool {
    class_has_own_method_bytes(class_id, method_name.as_bytes())
}

pub(crate) fn class_has_own_method_bytes(class_id: u32, method_name: &[u8]) -> bool {
    let _no_move = crate::gc::GcSuppressScope::new();
    if crate::object::native_call_method::class_holder::name_is_not_a_prototype_method(method_name)
        && let Ok(method_name) = std::str::from_utf8(method_name)
        && class_non_property_method_value(class_id, method_name).is_some()
    {
        return true;
    }
    class_own_data_value(class_id, method_name).is_some()
}

/// The value of the data property `name` of the class's prototype object. The
/// caller reads it before it allocates.
pub(crate) fn class_own_data_value(class_id: u32, name: &[u8]) -> Option<u64> {
    let _no_move = crate::gc::GcSuppressScope::new();
    let selected = crate::object::class_registry::decl_prototype_identity_id(class_id);
    let word = crate::object::class_holder_word_selected(selected);
    let existing = crate::JSValue::from_bits(word);
    let start = if !existing.is_pointer() {
        let proto = JSValue::from_bits(
            crate::object::class_registry::class_decl_prototype_value_selected(selected).to_bits(),
        );
        if !proto.is_pointer() {
            return None;
        }
        proto.as_pointer::<ObjectHeader>()
    } else {
        existing.as_pointer::<ObjectHeader>()
    };
    let key = crate::object::native_call_method::class_holder::MethodKey::bytes(name);
    match unsafe { crate::object::native_call_method::class_holder::chain_method(start, &key) } {
        crate::object::native_call_method::class_holder::ChainMethod::Data {
            value,
            holder,
            ..
        } if holder == start => Some(value),
        _ => None,
    }
}

/// A method membership query is a data slot read from the actual chain.
pub(crate) fn class_instance_has_method(class_id: u32, name: &str) -> bool {
    let _no_move = crate::gc::GcSuppressScope::new();
    let word = crate::object::class_holder_word(class_id);
    let existing = crate::JSValue::from_bits(word);
    let start = if !existing.is_pointer() {
        let proto =
            JSValue::from_bits(crate::object::class_decl_prototype_value(class_id).to_bits());
        if !proto.is_pointer() {
            return false;
        }
        proto.as_pointer::<ObjectHeader>()
    } else {
        existing.as_pointer::<ObjectHeader>()
    };
    let key = crate::object::native_call_method::class_holder::MethodKey::bytes(name.as_bytes());
    !matches!(
        unsafe { crate::object::native_call_method::class_holder::chain_method(start, &key) },
        crate::object::native_call_method::class_holder::ChainMethod::Absent
    )
}

pub fn class_prototype_method_value_for_name(class_id: u32, method_name: &str) -> f64 {
    class_prototype_method_value_for_name_bytes(class_id, method_name.as_bytes())
}

pub(crate) fn class_prototype_method_value_for_name_bytes(
    class_id: u32,
    method_name: &[u8],
) -> f64 {
    class_prototype_method_value_at(class_id, method_name, None)
}

/// [`class_prototype_method_value_for_name_bytes`] for a method declared at
/// `known` (its declaration index), when the caller holds it: the declaration
/// is then read at that index, never searched for by name.
pub(crate) fn class_prototype_method_value_at(
    class_id: u32,
    method_name: &[u8],
    known: Option<u32>,
) -> f64 {
    if let Some(bits) = class_kept_method_value(class_id, method_name, known) {
        return f64::from_bits(bits);
    }
    // The class's holder keeps its method values, so a declared class gets
    // its holder here. Minting builds the prototype, which materializes and
    // keeps the class's methods itself: read again before making a second
    // object for the same method. A per-evaluation template keeps no holder
    // for a value read (building it would evaluate the template's heritage);
    // each evaluation keeps its own method values on its class object.
    if class_id != 0
        && crate::object::class_value::class_value_if_minted(class_id).is_none()
        && !crate::object::class_registry::template_has_class_objects(class_id)
    {
        crate::object::class_value::class_value_ptr(class_id);
        if let Some(bits) = class_kept_method_value(class_id, method_name, known) {
            return f64::from_bits(bits);
        }
    }

    // The declaration is read only to materialize its function object.
    // Calls and probes subsequently read the holder's slot.
    let declared = match known {
        Some(index) => {
            crate::object::class_registry::declarations::class_method_decl_at(class_id, index)
        }
        None => crate::object::class_registry::declarations::class_method_decl_bytes(
            class_id,
            method_name,
        ),
    };
    let declaration = declared.map(|m| {
        (
            m.code as usize,
            m.param_count,
            m.has_synthetic_arguments(),
            m.has_rest(),
            m.entry as usize,
            m.name.is_null() || m.is_symbol_named(),
        )
    });
    let Some((body, params, synthetic, rest, entry, computed_name)) = declaration else {
        if crate::object::native_call_method::class_holder::name_is_not_a_prototype_method(
            method_name,
        ) {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        return std::str::from_utf8(method_name)
            .ok()
            .and_then(|name| crate::object::class_method_slot_value(class_id, name))
            .map(f64::from_bits)
            .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED));
    };
    let value = class_method_declaration_value_bytes(
        class_method_home_word(class_id),
        method_name,
        MethodBody {
            body,
            params,
            synthetic,
            rest,
            entry,
        },
        computed_name,
    );
    // The immutable declaration input distinguishes a literal alias-looking
    // string key from a private or symbol member at materialization. Readers
    // use this typed function-value entry, never reclassify a deleted key.
    let kind = if crate::object::class_registry::proto_member_has_no_string_key_bytes(
        class_id,
        method_name,
    ) {
        ClassDeclarationValueKind::NonPropertyMethod
    } else {
        ClassDeclarationValueKind::Method
    };
    crate::object::class_registry::class_declaration_value_store_known(
        class_id,
        kind,
        method_name,
        known,
        value.to_bits(),
    );
    value
}

/// The method value class `class_id`'s holder keeps for `name`: one name
/// has one kind (`proto_member_has_no_string_key` decides it, as the store
/// below does).
fn class_kept_method_value(class_id: u32, name: &[u8], known: Option<u32>) -> Option<u64> {
    use crate::object::class_registry::{ClassDeclarationValueKind, class_declaration_value_known};
    let kind =
        if crate::object::class_registry::proto_member_has_no_string_key_bytes(class_id, name) {
            ClassDeclarationValueKind::NonPropertyMethod
        } else {
            ClassDeclarationValueKind::Method
        };
    class_declaration_value_known(class_id, kind, name, known)
}

/// A materialized lexical/symbol member, separate from public properties.
pub(crate) fn class_non_property_method_value(class_id: u32, name: &str) -> Option<u64> {
    let _ = class_prototype_method_value_for_name(class_id, name);
    crate::object::class_registry::class_declaration_value(
        class_id,
        crate::object::class_registry::ClassDeclarationValueKind::NonPropertyMethod,
        name,
    )
}

/// The compiled body of a method and its parameters.
pub(crate) struct MethodBody {
    pub(crate) body: usize,
    pub(crate) params: u32,
    pub(crate) synthetic: bool,
    pub(crate) rest: bool,
    pub(crate) entry: usize,
}

/// The function object of declared class `class_id`'s method `name` whose
/// closure-convention entry is `code` (its JsFunctionInfo): capture 0 is
/// `C.prototype`'s ref. Built once per method (the caller caches it), which
/// is also when the entry's code is given the method's name: module init
/// registers none, so a class costs nothing per method until a method value
/// exists.
/// Materialize a method from immutable image input. Capture 0 is its home;
/// the remaining non-pointer captures retain the legacy body ABI for private
/// calls, native declarations and source reflection, without registry reads.
#[inline]
pub(crate) fn class_method_declaration_value(
    home: f64,
    name: impl AsRef<[u8]>,
    MethodBody {
        body,
        params,
        synthetic,
        rest,
        entry,
    }: MethodBody,
    computed_name: bool,
) -> f64 {
    class_method_declaration_value_bytes(
        home,
        name.as_ref(),
        MethodBody {
            body,
            params,
            synthetic,
            rest,
            entry,
        },
        computed_name,
    )
}

#[inline(never)]
pub(crate) fn class_method_declaration_value_bytes(
    home: f64,
    name: &[u8],
    MethodBody {
        body,
        params,
        synthetic,
        rest,
        entry,
    }: MethodBody,
    computed_name: bool,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let home = scope.root_nanbox_f64(home);
    let info = if entry != 0 {
        entry as *const crate::closure::JsFunctionInfo
    } else {
        &NATIVE_CLASS_METHOD_INFO
    };
    let f = crate::closure::js_closure_alloc(info, 4);
    if f.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let registered = entry != 0
        && !name.is_empty()
        && !crate::builtins::function_has_registered_name(unsafe { &*info })
        && crate::builtins::register_function_name(unsafe { &*info }, name);
    // A compiled method whose body already names it (its image name, or the
    // name registered for its entry) answers `name` as the intrinsic of its
    // base Function shape: the same value and attributes (non-writable,
    // non-enumerable, configurable) as the own data property defined below,
    // and no property bag. The closure then stays on its body's base shape,
    // which every shape-proved function path (bind, call, `.name`) admits.
    // A computed or differing name is defined as an own property.
    // When this operation just published a legacy entry's name, the
    // canonical bytes are already known. An image name still takes precedence,
    // and a refused publication or invalid UTF-8 must use the ordinary read.
    let intrinsic_name = entry != 0
        && !computed_name
        && ((registered
            && unsafe { (*info).flags & crate::codegen_abi::FN_HAS_NAME == 0 }
            && std::str::from_utf8(name).is_ok())
            || unsafe { crate::builtins::function_name_matches_closure(f, name) });
    let facts = u64::from(params) | (u64::from(synthetic) << 32) | (u64::from(rest) << 33);
    unsafe {
        crate::closure::closure_install_boxed_captures(
            f,
            &[
                home.get_nanbox_f64().to_bits(),
                crate::value::TAG_HOLE | ((body as u64 & 0xffff_ffff) << 8),
                crate::value::TAG_HOLE | (((body as u64 >> 32) & 0xffff_ffff) << 8),
                (facts as f64).to_bits(),
            ],
        );
    }
    let f = scope.root_raw_mut_ptr(f);
    if entry == 0 {
        let length = params.saturating_sub(u32::from(synthetic) + u32::from(rest));
        f.with_mut_ptr::<crate::closure::ClosureHeader, _>(|ptr| {
            crate::object::set_builtin_closure_length(ptr as usize, length);
        });
        f.with_mut_ptr::<crate::closure::ClosureHeader, _>(|ptr| {
            crate::object::set_builtin_closure_non_constructable(ptr as usize);
        });
    }
    if intrinsic_name {
        return f.with_mut_ptr::<crate::closure::ClosureHeader, _>(|f_ptr| {
            crate::value::js_nanbox_pointer(f_ptr as i64)
        });
    }
    let name_value = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let name_value = scope.root_string_ptr(name_value);
    f.with_mut_ptr::<crate::closure::ClosureHeader, _>(|ptr| {
        let value = name_value.with_const_ptr::<crate::StringHeader, _>(|key| {
            crate::value::js_nanbox_string(key as i64)
        });
        crate::closure::closure_define_data_with_attrs(
            ptr as usize,
            "name",
            value,
            crate::object::PropertyAttrs::new(false, false, true),
        );
    });
    f.with_mut_ptr::<crate::closure::ClosureHeader, _>(|f_ptr| {
        crate::value::js_nanbox_pointer(f_ptr as i64)
    })
}

pub(crate) fn class_method_entry_declaration_value(class_id: u32, entry: usize, home: f64) -> f64 {
    let declaration =
        crate::object::class_registry::declarations::class_method_decl_by_entry(class_id, entry)
            .map(|(name, m)| {
                (
                    name,
                    m.code as usize,
                    m.param_count,
                    m.has_synthetic_arguments(),
                    m.has_rest(),
                    m.name.is_null() || m.is_symbol_named(),
                )
            });
    let Some((name, body, params, synthetic, rest, computed_name)) = declaration else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    class_method_declaration_value_bytes(
        home,
        &name,
        MethodBody {
            body,
            params,
            synthetic,
            rest,
            entry,
        },
        computed_name,
    )
}

static NATIVE_CLASS_METHOD_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of_native_args(native_class_method, 0);

unsafe extern "C" fn native_class_method(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let (body, params, synthetic, rest) =
        class_method_value_target(crate::value::POINTER_TAG | closure as u64)
            .expect("materialized native method carries its body");
    // A method at home in a class expression's evaluation runs under that
    // evaluation's private brand, as its bound method value would.
    let home = f64::from_bits(crate::closure::js_closure_get_capture_bits(closure, 0));
    let brand = super::class_registry::is_class_object_value(home).then_some(home);
    super::class_registry::call_vtable_method_value(
        body,
        this.as_f64(),
        args,
        len,
        MethodParams {
            param_count: params,
            has_synthetic_arguments: synthetic,
            has_rest: rest,
        },
        brand,
    )
}

/// A declaration function object's retained raw-body ABI. Arbitrary function
/// values have no legacy target and are called through their JsFunctionInfo.
pub(crate) unsafe fn class_method_value_target(value: u64) -> Option<(usize, u32, bool, bool)> {
    let v = JSValue::from_bits(value);
    if !v.is_pointer() || !crate::closure::is_closure_ptr(v.as_pointer::<u8>() as usize) {
        return None;
    }
    let closure = v.as_pointer::<crate::closure::ClosureHeader>();
    if crate::closure::real_capture_count((*closure).capture_count) != 4 {
        return None;
    }
    let home = f64::from_bits(crate::closure::js_closure_get_capture_bits(closure, 0));
    if class_method_home_id(home).is_none() && !super::class_registry::is_class_object_value(home) {
        return None;
    }
    let low = crate::closure::js_closure_get_capture_bits(closure, 1);
    let high = crate::closure::js_closure_get_capture_bits(closure, 2);
    // Opaque ABI words in the existing non-pointer hole band. They never
    // escape the function object. A JavaScript value cannot contain a hole
    // with a payload, and two canonical holes would name the rejected null
    // body, so an ordinary capture list cannot forge this convention.
    let payload = 0xffff_ffffu64 << 8;
    if low & !payload != crate::value::TAG_HOLE || high & !payload != crate::value::TAG_HOLE {
        return None;
    }
    let body = ((low >> 8) & 0xffff_ffff) | (((high >> 8) & 0xffff_ffff) << 32);
    if body == 0 {
        return None;
    }
    let facts = f64::from_bits(crate::closure::js_closure_get_capture_bits(closure, 3)) as u64;
    Some((
        body as usize,
        facts as u32,
        facts & (1 << 32) != 0,
        facts & (1 << 33) != 0,
    ))
}

/// The method body a class method's function object runs, for its retained
/// source text: `closure` runs the closure-convention entry of a method of the
/// class its home capture names (`C.prototype`'s ref for a declared class, the
/// evaluation's class object for a per-evaluation template).
pub(crate) unsafe fn class_method_entry_source_func_ptr(
    closure: *const crate::closure::ClosureHeader,
) -> Option<usize> {
    class_method_value_target(crate::value::POINTER_TAG | closure as u64).map(|m| m.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_class_prototype_method_value(class_ref: f64, method_key: f64) -> f64 {
    let Some(class_id) = class_ref_id(class_ref) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let method_name = unsafe { metadata_key_to_bytes(method_key) };
    let Some(method_name) = method_name else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    crate::object::class_method_slot_value_bytes(class_id, &method_name)
        .map(f64::from_bits)
        .unwrap_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED))
}

#[cfg(test)]
mod method_birth_tests {
    unsafe extern "C" fn entry(
        _callee: *const crate::closure::ClosureHeader,
        _this: crate::closure::JsThis,
        _args: *const f64,
        _len: usize,
    ) -> f64 {
        0.0
    }

    static OWNER: crate::codegen_abi::FunctionMetadataOwner =
        crate::codegen_abi::FunctionMetadataOwner::native();
    static INFO: crate::codegen_abi::NativeFunctionInfo =
        crate::codegen_abi::NativeFunctionInfo::new(
            crate::closure::JsFunctionInfo::of_native_args(entry, 1)
                .with_flags(crate::codegen_abi::FN_COMPILED_BODY),
            &OWNER,
        );

    #[test]
    fn compiled_literal_method_preserves_bind_birth_shape() {
        unsafe {
            let scope = crate::gc::RuntimeHandleScope::new();
            let make = |name: &[u8], computed| {
                super::class_method_declaration_value(
                    f64::from_bits(crate::value::TAG_UNDEFINED),
                    name,
                    crate::object::native_module::MethodBody {
                        body: entry as *const () as usize,
                        params: 1,
                        synthetic: false,
                        rest: false,
                        entry: &INFO.info as *const _ as usize,
                    },
                    computed,
                )
            };
            let literal = scope.root_nanbox_f64(make(b"plain", false));
            let dynamic = scope.root_nanbox_f64(make(&[0xed, 0xa0, 0x80], true));
            let bind = |target| crate::closure::js_function_bind(target, std::ptr::null(), 0);
            let literal_bound = scope.root_nanbox_f64(bind(literal.get_nanbox_f64()));
            let dynamic_bound = scope.root_nanbox_f64(bind(dynamic.get_nanbox_f64()));
            let captures = |value: f64| {
                let ptr = crate::JSValue::from_bits(value.to_bits())
                    .as_pointer::<crate::closure::ClosureHeader>();
                crate::closure::real_capture_count((*ptr).capture_count)
            };
            assert_eq!(captures(literal_bound.get_nanbox_f64()), 3);
            assert_eq!(captures(dynamic_bound.get_nanbox_f64()), 5);
            let ptr = crate::value::js_nanbox_get_pointer(dynamic.get_nanbox_f64()) as usize;
            let name = crate::closure::closure_get_dynamic_prop(ptr, "name");
            let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
            assert_eq!(
                crate::string::js_string_key_bytes(
                    crate::JSValue::from_bits(name.to_bits()),
                    &mut scratch
                ),
                Some(&[0xed, 0xa0, 0x80][..]),
            );
        }
    }
}
