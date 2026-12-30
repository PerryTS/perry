//! Numbers and bigints as machine values. A value carries the range it can
//! have, so exact JavaScript results are computed in integer registers and a
//! double is used only where a result can leave the whole numbers up to 2^53.

use super::ir::{BinaryOp as Op, Cast, Compare, Intrinsic, Machine, Scalar, Value};

/// Doubles hold every whole number up to here.
pub(super) const EXACT: i128 = 1 << 53;
const U32_MAX: i128 = u32::MAX as i128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Range {
    pub lo: i128,
    pub hi: i128,
}

impl Range {
    pub(super) const I32: Range = Range::new(i32::MIN as i128, i32::MAX as i128);
    pub(super) const U32: Range = Range::new(0, U32_MAX);
    pub(super) const I64: Range = Range::new(i64::MIN as i128, i64::MAX as i128);
    pub(super) const U64: Range = Range::new(0, u64::MAX as i128);
    pub(super) const EXACT: Range = Range::new(-EXACT, EXACT);
    /// Integers that no other integer is rounded to.
    pub(super) const UNIQUE: Range = Range::new(1 - EXACT, EXACT - 1);

    pub(super) const fn new(lo: i128, hi: i128) -> Range {
        Range { lo, hi }
    }
    pub(super) fn is_in(self, other: Range) -> bool {
        self.lo >= other.lo && self.hi <= other.hi
    }
    pub(super) fn join(self, other: Range) -> Range {
        Range::new(self.lo.min(other.lo), self.hi.max(other.hi))
    }
    pub(super) fn meet(self, other: Range) -> Range {
        let lo = self.lo.max(other.lo);
        Range::new(lo, self.hi.min(other.hi).max(lo))
    }
    pub(super) fn single(self) -> Option<i128> {
        (self.lo == self.hi).then_some(self.lo)
    }
    pub(super) fn has(self, value: i128) -> bool {
        self.lo <= value && value <= self.hi
    }
    pub(super) fn fits_32(self) -> bool {
        self.is_in(Range::I32) || self.is_in(Range::U32)
    }
    pub(super) fn fits_64(self) -> bool {
        self.is_in(Range::I64) || self.is_in(Range::U64)
    }
    /// The register an integer of this range lives in.
    pub(super) fn machine(self) -> Machine {
        match self {
            _ if self.fits_32() => Machine::I32,
            _ if self.fits_64() => Machine::I64,
            _ => Machine::I128,
        }
    }
    /// The smallest usual range around this one, so that repeated joins end.
    pub(super) fn widen(self, limit: Range) -> Range {
        const STEPS: [i128; 8] = [
            0,
            255,
            i32::MAX as i128,
            U32_MAX,
            U32_MAX + 1,
            1 << 40,
            EXACT,
            u64::MAX as i128,
        ];
        let hi = STEPS.into_iter().find(|step| *step >= self.hi);
        let lo = STEPS
            .into_iter()
            .map(|step| -step)
            .find(|step| *step <= self.lo);
        Range::new(
            lo.unwrap_or(i128::MIN / 4).max(limit.lo.min(self.lo)),
            hi.unwrap_or(i128::MAX / 4).min(limit.hi.max(self.hi)),
        )
    }
    fn map(self, other: Range, f: impl Fn(i128, i128) -> Option<i128>) -> Option<Range> {
        let ends = [
            f(self.lo, other.lo)?,
            f(self.lo, other.hi)?,
            f(self.hi, other.lo)?,
            f(self.hi, other.hi)?,
        ];
        Some(Range::new(ends.into_iter().min()?, ends.into_iter().max()?))
    }
}

/// What a value is in JavaScript, with what is known about it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Bool,
    /// A whole number, never `-0`.
    Int(Range),
    Float,
    Big(Range),
    /// The address of an object of a class; `None` for `null` itself.
    Object(Option<u32>),
    /// `Scalar::Numbers`, `Scalar::Structs`, `Scalar::Arena` or
    /// `Scalar::Thread`.
    Memory(Scalar),
}

