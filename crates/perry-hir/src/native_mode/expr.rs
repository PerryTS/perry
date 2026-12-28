//! From HIR expressions to typed values.

use anyhow::Result;

use super::body::{Body, Global, Signature, assigned_in};
use super::ir::{self, BinaryOp as Op, Callee, Cast, Compare, Intrinsic, Machine, Scalar, Value};
use super::number::{self, Kind, Order, Range, Typed, ZeroDivisor};
use crate::lower_bail;
use crate::types::LocalId;
use crate::{BinaryOp, CompareOp, Expr, LogicalOp, UnaryOp, UpdateOp};

/// What the code around an expression reads of its value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Use {
    Exact,
    /// Cannot tell `-0` from `0`.
    NoZeroSign,
    /// Applies `ToInt32`.
    Int32,
    /// Stores it in an integer type, trusted to fit.
    Trusted(Range),
    /// The same for a factor: where it does not fit, the other one is zero.
    TrustedFactor(Range),
    /// Keeps the low 64 bits of a bigint.
    Low64,
}

impl Use {
    fn of(ty: Scalar) -> Use {
        match ty.range() {
            Some((lo, hi)) => Use::Trusted(Range::new(lo, hi)),
            None => Use::Exact,
        }
    }
    fn zero_sign(self) -> bool {
        self == Use::Exact
    }
    /// The use of an operand whose zero sign reaches the result.
    fn operand(self) -> Use {
        if self.zero_sign() {
            Use::Exact
        } else {
            Use::NoZeroSign
        }
    }
}

fn is_plain(value: &Value) -> bool {
    match value {
        Value::Int(..) | Value::Float(_) | Value::Null | Value::Local(..) => true,
        Value::Cast(_, _, value) => is_plain(value),
        _ => false,
    }
}

fn select(test: Value, yes: Value, no: Value) -> Value {
    Value::Select(Box::new(test), Box::new(yes), Box::new(no))
}

fn no() -> Value {
    Value::Int(Machine::I1, 0)
}

/// What a test always gives, if the compiler knows it.
pub(super) fn known(test: &Value) -> Option<bool> {
    match test {
        Value::Int(Machine::I1, value) => Some(*value != 0),
        _ => None,
    }
}

fn not(test: Value) -> Value {
    match known(&test) {
        Some(is_true) => Value::Int(Machine::I1, !is_true as i128),
        None => number::compare(Compare::Eq, test, no()),
    }
}

/// `{ op, left, right }` of a constant step such as `i + 1`.
fn step_of(id: LocalId, value: &Expr) -> Option<i128> {
    let Expr::Binary {
        op, left, right, ..
    } = value
    else {
        return None;
    };
    match (op, &**left, &**right) {
        (BinaryOp::Add, Expr::LocalGet(from), Expr::Integer(by @ 0..=16)) if *from == id => {
            Some(*by as i128)
        }
        (BinaryOp::Sub, Expr::LocalGet(from), Expr::Integer(by @ 1..=16)) if *from == id => {
            Some(-(*by as i128))
        }
        _ => None,
    }
}

/// `+`, `-` or `*` of two numbers for this use of the result.
pub(super) fn sum(op: Op, left: Typed, right: Typed, usage: Use) -> Typed {
    if let Use::Trusted(range) | Use::TrustedFactor(range) = usage {
        let may_wrap = matches!(usage, Use::TrustedFactor(_));
        let (left, right) = (left.clone(), right.clone());
        if let Some(result) = number::trusted_arithmetic(op, left, right, range, may_wrap) {
            return result;
        }
    }
    number::arithmetic(op, left, right, usage.zero_sign())
}

impl<'a> Body<'a> {
    /// The value in the memory form of a declared type.
    pub(super) fn typed(&mut self, expr: &Expr, ty: Scalar) -> Result<Value> {
        if self.is_debug() {
            let mut before = Vec::new();
            if let Some(value) = self.checked_value(expr, ty, &mut before)? {
                let kind = Kind::of(ty);
                let value = value.trusted(ty);
                return Ok(Self::after(before, Typed { value, kind }).value);
            }
        }
        let value = self.expr(expr, Use::of(ty))?;
        self.fits(&value, Kind::of(ty))?;
        Ok(value.trusted(ty))
    }

    pub(super) fn fits(&self, value: &Typed, kind: Kind) -> Result<()> {
        if value.kind.join(kind).is_none() {
            lower_bail!(
                self.span(),
                "a {} cannot be used as a {} here",
                self.name(value.kind),
                self.name(kind)
            );
        }
        Ok(())
    }

    /// The value as something that can be read more than once.
    pub(super) fn keep(&mut self, value: Typed, out: &mut Vec<ir::Stmt>) -> Typed {
        if matches!(value.value, Value::Int(..) | Value::Float(_) | Value::Null) {
            return value;
        }
        let ty = value.value.machine();
        let slot = self.temp(ty);
        out.push(ir::Stmt::Set(slot, value.value));
        Typed {
            value: Value::Local(slot, ty),
            kind: value.kind,
        }
    }

    /// Both operands as plain reads, still evaluated left before right.
    fn plain(&mut self, left: Typed, right: Typed) -> (Vec<ir::Stmt>, Typed, Typed) {
        let mut before = Vec::new();
        if is_plain(&left.value) && is_plain(&right.value) {
            return (before, left, right);
        }
        let left = self.keep(left, &mut before);
        let right = self.keep(right, &mut before);
        (before, left, right)
    }

    pub(super) fn after(before: Vec<ir::Stmt>, value: Typed) -> Typed {
        if before.is_empty() {
            return value;
        }
        Typed {
            value: Value::After(before, Box::new(value.value)),
            kind: value.kind,
        }
    }

    fn read_global(index: u32, ty: Scalar) -> Typed {
        Self::from_memory(Value::Global(index, ty.machine()), ty)
    }

    /// A value in its memory form, as the arithmetic reads it.
    pub(super) fn from_memory(value: Value, ty: Scalar) -> Typed {
        let value = match ty {
            Scalar::F32 => Value::Cast(Cast::FpExt, Machine::F64, Box::new(value)),
            _ => value,
        };
        Typed {
            value,
            kind: Kind::of(ty),
        }
    }

    pub(super) fn read(&mut self, id: LocalId) -> Result<Typed> {
        match self.file.globals.get(&id) {
            Some(Global::Constant(value)) => return Ok(value.clone()),
            Some(Global::Variable(index, ty)) => return Ok(Self::read_global(*index, *ty)),
            None => {}
        }
        let Some(mut kind) = self.kinds.get(&id).copied() else {
            lower_bail!(self.span(), "this variable is read before it has a value");
        };
        let value = Value::Local(self.slot(id), kind.machine());
        if let (Kind::Int(range) | Kind::Big(range), Some(known)) = (&mut kind, self.facts.get(&id))
        {
            *range = range.meet(*known);
        }
        Ok(Typed { value, kind })
    }

