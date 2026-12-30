use crate::array::ArrayHeader;
use crate::closure::ClosureHeader;
use crate::object::string_wrapper::{Enumeration, push_enumerable, push_enumerated};
use crate::typedarray_hook_slots::{
    TypedArrayCell, TypedArrayHeader, js_typed_array_get, lookup_typed_array_kind,
};

#[derive(Clone)]
struct TypedArrayOwnProp {
    value: f64,
    is_data: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TypedArrayStringKeyKind {
    InBoundsIndex(u32),
    IntegerIndex,
    Ordinary,
}

#[derive(Clone, Copy)]
enum TypedArrayOwnerKind {
    TypedArray,
    Uint8ArrayBuffer,
}

/// An integer-indexed owner, admitted: a typed-array cell carries its
/// ownership proof ([`TypedArrayCell`]), so the element helpers below it do
/// not ask again.
enum TypedArrayOwner {
    TypedArray(TypedArrayCell),
    Uint8ArrayBuffer(usize),
}

#[inline]
fn typed_array_owner(owner: usize) -> Option<TypedArrayOwner> {
    // #10694: both owners are recognized by the type byte, so read it once;
    // the recognizers then run only for a header that already says yes.
    let obj_type = unsafe { crate::value::addr_class::try_read_gc_header(owner) }?.obj_type;
    if crate::gc::is_typed_array_type(obj_type) {
        TypedArrayCell::admit(owner).map(TypedArrayOwner::TypedArray)
    } else if crate::gc::is_uint8array_buffer_type(obj_type)
        || obj_type & !0x20 == crate::gc::GC_TYPE_BUFFER
    {
        // A Node `Buffer` is a `Uint8Array`: an integer-indexed exotic object.
        crate::buffer::is_byte_indexed_buffer(owner)
            .then_some(TypedArrayOwner::Uint8ArrayBuffer(owner))
    } else {
        None
    }
}

#[inline]
fn typed_array_owner_kind(owner: usize) -> Option<TypedArrayOwnerKind> {
    typed_array_owner(owner).map(|admitted| match admitted {
        TypedArrayOwner::TypedArray(_) => TypedArrayOwnerKind::TypedArray,
        TypedArrayOwner::Uint8ArrayBuffer(_) => TypedArrayOwnerKind::Uint8ArrayBuffer,
    })
}

/// `[[ArrayLength]]` for an owner whose kind the CALLER already resolved.
///
/// #8116: the registry is not the only thing that can establish "this is a
/// typed array" — `classify_element_read_receiver` also accepts a
/// `GC_TYPE_TYPED_ARRAY` / `GC_TYPE_NATIVE_TYPED_VIEW` managed header, and
/// promises that a registry miss "can only cost the diversion, never the
/// element read". Taking the kind as a parameter is what lets the element
/// read honour that promise: re-deriving it from `typed_array_owner_kind`
/// here would answer `0` for exactly the receiver the classifier just
/// accepted.
unsafe fn typed_array_owner_length_for(owner: usize, kind: TypedArrayOwnerKind) -> u32 {
    match kind {
        TypedArrayOwnerKind::TypedArray => {
            crate::typedarray_hook_slots::element_length(owner as *const TypedArrayHeader)
        }
        TypedArrayOwnerKind::Uint8ArrayBuffer => {
            crate::buffer::js_buffer_length(owner as *const crate::buffer::BufferHeader) as u32
        }
    }
}

unsafe fn typed_array_owner_length(owner: usize) -> u32 {
    match typed_array_owner_kind(owner) {
        Some(kind) => typed_array_owner_length_for(owner, kind),
        None => 0,
    }
}

/// `[[ArrayLength]]` of a typed-array / Uint8Array-buffer owner address.
/// Exposed for `TypedArraySpeciesCreate` (the length validation in
/// `TypedArrayCreate`) and the species element-store path.
pub(crate) unsafe fn owner_length(owner: usize) -> u32 {
    typed_array_owner_length(owner)
}

/// Integer-indexed `[[Set]]` used to fill a species-created result. The value
/// is converted for every index, and the conversion can run program code that
/// detaches or shrinks the result: the bound is read after it, and a write past
/// the end is dropped.
pub(crate) unsafe fn species_result_store(owner: usize, index: usize, raw: f64) {
    typed_array_owner_set(owner, index as u32, raw);
}

/// Element read for an owner whose kind the CALLER already resolved. See
/// [`typed_array_owner_length_for`] for why the kind is a parameter.
///
/// `js_typed_array_get` is itself `classify_element_read_receiver`-backed, so
/// the `TypedArray` arm serves a header-established receiver correctly (#8116).
unsafe fn typed_array_owner_get_for(owner: usize, kind: TypedArrayOwnerKind, index: u32) -> f64 {
    match kind {
        TypedArrayOwnerKind::TypedArray => {
            js_typed_array_get(owner as *const TypedArrayHeader, index as i32)
        }
        TypedArrayOwnerKind::Uint8ArrayBuffer => {
            crate::buffer::js_buffer_get(owner as *const crate::buffer::BufferHeader, index as i32)
                as f64
        }
    }
}

unsafe fn typed_array_owner_get(owner: usize, index: u32) -> f64 {
    match typed_array_owner_kind(owner) {
        Some(kind) => typed_array_owner_get_for(owner, kind, index),
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

unsafe fn typed_array_owner_set(owner: usize, index: u32, value: f64) {
    match typed_array_owner(owner) {
        Some(TypedArrayOwner::TypedArray(cell)) => {
            crate::typedarray_hook_slots::typed_array_set_element(cell, i64::from(index), value);
        }
        Some(TypedArrayOwner::Uint8ArrayBuffer(owner)) => {
            crate::buffer::js_buffer_set_value(
                owner as *mut crate::buffer::BufferHeader,
                index as i32,
                value,
            );
        }
        None => {}
    }
}

pub(crate) fn typed_array_addr_from_value(value: f64) -> Option<usize> {
    let jsval = crate::value::JSValue::from_bits(value.to_bits());
    let valid_addr_shape = |addr: usize| {
        (addr > 0x10000 && addr <= crate::value::POINTER_MASK as usize && addr & 0x7 == 0)
            .then_some(addr)
    };
    let valid_addr =
        |addr: usize| valid_addr_shape(addr).filter(|addr| typed_array_owner_kind(*addr).is_some());
    if jsval.is_pointer() {
        return valid_addr(jsval.as_pointer::<u8>() as usize);
    }
    // The two legacy decodings below turn a NUMBER into a candidate address
    // (its raw bits, or its integer value — a raw Web Streams id is exactly
    // such a number). The probes read the cell's header (#10694: the brand is
    // the type byte), so the allocator must vouch for the word first.
    let owned_addr = |addr: usize| {
        valid_addr_shape(addr)
            .filter(|&addr| crate::buffer::header_is_owned(addr))
            .and_then(valid_addr)
    };
    let bits = value.to_bits();
    if let Some(addr) = owned_addr(bits as usize) {
        return Some(addr);
    }
    if value.is_finite() && value.fract() == 0.0 && value > 0.0 {
        return owned_addr(value as usize);
    }
    None
}

unsafe fn string_header_str<'a>(key: *const crate::string::StringHeader) -> Option<&'a str> {
    if key.is_null() || (key as usize) < 0x10000 {
        return None;
    }
    crate::string::header_str_checked(key)
}

fn unsigned_canonical_index(name: &str) -> Option<u32> {
    if name == "0" {
        return Some(0);
    }
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes[0] == b'0' || !bytes.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let idx = name.parse::<u32>().ok()?;
    if idx.to_string() == name {
        Some(idx)
    } else {
        None
    }
}

fn is_canonical_numeric_index_name(name: &str) -> bool {
    if matches!(name, "-0" | "NaN" | "Infinity" | "-Infinity") {
        return true;
    }
    let Ok(value) = name.parse::<f64>() else {
        return false;
    };
    if !value.is_finite() {
        return false;
    }
    // CanonicalNumericIndexString requires `ToString(ToNumber(name)) == name`
    // with the JS Number→String rendering — Rust's `format!` prints `1e21` as
    // `1000000000000000000000` and `1e-7` as `0.0000001`, which wrongly
    // classified those keys as canonical (JS renders `1e+21` / `1e-7`, so
    // they are ORDINARY keys).
    // The Buffer holder walk borrows its key. Format with the same JS
    // formatter on the stack, so classifying an index cannot collect.
    let mut rendered = [0u8; 32];
    let len = crate::string::concat::format_number_into(value, &mut rendered);
    &rendered[..len] == name.as_bytes()
}

fn typed_array_string_key_kind(name: &str, len: u32) -> TypedArrayStringKeyKind {
    if let Some(index) = unsigned_canonical_index(name) {
        if index < len && index <= i32::MAX as u32 {
            TypedArrayStringKeyKind::InBoundsIndex(index)
        } else {
            TypedArrayStringKeyKind::IntegerIndex
        }
    } else if is_canonical_numeric_index_name(name) {
        TypedArrayStringKeyKind::IntegerIndex
    } else {
        TypedArrayStringKeyKind::Ordinary
    }
}

fn typed_array_value(ta: *const TypedArrayHeader) -> f64 {
    crate::value::js_nanbox_pointer(ta as i64)
}

/// The getter runs with the typed array as `this`, or with the object that
/// inherits from it.
fn invoke_typed_array_accessor_getter(get_bits: u64, receiver: f64) -> f64 {
    let receiver = crate::object::field_get_set::accessor_receiver_or(receiver);
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        if matches!(get_bits, 0 | crate::value::TAG_UNDEFINED) {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        let target = if get_bits >> 48 == 0 {
            crate::value::js_nanbox_pointer(get_bits as i64)
        } else {
            f64::from_bits(get_bits)
        };
        return match crate::object::global_this::host_collection_intrinsics::invoke_callback(
            target,
            receiver,
            &[],
        ) {
            Ok(v) => v,
            Err(e) => crate::exception::throw_open(e),
        };
    }
    let closure = (get_bits & crate::value::POINTER_MASK) as *const ClosureHeader;
    if closure.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    crate::closure::js_closure_call0(closure, crate::closure::JsThis::from_f64(receiver))
}

fn invoke_typed_array_accessor_setter(set_bits: u64, receiver: f64, value: f64) {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        if matches!(set_bits, 0 | crate::value::TAG_UNDEFINED) {
            return;
        }
        let target = if set_bits >> 48 == 0 {
            crate::value::js_nanbox_pointer(set_bits as i64)
        } else {
            f64::from_bits(set_bits)
        };
        if let Err(e) = crate::object::global_this::host_collection_intrinsics::invoke_callback(
            target,
            receiver,
            &[value],
        ) {
            crate::exception::throw_open(e);
        }
        return;
    }
    let closure = (set_bits & crate::value::POINTER_MASK) as *const ClosureHeader;
    if closure.is_null() {
        return;
    }
    crate::closure::js_closure_call1(closure, crate::closure::JsThis::from_f64(receiver), value);
}

fn upsert_typed_array_own_prop(owner: usize, key: String, value: f64, is_data: bool) {
    if is_data {
        crate::buffer::buffer_define_own_data_prop(owner, &key, value);
    }
}

fn remove_typed_array_own_prop(owner: usize, key: &str) -> bool {
    crate::buffer::buffer_delete_own_prop(owner, key)
}

fn typed_array_own_prop_snapshot(owner: usize, key: &str) -> Option<TypedArrayOwnProp> {
    if !crate::buffer::buffer_has_own_prop(owner, key) {
        return None;
    }
    Some(TypedArrayOwnProp {
        value: crate::buffer::buffer_get_own_prop(owner, key)
            .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED)),
        is_data: crate::object::get_accessor_descriptor(owner, key).is_none(),
    })
}