impl Kind {
    pub(super) fn of(ty: Scalar) -> Kind {
        match ty {
            Scalar::Bool => Kind::Bool,
            Scalar::F32 | Scalar::F64 => Kind::Float,
            Scalar::U64 => Kind::Big(Range::U64),
            Scalar::I64 => Kind::Big(Range::I64),
            Scalar::Pointer(class) => Kind::Object(Some(class)),
            _ if ty.is_reference() => Kind::Memory(ty),
            _ => {
                let (lo, hi) = ty.range().expect("an integer type");
                Kind::Int(Range::new(lo, hi))
            }
        }
    }
    pub(super) fn machine(self) -> Machine {
        match self {
            Kind::Bool => Machine::I1,
            Kind::Float => Machine::F64,
            Kind::Object(_) => Machine::Ptr,
            Kind::Memory(ty) => ty.machine(),
            Kind::Int(range) | Kind::Big(range) => range.machine(),
        }
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::Bool => "boolean",
            Kind::Int(_) | Kind::Float => "number",
            Kind::Big(_) => "bigint",
            Kind::Object(_) => "reference",
            Kind::Memory(Scalar::Arena) => "arena",
            Kind::Memory(Scalar::Thread) => "thread",
            Kind::Memory(_) => "array",
        }
    }
    /// The kind of a variable that holds both; `None` when they do not mix.
    pub(super) fn join(self, other: Kind) -> Option<Kind> {
        match (self, other) {
            (Kind::Bool, Kind::Bool) => Some(Kind::Bool),
            (Kind::Int(a), Kind::Int(b)) => Some(Kind::Int(a.join(b))),
            (Kind::Big(a), Kind::Big(b)) => Some(Kind::Big(a.join(b))),
            (Kind::Int(_) | Kind::Float, Kind::Int(_) | Kind::Float) => Some(Kind::Float),
            (Kind::Object(a), Kind::Object(b)) if a.is_none() || b.is_none() || a == b => {
                Some(Kind::Object(a.or(b)))
            }
            (Kind::Memory(a), Kind::Memory(b)) if a == b => Some(self),
            (Kind::Memory(_), Kind::Object(None)) => Some(self),
            (Kind::Object(None), Kind::Memory(_)) => Some(other),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Typed {
    pub value: Value,
    pub kind: Kind,
}

impl Typed {
    pub(super) fn bool(value: Value) -> Typed {
        Typed {
            value,
            kind: Kind::Bool,
        }
    }
    pub(super) fn float(value: Value) -> Typed {
        Typed {
            value,
            kind: Kind::Float,
        }
    }
    pub(super) fn int(value: Value, range: Range) -> Typed {
        Typed {
            value,
            kind: Kind::Int(range),
        }
    }
    pub(super) fn big(value: Value, range: Range) -> Typed {
        Typed {
            value,
            kind: Kind::Big(range),
        }
    }
    pub(super) fn whole(value: i128) -> Typed {
        let range = Range::new(value, value);
        Typed::int(Value::Int(range.machine(), value), range)
    }
    pub(super) fn big_literal(value: i128) -> Typed {
        let range = Range::new(value, value);
        Typed::big(Value::Int(range.machine(), value), range)
    }
    /// A number literal: whole numbers in an integer register, `-0` not.
    pub(super) fn number(value: f64) -> Typed {
        if value.trunc() == value
            && value.abs() <= EXACT as f64
            && !(value == 0.0 && value.is_sign_negative())
        {
            Typed::whole(value as i128)
        } else {
            Typed::float(Value::Float(value))
        }
    }
    pub(super) fn range(&self) -> Option<Range> {
        match self.kind {
            Kind::Int(range) | Kind::Big(range) => Some(range),
            _ => None,
        }
    }
    pub(super) fn can_be_zero(&self) -> bool {
        match (self.range(), &self.value) {
            (Some(range), _) => range.has(0),
            (None, Value::Float(value)) => *value == 0.0,
            _ => true,
        }
    }

    pub(super) fn constant(&self) -> Option<i128> {
        match self.value {
            Value::Int(ty, value) => {
                let is_negative = self.range().is_some_and(|range| range.lo < 0);
                Some(read_constant(value, ty, is_negative))
            }
            _ => None,
        }
    }

    /// An integer in the given register; a narrower one keeps the low bits.
    pub(super) fn to(self, ty: Machine) -> Value {
        let is_negative = self.range().is_some_and(|range| range.lo < 0);
        resize(self.value, ty, is_negative)
    }

    pub(super) fn into_double(self) -> Value {
        let constant = self.constant();
        match (self.kind, self.value) {
            (Kind::Int(_), Value::Int(..)) => Value::Float(constant.unwrap_or(0) as f64),
            (Kind::Int(range) | Kind::Big(range), value) => {
                let cast = if range.lo < 0 {
                    Cast::SiToFp
                } else {
                    Cast::UiToFp
                };
                Value::Cast(cast, Machine::F64, Box::new(value))
            }
            (_, value) => value,
        }
    }

    /// The value in a variable of this kind, trusted to fit.
    pub(super) fn into_kind(self, kind: Kind) -> Value {
        match kind {
            Kind::Memory(ty) if ty.machine() == Machine::Array && self.is_null() => Value::NoArray,
            Kind::Bool | Kind::Object(_) | Kind::Memory(_) => self.value,
            Kind::Float => self.into_double(),
            Kind::Int(range) | Kind::Big(range) if self.kind == Kind::Float => {
                let cast = if range.lo < 0 {
                    Cast::FpToSi
                } else {
                    Cast::FpToUi
                };
                Value::Cast(cast, range.machine(), Box::new(self.value))
            }
            Kind::Int(range) | Kind::Big(range) => self.to(range.machine()),
        }
    }

    /// The value as a declared type has it in memory, trusted to fit.
    pub(super) fn trusted(self, ty: Scalar) -> Value {
        match ty {
            Scalar::Bool => self.value,
            _ if ty.is_reference() => self.into_kind(Kind::of(ty)),
            Scalar::F64 => self.into_double(),
            Scalar::F32 => Value::Cast(Cast::FpTrunc, Machine::F32, Box::new(self.into_double())),
            _ => resize(self.into_kind(Kind::of(ty)), ty.machine(), ty.is_signed()),
        }
    }

    fn is_null(&self) -> bool {
        self.kind == Kind::Object(None)
    }

    /// The address an object, an array or an arena has, or a thread.
    pub(super) fn address(self) -> Value {
        match self.value.machine() {
            Machine::Array => Value::Data(Box::new(self.value)),
            _ => self.value,
        }
    }

    pub(super) fn truth(self) -> Value {
        match self.kind {
            Kind::Bool => self.value,
            Kind::Object(_) | Kind::Memory(_) => compare(Compare::Ne, self.address(), Value::Null),
            Kind::Float => compare(Compare::FNonZero, self.value, Value::Float(0.0)),
            Kind::Int(_) | Kind::Big(_) => match self.constant() {
                Some(value) => Value::Int(Machine::I1, (value != 0) as i128),
                None => {
                    let zero = Value::Int(self.value.machine(), 0);
                    compare(Compare::Ne, self.value, zero)
                }
            },
        }
    }

    /// `ToInt32`, as a value and the range it has read as a signed number.
    pub(super) fn int32(self) -> (Value, Range) {
        match self.kind {
            Kind::Int(range) => {
                let known = if range.is_in(Range::I32) {
                    range
                } else {
                    Range::I32
                };
                match self.constant() {
                    Some(value) => {
                        let value = value as i32 as i128;
                        (Value::Int(Machine::I32, value), Range::new(value, value))
                    }
                    None => (self.to(Machine::I32), known),
                }
            }
            _ => match self.value {
                Value::Float(value) => {
                    let value = to_int32(value) as i128;
                    (Value::Int(Machine::I32, value), Range::new(value, value))
                }
                value => (
                    Value::Intrinsic(Intrinsic::ToInt32, Machine::I32, vec![value]),
                    Range::I32,
                ),
            },
        }
    }
}

fn to_int32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    value.trunc().rem_euclid(4_294_967_296.0) as u32 as i32
}

pub(super) fn compare(op: Compare, left: Value, right: Value) -> Value {
    Value::Compare(op, Box::new(left), Box::new(right))
}

/// The number the bits of a constant stand for in a register of type `ty`.
fn read_constant(value: i128, ty: Machine, is_signed: bool) -> i128 {
    let unused = 128 - ty.bits();
    match is_signed {
        true => (value << unused) >> unused,
        false => (((value << unused) as u128) >> unused) as i128,
    }
}

pub(super) fn resize(value: Value, ty: Machine, is_signed: bool) -> Value {
    let from = value.machine();
    if from == ty {
        return value;
    }
    if let Value::Int(_, value) = value {
        return Value::Int(ty, read_constant(value, from, is_signed));
    }
    let cast = match (from.bits() > ty.bits(), is_signed) {
        (true, _) => Cast::Trunc,
        (false, true) => Cast::SExt,
        (false, false) => Cast::ZExt,
    };
    Value::Cast(cast, ty, Box::new(value))
}

pub(super) fn binary(op: Op, left: Value, right: Value) -> Value {
    Value::Binary {
        op,
        ty: left.machine(),
        nuw: false,
        nsw: false,
        left: Box::new(left),
        right: Box::new(right),
    }
}

/// `+`, `-` or `*` of two integers whose exact result has the range `exact`.
fn exact_integer(op: Op, left: Typed, right: Typed, exact: Range) -> Value {
    if let Some(value) = exact.single()
        && left.constant().is_some()
        && right.constant().is_some()
    {
        return Value::Int(exact.machine(), value);
    }
    let (a, b) = (
        left.range().expect("an integer"),
        right.range().expect("an integer"),
    );
    let all = exact.join(a).join(b);
    let ty = all.machine();
    let (max_unsigned, max_signed) = match ty {
        Machine::I32 => (Range::U32, Range::I32),
        Machine::I64 => (Range::U64, Range::I64),
        _ => (Range::new(0, i128::MAX), Range::new(i128::MIN, i128::MAX)),
    };
    Value::Binary {
        op,
        ty,
        nuw: all.is_in(max_unsigned),
        nsw: all.is_in(max_signed),
        left: Box::new(left.to(ty)),
        right: Box::new(right.to(ty)),
    }
}

fn exact_range(op: Op, a: Range, b: Range) -> Option<Range> {
    match op {
        Op::Add => Some(Range::new(a.lo.checked_add(b.lo)?, a.hi.checked_add(b.hi)?)),
        Op::Sub => Some(Range::new(a.lo.checked_sub(b.hi)?, a.hi.checked_sub(b.lo)?)),
        Op::Mul => a.map(b, i128::checked_mul),
        _ => None,
    }
}

/// `+`, `-` or `*` of two numbers. `zero_sign`: a use can tell `-0` from `0`.
pub(super) fn arithmetic(op: Op, left: Typed, right: Typed, zero_sign: bool) -> Typed {
    if let (Kind::Int(a), Kind::Int(b)) = (left.kind, right.kind) {
        let may_be_minus_zero = op == Op::Mul && ((a.has(0) && b.lo < 0) || (b.has(0) && a.lo < 0));
        if let Some(exact) = exact_range(op, a, b).filter(|range| range.is_in(Range::EXACT))
            && !(zero_sign && may_be_minus_zero)
        {
            return Typed::int(exact_integer(op, left, right, exact), exact);
        }
    }
    let (a, b) = (left.into_double(), right.into_double());
    if let (Value::Float(a), Value::Float(b)) = (&a, &b) {
        return Typed::number(match op {
            Op::Add => a + b,
            Op::Sub => a - b,
            _ => a * b,
        });
    }
    let op = match op {
        Op::Add => Op::FAdd,
        Op::Sub => Op::FSub,
        _ => Op::FMul,
    };
    Typed::float(binary(op, a, b))
}

/// `+`, `-` or `*` of two integers whose result is trusted to be in `range`.
/// Then no rounding happened, and the low bits of the operands are enough.
/// `may_wrap`: where it is not in `range`, nothing depends on the result.
pub(super) fn trusted_arithmetic(
    op: Op,
    left: Typed,
    right: Typed,
    range: Range,
    may_wrap: bool,
) -> Option<Typed> {
    let (Kind::Int(a), Kind::Int(b)) = (left.kind, right.kind) else {
        return None;
    };
    let exact = exact_range(op, a, b);
    if exact.is_some_and(|exact| exact.is_in(range)) {
        return Some(arithmetic(op, left, right, false));
    }
    let ty = range.machine();
    let cannot_wrap = !may_wrap && a.is_in(range) && b.is_in(range);
    Some(Typed::int(
        Value::Binary {
            op,
            ty,
            nuw: cannot_wrap && range.lo >= 0,
            nsw: cannot_wrap
                && range.is_in(if ty == Machine::I32 {
                    Range::I32
                } else {
                    Range::I64
                }),
            left: Box::new(left.to(ty)),
            right: Box::new(right.to(ty)),
        },
        exact.map_or(range, |exact| exact.meet(range)),
    ))
}

/// A counter moved by a small constant. It starts far below 2^53 and would
/// need days to get there, so it stays an integer.
pub(super) fn step(value: Typed, by: i128) -> Typed {
    let Kind::Int(range) = value.kind else {
        return arithmetic(Op::Add, value, Typed::whole(by), true);
    };
    let exact = Range::new(range.lo + by, range.hi + by);
    let result = exact_integer(Op::Add, value, Typed::whole(by), exact);
    Typed::int(result, exact.meet(Range::UNIQUE))
}

pub(super) fn divide(left: Typed, right: Typed) -> Typed {
    let can_be_zero_by_zero = left.can_be_zero() && right.can_be_zero();
    let (mut a, b) = (left.into_double(), right.into_double());
    if let (Value::Float(a), Value::Float(b)) = (&a, &b) {
        return Typed::number(a / b);
    }
    if can_be_zero_by_zero {
        a = Value::Intrinsic(Intrinsic::HideZero, Machine::F64, vec![a]);
    }
    Typed::float(binary(Op::FDiv, a, b))
}

/// The whole-number quotient or remainder of two integers of up to 32 bits;
/// the divisor is not zero.
fn whole_division(is_quotient: bool, left: Typed, right: Typed) -> Option<Typed> {
    let (Kind::Int(a), Kind::Int(b)) = (left.kind, right.kind) else {
        return None;
    };
    if !a.fits_32() || !b.fits_32() {
        return None;
    }
    let is_unsigned = a.lo >= 0 && b.lo >= 0;
    let overflows = a.lo == Range::I32.lo && b.has(-1);
    let ty = match is_unsigned || (a.join(b).is_in(Range::I32) && !overflows) {
        true => Machine::I32,
        false => Machine::I64,
    };
    let op = match (is_quotient, is_unsigned) {
        (true, true) => Op::UDiv,
        (true, false) => Op::SDiv,
        (false, true) => Op::URem,
        (false, false) => Op::SRem,
    };
    let size = a.lo.abs().max(a.hi.abs());
    let divisor = b.lo.abs().max(b.hi.abs());
    let range = match (is_quotient, is_unsigned) {
        (true, true) => Range::new(0, a.hi / b.lo.max(1)),
        (true, false) => Range::new(-size, size),
        (false, true) => Range::new(0, a.hi.min(divisor - 1).max(0)),
        (false, false) => {
            let most = size.min(divisor - 1).max(0);
            Range::new(
                if a.lo < 0 { -most } else { 0 },
                if a.hi > 0 { most } else { 0 },
            )
        }
    };
    let value = binary(op, left.to(ty), right.to(ty));
    Some(Typed::int(value, range))
}

/// How a whole-number division treats a divisor of zero.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ZeroDivisor {
    /// The result is trusted to be a whole number, so there is none.
    Impossible,
    /// `NaN` and the infinities become 0, as the bit operators read them.
    GivesZero,
}