    /// `id = value`; the result is what a read gives afterwards.
    pub(super) fn assign(
        &mut self,
        id: LocalId,
        value: &Expr,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Typed> {
        if let Some(by) = step_of(id, value).filter(|_| self.is_counter(id)) {
            let old = self.read(id)?;
            return self.set(id, number::step(old, by), true, out);
        }
        let ty = match self.file.globals.get(&id) {
            Some(Global::Variable(_, ty)) => Some(*ty),
            _ => self.declared.get(&id).copied(),
        };
        if ty.is_none() {
            if let Some(sum) = self.add_to(id, value)? {
                return self.put(id, sum, false, out);
            }
        }
        if let Some(ty) = ty.filter(|_| self.is_debug()) {
            if let Some(value) = self.checked_value(value, ty, out)? {
                return self.set(id, value, false, out);
            }
        }
        let value = self.expr(value, ty.map_or(Use::Exact, Use::of))?;
        self.set(id, value, false, out)
    }

    /// The integer of `Number(bigint)`, before it is rounded to a double;
    /// `None` when `expr` is something else or no value is rounded.
    fn whole(&mut self, expr: &Expr) -> Result<Option<Typed>> {
        let Expr::NumberCoerce(value) = expr else {
            return Ok(None);
        };
        if !self.is_big(value) {
            return Ok(None);
        }
        let value = self.expr(value, Use::Exact)?;
        match value.kind {
            Kind::Big(range) if range.fits_64() => Ok(Some(Typed::int(value.value, range))),
            _ => self.too_wide(),
        }
    }

    /// `const id = Number(bigint)`: a double, and beside it the integer that a
    /// comparison uses.
    pub(super) fn set_rounded(
        &mut self,
        id: LocalId,
        value: &Expr,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<bool> {
        if !matches!(self.declared.get(&id), None | Some(Scalar::F64)) {
            return Ok(false);
        }
        let Some(whole) = self.whole(value)? else {
            return Ok(false);
        };
        let whole = self.keep(whole, out);
        let number = match whole.kind {
            Kind::Int(range) if range.is_in(Range::EXACT) => whole,
            _ => {
                self.whole.insert(id, whole.clone());
                Typed::float(whole.to_double())
            }
        };
        self.set(id, number, false, out)?;
        Ok(true)
    }

    /// Sets a variable to a value that does not come from adding to it.
    fn set(
        &mut self,
        id: LocalId,
        value: Typed,
        is_step: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Typed> {
        if let Some(range) = value.range() {
            self.sums.start(id, range);
        }
        self.put(id, value, is_step, out)
    }

    fn put(
        &mut self,
        id: LocalId,
        value: Typed,
        is_step: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Typed> {
        if let Some(Global::Variable(index, ty)) = self.file.globals.get(&id) {
            self.fits(&value, Kind::of(*ty))?;
            out.push(ir::Stmt::SetGlobal(*index, value.trusted(*ty)));
            return Ok(Self::read_global(*index, *ty));
        }
        let kind = match self.declared.get(&id) {
            Some(ty) => {
                self.fits(&value, Kind::of(*ty))?;
                Kind::of(*ty)
            }
            None => self.grow(id, value.kind, is_step)?,
        };
        self.facts.remove(&id);
        if let (Kind::Int(all) | Kind::Big(all), Some(range)) = (kind, value.range()) {
            if range.is_in(all) {
                self.facts.insert(id, range);
            }
        }
        out.push(ir::Stmt::Set(self.slot(id), value.as_kind(kind)));
        self.read(id)
    }

    fn update(
        &mut self,
        id: LocalId,
        op: UpdateOp,
        prefix: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Typed> {
        let by = if op == UpdateOp::Increment { 1 } else { -1 };
        let old = self.read(id)?;
        let old = if prefix { old } else { self.keep(old, out) };
        let is_step = self.is_counter(id);
        let new = self.stepped_in(old.clone(), by, self.declared_type(id), is_step, out)?;
        let new = self.set(id, new, is_step, out)?;
        Ok(if prefix { new } else { old })
    }

    /// `old + by`, for a place of the type `declared` that trusts it to fit.
    pub(super) fn stepped_in(
        &mut self,
        old: Typed,
        by: i128,
        declared: Option<Scalar>,
        is_counter: bool,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Typed> {
        match declared.filter(|_| self.is_debug()) {
            Some(ty) => {
                let new = self.stepped(old, by, None, false)?;
                Ok(self.checked(new, ty, out))
            }
            None => self.stepped(old, by, declared, is_counter),
        }
    }

    /// `old + by`, for a place of the type `declared`.
    pub(super) fn stepped(
        &self,
        old: Typed,
        by: i128,
        declared: Option<Scalar>,
        is_counter: bool,
    ) -> Result<Typed> {
        match old.kind {
            Kind::Big(_) => {
                let one = Typed::big_literal(by);
                match declared {
                    Some(_) => Ok(self.wrapped(Op::Add, old, one)),
                    None => self.exact_big(Op::Add, old, one),
                }
            }
            Kind::Bool | Kind::Object(_) | Kind::Memory(_) => lower_bail!(
                self.span(),
                "a {} cannot be counted up or down",
                self.name(old.kind)
            ),
            _ if is_counter => Ok(number::step(old, by)),
            _ => {
                let one = Typed::whole(by);
                let trusted = declared.and_then(Scalar::range).and_then(|(lo, hi)| {
                    let range = Range::new(lo, hi);
                    number::trusted_arithmetic(Op::Add, old.clone(), one.clone(), range, false)
                });
                Ok(trusted.unwrap_or_else(|| number::arithmetic(Op::Add, old, one, true)))
            }
        }
    }

    fn declared_type(&self, id: LocalId) -> Option<Scalar> {
        match self.file.globals.get(&id) {
            Some(Global::Variable(_, ty)) => Some(*ty),
            _ => self.declared.get(&id).copied(),
        }
    }

    /// An expression evaluated only for what it does.
    pub(super) fn effect(&mut self, expr: &Expr, out: &mut Vec<ir::Stmt>) -> Result<()> {
        match expr {
            Expr::LocalSet(id, value) => {
                self.assign(*id, value, out)?;
            }
            Expr::Update { id, op, .. } => {
                self.update(*id, *op, true, out)?;
            }
            Expr::Sequence(exprs) => {
                for expr in exprs {
                    self.effect(expr, out)?;
                }
            }
            expr if self.write_element(expr, false, out)?.is_some() => {}
            expr if self.atomic(expr, false, out)?.is_some() => {}
            Expr::PropertySet { .. } | Expr::PutValueSet { .. } => {
                self.write_property(self.store(expr)?, out)?;
            }
            Expr::PropertyUpdate { .. } => {
                self.update_property(expr, false, out)?;
            }
            Expr::IndexUpdate { .. } => {
                self.update_element(expr, false, out)?;
            }
            Expr::Call { .. } | Expr::StaticMethodCall { .. } => {
                let value = match self.memory_call(expr)? {
                    Some(value) => value.value,
                    None => self.call(expr)?.0,
                };
                out.push(ir::Stmt::Do(value));
            }
            Expr::Void(expr) => self.effect(expr, out)?,
            expr => {
                let value = self.expr(expr, Use::Low64)?.value;
                out.push(ir::Stmt::Do(value));
            }
        }
        Ok(())
    }

    pub(super) fn condition(&mut self, expr: &Expr) -> Result<Value> {
        match expr {
            Expr::Logical {
                op: op @ (LogicalOp::And | LogicalOp::Or),
                left,
                right,
                ..
            } => {
                let is_and = *op == LogicalOp::And;
                let test = self.condition(left)?;
                if let Some(is_true) = known(&test) {
                    if is_true != is_and {
                        return Ok(test);
                    }
                    self.narrow(left, is_true)?;
                    return self.condition(right);
                }
                let skipped = self.facts.clone();
                self.narrow(left, is_and)?;
                let rest = self.condition(right)?;
                self.join_facts(&skipped);
                let (yes, no) = match is_and {
                    true => (rest, no()),
                    false => (Value::Int(Machine::I1, 1), rest),
                };
                Ok(Value::If(Box::new(test), Box::new(yes), Box::new(no)))
            }
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
            } => Ok(not(self.condition(operand)?)),
            Expr::BooleanCoerce(operand) => self.condition(operand),
            expr => Ok(self.expr(expr, Use::NoZeroSign)?.truth()),
        }
    }

    /// Records what `expr` being true (or false) says about locals.
    pub(super) fn narrow(&mut self, expr: &Expr, is_true: bool) -> Result<()> {
        let mut pending = vec![(expr, is_true)];
        while let Some((expr, is_true)) = pending.pop() {
            match expr {
                Expr::Logical {
                    op, left, right, ..
                } if (*op == LogicalOp::And && is_true) || (*op == LogicalOp::Or && !is_true) => {
                    pending.push((right.as_ref(), is_true));
                    if assigned_in(&[], &[Some(right)]).is_empty() {
                        pending.push((left.as_ref(), is_true));
                    }
                }
                Expr::Unary {
                    op: UnaryOp::Not,
                    operand,
                } => pending.push((operand.as_ref(), !is_true)),
                Expr::LocalGet(id) if is_true => {
                    self.narrow_local(*id, Order::Ne, Range::new(0, 0));
                }
                Expr::Compare {
                    op, left, right, ..
                } => {
                    let order = order_of(*op);
                    let order = if is_true { order } else { negated(order) };
                    if let Expr::LocalGet(id) = &**left {
                        if let Some(range) = self.range_of(right)? {
                            // A false comparison is also what NaN gives, but no
                            // operand with a range is NaN.
                            self.narrow_local(*id, order, range);
                        }
                    }
                    if let Expr::LocalGet(id) = &**right {
                        if let Some(range) = self.range_of(left)? {
                            self.narrow_local(*id, mirrored(order), range);
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn range_of(&mut self, expr: &Expr) -> Result<Option<Range>> {
        match expr {
            Expr::LocalGet(_)
            | Expr::Integer(_)
            | Expr::BigInt(_)
            | Expr::BigIntCoerce(_)
            | Expr::NumberCoerce(_)
            | Expr::Binary { .. } => {}
            Expr::PropertyGet {
                object, property, ..
            } if property == "length" => match self.type_of(object) {
                Some(Scalar::Numbers(_) | Scalar::Structs(_)) => {}
                _ => return Ok(None),
            },
            _ => return Ok(None),
        }
        let mut has_effect = false;
        crate::tdz_check::for_each_expr_in(expr, &mut |expr| {
            has_effect |= matches!(
                expr,
                Expr::LocalSet(..)
                    | Expr::Update { .. }
                    | Expr::Call { .. }
                    | Expr::StaticMethodCall { .. }
                    | Expr::PropertySet { .. }
                    | Expr::PropertyUpdate { .. }
                    | Expr::PutValueSet { .. }
                    | Expr::IndexSet { .. }
                    | Expr::IndexUpdate { .. }
                    | Expr::Uint8ArraySet { .. }
                    | Expr::BufferIndexSet { .. }
            );
        });
        if has_effect {
            return Ok(None);
        }
        Ok(self.expr(expr, Use::NoZeroSign)?.range())
    }

    fn narrow_local(&mut self, id: LocalId, order: Order, other: Range) {
        let Some(Kind::Int(all) | Kind::Big(all)) = self.kinds.get(&id).copied() else {
            return;
        };
        let now = self.facts.get(&id).map_or(all, |known| all.meet(*known));
        let (mut lo, mut hi) = (now.lo, now.hi);
        match order {
            Order::Lt => hi = hi.min(other.hi - 1),
            Order::Le => hi = hi.min(other.hi),
            Order::Gt => lo = lo.max(other.lo + 1),
            Order::Ge => lo = lo.max(other.lo),
            Order::Eq => (lo, hi) = (lo.max(other.lo), hi.min(other.hi)),
            Order::Ne => {
                if other.single() == Some(lo) {
                    lo += 1;
                } else if other.single() == Some(hi) {
                    hi -= 1;
                }
            }
        }
        // An empty range means this point is never reached.
        if lo <= hi {
            self.facts.insert(id, Range::new(lo, hi));
        }
    }

    pub(super) fn equal(&self, left: Typed, right: Typed) -> Result<Value> {
        self.compare(Order::Eq, left, right)
    }

    fn compare(&self, order: Order, left: Typed, right: Typed) -> Result<Value> {
        let as_big = |value: Typed| match value.kind {
            Kind::Int(range) => Typed::big(value.value, range),
            _ => value,
        };
        let (left, right) = match (left.kind, right.kind) {
            (Kind::Big(_), _) | (_, Kind::Big(_)) => (as_big(left), as_big(right)),
            _ => (left, right),
        };
        self.fits(&left, right.kind)?;
        if matches!(left.kind, Kind::Object(_) | Kind::Memory(_)) {
            let is_array = |value: &Typed| value.value.machine() == Machine::Array;
            if is_array(&left) && is_array(&right) {
                lower_bail!(
                    self.span(),
                    "an array can only be compared with `null` in native code"
                );
            }
            let op = match order {
                Order::Eq => Compare::Eq,
                Order::Ne => Compare::Ne,
                _ => lower_bail!(
                    self.span(),
                    "an object can only be compared with `===` and `!==`"
                ),
            };
            return Ok(number::compare(op, left.address(), right.address()));
        }
        if let (Some(_), Some(_)) = (left.range(), right.range()) {
            if let (Some(a), Some(b)) = (left.constant(), right.constant()) {
                let holds = match order {
                    Order::Eq => a == b,
                    Order::Ne => a != b,
                    Order::Lt => a < b,
                    Order::Le => a <= b,
                    Order::Gt => a > b,
                    Order::Ge => a >= b,
                };
                return Ok(Value::Int(Machine::I1, holds as i128));
            }
        }
        Ok(number::ordered(order, left, right))
    }

    pub(super) fn expr(&mut self, expr: &Expr, usage: Use) -> Result<Typed> {
        match expr {
            Expr::Integer(value) => Ok(Typed::number(*value as f64)),
            Expr::Number(value) => Ok(Typed::number(*value)),
            Expr::Bool(value) => Ok(Typed::bool(Value::Int(Machine::I1, *value as i128))),
            Expr::BigInt(digits) => match digits.parse::<i128>() {
                Ok(value) if Range::new(value, value).fits_64() => Ok(Typed::big_literal(value)),
                _ => lower_bail!(self.span(), "this bigint needs more than 64 bits"),
            },
            Expr::Null => Ok(Typed {
                value: Value::Null,
                kind: Kind::Object(None),
            }),
            Expr::This => self.this(),
            Expr::New {
                class_name,
                args,
                byte_offset,
                ..
            } => self.create(class_name, args, *byte_offset),
            Expr::PropertyGet {
                object,
                property,
                byte_offset,
                ..
            } => self.read_property(object, property, *byte_offset),
            Expr::IndexGet { .. } | Expr::Uint8ArrayGet { .. } | Expr::BufferIndexGet { .. } => {
                let value = self.read_element(expr)?;
                Ok(value.expect("a read of an element"))
            }
            Expr::IndexUpdate { .. } => {
                let mut before = Vec::new();
                let value = self.update_element(expr, true, &mut before)?;
                Ok(Self::after(before, value))
            }
            Expr::IndexSet { .. }
            | Expr::Uint8ArraySet { .. }
            | Expr::BufferIndexSet { .. }
            | Expr::PropertySet { .. }
            | Expr::PutValueSet { .. } => {
                let mut before = Vec::new();
                if let Some(value) = self.write_element(expr, true, &mut before)? {
                    return Ok(Self::after(before, value));
                }
                let value = self.write_property_value(self.store(expr)?, &mut before)?;
                Ok(Self::after(before, value))
            }
            Expr::PropertyUpdate { .. } => {
                let mut before = Vec::new();
                let value = self.update_property(expr, true, &mut before)?;
                Ok(Self::after(before, value))
            }
            Expr::LocalGet(id) => self.read(*id),
            Expr::ExternFuncRef { name, .. } => match self.file.imported_constants.get(name) {
                Some(value) => Ok(value.clone()),
                None => lower_bail!(
                    self.span(),
                    "`{name}` is not a constant or a function of a native file"
                ),
            },
            Expr::LocalSet(id, value) => {
                let mut before = Vec::new();
                let value = self.assign(*id, value, &mut before)?;
                Ok(Self::after(before, value))
            }
            Expr::Update { id, op, prefix } => {
                let mut before = Vec::new();
                let value = self.update(*id, *op, *prefix, &mut before)?;
                Ok(Self::after(before, value))
            }
            Expr::Sequence(exprs) => {
                let Some((last, first)) = exprs.split_last() else {
                    lower_bail!(self.span(), "an empty expression has no value");
                };
                let mut before = Vec::new();
                for expr in first {
                    self.effect(expr, &mut before)?;
                }
                let value = self.expr(last, usage)?;
                Ok(Self::after(before, value))
            }
            Expr::Binary {
                op,
                left,
                right,
                byte_offset,
            } => {
                self.at = *byte_offset;
                let value = match self.is_big(left) || self.is_big(right) {
                    true => self.big_binary(*op, left, right, usage),
                    false => self.binary(*op, left, right, usage),
                }?;
                // Operands move the position; what follows belongs to this one.
                self.at = *byte_offset;
                Ok(value)
            }
            Expr::Unary { op, operand } => self.unary(*op, operand, usage),
            Expr::Compare {
                op,
                left,
                right,
                byte_offset,
            } => {
                self.at = *byte_offset;
                let order = order_of(*op);
                let is_fixed = |body: &Self, expr: &Expr| matches!(expr, Expr::LocalGet(id) if body.is_fixed_in_loop(*id));
                let (left_is_fixed, right_is_fixed) = (is_fixed(self, left), is_fixed(self, right));
                let left = self.side(left)?;
                let right = self.side(right)?;
                let (mut left, mut right) = number::sides(left, right);
                match (left.kind, right.kind) {
                    (Kind::Int(_), Kind::Float) if right_is_fixed => {
                        right = number::whole_limit(order, right);
                    }
                    (Kind::Float, Kind::Int(_)) if left_is_fixed => {
                        left = number::whole_limit(mirrored(order), left);
                    }
                    _ => {}
                }
                Ok(Typed::bool(self.compare(order, left, right)?))
            }
            Expr::Logical {
                op, left, right, ..
            } => self.logical(*op, expr, left, right, usage),
            // Native code calls the built-in functions themselves.
            Expr::Conditional {
                condition,
                else_expr,
                ..
            } if matches!(**condition, Expr::NamespacePatched(_)) => self.expr(else_expr, usage),
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                let test = self.condition(condition)?;
                if let Some(is_true) = known(&test) {
                    self.narrow(condition, is_true)?;
                    return self.expr(if is_true { then_expr } else { else_expr }, usage);
                }
                let before = self.facts.clone();
                self.narrow(condition, true)?;
                let yes = self.expr(then_expr, usage)?;
                let after_yes = std::mem::replace(&mut self.facts, before);
                self.narrow(condition, false)?;
                let no = self.expr(else_expr, usage)?;
                self.join_facts(&after_yes);
                let kind = self.join_kinds(&yes, &no)?;
                Ok(Typed {
                    value: Value::If(
                        Box::new(test),
                        Box::new(yes.as_kind(kind)),
                        Box::new(no.as_kind(kind)),
                    ),
                    kind,
                })
            }
            Expr::Call { .. } | Expr::StaticMethodCall { .. } => {
                let mut before = Vec::new();
                if let Some(value) = self.atomic(expr, true, &mut before)? {
                    return Ok(Self::after(before, value));
                }
                if let Some(value) = self.memory_call(expr)? {
                    return Ok(value);
                }
                match self.call(expr)? {
                    (value, Some(ty)) => Ok(Self::from_memory(value, ty)),
                    (_, None) => lower_bail!(self.span(), "this function returns no value"),
                }
            }
            Expr::NativeMethodCall { byte_offset, .. } => {
                self.at = *byte_offset;
                match wrapping(expr) {
                    Some((is_signed, bits, value)) => self.wrap(is_signed, bits, value),
                    None => lower_bail!(self.span(), "native code cannot call this yet"),
                }
            }
            Expr::BooleanCoerce(_) => Ok(Typed::bool(self.condition(expr)?)),
            Expr::NumberCoerce(value) => {
                let value = self.expr(value, Use::Exact)?;
                self.to_number(value)
            }
            Expr::BigIntCoerce(value) => {
                let value = self.expr(value, Use::NoZeroSign)?;
                match (value.kind, usage) {
                    (Kind::Int(range), _) => Ok(Typed::big(value.value, range)),
                    (Kind::Bool, _) => Ok(Typed::big(value.value, Range::new(0, 1))),
                    (Kind::Big(_), _) => Ok(value),
                    (Kind::Float, Use::Trusted(range)) => {
                        Ok(Typed::big(value.as_kind(Kind::Big(range)), range))
                    }
                    (Kind::Float, _) => lower_bail!(
                        self.span(),
                        "this number may not be whole; store it in a variable of an integer \
                         type such as `u32` first"
                    ),
                    (Kind::Object(_) | Kind::Memory(_), _) => {
                        lower_bail!(self.span(), "an object is not a bigint")
                    }
                }
            }
            _ => self.math(expr, usage),
        }
    }

    fn to_number(&mut self, value: Typed) -> Result<Typed> {
        match value.kind {
            Kind::Bool => Ok(Typed::int(value.value, Range::new(0, 1))),
            Kind::Big(range) if range.is_in(Range::EXACT) => Ok(Typed::int(value.value, range)),
            Kind::Big(range) if !range.fits_64() => self.too_wide(),
            Kind::Big(_) => match value.constant() {
                Some(value) => Ok(Typed::float(Value::Float(value as f64))),
                None => Ok(Typed::float(value.to_double())),
            },
            Kind::Object(_) | Kind::Memory(_) => {
                lower_bail!(self.span(), "an object is not a number")
            }
            _ => Ok(value),
        }
    }

    fn join_kinds(&self, left: &Typed, right: &Typed) -> Result<Kind> {
        match left.kind.join(right.kind) {
            Some(kind) => Ok(kind),
            None => lower_bail!(
                self.span(),
                "this is a {} on one side and a {} on the other",
                self.name(left.kind),
                self.name(right.kind)
            ),
        }
    }

    fn logical(
        &mut self,
        op: LogicalOp,
        expr: &Expr,
        left: &Expr,
        right: &Expr,
        usage: Use,
    ) -> Result<Typed> {
        let before = self.facts.clone();
        // Whether the left side is zero is decided on its full value.
        let value = self.expr(left, usage.operand())?;
        if op == LogicalOp::Coalesce && !matches!(value.kind, Kind::Object(_) | Kind::Memory(_)) {
            lower_bail!(
                self.span(),
                "the left side of `??` is never `null`, so this is not needed"
            );
        }
        if value.kind == Kind::Bool {
            // The left side is lowered again as a condition; this copy has no
            // place in the output.
            self.facts = before;
            return Ok(Typed::bool(self.condition(expr)?));
        }
        let mut before = Vec::new();
        let value = self.keep(value, &mut before);
        let skipped = self.facts.clone();
        self.narrow(left, op == LogicalOp::And)?;
        let other = self.expr(right, usage)?;
        self.join_facts(&skipped);
        let kind = self.join_kinds(&value, &other)?;
        let test = Box::new(value.clone().truth());
        let (value, other) = (Box::new(value.as_kind(kind)), Box::new(other.as_kind(kind)));
        let value = match op {
            LogicalOp::And => Value::If(test, other, value),
            _ => Value::If(test, value, other),
        };
        Ok(Self::after(before, Typed { value, kind }))
    }

    fn unary(&mut self, op: UnaryOp, operand: &Expr, usage: Use) -> Result<Typed> {
        let is_big = self.is_big(operand);
        match op {
            UnaryOp::Not => {
                let test = self.condition(operand)?;
                Ok(Typed::bool(not(test)))
            }
            UnaryOp::Pos if !is_big => {
                let value = self.expr(operand, usage)?;
                self.to_number(value)
            }
            UnaryOp::Neg if !is_big => {
                let value = self.number(operand, usage.operand())?;
                Ok(number::negate(value, usage.zero_sign()))
            }
            UnaryOp::BitNot if !is_big => {
                let value = self.number(operand, Use::Int32)?;
                Ok(number::bitwise_not(value))
            }
            UnaryOp::Neg | UnaryOp::BitNot => {
                let from = Typed::big_literal(if op == UnaryOp::Neg { 0 } else { -1 });
                if matches!(usage, Use::Low64 | Use::Trusted(_)) {
                    let value = self.expr(operand, Use::Low64)?;
                    return Ok(self.wrapped(Op::Sub, from, value));
                }
                let value = self.expr(operand, Use::Exact)?;
                self.exact_big(Op::Sub, from, value)
            }
            UnaryOp::Pos => lower_bail!(self.span(), "`+` cannot take a bigint; use `Number(...)`"),
        }
    }

    /// An operand of number arithmetic.
    pub(super) fn number(&mut self, expr: &Expr, usage: Use) -> Result<Typed> {
        let value = self.expr(expr, usage)?;
        self.fits(&value, Kind::Float)?;
        Ok(value)
    }

    /// One side of a comparison: a sum or product of integers and a bigint made
    /// a number stay exact.
    fn side(&mut self, expr: &Expr) -> Result<Typed> {
        if let Expr::LocalGet(id) = expr {
            if let Some(whole) = self.whole.get(id) {
                return Ok(whole.clone());
            }
        }
        if let Some(whole) = self.whole(expr)? {
            return Ok(whole);
        }
        let Expr::Binary {
            op,
            left,
            right,
            byte_offset,
        } = expr
        else {
            return self.expr(expr, Use::NoZeroSign);
        };
        let op = match op {
            BinaryOp::Add => Op::Add,
            BinaryOp::Sub => Op::Sub,
            BinaryOp::Mul => Op::Mul,
            _ => return self.expr(expr, Use::NoZeroSign),
        };
        if self.is_big(left) || self.is_big(right) {
            return self.expr(expr, Use::NoZeroSign);
        }
        self.at = *byte_offset;
        let left = self.number(left, Use::NoZeroSign.operand())?;
        let right = self.number(right, Use::NoZeroSign.operand())?;
        self.at = *byte_offset;
        Ok(number::unrounded(op, left.clone(), right.clone())
            .unwrap_or_else(|| number::arithmetic(op, left, right, false)))
    }

    fn binary(&mut self, op: BinaryOp, left: &Expr, right: &Expr, usage: Use) -> Result<Typed> {
        let bits = match op {
            BinaryOp::BitAnd => Some(Op::And),
            BinaryOp::BitOr => Some(Op::Or),
            BinaryOp::BitXor => Some(Op::Xor),
            _ => None,
        };
        if let Some(op) = bits {
            let left = self.number(left, Use::Int32)?;
            let right = self.number(right, Use::Int32)?;
            return Ok(number::bitwise(op, left, right));
        }
        let shift = match op {
            BinaryOp::Shl => Some(Op::Shl),
            BinaryOp::Shr => Some(Op::AShr),
            BinaryOp::UShr => Some(Op::LShr),
            _ => None,
        };
        if let Some(op) = shift {
            let left = self.number(left, Use::Int32)?;
            let right = self.number(right, Use::Int32)?;
            return Ok(number::shift(op, left, right));
        }
        match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                let op = match op {
                    BinaryOp::Add => Op::Add,
                    BinaryOp::Sub => Op::Sub,
                    _ => Op::Mul,
                };
                let (left, right) = self.parts_of_a_sum(op, left, right, usage)?;
                Ok(sum(op, left, right, usage))
            }
            BinaryOp::Div => {
                let left = self.number(left, usage.operand())?;
                let right = self.number(right, Use::Exact)?;
                self.division(true, left, right, usage)
            }
            BinaryOp::Mod => {
                let left = self.number(left, usage.operand())?;
                let right = self.number(right, Use::NoZeroSign)?;
                self.division(false, left, right, usage)
            }
            _ => lower_bail!(self.span(), "`**` is not available in native code yet"),
        }
    }

    /// The operands of `+`, `-` or `*` for this use of the result.
    pub(super) fn parts_of_a_sum(
        &mut self,
        op: Op,
        left: &Expr,
        right: &Expr,
        usage: Use,
    ) -> Result<(Typed, Typed)> {
        let (left_use, right_use) = self.parts_of_a_trusted_result(op, left, right, usage);
        Ok((self.number(left, left_use)?, self.number(right, right_use)?))
    }

    /// What is known about the operands of a result that is trusted to fit:
    /// two parts of a sum fit as well when neither is negative.
    fn parts_of_a_trusted_result(
        &self,
        op: Op,
        left: &Expr,
        right: &Expr,
        usage: Use,
    ) -> (Use, Use) {
        let otherwise = (usage.operand(), usage.operand());
        let (range, is_factor) = match usage {
            Use::Trusted(range) => (range, false),
            Use::TrustedFactor(range) => (range, true),
            _ => return otherwise,
        };
        if !self.is_natural(left) || !self.is_natural(right) {
            return otherwise;
        }
        let part = match (op, right) {
            (Op::Add, _) if !is_factor => Use::Trusted(Range::new(0, range.hi)),
            (Op::Add | Op::Mul, _) => Use::TrustedFactor(Range::new(0, range.hi)),
            (_, Expr::Integer(by)) => {
                let range = Range::new(0, range.hi + *by as i128);
                let part = match is_factor {
                    true => Use::TrustedFactor(range),
                    false => Use::Trusted(range),
                };
                return (part, usage.operand());
            }
            _ => return otherwise,
        };
        (part, part)
    }

    /// Whether an expression is surely a whole number that is not negative.
    fn is_natural(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Integer(value) => *value >= 0,
            Expr::LocalGet(id) if !self.file.globals.contains_key(id) => {
                let known = self.facts.get(id).is_some_and(|range| range.lo >= 0);
                match self.kinds.get(id) {
                    Some(Kind::Int(range)) => known || range.lo >= 0,
                    _ => false,
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => match op {
                BinaryOp::UShr => true,
                BinaryOp::Add | BinaryOp::Mul | BinaryOp::Mod => {
                    crate::walker::all_expr_children(expr,|child|self.is_natural(child))
                }
                BinaryOp::BitAnd => [left, right]
                    .iter()
                    .any(|side| matches!(***side, Expr::Integer(mask) if (0..=i64::from(i32::MAX)).contains(&mask))),
                _ => false,
            },
            Expr::PropertyGet {
                object, property, ..
            } if property == "length" => matches!(
                self.type_of(object),
                Some(Scalar::Numbers(_) | Scalar::Structs(_))
            ),
            _ => matches!(self.type_of(expr), Some(Scalar::U8 | Scalar::U16 | Scalar::U32)),
        }
    }

    /// `/` or `%` of two numbers. In integer registers where the use cuts the
    /// result to a whole number or trusts it to be one.
    fn division(
        &mut self,
        is_quotient: bool,
        left: Typed,
        right: Typed,
        usage: Use,
    ) -> Result<Typed> {
        let (before, left, right) = self.plain(left, right);
        let zero = match usage {
            Use::Trusted(_) => Some(ZeroDivisor::Impossible),
            Use::Int32 => Some(ZeroDivisor::GivesZero),
            _ => None,
        };
        let whole = zero.and_then(|zero| {
            number::integer_division(is_quotient, left.clone(), right.clone(), zero)
        });
        let value = match whole {
            Some(value) => value,
            None if is_quotient => number::divide(left, right),
            None => number::remainder(left, right, usage.zero_sign()),
        };
        Ok(Self::after(before, value))
    }

    /// `Math.floor` or `Math.trunc` of a quotient, in integer registers.
    fn whole_quotient(
        &mut self,
        is_floor: bool,
        left: &Expr,
        right: &Expr,
        usage: Use,
    ) -> Result<Typed> {
        let left = self.number(left, Use::Exact)?;
        let right = self.number(right, Use::Exact)?;
        let (before, left, right) = self.plain(left, right);
        let zero = match (usage, right.range()) {
            (Use::Trusted(_), _) => Some(ZeroDivisor::Impossible),
            (Use::Int32, _) => Some(ZeroDivisor::GivesZero),
            (_, Some(range)) if !range.has(0) => Some(ZeroDivisor::Impossible),
            _ => None,
        };
        let is_positive = |value: &Typed| value.range().is_some_and(|range| range.lo >= 0);
        let same_result = match is_floor {
            _ if is_positive(&left) && is_positive(&right) => true,
            true => false,
            false => !usage.zero_sign(),
        };
        let whole = zero
            .filter(|_| same_result)
            .and_then(|zero| number::integer_division(true, left.clone(), right.clone(), zero));
        let value = match whole {
            Some(value) => value,
            None => {
                let round = if is_floor {
                    Intrinsic::Floor
                } else {
                    Intrinsic::Trunc
                };
                float_call(round, vec![number::divide(left, right).to_double()])
            }
        };
        Ok(Self::after(before, value))
    }

    fn math(&mut self, expr: &Expr, usage: Use) -> Result<Typed> {
        let round = match expr {
            Expr::MathFloor(value) => Some((Intrinsic::Floor, value)),
            Expr::MathCeil(value) => Some((Intrinsic::Ceil, value)),
            Expr::MathTrunc(value) => Some((Intrinsic::Trunc, value)),
            _ => None,
        };
        if let Some((round, value)) = round {
            if let Expr::Binary {
                op: BinaryOp::Div,
                left,
                right,
                ..
            } = &**value
            {
                if round != Intrinsic::Ceil && !self.is_big(left) {
                    return self.whole_quotient(round == Intrinsic::Floor, left, right, usage);
                }
            }
            let value = self.number(value, usage.operand())?;
            return Ok(match value.kind {
                Kind::Int(_) => value,
                _ => float_call(round, vec![value.to_double()]),
            });
        }
        match expr {
            Expr::MathSqrt(value) => {
                let value = self.number(value, Use::Exact)?;
                Ok(float_call(Intrinsic::Sqrt, vec![value.to_double()]))
            }
            Expr::MathFround(value) => {
                let value = self.number(value, Use::Exact)?.to_double();
                let narrow = Value::Cast(Cast::FpTrunc, Machine::F32, Box::new(value));
                Ok(Typed::float(Value::Cast(
                    Cast::FpExt,
                    Machine::F64,
                    Box::new(narrow),
                )))
            }
            Expr::MathRound(value) => {
                let value = self.number(value, usage.operand())?;
                if matches!(value.kind, Kind::Int(_)) {
                    return Ok(value);
                }
                let mut before = Vec::new();
                let value = self.keep(value, &mut before).value;
                let up = float_call(Intrinsic::Ceil, vec![value.clone()]);
                let up = self.keep(up, &mut before).value;
                let less = |by| number::binary(Op::FSub, up.clone(), Value::Float(by));
                let is_past = number::compare(Compare::FGt, less(0.5), value);
                let rounded = select(is_past, less(1.0), up.clone());
                Ok(Self::after(before, Typed::float(rounded)))
            }
            Expr::MathAbs(value) => {
                let value = self.number(value, Use::NoZeroSign)?;
                let Kind::Int(range) = value.kind else {
                    return Ok(float_call(Intrinsic::Abs, vec![value.to_double()]));
                };
                if range.lo >= 0 {
                    return Ok(value);
                }
                let mut before = Vec::new();
                let value = self.keep(value, &mut before);
                let negative = number::negate(value.clone(), false);
                let size = Range::new(0, range.lo.abs().max(range.hi.abs()));
                let ty = size.join(range).machine();
                let is_negative = self.compare(Order::Lt, value.clone(), Typed::whole(0))?;
                let result = select(is_negative, negative.to(ty), value.to(ty));
                Ok(Self::after(before, Typed::int(result, size)))
            }
            Expr::MathMin(values) => self.extreme(false, values),
            Expr::MathMax(values) => self.extreme(true, values),
            Expr::MathImul(left, right) => {
                let (left, _) = self.number(left, Use::Int32)?.int32();
                let (right, _) = self.number(right, Use::Int32)?.int32();
                let product = number::binary(Op::Mul, left, right);
                Ok(Typed::int(product, Range::I32))
            }
            Expr::MathClz32(value) => {
                let (value, _) = self.number(value, Use::Int32)?.int32();
                let count = Intrinsic::CountLeadingZeros;
                Ok(Typed::int(
                    Value::Intrinsic(count, Machine::I32, vec![value]),
                    Range::new(0, 32),
                ))
            }
            _ => lower_bail!(self.span(), "native code cannot do this yet"),
        }
    }

    fn extreme(&mut self, is_max: bool, values: &[Expr]) -> Result<Typed> {
        let mut before = Vec::new();
        let mut kept = Vec::new();
        for value in values {
            let value = self.number(value, Use::Exact)?;
            kept.push(self.keep(value, &mut before));
        }
        let mut kept = kept.into_iter();
        let Some(mut result) = kept.next() else {
            let nothing = if is_max {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
            return Ok(Typed::float(Value::Float(nothing)));
        };
        for value in kept {
            result = match (result.kind, value.kind) {
                (Kind::Int(a), Kind::Int(b)) => {
                    let order = if is_max { Order::Gt } else { Order::Lt };
                    let range = match is_max {
                        true => Range::new(a.lo.max(b.lo), a.hi.max(b.hi)),
                        false => Range::new(a.lo.min(b.lo), a.hi.min(b.hi)),
                    };
                    let ty = a.join(b).machine();
                    let is_first = self.compare(order, result.clone(), value.clone())?;
                    let chosen = select(is_first, result.to(ty), value.to(ty));
                    self.keep(Typed::int(chosen, range), &mut before)
                }
                _ => {
                    let op = if is_max {
                        Intrinsic::Maximum
                    } else {
                        Intrinsic::Minimum
                    };
                    float_call(op, vec![result.to_double(), value.to_double()])
                }
            };
        }
        Ok(Self::after(before, result))
    }

    fn store<'e>(&self, expr: &'e Expr) -> Result<(&'e Expr, &'e str, &'e Expr)> {
        match super::class::store(expr) {
            Some(parts) => Ok(parts),
            None => lower_bail!(self.span(), "native code cannot do this yet"),
        }
    }

    pub(super) fn callee(&self, callee: &Expr) -> Option<&'a (Callee, Signature)> {
        match callee {
            Expr::FuncRef(id) => self.file.functions.get(id),
            Expr::ExternFuncRef { name, .. } => self.file.imports.get(name),
            _ => None,
        }
    }

    /// A call of a function of the memory package that has a value.
    fn memory_call(&mut self, expr: &Expr) -> Result<Option<Typed>> {
        let Expr::Call {
            callee,
            args,
            byte_offset,
            ..
        } = expr
        else {
            return Ok(None);
        };
        self.at = *byte_offset;
        match self.callee(callee) {
            Some(_) => Ok(None),
            None => self.built_in(callee, args),
        }
    }

    fn call(&mut self, expr: &Expr) -> Result<(Value, Option<Scalar>)> {
        if let Expr::StaticMethodCall {
            class_name,
            method_name,
            args,
            byte_offset,
            ..
        } = expr
        {
            self.at = *byte_offset;
            return self.call_static(class_name, method_name, args);
        }
        let Expr::Call {
            callee,
            args,
            byte_offset,
            ..
        } = expr
        else {
            lower_bail!(self.span(), "native code cannot do this yet");
        };
        self.at = *byte_offset;
        if let Expr::PropertyGet {
            object, property, ..
        } = &**callee
        {
            return self.call_method(object, property, args);
        }
        let Some(target) = self.callee(callee) else {
            if crate::tdz_check::is_dead_zone_callee(callee) {
                lower_bail!(self.span(), "this uses a variable before it is declared");
            }
            if let Expr::ExternFuncRef { name, .. } = &**callee {
                match self.file.memory_functions.get(name).map(String::as_str) {
                    Some("free") => return self.free(args),
                    Some("join") => return self.join(args),
                    Some(_) => {
                        lower_bail!(self.span(), "`{name}` is not available in native code yet")
                    }
                    None => {}
                }
                lower_bail!(
                    self.span(),
                    "`{name}` is not a function of a native file, so native code cannot call it"
                );
            }
            lower_bail!(self.span(), "native code cannot call this yet");
        };
        self.call_with(target, None, args)
    }

    /// A call of a native function; `this` goes before the arguments.
    pub(super) fn call_with(
        &mut self,
        (target, signature): &(Callee, Signature),
        this: Option<Value>,
        args: &[Expr],
    ) -> Result<(Value, Option<Scalar>)> {
        let params = &signature.params[this.iter().count()..];
        if args.len() != params.len() {
            lower_bail!(
                self.span(),
                "this function takes {} arguments, not {}",
                params.len(),
                args.len()
            );
        }
        if let Callee::External(index) = target {
            return self.call_external(*index, signature, args);
        }
        let mut values: Vec<Value> = this.into_iter().collect();
        for (arg, ty) in args.iter().zip(params) {
            values.push(self.typed(arg, *ty)?);
        }
        let ty = signature.result;
        Ok((Value::Call(*target, ty.map(Scalar::machine), values), ty))
    }

    // Bigints.

    /// Whether an expression gives a bigint.
    pub(super) fn is_big(&self, expr: &Expr) -> bool {
        let mut expr = expr;
        loop {
            expr = match expr {
                Expr::Binary { left, .. } => left,
                Expr::Unary { op, operand } if *op != UnaryOp::Not => operand,
                Expr::Logical { right, .. } => right,
                Expr::Conditional { else_expr, .. } => else_expr,
                Expr::Sequence(parts) => match parts.last() {
                    Some(last) => last,
                    None => return false,
                },
                _ => break,
            };
        }
        match expr {
            Expr::BigInt(_) | Expr::BigIntCoerce(_) => true,
            Expr::LocalGet(id) | Expr::LocalSet(id, _) | Expr::Update { id, .. } => {
                match self.file.globals.get(id) {
                    Some(Global::Constant(value)) => matches!(value.kind, Kind::Big(_)),
                    Some(Global::Variable(_, ty)) => matches!(Kind::of(*ty), Kind::Big(_)),
                    None => matches!(self.kinds.get(id), Some(Kind::Big(_))),
                }
            }
            Expr::NativeMethodCall { .. } => wrapping(expr).is_some(),
            Expr::Call { .. }
            | Expr::StaticMethodCall { .. }
            | Expr::PropertyGet { .. }
            | Expr::PropertySet { .. }
            | Expr::PutValueSet { .. }
            | Expr::PropertyUpdate { .. }
            | Expr::IndexGet { .. }
            | Expr::IndexSet { .. }
            | Expr::IndexUpdate { .. }
            | Expr::BufferIndexGet { .. }
            | Expr::BufferIndexSet { .. } => {
                matches!(self.type_of(expr), Some(Scalar::U64 | Scalar::I64))
            }
            Expr::ExternFuncRef { name, .. } => self
                .file
                .imported_constants
                .get(name)
                .is_some_and(|value| matches!(value.kind, Kind::Big(_))),
            _ => false,
        }
    }

    fn too_wide<T>(&self) -> Result<T> {
        lower_bail!(
            self.span(),
            "this bigint can need more than 64 bits here; store it in a `u64` or `i64` \
             variable first, or wrap it with `BigInt.asUintN(64, ...)`"
        )
    }

    fn exact_big(&self, op: Op, left: Typed, right: Typed) -> Result<Typed> {
        self.fits(&left, right.kind)?;
        match number::big_exact(op, left, right) {
            Some(value) => Ok(value),
            None => self.too_wide(),
        }
    }

    /// The low 64 bits of a result, in the range that makes no claim.
    fn wrapped(&self, op: Op, left: Typed, right: Typed) -> Typed {
        let value = number::big_wrapped(op, left.to(Machine::I64), right.to(Machine::I64));
        Typed::big(value, Range::U64)
    }

    pub(super) fn big(&mut self, expr: &Expr, usage: Use) -> Result<Typed> {
        let value = self.expr(expr, usage)?;
        self.fits(&value, Kind::Big(Range::U64))?;
        Ok(value)
    }

    fn big_binary(&mut self, op: BinaryOp, left: &Expr, right: &Expr, usage: Use) -> Result<Typed> {
        let keeps_low = matches!(usage, Use::Low64 | Use::Trusted(_));
        let simple = match op {
            BinaryOp::Add => Some(Op::Add),
            BinaryOp::Sub => Some(Op::Sub),
            BinaryOp::Mul => Some(Op::Mul),
            BinaryOp::BitAnd => Some(Op::And),
            BinaryOp::BitOr => Some(Op::Or),
            BinaryOp::BitXor => Some(Op::Xor),
            _ => None,
        };
        if let Some(op) = simple {
            if keeps_low {
                let left = self.big(left, Use::Low64)?;
                let right = self.big(right, Use::Low64)?;
                let mask = right.constant().filter(|mask| op == Op::And && *mask >= 0);
                let mut value = self.wrapped(op, left, right);
                if let Some(mask) = mask {
                    value.kind = Kind::Big(Range::new(0, mask));
                }
                return Ok(value);
            }
            let left = self.big(left, Use::Exact)?;
            let right = self.big(right, Use::Exact)?;
            return self.exact_big(op, left, right);
        }
        match op {
            BinaryOp::Div | BinaryOp::Mod => {
                let left = self.big(left, Use::Exact)?;
                let right = self.big(right, Use::Exact)?;
                if right.constant() == Some(0) {
                    lower_bail!(self.span(), "this divides by zero");
                }
                let (mut before, left, right) = self.plain(left, right);
                if self.is_debug() && right.can_be_zero() {
                    let test = right.clone().truth();
                    self.require(test, ir::Problem::DivisionByZero, &mut before);
                }
                let op = if op == BinaryOp::Div {
                    Op::SDiv
                } else {
                    Op::SRem
                };
                let fits = op == Op::SDiv && matches!(usage, Use::Trusted(_));
                match number::big_division(op, left, right, fits) {
                    Some(value) => Ok(Self::after(before, value)),
                    None => self.too_wide(),
                }
            }
            BinaryOp::Shl | BinaryOp::Shr => {
                let is_left = op == BinaryOp::Shl;
                let from = if is_left && keeps_low {
                    Use::Low64
                } else {
                    Use::Exact
                };
                let left = self.big(left, from)?;
                let count = self.big(right, Use::Exact)?;
                self.big_shift(is_left, keeps_low, left, count)
            }
            _ => lower_bail!(self.span(), "this operator is not available for a bigint"),
        }
    }

    fn big_shift(
        &mut self,
        is_left: bool,
        keeps_low: bool,
        left: Typed,
        count: Typed,
    ) -> Result<Typed> {
        let (Kind::Big(range), Kind::Big(counts)) = (left.kind, count.kind) else {
            return self.too_wide();
        };
        if counts.lo < 0 {
            lower_bail!(
                self.span(),
                "this shift count can be negative; use a `u64` or a `u32` in `BigInt(...)`"
            );
        }
        if is_left && !keeps_low {
            let factor = u32::try_from(counts.hi).ok().filter(|count| *count < 126);
            let limit = Range::new(i128::MIN / 4, i128::MAX / 4);
            let shifted = |value: i128| factor.and_then(|count| value.checked_mul(1 << count));
            let (Some(lo), Some(hi)) = (shifted(range.lo.min(0)), shifted(range.hi.max(0))) else {
                return self.too_wide();
            };
            let exact = Range::new(lo, hi);
            if !exact.is_in(limit) {
                return self.too_wide();
            }
            // A register wider than the count, whatever the value needs.
            let ty = match (exact.join(range).machine(), counts.hi) {
                (_, 64..) => Machine::I128,
                (Machine::I32, 32..) => Machine::I64,
                (ty, _) => ty,
            };
            let value = number::binary(Op::Shl, left.to(ty), count.to(ty));
            return Ok(Typed::big(value, exact));
        }
        let ty = if is_left {
            Machine::I64
        } else {
            range.machine()
        };
        let last = ty.bits() as i128 - 1;
        let op = match (is_left, range.lo < 0) {
            (true, _) => Op::Shl,
            (false, true) => Op::AShr,
            (false, false) => Op::LShr,
        };
        // Shifting by the width or more is not defined for a register. Only the
        // test for that reads both sides more than once.
        let can_be_far = counts.hi > last;
        let (before, left, count) = match can_be_far {
            true => self.plain(left, count),
            false => (Vec::new(), left, count),
        };
        let is_far = can_be_far.then(|| {
            let last = Typed::big_literal(last);
            number::ordered(Order::Gt, count.clone(), last)
        });
        let shift = |by: Value| number::binary(op, left.clone().to(ty), by);
        let value = match is_far {
            None => shift(count.to(ty)),
            Some(is_far) => {
                let all = match op {
                    Op::AShr => shift(Value::Int(ty, last)),
                    _ => Value::Int(ty, 0),
                };
                let near = select(is_far.clone(), Value::Int(ty, 0), count.to(ty));
                select(is_far, all, shift(near))
            }
        };
        let result = match (is_left, range.lo < 0) {
            (true, _) => Range::U64,
            (false, true) => range.join(Range::new(0, 0)),
            (false, false) => Range::new(0, range.hi >> counts.lo.min(127) as u32),
        };
        Ok(Self::after(before, Typed::big(value, result)))
    }

    /// `BigInt.asUintN(bits, value)` and `BigInt.asIntN(bits, value)`.
    fn wrap(&mut self, is_signed: bool, bits: &Expr, value: &Expr) -> Result<Typed> {
        let Expr::Integer(bits @ 1..=64) = bits else {
            lower_bail!(
                self.span(),
                "the first argument of this function is a number from 1 to 64 in native code"
            );
        };
        let value = self.big(value, Use::Low64)?;
        let range = match is_signed {
            true => Range::new(-(1 << (bits - 1)), (1 << (bits - 1)) - 1),
            false => Range::new(0, (1 << bits) - 1),
        };
        let value = value.to(Machine::I64);
        let unused = Value::Int(Machine::I64, 64 - *bits as i128);
        let value = match (is_signed, bits) {
            (_, 64) => value,
            (false, _) => number::binary(Op::And, value, Value::Int(Machine::I64, range.hi)),
            (true, _) => {
                let top = number::binary(Op::Shl, value, unused.clone());
                number::binary(Op::AShr, top, unused)
            }
        };
        Ok(Typed::big(value, range))
    }
}

fn float_call(op: Intrinsic, args: Vec<Value>) -> Typed {
    Typed::float(Value::Intrinsic(op, Machine::F64, args))
}

/// The parts of a call of `BigInt.asUintN` or `BigInt.asIntN`.
fn wrapping(expr: &Expr) -> Option<(bool, &Expr, &Expr)> {
    let Expr::NativeMethodCall {
        module,
        method,
        args,
        ..
    } = expr
    else {
        return None;
    };
    let is_signed = match method.as_str() {
        "asUintN" => false,
        "asIntN" => true,
        _ => return None,
    };
    match args.as_slice() {
        [bits, value] if module == "bigint" => Some((is_signed, bits, value)),
        _ => None,
    }
}

fn order_of(op: CompareOp) -> Order {
    match op {
        CompareOp::Eq | CompareOp::LooseEq => Order::Eq,
        CompareOp::Ne | CompareOp::LooseNe => Order::Ne,
        CompareOp::Lt => Order::Lt,
        CompareOp::Le => Order::Le,
        CompareOp::Gt => Order::Gt,
        CompareOp::Ge => Order::Ge,
    }
}

fn negated(order: Order) -> Order {
    match order {
        Order::Eq => Order::Ne,
        Order::Ne => Order::Eq,
        Order::Lt => Order::Ge,
        Order::Le => Order::Gt,
        Order::Gt => Order::Le,
        Order::Ge => Order::Lt,
    }
}

/// The order that holds with the two sides swapped.
fn mirrored(order: Order) -> Order {
    match order {
        Order::Lt => Order::Gt,
        Order::Le => Order::Ge,
        Order::Gt => Order::Lt,
        Order::Ge => Order::Le,
        same => same,
    }
}
