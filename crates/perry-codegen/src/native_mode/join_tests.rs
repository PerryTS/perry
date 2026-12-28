use super::super::{Sanitizer, emit, emit_for};
use super::joined;
use perry_hir::native_mode::ir::{
    Access, BinaryOp, Callee, Cast, Function, Machine, NativeModule, Scalar, Stmt, Value,
};

const LINUX: &str = "x86_64-unknown-linux-gnu";

fn binary(op: BinaryOp, ty: Machine, left: Value, right: Value, nsw: bool) -> Value {
    let (left, right) = (Box::new(left), Box::new(right));
    Value::Binary {
        op,
        ty,
        nuw: false,
        nsw,
        left,
        right,
    }
}

fn cast(op: Cast, to: Machine, value: Value) -> Value {
    Value::Cast(op, to, Box::new(value))
}

/// The element `local + step` of the array in local `array`.
fn read(array: u32, ty: Scalar, step: i128) -> Value {
    let first = Value::Data(Box::new(Value::Local(array, Machine::Array)));
    let index = cast(Cast::ZExt, Machine::I64, Value::Local(2, Machine::I32));
    let index = match step {
        0 => index,
        1.. => binary(BinaryOp::Add, Machine::I64, index, wide(step), true),
        _ => binary(BinaryOp::Sub, Machine::I64, index, wide(-step), true),
    };
    let element = Value::Element(Box::new(first), Box::new(index), 1);
    Value::Load(Box::new(element), Access::Number(ty), Machine::I8)
}

fn wide(value: i128) -> Value {
    Value::Int(Machine::I64, value)
}

/// The byte at `step`, shifted by `at` in a register of type `to`.
fn byte(to: Machine, step: i128, at: i128) -> Value {
    shifted(to, cast(Cast::ZExt, to, read(0, Scalar::U8, step)), at)
}

fn shifted(to: Machine, value: Value, at: i128) -> Value {
    match at {
        0 => value,
        _ => binary(BinaryOp::Shl, to, value, Value::Int(to, at), false),
    }
}

fn all(ty: Machine, bytes: Vec<Value>) -> Value {
    let join = |left, right| binary(BinaryOp::Or, ty, left, right, false);
    bytes.into_iter().reduce(join).expect("a byte")
}

/// The bytes with their steps and shifts.
fn number(ty: Machine, bytes: &[(i128, i128)]) -> Value {
    let bytes = bytes.iter().map(|(step, at)| byte(ty, *step, *at));
    all(ty, bytes.collect())
}

fn module(value: Value) -> NativeModule {
    let ty = value.machine();
    let (result, value) = match ty {
        Machine::I64 => (Scalar::U64, value),
        _ => (Scalar::I32, value),
    };
    let bytes = Scalar::Numbers(&Scalar::U8);
    NativeModule {
        functions: vec![Function {
            symbol: "f".to_string(),
            is_exported: true,
            is_c_function: false,
            params: vec![bytes, bytes, Scalar::U32],
            result: Some(result),
            locals: vec![Machine::Array, Machine::Array, Machine::I32],
            body: vec![Stmt::Return(Some(value))],
        }],
        ..Default::default()
    }
}

#[test]
fn the_bytes_of_a_number_are_one_load() {
    for (ty, count) in [
        (Machine::I32, 2),
        (Machine::I32, 4),
        (Machine::I64, 2),
        (Machine::I64, 4),
        (Machine::I64, 8),
    ] {
        let bits = 8 * count;
        for first in [-3, 0, 5] {
            for is_swapped in [false, true] {
                let place = |n| if is_swapped { count - 1 - n } else { n };
                let mut bytes: Vec<_> = (0..count).map(|n| (first + n, 8 * place(n))).collect();
                // The order in the source does not matter.
                for _ in 0..2 {
                    let ir = emit(&module(number(ty, &bytes)), LINUX);
                    let load = format!("= load i{bits}, ptr ");
                    assert_eq!(ir.matches(&load).count(), 1 + (bits == 32) as usize, "{ir}");
                    assert!(ir.contains(", align 1, !tbaa !"), "{ir}");
                    assert!(!ir.contains("load i8,"), "{ir}");
                    let swap = format!("= call i{bits} @llvm.bswap.i{bits}(");
                    assert_eq!(ir.contains(&swap), is_swapped, "{ir}");
                    let widened = format!("= zext i{bits} ");
                    let is_wide = ir.matches(&widened).count() - (bits == 32) as usize;
                    assert_eq!(is_wide == 1, ty.bits() as i128 != bits, "{ir}");
                    bytes.swap(0, count as usize - 1);
                    bytes.swap(0, count as usize / 2);
                }
            }
        }
    }
}

