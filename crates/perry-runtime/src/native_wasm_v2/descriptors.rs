//! Actual JS descriptor/coercion protocol; engine allocation and capability
//! policy remain with constructors. Known GC-reference types are never silently
//! reinterpreted as externref, and no backend work happens in these parsers.
use crate::{
    gc::RuntimeHandleScope, object::global_this::host_language_intrinsics as language,
    value::JSValue,
};
use perry_abi::wasm_host::{
    WASM_VAL_KIND_F32, WASM_VAL_KIND_F64, WASM_VAL_KIND_I32, WASM_VAL_KIND_I64,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AddressType {
    I32,
    I64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    pub initial: u64,
    pub maximum: Option<u64>,
    pub shared: bool,
    pub address: AddressType,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RefType {
    Func,
    Extern,
    Eq,
    I31,
    Any,
    Struct,
    Array,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Table {
    pub limits: Limits,
    pub element: RefType,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ValueType {
    I32,
    I64,
    F32,
    F64,
    ExternRef,
    FuncRef,
    EqRef,
    I31Ref,
    AnyRef,
    StructRef,
    ArrayRef,
    ExnRef,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Global {
    pub value_type: ValueType,
    pub mutable: bool,
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum WireValue {
    Numeric {
        kind: u8,
        bits: u64,
    },
    Extern(f64),
    /// Candidate only: caller must validate a genuine owned Wasm function brand.
    Func(f64),
    NullFunc,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnsupportedValueType(pub ValueType);
#[derive(Clone, Copy)]
enum Keyword {
    I32,
    I64,
    F32,
    F64,
    Extern,
    Func,
    Eq,
    I31,
    Any,
    Struct,
    Array,
    Exn,
    V128,
    Other,
}
fn fail(message: &[u8]) -> ! {
    crate::object::throw_object_type_error(message)
}
fn range(message: &[u8]) -> ! {
    let scope = RuntimeHandleScope::new();
    let text = scope.root_string_ptr(crate::string::js_string_from_bytes(
        message.as_ptr(),
        message.len() as u32,
    ));
    let error =
        scope.root_raw_mut_ptr(text.with_mut_ptr(|text| {
            crate::error::js_error_new_with_name_message(b"RangeError", text)
        }));
    crate::exception::throw_open(
        error.with_mut_ptr::<u8, _>(|error| crate::value::js_nanbox_pointer(error as i64)),
    )
}
fn object(value: f64) -> bool {
    crate::builtins::arithmetic::js_value_is_object(value)
        || crate::object::class_ref_id(value).is_some()
}
fn require_descriptor(value: f64) {
    if !object(value) {
        fail(b"WebAssembly constructor requires an object descriptor")
    }
}
fn named(value: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ));
    crate::proxy::js_reflect_get_with_explicit_receiver(
        value.get_nanbox_f64(),
        key.with_const_ptr::<crate::StringHeader, _>(|key| {
            crate::value::js_nanbox_string(key as i64)
        }),
        value.get_nanbox_f64(),
    )
}
fn keyword(value: f64) -> Keyword {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let primitive = scope.root_nanbox_f64(language::to_primitive(value.get_nanbox_f64(), "string"));
    crate::builtins::reject_symbol_to_string(primitive.get_nanbox_f64());
    let string = scope.root_string_ptr(crate::builtins::js_string_coerce(
        primitive.get_nanbox_f64(),
    ));
    // Match bytes rather than fabricating a UTF-8 str from arbitrary WTF-8.
    unsafe {
        string.with_string_bytes(|bytes| match bytes {
            b"i32" => Keyword::I32,
            b"i64" => Keyword::I64,
            b"f32" => Keyword::F32,
            b"f64" => Keyword::F64,
            b"externref" => Keyword::Extern,
            b"anyfunc" => Keyword::Func,
            b"eqref" => Keyword::Eq,
            b"i31ref" => Keyword::I31,
            b"anyref" => Keyword::Any,
            b"structref" => Keyword::Struct,
            b"arrayref" => Keyword::Array,
            b"exnref" => Keyword::Exn,
            b"v128" => Keyword::V128,
            _ => Keyword::Other,
        })
    }
}
fn address(descriptor: f64) -> AddressType {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(named(descriptor, "address"));
    if value.get_nanbox_u64() == crate::value::TAG_UNDEFINED {
        return AddressType::I32;
    }
    match keyword(value.get_nanbox_f64()) {
        Keyword::I32 => AddressType::I32,
        Keyword::I64 => AddressType::I64,
        _ => fail(b"Unknown WebAssembly address type; expected i32 or i64"),
    }
}
fn bigint(value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    // Enter the current native ToPrimitive provider exactly once before using
    // the existing complete primitive ToBigInt/string parser.
    let primitive = scope.root_nanbox_f64(language::to_primitive(value.get_nanbox_f64(), "number"));
    crate::typedarray::bigint::to_bigint_for_store(primitive.get_nanbox_f64())
}
fn nonnegative_u64(limbs: &[u64]) -> Option<u64> {
    if limbs.last().is_some_and(|word| word >> 63 != 0)
        || limbs.iter().skip(1).any(|word| *word != 0)
    {
        None
    } else {
        Some(limbs.first().copied().unwrap_or(0))
    }
}
/// WebAssembly AddressValueToU64, not ECMAScript's NaN-to-zero ToIndex.
/// I32 rejects non-finite, negative (even -0.9), and >u32::MAX before truncation;
/// I64 performs real ToBigInt then a LOSSLESS unsigned64 range check.
pub(crate) fn to_index(value: f64, address: AddressType) -> u64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    match address {
        AddressType::I32 => {
            let number = language::to_number(value.get_nanbox_f64(), false);
            if !number.is_finite() || number < 0.0 || number > u32::MAX as f64 {
                fail(b"WebAssembly address value must be a non-negative finite unsigned32 number")
            }
            number as u64
        }
        AddressType::I64 => {
            let integer = scope.root_nanbox_f64(bigint(value.get_nanbox_f64()));
            let pointer = JSValue::from_bits(integer.get_nanbox_u64()).as_bigint_ptr();
            match nonnegative_u64(unsafe { crate::bigint::BigIntHeader::all_limbs(pointer) }) {
                Some(value) => value,
                None => fail(b"WebAssembly address value must be in unsigned64 range"),
            }
        }
    }
}
fn bounded(value: f64, address: AddressType, lower: u64, upper: u64) -> u64 {
    let value = to_index(value, address);
    if value < lower || value > upper {
        range(b"WebAssembly descriptor limit is outside supported bounds")
    }
    value
}
fn initial(descriptor: f64, address: AddressType, upper: u64) -> u64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(named(descriptor, "initial"));
    if value.get_nanbox_u64() == crate::value::TAG_UNDEFINED {
        fail(b"WebAssembly descriptor property initial is required")
    }
    bounded(value.get_nanbox_f64(), address, 0, upper)
}
fn maximum(descriptor: f64, address: AddressType, initial: u64, upper: u64) -> Option<u64> {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(named(descriptor, "maximum"));
    if value.get_nanbox_u64() == crate::value::TAG_UNDEFINED {
        None
    } else {
        Some(bounded(value.get_nanbox_f64(), address, initial, upper))
    }
}
pub(crate) fn memory(value: f64) -> Limits {
    memory_with_max_pages(value, |address| match address {
        AddressType::I32 => 65536,
        AddressType::I64 => 1u64 << 48,
    })
}
/// Supply the real backend's pure address-specific ceiling so an invalid
/// initial fails BEFORE maximum/shared getters. Never hardcode Node's engine cap.
pub(crate) fn memory_with_max_pages(
    value: f64,
    max_pages: impl FnOnce(AddressType) -> u64,
) -> Limits {
    require_descriptor(value);
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let address = address(value.get_nanbox_f64());
    let upper = max_pages(address).min(match address {
        AddressType::I32 => 65536,
        AddressType::I64 => 1u64 << 48,
    });
    let initial = initial(value.get_nanbox_f64(), address, upper);
    let maximum = maximum(value.get_nanbox_f64(), address, initial, upper);
    let shared = scope.root_nanbox_f64(named(value.get_nanbox_f64(), "shared"));
    let shared = crate::value::js_is_truthy(shared.get_nanbox_f64()) != 0;
    if shared && maximum.is_none() {
        fail(b"Shared WebAssembly memory requires a maximum")
    }
    Limits {
        initial,
        maximum,
        shared,
        address,
    }
}
pub(crate) fn table(value: f64) -> Table {
    table_with_max_elements(value, |address| match address {
        AddressType::I32 => u32::MAX as u64,
        AddressType::I64 => u64::MAX,
    })
}
pub(crate) fn table_with_max_elements(
    value: f64,
    max_elements: impl FnOnce(AddressType) -> u64,
) -> Table {
    require_descriptor(value);
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let name = scope.root_nanbox_f64(named(value.get_nanbox_f64(), "element"));
    let element = match keyword(name.get_nanbox_f64()) {
        Keyword::Func => RefType::Func,
        Keyword::Extern => RefType::Extern,
        Keyword::Eq => RefType::Eq,
        Keyword::I31 => RefType::I31,
        Keyword::Any => RefType::Any,
        Keyword::Struct => RefType::Struct,
        Keyword::Array => RefType::Array,
        _ => fail(b"WebAssembly Table element must be a reference type"),
    };
    let address = address(value.get_nanbox_f64());
    let upper = max_elements(address).min(match address {
        AddressType::I32 => u32::MAX as u64,
        AddressType::I64 => u64::MAX,
    });
    let initial = initial(value.get_nanbox_f64(), address, upper);
    let maximum = maximum(value.get_nanbox_f64(), address, initial, upper);
    Table {
        element,
        limits: Limits {
            initial,
            maximum,
            shared: false,
            address,
        },
    }
}
pub(crate) fn global(value: f64) -> Global {
    require_descriptor(value);
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let mutable = scope.root_nanbox_f64(named(value.get_nanbox_f64(), "mutable"));
    let mutable = crate::value::js_is_truthy(mutable.get_nanbox_f64()) != 0;
    let name = scope.root_nanbox_f64(named(value.get_nanbox_f64(), "value"));
    let value_type = match keyword(name.get_nanbox_f64()) {
        Keyword::I32 => ValueType::I32,
        Keyword::I64 => ValueType::I64,
        Keyword::F32 => ValueType::F32,
        Keyword::F64 => ValueType::F64,
        Keyword::Extern => ValueType::ExternRef,
        Keyword::Func => ValueType::FuncRef,
        Keyword::Eq => ValueType::EqRef,
        Keyword::I31 => ValueType::I31Ref,
        Keyword::Any => ValueType::AnyRef,
        Keyword::Struct => ValueType::StructRef,
        Keyword::Array => ValueType::ArrayRef,
        Keyword::Exn => ValueType::ExnRef,
        Keyword::V128 => fail(b"WebAssembly v128 Global cannot be created in JavaScript"),
        _ => fail(b"WebAssembly Global value must be a WebAssembly type"),
    };
    Global {
        value_type,
        mutable,
    }
}
fn i32_bits(number: f64) -> u64 {
    if !number.is_finite() || number == 0.0 {
        0
    } else {
        number.trunc().rem_euclid(4294967296.0) as u32 as u64
    }
}
/// Caller must distinguish a missing Global initializer from an explicit one
/// and apply the proper default BEFORE this conversion. Returned Extern/Func
/// candidates must be rooted immediately before any further managed allocation.
pub(crate) fn to_value(value: f64, ty: ValueType) -> Result<WireValue, UnsupportedValueType> {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    Ok(match ty {
        ValueType::I32 => WireValue::Numeric {
            kind: WASM_VAL_KIND_I32,
            bits: i32_bits(language::to_number(value.get_nanbox_f64(), false)),
        },
        ValueType::I64 => {
            let integer = scope.root_nanbox_f64(bigint(value.get_nanbox_f64()));
            let pointer = JSValue::from_bits(integer.get_nanbox_u64()).as_bigint_ptr();
            let bits = unsafe { crate::bigint::BigIntHeader::all_limbs(pointer) }
                .first()
                .copied()
                .unwrap_or(0);
            WireValue::Numeric {
                kind: WASM_VAL_KIND_I64,
                bits,
            }
        }
        ValueType::F32 => WireValue::Numeric {
            kind: WASM_VAL_KIND_F32,
            bits: (language::to_number(value.get_nanbox_f64(), false) as f32).to_bits() as u64,
        },
        ValueType::F64 => WireValue::Numeric {
            kind: WASM_VAL_KIND_F64,
            bits: language::to_number(value.get_nanbox_f64(), false).to_bits(),
        },
        ValueType::ExternRef => WireValue::Extern(value.get_nanbox_f64()),
        ValueType::FuncRef => {
            if value.get_nanbox_u64() == crate::value::TAG_NULL {
                WireValue::NullFunc
            } else {
                WireValue::Func(value.get_nanbox_f64())
            }
        }
        unsupported => return Err(UnsupportedValueType(unsupported)),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wasm_descriptor_u64_range_is_lossless_not_modulo() {
        assert_eq!(nonnegative_u64(&[u64::MAX, 0]), Some(u64::MAX));
        assert_eq!(nonnegative_u64(&[u64::MAX]), None);
        assert_eq!(nonnegative_u64(&[0, 1]), None);
        assert_eq!(nonnegative_u64(&[0]), Some(0));
    }
    #[test]
    fn wasm_global_i32_conversion_wraps_without_saturating() {
        assert_eq!(i32_bits(4294967297.0), 1);
        assert_eq!(i32_bits(-4294967297.0), u32::MAX as u64);
        assert_eq!(i32_bits(-0.5), 0);
        assert_eq!(i32_bits(f64::INFINITY), 0);
        assert_eq!(i32_bits(f64::NAN), 0);
    }
}