fn typed_array_has_ordinary_own_prop(owner: usize, key: &str) -> bool {
    typed_array_own_prop_snapshot(owner, key).is_some()
}

pub(crate) fn typed_array_mark_no_extend(owner: usize) {
    unsafe {
        (*crate::buffer::store::header(owner))._reserved |= crate::gc::OBJ_FLAG_NO_EXTEND;
    }
}

/// An own data property as `Object.defineProperty` leaves it, for tests that
/// need one whose name is an accessor of `%TypedArray%.prototype` (`length`):
/// an assignment cannot create it.
#[cfg(test)]
pub(crate) fn test_define_own_data(owner: usize, name: &str, value: f64) {
    upsert_typed_array_own_prop(owner, name.to_string(), value, true);
}

pub(crate) fn typed_array_owner_no_extend(owner: usize) -> bool {
    unsafe { (*crate::buffer::store::header(owner))._reserved & crate::gc::OBJ_FLAG_NO_EXTEND != 0 }
}

pub(crate) unsafe fn typed_array_define_own_property(
    obj_value: f64,
    ta: *mut TypedArrayHeader,
    key: *const crate::string::StringHeader,
    key_name: &str,
    descriptor: &crate::object::object_ops::DescView<'_>,
) -> bool {
    if ta.is_null() {
        return true;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    // typed_array_addr_from_value admits tagged and legacy raw receivers.
    // Normalize at this boundary before the numeric value conversion can run JS.
    let receiver = scope.root_nanbox_f64(crate::object::object_ops::normalize_descriptor_operand(
        obj_value,
    ));
    let owner_root = scope.root_raw_mut_ptr(ta);
    let owner = ta as usize;
    let len = typed_array_owner_length(owner);
    match typed_array_string_key_kind(key_name, len) {
        TypedArrayStringKeyKind::InBoundsIndex(index) => {
            let has_accessor = descriptor.has_named(b"get") || descriptor.has_named(b"set");
            let writable = descriptor.flag(b"writable");
            let enumerable = descriptor.flag(b"enumerable");
            let configurable = descriptor.flag(b"configurable");
            if has_accessor
                || writable.is_some_and(|value| !value)
                || enumerable.is_some_and(|value| !value)
                || configurable.is_some_and(|value| !value)
            {
                return false;
            }
            if descriptor.has_named(b"value") {
                let value = descriptor.read_named(b"value");
                typed_array_owner_set(owner, index, f64::from_bits(value.bits()));
            }
            true
        }
        TypedArrayStringKeyKind::IntegerIndex => false,
        TypedArrayStringKeyKind::Ordinary => {
            // OrdinaryDefineOwnProperty: a brand-new key on a non-extensible
            // typed array is rejected; Object throws the verdict, Reflect
            // returns it.
            let existing = typed_array_has_ordinary_own_prop(owner, key_name);
            if !existing && typed_array_owner_no_extend(owner) {
                return false;
            }
            let current_attrs = existing
                .then(|| crate::object::get_property_attrs(owner, key_name))
                .flatten()
                .unwrap_or(crate::object::PropertyAttrs::new(
                    existing, existing, existing,
                ));
            let current_accessor = crate::object::get_accessor_descriptor(owner, key_name);
            if existing && !current_attrs.configurable() {
                let current_value = if current_accessor.is_none() {
                    crate::buffer::buffer_get_own_prop(owner, key_name)
                        .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
                } else {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                };
                if !crate::object::object_ops::nonconfigurable_redefine_allowed(
                    current_attrs,
                    current_accessor,
                    current_value,
                    descriptor,
                ) {
                    return false;
                }
                // Engine keys use the same immutable data descriptors as any
                // other shaped property. A permitted redefinition of an
                // immutable data property is a no-op; never let it replace the
                // view's traced owner or pin count.
                if !current_attrs.writable() && current_accessor.is_none() {
                    return true;
                }
            }
            let has_get = descriptor.has_named(b"get");
            let has_set = descriptor.has_named(b"set");
            let has_accessor = has_get || has_set;
            let prior_get =
                scope.root_nanbox_u64(current_accessor.map(|accessor| accessor.get).unwrap_or(0));
            let prior_set =
                scope.root_nanbox_u64(current_accessor.map(|accessor| accessor.set).unwrap_or(0));
            if has_accessor {
                let get_field = descriptor.read_named(b"get");
                let get_bits = if !has_get {
                    prior_get.get_nanbox_u64()
                } else if get_field.is_undefined() {
                    0
                } else {
                    crate::closure::clone_closure_rebind_this(get_field.bits(), obj_value)
                };
                let get_bits = scope.root_nanbox_u64(get_bits);
                let set_field = descriptor.read_named(b"set");
                let obj_value = f64::from_bits(receiver.get_nanbox_u64());
                let set_bits = if !has_set {
                    prior_set.get_nanbox_u64()
                } else if set_field.is_undefined() {
                    0
                } else {
                    crate::closure::clone_closure_rebind_this(set_field.bits(), obj_value)
                };
                let owner = owner_root
                    .with_mut_ptr::<TypedArrayHeader, _>(|owner_root_ptr| owner_root_ptr)
                    as usize;
                crate::object::set_accessor_descriptor(
                    owner,
                    key_name.to_string(),
                    crate::object::AccessorDescriptor {
                        get: get_bits.get_nanbox_u64(),
                        set: set_bits,
                    },
                );
                upsert_typed_array_own_prop(
                    owner,
                    key_name.to_string(),
                    f64::from_bits(crate::value::TAG_UNDEFINED),
                    false,
                );
            } else if descriptor.has_named(b"value")
                || descriptor.has_named(b"writable")
                || !existing
            {
                let previous = (current_accessor.is_none())
                    .then(|| typed_array_own_prop_snapshot(owner, key_name))
                    .flatten();
                crate::object::clear_accessor_descriptor(owner, key_name);
                let value = if descriptor.has_named(b"value") {
                    let value = descriptor.read_named(b"value");
                    f64::from_bits(value.bits())
                } else {
                    previous
                        .map(|property| property.value)
                        .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
                };
                upsert_typed_array_own_prop(owner, key_name.to_string(), value, true);
            }
            let writable = if has_accessor {
                false
            } else {
                descriptor
                    .flag(b"writable")
                    .unwrap_or(current_attrs.writable())
            };
            let enumerable = descriptor
                .flag(b"enumerable")
                .unwrap_or(current_attrs.enumerable());
            let configurable = descriptor
                .flag(b"configurable")
                .unwrap_or(current_attrs.configurable());
            owner_root.with_mut_ptr::<TypedArrayHeader, _>(|owner_root_ptr| {
                crate::object::set_property_attrs(
                    owner_root_ptr as usize,
                    key_name.to_string(),
                    crate::object::PropertyAttrs::new(writable, enumerable, configurable),
                )
            });
            let _ = key;
            true
        }
    }
}

pub(crate) unsafe fn typed_array_set_own_property(
    ta: *mut TypedArrayHeader,
    key: *const crate::string::StringHeader,
    value: f64,
) -> bool {
    if ta.is_null() || key.is_null() {
        return false;
    }
    let Some(name) = string_header_str(key) else {
        return false;
    };
    let owner = ta as usize;
    typed_array_set_property_by_name(owner, name, value)
}

/// Ordinary `[[Set]]` (§10.4.5.5 step 2 falling to OrdinarySet) of a
/// string-keyed property on a typed array. Returns the spec `[[Set]]`
/// boolean: `true` when the write is accepted (or spec-silently-ignored, e.g.
/// a canonical out-of-bounds index), `false` when it is REJECTED — a
/// non-writable own data property, a setter-less accessor, or a new key on a
/// non-extensible typed array. A `false` return is what makes
/// `Reflect.set(ta, k, v)` report `false` and a strict `ta.k = v` throw a
/// TypeError, matching a plain object's OrdinaryDefineOwnProperty rejection
/// (test262 TypedArrayConstructors/internals/Set key-is-not-numeric-index).
pub(crate) unsafe fn typed_array_set_property_by_name(
    owner: usize,
    name: &str,
    value: f64,
) -> bool {
    if typed_array_owner_kind(owner).is_none() {
        return false;
    }
    match typed_array_string_key_kind(name, typed_array_owner_length(owner)) {
        TypedArrayStringKeyKind::InBoundsIndex(index) => {
            typed_array_owner_set(owner, index, value);
            true
        }
        TypedArrayStringKeyKind::IntegerIndex => {
            // TypedArraySetElement (§10.4.5.16) coerces the value BEFORE the
            // IsValidIntegerIndex bounds check: a canonical-but-invalid index
            // (out of bounds, `-0`, `1.5`, `NaN`, …) still runs `ToNumber` /
            // `ToBigInt` on the value for its observable side effects (a
            // `valueOf`/`Symbol.toPrimitive` hook, or a throw), then silently
            // drops the store. Skipping the coercion made `ta[100] = {valueOf}`
            // never fire the hook (test262 Set/tonumber-value-throws,
            // key-is-out-of-bounds-receiver-is-proto).
            typed_array_coerce_element_for_side_effects(owner, value);
            true
        }
        TypedArrayStringKeyKind::Ordinary => {
            if let Some(acc) = crate::object::get_accessor_descriptor(owner, name) {
                if acc.set != 0 {
                    invoke_typed_array_accessor_setter(
                        acc.set,
                        typed_array_value(owner as *const TypedArrayHeader),
                        value,
                    );
                    return true;
                }
                // Accessor own property with no setter: OrdinarySet rejects.
                return false;
            }
            if typed_array_has_ordinary_own_prop(owner, name) {
                if crate::object::get_property_attrs(owner, name).is_some_and(|a| !a.writable()) {
                    return false;
                }
                upsert_typed_array_own_prop(owner, name.to_owned(), value, true);
                return true;
            }
            // The name may borrow a heap string. Materializing a lazy
            // prototype can collect before we reach a setter or create a key.
            let name = name.to_owned();
            // `owner` is used again after the setter: views never move.
            debug_assert!(
                !crate::gc::gc_type_is_movable((*crate::buffer::store::header(owner)).obj_type),
                "a typed array moved: re-read `owner` from its root"
            );
            let scope = crate::gc::RuntimeHandleScope::new();
            let receiver =
                scope.root_nanbox_f64(typed_array_value(owner as *const TypedArrayHeader));
            // Root the value before the key string below is allocated.
            let value = scope.root_nanbox_f64(value);
            let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(
                crate::string::js_string_from_str(&name) as i64,
            ));
            let proto = typed_array_prototype_for_set(receiver.get_nanbox_f64());
            if let Some(proto) = proto
                && let Some(result) = crate::object::property_ops::set_interceptor(
                    proto,
                    key.get_nanbox_f64(),
                    value.get_nanbox_f64(),
                    receiver.get_nanbox_f64(),
                )
            {
                return result;
            }
            if typed_array_owner_no_extend(owner) {
                return false;
            }
            crate::object::set_property_attrs(
                owner,
                name.clone(),
                crate::object::PropertyAttrs::new(true, true, true),
            );
            upsert_typed_array_own_prop(owner, name, value.get_nanbox_f64(), true);
            true
        }
    }
}

