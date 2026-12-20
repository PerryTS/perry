//! R-U8-ARITH: integer element arithmetic stored into an integer typed array
//! is computed in `i32`, with no Number round trip.
//!
//! **The proof.** An element read whose site the facts prove (R-TA-SITE /
//! R-TA-KIND: every receiver value is an owner of one integer kind, never a
//! view, never `null` or `undefined`) and whose key is a Number on every
//! evaluation (`ta_element_read::key_is_number`) yields one of two things:
//! the element, an exact integer in the kind's range, or `undefined` (the key
//! is no index in bounds: negative, fractional, past the live length, or the
//! owner was detached and has length 0). A Number key never reaches a
//! property of the prototype chain (it is a canonical numeric string), so no
//! other value can come out.
//!
//! **The lane.** A tree over such reads and integer literals, with `+` and
//! `-` (each node's range is tracked and must stay inside int32, so the
//! Number result is exact and equals the `i32` result) and the bitwise
//! operators `& | ^ << >> >>>` with a literal shift count (ToInt32 of an
//! exact int32 is itself, ToInt32(NaN) is 0), is lowered as a pair
//! `(v: i32, nan: i1)`: `nan` is true exactly when the Number value is NaN
//! (an `undefined` read reached a `+` or `-`), and otherwise `v` is the
//! value. No other value is possible: no fraction, no infinity, no -0.
//!
//! **The consumer.** A store into an element of a proven integer kind that
//! wraps (every integer kind but Uint8Clamped): ToInt8/ToUint8/ToInt16/
//! ToUint16/ToInt32/ToUint32 of the Number are the low bits of its ToInt32,
//! and ToInt32 of the value is `nan ? 0 : v`. So the stored element is a
//! `select` and a `trunc`; the f64 conversions, the exponent test of the
//! Number lane and its `fptosi` are gone. The store's cold `[[Set]]` exit
//! and the assignment's own value take the Number `nan ? NaN : sitofp v`.
//! A value that is a bare read (no operator converted it) is no Number when
//! the read missed: the exit (an ordinary property under a key that is a
//! string or a symbol at run time) and the assignment's value take
//! `nan ? undefined : sitofp v` ([`to_value`]); the stored element is the
//! same, ToNumber(undefined) being NaN.
//!
//! Not a guarded copy: every arm the lane emits is the arm the read emits
//! anyway (its bounds test and one cold `[[Get]]` exit); the lane only
//! changes the representation of what the arms carry.
//!
//! **More nodes.** `Math.abs(x)` (the range's absolute values, inside
//! int32; NaN stays NaN) and `k * x` with an integer literal `k` (the range
//! product inside int32; refused where the Number product could be `-0`: a
//! negative `k` over a range that holds 0, `k == 0` over one that holds a
//! negative). A comparison of two lane values is an `i1`: a relational one
//! is false when either side missed (NaN, or `undefined` whose ToNumber is
//! NaN); `===` / `==` of two missed bare reads is `undefined === undefined`.
//! `c ? x : y` over such a condition is a `select` on both parts; `&&` and
//! `||` of conditions are `and` / `or`. The lane so evaluates the side that
//! JavaScript skips, and only a side that runs no code and cannot throw may
//! stand there ([`runs_no_code`]): the proof of a read's site is about the
//! element read, not about its receiver expression (`o.f[i]` with `o`
//! undefined, a getter `f`, a call) nor about a binding in its dead zone.
//!
//! **Lane locals.** A `const` whose initializer is a lane value with a read,
//! and whose every later read stands in a lane position ([`lane_only_let`]),
//! keeps the pair in two entry slots beside its ordinary slot, which holds
//! the pair's JS value as before. A read of it inside a lane is the pair; any
//! other read is the ordinary slot. Nothing is assumed: the pair and the
//! slot are written by the one declaration, from the same lowered tree.
//!
//! `PERRY_U8_ARITH=0` lowers nothing here (A/B arm);
//! `PERRY_U8_ARITH_LOCALS=0` keeps lane locals and the nodes above off.
//! Negative control `PERRY_FACTS_SABOTAGE=u8locals`: a lane local's read
//! drops its miss flag; a facts-verification build compares every such read
//! with the binding's ordinary slot (`Fact::LaneLocal`).
use super::FnCtx;
use crate::types::{DOUBLE, I1, I32, I64};
use anyhow::Result;
use perry_hir::{BinaryOp, CompareOp, Expr, LogicalOp, Stmt};

