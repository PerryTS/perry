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
    /// R-REGION-SUM: an exact integer in `[min, max]`, inside ±2^53, as i64.
    Wide {
        wide: String,
        low: String,
        min: f64,
        max: f64,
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
            Self::Ranged { min, max, .. }
            | Self::Exact { min, max, .. }
            | Self::Wide { min, max, .. } => Some((*min, *max)),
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
            Self::I(v) | Self::U(v) | Self::Exact { low: v, .. } | Self::Wide { low: v, .. } => {
                Some(v)
            }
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
            Self::Wide { wide, .. } => ctx.block().sitofp(I64, wide, DOUBLE),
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
            Self::I(v) | Self::U(v) | Self::Exact { low: v, .. } | Self::Wide { low: v, .. } => {
                v.clone()
            }
            Self::Index { wide, .. } => ctx.block().trunc(I64, wide, I32),
            Self::Select { cond, a, b } => {
                let x = a.i32(ctx);
                let y = b.i32(ctx);
                ctx.block().select(I1, cond, I32, &x, &y)
            }
        }
    }

    /// The value as i64, where it is known to be an exact integer below 2^53
    /// in magnitude.
    pub(super) fn wide(&self, ctx: &mut FnCtx<'_>) -> String {
        match self {
            Self::I(v) => ctx.block().sext(I32, v, I64),
            Self::U(v) => ctx.block().zext(I32, v, I64),
            Self::Wide { wide, .. } => wide.clone(),
            Self::Index { boxed, .. } => boxed.wide(ctx),
            Self::Exact { op, l, r, .. } => {
                let l = l.wide(ctx);
                let r = r.wide(ctx);
                match op {
                    BinaryOp::Add => ctx.block().add(I64, &l, &r),
                    BinaryOp::Sub => ctx.block().sub(I64, &l, &r),
                    _ => ctx.block().mul(I64, &l, &r),
                }
            }
            Self::F(_) | Self::Ranged { .. } | Self::Select { .. } => {
                let v = self.f64(ctx);
                ctx.block().fptosi(DOUBLE, &v, I64)
            }
        }
    }

    /// The interval of a value held as an integer; a literal is its own.
    pub(super) fn integer_range(&self) -> Option<(f64, f64)> {
        if let Self::I(v) = self {
            if let Ok(n) = v.parse::<i32>() {
                return Some((f64::from(n), f64::from(n)));
            }
        }
        self.low32().and_then(|_| self.range())
    }

    /// R-REGION-INT-CMP: `l op r` of two values held as integers, in the
    /// narrowest integer type that holds both.
    fn compare_integers(ctx: &mut FnCtx<'_>, op: CompareOp, l: &Self, r: &Self) -> Option<String> {
        let ((a, b), (c, d)) = (l.integer_range()?, r.integer_range()?);
        let (min, max) = (a.min(c), b.max(d));
        let both_u32 = matches!((l, r), (Self::U(_), Self::U(_)));
        if !both_u32 && !integer_compare() {
            return None;
        }
        let unsigned = min >= 0.0 && max <= f64::from(u32::MAX);
        let (ty, l, r) = if unsigned || (min >= f64::from(i32::MIN) && max <= f64::from(i32::MAX)) {
            (I32, l.low32()?.to_owned(), r.low32()?.to_owned())
        } else {
            (I64, l.wide(ctx), r.wide(ctx))
        };
        let blk = ctx.block();
        Some(match (op, unsigned) {
            (CompareOp::Eq | CompareOp::LooseEq, _) => blk.icmp_eq(ty, &l, &r),
            (CompareOp::Ne | CompareOp::LooseNe, _) => blk.icmp_ne(ty, &l, &r),
            (CompareOp::Lt, true) => blk.icmp_ult(ty, &l, &r),
            (CompareOp::Le, true) => blk.icmp_ule(ty, &l, &r),
            (CompareOp::Gt, true) => blk.icmp_ult(ty, &r, &l),
            (CompareOp::Ge, true) => blk.icmp_ule(ty, &r, &l),
            (CompareOp::Lt, false) => blk.icmp_slt(ty, &l, &r),
            (CompareOp::Le, false) => blk.icmp_sle(ty, &l, &r),
            (CompareOp::Gt, false) => blk.icmp_slt(ty, &r, &l),
            (CompareOp::Ge, false) => blk.icmp_sle(ty, &r, &l),
        })
    }

    /// R-REGION-INT-CMP: `x op t` where `x` is held as an integer and `t` is a
    /// loop-invariant Number of any value. `x < t` is `x < ceil(t)`, `x <= t`
    /// is `x <= floor(t)`, and so on, with a `t` outside i64 saturated and a
    /// NaN given the end that makes the order false; `x == t` needs an
    /// integral `t`. The conversion is invariant: LLVM moves it out of the
    /// loop, which then compares integers. `None` when it does not apply.
    pub(super) fn compare_invariant(
        ctx: &mut FnCtx<'_>,
        op: CompareOp,
        x: &Self,
        t: &Self,
    ) -> Option<String> {
        if !integer_compare() || t.low32().is_some() {
            return None;
        }
        x.integer_range()?;
        let t = match t {
            Self::F(v) | Self::Ranged { value: v, .. } => v.clone(),
            _ => return None,
        };
        let x = x.wide(ctx);
        let up = matches!(op, CompareOp::Lt | CompareOp::Ge);
        let round = if up {
            "llvm.ceil.f64"
        } else {
            "llvm.floor.f64"
        };
        let blk = ctx.block();
        let whole = blk.call(DOUBLE, round, &[(DOUBLE, &t)]);
        let int = blk.call(I64, "llvm.fptosi.sat.i64.f64", &[(DOUBLE, &whole)]);
        let equality = matches!(
            op,
            CompareOp::Eq | CompareOp::LooseEq | CompareOp::Ne | CompareOp::LooseNe
        );
        let valid = if equality {
            blk.fcmp("oeq", &whole, &t)
        } else {
            blk.fcmp("ord", &t, "0.0")
        };
        let never = if matches!(op, CompareOp::Gt | CompareOp::Ge) {
            i64::MAX
        } else {
            i64::MIN
        }
        .to_string();
        let t = blk.select(I1, &valid, I64, &int, &never);
        Some(match op {
            CompareOp::Eq | CompareOp::LooseEq => blk.icmp_eq(I64, &x, &t),
            CompareOp::Ne | CompareOp::LooseNe => blk.icmp_ne(I64, &x, &t),
            CompareOp::Lt => blk.icmp_slt(I64, &x, &t),
            CompareOp::Le => blk.icmp_sle(I64, &x, &t),
            CompareOp::Gt => blk.icmp_slt(I64, &t, &x),
            CompareOp::Ge => blk.icmp_sle(I64, &t, &x),
        })
    }

    /// `l op r` as an `i1`: on integers where both are held as integers, else
    /// on their doubles.
    pub(super) fn compare(ctx: &mut FnCtx<'_>, op: CompareOp, l: &Self, r: &Self) -> String {
        if let Some(bit) = Self::compare_integers(ctx, op, l, r) {
            return bit;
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

/// `PERRY_REGION_INT_CMP=0` compares as integers only two uint32s.
fn integer_compare() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::switch_on("PERRY_REGION_INT_CMP"))
}