/// Symbol keys always take OrdinarySet. As with named keys, an inherited
/// setter precedes the extensibility check and keeps the view as receiver.
pub(crate) unsafe fn set_symbol(owner: usize, key: f64, value: f64) -> bool {
    use crate::object::property_ops::{self, OwnSetDescriptor};
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(owner as i64));
    let key = scope.root_nanbox_f64(key);
    let value = scope.root_nanbox_f64(value);
    match property_ops::own_set_descriptor(receiver.get_nanbox_f64(), key.get_nanbox_f64()) {
        Some(OwnSetDescriptor::Accessor { setter_bits }) => {
            return property_ops::call_setter_with_receiver(
                setter_bits,
                receiver.get_nanbox_f64(),
                value.get_nanbox_f64(),
            );
        }
        Some(OwnSetDescriptor::Data { writable: false }) => return false,
        Some(OwnSetDescriptor::Data { writable: true }) => {}
        None => {
            if let Some(proto) = typed_array_prototype_for_set(receiver.get_nanbox_f64())
                && let Some(result) = property_ops::set_interceptor(
                    proto,
                    key.get_nanbox_f64(),
                    value.get_nanbox_f64(),
                    receiver.get_nanbox_f64(),
                )
            {
                return result;
            }
            if typed_array_owner_no_extend(owner) {
                return false;
            }
        }
    }
    crate::symbol::define_symbol_data_property(
        receiver.get_nanbox_f64(),
        key.get_nanbox_f64(),
        value.get_nanbox_f64(),
    );
    true
}