pub(crate) fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_U8_ARITH").ok().as_deref(),
        Some("0") | Some("off") | Some("false")
    )
}

/// Lane locals, `Math.abs`, `k * x`, comparisons and `?:` (the module docs).
fn locals_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        enabled()
            && !matches!(
                std::env::var("PERRY_U8_ARITH_LOCALS").ok().as_deref(),
                Some("0") | Some("off") | Some("false")
            )
    })
}

fn sabotaged() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("u8locals"))
}

const I32_MIN: i64 = i32::MIN as i64;
const I32_MAX: i64 = i32::MAX as i64;

/// The closed range of a lane node's value (when it did not miss).
type Range = (i64, i64);

/// What a lane value is when its `nan` flag is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// The flag is never set (a literal, a bitwise result).
    Never,
    /// `undefined`: a read that missed and that no operator converted.
    Undef,
    /// NaN: an arithmetic operator over a miss.
    Nan,
}

/// A lane local ([`lower_let`]): its pair slots, range and miss kind.
#[derive(Clone, Debug)]
pub(crate) struct LaneLocal {
    v: String,
    nan: String,
    range: Range,
    miss: Miss,
}

fn in_i32((lo, hi): Range) -> Option<Range> {
    (lo >= I32_MIN && hi <= I32_MAX).then_some((lo, hi))
}

/// An element read of the lane: `(object, index, element_offset)`.
fn read_parts(e: &Expr) -> Option<(&Expr, &Expr, u32)> {
    match e {
        Expr::IndexGet {
            object,
            index,
            element_offset,
            ..
        } => Some((object, index, *element_offset)),
        Expr::Uint8ArrayGet {
            array,
            index,
            element_offset,
            ..
        } => Some((array, index, *element_offset)),
        Expr::BufferIndexGet {
            buffer,
            index,
            element_offset,
            ..
        } => Some((buffer, index, *element_offset)),
        _ => None,
    }
}

/// An integer literal in int32 range (never -0).
fn literal(e: &Expr) -> Option<i64> {
    match e {
        Expr::Integer(i) if (I32_MIN..=I32_MAX).contains(i) => Some(*i),
        Expr::Number(f)
            if f.fract() == 0.0
                && *f >= I32_MIN as f64
                && *f <= I32_MAX as f64
                && !(*f == 0.0 && f.is_sign_negative()) =>
        {
            Some(*f as i64)
        }
        _ => None,
    }
}

/// A literal shift count (`x >> k` shifts by `k & 31`).
fn shift_count(e: &Expr) -> Option<u32> {
    literal(e).map(|k| (k as u32) & 31)
}

/// `k * x` / `x * k` with an integer literal `k`: `(k, x)`.
fn product_parts<'e>(left: &'e Expr, right: &'e Expr) -> Option<(i64, &'e Expr)> {
    match (literal(left), literal(right)) {
        (Some(k), _) => Some((k, right)),
        (None, Some(k)) => Some((k, left)),
        _ => None,
    }
}

/// The miss kind of `c ? x : y` from its arms': one kind, or none where one
/// arm is `undefined` and the other NaN (the flag could not tell them apart).
fn join_miss(a: Miss, b: Miss) -> Option<Miss> {
    match (a, b) {
        (Miss::Never, m) | (m, Miss::Never) => Some(m),
        (a, b) if a == b => Some(a),
        _ => None,
    }
}