/// `left / right` cut to a whole number, or `left % right`, in integer
/// registers. `right` is evaluated once: its caller made it a plain read.
pub(super) fn integer_division(
    is_quotient: bool,
    left: Typed,
    right: Typed,
    zero: ZeroDivisor,
) -> Option<Typed> {
    let divisor = right.range()?;
    if zero == ZeroDivisor::Impossible || !divisor.has(0) {
        return whole_division(is_quotient, left, right);
    }
    let ty = right.value.machine();
    let is_zero = compare(Compare::Eq, right.value.clone(), Value::Int(ty, 0));
    let one = Value::Select(
        Box::new(is_zero.clone()),
        Box::new(Value::Int(ty, 1)),
        Box::new(right.value.clone()),
    );
    let result = whole_division(
        is_quotient,
        left,
        Typed {
            value: one,
            ..right
        },
    )?;
    let nothing = Value::Int(result.value.machine(), 0);
    let Kind::Int(range) = result.kind else {
        return None;
    };
    Some(Typed::int(
        Value::Select(Box::new(is_zero), Box::new(nothing), Box::new(result.value)),
        range.join(Range::new(0, 0)),
    ))
}

/// `%` as JavaScript defines it.
pub(super) fn remainder(left: Typed, right: Typed, zero_sign: bool) -> Typed {
    if let (Kind::Int(a), Kind::Int(b)) = (left.kind, right.kind) {
        if !b.has(0)
            && (a.lo >= 0 || !zero_sign)
            && let Some(result) = whole_division(false, left.clone(), right.clone())
        {
            return result;
        }
        if a.lo >= 0 && b.lo >= 0 && a.fits_32() && b.fits_32() {
            let ty = right.value.machine();
            let is_zero = compare(Compare::Eq, right.value.clone(), Value::Int(ty, 0));
            if let Some(result) =
                integer_division(false, left.clone(), right.clone(), ZeroDivisor::GivesZero)
            {
                return Typed::float(Value::Select(
                    Box::new(is_zero),
                    Box::new(Value::Float(f64::NAN)),
                    Box::new(result.into_double()),
                ));
            }
        }
    }
    let (a, b) = (left.into_double(), right.into_double());
    if let (Value::Float(a), Value::Float(b)) = (&a, &b) {
        return Typed::number(a % b);
    }
    Typed::float(binary(Op::FRem, a, b))
}

