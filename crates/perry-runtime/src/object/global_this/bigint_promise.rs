use super::*;

fn nanbox_array_or_undef(arr: *mut crate::array::ArrayHeader) -> f64 {
    if arr.is_null() {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        crate::value::js_nanbox_pointer(arr as i64)
    }
}

pub(crate) extern "C" fn object_keys_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    nanbox_array_or_undef(super::super::js_object_keys_value(value))
}

pub(crate) extern "C" fn object_values_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    nanbox_array_or_undef(super::super::js_object_values_value(value))
}

pub(crate) extern "C" fn object_entries_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    nanbox_array_or_undef(super::super::js_object_entries_value(value))
}

pub(crate) extern "C" fn object_freeze_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    let holder = crate::object::builtin_proto::interp_target(closure, value);
    // SAFETY: `holder` names a live operand's holder or is 0.
    unsafe { crate::object::builtin_proto::interp_refuse_integrity(holder) };
    crate::dyn_eval_hooks::interp_write_scope(holder, || super::super::js_object_freeze(value))
}

pub(crate) extern "C" fn object_create_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    props: f64,
) -> f64 {
    if props.to_bits() == crate::value::TAG_UNDEFINED {
        super::super::js_object_create(value)
    } else {
        super::super::js_object_create_with_props(value, props)
    }
}

pub(crate) extern "C" fn object_seal_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    let holder = crate::object::builtin_proto::interp_target(closure, value);
    // SAFETY: `holder` names a live operand's holder or is 0.
    unsafe { crate::object::builtin_proto::interp_refuse_integrity(holder) };
    crate::dyn_eval_hooks::interp_write_scope(holder, || super::super::js_object_seal(value))
}

pub(crate) extern "C" fn object_is_sealed_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    super::super::js_object_is_sealed(value)
}

pub(crate) extern "C" fn object_is_frozen_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    super::super::js_object_is_frozen(value)
}

pub(crate) extern "C" fn object_is_extensible_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    super::super::js_object_is_extensible(value)
}

pub(crate) extern "C" fn object_prevent_extensions_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    super::super::js_object_prevent_extensions(value)
}

pub(crate) extern "C" fn object_is_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    super::super::js_object_is(a, b)
}

pub(crate) extern "C" fn object_set_prototype_of_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    obj: f64,
    proto: f64,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    crate::dyn_eval_hooks::interp_write_scope(
        crate::object::builtin_proto::interp_target(closure, obj),
        || super::super::js_object_set_prototype_of(obj, proto),
    )
}

pub(crate) extern "C" fn object_get_own_property_symbols_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let arr = unsafe { crate::symbol::js_object_get_own_property_symbols(value) };
    crate::value::js_nanbox_pointer(arr)
}

pub(crate) extern "C" fn object_get_own_property_descriptors_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    super::super::js_object_get_own_property_descriptors(value)
}

pub(crate) extern "C" fn object_define_properties_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    descriptors: f64,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    crate::dyn_eval_hooks::interp_write_scope(
        crate::object::builtin_proto::interp_target(closure, target),
        || super::super::js_object_define_properties(target, descriptors),
    )
}

pub(crate) extern "C" fn object_group_by_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    items: f64,
    callback: f64,
) -> f64 {
    super::super::js_object_group_by(items, callback)
}

/// `Map.groupBy` read as a value (`const g = Map.groupBy; g(items, cb)`).
pub(crate) extern "C" fn map_group_by_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    items: f64,
    callback: f64,
) -> f64 {
    super::super::js_map_group_by(items, callback)
}

/// `RegExp.escape` read as a value (`["a.b"].map(RegExp.escape)`).
pub(crate) extern "C" fn regexp_escape_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    input: f64,
) -> f64 {
    crate::regex::js_regexp_escape(input)
}

pub(crate) extern "C" fn object_get_prototype_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    super::super::js_object_get_prototype_of(value)
}

pub(crate) extern "C" fn object_get_own_property_names_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    super::super::js_object_get_own_property_names(value)
}

pub(crate) extern "C" fn object_get_own_property_descriptor_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    obj: f64,
    key: f64,
) -> f64 {
    super::super::js_object_get_own_property_descriptor(obj, key)
}

pub(crate) extern "C" fn object_define_property_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    obj: f64,
    key: f64,
    descriptor: f64,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    crate::dyn_eval_hooks::interp_write_scope(
        crate::object::builtin_proto::interp_target(closure, obj),
        || {
            let [obj, key, descriptor] =
                crate::builtin_write_guard::checked_call([obj, key, descriptor], None);
            super::super::js_object_define_property(obj, key, descriptor)
        },
    )
}

pub(crate) extern "C" fn object_from_entries_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    super::super::js_object_from_entries(value)
}