/// May the lane evaluate `e`, a lane node, where JavaScript would skip it
/// (an arm of `?:`, the right side of `&&` / `||`)? Its leaves must be
/// literals and bindings read without a dead-zone test, and the receiver of
/// each element read, also of one inside a key, must be such a binding.
/// Lane operators, and those of a key (a proven Number on every evaluation,
/// `key_is_number`), convert Numbers and `undefined` only.
fn runs_no_code(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if let Some((object, index, _)) = read_parts(e) {
        return matches!(object, Expr::LocalGet(_))
            && runs_no_code(ctx, object)
            && runs_no_code(ctx, index);
    }
    match e {
        Expr::Integer(_) | Expr::Number(_) => true,
        // Seeded ids are the ones whose read tests the dead-zone sentinel; a
        // module binding's test is a call around the read (no `LocalGet`).
        Expr::LocalGet(id) => !ctx.strings.tdz_seeded.contains(id),
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => runs_no_code(ctx, left) && runs_no_code(ctx, right),
        Expr::MathAbs(x) => runs_no_code(ctx, x),
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            runs_no_code(ctx, condition)
                && runs_no_code(ctx, then_expr)
                && runs_no_code(ctx, else_expr)
        }
        _ => literal(e).is_some(),
    }
}

/// The value range of a lane node, or `None` when `e` is no lane node.
fn range(ctx: &FnCtx<'_>, e: &Expr) -> Option<Range> {
    if let Some(i) = literal(e) {
        return Some((i, i));
    }
    if let Some((object, index, offset)) = read_parts(e) {
        let kind = super::typed_element::proven_int_read_kind(ctx, object, index, offset)?;
        return Some(super::typed_element::int_kind_range(kind));
    }
    let (op, left, right) = match e {
        Expr::Binary {
            op, left, right, ..
        } => (op, left, right),
        Expr::LocalGet(id) => return ctx.u8_lane_locals.get(id).map(|l| l.range),
        Expr::MathAbs(x) if locals_enabled() => {
            let (lo, hi) = range(ctx, x)?;
            return in_i32(if lo >= 0 {
                (lo, hi)
            } else if hi <= 0 {
                (-hi, -lo)
            } else {
                (0, hi.max(-lo))
            });
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } if locals_enabled() => {
            if !is_condition(ctx, condition)
                || !runs_no_code(ctx, then_expr)
                || !runs_no_code(ctx, else_expr)
            {
                return None;
            }
            let (a, b) = (range(ctx, then_expr)?, range(ctx, else_expr)?);
            join_miss(miss_of(ctx, then_expr), miss_of(ctx, else_expr))?;
            return Some((a.0.min(b.0), a.1.max(b.1)));
        }
        _ => return None,
    };
    let full = (I32_MIN, I32_MAX);
    match op {
        BinaryOp::Add | BinaryOp::Sub => {
            let (a, b) = (range(ctx, left)?, range(ctx, right)?);
            let r = if *op == BinaryOp::Add {
                (a.0 + b.0, a.1 + b.1)
            } else {
                (a.0 - b.1, a.1 - b.0)
            };
            in_i32(r)
        }
        BinaryOp::Mul if locals_enabled() => {
            let (k, x) = product_parts(left, right)?;
            let (lo, hi) = range(ctx, x)?;
            // The Number product of a zero is `-0` under a negative factor.
            if (k < 0 && lo <= 0 && hi >= 0) || (k == 0 && lo < 0) {
                return None;
            }
            in_i32(((k * lo).min(k * hi), (k * lo).max(k * hi)))
        }
        BinaryOp::BitAnd => {
            let (a, b) = (range(ctx, left)?, range(ctx, right)?);
            // ToInt32(NaN) is 0, inside every range below.
            if b.0 >= 0 {
                Some((0, b.1))
            } else if a.0 >= 0 {
                Some((0, a.1))
            } else {
                Some(full)
            }
        }
        BinaryOp::BitOr | BinaryOp::BitXor => {
            range(ctx, left)?;
            range(ctx, right)?;
            Some(full)
        }
        BinaryOp::Shl => {
            range(ctx, left)?;
            shift_count(right)?;
            Some(full)
        }
        BinaryOp::Shr => {
            let a = range(ctx, left)?;
            let k = shift_count(right)?;
            // NaN gives 0: widen to include it.
            Some(((a.0.min(0)) >> k, (a.1.max(0)) >> k))
        }
        BinaryOp::UShr => {
            let a = range(ctx, left)?;
            let k = shift_count(right)?;
            // Only a non-negative operand: the Number result is then the
            // int32 shift, inside int32.
            (a.0 >= 0).then(|| (0, a.1 >> k))
        }
        _ => None,
    }
}

