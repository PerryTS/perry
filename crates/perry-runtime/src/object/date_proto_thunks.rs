//! `Date.prototype` getter thunks with a `this` brand check.
//!
//! The instance fast path (`d.getFullYear()`) is lowered directly by codegen:
//! it reads the `DateCell` timestamp and calls the `js_date_get_*` helpers, so
//! it never touches these thunks. But `Date.prototype.getFullYear` is also a
//! plain value — `Date.prototype.getFullYear.call(x)`, `Reflect.apply`, method
//! extraction — and on that reflective path `getDate.call(nonDate)` must throw.
//!
//! Per spec each `Date.prototype` getter performs `thisTimeValue(this)`, which
//! throws a `TypeError` when `this` is not an Object with a `[[DateValue]]`
//! slot. These thunks take the receiver as their `this` argument (set by the
//! `.call`/`.apply` dispatch), brand-check it via `is_date_value`, throw on
//! mismatch, and otherwise dispatch to the SAME `js_date_get_*` helper the
//! instance path uses — so reflective Date getter calls work.
//!
//! Installed onto `Date.prototype` by
//! `global_this::populate_builtin_prototype_methods`.

use super::*;

/// Resolve the `this` receiver to a Date time value, or throw a
/// `TypeError` (`thisTimeValue` brand check) when it is not a Date.
fn require_date_timestamp(this: crate::closure::JsThis) -> f64 {
    let this = this.as_f64();
    if crate::date::is_date_value(this) {
        crate::date::date_cell_timestamp(this)
    } else {
        super::object_ops::throw_object_type_error(b"this is not a Date object.")
    }
}

macro_rules! date_getter_thunk {
    ($name:ident, $rt:path) => {
        extern "C" fn $name(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
        ) -> f64 {
            $rt(require_date_timestamp(this))
        }
    };
}

date_getter_thunk!(date_get_time, crate::date_hook_slots::js_date_get_time);
date_getter_thunk!(
    date_get_full_year,
    crate::date_hook_slots::js_date_get_full_year
);
date_getter_thunk!(date_get_month, crate::date_hook_slots::js_date_get_month);
date_getter_thunk!(date_get_date, crate::date_hook_slots::js_date_get_date);
date_getter_thunk!(date_get_hours, crate::date_hook_slots::js_date_get_hours);
date_getter_thunk!(
    date_get_minutes,
    crate::date_hook_slots::js_date_get_minutes
);
date_getter_thunk!(
    date_get_seconds,
    crate::date_hook_slots::js_date_get_seconds
);
date_getter_thunk!(
    date_get_milliseconds,
    crate::date_hook_slots::js_date_get_milliseconds
);
date_getter_thunk!(date_get_day, crate::date_hook_slots::js_date_get_day);
date_getter_thunk!(
    date_get_utc_full_year,
    crate::date_hook_slots::js_date_get_utc_full_year
);
date_getter_thunk!(
    date_get_utc_month,
    crate::date_hook_slots::js_date_get_utc_month
);
date_getter_thunk!(
    date_get_utc_date,
    crate::date_hook_slots::js_date_get_utc_date
);
date_getter_thunk!(
    date_get_utc_hours,
    crate::date_hook_slots::js_date_get_utc_hours
);
date_getter_thunk!(
    date_get_utc_minutes,
    crate::date_hook_slots::js_date_get_utc_minutes
);
date_getter_thunk!(
    date_get_utc_seconds,
    crate::date_hook_slots::js_date_get_utc_seconds
);
date_getter_thunk!(
    date_get_utc_milliseconds,
    crate::date_hook_slots::js_date_get_utc_milliseconds
);
date_getter_thunk!(
    date_get_utc_day,
    crate::date_hook_slots::js_date_get_utc_day
);
date_getter_thunk!(
    date_get_timezone_offset,
    crate::date_hook_slots::js_date_get_timezone_offset
);

/// `Date.prototype.toISOString` reflective thunk. The instance fast path
/// (`d.toISOString()`) is lowered by codegen straight to
/// `js_date_to_iso_string_or_throw`, but the value form
/// (`Date.prototype.toISOString.call(x)`) reaches here: brand-check `this`
/// (TypeError on a non-Date receiver), then format-or-throw (RangeError when
/// the time value is `NaN`).
extern "C" fn date_to_iso_string(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this = f64::from_bits(this.bits());
    if !crate::date::is_date_value(this) {
        super::object_ops::throw_object_type_error(b"this is not a Date object.");
    }
    let s = crate::date_hook_slots::js_date_to_iso_string_or_throw(this);
    crate::value::js_nanbox_string(s as i64)
}

/// `Date.prototype.toUTCString` (and its legacy `toGMTString` alias)
/// reflective thunk: brand-check `this` (TypeError on a non-Date receiver),
/// then format as "Sun, 23 Mar 2014 00:00:00 GMT" (or "Invalid Date").
extern "C" fn date_to_utc_string(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this = f64::from_bits(this.bits());
    if !crate::date::is_date_value(this) {
        super::object_ops::throw_object_type_error(b"this is not a Date object.");
    }
    let s = crate::date_hook_slots::js_date_to_utc_string(this);
    crate::value::js_nanbox_string(s as i64)
}

/// `Date.prototype.toDateString` (ECMA-262 21.4.4.35).
extern "C" fn date_to_date_string(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let s = crate::date_hook_slots::js_date_to_date_string(require_date_timestamp(this));
    crate::value::js_nanbox_string(s as i64)
}

/// `Date.prototype.toTimeString` (ECMA-262 21.4.4.42).
extern "C" fn date_to_time_string(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let s = crate::date_hook_slots::js_date_to_time_string(require_date_timestamp(this));
    crate::value::js_nanbox_string(s as i64)
}

#[cfg(feature = "temporal")]
extern "C" fn date_to_temporal_instant(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let timestamp = require_date_timestamp(this);
    crate::temporal_hook_slots::from_epoch_milliseconds(&[timestamp])
}