/// `Object.assign(target, ...sources)`: takes its arguments in place
/// (`FN_REST_NATIVE_ARGS`). ToObject of the target and every source's getters
/// can collect, so the arguments are rooted before the first of them and each
/// source is read from its handle when its turn comes.
pub(crate) unsafe extern "C" fn object_assign_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    let interp = crate::dyn_eval_hooks::take_interp_callee(closure);
    let args = unsafe { super::array_error::native_args(args, len) };
    let scope = crate::gc::RuntimeHandleScope::new();
    let roots = scope.root_nanbox_f64_slice(args);
    let target = roots
        .first()
        .map_or(f64::from_bits(crate::value::TAG_UNDEFINED), |root| {
            root.get_nanbox_f64()
        });
    let validated =
        scope.root_nanbox_f64(unsafe { super::super::js_object_assign_validate_target(target) });
    for source in roots.iter().skip(1) {
        let holder = interp.map_or(0, |mode| {
            // SAFETY: a rooted operand of the live call.
            let holder = unsafe {
                crate::object::builtin_proto::interp_protected_holder(validated.get_nanbox_f64())
            };
            crate::dyn_eval_hooks::holder_in_mode(holder, mode)
        });
        crate::dyn_eval_hooks::interp_write_scope(holder, || unsafe {
            super::super::js_object_assign_one(validated.get_nanbox_f64(), source.get_nanbox_f64())
        });
    }
    validated.get_nanbox_f64()
}

/// `Object.hasOwn(obj, key)` (ES2022) reified as a callable value so the
/// feature-detect idiom `typeof Object.hasOwn === "undefined" ? … :
/// Object.hasOwn` (iconv-lite's merge-exports, #3527) binds a real callable
/// instead of a non-callable handle. Backed by the same runtime helper as
/// `Object.prototype.hasOwnProperty.call(obj, key)`.
pub(crate) extern "C" fn object_hasown_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    obj: f64,
    key: f64,
) -> f64 {
    super::super::object_ops::js_object_has_own(obj, key)
}

pub(crate) extern "C" fn array_is_array_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::array::js_array_is_array(value)
}

pub(crate) extern "C" fn array_from_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
    map_fn: f64,
    this_arg: f64,
) -> f64 {
    // `Array.from(items, mapFn, thisArg)` read as a value (`const f = Array.from`,
    // `Reflect.apply`, a spread call) must apply `mapFn`; only the first operand
    // was declared, so the callback was dropped.
    //
    // Reflective `Array.from.call(C, items)` / `Array.from.apply(C, [items])`
    // passes `C` as `this`. Run the spec algorithm — when `C IsConstructor`,
    // the result is built via `Construct(C)`. A plain reflective call (no
    // explicit receiver) leaves `this` as undefined / a non-constructor, so
    // the default `%Array%` path is taken.
    let c = this.as_f64();
    crate::array::array_from_full(c, value, map_fn, this_arg)
}

pub(crate) extern "C" fn array_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    // Reflective `Array.of.call(C, ...items)` passes `C` as `this`; when `C
    // IsConstructor` the result is built via `Construct(C, «len»)`, otherwise the
    // default `%Array%` path is taken. See `array_of_full` (ECMA-262 §23.1.2.3).
    let c = this.as_f64();
    let vals = global_this_rest_array_values(rest);
    crate::array::array_of_full(c, &vals)
}

pub(crate) extern "C" fn array_from_async_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    input: f64,
    map_fn: f64,
    this_arg: f64,
) -> f64 {
    crate::promise::api_hooks::array_from_async()(this.as_f64(), input, map_fn, this_arg)
}

pub(crate) extern "C" fn number_is_nan_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::builtins::js_number_is_nan(value)
}

pub(crate) extern "C" fn number_is_finite_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::builtins::js_number_is_finite(value)
}

pub(crate) extern "C" fn number_is_integer_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::builtins::js_number_is_integer(value)
}