/// `e` (a lane node) is a comparison of two lane values, or `&&` / `||` of
/// such: a condition the lane decides as an `i1`.
fn is_condition(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::Compare {
            op, left, right, ..
        } => {
            matches!(
                op,
                CompareOp::Lt
                    | CompareOp::Le
                    | CompareOp::Gt
                    | CompareOp::Ge
                    | CompareOp::Eq
                    | CompareOp::Ne
                    | CompareOp::LooseEq
                    | CompareOp::LooseNe
            ) && range(ctx, left).is_some()
                && range(ctx, right).is_some()
        }
        Expr::Logical {
            op: LogicalOp::And | LogicalOp::Or,
            left,
            right,
            ..
        } => is_condition(ctx, left) && is_condition(ctx, right) && runs_no_code(ctx, right),
        _ => false,
    }
}

/// What lane node `e` is when its flag is set ([`Miss`]).
pub(crate) fn miss_of(ctx: &FnCtx<'_>, e: &Expr) -> Miss {
    if literal(e).is_some() {
        return Miss::Never;
    }
    if read_parts(e).is_some() {
        return Miss::Undef;
    }
    let arith = |a: Miss, b: Miss| {
        if a == Miss::Never && b == Miss::Never {
            Miss::Never
        } else {
            Miss::Nan
        }
    };
    match e {
        Expr::LocalGet(id) => ctx.u8_lane_locals.get(id).map_or(Miss::Nan, |l| l.miss),
        Expr::MathAbs(x) => arith(miss_of(ctx, x), Miss::Never),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => join_miss(miss_of(ctx, then_expr), miss_of(ctx, else_expr)).unwrap_or(Miss::Nan),
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul,
            left,
            right,
            ..
        } => arith(miss_of(ctx, left), miss_of(ctx, right)),
        // A bitwise result: ToInt32 made a miss 0.
        _ => Miss::Never,
    }
}

fn has_read(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if read_parts(e).is_some() {
        return true;
    }
    match e {
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => has_read(ctx, left) || has_read(ctx, right),
        // A lane local's initializer has one.
        Expr::LocalGet(id) => ctx.u8_lane_locals.contains_key(id),
        Expr::MathAbs(x) => has_read(ctx, x),
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => has_read(ctx, condition) || has_read(ctx, then_expr) || has_read(ctx, else_expr),
        _ => false,
    }
}

/// Is `value`, stored into an element of integer kind `kind`, lowered by the
/// lane? (Pure.)
pub(crate) fn store_applies(ctx: &FnCtx<'_>, kind: u8, value: &Expr) -> bool {
    enabled()
        && super::typed_element::wrapping_int_kind(kind)
        && has_read(ctx, value)
        && range(ctx, value).is_some()
}

fn nan_or(blk: &mut crate::block::LlBlock, a: &str, b: &str) -> String {
    match (a, b) {
        ("false", x) | (x, "false") => x.to_owned(),
        _ => blk.or(I1, a, b),
    }
}

/// Lower a condition ([`is_condition`]): an `i1`.
fn lower_condition(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    match e {
        Expr::Logical {
            op, left, right, ..
        } => {
            let l = lower_condition(ctx, left)?;
            let r = lower_condition(ctx, right)?;
            let blk = ctx.block();
            Ok(if *op == LogicalOp::And {
                blk.and(I1, &l, &r)
            } else {
                blk.or(I1, &l, &r)
            })
        }
        Expr::Compare {
            op, left, right, ..
        } => {
            // `undefined === undefined`: two bare reads (or locals of such)
            // that both missed.
            let both_undef =
                miss_of(ctx, left) == Miss::Undef && miss_of(ctx, right) == Miss::Undef;
            let (lv, ln) = lower(ctx, left)?;
            let (rv, rn) = lower(ctx, right)?;
            let blk = ctx.block();
            let equality = matches!(
                op,
                CompareOp::Eq | CompareOp::Ne | CompareOp::LooseEq | CompareOp::LooseNe
            );
            let cmp = match op {
                CompareOp::Lt => blk.icmp_slt(I32, &lv, &rv),
                CompareOp::Le => blk.icmp_sle(I32, &lv, &rv),
                CompareOp::Gt => blk.icmp_sgt(I32, &lv, &rv),
                CompareOp::Ge => blk.icmp_sge(I32, &lv, &rv),
                _ if equality => blk.icmp_eq(I32, &lv, &rv),
                _ => anyhow::bail!("R-U8-ARITH: comparison {op:?} is no lane condition"),
            };
            // False when either side missed (NaN compares false).
            let missed = nan_or(blk, &ln, &rn);
            let mut holds = if missed == "false" {
                cmp
            } else {
                let hit = blk.xor(I1, &missed, "true");
                blk.and(I1, &cmp, &hit)
            };
            if equality {
                if both_undef && ln != "false" && rn != "false" {
                    let both = blk.and(I1, &ln, &rn);
                    holds = blk.or(I1, &holds, &both);
                }
                if matches!(op, CompareOp::Ne | CompareOp::LooseNe) {
                    holds = blk.xor(I1, &holds, "true");
                }
            }
            Ok(holds)
        }
        _ => anyhow::bail!("R-U8-ARITH: not a lane condition"),
    }
}

