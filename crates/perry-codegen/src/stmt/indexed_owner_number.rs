//! The value of an expression inside an indexed-owner region
//! (`indexed_owner_loop`), held in the representation it was computed in and
//! converted only where a use needs another.

use perry_hir::{BinaryOp, CompareOp};

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I1, I32, I64};

#[derive(Clone)]
pub(super) enum Number {
    F(String),
    /// Finite Number interval entirely representable by signed i64 truncation.
    Ranged {
        value: String,
        min: f64,
        max: f64,
    },
    I(String),
    U(String),
    /// `l op r` (`+ - *`) of integers whose exact result lies inside ±2^53,
    /// so its double is that integer and `low` (the wrapping i32 operation)
    /// is its ToInt32. The double is made only where one is read.
    Exact {
        low: String,
        op: BinaryOp,
        l: Box<Number>,
        r: Box<Number>,
        min: f64,
        max: f64,
        /// Operations in the tree: each double read emits them all.
        ops: u32,
    },
    Index {
        wide: String,
        boxed: Box<Number>,
    },
    /// `cond ? a : b` of arms with different representations, converted per
    /// use: ToInt32/ToNumber of a select is the select of the converted arms,
    /// so a loop-invariant arm keeps its conversion invariant (hoistable).
    Select {
        cond: String,
        a: Box<Number>,
        b: Box<Number>,
    },
}
impl Number {
    pub(super) fn range(&self) -> Option<(f64, f64)> {
        match self {
            Self::Ranged { min, max, .. } | Self::Exact { min, max, .. } => Some((*min, *max)),
            Self::I(_) => Some((i32::MIN as f64, i32::MAX as f64)),
            Self::U(_) => Some((0.0, u32::MAX as f64)),
            Self::Index { boxed, .. } => boxed.range(),
            Self::Select { a, b, .. } => {
                let ((p, q), (r, t)) = a.range().zip(b.range())?;
                Some((p.min(r), q.max(t)))
            }
            Self::F(_) => None,
        }
    }
    pub(super) fn bounded(value: String, range: Option<(f64, f64)>) -> Self {
        if let Some((min, max)) = range {
            // i64::MAX rounds UP to 2^63 as f64: the upper bound is strict.
            if min.is_finite()
                && max.is_finite()
                && min >= i64::MIN as f64
                && max < -(i64::MIN as f64)
            {
                return Self::Ranged { value, min, max };
            }
        }
        Self::F(value)
    }

    /// The i32 of a value held as an integer (its low 32 bits).
    pub(super) fn low32(&self) -> Option<&str> {
        match self {
            Self::I(v) | Self::U(v) | Self::Exact { low: v, .. } => Some(v),
            Self::Index { boxed, .. } => boxed.low32(),
            Self::F(_) | Self::Ranged { .. } | Self::Select { .. } => None,
        }
    }

    pub(super) fn f64(&self, ctx: &mut FnCtx<'_>) -> String {
        match self {
            Self::Exact { op, l, r, .. } => {
                let l = l.f64(ctx);
                let r = r.f64(ctx);
                match op {
                    BinaryOp::Add => ctx.block().fadd(&l, &r),
                    BinaryOp::Sub => ctx.block().fsub(&l, &r),
                    _ => ctx.block().fmul(&l, &r),
                }
            }
            Self::F(v) | Self::Ranged { value: v, .. } => v.clone(),
            Self::Index { boxed, .. } => boxed.f64(ctx),
            Self::I(v) => ctx.block().sitofp(I32, v, DOUBLE),
            Self::U(v) => ctx.block().uitofp(I32, v, DOUBLE),
            Self::Select { cond, a, b } => {
                let x = a.f64(ctx);
                let y = b.f64(ctx);
                ctx.block().select(I1, cond, DOUBLE, &x, &y)
            }
        }
    }
    pub(super) fn i32(&self, ctx: &mut FnCtx<'_>) -> String {
        match self {
            Self::F(v) => ctx.toint32_wrap(v),
            Self::Ranged { value, .. } => {
                let wide = ctx.block().fptosi(DOUBLE, value, I64);
                ctx.block().trunc(I64, &wide, I32)
            }
            Self::I(v) | Self::U(v) | Self::Exact { low: v, .. } => v.clone(),
            Self::Index { wide, .. } => ctx.block().trunc(I64, wide, I32),
            Self::Select { cond, a, b } => {
                let x = a.i32(ctx);
                let y = b.i32(ctx);
                ctx.block().select(I1, cond, I32, &x, &y)
            }
        }
    }

    /// `l op r` as an `i1`: unsigned on two uint32s, else on their doubles.
    pub(super) fn compare(ctx: &mut FnCtx<'_>, op: CompareOp, l: &Self, r: &Self) -> String {
        if let (Self::U(a), Self::U(b)) = (l, r) {
            return match op {
                CompareOp::Eq | CompareOp::LooseEq => ctx.block().icmp_eq(I32, a, b),
                CompareOp::Ne | CompareOp::LooseNe => ctx.block().icmp_ne(I32, a, b),
                CompareOp::Lt => ctx.block().icmp_ult(I32, a, b),
                CompareOp::Le => ctx.block().icmp_ule(I32, a, b),
                CompareOp::Gt => ctx.block().icmp_ult(I32, b, a),
                CompareOp::Ge => ctx.block().icmp_ule(I32, b, a),
            };
        }
        let l = l.f64(ctx);
        let r = r.f64(ctx);
        let predicate = match op {
            CompareOp::Eq | CompareOp::LooseEq => "oeq",
            CompareOp::Ne | CompareOp::LooseNe => "une",
            CompareOp::Lt => "olt",
            CompareOp::Le => "ole",
            CompareOp::Gt => "ogt",
            CompareOp::Ge => "oge",
        };
        ctx.block().fcmp(predicate, &l, &r)
    }
}