/// Shared impl for `BigInt.asIntN`/`asUintN` (both the ctor-static thunks and
/// the `("bigint", ...)` native-module dispatch). Coerces `bits` via ToIndex
/// (RangeError on negative/non-integer), brand-checks `value` is a BigInt
/// (TypeError otherwise), and returns the NaN-boxed result. `signed` selects
/// asIntN vs asUintN. Diverges (`!`) on bad input, matching Node.
/// `ToBigInt(value)` for `BigInt.asIntN`/`asUintN`'s second argument. BigInt
/// passes through; Boolean → 0n/1n; String → StringToBigInt; an object is first
/// reduced through ToPrimitive("number") (running its `valueOf`/`toString`) and
/// re-coerced; a Number/undefined/null/Symbol throws a TypeError. The
/// primitive cases go through `bigint_coerce::to_bigint`, which needs no
/// typed-array group (only a typed array as the value takes the group's arm).
fn bigint_to_bigint_arg(value: f64) -> f64 {
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_pointer() && !jv.is_bigint() {
        // A typed array: its own patched `valueOf` / `toString` runs first
        // (the group's arm of `bigint_coerce::to_bigint`), as for an element
        // store.
        let addr = (value.to_bits() & crate::value::POINTER_MASK) as usize;
        if crate::typedarray::lookup_typed_array_kind(addr).is_some() {
            return crate::bigint_coerce::to_bigint(value);
        }
        // Array → ToPrimitive(number), then ToBigInt (`[] => "" => 0n`,
        // `[10n] => "10" => 10n`, `[1,2] => "1,2" => throws`). #2378.
        if let Some(primitive) =
            unsafe { crate::value::to_string_array::array_to_primitive(value, 1, false) }
        {
            return bigint_to_bigint_arg(primitive);
        }
        // Object: ToPrimitive("number") then re-coerce. Try a custom
        // [Symbol.toPrimitive] first, then OrdinaryToPrimitive
        // (valueOf-before-toString). A primitive result recurses; anything
        // unconvertible falls through to the TypeError in `bigint_coerce`.
        let prim = unsafe { crate::symbol::js_to_primitive(value, 1) };
        if prim.to_bits() != value.to_bits() {
            return bigint_to_bigint_arg(prim);
        }
        if let crate::value::OrdinaryToPrimitiveOutcome::Primitive(p) =
            unsafe { crate::value::ordinary_to_primitive_number_for_add(value) }
        {
            if p.to_bits() != value.to_bits() {
                return bigint_to_bigint_arg(p);
            }
        }
    }
    crate::bigint_coerce::to_bigint(value)
}

pub(crate) fn bigint_as_n_dispatch(bits_arg: f64, value_arg: f64, signed: bool) -> f64 {
    // Step 1: `bits = ? ToIndex(bits)`. ToIndex = ToIntegerOrInfinity(ToNumber)
    // with a `0 <= n <= 2^53-1` range check. `js_number_coerce` is the full
    // ToNumber (strings, booleans, null/undefined, and objects via
    // ToPrimitive("number") — so a `bits` object's `valueOf`/`toString` runs
    // here, BEFORE `value` is touched, preserving the spec coercion order).
    let bits_num = crate::builtins::js_number_coerce(bits_arg);
    let bits_int = if bits_num.is_nan() {
        0.0
    } else {
        bits_num.trunc()
    };
    if !(0.0..=9_007_199_254_740_991.0).contains(&bits_int) {
        crate::fs::validate::throw_range_error_with_code(
            "The number of bits is invalid (must be a non-negative integer)",
        );
    }
    // Step 2: `bigint = ? ToBigInt(bigint)`. ToBigInt coerces BigInt / Boolean /
    // String (and objects via ToPrimitive); a Number/undefined/null/Symbol
    // throws a TypeError. Runs strictly after ToIndex(bits) above.
    let value_bigint = bigint_to_bigint_arg(value_arg);
    let jv = JSValue::from_bits(value_bigint.to_bits());
    let bits = bits_int as u32;
    let ptr = jv.as_bigint_ptr() as *const crate::bigint::BigIntHeader;
    let r = if signed {
        crate::bigint_hooks::js_bigint_as_int_n(bits, ptr)
    } else {
        crate::bigint_hooks::js_bigint_as_uint_n(bits, ptr)
    };
    f64::from_bits(crate::value::js_nanbox_bigint(r as i64).to_bits())
}

/// FFI entry for the codegen-lowered `BigInt.asIntN(bits, x)` direct call.
#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_as_int_n_call(bits: f64, value: f64) -> f64 {
    bigint_as_n_dispatch(bits, value, true)
}

/// FFI entry for the codegen-lowered `BigInt.asUintN(bits, x)` direct call.
#[unsafe(no_mangle)]
pub extern "C" fn js_bigint_as_uint_n_call(bits: f64, value: f64) -> f64 {
    bigint_as_n_dispatch(bits, value, false)
}

pub(crate) extern "C" fn bigint_as_int_n_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    bits: f64,
    value: f64,
) -> f64 {
    bigint_as_n_dispatch(bits, value, true)
}

pub(crate) extern "C" fn bigint_as_uint_n_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    bits: f64,
    value: f64,
) -> f64 {
    bigint_as_n_dispatch(bits, value, false)
}

pub(crate) extern "C" fn json_parse_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    text: f64,
    reviver: f64,
) -> f64 {
    let text_ptr = crate::value::js_get_string_pointer_unified(text) as *const crate::StringHeader;
    let reviver_value = JSValue::from_bits(reviver.to_bits());
    let parsed = unsafe {
        if reviver_value.is_pointer() {
            crate::json::js_json_parse_with_reviver(
                text_ptr,
                reviver_value.as_pointer::<crate::closure::ClosureHeader>() as i64,
            )
        } else {
            crate::json::js_json_parse(text_ptr)
        }
    };
    f64::from_bits(parsed.bits())
}