/// A lane local's pair, read from its slots.
fn lower_local(ctx: &mut FnCtx<'_>, id: u32, local: &LaneLocal) -> Result<(String, String)> {
    let v = ctx.block().load(I32, &local.v);
    let nan = if local.miss == Miss::Never || sabotaged() {
        "false".to_owned()
    } else {
        ctx.block().load(I1, &local.nan)
    };
    if crate::verify_facts::enabled() {
        // The pair names the value the binding's own slot holds.
        let own = super::lower_expr(ctx, &Expr::LocalGet(id))?;
        let blk = ctx.block();
        let lane = to_value(blk, &v, &nan, local.miss);
        let a = blk.bitcast_double_to_i64(&lane);
        let b = blk.bitcast_double_to_i64(&own);
        let same = blk.icmp_eq(I64, &a, &b);
        crate::verify_facts::tick(ctx);
        let miss = ctx.new_cold_block("u8.local.verify_miss");
        let next = ctx.new_block("u8.local.verified");
        let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
        ctx.block().cond_br(&same, &next_l, &miss_l);
        ctx.current_block = miss;
        crate::verify_facts::lane_local_checked(id);
        let site = crate::verify_facts::site_arg(
            ctx,
            &format!("lane local {id}"),
            crate::verify_facts::Fact::LaneLocal,
            &[],
        );
        let _ = crate::verify_facts::check(
            ctx,
            I32,
            "perry_wpfacts_check_miss",
            &[(DOUBLE, &own)],
            &site,
        );
        ctx.block().unreachable();
        ctx.current_block = next;
    }
    Ok((v, nan))
}

