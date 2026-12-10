//! Per-realm `Atomics` namespace (ECMA-262 25.4) for a native host realm.
//!
//! The Blink host has no `SharedArrayBuffer` (not cross-origin isolated, as in
//! Electron), so every buffer an `Atomics` operation can see is unshared and
//! owned by this agent: the read-modify-write operations are the ordinary
//! element operations performed indivisibly, `wait`/`waitAsync` reject the
//! unshared buffer and `notify` wakes nobody. Validation order and messages
//! follow V8 (builtins-sharedarraybuffer.cc).
use super::host_core_intrinsics::{completion, define_data, factory_function, protected};
use crate::{
    closure::{ClosureHeader, JsFunctionInfo, JsThis},
    gc::RuntimeHandleScope,
    object::host_objects::HostObjectResult,
    typedarray::{
        KIND_BIGINT64, KIND_BIGUINT64, KIND_INT16, KIND_INT32, KIND_INT8, KIND_UINT16, KIND_UINT32,
        KIND_UINT8,
    },
    value::JSValue,
};

const FLAGS: u32 =
    crate::closure::FN_BUILTIN | crate::closure::FN_STRICT | crate::closure::FN_NON_CONSTRUCTOR;
type Method = (&'static str, &'static JsFunctionInfo, u32);

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
fn count(arguments: f64) -> u32 {
    crate::array::js_array_length((arguments.to_bits() & crate::value::POINTER_MASK) as _)
}
fn argument(arguments: f64, index: u32) -> f64 {
    if index >= count(arguments) {
        return undefined();
    }
    crate::array::js_array_get_f64(
        (arguments.to_bits() & crate::value::POINTER_MASK) as _,
        index,
    )
}
fn type_error(message: &str) -> ! {
    crate::object::throw_object_type_error(message.as_bytes())
}
fn range_error(message: &str) -> ! {
    crate::typedarray::throw_range_error(message.as_bytes())
}

/// `Object.prototype.toString`-style tag V8 prints in Atomics messages.
fn describe(value: f64) -> String {
    let tag = unsafe { crate::object::js_object_to_string(value) };
    crate::string::string_as_str(crate::value::js_jsvalue_to_string(tag)).to_string()
}

/// The typed array kind of `value`, if it is a typed array.
fn typed_kind(value: f64) -> Option<u8> {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    crate::typedarray::lookup_typed_array_kind(
        (value.to_bits() & crate::value::POINTER_MASK) as usize,
    )
}

/// ValidateIntegerTypedArray(typedArray, waitable).
fn validate(value: f64, waitable: bool) -> u8 {
    let Some(kind) = typed_kind(value) else {
        type_error(&format!(
            "{} is not an integer typed array.",
            describe(value)
        ));
    };
    if waitable {
        if kind != KIND_INT32 && kind != KIND_BIGINT64 {
            type_error(&format!(
                "{} is not an int32 or BigInt64 typed array.",
                describe(value)
            ));
        }
        return kind;
    }
    if !matches!(
        kind,
        KIND_INT8
            | KIND_UINT8
            | KIND_INT16
            | KIND_UINT16
            | KIND_INT32
            | KIND_UINT32
            | KIND_BIGINT64
            | KIND_BIGUINT64
    ) {
        type_error(&format!(
            "{} is not an integer typed array.",
            describe(value)
        ));
    }
    kind
}

/// ToIntegerOrInfinity.
fn to_integer(value: f64) -> f64 {
    let n = super::host_language_intrinsics::to_number(value, false);
    if n.is_nan() {
        0.0
    } else if n.is_infinite() {
        n
    } else {
        // Truncate; normalize -0 to +0.
        n.trunc() + 0.0
    }
}

/// ValidateAtomicAccess: ToIndex(requestIndex), then the bounds check.
fn validate_index(array: f64, request: f64) -> u32 {
    let index = if JSValue::from_bits(request.to_bits()).is_undefined() {
        0.0
    } else {
        to_integer(request)
    };
    if !(0.0..=9007199254740991.0).contains(&index) {
        range_error("Invalid atomic access index");
    }
    let length = crate::typedarray::js_typed_array_length(
        (array.to_bits() & crate::value::POINTER_MASK)
            as *const crate::typedarray::TypedArrayHeader,
    ) as f64;
    if index >= length {
        range_error("Invalid atomic access index");
    }
    index as u32
}

fn bits_of(kind: u8) -> u32 {
    match kind {
        KIND_INT8 | KIND_UINT8 => 8,
        KIND_INT16 | KIND_UINT16 => 16,
        KIND_INT32 | KIND_UINT32 => 32,
        _ => 64,
    }
}