pub(crate) extern "C" fn json_stringify_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
    replacer: f64,
    space: f64,
) -> f64 {
    f64::from_bits(unsafe { crate::json::js_json_stringify_full(value, replacer, space) as u64 })
}

pub(crate) extern "C" fn json_raw_json_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    text: f64,
) -> f64 {
    unsafe { crate::json::js_json_raw_json(text) }
}

pub(crate) extern "C" fn json_is_raw_json_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    unsafe { crate::json::js_json_is_raw_json(value) }
}

pub(crate) extern "C" fn reflect_apply_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    this_arg: f64,
    args: f64,
) -> f64 {
    crate::proxy::js_reflect_apply(target, this_arg, args)
}

/// #5989: the reified `Reflect.construct` VALUE was a no-op stub, so any
/// call through a captured binding — Next.js 16's cacheComponents Date
/// extension does `const construct = Reflect.construct; ...
/// construct(OriginalDate, arguments, new.target)` inside its installed
/// wrapper — silently returned `undefined` and the construction result
/// fell back to the unbranded implicit `this` ("Invalid Date" instances
/// everywhere once the wrapper installs). Route to the real
/// `js_reflect_construct`; a missing third argument arrives as
/// `undefined`, which it already resolves to `target` per spec.
pub(crate) extern "C" fn reflect_construct_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    args_like: f64,
    new_target: f64,
) -> f64 {
    crate::proxy::js_reflect_construct(target, args_like, new_target)
}

/// The remaining `Reflect` members reified as REAL values (the same #5989
/// story as `construct`): rolldown/esbuild-bundled "primordials" captures —
/// `exports.ReflectOwnKeys = Reflect.ownKeys` — call these through a stored
/// binding, and the noop stub silently returned `undefined`
/// (a hardened-primordials library froze `Reflect.ownKeys(obj)`'s result at
/// class-static-init time and threw on destructuring the `undefined`).
pub(crate) extern "C" fn reflect_own_keys_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
) -> f64 {
    crate::proxy::js_reflect_own_keys(target)
}

pub(crate) extern "C" fn reflect_get_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    key: f64,
    rest: f64,
) -> f64 {
    let receiver = rest_first(rest).unwrap_or(target);
    crate::proxy::js_reflect_get(target, key, receiver)
}

/// The argument a rest array starts with: a call that passes `undefined` there
/// differs from one that passes nothing.
fn rest_first(rest: f64) -> Option<f64> {
    let rest = crate::value::js_nanbox_get_pointer(rest) as *const crate::array::ArrayHeader;
    (crate::array::js_array_length(rest) > 0).then(|| crate::array::js_array_get_f64(rest, 0))
}

pub(crate) extern "C" fn reflect_set_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    key: f64,
    value: f64,
    rest: f64,
) -> f64 {
    let receiver = rest_first(rest).unwrap_or(target);
    // R-INTERP-NS: called by interpreted code, it writes for that code; a
    // receiver beside the target is written indirectly.
    let mode = if receiver.to_bits() == target.to_bits() {
        0
    } else {
        crate::dyn_eval_hooks::ADDS_ONLY
    };
    let holder = crate::object::builtin_proto::interp_target(closure, receiver);
    let holder = crate::dyn_eval_hooks::holder_in_mode(holder, mode);
    crate::dyn_eval_hooks::interp_write_scope(holder, || {
        let [target, key, value, receiver] =
            crate::builtin_write_guard::checked_reflect_set([target, key, value, receiver]);
        crate::proxy::js_reflect_set(target, key, value, receiver)
    })
}

pub(crate) extern "C" fn reflect_has_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    key: f64,
) -> f64 {
    crate::proxy::js_reflect_has(target, key)
}

pub(crate) extern "C" fn reflect_delete_property_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    key: f64,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    crate::dyn_eval_hooks::interp_write_scope(
        crate::object::builtin_proto::interp_target(closure, target),
        || {
            let [target, key] = crate::builtin_write_guard::checked_call([target, key], None);
            crate::proxy::js_reflect_delete(target, key)
        },
    )
}

pub(crate) extern "C" fn reflect_define_property_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    key: f64,
    descriptor: f64,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    crate::dyn_eval_hooks::interp_write_scope(
        crate::object::builtin_proto::interp_target(closure, target),
        || {
            let [target, key, descriptor] =
                crate::builtin_write_guard::checked_call([target, key, descriptor], None);
            crate::proxy::js_reflect_define_property(target, key, descriptor)
        },
    )
}