/// A view has no ObjectHeader class id. An explicit link (including
/// null or a subclass prototype) precedes its intrinsic prototype.
pub(crate) fn typed_array_prototype_for_set(receiver: f64) -> Option<f64> {
    crate::gc::collection_point("typed_array.set_prototype");
    let owner = (receiver.to_bits() & crate::value::POINTER_MASK) as usize;
    let proto = crate::object::prototype_chain::object_static_prototype(owner)
        .map(f64::from_bits)
        .unwrap_or_else(|| crate::object::js_object_get_prototype_of(receiver));
    (!matches!(
        proto.to_bits(),
        crate::value::TAG_NULL | crate::value::TAG_UNDEFINED
    ) && proto.to_bits() != receiver.to_bits())
    .then_some(proto)
}

/// Run the per-content-type element coercion (`ToNumber` for numeric views,
/// `ToBigInt` for BigInt views) purely for its observable side effects —
/// invoking a value's `valueOf`/`Symbol.toPrimitive` and propagating any abrupt
/// completion. Used on the canonical-invalid-index write path where the store
/// itself is dropped but the coercion must still happen (TypedArraySetElement
/// step 1 runs before the IsValidIntegerIndex check).
unsafe fn typed_array_coerce_element_for_side_effects(owner: usize, value: f64) {
    match typed_array_owner_kind(owner) {
        Some(TypedArrayOwnerKind::TypedArray) => {
            let kind = crate::typedarray_hook_slots::element_kind(owner as *const TypedArrayHeader);
            // `coerce_for_kind` performs ToBigInt for BigInt views (throwing on
            // a Number) and ToNumber otherwise; its result is discarded — only
            // the side effect / throw matters.
            let _ = crate::typedarray_hook_slots::bigint::coerce_for_kind(kind, value);
        }
        Some(TypedArrayOwnerKind::Uint8ArrayBuffer) => {
            let _ = crate::typedarray_hook_slots::species::to_number(value);
        }
        None => {}
    }
}

/// True when `owner` is a typed-array receiver by EITHER registry — the
/// cached-kind lookup used by the inline fast path, or the thread-local owner
/// registry this module's slow dispatch gates on. Callers routing a key AWAY
/// from the numeric-index arms need both, because either one alone leaves the
/// other arm free to claim the write.
pub(crate) fn is_typed_array_owner(owner: usize) -> bool {
    typed_array_owner_kind(owner).is_some()
}

/// [[Set]] of a Number key on an integer-indexed exotic object (a typed
/// array or a Uint8Array buffer) whose receiver is the object itself
/// (ECMA-262 §10.4.5.5 with SameValue(O, Receiver)). A Number key is a
/// CanonicalNumericIndex as it is: CanonicalNumericIndexString(ToString(n))
/// is n for every Number, and the "0" of -0 is element 0, so the key is
/// never formatted and parsed back. `owner` is the receiver's address; its
/// header is the proof. False for a key that is not a Number or an owner
/// that is not integer-indexed; every Number key on one is answered here.
#[inline(never)]
pub(crate) fn typed_array_set_number_key(owner: usize, key: f64, value: f64) -> bool {
    typed_array_store_number_key(owner, key, value).is_some()
}

pub(crate) fn typed_array_store_number_key(owner: usize, key: f64, value: f64) -> Option<f64> {
    // The one ownership proof of this store (R-ONE-PROBE): the helpers below
    // take the admitted owner.
    let admitted = typed_array_owner(owner)?;
    // A boxed int32 key decodes to its Number; a ClassRef that shares
    // INTERNAL_WORD_TAG, a string, a symbol or an object is not a Number key.
    let index = crate::array::value_bits_to_number(key.to_bits())?;
    if !crate::value::JSValue::from_bits(value.to_bits()).is_number() {
        return typed_array_set_number_key_rooted(admitted, owner, index, value);
    }
    unsafe { typed_array_set_numeric_index_admitted(admitted, index, value) }.then_some(value)
}

/// ToNumber can call user code and ToBigInt can allocate even for a
/// heap string. Keep both operands live and reload the assignment result
/// after conversion. A Number needs neither root.
#[cold]
#[inline(never)]
fn typed_array_set_number_key_rooted(
    admitted: TypedArrayOwner,
    owner: usize,
    index: f64,
    value: f64,
) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let _owner = scope.root_nanbox_f64(f64::from_bits(crate::value::POINTER_TAG | owner as u64));
    let value = scope.root_nanbox_f64(value);
    unsafe { typed_array_set_numeric_index_admitted(admitted, index, value.get_nanbox_f64()) }
        .then(|| value.get_nanbox_f64())
}

pub(crate) unsafe fn typed_array_set_numeric_index(owner: usize, index: f64, value: f64) -> bool {
    match typed_array_owner(owner) {
        Some(admitted) => typed_array_set_numeric_index_admitted(admitted, index, value),
        None => false,
    }
}