fn is_bigint(kind: u8) -> bool {
    kind == KIND_BIGINT64 || kind == KIND_BIGUINT64
}

/// The raw two's-complement element bits a value converts to (the element
/// type's conversion, e.g. ToInt8/ToUint32, or BigInt.asUintN(64)).
fn raw_bits(kind: u8, converted: f64) -> u64 {
    if is_bigint(kind) {
        return crate::typedarray::bigint::bigint_slot_bits(converted);
    }
    let modulus = 2f64.powi(bits_of(kind) as i32);
    if !converted.is_finite() {
        return 0;
    }
    converted.rem_euclid(modulus) as u64
}

/// The element value (Number or BigInt) for raw bits of `kind`.
fn value_of(kind: u8, raw: u64) -> f64 {
    match kind {
        KIND_INT8 => raw as u8 as i8 as f64,
        KIND_UINT8 => raw as u8 as f64,
        KIND_INT16 => raw as u16 as i16 as f64,
        KIND_UINT16 => raw as u16 as f64,
        KIND_INT32 => raw as u32 as i32 as f64,
        KIND_UINT32 => raw as u32 as f64,
        KIND_BIGINT64 => {
            crate::value::js_nanbox_bigint(crate::bigint::js_bigint_from_i64(raw as i64) as i64)
        }
        _ => crate::value::js_nanbox_bigint(crate::bigint::js_bigint_from_u64(raw) as i64),
    }
}

fn load(array: f64, index: u32) -> f64 {
    crate::value::js_dyn_index_get(array, index as f64)
}
fn store(array: f64, index: u32, value: f64) {
    crate::value::js_dyn_index_set(array, index as f64, value);
}

/// The operand conversion: ToBigInt for BigInt arrays, ToIntegerOrInfinity else.
fn convert(kind: u8, value: f64) -> f64 {
    if is_bigint(kind) {
        crate::typedarray::bigint::to_bigint_for_store(value)
    } else {
        to_integer(value)
    }
}

#[derive(Clone, Copy)]
enum Op {
    Add,
    Sub,
    And,
    Or,
    Xor,
    Exchange,
}

fn read_modify_write(arguments: f64, op: Op) -> f64 {
    let scope = RuntimeHandleScope::new();
    let arguments = scope.root_nanbox_f64(arguments);
    let array = scope.root_nanbox_f64(argument(arguments.get_nanbox_f64(), 0));
    let kind = validate(array.get_nanbox_f64(), false);
    let index = validate_index(
        array.get_nanbox_f64(),
        argument(arguments.get_nanbox_f64(), 1),
    );
    let operand = scope.root_nanbox_f64(convert(kind, argument(arguments.get_nanbox_f64(), 2)));
    let mask = if bits_of(kind) == 64 {
        u64::MAX
    } else {
        (1u64 << bits_of(kind)) - 1
    };
    let old = raw_bits(kind, load(array.get_nanbox_f64(), index)) & mask;
    let v = raw_bits(kind, operand.get_nanbox_f64()) & mask;
    let new = match op {
        Op::Add => old.wrapping_add(v),
        Op::Sub => old.wrapping_sub(v),
        Op::And => old & v,
        Op::Or => old | v,
        Op::Xor => old ^ v,
        Op::Exchange => v,
    } & mask;
    let stored = scope.root_nanbox_f64(value_of(kind, new));
    store(array.get_nanbox_f64(), index, stored.get_nanbox_f64());
    value_of(kind, old)
}