#[cfg(not(feature = "temporal"))]
extern "C" fn date_to_temporal_instant(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `Date.prototype.toJSON` reflective thunk. Unlike the getters this is a
/// *generic* method — it is not brand-checked to Date. Per ECMA-262
/// (`thisTimeValue` is NOT used): `ToObject(this)`, then `ToPrimitive(this,
/// number)`; if that primitive is a Number and not finite, return `null`;
/// otherwise return `Invoke(this, "toISOString")`. So it works for a real Date
/// (Invalid → `null`), a plain object carrying its own `toISOString`, and a
/// `Number(-Infinity)` wrapper (→ `null`).
extern "C" fn date_to_json(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let this = f64::from_bits(this.bits());
    date_to_json_value(this)
}

/// Apply the `Date.prototype.toJSON` algorithm to an explicit receiver.
///
/// The closure thunk above takes its receiver as the `this` argument for normal JavaScript
/// calls. JSON.stringify already has the Date value in hand, so it calls this
/// shared implementation directly instead of bypassing the observable
/// `Invoke(O, "toISOString")` step with `date::js_date_to_json`.
pub(crate) fn date_to_json_value(this: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return super::global_this::host_language_intrinsics::date_json(this);
    }
    let jsv = crate::value::JSValue::from_bits(this.to_bits());
    // ToObject(this): null / undefined throw a TypeError.
    if jsv.is_undefined() || jsv.is_null() {
        super::object_ops::throw_object_type_error(b"Cannot convert undefined or null to object");
    }
    // ToPrimitive(this, hint Number).
    let tv = if crate::date::is_date_value(this) {
        crate::date::date_cell_timestamp(this)
    } else {
        match unsafe { crate::value::to_primitive_number(this) } {
            crate::value::OrdinaryToPrimitiveOutcome::Primitive(p) => p,
            // A plain object's default `"[object Object]"` is a String, never a
            // Number, so step 3 (non-finite Number → null) never fires; fall
            // through to the `toISOString` invocation.
            crate::value::OrdinaryToPrimitiveOutcome::DefaultString => {
                f64::from_bits(crate::value::TAG_UNDEFINED)
            }
            crate::value::OrdinaryToPrimitiveOutcome::TypeError => {
                super::object_ops::throw_object_type_error(
                    b"Cannot convert object to primitive value",
                )
            }
        }
    };
    // Step 3: if the primitive is a Number and is not finite, return null.
    let tv_jsv = crate::value::JSValue::from_bits(tv.to_bits());
    let as_num = if tv_jsv.is_number() { Some(tv) } else { None };
    if let Some(n) = as_num {
        if !n.is_finite() {
            return f64::from_bits(crate::value::TAG_NULL);
        }
    }
    // Step 4: a full `Invoke(O, "toISOString")` where `O = ToObject(this)`.
    // This lookup must run for Date instances too: an own `toISOString`
    // property shadows Date.prototype, and JSON.stringify observes that
    // override through `toJSON`. The DateCell field getter resolves expandos
    // first and then the prototype thunk, so the ordinary reflective lookup
    // covers both the overridden and builtin cases.
    //
    // `ToObject` boxes primitives (so
    // `Date.prototype.toJSON.call(10)` reaches `Number.prototype.toISOString`),
    // the property read fires accessor getters and walks the prototype chain
    // (`{ get toISOString() {…} }`), and a non-callable result throws
    // `TypeError` from `Call`. `js_native_call_method` does none of these — it
    // only dispatches builtin/native methods — so it is not used here.
    // `toISOString` lookup allocates its key and can invoke an accessor. Keep
    // the receiver live across both operations and re-read it afterwards: a
    // copying collection may relocate a DateCell before the builtin thunk
    // performs its brand check.
    let invoke_scope = crate::gc::RuntimeHandleScope::new();
    let receiver = invoke_scope.root_nanbox_f64(crate::object::js_object_coerce(this));
    let key = invoke_scope.root_nanbox_f64({
        let k = crate::string::js_string_from_bytes(b"toISOString".as_ptr(), 11);
        f64::from_bits(crate::value::js_nanbox_string(k as i64).to_bits())
    });
    let func = invoke_scope.root_nanbox_f64(crate::proxy::js_reflect_get(
        receiver.get_nanbox_f64(),
        key.get_nanbox_f64(),
        receiver.get_nanbox_f64(),
    ));
    let func_value = func.get_nanbox_f64();
    let closure =
        crate::value::js_nanbox_get_pointer(func_value) as *const crate::closure::ClosureHeader;
    if crate::collection_iter::is_callable(func_value)
        && !crate::closure::get_valid_func_ptr(closure).is_null()
    {
        // `Call(func, O, «»)` — toJSON's `key` argument is intentionally not
        // forwarded (Invoke passes an empty argument list).
        let closure = crate::value::js_nanbox_get_pointer(func.get_nanbox_f64())
            as *const crate::closure::ClosureHeader;
        return crate::closure::js_closure_call0(
            closure,
            crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
        );
    }
    super::object_ops::throw_object_type_error(b"toISOString is not a function")
}

#[cfg(test)]
pub(crate) fn test_date_to_json_with_this(this: f64) -> f64 {
    date_to_json(std::ptr::null(), crate::closure::JsThis::from_f64(this))
}

/// True iff `value` is an ECMAScript Object (`Type(O) is Object`). Objects are
/// the pointer-tagged heap values EXCEPT registered `Symbol`s (which share the
/// pointer band) and `BigInt`s (distinct tag). All the primitive tags
/// (undefined/null/bool/number/int32/string/bigint/symbol) are NOT Objects.
fn value_is_object(value: f64) -> bool {
    crate::builtins::arithmetic::js_value_is_object(value)
}