/// Lower a lane node (`range(e)` is `Some`): `(v, nan)`.
pub(crate) fn lower(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<(String, String)> {
    if let Some(i) = literal(e) {
        return Ok((i.to_string(), "false".to_owned()));
    }
    if let Some((object, index, offset)) = read_parts(e) {
        return super::typed_element::try_lower_read_lane(ctx, object, index, offset)?
            .ok_or_else(|| anyhow::anyhow!("R-U8-ARITH: lane read declined after range()"));
    }
    let (op, left, right) = match e {
        Expr::Binary {
            op, left, right, ..
        } => (op, left, right),
        Expr::LocalGet(id) => {
            let Some(local) = ctx.u8_lane_locals.get(id).cloned() else {
                anyhow::bail!("R-U8-ARITH: local {id} is no lane local");
            };
            return lower_local(ctx, *id, &local);
        }
        Expr::MathAbs(x) => {
            let (v, nan) = lower(ctx, x)?;
            let blk = ctx.block();
            let negative = blk.icmp_slt(I32, &v, "0");
            let negated = blk.sub(I32, "0", &v);
            return Ok((blk.select(I1, &negative, I32, &negated, &v), nan));
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            let c = lower_condition(ctx, condition)?;
            let (tv, tn) = lower(ctx, then_expr)?;
            let (ev, en) = lower(ctx, else_expr)?;
            let blk = ctx.block();
            let v = blk.select(I1, &c, I32, &tv, &ev);
            let nan = if tn == en {
                tn
            } else {
                blk.select(I1, &c, I1, &tn, &en)
            };
            return Ok((v, nan));
        }
        _ => anyhow::bail!("R-U8-ARITH: not a lane node"),
    };
    let (lv, ln) = lower(ctx, left)?;
    let (rv, rn) = lower(ctx, right)?;
    let blk = ctx.block();
    // ToInt32 of an operand of a bitwise operator: 0 for NaN.
    let int32 = |blk: &mut crate::block::LlBlock, v: &str, nan: &str| -> String {
        if nan == "false" {
            v.to_owned()
        } else {
            blk.select(I1, nan, I32, "0", v)
        }
    };
    Ok(match op {
        BinaryOp::Add => (blk.add(I32, &lv, &rv), nan_or(blk, &ln, &rn)),
        BinaryOp::Sub => (blk.sub(I32, &lv, &rv), nan_or(blk, &ln, &rn)),
        BinaryOp::Mul => (blk.mul(I32, &lv, &rv), nan_or(blk, &ln, &rn)),
        _ => {
            let a = int32(blk, &lv, &ln);
            let b = int32(blk, &rv, &rn);
            let v = match op {
                BinaryOp::BitAnd => blk.and(I32, &a, &b),
                BinaryOp::BitOr => blk.or(I32, &a, &b),
                BinaryOp::BitXor => blk.xor(I32, &a, &b),
                BinaryOp::Shl => blk.shl(I32, &a, &(shift_count(right).unwrap_or(0)).to_string()),
                BinaryOp::Shr => blk.ashr(I32, &a, &(shift_count(right).unwrap_or(0)).to_string()),
                BinaryOp::UShr => blk.lshr(I32, &a, &(shift_count(right).unwrap_or(0)).to_string()),
                _ => anyhow::bail!("R-U8-ARITH: operator {op:?} is no lane node"),
            };
            (v, "false".to_owned())
        }
    })
}

/// ToInt32 of a lane value: `nan ? 0 : v`.
pub(crate) fn to_int32(blk: &mut crate::block::LlBlock, v: &str, nan: &str) -> String {
    if nan == "false" {
        v.to_owned()
    } else {
        blk.select(I1, nan, I32, "0", v)
    }
}

/// The JS value of a lane value: the Number `v`, or when `nan` what `miss`
/// names (`undefined` for a bare read, NaN after an operator).
pub(crate) fn to_value(blk: &mut crate::block::LlBlock, v: &str, nan: &str, miss: Miss) -> String {
    let num = blk.sitofp(I32, v, DOUBLE);
    if nan == "false" {
        return num;
    }
    let missed = if miss == Miss::Undef {
        crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    } else {
        "0x7FF8000000000000".to_owned()
    };
    blk.select(I1, nan, DOUBLE, &missed, &num)
}

/// The statement list that declared `ids` is lowered: their pairs end. The
/// same list may be lowered again (a second copy of a loop), whose
/// declaration may not take the lane; its reads must not find this copy's
/// pair, nor may a read outside the list.
pub(crate) fn end_lets(ctx: &mut FnCtx<'_>, ids: &[u32]) {
    for id in ids {
        ctx.u8_lane_locals.remove(id);
    }
}

/// Reads of local `id` in `e` that stand in a lane position: reached from
/// `e` through lane operators only.
fn lane_reads(e: &Expr, id: u32) -> usize {
    match e {
        Expr::LocalGet(got) => usize::from(*got == id),
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => lane_reads(left, id) + lane_reads(right, id),
        Expr::MathAbs(x) => lane_reads(x, id),
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => lane_reads(condition, id) + lane_reads(then_expr, id) + lane_reads(else_expr, id),
        _ => 0,
    }
}

/// The value of an element store in any of its forms: each expression whose
/// lowering can end in `typed_element::try_lower_store`. `o[k] = v` is an
/// `IndexSet`, a `Uint8ArraySet` / `BufferIndexSet` where the receiver is a
/// binding annotated as one, and a `PutValueSet` everywhere else (a receiver
/// that is an unannotated local, `const buf = o.buf`, or a field).
fn store_value(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::IndexSet { value, .. }
        | Expr::Uint8ArraySet { value, .. }
        | Expr::BufferIndexSet { value, .. }
        | Expr::PutValueSet { value, .. } => Some(value),
        _ => None,
    }
}

