//! `TypedArraySpeciesCreate` (ES 23.2.4.1) and the supporting
//! `SpeciesConstructor` (7.3.22) for the %TypedArray%.prototype methods that
//! allocate a fresh array — `slice`, `subarray`, `map`, `filter`.
//!
//! Each of those methods must:
//!   1. Read `Get(O, "constructor")` (running any own accessor — observable).
//!   2. Read `Get(C, @@species)` (observable, may throw).
//!   3. Validate the species is a constructor (else TypeError).
//!   4. `Construct(species, args)` and `ValidateTypedArray` the result.
//!
//! When there is no custom species (the common case) we take a fast path that
//! allocates a same-kind `TypedArrayHeader` directly instead of re-entering the
//! intrinsic constructor — observationally identical, since the intrinsic
//! `@@species` returns the intrinsic constructor itself.

use super::{
    bigint, jsvalue_to_f64, load_at, name_for_kind, store_at, typed_array_alloc, TypedArrayHeader,
};
use crate::value::{JSValue, TAG_UNDEFINED};

/// The resolved species for a `TypedArraySpeciesCreate`: either the default
/// intrinsic (fast same-kind allocation) or a user `Construct` target.
pub(crate) enum SpeciesChoice {
    Default,
    Custom(f64),
}

/// `SpeciesConstructor(O, %Kind%)` for the typed array `addr` of element
/// `kind` is the default, decided from shapes alone (no read, no call, no
/// allocation): the cell owns neither `constructor` nor a recorded
/// [[Prototype]] (both live in its bag), so `Get(O, "constructor")` reads
/// `%Kind.prototype%`; that prototype and the own keys of `%Kind%` and
/// `%TypedArray%` (where `Get(C, @@species)` resolves) are still the
/// runtime's: sealed, and no program write marked them
/// (`builtin_proto::runtime_object_unwritten`). `false` only means "run the
/// specification steps" ([`species_constructor`]).
///
/// # Safety
/// `addr` is a live typed-array cell (a `TypedArrayHeader` or a Uint8Array
/// byte cell) of element `kind`.
#[inline]
pub(crate) unsafe fn default_certain(addr: usize, kind: u8) -> bool {
    cell_plain(addr) && realm_default(kind)
}

/// The cell's half of [`default_certain`]: its bag (if any) holds neither
/// `constructor` nor a recorded [[Prototype]].
///
/// # Safety
/// `addr` is a live typed-array cell.
#[inline]
pub(crate) unsafe fn cell_plain(addr: usize) -> bool {
    let bag = crate::buffer::store::bag(addr);
    bag.is_null() || {
        let [ctor, proto] = crate::buffer::store::bag_holds_each(
            bag,
            [
                b"constructor",
                crate::buffer::store::PROTOTYPE_KEY.as_bytes(),
            ],
        );
        !ctor && !proto
    }
}

/// The realm's half of [`default_certain`]: `%Kind.prototype%`, `%Kind%` and
/// `%TypedArray%` are still the runtime's. The kind's pair is the realm's
/// intrinsic entry for it: the objects its birth sealed.
#[inline]
pub(crate) unsafe fn realm_default(kind: u8) -> bool {
    use crate::object::builtin_proto::runtime_object_unwritten;
    let Some(identity) = kind_identity(kind) else {
        return false;
    };
    let (ctor, proto) = crate::array::intrinsic_pair_addr_if_bound(identity);
    if ctor == 0 && proto == 0 {
        // The family is unborn: no program code has reached any of its
        // objects, so none can have been written. Answering from here also
        // keeps the first call from building the realm (a startup and
        // `OWN_NAMED_PROP_EVER` cost the typed-array paths never paid).
        return true;
    }
    let typed_array = crate::object::TYPED_ARRAY_INTRINSIC_PTR
        .load(std::sync::atomic::Ordering::Acquire) as usize;
    ctor != 0
        && typed_array != 0
        && runtime_object_unwritten(proto as *const _)
        && runtime_object_unwritten(crate::closure::props::bag_of(ctor))
        && runtime_object_unwritten(crate::closure::props::bag_of(typed_array))
}

