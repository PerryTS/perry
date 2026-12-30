//! Debug builds: every access, index and trusted value is checked, and each
//! check knows its place in the source.

use anyhow::Result;
use std::collections::HashMap;

use super::body::Body;
use super::expr::Use;
use super::ir::{self, BinaryOp as Op, Callee, Cast, Compare, Intrinsic, Machine};
use super::ir::{Problem, Report, Scalar, Value};
use super::number::{self, Kind, Order, Range, Typed};
use crate::{BinaryOp, Expr};

/// The places of a program that can be reported, numbered from 1.
#[derive(Default)]
pub(super) struct Sites {
    numbers: HashMap<String, u32>,
    pub names: Vec<String>,
}

impl Sites {
    fn number(&mut self, name: String) -> u32 {
        let next = self.names.len() as u32 + 1;
        *self.numbers.entry(name).or_insert_with_key(|name| {
            self.names.push(name.clone());
            next
        })
    }
}

impl Body<'_> {
    pub(super) fn is_debug(&self) -> bool {
        self.file.place.is_some()
    }

    /// The number of the current place, in a debug build.
    fn site(&self) -> Option<u32> {
        let place = self.file.place?;
        Some(self.program.sites.borrow_mut().number(place(self.at)))
    }

    /// The arguments of a call that allocates or frees.
    pub(super) fn with_site(&self, mut args: Vec<Value>) -> Vec<Value> {
        let site = self
            .site()
            .map(|site| Value::Int(Machine::I32, site as i128));
        args.extend(site);
        args
    }

    pub(super) fn require(&self, test: Value, problem: Problem, out: &mut Vec<ir::Stmt>) {
        let report = self.site().map(|site| Box::new(Report { problem, site }));
        out.push(ir::Stmt::Require(test, report));
    }

    /// The address, checked in a debug build before `bytes` are used there.
    pub(super) fn memory(&self, address: Value, bytes: Value) -> Value {
        if !self.is_debug() {
            return address;
        }
        let args = self.with_site(vec![address, bytes]);
        Value::Call(Callee::CheckMemory, Some(Machine::Ptr), args)
    }

    /// An object whose fields are used now.
    pub(super) fn live(&self, object: Value, class: u32) -> Value {
        let size = self.program.structs[class as usize].size;
        self.memory(object, Value::Int(Machine::I64, size as i128))
    }

    /// An index of an array of this length, checked to be inside.
    pub(super) fn checked_index(
        &mut self,
        index: &Expr,
        length: Value,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Value> {
        let index = self.expr(index, Use::Exact)?;
        let index = self.keep(index, out);
        let length = Typed::int(length, Range::U32);
        let exact = index.clone().into_double();
        let whole = Value::Intrinsic(Intrinsic::Trunc, Machine::F64, vec![exact.clone()]);
        let limit = length.into_double();
        let is_inside = [
            number::compare(Compare::FLt, exact.clone(), limit.clone()),
            number::compare(Compare::FEq, exact.clone(), whole),
        ]
        .into_iter()
        .fold(
            number::compare(Compare::FGe, exact.clone(), Value::Float(0.0)),
            |all, test| number::binary(Op::And, all, test),
        );
        self.require(is_inside, Problem::Index(exact, limit), out);
        Ok(match index.kind {
            Kind::Float => index.into_kind(Kind::Int(Range::new(-1, number::EXACT))),
            _ => index.to(Machine::I64),
        })
    }

    /// A value checked to be one of a type.
    pub(super) fn checked(&mut self, value: Typed, ty: Scalar, out: &mut Vec<ir::Stmt>) -> Typed {
        let is_f32 = ty == Scalar::F32 && matches!(value.kind, Kind::Int(_) | Kind::Float);
        let limits = ty.range().map(|(lo, hi)| Range::new(lo, hi));
        let always_fits = match (value.range(), limits) {
            (Some(range), Some(limits)) => range.is_in(limits),
            (_, None) => !is_f32,
            _ => false,
        };
        if always_fits {
            return value;
        }
        let value = self.keep(value, out);
        let exact = value.clone().into_double();
        let and = |a: Value, b: Value| number::binary(Op::And, a, b);
        let test = match (value.kind, limits) {
            (Kind::Int(_) | Kind::Big(_), Some(limits)) => {
                let literal = |limit: i128| match value.kind {
                    Kind::Big(_) => Typed::big_literal(limit),
                    _ => Typed::whole(limit),
                };
                and(
                    number::ordered(Order::Ge, value.clone(), literal(limits.lo)),
                    number::ordered(Order::Le, value.clone(), literal(limits.hi)),
                )
            }
            (_, Some(limits)) => {
                let whole = Value::Intrinsic(Intrinsic::Trunc, Machine::F64, vec![exact.clone()]);
                let limit = |limit: i128| Value::Float(limit as f64);
                and(
                    and(
                        number::compare(Compare::FGe, exact.clone(), limit(limits.lo)),
                        number::compare(Compare::FLe, exact.clone(), limit(limits.hi)),
                    ),
                    number::compare(Compare::FEq, exact.clone(), whole),
                )
            }
            (_, None) => {
                let short = Value::Cast(Cast::FpTrunc, Machine::F32, Box::new(exact.clone()));
                let back = Value::Cast(Cast::FpExt, Machine::F64, Box::new(short));
                let is_same = number::compare(Compare::FEq, back, exact.clone());
                let is_nan = number::compare(Compare::FNe, exact.clone(), exact.clone());
                number::binary(Op::Or, is_same, is_nan)
            }
        };
        self.require(test, Problem::Fits(exact, ty), out);
        let Some(limits) = limits else {
            return value;
        };
        let known = match value.range() {
            Some(range) if range.lo <= limits.hi && range.hi >= limits.lo => range.meet(limits),
            _ => limits,
        };
        let is_big = matches!(ty, Scalar::U64 | Scalar::I64);
        let kind = if is_big {
            Kind::Big(known)
        } else {
            Kind::Int(known)
        };
        Typed {
            value: value.into_kind(kind),
            kind,
        }
    }

    /// The value of an expression a type is declared for, checked to fit it.
    /// `None` where only its low 64 bits can be computed.
    pub(super) fn checked_value(
        &mut self,
        expr: &Expr,
        ty: Scalar,
        out: &mut Vec<ir::Stmt>,
    ) -> Result<Option<Typed>> {
        let at = self.at;
        let facts = self.facts.clone();
        match self.expr(expr, Use::Exact) {
            Ok(value) => {
                self.at = at;
                self.fits(&value, Kind::of(ty))?;
                Ok(Some(self.checked(value, ty, out)))
            }
            // Exact arithmetic ends at 128 bits.
            Err(error) if !self.is_big(expr) => Err(error),
            Err(_) => {
                (self.at, self.facts) = (at, facts);
                if ty == Scalar::U64 {
                    return self.checked_product(expr, out);
                }
                Ok(None)
            }
        }
    }

    /// A `u64` that is the product of two others.
    fn checked_product(&mut self, expr: &Expr, out: &mut Vec<ir::Stmt>) -> Result<Option<Typed>> {
        let Expr::Binary {
            op: BinaryOp::Mul,
            left,
            right,
            byte_offset,
        } = expr
        else {
            return Ok(None);
        };
        let (at, facts) = (self.at, self.facts.clone());
        let is_short = |value: &Typed| value.range().is_some_and(|range| range.is_in(Range::U64));
        let (left, right) = match (self.big(left, Use::Exact), self.big(right, Use::Exact)) {
            (Ok(left), Ok(right)) if is_short(&left) && is_short(&right) => (left, right),
            _ => {
                (self.at, self.facts) = (at, facts);
                return Ok(None);
            }
        };
        self.at = *byte_offset;
        let left = self.keep(Typed::big(left.to(Machine::I64), Range::U64), out);
        let right = self.keep(Typed::big(right.to(Machine::I64), Range::U64), out);
        let (a, b) = (left.value.clone(), right.value.clone());
        let low = number::binary(Op::Mul, a.clone(), b.clone());
        let low = self.keep(Typed::big(low, Range::U64), out);
        let back = number::binary(Op::UDiv, low.value.clone(), a.clone());
        let is_same = number::compare(Compare::Eq, back, b);
        let is_zero = number::compare(Compare::Eq, a, Value::Int(Machine::I64, 0));
        let yes = Value::Int(Machine::I1, 1);
        let fits = Value::If(Box::new(is_zero), Box::new(yes), Box::new(is_same));
        let about = number::binary(Op::FMul, left.into_double(), right.into_double());
        self.require(fits, Problem::Fits(about, Scalar::U64), out);
        Ok(Some(low))
    }
}