/// [`typed_array_set_numeric_index`] on an admitted owner.
unsafe fn typed_array_set_numeric_index_admitted(
    admitted: TypedArrayOwner,
    index: f64,
    value: f64,
) -> bool {
    // A Symbol key is NOT a CanonicalNumericIndexString, so ECMA-262
    // §10.4.5.5 sends it to OrdinarySet — it is not an invalid index to be
    // dropped. The `is_finite` test below cannot tell the two apart: a Symbol
    // arrives as a NaN-boxed pointer, which AS AN f64 is a NaN, so it took the
    // "canonical-invalid index" arm and returned `true` (write handled), and
    // `u8[sym] = v` vanished with no error. Say "not mine" instead, so the
    // caller can route it. Inert for this module's own callers, which reach
    // here only under `is_int32()` / `is_finite()`.
    if crate::symbol::js_is_symbol(index) != 0 {
        return false;
    }
    if !index.is_finite() || index.fract() != 0.0 || index < 0.0 || index > u32::MAX as f64 {
        // Canonical-invalid index: coerce the value for side effects, then
        // drop. Nothing reads the cell after the coercion.
        match admitted {
            TypedArrayOwner::TypedArray(cell) => {
                let _ = crate::typedarray_hook_slots::bigint::coerce_for_kind(cell.kind(), value);
            }
            TypedArrayOwner::Uint8ArrayBuffer(_) => {
                let _ = crate::typedarray_hook_slots::species::to_number(value);
            }
        }
        return true;
    }
    let index = index as u32;
    match admitted {
        // TypedArraySetElement: converts, then bounds-checks the cell as the
        // conversion left it, then stores; an out-of-bounds index still
        // converts for side effects.
        TypedArrayOwner::TypedArray(cell) => {
            crate::typedarray_hook_slots::typed_array_set_element(cell, i64::from(index), value);
            crate::gc::collection_point("typed_array.element_converted");
        }
        TypedArrayOwner::Uint8ArrayBuffer(owner) => {
            if index
                < crate::buffer::js_buffer_length(owner as *const crate::buffer::BufferHeader)
                    as u32
            {
                crate::buffer::js_buffer_set_value(
                    owner as *mut crate::buffer::BufferHeader,
                    index as i32,
                    value,
                );
            } else {
                // In-range integer but past [[ArrayLength]] (out of bounds):
                // still coerce for side effects before dropping the store.
                let _ = crate::typedarray_hook_slots::species::to_number(value);
            }
        }
    }
    true
}

pub(crate) unsafe fn typed_array_get_own_property_value(
    ta: *const TypedArrayHeader,
    key: *const crate::string::StringHeader,
) -> Option<f64> {
    if ta.is_null() || key.is_null() {
        return None;
    }
    let name = string_header_str(key)?;
    let owner = ta as usize;
    typed_array_get_property_value_by_name(owner, name)
}

/// String-key own-property read for an owner whose kind the CALLER already
/// resolved. See [`typed_array_owner_length_for`] (#8116).
unsafe fn typed_array_get_own_property_value_for(
    ta: *const TypedArrayHeader,
    kind: TypedArrayOwnerKind,
    key: *const crate::string::StringHeader,
) -> Option<f64> {
    if ta.is_null() || key.is_null() {
        return None;
    }
    let name = string_header_str(key)?;
    typed_array_get_property_value_by_name_for(ta as usize, kind, name)
}

pub(crate) unsafe fn typed_array_get_property_value_by_name(
    owner: usize,
    name: &str,
) -> Option<f64> {
    let kind = typed_array_owner_kind(owner)?;
    typed_array_get_property_value_by_name_for(owner, kind, name)
}

/// String-key `[[Get]]` for an owner whose kind the CALLER already resolved.
/// See [`typed_array_owner_length_for`] (#8116).
unsafe fn typed_array_get_property_value_by_name_for(
    owner: usize,
    kind: TypedArrayOwnerKind,
    name: &str,
) -> Option<f64> {
    match typed_array_string_key_kind(name, typed_array_owner_length_for(owner, kind)) {
        TypedArrayStringKeyKind::InBoundsIndex(index) => {
            Some(typed_array_owner_get_for(owner, kind, index))
        }
        TypedArrayStringKeyKind::IntegerIndex => Some(f64::from_bits(crate::value::TAG_UNDEFINED)),
        TypedArrayStringKeyKind::Ordinary => {
            let prop = typed_array_own_prop_snapshot(owner, name)?;
            if prop.is_data {
                return Some(prop.value);
            }
            let Some(acc) = crate::object::get_accessor_descriptor(owner, name) else {
                return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
            };
            if acc.get == 0 {
                Some(f64::from_bits(crate::value::TAG_UNDEFINED))
            } else {
                Some(invoke_typed_array_accessor_getter(
                    acc.get,
                    typed_array_value(owner as *const TypedArrayHeader),
                ))
            }
        }
    }
}

/// Integer-indexed [[Get]] for a Buffer holder in the named property walk.
/// Shares typed-array key classification; non-index names keep their ordinary lookup.
pub(crate) unsafe fn byte_buffer_index_get_by_name(owner: usize, name: &str) -> Option<f64> {
    if !crate::buffer::is_byte_indexed_buffer(owner) {
        return None;
    }
    match typed_array_string_key_kind(
        name,
        crate::buffer::js_buffer_length(owner as *const crate::buffer::BufferHeader) as u32,
    ) {
        TypedArrayStringKeyKind::InBoundsIndex(index) => {
            Some(crate::buffer::js_buffer_index_get_value(
                owner as *const crate::buffer::BufferHeader,
                index as i32,
            ))
        }
        TypedArrayStringKeyKind::IntegerIndex => Some(f64::from_bits(crate::value::TAG_UNDEFINED)),
        TypedArrayStringKeyKind::Ordinary => None,
    }
}

pub(crate) unsafe fn typed_array_get_numeric_index(owner: usize, index: f64) -> Option<f64> {
    let kind = typed_array_owner_kind(owner)?;
    Some(typed_array_get_numeric_index_for(owner, kind, index))
}

/// IntegerIndexedExotic `[[Get]]` for an owner whose kind the CALLER already
/// resolved. See [`typed_array_owner_length_for`] (#8116).
unsafe fn typed_array_get_numeric_index_for(
    owner: usize,
    kind: TypedArrayOwnerKind,
    index: f64,
) -> f64 {
    if !index.is_finite() || index.fract() != 0.0 || index < 0.0 || index > u32::MAX as f64 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let index = index as u32;
    // The common typed-array accessor validates NativeArena liveness before
    // bounds. A disposed view has length zero; a duplicate bounds check here
    // would hide its disposal error by returning undefined.
    #[cfg(test)]
    let use_unvalidated_bounds = crate::buffer::bytes::b4_sabotage("native_bounds");
    #[cfg(not(test))]
    let use_unvalidated_bounds = false;
    if matches!(kind, TypedArrayOwnerKind::TypedArray) && !use_unvalidated_bounds {
        return typed_array_owner_get_for(owner, kind, index);
    }
    if index < typed_array_owner_length_for(owner, kind) {
        typed_array_owner_get_for(owner, kind, index)
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    }
}