/// `value`, the lowered `e`: as an integer when the ranges the compiler
/// proves say it is one (`const k = (x >>> 16) & 4095`) and it is held as a
/// double.
pub(super) fn known_integer(ctx: &mut FnCtx<'_>, e: &perry_hir::Expr, value: Number) -> Number {
    const SAFE: i64 = 1 << 53;
    let (Number::F(v), perry_hir::Expr::LocalGet(_)) = (&value, e) else {
        return value;
    };
    if !integer_compare() {
        return value;
    }
    let Some(r) = crate::expr::int_range_expr(ctx, e).filter(|r| r.min > -SAFE && r.max < SAFE)
    else {
        return value;
    };
    let wide = ctx.block().fptosi(DOUBLE, v, I64);
    let low = ctx.block().trunc(I64, &wide, I32);
    Number::Wide {
        wide,
        low,
        min: r.min as f64,
        max: r.max as f64,
    }
}

/// The operator `f` with `a op b == b f a`.
pub(super) fn flip(op: CompareOp) -> CompareOp {
    match op {
        CompareOp::Lt => CompareOp::Gt,
        CompareOp::Le => CompareOp::Ge,
        CompareOp::Gt => CompareOp::Lt,
        CompareOp::Ge => CompareOp::Le,
        other => other,
    }
}