pub(super) fn negate(value: Typed, zero_sign: bool) -> Typed {
    match value.kind {
        Kind::Int(range) if !zero_sign || !range.has(0) => {
            arithmetic(Op::Sub, Typed::whole(0), value, false)
        }
        _ => match value.into_double() {
            Value::Float(value) => Typed::number(-value),
            value => Typed::float(binary(Op::FMul, value, Value::Float(-1.0))),
        },
    }
}

/// The smallest 2^n - 1 that is not below `value`.
fn all_ones(value: i128) -> i128 {
    (1i128 << (128 - value.leading_zeros())) - 1
}

/// `&`, `|`, `^` of two numbers.
pub(super) fn bitwise(op: Op, left: Typed, right: Typed) -> Typed {
    let ((left, a), (right, b)) = (left.int32(), right.int32());
    let fold = |x: i128, y: i128| match op {
        Op::And => x & y,
        Op::Or => x | y,
        _ => x ^ y,
    };
    if let (Value::Int(_, x), Value::Int(_, y)) = (&left, &right) {
        return Typed::whole(fold(*x, *y));
    }
    // `x | 0` only makes `x` an int32.
    if op == Op::Or && matches!(right, Value::Int(_, 0)) {
        return Typed::int(left, a);
    }
    let range = bitwise_range(op, a, b, Range::I32);
    Typed::int(binary(op, left, right), range)
}