pub(crate) unsafe fn typed_array_index_get_dynamic(owner_bits: usize, key: f64) -> f64 {
    let resolved = typed_array_addr_from_value(f64::from_bits(owner_bits as u64))
        .and_then(|owner| typed_array_owner_kind(owner).map(|kind| (owner, kind)));
    let (owner, kind) = match resolved {
        Some(pair) => pair,
        None => {
            // A host-heap byte owner is no owned typed array: its integer-
            // indexed [[Get]] and expandos answer from its native graph.
            #[cfg(feature = "native-host-objects")]
            {
                let receiver = crate::value::js_nanbox_pointer(
                    (owner_bits & crate::value::POINTER_MASK as usize) as i64,
                );
                if let Some(value) =
                    crate::object::global_this::host_binary_intrinsics::get_property(
                        receiver, key, receiver,
                    )
                {
                    return value;
                }
            }
            // #5989: a `u8.subarray(...)` / `u8.slice(...)` of a
            // BufferHeader-backed Uint8Array returns another
            // (uint8array-marked) BUFFER, which the typed-array registry gate
            // above doesn't know — a statically-typed `r[i]` on such a value
            // silently read `undefined` (react-server-dom's flight row parser
            // walks exactly these chunk views). Route buffer receivers through
            // the generic dynamic index path, which handles BufferHeader
            // indexing (numeric, string, and symbol keys) correctly.
            let addr = owner_bits & crate::value::POINTER_MASK as usize;
            if addr != 0 && crate::buffer::is_registered_buffer(addr) {
                return crate::value::js_dyn_index_get(
                    crate::value::js_nanbox_pointer(addr as i64),
                    key,
                );
            }
            // #8100: the variable-key twin of the `js_typed_array_get` bug.
            // Codegen emits this helper for a reassigned local whose DECLARED
            // type is a typed array, so the receiver is routinely a plain
            // array/object. Classify the raw address and take the ordinary `[[Get]]`
            // when it is not a typed array. No recursion: `js_dyn_index_get`
            // re-enters this function only when `lookup_typed_array_kind`
            // succeeds, which is precisely the case
            // `classify_element_read_receiver` keeps on the typed path.
            match crate::typedarray_hook_slots::classify_element_read_receiver(owner_bits as u64) {
                crate::typedarray_hook_slots::ElementReadReceiver::Ordinary(receiver) => {
                    return crate::value::js_dyn_index_get(receiver, key);
                }
                // #8116: the two receiver gates are NOT the same predicate.
                // `classify_element_read_receiver` also accepts a
                // `GC_TYPE_TYPED_ARRAY` / `GC_TYPE_NATIVE_TYPED_VIEW` managed
                // header, on purpose, so that "a lookup failure can only cost
                // the diversion, never the element read" — while
                // `typed_array_addr_from_value` gates on
                // `typed_array_owner_kind`, i.e. the registry alone. Where they
                // disagree this arm must not answer `undefined`: the two READ helpers would contradict
                // each other on the same receiver, `js_typed_array_get` (constant index) reading the
                // element and `js_typed_array_index_get_dynamic` (runtime key) not.
                // Codegen picks between them on nothing but whether the key is
                // a proven integer. Resolve the classifier's answer into an
                // owner and run the same key logic instead.
                //
                // REACHABILITY (2026-08-15, #8116): no TypeScript-level
                // construction of the disagreeing receiver is known. Every
                // `GC_TYPE_TYPED_ARRAY` / `GC_TYPE_NATIVE_TYPED_VIEW`
                // allocation registers before it is returned
                // (`typedarray::typed_array_alloc`,
                // `native_arena::js_native_arena_view`), the only
                // unregistrations outside tests are GC finalizers for a
                // provably dead object, and a typed array cannot cross a
                // thread boundary (`thread::unsupported_transfer_type_name`).
                // So a live disagreement means a dangling pointer to a
                // collected typed array — the #7154 class — where `undefined`
                // was never the interesting part. This arm is therefore
                // consistency, not a repair: it cannot regress a reachable
                // read, and `element_read_receiver_tests.rs` pins it against a
                // receiver built in exactly that state.
                crate::typedarray_hook_slots::ElementReadReceiver::TypedArray(cell) => {
                    (cell.addr(), TypedArrayOwnerKind::TypedArray)
                }
                crate::typedarray_hook_slots::ElementReadReceiver::Absent => {
                    return f64::from_bits(crate::value::TAG_UNDEFINED);
                }
            }
        }
    };
    // A Symbol key is never an integer-indexed element — read it from the symbol
    // side table, exactly as the ordinary `obj[sym]` path does. Without this a
    // symbol coerces to a numeric index (NaN → undefined) and a previously
    // stored `ta[sym]` reads back `undefined` (test262 TypedArray symbol-key
    // internals, #5735).
    if crate::symbol::js_is_symbol(key) != 0 {
        return crate::symbol::js_object_get_symbol_property(
            crate::value::js_nanbox_pointer(owner as i64),
            key,
        );
    }
    let jsval = crate::value::JSValue::from_bits(key.to_bits());
    if jsval.is_string() || jsval.is_short_string() {
        let key_ptr =
            crate::value::js_get_string_pointer_unified(key) as *const crate::string::StringHeader;
        if key_ptr.is_null() {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        if let Some(value) =
            typed_array_get_own_property_value_for(owner as *const TypedArrayHeader, kind, key_ptr)
        {
            return value;
        }
        return crate::object::js_object_get_field_by_name_f64(
            owner as *const crate::object::ObjectHeader,
            key_ptr,
        );
    }
    if !jsval.is_number() {
        // `undefined`, `null`, a boolean, an object or a BigInt: ToPropertyKey
        // first. `ta[undefined]` reads the ordinary property "undefined", and
        // `ta[1n]` the element at "1", so the key takes the string dispatch
        // above.
        return typed_array_index_get_dynamic(owner_bits, property_key_string(key));
    }
    if key.is_finite() {
        return typed_array_get_numeric_index_for(owner, kind, key);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// ToPropertyKey for a non-Symbol, non-string key, as a NaN-boxed string.
/// May run a user `toString` and allocate.
unsafe fn property_key_string(key: f64) -> f64 {
    let key_ptr = crate::builtins::js_string_coerce(key);
    crate::value::js_nanbox_string(key_ptr as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_index_set_dynamic(
    ta: *mut TypedArrayHeader,
    key: f64,
    value: f64,
) -> f64 {
    let Some(owner) = typed_array_addr_from_value(f64::from_bits(ta as u64)) else {
        // #5989: BufferHeader-backed receivers (subarray/slice results) —
        // mirror the get-side fallback so statically-typed `r[i] = v`
        // stores aren't silently dropped.
        let addr = (ta as usize) & crate::value::POINTER_MASK as usize;
        if addr != 0 && crate::buffer::is_registered_buffer(addr) {
            return crate::value::js_dyn_index_set(
                crate::value::js_nanbox_pointer(addr as i64),
                key,
                value,
            );
        }
        return value;
    };
    set_dynamic(owner, key, value, 0)
}

/// The owner has already been admitted. Keep strictness through ToPropertyKey
/// and OrdinarySet, including when a key converts to a Symbol.
pub(crate) fn set_dynamic(owner: usize, key: f64, value: f64, strict: i32) -> f64 {
    if !crate::value::JSValue::from_bits(key.to_bits()).is_number() {
        let receiver = crate::value::js_nanbox_pointer(owner as i64);
        return crate::object::property_ops::js_put_value_set(
            receiver, key, value, receiver, strict,
        );
    }
    store_keeping_value(value, |value| {
        typed_array_set_number_key(owner, key, value());
    })
}

/// Run `store`, which reads the value through its argument, and return the
/// value: the store's key and value conversions run user code that can
/// collect, so a heap value is rooted across them and re-read after (the
/// typed array itself never moves). A Number needs no root.
pub(crate) fn store_keeping_value(value: f64, store: impl FnOnce(&dyn Fn() -> f64)) -> f64 {
    if crate::value::JSValue::from_bits(value.to_bits()).is_number() {
        store(&|| value);
        return value;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(value);
    store(&|| handle.get_nanbox_f64());
    handle.get_nanbox_f64()
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_ARRAY_INDEX_SET_DYNAMIC: extern "C" fn(
    *mut TypedArrayHeader,
    f64,
    f64,
) -> f64 = js_typed_array_index_set_dynamic;

pub(crate) unsafe fn typed_array_has_own_property(
    ta: *const TypedArrayHeader,
    key: *const crate::string::StringHeader,
) -> bool {
    if ta.is_null() || key.is_null() {
        return false;
    }
    let Some(name) = string_header_str(key) else {
        return false;
    };
    let owner = ta as usize;
    match typed_array_string_key_kind(name, typed_array_owner_length(owner)) {
        TypedArrayStringKeyKind::InBoundsIndex(_) => true,
        TypedArrayStringKeyKind::IntegerIndex => false,
        TypedArrayStringKeyKind::Ordinary => typed_array_has_ordinary_own_prop(owner, name),
    }
}

/// Full `[[HasProperty]]` for a TypedArray (`key in ta`): a canonical numeric
/// index resolves by bounds only (never the prototype chain), while an
/// ordinary key falls back to OrdinaryHasProperty — own expandos, then the
/// `[[Prototype]]` chain (`%TypedArray%.prototype` methods/accessors, the
/// per-kind prototype, then `Object.prototype`).
pub(crate) unsafe fn typed_array_has_property(
    ta: *const TypedArrayHeader,
    key: *const crate::string::StringHeader,
) -> bool {
    if ta.is_null() || key.is_null() {
        return false;
    }
    let Some(name) = string_header_str(key) else {
        return false;
    };
    let owner = ta as usize;
    match typed_array_string_key_kind(name, typed_array_owner_length(owner)) {
        TypedArrayStringKeyKind::InBoundsIndex(_) => true,
        TypedArrayStringKeyKind::IntegerIndex => false,
        TypedArrayStringKeyKind::Ordinary => {
            typed_array_has_ordinary_own_prop(owner, name)
                || typed_array_prototype_chain_has(owner, name)
        }
    }
}

/// Would an ordinary string key resolve somewhere on a typed array's
/// `[[Prototype]]` chain? Checks the shared `%TypedArray%.prototype` intrinsic
/// object (spec methods + the reflectable accessors), the per-kind prototype
/// object (`Float64Array.prototype` — `constructor` and any user patches),
/// and finally `Object.prototype` (its universal methods + user expandos).
pub(crate) unsafe fn typed_array_prototype_chain_has(owner: usize, name: &str) -> bool {
    #[cfg(feature = "native-host-objects")]
    if let Some(found) = crate::object::global_this::host_binary_intrinsics::prototype_has(
        crate::value::js_nanbox_pointer(owner as i64),
        name,
    ) {
        return found;
    }
    // Build the shared `%TypedArray%.prototype` intrinsic if it hasn't been yet,
    // so the membership check doesn't depend on a registered typed array having
    // been created first (#6164 — otherwise the result was creation-order
    // dependent, and buffer-backed `Uint8Array` never populated it).
    let _ = crate::object::ensure_typed_array_intrinsic();
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    // %TypedArray%.prototype intrinsic.
    let intrinsic = crate::object::typed_array_intrinsic_proto_ptr();
    if !intrinsic.is_null() {
        if crate::object::own_key_present(intrinsic, key) {
            return true;
        }
        if crate::object::get_accessor_descriptor(intrinsic as usize, name).is_some() {
            return true;
        }
    }
    // Per-kind prototype object (constructor, user patches).
    if name == "constructor" {
        return true;
    }
    if let Some(kind) = typed_array_owner_kind_id(owner) {
        let proto = crate::object::builtin_prototype_value(
            crate::typedarray_hook_slots::name_for_kind(kind),
        );
        {
            let proto_raw = crate::value::js_nanbox_get_pointer(proto) as usize;
            if proto_raw >= 0x10000 {
                if crate::object::own_key_present(
                    proto_raw as *mut crate::object::ObjectHeader,
                    key,
                ) {
                    return true;
                }
                if crate::object::get_accessor_descriptor(proto_raw, name).is_some() {
                    return true;
                }
            }
        }
    }
    // Object.prototype: universal methods plus user expandos.
    if matches!(
        name,
        "toString"
            | "toLocaleString"
            | "valueOf"
            | "hasOwnProperty"
            | "isPrototypeOf"
            | "propertyIsEnumerable"
            | "__proto__"
    ) {
        return true;
    }
    let obj_proto = crate::object::builtin_prototype_value("Object");
    let obj_proto_raw = crate::value::js_nanbox_get_pointer(obj_proto) as usize;
    if obj_proto_raw >= 0x10000 {
        if crate::object::own_key_present(obj_proto_raw as *mut crate::object::ObjectHeader, key) {
            return true;
        }
        if crate::object::get_accessor_descriptor(obj_proto_raw, name).is_some() {
            return true;
        }
    }
    false
}

/// The element kind for a TypedArray owner address (`None` for the
/// `BufferHeader`-backed `Uint8Array` representation).
fn typed_array_owner_kind_id(owner: usize) -> Option<u8> {
    lookup_typed_array_kind(owner)
}

/// Classify a string key against a typed array's CanonicalNumericIndexString
/// rule: `Some(true)` = valid in-bounds integer index, `Some(false)` =
/// canonical numeric index that is NOT a valid index (out of bounds, `-1`,
/// `1.5`, `-0`, …), `None` = ordinary key. Used by the exotic `[[Set]]`
/// interception (a canonical index never consults the prototype chain).
pub(crate) fn typed_array_canonical_index_validity(owner: usize, name: &str) -> Option<bool> {
    let len = unsafe { typed_array_owner_length(owner) };
    match typed_array_string_key_kind(name, len) {
        TypedArrayStringKeyKind::InBoundsIndex(_) => Some(true),
        TypedArrayStringKeyKind::IntegerIndex => Some(false),
        TypedArrayStringKeyKind::Ordinary => None,
    }
}

/// Access uses the common cell header and current owner storage. Any derived
/// data address is consumed without collection, or retained with its owner.
#[derive(Clone, Copy)]
pub(crate) enum TypedArrayOwnSetDescriptor {
    /// Data property present with the given writability.
    Data { writable: bool },
    /// Accessor property; `setter_bits` == 0 means setter-less (rejects).
    Accessor { setter_bits: u64 },
}

/// Probe the own set-descriptor for an ordinary string key on a typed array.
/// Returns `None` when the key names no own expando property (the caller then
/// falls to CreateDataProperty on the receiver). Index/canonical-index keys are
/// never ordinary properties, so they also return `None` here.
pub(crate) fn typed_array_own_set_descriptor(
    owner: usize,
    name: &str,
) -> Option<TypedArrayOwnSetDescriptor> {
    if typed_array_canonical_index_validity(owner, name).is_some() {
        // Index / canonical-index keys are never ordinary expando properties.
        return None;
    }
    if let Some(acc) = crate::object::get_accessor_descriptor(owner, name) {
        return Some(TypedArrayOwnSetDescriptor::Accessor {
            setter_bits: acc.set,
        });
    }
    if typed_array_has_ordinary_own_prop(owner, name) {
        let writable = crate::object::get_property_attrs(owner, name)
            .map(|attrs| attrs.writable())
            .unwrap_or(true);
        return Some(TypedArrayOwnSetDescriptor::Data { writable });
    }
    None
}

/// `OrdinaryToPrimitive(O, number)` own-expando probe for a typed array used
/// as a *coercion source*: a patched own `valueOf`/`toString` (stored in the
/// typed-array own-props side table, invisible to the generic object helpers)
/// runs with `this` = the view, propagating abrupt completions. Returns
/// `Some(primitive)` when a patched method produced a non-object; `None` when
/// no own patch applies (caller falls back to its default coercion).
pub(crate) unsafe fn typed_array_own_to_primitive_number(owner: usize, value: f64) -> Option<f64> {
    // `valueOf` can drop the last reference to the array `toString` is read from.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let mut non_primitive_calls = 0u8;
    for name in ["valueOf", "toString"] {
        let Some(m) = typed_array_get_property_value_by_name(owner, name) else {
            continue;
        };
        let mbits = m.to_bits();
        if (mbits >> 48) != 0x7FFD
            || !crate::closure::is_closure_ptr((mbits & crate::value::POINTER_MASK) as usize)
        {
            continue;
        }
        let bound = crate::closure::clone_closure_rebind_this(mbits, value.get_nanbox_f64());
        let r = crate::closure::js_native_call_value(
            f64::from_bits(bound),
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        );
        let rb = r.to_bits();
        let is_object = (rb >> 48) == 0x7FFD
            && crate::symbol::js_is_symbol(r) == 0
            && (rb & crate::value::POINTER_MASK) >= 0x10000;
        if !is_object {
            return Some(r);
        }
        non_primitive_calls += 1;
    }
    if non_primitive_calls >= 2 {
        let msg = b"Cannot convert object to primitive value";
        let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(s));
    }
    None
}

pub(crate) unsafe fn typed_array_property_is_enumerable(
    ta: *const TypedArrayHeader,
    key: *const crate::string::StringHeader,
) -> bool {
    if ta.is_null() || key.is_null() {
        return false;
    }
    let Some(name) = string_header_str(key) else {
        return false;
    };
    let owner = ta as usize;
    match typed_array_string_key_kind(name, typed_array_owner_length(owner)) {
        TypedArrayStringKeyKind::InBoundsIndex(_) => true,
        TypedArrayStringKeyKind::IntegerIndex => false,
        TypedArrayStringKeyKind::Ordinary => {
            if !typed_array_has_ordinary_own_prop(owner, name) {
                return false;
            }
            crate::object::get_property_attrs(owner, name)
                .map(|attrs| attrs.enumerable())
                .unwrap_or(true)
        }
    }
}

fn typed_array_non_index_keys(owner: usize, enumerable_only: bool) -> Vec<String> {
    crate::buffer::buffer_own_prop_names(owner)
        .into_iter()
        .filter(|key| {
            !enumerable_only
                || crate::object::get_property_attrs(owner, key).is_none_or(|a| a.enumerable())
        })
        .collect()
}

/// The enumerable property names of `owner` that name no element.
pub(crate) unsafe fn named_keys(owner: usize) -> *mut ArrayHeader {
    let names = typed_array_non_index_keys(owner, true);
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_raw_mut_ptr(crate::array::js_array_alloc(names.len() as u32));
    for name in names {
        crate::object::push_name(&result, name.as_bytes());
    }
    crate::value::js_nanbox_get_pointer(crate::object::names_value(&result)) as *mut ArrayHeader
}

pub(crate) unsafe fn typed_array_own_property_names(
    ta: *const TypedArrayHeader,
    enumerable_only: bool,
) -> *mut ArrayHeader {
    if ta.is_null() {
        return crate::array::js_array_alloc(0);
    }
    let owner = ta as usize;
    let len = typed_array_owner_length(owner);
    let names = typed_array_non_index_keys(owner, enumerable_only);
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_raw_mut_ptr(crate::array::js_array_alloc(
        len.saturating_add(names.len() as u32),
    ));
    for i in 0..len {
        crate::object::push_name(&result, i.to_string().as_bytes());
    }
    for name in names {
        crate::object::push_name(&result, name.as_bytes());
    }
    crate::value::js_nanbox_get_pointer(crate::object::names_value(&result)) as *mut ArrayHeader
}

pub(crate) unsafe fn typed_array_own_enumerable_values(
    ta: *const TypedArrayHeader,
) -> *mut ArrayHeader {
    typed_array_enumerate(ta, Enumeration::Values)
}

pub(crate) unsafe fn typed_array_own_enumerable_entries(
    ta: *const TypedArrayHeader,
) -> *mut ArrayHeader {
    typed_array_enumerate(ta, Enumeration::Entries)
}

/// The elements, then the enumerable named properties. A birth or a getter can
/// move the result, the pairs and the receiver, so each is read from its root.
unsafe fn typed_array_enumerate(
    ta: *const TypedArrayHeader,
    kind: Enumeration,
) -> *mut ArrayHeader {
    if ta.is_null() {
        return crate::array::js_array_alloc(0);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(ta as i64));
    let owner = || crate::value::js_nanbox_get_pointer(receiver.get_nanbox_f64()) as usize;
    let len = typed_array_owner_length(owner());
    let owner_kind = typed_array_owner_kind(owner());
    let element = |i| match owner_kind {
        Some(kind) => typed_array_owner_get_for(owner(), kind, i),
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    };
    let names = typed_array_non_index_keys(owner(), true);
    let result = scope.root_raw_mut_ptr(crate::array::js_array_alloc(
        len.saturating_add(names.len() as u32),
    ));
    let key = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    let value = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    for i in 0..len {
        if matches!(kind, Enumeration::Values) {
            // The result has room for every element: its push does not collect.
            let element = element(i);
            result.with_mut_ptr(|result| crate::array::js_array_push_f64(result, element));
            continue;
        }
        let name = i.to_string();
        let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        key.set_nanbox_f64(crate::value::js_nanbox_string(name as i64));
        value.set_nanbox_f64(element(i));
        push_enumerated(&result, &key, &value, kind);
    }
    if !names.is_empty() {
        let names = scope.root_nanbox_f64(crate::object::descriptors::names_array(&names));
        push_enumerable(&result, &receiver, &names, kind);
    }
    result.with_mut_ptr(|result| result)
}

pub(crate) unsafe fn typed_array_get_own_property_descriptor(
    ta: *const TypedArrayHeader,
    key: *const crate::string::StringHeader,
) -> f64 {
    if ta.is_null() || key.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let Some(name) = string_header_str(key) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let owner = ta as usize;
    match typed_array_string_key_kind(name, typed_array_owner_length(owner)) {
        TypedArrayStringKeyKind::InBoundsIndex(index) => crate::object::build_data_descriptor(
            typed_array_owner_get(owner, index),
            true,
            true,
            true,
        ),
        TypedArrayStringKeyKind::IntegerIndex => f64::from_bits(crate::value::TAG_UNDEFINED),
        TypedArrayStringKeyKind::Ordinary => {
            let Some(prop) = typed_array_own_prop_snapshot(owner, name) else {
                return f64::from_bits(crate::value::TAG_UNDEFINED);
            };
            let attrs = crate::object::get_property_attrs(owner, name)
                .unwrap_or(crate::object::PropertyAttrs::new(prop.is_data, true, true));
            if !prop.is_data
                && let Some(acc) = crate::object::get_accessor_descriptor(owner, name)
            {
                let get = if acc.get == 0 {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                } else {
                    f64::from_bits(acc.get)
                };
                let set = if acc.set == 0 {
                    f64::from_bits(crate::value::TAG_UNDEFINED)
                } else {
                    f64::from_bits(acc.set)
                };
                return crate::object::build_accessor_descriptor(
                    get,
                    set,
                    attrs.enumerable(),
                    attrs.configurable(),
                );
            }
            crate::object::build_data_descriptor(
                prop.value,
                attrs.writable(),
                attrs.enumerable(),
                attrs.configurable(),
            )
        }
    }
}

pub(crate) unsafe fn typed_array_delete_own_property(
    ta: *mut TypedArrayHeader,
    key: *const crate::string::StringHeader,
) -> i32 {
    if ta.is_null() || key.is_null() {
        return 1;
    }
    let Some(name) = string_header_str(key) else {
        return 1;
    };
    let owner = ta as usize;
    match typed_array_string_key_kind(name, typed_array_owner_length(owner)) {
        TypedArrayStringKeyKind::InBoundsIndex(_) => 0,
        TypedArrayStringKeyKind::IntegerIndex => 1,
        TypedArrayStringKeyKind::Ordinary => {
            if !typed_array_has_ordinary_own_prop(owner, name) {
                return 1;
            }
            if let Some(attrs) = crate::object::get_property_attrs(owner, name)
                && !attrs.configurable()
            {
                return 0;
            }
            remove_typed_array_own_prop(owner, name);
            crate::object::clear_accessor_descriptor(owner, name);
            crate::object::clear_property_attrs(owner, name);
            1
        }
    }
}

#[cfg(test)]
#[path = "typedarray_props_tests.rs"]
mod tests;