pub(crate) extern "C" fn reflect_get_own_property_descriptor_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    key: f64,
) -> f64 {
    crate::proxy::js_reflect_get_own_property_descriptor(target, key)
}

pub(crate) extern "C" fn reflect_get_prototype_of_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
) -> f64 {
    crate::proxy::js_reflect_get_prototype_of(target)
}

pub(crate) extern "C" fn reflect_set_prototype_of_thunk(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    proto: f64,
) -> f64 {
    // R-INTERP-NS: called by interpreted code, it writes for that code.
    crate::dyn_eval_hooks::interp_write_scope(
        crate::object::builtin_proto::interp_target(closure, target),
        || crate::proxy::js_reflect_set_prototype_of(target, proto),
    )
}

pub(crate) extern "C" fn reflect_is_extensible_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
) -> f64 {
    crate::proxy::js_reflect_is_extensible(target)
}

pub(crate) extern "C" fn reflect_prevent_extensions_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
) -> f64 {
    crate::proxy::js_reflect_prevent_extensions(target)
}

pub(crate) extern "C" fn symbol_for_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    key: f64,
) -> f64 {
    unsafe { crate::symbol::js_symbol_for(key) }
}

pub(crate) extern "C" fn symbol_key_for_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    symbol: f64,
) -> f64 {
    unsafe { crate::symbol::js_symbol_key_for(symbol) }
}

pub(crate) extern "C" fn number_is_safe_integer_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    crate::builtins::js_number_is_safe_integer(value)
}

// #4627: reified `String.fromCharCode(...units)` / `fromCodePoint(...points)`.
// Both take the call's arguments in place (`FN_REST_NATIVE_ARGS`).
pub(crate) unsafe extern "C" fn string_from_char_code_static(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let args = unsafe { super::array_error::native_args(args, len) };
    let s = crate::string::js_string_from_char_code_values(args);
    crate::value::js_nanbox_string(s as i64)
}

pub(crate) unsafe extern "C" fn string_from_code_point_static(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let args = unsafe { super::array_error::native_args(args, len) };
    let s = crate::string::js_string_from_code_point_values(args);
    crate::value::js_nanbox_string(s as i64)
}

// #4521: reified `Promise` statics so `Promise.all` / `Promise.resolve` / etc.
// are first-class function values (correct `.name` / `.length`, usable via
// reference, `.call`, `.apply`, spread). Direct calls (`Promise.all([...])`)
// still take the codegen fast path in `lower_call/console_promise.rs`; these
// thunks back value reads and rebound/`.call` usage by delegating to the same
// runtime entry points the direct-call path emits. Spec-internal observable
// semantics (per-iteration `this.resolve`, real resolve-element closures with
// `[[AlreadyCalled]]`, `NewPromiseCapability(this)`) are a follow-up — these
// thunks intentionally use the native Promise machinery regardless of `this`.
extern "C" fn promise_resolve_static(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let this_ctor = this.as_f64();
    crate::promise::js_promise_resolve_spec(this_ctor, value)
}

extern "C" fn promise_reject_static(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let this_ctor = this.as_f64();
    crate::promise::js_promise_reject_spec(this_ctor, reason)
}

extern "C" fn promise_all_static(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    iterable: f64,
) -> f64 {
    let this_ctor = this.as_f64();
    crate::promise::js_promise_all_spec(this_ctor, iterable)
}

extern "C" fn promise_race_static(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    iterable: f64,
) -> f64 {
    let this_ctor = this.as_f64();
    crate::promise::js_promise_race_spec(this_ctor, iterable)
}

extern "C" fn promise_all_settled_static(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    iterable: f64,
) -> f64 {
    let this_ctor = this.as_f64();
    crate::promise::js_promise_all_settled_spec(this_ctor, iterable)
}

extern "C" fn promise_any_static(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    iterable: f64,
) -> f64 {
    let this_ctor = this.as_f64();
    crate::promise::js_promise_any_spec(this_ctor, iterable)
}

extern "C" fn promise_with_resolvers_static(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this_ctor = this.as_f64();
    crate::promise::js_promise_with_resolvers_spec(this_ctor)
}

// `Promise.try(fn, ...args)`: call-arity 1 (callback) + rest (forwarded args).
extern "C" fn promise_try_static(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    callback: f64,
    rest: f64,
) -> f64 {
    let this_ctor = this.as_f64();
    crate::promise::js_promise_try_spec(this_ctor, callback, rest)
}

// #4627: reified `String.raw(callSite, ...substitutions)` tag function. One
// fixed param (the template/cooked object) then a rest of substitutions, which
// `js_string_raw` reads by numeric index — so `rest` (the collected array) is
// passed straight through as the substitutions array-like.
pub(crate) extern "C" fn string_raw_static(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    call_site: f64,
    rest: f64,
) -> f64 {
    let s = crate::string::js_string_raw(call_site, rest);
    crate::value::js_nanbox_string(s as i64)
}

