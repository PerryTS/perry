//! One load for the neighbouring bytes of a number.
//!
//! `b[i] | b[i + 1] << 8` reads a 16-bit number byte by byte. LLVM makes one
//! load of it only for the byte order of the target; the other order stays
//! many instructions until the machine code is chosen. Until then a function
//! that reads such a number counts as large and is not inlined, and a
//! comparison of two such numbers swaps the bytes of both first. So the load
//! is written here, with a swap of the bytes for the other order.

use perry_hir::native_mode::ir::{Access, BinaryOp, Cast, Scalar, Value};

/// A number that is read byte by byte.
pub(super) struct Joined<'a> {
    /// The address of its first byte in memory.
    pub first: &'a Value,
    /// 16, 32 or 64.
    pub bits: u32,
    /// The first byte is the highest one.
    pub is_swapped: bool,
}

struct Byte<'a> {
    address: &'a Value,
    array: &'a Value,
    /// The index without the constant that is added to it, if it has one.
    index: Option<&'a Value>,
    step: i128,
    /// Where its lowest bit is in the result.
    at: u32,
}

/// The number that `value` puts together, if it is an `|` of the 2, 4 or 8
/// bytes of one and of nothing else. All reads of a value that is taken happen
/// with nothing in between, and it has no effects: one read does the same.
pub(super) fn joined(value: &Value) -> Option<Joined<'_>> {
    let is_or = |value: &Value| matches!(value, Value::Binary { op, .. } if *op == BinaryOp::Or);
    if !is_or(value) {
        return None;
    }
    let mut bytes: Vec<Byte> = Vec::new();
    // Each with the bits it is shifted by. The right side is looked at first:
    // a long chain of `|` ends at the ninth byte and not at its other end.
    let mut open = vec![(value, 0)];
    while let Some((value, at)) = open.pop() {
        match value {
            Value::Binary { left, right, .. } if is_or(value) => {
                open.push((left, at));
                open.push((right, at));
            }
            _ => bytes.push(byte(value, at)?),
        }
        if bytes.len() + open.len() > 8 {
            return None;
        }
    }
    let count = bytes.len() as u32;
    if !matches!(count, 2 | 4 | 8) {
        return None;
    }
    bytes.sort_by_key(|byte| byte.step);
    let first = &bytes[0];
    let is_swapped = first.at != 0;
    for (n, byte) in (0..count).zip(&bytes) {
        let place = if is_swapped { count - 1 - n } else { n };
        if byte.step != first.step + i128::from(n) || byte.at != 8 * place {
            return None;
        }
    }
    let is_same = |byte: &Byte| byte.array == first.array && byte.index == first.index;
    if !bytes[1..].iter().all(is_same) || !is_pure(first.address) {
        return None;
    }
    Some(Joined {
        first: first.address,
        bits: 8 * count,
        is_swapped,
    })
}

/// A byte of an array that is widened with zeros and shifted to its place.
fn byte(mut value: &Value, mut at: u32) -> Option<Byte<'_>> {
    loop {
        value = match value {
            Value::Cast(Cast::ZExt, _, inner) => inner,
            Value::Cast(Cast::SExt, _, inner) if is_widened(inner) => inner,
            // The sign of a shifted byte is 0 when the byte ends below it.
            Value::Cast(Cast::SExt, _, inner) => match &**inner {
                Value::Binary {
                    op: BinaryOp::Shl,
                    ty,
                    right,
                    ..
                } if matches!(**right, Value::Int(_, by) if by + 8 < i128::from(ty.bits())) => {
                    inner
                }
                _ => return None,
            },
            Value::Binary {
                op: BinaryOp::Shl,
                ty,
                left,
                right,
                ..
            } => {
                let Value::Int(_, by) = **right else {
                    return None;
                };
                // No bit of the byte is lost.
                if !(0..=i128::from(ty.bits()) - 8).contains(&by) || !is_byte(left) {
                    return None;
                }
                at += by as u32;
                left
            }
            Value::Load(address, Access::Number(Scalar::U8), _) => {
                let Value::Element(array, index, 1) = &**address else {
                    return None;
                };
                let (index, step) = parts(index);
                return Some(Byte {
                    address,
                    array,
                    index,
                    step,
                    at,
                });
            }
            _ => return None,
        };
    }
}

/// Whether this is a byte in the lowest bits, with zeros above it.
fn is_byte(value: &Value) -> bool {
    match value {
        Value::Cast(Cast::ZExt, _, inner) => is_byte(inner),
        Value::Load(_, Access::Number(Scalar::U8), _) => true,
        _ => false,
    }
}

/// The same, in a register that is wider than the byte: its sign is 0.
fn is_widened(value: &Value) -> bool {
    matches!(value, Value::Cast(Cast::ZExt, _, inner) if is_byte(inner))
}

/// An index as something and a constant.
fn parts(index: &Value) -> (Option<&Value>, i128) {
    match index {
        Value::Int(_, step) => (None, *step),
        Value::Binary {
            op: BinaryOp::Add,
            nsw: true,
            left,
            right,
            ..
        } if matches!(**right, Value::Int(..)) => (Some(left), constant(right)),
        Value::Binary {
            op: BinaryOp::Sub,
            nsw: true,
            left,
            right,
            ..
        } if matches!(**right, Value::Int(..)) => (Some(left), -constant(right)),
        _ => (Some(index), 0),
    }
}

fn constant(value: &Value) -> i128 {
    match value {
        Value::Int(_, value) => *value,
        _ => 0,
    }
}

/// Whether it only reads and computes: no call, no write, no check.
fn is_pure(value: &Value) -> bool {
    match value {
        Value::Int(..) | Value::Local(..) | Value::Global(..) => true,
        Value::Load(inner, ..)
        | Value::Data(inner)
        | Value::Length(inner)
        | Value::Cast(_, _, inner) => is_pure(inner),
        Value::Element(left, right, _)
        | Value::Binary { left, right, .. }
        | Value::Compare(_, left, right) => is_pure(left) && is_pure(right),
        Value::Select(test, yes, no) => is_pure(test) && is_pure(yes) && is_pure(no),
        Value::Intrinsic(_, _, args) => args.iter().all(is_pure),
        _ => false,
    }
}

#[cfg(test)]
#[path = "join_tests.rs"]
mod tests;