/// `Date.prototype [ @@toPrimitive ] ( hint )` (ECMA-262 §21.4.4.45).
///
/// Unlike the other `Date.prototype` methods this is NOT brand-checked to a
/// Date and does NOT read the time value — it is a *generic* `OrdinaryToPrimitive`
/// dispatcher installed on `Date.prototype` and invoked with `this` = whatever
/// the caller supplies (`.call(obj, hint)`). Steps:
///   1. Let O be the `this` value. If `Type(O)` is not Object, throw a TypeError.
///   2. If `hint` is "string" or "default" → `tryFirst = string`.
///   3. Else if `hint` is "number" → `tryFirst = number`.
///   4. Else throw a TypeError.
///   5. Return `OrdinaryToPrimitive(O, tryFirst)`.
///
/// The `hint` comparison is against the primitive String value only: a
/// `new String("number")` wrapper or any non-string is an invalid hint
/// (TypeError), matching test262 `hint-invalid.js`.
extern "C" fn date_to_primitive(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    hint: f64,
) -> f64 {
    let this = f64::from_bits(this.bits());
    // Step 1: brand-check `Type(O) is Object` (throws for undefined/null/86/''/true).
    if !value_is_object(this) {
        super::object_ops::throw_object_type_error(
            b"Date.prototype[Symbol.toPrimitive] called on non-object",
        );
    }
    // Steps 2-4: resolve `tryFirst` from the primitive-string hint.
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let try_string_first = match crate::string::str_bytes_from_jsvalue(hint, &mut scratch) {
        Some((ptr, len)) => {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            match bytes {
                b"string" | b"default" => true,
                b"number" => false,
                _ => super::object_ops::throw_object_type_error(
                    b"Date.prototype[Symbol.toPrimitive] called with invalid hint",
                ),
            }
        }
        // Not a primitive string (undefined, a `new String(...)` wrapper, …).
        None => super::object_ops::throw_object_type_error(
            b"Date.prototype[Symbol.toPrimitive] called with invalid hint",
        ),
    };
    // Step 5: OrdinaryToPrimitive(O, tryFirst).
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return unsafe {
            super::global_this::host_language_intrinsics::ordinary_to_primitive(
                this,
                try_string_first,
            )
        };
    }
    unsafe { crate::value::ordinary_to_primitive_for_toprimitive(this, try_string_first) }
}

/// #10510: the code address of the closure `method` holds, if it is a valid
/// closure. Compared by function pointer (like
/// `is_array_prototype_method_value`): every reification of a builtin shares
/// one code address, and a `.bind`/wrapper gets a different one.
fn closure_func_ptr(method: f64) -> *const u8 {
    let jsv = crate::value::JSValue::from_bits(method.to_bits());
    if !jsv.is_pointer() {
        return std::ptr::null();
    }
    let ptr = jsv.as_pointer::<crate::closure::ClosureHeader>();
    if ptr.is_null() {
        return std::ptr::null();
    }
    crate::closure::get_valid_func_ptr(ptr)
}

/// #10510: can `ToPrimitive(receiver, hint)` skip calling `method` and run
/// `OrdinaryToPrimitive` directly? True iff `method` IS the builtin
/// `Date.prototype[Symbol.toPrimitive]` (whatever object it was found on) and
/// the call would pass its step-1 `Type(O) is Object` check — then its body is
/// exactly `OrdinaryToPrimitive(O, tryFirst)` for the three hints the runtime
/// itself passes. Skips a hint-string allocation and a native closure call on
/// every `+date` / `date - other` / `date < other`.
pub(crate) fn is_builtin_date_to_primitive_call(method: f64, receiver: f64) -> bool {
    closure_func_ptr(method) == date_to_primitive as *const u8 && value_is_object(receiver)
}

/// #10510: is `method` the builtin `Date.prototype.valueOf` (equivalently
/// `getTime`) and `receiver` a Date? Then `Call(method, receiver)` is exactly
/// the receiver's time value — no brand-check throw is possible.
pub(crate) fn builtin_date_value_of_result(method: f64, receiver: f64) -> Option<f64> {
    if closure_func_ptr(method) == date_get_time as *const u8
        && crate::date::is_date_value(receiver)
    {
        Some(crate::date::date_cell_timestamp(receiver))
    } else {
        None
    }
}

/// Install `Date.prototype[Symbol.toPrimitive]` — a non-enumerable own method
/// keyed by the real well-known `Symbol.toPrimitive` (not an `@@`-string own
/// property, which would leak into `getOwnPropertyNames`). Its property
/// descriptor is `{ writable: false, enumerable: false, configurable: true }`
/// and the function's own `name` is `"[Symbol.toPrimitive]"` with `.length` 1
/// (test262 `built-ins/Date/prototype/Symbol.toPrimitive/{prop-desc,name,
/// length}.js`). Called from `populate_builtin_prototype_methods`'s `"Date"`
/// arm.
pub(crate) fn install_date_proto_to_primitive(proto_obj: *mut ObjectHeader) {
    if proto_obj.is_null() {
        return;
    }
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm("Date.prototype[\"@@toPrimitive\"]")] export crate::object::date_proto_thunks::date_to_primitive, 1; with_declared(1)),
        0,
    );
    if closure.is_null() {
        return;
    }
    super::native_module::set_bound_native_closure_name(closure, "[Symbol.toPrimitive]");
    super::native_module::set_builtin_closure_length(closure as usize, 1);
    super::native_module::set_builtin_closure_non_constructable(closure as usize);
    // The function's own `name`/`length` are `{ writable:false, enumerable:false,
    // configurable:true }` per ES §17.
    let name_len_attrs = super::PropertyAttrs::new(false, false, true);
    super::set_builtin_property_attrs(closure as usize, "name".to_string(), name_len_attrs);
    super::set_builtin_property_attrs(closure as usize, "length".to_string(), name_len_attrs);
    let sym = crate::symbol::well_known_symbol("toPrimitive");
    if sym.is_null() {
        return;
    }
    let proto_value = crate::value::js_nanbox_pointer(proto_obj as i64);
    let sym_value = f64::from_bits(crate::value::JSValue::pointer(sym as *const u8).bits());
    let fn_value = crate::value::js_nanbox_pointer(closure as i64);
    unsafe {
        crate::symbol::js_object_set_symbol_property(proto_value, sym_value, fn_value);
    }
    // The property is `{ writable:false, enumerable:false, configurable:true }`
    // (test262 `prop-desc.js`). Symbol props default to
    // `{ writable:true, enumerable:true, configurable:true }`, so record the
    // spec attrs explicitly.
    let sym_key = unsafe { crate::symbol::sym_key_from_f64(sym_value) };
    let proto_key = proto_obj as usize;
    crate::symbol::set_symbol_property_attrs(
        proto_key,
        sym_key,
        super::PropertyAttrs::new(false, false, true),
    );
}

// --- Date constructor static methods (Date.now / Date.parse / Date.UTC) ---
//
// The functional call forms are codegen intrinsics (`Expr::DateNow` /
// `DateParse` / `DateUtc`), recognized at HIR lowering before any property
// lookup, so these closures never intercept `Date.now()` etc. They exist only
// so the statics are real own properties of the `Date` constructor — readable
// as values (`const f = Date.UTC; f(...)`) and observable through reflection
// (`Date.UTC.name === "UTC"`, `Date.UTC.length === 7`,
// `getOwnPropertyDescriptor(Date, "UTC")`).