pub(crate) extern "C" fn number_parse_float_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    global_this_parse_float_thunk(closure, this, value)
}

pub(crate) extern "C" fn number_parse_int_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
    radix: f64,
) -> f64 {
    global_this_parse_int_thunk(closure, this, value, radix)
}

pub(crate) extern "C" fn typed_array_from_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    source: f64,
    map_fn: f64,
    this_arg: f64,
) -> f64 {
    // In a native-host realm the constructors, the source's iterators and the
    // mapper are the realm's: a compiled `Uint16Array.from(...)` reaches this
    // standalone algorithm through the static chain, which reads neither
    // (a string source read as length 0, a realm closure mapper failed as
    // "value is not a function"). The realm's own %TypedArray%.from does.
    #[cfg(feature = "native-host-objects")]
    if typed_array_from_of_uses_host(this) {
        return super::host_binary_intrinsics::host_typed_from(
            closure, this, source, map_fn, this_arg,
        );
    }
    let _ = closure;
    // §%TypedArray%.from step 1-2: `C` is the `this` value; if `IsConstructor(C)`
    // is false, throw a TypeError — BEFORE the source is read. Invoked as a plain
    // function (`var from = TA.from; from([])`) the sloppy `this` is `globalThis`
    // (not a constructor), so this must fire even though a source is supplied
    // (test262 `from/invoked-as-func`). A concrete TA `this` (kind known) is a
    // constructor by definition.
    let kind_opt = typed_array_constructor_this_kind(this);
    if kind_opt.is_none() {
        require_typed_array_from_of_constructor(this);
    }
    // Spec order: validate the map callback BEFORE the source is read.
    let mapped = map_fn.to_bits() != crate::value::TAG_UNDEFINED;
    let map_closure = if mapped {
        crate::array::js_validate_array_callback(map_fn) as *const crate::closure::ClosureHeader
    } else {
        std::ptr::null()
    };
    // The source's iterator, the constructor, every callback and every element
    // coercion can collect, and this frame holds the only reference to these
    // values. All but the typed-array cell can move, so they are re-read
    // through their handles.
    let scope = crate::gc::RuntimeHandleScope::new();
    let ctor_h = scope.root_nanbox_f64(this.as_f64());
    let this_arg_h = scope.root_nanbox_f64(this_arg);
    let map_closure_h = scope.root_raw_const_ptr(map_closure);
    // An iterable is exhausted here; an array-like gives only its
    // `ToLength(length)`, and each element is read when its turn comes. A
    // throwing user iterator/getter propagates (test262 from/arylk-*-error).
    let source_h = scope.root_nanbox_f64(source);
    use crate::typedarray_hook_slots::{TypedArraySource, typed_array_from_source};
    let (len, listed) = match unsafe { typed_array_from_source(source) } {
        TypedArraySource::Values(raw) => (raw.len(), Some(scope.root_nanbox_f64_slice(&raw))),
        TypedArraySource::ArrayLike(len) => (len as usize, None),
    };
    // Per-element `kValue`, `mappedValue = Call(mapfn, T, «kValue, k»)` then
    // `Set(target, k, mappedValue)` — the map call and the (observable,
    // possibly throwing) element coercion INTERLEAVE per spec, so an abrupt
    // coercion at element k means the map callback never ran for k+1
    // (test262 from/set-value-abrupt-completion).
    let map_at = |k: usize| -> f64 {
        let v = match &listed {
            Some(values) => values[k].get_nanbox_f64(),
            None => crate::object::js_object_get_index_polymorphic(
                source_h.get_nanbox_u64() as i64,
                k as f64,
            ),
        };
        if !mapped {
            return v;
        }
        map_closure_h.with_const_ptr(|map_closure| {
            crate::closure::js_closure_call2(
                map_closure,
                crate::closure::JsThis::from_f64(this_arg_h.get_nanbox_f64()),
                v,
                k as f64,
            )
        })
    };
    if let Some(kind) = kind_opt {
        let out = crate::typedarray_hook_slots::typed_array_alloc(kind, len as u32);
        let _kept = scope.root_raw_mut_ptr(out);
        for k in 0..len {
            let m = map_at(k);
            unsafe { crate::typedarray_props::species_result_store(out as usize, k, m) };
        }
        return crate::value::js_nanbox_pointer(out as i64);
    }
    // Custom `this` constructor: TypedArrayCreate(C, «len») then per-element
    // [[Set]] (same interleave).
    let len_arg = [f64::from_bits(
        crate::value::JSValue::number(len as f64).bits(),
    )];
    let ctor = ctor_h.get_nanbox_f64();
    let target = unsafe { super::super::js_new_function_construct(ctor, len_arg.as_ptr(), 1) };
    let addr = crate::typedarray_props::typed_array_addr_from_value(target).unwrap_or_else(|| {
        super::super::object_ops::throw_object_type_error(
            b"TypedArray.from/of constructor did not return a TypedArray",
        )
    });
    let ta_ptr = addr as *mut crate::typedarray_hook_slots::TypedArrayHeader;
    let target_len = crate::typedarray_hook_slots::js_typed_array_length(ta_ptr) as usize;
    if target_len < len {
        super::super::object_ops::throw_object_type_error(
            b"Derived TypedArray constructor created an array which was too small",
        );
    }
    let target_h = scope.root_nanbox_f64(target);
    for k in 0..len {
        let m = map_at(k);
        unsafe { crate::typedarray_props::species_result_store(addr, k, m) };
    }
    target_h.get_nanbox_f64()
}