fn bitwise_range(op: Op, a: Range, b: Range, all: Range) -> Range {
    match (op, a.lo >= 0, b.lo >= 0) {
        (Op::And, true, true) => Range::new(0, a.hi.min(b.hi)),
        (Op::And, true, false) => Range::new(0, a.hi),
        (Op::And, false, true) => Range::new(0, b.hi),
        (Op::Or | Op::Xor, true, true) => Range::new(0, all_ones(a.hi.max(b.hi))),
        _ => all,
    }
}

pub(super) fn bitwise_not(value: Typed) -> Typed {
    bitwise(Op::Xor, value, Typed::whole(-1))
}

/// `<<`, `>>` (`AShr`) and `>>>` (`LShr`) of two numbers.
pub(super) fn shift(op: Op, left: Typed, right: Typed) -> Typed {
    let is_unsigned = left.range().filter(|range| range.is_in(Range::U32));
    let (left, signed) = left.int32();
    let (right, _) = right.int32();
    let count = match right {
        Value::Int(ty, count) => Value::Int(ty, count & 31),
        count => binary(Op::And, count, Value::Int(Machine::I32, 31)),
    };
    if let (Value::Int(_, x), Value::Int(_, count)) = (&left, &count) {
        let x = *x as i32;
        return Typed::whole(match op {
            Op::Shl => (x << count) as i128,
            Op::AShr => (x >> count) as i128,
            _ => ((x as u32) >> count) as i128,
        });
    }
    let known = match count {
        Value::Int(_, count) => Some(count),
        _ => None,
    };
    let range = match op {
        Op::Shl => known
            .and_then(|count| signed.map(Range::new(count, count), |x, n| Some(x << n)))
            .filter(|range| range.is_in(Range::I32))
            .unwrap_or(Range::I32),
        Op::AShr => match known {
            Some(count) => Range::new(signed.lo >> count, signed.hi >> count),
            None => signed.join(Range::new(0, 0)),
        },
        _ => {
            let from = is_unsigned.unwrap_or(Range::U32);
            Range::new(0, from.hi >> known.unwrap_or(0))
        }
    };
    if known == Some(0) {
        return Typed::int(left, range);
    }
    Typed::int(binary(op, left, count), range)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Order {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// The integer that orders every whole number up to 2^53 as `limit` does in
/// `number order limit`. LLVM computes it once, before a loop that does not
/// change the limit, and the loop then compares integers.
pub(super) fn whole_limit(order: Order, limit: Typed) -> Typed {
    // `never` makes the comparison false, as NaN does.
    let (round, never) = match order {
        Order::Lt => (Intrinsic::Ceil, Range::I64.lo),
        Order::Le => (Intrinsic::Floor, Range::I64.lo),
        Order::Gt => (Intrinsic::Floor, Range::I64.hi),
        Order::Ge => (Intrinsic::Ceil, Range::I64.hi),
        Order::Eq | Order::Ne => return limit,
    };
    let limit = limit.value;
    let rounded = Value::Intrinsic(round, Machine::F64, vec![limit.clone()]);
    let whole = Value::Intrinsic(Intrinsic::ToInt64Saturating, Machine::I64, vec![rounded]);
    let is_number = compare(Compare::FEq, limit.clone(), limit);
    Typed::int(
        Value::Select(
            Box::new(is_number),
            Box::new(whole),
            Box::new(Value::Int(Machine::I64, never)),
        ),
        Range::I64,
    )
}

/// `+`, `-` or `*` of two integers without the rounding of a double, if 64 bits
/// hold every result.
pub(super) fn unrounded(op: Op, left: Typed, right: Typed) -> Option<Typed> {
    let (Kind::Int(a), Kind::Int(b)) = (left.kind, right.kind) else {
        return None;
    };
    let exact = exact_range(op, a, b)?;
    let has_room = exact.is_in(Range::U64) || exact.is_in(Range::I64);
    has_room.then(|| Typed::int(exact_integer(op, left, right, exact), exact))
}

/// The sides of a comparison, of which one can be `unrounded` or a bigint made
/// a number. Against an integer that no other one is rounded to, that makes no
/// difference.
pub(super) fn sides(left: Typed, right: Typed) -> (Typed, Typed) {
    let round = |value: Typed| match value.kind {
        Kind::Int(range) if !range.is_in(Range::EXACT) => Typed::float(value.into_double()),
        _ => value,
    };
    if let (Kind::Int(a), Kind::Int(b)) = (left.kind, right.kind) {
        let all = a.join(b);
        let has_room = all.is_in(Range::U64) || all.is_in(Range::I64);
        if has_room && (a.is_in(Range::UNIQUE) || b.is_in(Range::UNIQUE)) {
            return (left, right);
        }
    }
    (round(left), round(right))
}

/// A comparison of two values of one kind.
pub(super) fn ordered(order: Order, left: Typed, right: Typed) -> Value {
    let ranges = match (left.kind, right.kind) {
        (Kind::Int(a), Kind::Int(b)) | (Kind::Big(a), Kind::Big(b)) => Some(a.join(b)),
        (Kind::Bool, Kind::Bool) => Some(Range::new(0, 1)),
        _ => None,
    };
    let Some(range) = ranges else {
        let op = match order {
            Order::Eq => Compare::FEq,
            Order::Ne => Compare::FNe,
            Order::Lt => Compare::FLt,
            Order::Le => Compare::FLe,
            Order::Gt => Compare::FGt,
            Order::Ge => Compare::FGe,
        };
        return compare(op, left.into_double(), right.into_double());
    };
    let op = match (order, range.lo >= 0) {
        (Order::Eq, _) => Compare::Eq,
        (Order::Ne, _) => Compare::Ne,
        (Order::Lt, true) => Compare::ULt,
        (Order::Le, true) => Compare::ULe,
        (Order::Gt, true) => Compare::UGt,
        (Order::Ge, true) => Compare::UGe,
        (Order::Lt, false) => Compare::SLt,
        (Order::Le, false) => Compare::SLe,
        (Order::Gt, false) => Compare::SGt,
        (Order::Ge, false) => Compare::SGe,
    };
    if left.kind == Kind::Bool {
        return compare(op, left.value, right.value);
    }
    let ty = range.machine();
    compare(op, left.to(ty), right.to(ty))
}

// Bigints: a value is computed exactly while its range is known, or only in
// its low 64 bits where the use wraps it or trusts it to fit.

/// Exact `+ - * & | ^` of two bigints; `None` when the result can leave 128
/// bits.
pub(super) fn big_exact(op: Op, left: Typed, right: Typed) -> Option<Typed> {
    let (a, b) = (left.range()?, right.range()?);
    let limit = Range::new(i128::MIN / 2, i128::MAX / 2);
    match op {
        Op::Add | Op::Sub | Op::Mul => {
            let exact = exact_range(op, a, b).filter(|range| range.is_in(limit))?;
            Some(Typed::big(exact_integer(op, left, right, exact), exact))
        }
        _ => {
            let ty = a.join(b).machine();
            let all = match ty {
                Machine::I32 => Range::I32,
                Machine::I64 => Range::I64,
                _ => limit,
            };
            // Negative bigints have endless leading ones, so a mixed pair needs
            // a register that holds both as signed numbers.
            if a.lo.min(b.lo) < 0 && !a.join(b).is_in(all) {
                return None;
            }
            let range = bitwise_range(op, a, b, all);
            Some(Typed::big(binary(op, left.to(ty), right.to(ty)), range))
        }
    }
}

/// `/` (`SDiv`) or `%` (`SRem`) of two bigints of up to 64 bits. The divisor is
/// trusted not to be zero. `fits`: the result is trusted to fit 64 bits. Both
/// operands are read more than once: their caller made them plain reads.
pub(super) fn big_division(op: Op, left: Typed, right: Typed, fits: bool) -> Option<Typed> {
    let (a, b) = (left.range()?, right.range()?);
    let ty = a.join(b).machine();
    if ty == Machine::I128 {
        return None;
    }
    let is_quotient = op == Op::SDiv;
    if a.lo >= 0 && b.lo >= 0 {
        let op = if is_quotient { Op::UDiv } else { Op::URem };
        let hi = if is_quotient { a.hi } else { a.hi.min(b.hi) };
        return Some(Typed::big(
            binary(op, left.to(ty), right.to(ty)),
            Range::new(0, hi),
        ));
    }
    let size = a.lo.abs().max(a.hi.abs());
    let range = match is_quotient {
        true => Range::new(-size, size),
        false => Range::new(a.lo.min(0), a.hi.max(0)),
    };
    let smallest = if ty == Machine::I32 {
        Range::I32.lo
    } else {
        Range::I64.lo
    };
    if fits || a.lo > smallest || !b.has(-1) {
        return Some(Typed::big(binary(op, left.to(ty), right.to(ty)), range));
    }
    // The smallest integer divided by -1 does not fit its register.
    let wide = range.machine();
    let is_minus_one = compare(Compare::Eq, right.clone().to(ty), Value::Int(ty, -1));
    let divisor = Value::Select(
        Box::new(is_minus_one.clone()),
        Box::new(Value::Int(ty, 1)),
        Box::new(right.to(ty)),
    );
    let negated = match is_quotient {
        true => binary(Op::Sub, Value::Int(wide, 0), left.clone().to(wide)),
        false => Value::Int(wide, 0),
    };
    let divided = resize(binary(op, left.to(ty), divisor), wide, true);
    Some(Typed::big(
        Value::Select(Box::new(is_minus_one), Box::new(negated), Box::new(divided)),
        range,
    ))
}

/// The low 64 bits of `left op right`, from the low 64 bits of the operands.
pub(super) fn big_wrapped(op: Op, left: Value, right: Value) -> Value {
    if let (Value::Int(_, x), Value::Int(_, y)) = (&left, &right) {
        let (x, y) = (*x as i64, *y as i64);
        return Value::Int(
            Machine::I64,
            match op {
                Op::Add => x.wrapping_add(y),
                Op::Sub => x.wrapping_sub(y),
                Op::Mul => x.wrapping_mul(y),
                Op::And => x & y,
                Op::Or => x | y,
                _ => x ^ y,
            } as i128,
        );
    }
    binary(op, left, right)
}