/// The `const` that `stmts[at]` declares, when the statements after it read
/// it at least once and only in lane positions: in the value of an element
/// store or in the initializer of another `const`. Such a binding loses
/// nothing when its declaration takes the lane ([`lower_let`]); any other
/// keeps its declaration as it is. Syntactic: what the lane then really
/// lowers is decided by [`range`] at each use.
pub(crate) fn lane_only_let(stmts: &[Stmt], at: usize) -> Option<u32> {
    let Stmt::Let {
        id,
        mutable: false,
        init: Some(init),
        ..
    } = &stmts[at]
    else {
        return None;
    };
    if !locals_enabled() || !(read_parts(init).is_some() || matches!(init, Expr::Binary { .. } | Expr::MathAbs(_) | Expr::Conditional { .. })) {
        return None;
    }
    let rest = &stmts[at + 1..];
    let mut all = 0usize;
    let mut lane = 0usize;
    crate::collectors::for_each_expr_in_stmts(rest, &mut |e| match e {
        Expr::LocalGet(got) if got == id => all += 1,
        other => {
            if let Some(value) = store_value(other) {
                lane += lane_reads(value, *id);
            }
        }
    });
    perry_hir::tdz_check::for_each_stmt_deep(rest, &mut |s| {
        if let Stmt::Let {
            mutable: false,
            init: Some(init),
            ..
        } = s
        {
            lane += lane_reads(init, *id);
        }
    });
    (all > 0 && all == lane).then_some(*id)
}

/// A `const` declaration [`lane_only_let`] chose: when its initializer is a
/// lane value with a read, lower it once as the pair, keep the pair in two
/// entry slots, and let the declaration store the pair's JS value into the
/// binding's own slot as it would have stored the initializer's. `false`:
/// not a lane value; nothing was emitted. The pair ends with the statement
/// list of the declaration ([`end_lets`]).
pub(crate) fn lower_let(
    ctx: &mut FnCtx<'_>,
    id: u32,
    name: &str,
    init: &Expr,
    ty: &perry_hir::types::Type,
    mutable: bool,
) -> Result<bool> {
    if ctx.locals.contains_key(&id)
        || ctx.u8_lane_locals.contains_key(&id)
        || ctx.boxed_vars.contains(&id)
        || ctx.closure_captures.contains_key(&id)
        || ctx.module_globals.contains_key(&id)
        || !has_read(ctx, init)
    {
        return Ok(false);
    }
    let Some(range) = range(ctx, init) else {
        return Ok(false);
    };
    let miss = miss_of(ctx, init);
    let (v, nan) = lower(ctx, init)?;
    let v_slot = ctx.func.alloca_entry(I32);
    ctx.func.entry_allocas_push_store(I32, "0", &v_slot);
    let nan_slot = ctx.func.alloca_entry(I1);
    ctx.func.entry_allocas_push_store(I1, "true", &nan_slot);
    let value_slot = ctx.func.alloca_entry(DOUBLE);
    let blk = ctx.block();
    blk.store(I32, &v, &v_slot);
    blk.store(I1, &nan, &nan_slot);
    let value = to_value(blk, &v, &nan, miss);
    blk.store(DOUBLE, &value, &value_slot);
    // The declaration proper, over a private binding that holds the value.
    let mut carrier = u32::MAX - 1;
    while ctx.locals.contains_key(&carrier)
        || ctx.scoped_temp_roots.iter().any(|(bound, _)| *bound == carrier)
    {
        carrier -= 1;
    }
    ctx.locals.insert(carrier, value_slot);
    let declared =
        crate::stmt::lower_let(ctx, id, name, Some(&Expr::LocalGet(carrier)), ty, mutable);
    ctx.locals.remove(&carrier);
    declared?;
    crate::verify_facts::consumed(crate::verify_facts::Fact::LaneLocal, || {
        serde_json::json!({ "local": id })
    });
    ctx.u8_lane_locals.insert(
        id,
        LaneLocal {
            v: v_slot,
            nan: nan_slot,
            range,
            miss,
        },
    );
    Ok(true)
}