/// `Date.now()` — current time in milliseconds.
extern "C" fn date_now_static(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::clock::wall_millis()
}

/// `Date.parse(string)` — ToString the argument, then parse to a ms timestamp.
extern "C" fn date_parse_static(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    arg: f64,
) -> f64 {
    let s = crate::value::js_jsvalue_to_string(arg);
    crate::date_hook_slots::js_date_parse(s as *const crate::string::StringHeader)
}

/// `Date.UTC(year, month?, day?, …)` — variadic; forwards to `js_date_utc`.
extern "C" fn date_utc_static(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    let vals = super::global_this::global_this_rest_array_values(rest);
    crate::date_hook_slots::js_date_utc(vals.as_ptr(), vals.len() as i32)
}

/// Install `now` / `parse` / `UTC` as own data properties on the `Date`
/// constructor closure. Called from `install_builtin_constructor_statics`.
pub(crate) fn install_date_constructor_statics(s: &mut super::global_this::ConstructorStatics) {
    // (name, fn-ptr, spec `.length`, has_rest)
    s.method(
        "now",
        crate::fn_info!(#[realm(Date.now)] export crate::object::date_proto_thunks::date_now_static, 0; with_declared(0)),
        0,
    );
    s.method(
        "parse",
        crate::fn_info!(#[realm(Date.parse)] export crate::object::date_proto_thunks::date_parse_static, 1; with_declared(1)),
        1,
    );
    // `date_utc_static` collects *all* arguments into its `rest` param, so the
    // call-arity (fixed params before the rest) must be 0 — otherwise the rest
    // registration reserves 7 fixed slots and `Date.UTC(2020, 0)` (fewer than 7
    // args) puts nothing in the rest array → js_date_utc([]) → NaN. The spec
    // `.length` stays 7. (#4596)
    s.method("UTC", crate::fn_info!(#[realm(Date.UTC, spec = {length = 7}, emit = metadata(realm_date_utc_metadata))] export crate::object::date_proto_thunks::date_utc_static, 1; with_rest(0)), realm_date_utc_metadata!(length));
}

/// Legacy `Date.prototype.getYear` — `getFullYear() - 1900` (NaN-preserving).
extern "C" fn date_get_year(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let fy = crate::date_hook_slots::js_date_get_full_year(require_date_timestamp(this));
    if fy.is_nan() {
        fy
    } else {
        fy - 1900.0
    }
}

/// Install the brand-checked `Date.prototype` getter thunks. Called from
/// `global_this::populate_builtin_prototype_methods`'s `"Date"` arm.
pub(crate) fn install_date_proto_getters(proto_obj: *mut ObjectHeader) {
    if proto_obj.is_null() {
        return;
    }
    let methods: &[(&str, *const crate::closure::JsFunctionInfo)] = &[
        (
            "getTime",
            crate::fn_info!(#[realm(realm_decl! { Date.prototype.getTime; Date.prototype.valueOf; })] export crate::object::date_proto_thunks::date_get_time, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "valueOf",
            crate::fn_info!(date_get_time, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getFullYear",
            crate::fn_info!(#[realm(Date.prototype.getFullYear)] export crate::object::date_proto_thunks::date_get_full_year, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getMonth",
            crate::fn_info!(#[realm(Date.prototype.getMonth)] export crate::object::date_proto_thunks::date_get_month, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getDate",
            crate::fn_info!(#[realm(Date.prototype.getDate)] export crate::object::date_proto_thunks::date_get_date, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getHours",
            crate::fn_info!(#[realm(Date.prototype.getHours)] export crate::object::date_proto_thunks::date_get_hours, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getMinutes",
            crate::fn_info!(#[realm(Date.prototype.getMinutes)] export crate::object::date_proto_thunks::date_get_minutes, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getSeconds",
            crate::fn_info!(#[realm(Date.prototype.getSeconds)] export crate::object::date_proto_thunks::date_get_seconds, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getMilliseconds",
            crate::fn_info!(#[realm(Date.prototype.getMilliseconds)] export crate::object::date_proto_thunks::date_get_milliseconds, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getDay",
            crate::fn_info!(#[realm(Date.prototype.getDay)] export crate::object::date_proto_thunks::date_get_day, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getUTCFullYear",
            crate::fn_info!(#[realm(Date.prototype.getUTCFullYear)] export crate::object::date_proto_thunks::date_get_utc_full_year, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getUTCMonth",
            crate::fn_info!(#[realm(Date.prototype.getUTCMonth)] export crate::object::date_proto_thunks::date_get_utc_month, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getUTCDate",
            crate::fn_info!(#[realm(Date.prototype.getUTCDate)] export crate::object::date_proto_thunks::date_get_utc_date, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getUTCHours",
            crate::fn_info!(#[realm(Date.prototype.getUTCHours)] export crate::object::date_proto_thunks::date_get_utc_hours, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getUTCMinutes",
            crate::fn_info!(#[realm(Date.prototype.getUTCMinutes)] export crate::object::date_proto_thunks::date_get_utc_minutes, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getUTCSeconds",
            crate::fn_info!(#[realm(Date.prototype.getUTCSeconds)] export crate::object::date_proto_thunks::date_get_utc_seconds, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getUTCMilliseconds",
            crate::fn_info!(#[realm(Date.prototype.getUTCMilliseconds)] export crate::object::date_proto_thunks::date_get_utc_milliseconds, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getUTCDay",
            crate::fn_info!(#[realm(Date.prototype.getUTCDay)] export crate::object::date_proto_thunks::date_get_utc_day, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getTimezoneOffset",
            crate::fn_info!(#[realm(Date.prototype.getTimezoneOffset)] export crate::object::date_proto_thunks::date_get_timezone_offset, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
        (
            "getYear",
            crate::fn_info!(#[realm(Date.prototype.getYear)] export crate::object::date_proto_thunks::date_get_year, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        ),
    ];
    for (name, info) in methods.iter().copied() {
        super::global_this::install_proto_method(proto_obj, name, info, 0);
    }
    // String-returning / generic methods that also need real reflective thunks
    // (overwriting their no-op entries). `toJSON` is generic (`.length === 1`),
    // `toISOString` brand-checks `this` (`.length === 0`).
    super::global_this::install_proto_method(
        proto_obj,
        "toISOString",
        crate::fn_info!(#[realm(Date.prototype.toISOString)] export crate::object::date_proto_thunks::date_to_iso_string, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    );
    super::global_this::install_proto_method(
        proto_obj,
        "toJSON",
        crate::fn_info!(#[realm(Date.prototype.toJSON)] export crate::object::date_proto_thunks::date_to_json, 0; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );
    super::global_this::install_proto_method(
        proto_obj,
        "toTemporalInstant",
        crate::fn_info!(#[realm(Date.prototype.toTemporalInstant)] export crate::object::date_proto_thunks::date_to_temporal_instant, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    );
    let utc = super::global_this::install_proto_method(
        proto_obj,
        "toUTCString",
        crate::fn_info!(#[realm(Date.prototype.toUTCString, alias = Date.prototype.toGMTString)] export crate::object::date_proto_thunks::date_to_utc_string, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    );
    // Annex B: `Date.prototype.toGMTString` is the SAME function object as
    // `toUTCString` (`toGMTString === toUTCString`, `.name === "toUTCString"`),
    // not an independent thunk (test262 `annexB/built-ins/Date/.../toGMTString/
    // value`, #5346).
    super::global_this::install_proto_method_alias(proto_obj, "toGMTString", utc);
    super::global_this::install_proto_method(
        proto_obj,
        "toDateString",
        crate::fn_info!(#[realm(Date.prototype.toDateString)] export crate::object::date_proto_thunks::date_to_date_string, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    );
    super::global_this::install_proto_method(
        proto_obj,
        "toTimeString",
        crate::fn_info!(#[realm(Date.prototype.toTimeString)] export crate::object::date_proto_thunks::date_to_time_string, 0; with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    );
}

// --- Setters ---------------------------------------------------------------
//
// Like the getters, the instance fast path (`d.setHours(...)`) is lowered by
// codegen straight to `js_date_apply_setter`. But `Date.prototype.setHours` is
// also a plain value (`.call`/`.apply`, method extraction, the legacy
// `setYear`/`setUTC*` family with no codegen fast path), and on that reflective
// path the methods were generic no-ops: `setDate.call(realDate, 1)` no-op'd and
// `setDate.call(nonDate, 1)` silently produced garbage instead of throwing.
//
// Each setter performs `thisTimeValue(this)` (TypeError if `this` is not a
// Date) and is variadic, so these thunks take the `this` receiver,
// brand-check it, collect the `rest` arguments, and dispatch to the same
// `js_date_apply_setter` the instance path uses. `js_date_apply_setter` reads
// `[[DateValue]]` BEFORE coercing the arguments, so the read-before-ToNumber
// ordering holds on the reflective path too.

/// Resolve the `this` receiver to a Date value, or throw a `TypeError`
/// (`thisTimeValue` brand check) when it is not a Date. Returns the NaN-boxed
/// `DateCell` value (the setter dispatch needs the receiver itself, not just
/// its timestamp, so it can mutate the cell in place).
fn require_date_this(this: crate::closure::JsThis) -> f64 {
    let this = this.as_f64();
    if crate::date::is_date_value(this) {
        this
    } else {
        super::object_ops::throw_object_type_error(b"this is not a Date object.")
    }
}

/// `field`/`is_utc` selectors mirror `crate::date_hook_slots::js_date_apply_setter`:
/// 0=FullYear 1=Month 2=Date 3=Hours 4=Minutes 5=Seconds 6=Milliseconds
/// 7=Time, plus 8=setYear (annexB; local-only). `is_utc != 0` picks the UTC
/// rebuild.
macro_rules! date_setter_thunk {
    ($name:ident, $is_utc:expr_2021, $field:expr_2021) => {
        extern "C" fn $name(
            _closure: *const crate::closure::ClosureHeader,
            this: crate::closure::JsThis,
            rest: f64,
        ) -> f64 {
            let this = require_date_this(this);
            #[cfg(feature = "native-host-objects")]
            if crate::gc::host_active() {
                let scope = crate::gc::RuntimeHandleScope::new();
                let this = scope.root_nanbox_f64(this);
                let rest = scope.root_nanbox_f64(rest);
                let arguments =
                    super::global_this::global_this_rest_array_values(rest.get_nanbox_f64());
                let arguments: Vec<_> = arguments
                    .iter()
                    .map(|&value| scope.root_nanbox_f64(value))
                    .collect();
                let arguments =
                    crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arguments);
                return crate::date::js_date_apply_setter(
                    this.get_nanbox_f64(),
                    $is_utc,
                    $field,
                    arguments.as_ptr(),
                    arguments.len() as i32,
                );
            }
            let args = super::global_this::global_this_rest_array_values(rest);
            crate::date_hook_slots::js_date_apply_setter(
                this,
                $is_utc,
                $field,
                args.as_ptr(),
                args.len() as i32,
            )
        }
    };
}

date_setter_thunk!(date_set_time, 0, 7);
date_setter_thunk!(date_set_full_year, 0, 0);
date_setter_thunk!(date_set_month, 0, 1);
date_setter_thunk!(date_set_date, 0, 2);
date_setter_thunk!(date_set_hours, 0, 3);
date_setter_thunk!(date_set_minutes, 0, 4);
date_setter_thunk!(date_set_seconds, 0, 5);
date_setter_thunk!(date_set_milliseconds, 0, 6);
date_setter_thunk!(date_set_year, 0, 8);
date_setter_thunk!(date_set_utc_full_year, 1, 0);
date_setter_thunk!(date_set_utc_month, 1, 1);
date_setter_thunk!(date_set_utc_date, 1, 2);
date_setter_thunk!(date_set_utc_hours, 1, 3);
date_setter_thunk!(date_set_utc_minutes, 1, 4);
date_setter_thunk!(date_set_utc_seconds, 1, 5);
date_setter_thunk!(date_set_utc_milliseconds, 1, 6);

/// `Date.prototype.toLocaleString(locales?, options?)` thunk.
///
/// The HIR instance fast path only fires for zero-arg calls (falling through to
/// `Expr::DateToLocaleString` → `js_date_to_locale_string`).  Non-zero-arg
/// calls come through the generic method-call path and land here.  Brand-check
/// `this`, then delegate to `temporal_locale_string` with `PlainDateTime`
/// defaults ({year, month, day, hour, minute, second}) and no type-specific
/// restrictions — `Date` accepts `timeZone`, `timeStyle`, `dateStyle`, etc.
/// Shared body for `Date.prototype.toLocale{,Date,Time}String` when called with
/// locale/options. `ctx` selects the ECMA-402 "required/defaults" class — the
/// whole point of the three-method split: `toLocaleDateString` defaults to the
/// date fields, `toLocaleTimeString` to the time fields, `toLocaleString` to
/// both. A `Date` is a specific INSTANT, so we shift its epoch into the resolved
/// zone's wall clock (the `timeZone` option, else the host zone) before
/// formatting it as the now-zone-agnostic date-time.
/// Locale-aware `Date.prototype.toLocale*String`. Behind `intl-namespace`
/// (which the compiler enables on any `toLocale*` token, among others): with
/// the feature off no program in this binary can call these thunks, so the
/// fallback simply defers to the non-locale formatter instead of statically
/// pinning the Intl formatting web from the always-installed Date prototype.
///
/// The always-installed Date prototype reaches the Intl formatter only through
/// the slot the `intl-namespace` install fills (see `crate::feature_hooks`);
/// without it this defers to the non-locale formatter, exactly as a build
/// without the feature does.
fn date_to_locale_opts_impl(
    this: crate::closure::JsThis,
    rest: f64,
    ctx: crate::intl::TemporalLocaleCtx,
) -> f64 {
    if let Some(format) = DATE_TO_LOCALE_OPTS.get() {
        return format(this, rest, ctx);
    }
    let this = require_date_this(this);
    let s = crate::date_hook_slots::js_date_to_locale_string(this);
    crate::value::js_nanbox_string(s as i64)
}

static DATE_TO_LOCALE_OPTS: crate::feature_hooks::Hook<
    fn(crate::closure::JsThis, f64, crate::intl::TemporalLocaleCtx) -> f64,
> = crate::feature_hooks::Hook::empty();

/// The `intl-namespace` install's Date-prototype half.
#[cfg(feature = "intl-namespace")]
pub(crate) fn install_date_to_locale_opts() {
    DATE_TO_LOCALE_OPTS.set(date_to_locale_opts_intl);
}

#[cfg(feature = "intl-namespace")]
fn date_to_locale_opts_intl(
    this: crate::closure::JsThis,
    rest: f64,
    ctx: crate::intl::TemporalLocaleCtx,
) -> f64 {
    let this = require_date_this(this);
    let epoch_ms = crate::date::date_cell_timestamp(this);
    if epoch_ms.is_nan() {
        // Invalid Date → "Invalid Date" for all three methods.
        let s = crate::date_hook_slots::js_date_to_locale_string(this);
        return crate::value::js_nanbox_string(s as i64);
    }
    let args = super::global_this::global_this_rest_array_values(rest);
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let locale = args.get(0).copied().unwrap_or(undef);
    let opts = args.get(1).copied().unwrap_or(undef);
    let tz = crate::intl::resolved_date_time_zone(opts);
    let secs = (epoch_ms as i64).div_euclid(1000);
    let frac_ms = epoch_ms - (secs as f64) * 1000.0;
    let shifted_ms = (secs + crate::date::zone_offset_seconds(&tz, secs)) as f64 * 1000.0 + frac_ms;
    crate::intl::temporal_locale_string_at(shifted_ms, locale, opts, ctx, Some((epoch_ms, &tz)))
}

extern "C" fn date_to_locale_string_opts(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    date_to_locale_opts_impl(this, rest, crate::intl::TemporalLocaleCtx::PlainDateTime)
}

extern "C" fn date_to_locale_date_string_opts(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    date_to_locale_opts_impl(this, rest, crate::intl::TemporalLocaleCtx::PlainDate)
}

extern "C" fn date_to_locale_time_string_opts(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    date_to_locale_opts_impl(this, rest, crate::intl::TemporalLocaleCtx::PlainTime)
}

/// Install the brand-checked `Date.prototype` setter thunks. Called from
/// `global_this::populate_builtin_prototype_methods`'s `"Date"` arm AFTER the
/// no-op block, so these overwrite the no-op setter entries. Each is installed
/// as a variadic (`rest`) method so the optional trailing components arrive in
/// the `rest` array; `spec_length` is the ECMAScript `.length`.
pub(crate) fn install_date_proto_setters(proto_obj: *mut ObjectHeader) {
    if proto_obj.is_null() {
        return;
    }
    // (name, func_ptr, spec `.length`)
    let methods: &[(&str, *const crate::closure::JsFunctionInfo, u32)] = &[
        (
            "setTime",
            crate::fn_info!(#[realm(Date.prototype.setTime, spec = {length = 1}, emit = metadata(realm_date_prototype_settime_metadata))] export crate::object::date_proto_thunks::date_set_time, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_settime_metadata!(length),
        ),
        (
            "setFullYear",
            crate::fn_info!(#[realm(Date.prototype.setFullYear, spec = {length = 3}, emit = metadata(realm_date_prototype_setfullyear_metadata))] export crate::object::date_proto_thunks::date_set_full_year, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setfullyear_metadata!(length),
        ),
        (
            "setMonth",
            crate::fn_info!(#[realm(Date.prototype.setMonth, spec = {length = 2}, emit = metadata(realm_date_prototype_setmonth_metadata))] export crate::object::date_proto_thunks::date_set_month, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setmonth_metadata!(length),
        ),
        (
            "setDate",
            crate::fn_info!(#[realm(Date.prototype.setDate, spec = {length = 1}, emit = metadata(realm_date_prototype_setdate_metadata))] export crate::object::date_proto_thunks::date_set_date, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setdate_metadata!(length),
        ),
        (
            "setHours",
            crate::fn_info!(#[realm(Date.prototype.setHours, spec = {length = 4}, emit = metadata(realm_date_prototype_sethours_metadata))] export crate::object::date_proto_thunks::date_set_hours, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_sethours_metadata!(length),
        ),
        (
            "setMinutes",
            crate::fn_info!(#[realm(Date.prototype.setMinutes, spec = {length = 3}, emit = metadata(realm_date_prototype_setminutes_metadata))] export crate::object::date_proto_thunks::date_set_minutes, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setminutes_metadata!(length),
        ),
        (
            "setSeconds",
            crate::fn_info!(#[realm(Date.prototype.setSeconds, spec = {length = 2}, emit = metadata(realm_date_prototype_setseconds_metadata))] export crate::object::date_proto_thunks::date_set_seconds, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setseconds_metadata!(length),
        ),
        (
            "setMilliseconds",
            crate::fn_info!(#[realm(Date.prototype.setMilliseconds, spec = {length = 1}, emit = metadata(realm_date_prototype_setmilliseconds_metadata))] export crate::object::date_proto_thunks::date_set_milliseconds, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setmilliseconds_metadata!(length),
        ),
        (
            "setYear",
            crate::fn_info!(#[realm(Date.prototype.setYear, spec = {length = 1}, emit = metadata(realm_date_prototype_setyear_metadata))] export crate::object::date_proto_thunks::date_set_year, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setyear_metadata!(length),
        ),
        (
            "setUTCFullYear",
            crate::fn_info!(#[realm(Date.prototype.setUTCFullYear, spec = {length = 3}, emit = metadata(realm_date_prototype_setutcfullyear_metadata))] export crate::object::date_proto_thunks::date_set_utc_full_year, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setutcfullyear_metadata!(length),
        ),
        (
            "setUTCMonth",
            crate::fn_info!(#[realm(Date.prototype.setUTCMonth, spec = {length = 2}, emit = metadata(realm_date_prototype_setutcmonth_metadata))] export crate::object::date_proto_thunks::date_set_utc_month, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setutcmonth_metadata!(length),
        ),
        (
            "setUTCDate",
            crate::fn_info!(#[realm(Date.prototype.setUTCDate, spec = {length = 1}, emit = metadata(realm_date_prototype_setutcdate_metadata))] export crate::object::date_proto_thunks::date_set_utc_date, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setutcdate_metadata!(length),
        ),
        (
            "setUTCHours",
            crate::fn_info!(#[realm(Date.prototype.setUTCHours, spec = {length = 4}, emit = metadata(realm_date_prototype_setutchours_metadata))] export crate::object::date_proto_thunks::date_set_utc_hours, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setutchours_metadata!(length),
        ),
        (
            "setUTCMinutes",
            crate::fn_info!(#[realm(Date.prototype.setUTCMinutes, spec = {length = 3}, emit = metadata(realm_date_prototype_setutcminutes_metadata))] export crate::object::date_proto_thunks::date_set_utc_minutes, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setutcminutes_metadata!(length),
        ),
        (
            "setUTCSeconds",
            crate::fn_info!(#[realm(Date.prototype.setUTCSeconds, spec = {length = 2}, emit = metadata(realm_date_prototype_setutcseconds_metadata))] export crate::object::date_proto_thunks::date_set_utc_seconds, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setutcseconds_metadata!(length),
        ),
        (
            "setUTCMilliseconds",
            crate::fn_info!(#[realm(Date.prototype.setUTCMilliseconds, spec = {length = 1}, emit = metadata(realm_date_prototype_setutcmilliseconds_metadata))] export crate::object::date_proto_thunks::date_set_utc_milliseconds, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
            realm_date_prototype_setutcmilliseconds_metadata!(length),
        ),
    ];
    for (name, info, length) in methods.iter().copied() {
        // Rest at 0: every argument arrives in the `rest` array, so one thunk
        // shape covers the 0..=4-arg setters uniformly.
        super::global_this::install_proto_method_rest_with_length(proto_obj, name, info, length);
    }
}

/// Install `Date.prototype.toLocaleString`, a
/// brand-checking thunk that forwards locale/options to the Intl formatter.
/// Called from `global_this::populate_builtin_prototype_methods`'s `"Date"` arm.
pub(crate) fn install_date_proto_to_locale_string(proto_obj: *mut ObjectHeader) {
    if proto_obj.is_null() {
        return;
    }
    super::global_this::install_proto_method_rest_with_length(
        proto_obj,
        "toLocaleString",
        crate::fn_info!(#[realm(Date.prototype.toLocaleString)] export crate::object::date_proto_thunks::date_to_locale_string_opts, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    );
    // #5800 follow-up: `toLocaleDateString` / `toLocaleTimeString` with
    // locale/options must honor them too (the HIR only folds the zero-arg fast
    // path; arg'd calls fall through to these prototype thunks). Date-only /
    // time-only default classes respectively.
    super::global_this::install_proto_method_rest_with_length(
        proto_obj,
        "toLocaleDateString",
        crate::fn_info!(#[realm(Date.prototype.toLocaleDateString)] export crate::object::date_proto_thunks::date_to_locale_date_string_opts, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    );
    super::global_this::install_proto_method_rest_with_length(
        proto_obj,
        "toLocaleTimeString",
        crate::fn_info!(#[realm(Date.prototype.toLocaleTimeString)] export crate::object::date_proto_thunks::date_to_locale_time_string_opts, 1; with_rest(0), with_flags(crate::closure::FN_BUILTIN)),
        0,
    );
}

#[cfg(test)]
mod to_primitive_fast_path_tests {
    /// #10510: the direct-dispatch shortcuts must recognize the INSTALLED
    /// builtins — they compare code addresses, so a builtin reinstalled
    /// through a wrapper would silently fall back to the slow path.
    #[test]
    fn installed_date_builtins_take_the_direct_paths() {
        let _global = crate::gc::global_side_table_test_lock();
        unsafe {
            let date = crate::date_hook_slots::alloc_date_cell(1234.0);
            let sym = crate::symbol::well_known_symbol("toPrimitive");
            let sym_value = f64::from_bits(
                crate::value::POINTER_TAG | (sym as u64 & crate::value::POINTER_MASK),
            );
            let method = crate::symbol::js_object_get_symbol_property(date, sym_value);
            assert_eq!(
                super::closure_func_ptr(method) as usize,
                super::date_to_primitive as *const () as usize,
                "Date.prototype[Symbol.toPrimitive] must be the builtin thunk"
            );
            assert!(super::is_builtin_date_to_primitive_call(method, date));

            let key = crate::string::js_string_from_bytes(b"valueOf".as_ptr(), 7);
            let key = crate::value::js_nanbox_string(key as i64);
            let value_of = crate::proxy::js_reflect_get(date, key, date);
            assert_eq!(
                super::closure_func_ptr(value_of) as usize,
                super::date_get_time as *const () as usize,
                "Date.prototype.valueOf must be the builtin thunk"
            );
            assert_eq!(
                super::builtin_date_value_of_result(value_of, date),
                Some(1234.0)
            );
            // A non-Date receiver never takes the valueOf shortcut.
            let plain =
                crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
            assert_eq!(super::builtin_date_value_of_result(value_of, plain), None);
        }
    }
}

/// Typed native publication reuses the current Date algorithms and their real
/// fixed/rest ABIs. Each realm allocates fresh functions from these records.
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_prototype_specs(
) -> [(&'static str, &'static crate::closure::JsFunctionInfo, u32); 42] {
    const FLAGS: u32 =
        crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
    [
        (
            "getTime",
            unsafe { &*crate::fn_info!(date_get_time, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "valueOf",
            unsafe { &*crate::fn_info!(date_get_time, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getFullYear",
            unsafe { &*crate::fn_info!(date_get_full_year, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getMonth",
            unsafe { &*crate::fn_info!(date_get_month, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getDate",
            unsafe { &*crate::fn_info!(date_get_date, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getHours",
            unsafe { &*crate::fn_info!(date_get_hours, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getMinutes",
            unsafe { &*crate::fn_info!(date_get_minutes, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getSeconds",
            unsafe { &*crate::fn_info!(date_get_seconds, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getMilliseconds",
            unsafe { &*crate::fn_info!(date_get_milliseconds, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getDay",
            unsafe { &*crate::fn_info!(date_get_day, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getUTCFullYear",
            unsafe { &*crate::fn_info!(date_get_utc_full_year, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getUTCMonth",
            unsafe { &*crate::fn_info!(date_get_utc_month, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getUTCDate",
            unsafe { &*crate::fn_info!(date_get_utc_date, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getUTCHours",
            unsafe { &*crate::fn_info!(date_get_utc_hours, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getUTCMinutes",
            unsafe { &*crate::fn_info!(date_get_utc_minutes, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getUTCSeconds",
            unsafe { &*crate::fn_info!(date_get_utc_seconds, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getUTCMilliseconds",
            unsafe { &*crate::fn_info!(date_get_utc_milliseconds, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getUTCDay",
            unsafe { &*crate::fn_info!(date_get_utc_day, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getTimezoneOffset",
            unsafe { &*crate::fn_info!(date_get_timezone_offset, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "getYear",
            unsafe { &*crate::fn_info!(date_get_year, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "toISOString",
            unsafe { &*crate::fn_info!(date_to_iso_string, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "toUTCString",
            unsafe { &*crate::fn_info!(date_to_utc_string, 0; with_flags(FLAGS)) },
            0,
        ),
        (
            "toJSON",
            unsafe { &*crate::fn_info!(date_to_json, 0; with_declared(1), with_flags(FLAGS)) },
            1,
        ),
        (
            "setTime",
            unsafe { &*crate::fn_info!(date_set_time, 1; with_rest(0), with_flags(FLAGS)) },
            1,
        ),
        (
            "setFullYear",
            unsafe { &*crate::fn_info!(date_set_full_year, 1; with_rest(0), with_flags(FLAGS)) },
            3,
        ),
        (
            "setMonth",
            unsafe { &*crate::fn_info!(date_set_month, 1; with_rest(0), with_flags(FLAGS)) },
            2,
        ),
        (
            "setDate",
            unsafe { &*crate::fn_info!(date_set_date, 1; with_rest(0), with_flags(FLAGS)) },
            1,
        ),
        (
            "setHours",
            unsafe { &*crate::fn_info!(date_set_hours, 1; with_rest(0), with_flags(FLAGS)) },
            4,
        ),
        (
            "setMinutes",
            unsafe { &*crate::fn_info!(date_set_minutes, 1; with_rest(0), with_flags(FLAGS)) },
            3,
        ),
        (
            "setSeconds",
            unsafe { &*crate::fn_info!(date_set_seconds, 1; with_rest(0), with_flags(FLAGS)) },
            2,
        ),
        (
            "setMilliseconds",
            unsafe { &*crate::fn_info!(date_set_milliseconds, 1; with_rest(0), with_flags(FLAGS)) },
            1,
        ),
        (
            "setYear",
            unsafe { &*crate::fn_info!(date_set_year, 1; with_rest(0), with_flags(FLAGS)) },
            1,
        ),
        (
            "setUTCFullYear",
            unsafe {
                &*crate::fn_info!(date_set_utc_full_year, 1; with_rest(0), with_flags(FLAGS))
            },
            3,
        ),
        (
            "setUTCMonth",
            unsafe { &*crate::fn_info!(date_set_utc_month, 1; with_rest(0), with_flags(FLAGS)) },
            2,
        ),
        (
            "setUTCDate",
            unsafe { &*crate::fn_info!(date_set_utc_date, 1; with_rest(0), with_flags(FLAGS)) },
            1,
        ),
        (
            "setUTCHours",
            unsafe { &*crate::fn_info!(date_set_utc_hours, 1; with_rest(0), with_flags(FLAGS)) },
            4,
        ),
        (
            "setUTCMinutes",
            unsafe { &*crate::fn_info!(date_set_utc_minutes, 1; with_rest(0), with_flags(FLAGS)) },
            3,
        ),
        (
            "setUTCSeconds",
            unsafe { &*crate::fn_info!(date_set_utc_seconds, 1; with_rest(0), with_flags(FLAGS)) },
            2,
        ),
        (
            "setUTCMilliseconds",
            unsafe {
                &*crate::fn_info!(date_set_utc_milliseconds, 1; with_rest(0), with_flags(FLAGS))
            },
            1,
        ),
        (
            "toLocaleString",
            unsafe {
                &*crate::fn_info!(date_to_locale_string_opts, 1; with_rest(0), with_flags(FLAGS))
            },
            0,
        ),
        (
            "toLocaleDateString",
            unsafe {
                &*crate::fn_info!(date_to_locale_date_string_opts, 1; with_rest(0), with_flags(FLAGS))
            },
            0,
        ),
        (
            "toLocaleTimeString",
            unsafe {
                &*crate::fn_info!(date_to_locale_time_string_opts, 1; with_rest(0), with_flags(FLAGS))
            },
            0,
        ),
    ]
}
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_to_primitive_info() -> &'static crate::closure::JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(date_to_primitive, 1; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR))
    }
}
#[cfg(feature = "native-host-objects")]
pub(crate) fn native_now_info() -> &'static crate::closure::JsFunctionInfo {
    unsafe {
        &*crate::fn_info!(date_now_static, 0; with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR))
    }
}