/// The realm family of element `kind`: `%Int8Array%` ... `%BigUint64Array%`.
#[inline]
fn kind_identity(kind: u8) -> Option<crate::object::BuiltinConstructorIdentity> {
    use super::{
        KIND_BIGINT64, KIND_BIGUINT64, KIND_FLOAT16, KIND_FLOAT32, KIND_FLOAT64, KIND_INT16,
        KIND_INT32, KIND_INT8, KIND_UINT16, KIND_UINT32, KIND_UINT8, KIND_UINT8_CLAMPED,
    };
    use crate::object::BuiltinConstructorIdentity as I;
    Some(match kind {
        KIND_INT8 => I::Int8Array,
        KIND_UINT8 => I::Uint8Array,
        KIND_UINT8_CLAMPED => I::Uint8ClampedArray,
        KIND_INT16 => I::Int16Array,
        KIND_UINT16 => I::Uint16Array,
        KIND_INT32 => I::Int32Array,
        KIND_UINT32 => I::Uint32Array,
        KIND_FLOAT16 => I::Float16Array,
        KIND_FLOAT32 => I::Float32Array,
        KIND_FLOAT64 => I::Float64Array,
        KIND_BIGINT64 => I::BigInt64Array,
        KIND_BIGUINT64 => I::BigUint64Array,
        _ => return None,
    })
}

/// `SpeciesConstructor(O, defaultCtor)` for a typed array `owner` of element
/// `kind`. Returns `Default` when the shapes prove it ([`default_certain`]),
/// when the constructor is `undefined` or the
/// `@@species` is `undefined`/`null`; `Custom(S)` when a usable constructor is
/// found. Throws (`!` via `js_throw`) on a non-object constructor or a
/// non-constructor species, and propagates any user getter exception.
pub(crate) unsafe fn species_constructor(owner: usize, kind: u8) -> SpeciesChoice {
    if default_certain(owner, kind) {
        return SpeciesChoice::Default;
    }
    let c = read_constructor(owner, kind);
    let cv = JSValue::from_bits(c.to_bits());
    if cv.is_undefined() {
        return SpeciesChoice::Default;
    }
    if !is_object_value(c) {
        throw_type_error(b"object.constructor is not an object");
    }
    let s = get_species(c);
    let sv = JSValue::from_bits(s.to_bits());
    if sv.is_undefined() || sv.is_null() {
        return SpeciesChoice::Default;
    }
    // #11193: the intrinsic `%TypedArray%[@@species]` getter answers the
    // intrinsic constructor itself; keep the same-kind fast allocation.
    // The lookup can allocate on first use, so `s` is rooted across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let s_handle = scope.root_nanbox_f64(s);
    let intrinsic = intrinsic_constructor(kind);
    let s = s_handle.get_nanbox_f64();
    if s.to_bits() == intrinsic.to_bits() {
        return SpeciesChoice::Default;
    }
    if !is_constructor(s) {
        throw_type_error(b"object.constructor[Symbol.species] is not a constructor");
    }
    SpeciesChoice::Custom(s)
}