/// `%TypedArray%.from`/`.of` run the realm's algorithm on a native-host
/// thread: there every constructor (named `Uint16Array` or not), iterator and
/// callback is the realm's, which the standalone algorithm cannot read.
#[cfg(feature = "native-host-objects")]
pub(crate) fn typed_array_from_of_uses_host(_this: crate::closure::JsThis) -> bool {
    crate::gc::host_active()
}

/// `%TypedArray%.from`/`.of` step "If IsConstructor(`this`) is false, throw a
/// TypeError". Only called when the `this` value is not a concrete typed-array
/// constructor (kind unknown); a user constructor passes, anything else throws.
fn require_typed_array_from_of_constructor(this: crate::closure::JsThis) {
    let this_ctor = this.as_f64();
    if !value_is_constructor(this_ctor) {
        super::super::object_ops::throw_object_type_error(
            b"TypedArray.from/of called with a `this` that is not a constructor",
        );
    }
}

/// `IsConstructor(value)` for the typed-array `from`/`of` `this` check: a class
/// ref, a proxy, or a non-arrow user closure that is not a flagged
/// non-constructable builtin.
fn value_is_constructor(value: f64) -> bool {
    let bits = value.to_bits();
    if crate::object::class_value::class_ref_word(bits).is_some() {
        return true; // class-ref constructor
    }
    if crate::proxy_hooks::proxy_is_proxy(value) == 1 {
        return true;
    }
    if (bits >> 48) == 0x7FFD {
        let raw = (bits & crate::value::POINTER_MASK) as usize;
        if crate::closure::is_closure_ptr(raw) {
            if crate::closure::closure_is_arrow(raw as *const crate::closure::ClosureHeader) {
                return false;
            }
            return !super::super::native_module::builtin_closure_is_non_constructable_value(value);
        }
    }
    false
}

/// Build the result of `%TypedArray%.from` / `%TypedArray%.of` from a
/// materialized values array, honoring a custom `this` constructor.
///
/// When `this` is a concrete typed-array constructor (`Int8Array`, …) the
/// fast path builds the view directly. Otherwise (`%TypedArray%.from.call(
/// userCtor, …)`) the spec's `TypedArrayCreate(C, «len»)` is realized by
/// `Construct(C, [len])` and the values are written into the result via the
/// element [[Set]] path — so a user constructor that throws propagates, and one
/// that returns an arbitrary (sufficiently long) typed array is used verbatim
/// (test262 `from/of` `custom-ctor*`).
fn typed_array_create_from_values(
    this: crate::closure::JsThis,
    kind_opt: Option<u8>,
    arr: *mut crate::array::ArrayHeader,
) -> f64 {
    if let Some(kind) = kind_opt {
        let ta = crate::typedarray_hook_slots::js_typed_array_new_from_array(kind as i32, arr);
        return crate::value::js_nanbox_pointer(ta as i64);
    }
    let ctor = this.as_f64();
    let len = crate::array::js_array_length(arr) as usize;
    let len_arg = [f64::from_bits(
        crate::value::JSValue::number(len as f64).bits(),
    )];
    // The constructor and every element store can run user code that collects,
    // and only this frame holds `arr`, so it is rooted and re-read (#17148).
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_h = scope.root_raw_mut_ptr(arr);
    let target = unsafe { super::super::js_new_function_construct(ctor, len_arg.as_ptr(), 1) };
    // `TypedArrayCreate` requires the constructed object to be a typed array
    // with at least `len` elements.
    let addr = crate::typedarray_props::typed_array_addr_from_value(target).unwrap_or_else(|| {
        super::super::object_ops::throw_object_type_error(
            b"TypedArray.from/of constructor did not return a TypedArray",
        )
    });
    let ta_ptr = addr as *mut crate::typedarray_hook_slots::TypedArrayHeader;
    let target_len = crate::typedarray_hook_slots::js_typed_array_length(ta_ptr) as usize;
    if target_len < len {
        // `TypedArrayCreate(C, «len»)` throws a *TypeError* (not RangeError)
        // when the constructed typed array is shorter than the requested length
        // (test262 `from/of` `custom-ctor-returns-smaller-instance-throws`).
        super::super::object_ops::throw_object_type_error(
            b"Derived TypedArray constructor created an array which was too small",
        );
    }
    let target_h = scope.root_nanbox_f64(target);
    for k in 0..len {
        let v = arr_h.with_mut_ptr(|arr| crate::array::js_array_get(arr, k as u32));
        crate::typedarray_hook_slots::js_typed_array_set(
            ta_ptr,
            k as i32,
            f64::from_bits(v.bits()),
        );
    }
    target_h.get_nanbox_f64()
}