#[test]
fn the_first_byte_gives_the_address() {
    let is_first = |value: &Value, step| {
        let Value::Load(address, ..) = read(0, Scalar::U8, step) else {
            unreachable!("a read is a load");
        };
        joined(value).is_some_and(|joined| *joined.first == *address)
    };
    assert!(is_first(&number(Machine::I32, &[(7, 8), (6, 0)]), 6));
    assert!(is_first(&number(Machine::I32, &[(7, 0), (6, 8)]), 6));
}

#[test]
fn other_numbers_keep_their_loads() {
    let i32 = Machine::I32;
    let no = |name: &str, value: Value| assert!(joined(&value).is_none(), "{name}");
    no("three bytes", number(i32, &[(0, 0), (1, 8), (2, 16)]));
    no("a byte twice", number(i32, &[(0, 0), (0, 8)]));
    no("a place twice", number(i32, &[(0, 0), (1, 0)]));
    no("a gap", number(i32, &[(0, 0), (2, 8)]));
    no("not from the lowest bit", number(i32, &[(0, 8), (1, 16)]));
    no(
        "bits in another order",
        number(i32, &[(0, 0), (1, 16), (2, 8), (3, 24)]),
    );
    no("not whole bytes", number(i32, &[(0, 0), (1, 7)]));
    let nine: Vec<_> = (0..9).map(|n| (n % 8, 8 * (n % 8))).collect();
    no("a byte too many", number(Machine::I64, &nine));

    let sum = |op| binary(op, i32, byte(i32, 0, 0), byte(i32, 1, 8), false);
    assert!(joined(&sum(BinaryOp::Or)).is_some());
    no("a sum", sum(BinaryOp::Add));
    no("an exclusive or", sum(BinaryOp::Xor));

    let second = |value| all(i32, vec![byte(i32, 0, 0), value]);
    let other = cast(Cast::ZExt, i32, read(1, Scalar::U8, 1));
    no("another array", second(shifted(i32, other, 8)));
    let signed = cast(Cast::SExt, i32, read(0, Scalar::U8, 1));
    no("a signed byte", second(shifted(i32, signed, 8)));
    let signed = cast(Cast::ZExt, i32, read(0, Scalar::I8, 1));
    no("an array of signed bytes", second(shifted(i32, signed, 8)));
    no("a number", second(Value::Int(i32, 256)));

    // Something happens between the two reads.
    let call = Value::Call(Callee::Function(0), Some(i32), vec![]);
    let after = Value::After(vec![Stmt::Do(call)], Box::new(byte(i32, 1, 8)));
    no("a call in between", second(after));
}

/// A shift in 32 bits can reach the sign, and a wider register repeats that.
#[test]
fn a_sign_is_not_taken_for_zeros() {
    let i64 = Machine::I64;
    let low = [0, 1, 2].map(|n| byte(i64, n, 8 * n));
    for (op, is_joined) in [(Cast::ZExt, true), (Cast::SExt, false)] {
        let mut bytes = low.to_vec();
        bytes.push(cast(op, i64, byte(Machine::I32, 3, 24)));
        assert_eq!(joined(&all(i64, bytes)).is_some(), is_joined, "{op:?}");
    }
    let third = cast(Cast::SExt, i64, byte(Machine::I32, 1, 8));
    assert!(joined(&all(i64, vec![byte(i64, 0, 0), third])).is_some());
}

#[test]
fn a_sanitizer_sees_every_byte() {
    let module = module(number(Machine::I32, &[(0, 0), (1, 8)]));
    for sanitizer in Sanitizer::ALL {
        let ir = emit_for(&module, LINUX, Some(sanitizer), false);
        assert_eq!(ir.matches("load i8,").count(), 2, "{ir}");
    }
    let big_endian = emit(&module, "s390x-unknown-linux-gnu");
    assert_eq!(big_endian.matches("load i8,").count(), 2, "{big_endian}");
}

/// Every `|` of a chain asks, so a long one must not be walked each time.
#[test]
fn a_long_chain_is_not_walked_to_its_end() {
    let bytes = (0..2_000).map(|n| byte(Machine::I32, n % 7, 0)).collect();
    assert!(joined(&all(Machine::I32, bytes)).is_none());
}