/// `Get(O, "constructor")` — an own expando (data or accessor, the latter
/// runs its getter) wins; next the *prototype object* is consulted, so a
/// user `Object.defineProperty(TA.prototype, "constructor", { get })` runs
/// its getter (observable — test262 speciesctor-get-ctor-inherited counts the
/// calls) and a data overwrite is honored; otherwise resolves to the intrinsic
/// constructor for this element kind (`%Int8Array%` … `%Float64Array%`).
unsafe fn read_constructor(owner: usize, kind: u8) -> f64 {
    if let Some(v) =
        crate::typedarray_props::typed_array_get_property_value_by_name(owner, "constructor")
    {
        return v;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_raw_const_ptr(owner as *const u8);
    let key = scope.root_raw_const_ptr(crate::string::static_key_atom(b"constructor"));
    let proto = owner
        .with_const_ptr(|o: *const u8| {
            crate::object::prototype_chain::object_static_prototype(o as usize)
        })
        .unwrap_or_else(|| crate::object::builtin_prototype_value(name_for_kind(kind)).to_bits());
    let inherited = owner.with_const_ptr(|o: *const u8| {
        key.with_const_ptr(|k| {
            crate::object::prototype_chain::resolve_inherited_field_from_prototype(
                o as usize, proto, k,
            )
        })
    });
    f64::from_bits(inherited.unwrap_or_else(JSValue::undefined).bits())
}

/// A user-patched `constructor` on this kind's prototype object
/// (`Float64Array.prototype` etc.). `js_object_get_field_by_name` runs any
/// accessor getter stored for the prototype object; an explicitly-patched
/// `undefined` result is meaningful (spec: `C === undefined` → default
/// constructor), so we distinguish "patched" by whether a descriptor or data
/// field for the key exists at all.
pub(crate) unsafe fn prototype_constructor_patch(kind: u8, owner: usize) -> Option<f64> {
    let proto = crate::object::builtin_prototype_value(name_for_kind(kind));
    let pv = JSValue::from_bits(proto.to_bits());
    if !pv.is_pointer() {
        return None;
    }
    let proto_ptr = crate::value::js_nanbox_get_pointer(proto) as *mut crate::object::ObjectHeader;
    if proto_ptr.is_null() {
        return None;
    }
    // Accessor descriptor on the prototype: run the getter with
    // `this = owner` (observable; its return value — even `undefined` — is
    // the spec's `C`). A get-less accessor reads as `undefined`.
    if let Some(desc) = crate::object::get_accessor_descriptor(proto_ptr as usize, "constructor") {
        if desc.get == 0 {
            return Some(f64::from_bits(TAG_UNDEFINED));
        }
        let owner_value = f64::from_bits(JSValue::pointer(owner as *const u8).bits());
        let bound = crate::closure::clone_closure_rebind_this(desc.get, owner_value);
        return Some(crate::closure::js_native_call_value(
            f64::from_bits(bound),
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        ));
    }
    // Plain data overwrite (`TA.prototype.constructor = X`).
    let key = crate::string::static_key_atom(b"constructor");
    let v = crate::object::js_object_get_field_by_name(proto_ptr, key);
    if v.is_undefined() {
        return None;
    }
    Some(f64::from_bits(v.bits()))
}

/// The intrinsic constructor value for an element kind (`Uint8Array`, …).
pub(crate) fn intrinsic_constructor(kind: u8) -> f64 {
    crate::object::builtin_constructor_value(name_for_kind(kind))
}

/// `Get(C, @@species)` — runs any species getter, propagating exceptions.
unsafe fn get_species(c: f64) -> f64 {
    let sp = crate::symbol::well_known_symbol("species");
    if sp.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let sym_f64 = f64::from_bits(JSValue::pointer(sp as *const u8).bits());
    crate::symbol::js_object_get_symbol_property(c, sym_f64)
}

/// `Type(value) is Object` — a heap pointer that is not a Symbol (Symbols are
/// pointer-tagged but are primitives). Strings/Numbers/BigInts/booleans/`null`/
/// `undefined` are not pointer-tagged, so they read as non-objects.
fn is_object_value(value: f64) -> bool {
    crate::builtins::arithmetic::js_value_is_object(value)
}

/// `IsConstructor(value)` — a user `class` ref, or a callable that is not a
/// non-constructable built-in. Mirrors `array::from_concat::is_constructor_value`.
fn is_constructor(value: f64) -> bool {
    if crate::object::class_ref_id(value).is_some() {
        return true;
    }
    crate::collection_iter::is_callable(value)
        && !crate::object::builtin_closure_is_non_constructable_value(value)
}

/// `TypedArrayCreate(constructor, argumentList)` (23.2.4.2): `Construct` then
/// `ValidateTypedArray`. When `single_len` is `Some(n)` (the single-Number
/// argument form), additionally assert `result.[[ArrayLength]] >= n`. The
/// result's content type (BigInt or Number) is not compared with the source's:
/// V8, the oracle, does not compare it on either form.
unsafe fn typed_array_create(ctor: f64, args: &[f64], single_len: Option<usize>) -> f64 {
    let result = crate::object::js_new_function_construct(ctor, args.as_ptr(), args.len());
    let Some(addr) = crate::typedarray_props::typed_array_addr_from_value(result) else {
        throw_type_error(b"Species constructor did not return a TypedArray object");
    };
    if let Some(n) = single_len {
        if (crate::typedarray_props::owner_length(addr) as usize) < n {
            throw_type_error(
                b"Derived TypedArray constructor created an array which was too small",
            );
        }
    }
    result
}

/// `TypedArraySpeciesCreate(O, « length »)` — the single-Number form used by
/// `slice`, `map`, and `filter`. Returns the result object as a NaN-boxed
/// pointer value; the caller fills its elements.
pub(crate) unsafe fn species_create_length(choice: &SpeciesChoice, kind: u8, len: usize) -> f64 {
    match choice {
        SpeciesChoice::Default => {
            let out = typed_array_alloc(kind, len as u32);
            f64::from_bits(JSValue::pointer(out as *const u8).bits())
        }
        SpeciesChoice::Custom(c) => typed_array_create(*c, &[len as f64], Some(len)),
    }
}

/// `TypedArraySpeciesCreate(O, « buffer, byteOffset, length »)` — the
/// multi-argument form used by `subarray`. The default path is handled by the
/// caller (it materializes a same-kind copy); here we only build the custom
/// case via `Construct`.
pub(crate) unsafe fn species_create_args(ctor: f64, args: &[f64]) -> f64 {
    typed_array_create(ctor, args, None)
}

/// Element store used to fill a species result of `kind` — `coerce_for_kind`
/// performs `ToNumber`/`ToBigInt` (the latter can throw), then `store_at`.
pub(crate) unsafe fn store_coerced(ta: *mut TypedArrayHeader, index: usize, kind: u8, raw: f64) {
    store_at(ta, index, bigint::coerce_for_kind(kind, raw));
}

/// `ToNumber` for the Uint8Array-buffer element path.
pub(crate) fn to_number(raw: f64) -> f64 {
    jsvalue_to_f64(raw)
}

/// Copy `count` elements of `src[from..]` into the species result `result`
/// (a NaN-boxed pointer). Each element is read with `load_at` and stored via
/// the result's `[[Set]]` (per-kind coercion).
pub(crate) unsafe fn copy_range_into(
    result: f64,
    src: *const TypedArrayHeader,
    from: usize,
    count: usize,
) {
    let Some(addr) = crate::typedarray_props::typed_array_addr_from_value(result) else {
        return;
    };
    for i in 0..count {
        let v = load_at(src, from + i);
        crate::typedarray_props::species_result_store(addr, i, v);
    }
}

use crate::byte_cell_support::throw_type_error;

/// Resolve a NaN-boxed pointer value back to a `*mut TypedArrayHeader` (for
/// the legacy return type of the method helpers). Works for both the
/// `TypedArrayHeader` and Uint8Array-buffer representations — the pointer is
/// passed straight back to the caller, which re-NaN-boxes it.
pub(crate) fn result_as_ptr(result: f64) -> *mut TypedArrayHeader {
    let jv = JSValue::from_bits(result.to_bits());
    if jv.is_pointer() {
        return crate::value::js_nanbox_get_pointer(result) as *mut TypedArrayHeader;
    }
    result.to_bits() as *mut TypedArrayHeader
}