pub(crate) extern "C" fn typed_array_of_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if typed_array_from_of_uses_host(this) {
        return super::host_binary_intrinsics::host_typed_of(closure, this, rest);
    }
    let _ = closure;
    let kind_opt = typed_array_constructor_this_kind(this);
    if kind_opt.is_none() {
        require_typed_array_from_of_constructor(this);
    }
    let vals = global_this_rest_array_values(rest);
    let len = vals.len() as u32;
    let arr = crate::array::js_array_alloc(len);
    unsafe {
        (*arr).length = len;
        for (i, &v) in vals.iter().enumerate() {
            crate::array::js_array_set_f64(arr, i as u32, v);
        }
    }
    typed_array_create_from_values(this, kind_opt, arr)
}

/// The body info and spec `.length` of the `Promise.<name>` static function
/// (the same table as [`promise_static_function_spec`]).
pub(crate) fn promise_static_function_info(
    name: &str,
) -> Option<(*const crate::closure::JsFunctionInfo, u32)> {
    use crate::fn_info;
    Some(match name {
        "resolve" => (fn_info!(#[realm(Promise.resolve)] export crate::object::global_this::bigint_promise::promise_resolve_static, 1; with_declared(1)), 1),
        "reject" => (fn_info!(#[realm(Promise.reject)] export crate::object::global_this::bigint_promise::promise_reject_static, 1; with_declared(1)), 1),
        "all" => (fn_info!(#[realm(Promise.all)] export crate::object::global_this::bigint_promise::promise_all_static, 1; with_declared(1)), 1),
        "race" => (fn_info!(#[realm(Promise.race)] export crate::object::global_this::bigint_promise::promise_race_static, 1; with_declared(1)), 1),
        "allSettled" => (fn_info!(#[realm(Promise.allSettled)] export crate::object::global_this::bigint_promise::promise_all_settled_static, 1; with_declared(1)), 1),
        "any" => (fn_info!(#[realm(Promise.any)] export crate::object::global_this::bigint_promise::promise_any_static, 1; with_declared(1)), 1),
        "withResolvers" => (
            fn_info!(#[realm(Promise.withResolvers)] export crate::object::global_this::bigint_promise::promise_with_resolvers_static, 0; with_declared(0)),
            0,
        ),
        "try" => (fn_info!(#[realm(Promise.try)] export crate::object::global_this::bigint_promise::promise_try_static, 2; with_rest(1)), 1),
        _ => return None,
    })
}

/// Whether `Promise.<name>` is one of the eight statics. Names no thunk, so
/// that a property read does not link them.
pub(crate) fn is_promise_static_function(name: &str) -> bool {
    matches!(
        name,
        "resolve" | "reject" | "all" | "race" | "allSettled" | "any" | "withResolvers" | "try"
    )
}

pub(crate) fn promise_static_function_spec(name: &str) -> Option<(*const u8, u32, u32, bool)> {
    // All eight statics use the spec-aware `*_static` thunks, which honor the
    // `this` constructor via `NewPromiseCapability(this)` — so a `Promise`
    // subclass (`class P extends Promise{}; P.all([...])`) or a valid custom
    // constructor (`Promise.all.call(C, ...)`) is accepted, while a
    // non-constructor `this` throws a TypeError from the capability flow.
    match name {
        "resolve" => Some((promise_resolve_static as *const u8, 1, 1, false)),
        "reject" => Some((promise_reject_static as *const u8, 1, 1, false)),
        "all" => Some((promise_all_static as *const u8, 1, 1, false)),
        "race" => Some((promise_race_static as *const u8, 1, 1, false)),
        "allSettled" => Some((promise_all_settled_static as *const u8, 1, 1, false)),
        "any" => Some((promise_any_static as *const u8, 1, 1, false)),
        "withResolvers" => Some((promise_with_resolvers_static as *const u8, 0, 0, false)),
        "try" => Some((promise_try_static as *const u8, 1, 1, true)),
        _ => None,
    }
}