fn execute(kind: u32, arguments: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let arguments = scope.root_nanbox_f64(arguments);
    let arg = |i| argument(arguments.get_nanbox_f64(), i);
    match kind {
        0 => read_modify_write(arguments.get_nanbox_f64(), Op::Add),
        1 => read_modify_write(arguments.get_nanbox_f64(), Op::And),
        2 => {
            // compareExchange(typedArray, index, expectedValue, replacementValue)
            let array = scope.root_nanbox_f64(arg(0));
            let kind = validate(array.get_nanbox_f64(), false);
            let index = validate_index(array.get_nanbox_f64(), arg(1));
            let expected = scope.root_nanbox_f64(convert(kind, arg(2)));
            let replacement = scope.root_nanbox_f64(convert(kind, arg(3)));
            let mask = if bits_of(kind) == 64 {
                u64::MAX
            } else {
                (1u64 << bits_of(kind)) - 1
            };
            let old = raw_bits(kind, load(array.get_nanbox_f64(), index)) & mask;
            if old == raw_bits(kind, expected.get_nanbox_f64()) & mask {
                let new = raw_bits(kind, replacement.get_nanbox_f64()) & mask;
                let stored = scope.root_nanbox_f64(value_of(kind, new));
                store(array.get_nanbox_f64(), index, stored.get_nanbox_f64());
            }
            value_of(kind, old)
        }
        3 => read_modify_write(arguments.get_nanbox_f64(), Op::Exchange),
        4 => {
            // isLockFree(size): V8 on 64-bit targets: 1, 2, 4 and 8 bytes.
            let n = to_integer(arg(0));
            f64::from_bits(JSValue::bool(n == 1.0 || n == 2.0 || n == 4.0 || n == 8.0).bits())
        }
        5 => {
            let array = scope.root_nanbox_f64(arg(0));
            let kind = validate(array.get_nanbox_f64(), false);
            let index = validate_index(array.get_nanbox_f64(), arg(1));
            let mask = if bits_of(kind) == 64 {
                u64::MAX
            } else {
                (1u64 << bits_of(kind)) - 1
            };
            value_of(
                kind,
                raw_bits(kind, load(array.get_nanbox_f64(), index)) & mask,
            )
        }
        6 => {
            // notify(typedArray, index, count): an unshared buffer has no waiters.
            let array = scope.root_nanbox_f64(arg(0));
            validate(array.get_nanbox_f64(), true);
            validate_index(array.get_nanbox_f64(), arg(1));
            let count = arg(2);
            if !JSValue::from_bits(count.to_bits()).is_undefined() {
                let _ = to_integer(count);
            }
            0.0
        }
        7 => read_modify_write(arguments.get_nanbox_f64(), Op::Or),
        8 => {
            // store returns the converted operand, not the element value.
            let array = scope.root_nanbox_f64(arg(0));
            let kind = validate(array.get_nanbox_f64(), false);
            let index = validate_index(array.get_nanbox_f64(), arg(1));
            let operand = scope.root_nanbox_f64(convert(kind, arg(2)));
            store(array.get_nanbox_f64(), index, operand.get_nanbox_f64());
            operand.get_nanbox_f64()
        }
        9 => read_modify_write(arguments.get_nanbox_f64(), Op::Sub),
        10 | 11 => {
            // wait / waitAsync: only a shared Int32Array/BigInt64Array can wait.
            let array = arg(0);
            validate(array, true);
            type_error(&format!("{} is not a shared typed array.", describe(array)));
        }
        12 => read_modify_write(arguments.get_nanbox_f64(), Op::Xor),
        13 => {
            // pause(N): N must be undefined or an integral Number.
            let n = arg(0);
            let jv = JSValue::from_bits(n.to_bits());
            if !jv.is_undefined() {
                let integral =
                    jv.is_number() && jv.as_number().is_finite() && jv.as_number().fract() == 0.0;
                if !integral {
                    type_error("Atomics.pause requires an integral Number argument");
                }
            }
            undefined()
        }
        _ => unreachable!(),
    }
}

macro_rules! methods {
    ($($entry:ident,$kind:literal,$name:literal,$length:literal;)*)=> {
        $(extern "C" fn $entry(_closure:*const ClosureHeader,_this:JsThis,args:f64)->f64 {execute($kind,args)})*
        fn methods()->[Method;14] {[$(($name,unsafe {&*crate::fn_info!($entry,1;with_rest(0),with_length($length),with_declared($length),with_flags(FLAGS))},$length)),*]}
    }
}
methods! {
    add,0,"add",3;
    and,1,"and",3;
    compare_exchange,2,"compareExchange",4;
    exchange,3,"exchange",3;
    is_lock_free,4,"isLockFree",1;
    load_method,5,"load",2;
    notify,6,"notify",3;
    or,7,"or",3;
    store_method,8,"store",3;
    sub,9,"sub",3;
    wait,10,"wait",4;
    wait_async,11,"waitAsync",4;
    xor,12,"xor",3;
    pause,13,"pause",0;
}
pub(crate) fn is_method_info(info: &JsFunctionInfo) -> bool {
    methods().iter().any(|entry| std::ptr::eq(entry.1, info))
}

/// `Atomics` for a native realm: an ordinary object (prototype
/// %Object.prototype%) with the 14 functions and `@@toStringTag` "Atomics".
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_atomics_namespace_new_v1(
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
            scope.root_string_ptr(crate::string::js_string_from_bytes(b"Atomics".as_ptr(), 7));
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
