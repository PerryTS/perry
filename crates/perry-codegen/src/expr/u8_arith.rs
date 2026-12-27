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
//! **The miss arm of a one-statement lane.** A store statement
//! `x[k] = <tree>` whose value is discarded and whose tree has reads,
//! literals, the binary lane operators and `Math.abs` only (no lane local,
//! no `?:`), each read a binding indexed by a sum of bindings and literals,
//! carries no miss flag at all ([`MissArm`]). The cold `[[Get]]` arm of its
//! k-th read does not come back: it finishes the statement itself. It has
//! the reads before it as the hot path's values (they hit) and its own
//! `[[Get]]` result; it evaluates the rest of the tree as ordinary
//! JavaScript over those, so every later read runs there for the first and
//! only time, in source order; then the statement's own `[[Set]]` stores
//! the value with the receiver and key the statement already evaluated, and
//! control joins the hot path behind the store. Nothing is evaluated twice
//! and nothing is tested that the read did not test already: the arm is the
//! read's own miss exit, moved to the end of the statement.
//!
//! What the join may rely on. The exit runs calls (`[[Get]]`, the later
//! reads, `[[Set]]`): each is a collection point and may detach or resize a
//! buffer. (a) The store's receiver and key are the operand group's
//! (`rooting::with_operands_rooted_across_reread`): the exit re-reads them
//! from the group at its own `[[Set]]`, as the hot store does. The group is
//! open at the exit and at the join alike and is released once, behind the
//! join; the rooting scope depth is asserted equal at the three points.
//! (b) The values the exit carries are a hot read's `i32` and its own
//! `[[Get]]` result: a Number or `undefined`, never a reference, because
//! the receiver is a proven typed array of an integer kind and the key a
//! proven Number (`typed_element::proven_int_read`), so the access is
//! TypedArrayGetElement. A `PERRY_VERIFY_FACTS` build checks at the carrier
//! that it holds that result and that the result is a Number or
//! `undefined`. (c) The hot path writes no binding between the first exit
//! and the join: an arm tree has no assignment or update (`arm_tree`), and
//! the key was evaluated before the value. (d) Behind the join nothing of the
//! hot statement is in scope: its value is discarded and every `[[Set]]`
//! and `[[Get]]` of the exit refreshed the typed-array holds like any other
//! call (`LlBlock::refresh_ta_holds_after_call`).
//! `PERRY_U8_ARITH_MISS_ARM=0` keeps the flag (A/B arm). Two negative
//! controls: `PERRY_FACTS_SABOTAGE=u8missarm` makes the arm take a missed
//! read as 0, `u8missref` as the array itself; a facts-verification build
//! refuses both at the carrier.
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

// The proof and emitter must agree on the operators admitted above a leaf.
enum LaneNode<'a> {
    Local(&'a u32),
    Binary(&'a BinaryOp, &'a Expr, &'a Expr),
    Abs(&'a Expr),
    Select(&'a Expr, &'a Expr, &'a Expr),
    Other,
}

fn lane_node(e: &Expr) -> LaneNode<'_> {
    match e {
        Expr::LocalGet(id) => LaneNode::Local(id),
        Expr::Binary {
            op, left, right, ..
        } => LaneNode::Binary(op, left, right),
        Expr::MathAbs(x) => LaneNode::Abs(x),
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => LaneNode::Select(condition, then_expr, else_expr),
        _ => LaneNode::Other,
    }
}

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

fn miss_arm_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        locals_enabled()
            && !matches!(
                std::env::var("PERRY_U8_ARITH_MISS_ARM").ok().as_deref(),
                Some("0") | Some("off") | Some("false")
            )
    })
}

/// The negative controls of the miss arm: what its carrier gets instead of
/// the missed `[[Get]]` result.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wrong {
    /// `u8missarm`: the Number 0.
    Zero,
    /// `u8missref`: the array itself, a heap reference.
    Reference,
}

fn miss_arm_sabotaged() -> Option<Wrong> {
    static ON: std::sync::OnceLock<Option<Wrong>> = std::sync::OnceLock::new();
    *ON.get_or_init(|| match std::env::var("PERRY_FACTS_SABOTAGE").as_deref() {
        Ok("u8missarm") => Some(Wrong::Zero),
        Ok("u8missref") => Some(Wrong::Reference),
        _ => None,
    })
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
    /// The initializer is one element read: `v` is then ToInt32 of the
    /// binding's value on both arms of the read (the element, or 0 where
    /// the read gave `undefined`: `typed_element::try_lower_read_lane`).
    bare: bool,
}

/// R-TOINT32-LOCAL: `PERRY_TOINT32_LOCAL=0` keeps a `const` read only by
/// ToInt32 operators out of the lane (A/B arm).
fn toint32_local_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        locals_enabled()
            && !matches!(
                std::env::var("PERRY_TOINT32_LOCAL").ok().as_deref(),
                Some("0") | Some("off") | Some("false")
            )
    })
}

/// Negative control `PERRY_FACTS_SABOTAGE=toint32local`: the ToInt32 of a
/// lane local sets its lowest bit. A facts-verification build compares it
/// with ToInt32 of the binding's own slot and exits 86.
fn toint32_local_sabotaged() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("PERRY_FACTS_SABOTAGE")
            .is_ok_and(|v| v.split(',').any(|r| r.trim() == "toint32local"))
    })
}

/// R-TOINT32-LOCAL: `|ToInt32(v)| < 2^bits` for lane local `id`, when it is
/// one. The binding's value is a Number in the lane's range, NaN or
/// `undefined` (the module docs), on which ToNumeric runs no code.
pub(crate) fn local_toint32_bits(ctx: &FnCtx<'_>, id: u32) -> Option<u32> {
    let (lo, hi) = ctx.u8_lane_locals.get(&id)?.range;
    let magnitude = lo.unsigned_abs().max(hi.unsigned_abs());
    Some((64 - magnitude.leading_zeros()).min(32))
}

/// R-TOINT32-LOCAL: ToInt32 of lane local `id` (`None`: no lane local): the
/// lane's `i32`, and 0 where the flag is set (ToInt32 of NaN and of
/// `undefined`). No Number is made and nothing is tested: the flag is the
/// one the initializer's read left.
pub(crate) fn lower_local_toint32(ctx: &mut FnCtx<'_>, id: u32) -> Result<Option<String>> {
    let Some(local) = ctx.u8_lane_locals.get(&id).cloned() else {
        return Ok(None);
    };
    let (v, nan) = lower_local(ctx, id, &local, Use::ToInt32)?;
    let int = if local.bare {
        v
    } else {
        to_int32(ctx.block(), &v, &nan)
    };
    let int = if toint32_local_sabotaged() {
        ctx.block().or(I32, &int, "1")
    } else {
        int
    };
    if crate::verify_facts::enabled() {
        // ToInt32 of the value the binding's own slot holds.
        let own = super::lower_expr(ctx, &Expr::LocalGet(id))?;
        let blk = ctx.block();
        let want = own_to_int32(blk, &own);
        let same = blk.icmp_eq(I32, &want, &int);
        crate::verify_facts::tick(ctx);
        let miss = ctx.new_cold_block("u8.toint32.verify_miss");
        let next = ctx.new_block("u8.toint32.verified");
        let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
        ctx.block().cond_br(&same, &next_l, &miss_l);
        ctx.current_block = miss;
        crate::verify_facts::lane_local_checked(id);
        let site = crate::verify_facts::site_arg(
            ctx,
            &format!("ToInt32 of lane local {id}"),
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
    Ok(Some(int))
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
        Expr::Binary { .. }
        | Expr::Compare { .. }
        | Expr::Logical { .. }
        | Expr::MathAbs(_)
        | Expr::Conditional { .. } => {
            perry_hir::walker::all_expr_children(e, |child| runs_no_code(ctx, child))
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
    let (op, left, right) = match lane_node(e) {
        LaneNode::Binary(op, left, right) => (op, left, right),
        LaneNode::Local(id) => return ctx.u8_lane_locals.get(id).map(|l| l.range),
        LaneNode::Abs(x) if locals_enabled() => {
            let (lo, hi) = range(ctx, x)?;
            return in_i32(if lo >= 0 {
                (lo, hi)
            } else if hi <= 0 {
                (-hi, -lo)
            } else {
                (0, hi.max(-lo))
            });
        }
        LaneNode::Select(condition, then_expr, else_expr) if locals_enabled() => {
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
        LaneNode::Select(..) | LaneNode::Abs(_) | LaneNode::Other => return None,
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
    match lane_node(e) {
        LaneNode::Local(id) => ctx.u8_lane_locals.get(id).map_or(Miss::Nan, |l| l.miss),
        LaneNode::Abs(x) => arith(miss_of(ctx, x), Miss::Never),
        LaneNode::Select(_, yes, no) => {
            join_miss(miss_of(ctx, yes), miss_of(ctx, no)).unwrap_or(Miss::Nan)
        }
        LaneNode::Binary(BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul, left, right) => {
            arith(miss_of(ctx, left), miss_of(ctx, right))
        }
        // A bitwise result: ToInt32 made a miss 0.
        LaneNode::Binary(..) | LaneNode::Other => Miss::Never,
    }
}

fn has_read(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if read_parts(e).is_some() {
        return true;
    }
    match e {
        Expr::Binary { .. }
        | Expr::Compare { .. }
        | Expr::Logical { .. }
        | Expr::MathAbs(_)
        | Expr::Conditional { .. } => {
            perry_hir::walker::any_expr_child(e, |child| has_read(ctx, child))
        }
        // A lane local's initializer has one.
        Expr::LocalGet(id) => ctx.u8_lane_locals.contains_key(id),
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

/// What a use of a lane local takes of its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Use {
    /// The value itself: `undefined` and 0 differ.
    Value,
    /// ToInt32 of it: a direct operand of `& | ^ << >> >>>`, or the value of
    /// a wrapping integer element store whose own value is discarded.
    ToInt32,
}

/// Is the binding's own slot only the int32 image of its value (0 for
/// `undefined`)? `collectors/int_valued_ta_locals.rs` keeps a local there when
/// its every use is ToInt32.
fn own_slot_is_image(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.i32_counter_slots.contains_key(&id) && ctx.native_facts.int_valued_ta_locals().contains(&id)
}

/// ToInt32 of `own`, the Number or `undefined` a lane local's own slot holds.
fn own_to_int32(blk: &mut crate::block::LlBlock, own: &str) -> String {
    let bits = blk.bitcast_double_to_i64(own);
    let undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let number = blk.select(I1, &undef, DOUBLE, "0.0", own);
    blk.toint32(&number)
}

/// A lane local's pair, read from its slots, for a use that takes `used` of
/// it. A facts-verification build compares it with the binding's own slot:
/// the value itself, or ToInt32 of both where the use takes no more and the
/// slot holds no more ([`own_slot_is_image`]).
fn lower_local(
    ctx: &mut FnCtx<'_>,
    id: u32,
    local: &LaneLocal,
    used: Use,
) -> Result<(String, String)> {
    let v = ctx.block().load(I32, &local.v);
    let nan = if local.miss == Miss::Never || sabotaged() {
        "false".to_owned()
    } else {
        ctx.block().load(I1, &local.nan)
    };
    if crate::verify_facts::enabled() {
        // The pair names the value the binding's own slot holds.
        let own = super::lower_expr(ctx, &Expr::LocalGet(id))?;
        let image = used == Use::ToInt32 && own_slot_is_image(ctx, id);
        let blk = ctx.block();
        let same = if image {
            let lane = to_int32(blk, &v, &nan);
            let want = own_to_int32(blk, &own);
            blk.icmp_eq(I32, &lane, &want)
        } else {
            let lane = to_value(blk, &v, &nan, local.miss);
            let a = blk.bitcast_double_to_i64(&lane);
            let b = blk.bitcast_double_to_i64(&own);
            blk.icmp_eq(I64, &a, &b)
        };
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
    lower_used(ctx, e, Use::Value)
}

/// [`lower`] for the value of a store [`store_applies`] admits. The element
/// takes ToInt32 of it; the assignment's own value is it, unless `discarded`.
pub(crate) fn lower_store_value(
    ctx: &mut FnCtx<'_>,
    value: &Expr,
    discarded: bool,
) -> Result<(String, String)> {
    let used = if discarded { Use::ToInt32 } else { Use::Value };
    lower_used(ctx, value, used)
}

/// [`lower`] where the consumer takes `used` of the node's value.
fn lower_used(ctx: &mut FnCtx<'_>, e: &Expr, used: Use) -> Result<(String, String)> {
    if let Some(i) = literal(e) {
        return Ok((i.to_string(), "false".to_owned()));
    }
    if let Some((object, index, offset)) = read_parts(e) {
        return super::typed_element::try_lower_read_lane(ctx, object, index, offset)?
            .ok_or_else(|| anyhow::anyhow!("R-U8-ARITH: lane read declined after range()"));
    }
    let (op, left, right) = match lane_node(e) {
        LaneNode::Binary(op, left, right) => (op, left, right),
        LaneNode::Local(id) => {
            let Some(local) = ctx.u8_lane_locals.get(id).cloned() else {
                anyhow::bail!("R-U8-ARITH: local {id} is no lane local");
            };
            return lower_local(ctx, *id, &local, used);
        }
        LaneNode::Abs(x) => {
            let (v, nan) = lower(ctx, x)?;
            let blk = ctx.block();
            let negative = blk.icmp_slt(I32, &v, "0");
            let negated = blk.sub(I32, "0", &v);
            return Ok((blk.select(I1, &negative, I32, &negated, &v), nan));
        }
        LaneNode::Select(condition, then_expr, else_expr) => {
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
        LaneNode::Other => anyhow::bail!("R-U8-ARITH: not a lane node"),
    };
    let operand = match op {
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => Use::Value,
        _ => Use::ToInt32,
    };
    let (lv, ln) = lower_used(ctx, left, operand)?;
    let (rv, rn) = lower_used(ctx, right, operand)?;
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

/// The miss arm of a one-statement lane (the module docs), while the
/// statement's value tree is lowered.
#[derive(Debug)]
pub(crate) struct MissArm {
    /// The store's value tree.
    value: Expr,
    /// The slot an arm leaves the statement's value in, and the block that
    /// stores it (`typed_element::try_lower_store`).
    slot: String,
    store_label: String,
    /// The hot `i32` of each read lowered so far, in evaluation order.
    done: Vec<String>,
    /// `ctx.scoped_temp_roots.len()` where the arm opened.
    depth: usize,
}

/// An index whose evaluation reads bindings and literals only.
fn plain_index(e: &Expr) -> bool {
    match e {
        Expr::LocalGet(_) => true,
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub,
            left,
            right,
            ..
        } => plain_index(left) && plain_index(right),
        _ => literal(e).is_some(),
    }
}

/// A lane tree the miss arm serves: reads of a binding at a plain index,
/// literals, binary operators and `Math.abs`. [`lower`] and [`substitute`]
/// visit its reads in the same order (evaluation order).
fn arm_tree(e: &Expr) -> bool {
    if literal(e).is_some() {
        return true;
    }
    if let Some((object, index, _)) = read_parts(e) {
        return matches!(object, Expr::LocalGet(_)) && plain_index(index);
    }
    match e {
        Expr::Binary { left, right, .. } => arm_tree(left) && arm_tree(right),
        Expr::MathAbs(x) => arm_tree(x),
        _ => false,
    }
}

/// Does a store statement with this value (discarded, a lane store:
/// [`store_applies`]) take the miss arm? Only a value with an exit: one the
/// operand group of the store takes as collecting, so the group protects
/// the receiver and key across it.
pub(crate) fn miss_arm_applies(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    miss_arm_enabled() && arm_tree(value) && crate::rooting::any_operand_may_collect(ctx, [value])
}

/// R-LANE-UPDATE: does `index`, the key of an element update `x[k]++`, take
/// the lane with a miss arm? A tree the arm serves ([`arm_tree`]) with a
/// read and an int32 range: when every read hits, the key's Number is the
/// lane's `i32` exactly (`+` and `-` stay inside int32, a bitwise result is
/// an int32). A read that misses finishes the update in its own exit: the
/// rest of the key as ordinary JavaScript, then the complete update under
/// that key (`typed_array_update::lower_kind_lane`). Not inside a call-free
/// loop copy, which holds no exit.
pub(crate) fn key_applies(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    // The key slot of the exit is not scanned. It holds a Number or
    // `undefined` only because no read of the key can be declined on its
    // receiver: `range` admits a read only through `proven_int_read_kind`,
    // which takes `Proof::Owner` / `Proof::OwnerOrView` sites alone (no
    // receiver test, no `Brand`, no nullish receiver), so a read's cold
    // `[[Get]]` is an out-of-bounds or detached read of a typed array of an
    // integer kind: `undefined` or a Number. This test is key_applies' own;
    // `arm_tree` only names the shape.
    miss_arm_enabled()
        && ctx.nopoll_clone_depth == 0
        && arm_tree(index)
        && has_read(ctx, index)
        && range(ctx, index).is_some()
        && crate::rooting::any_operand_may_collect(ctx, [index])
}

/// Opens the miss arm for the value tree lowered next: the value slot and
/// the block the caller fills with the statement's `[[Set]]`.
pub(crate) fn miss_arm_begin(ctx: &mut FnCtx<'_>, value: &Expr) -> MissArmStore {
    // The set of bindings the hot path writes between an exit and the join
    // is empty: the tree has reads, literals and operators only.
    assert!(
        arm_tree(value),
        "R-U8-ARITH miss arm: the value tree may write a binding"
    );
    let slot = ctx.func.alloca_entry(DOUBLE);
    let block = ctx.new_cold_block("u8.miss.store");
    let store_label = ctx.block_label(block);
    // A call-free loop copy (`stmt::loops::nopoll_clone`) cuts every block
    // that holds a call and replays the iteration. It never holds a store:
    // its admission refuses every element store, so no exit is cut there.
    debug_assert_eq!(
        ctx.nopoll_clone_depth, 0,
        "R-U8-ARITH miss arm: a store inside a call-free loop copy"
    );
    let depth = ctx.scoped_temp_roots.len();
    ctx.u8_miss_arm = Some(MissArm {
        value: value.clone(),
        slot: slot.clone(),
        store_label,
        done: Vec::new(),
        depth,
    });
    MissArmStore { slot, block, depth }
}

#[cfg(test)]
thread_local! {
    /// Test hook: put a raw collecting call line at the head of the exit's
    /// store (a live hold region must refuse the function).
    pub(crate) static INJECT_RAW_CALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What the store keeps of an open miss arm: the value slot, the block of
/// the statement's `[[Set]]`, and the rooting scope depth the arm opened at.
pub(crate) struct MissArmStore {
    pub slot: String,
    pub block: usize,
    depth: usize,
}

/// The rooting scopes open here are the ones open where the arm began.
pub(crate) fn miss_arm_same_depth(ctx: &FnCtx<'_>, arm: &MissArmStore) {
    assert_eq!(
        ctx.scoped_temp_roots.len(),
        arm.depth,
        "R-U8-ARITH miss arm: a rooting scope differs between the exit and the join"
    );
}

/// Closes the miss arm (the value tree is lowered).
pub(crate) fn miss_arm_end(ctx: &mut FnCtx<'_>) {
    ctx.u8_miss_arm = None;
}

/// A read of the open miss arm hit: its hot `i32`.
pub(crate) fn miss_arm_hit(ctx: &mut FnCtx<'_>, v: &str) {
    if let Some(arm) = ctx.u8_miss_arm.as_mut() {
        arm.done.push(v.to_owned());
    }
}

/// `tree` with its first reads, in evaluation order, replaced by reads of
/// `carriers`; later reads stay.
fn substitute(tree: &Expr, carriers: &[u32], at: &mut usize) -> Expr {
    if literal(tree).is_some() {
        return tree.clone();
    }
    if read_parts(tree).is_some() {
        let i = *at;
        *at += 1;
        return carriers
            .get(i)
            .map_or_else(|| tree.clone(), |carrier| Expr::LocalGet(*carrier));
    }
    match tree {
        Expr::Binary {
            op,
            left,
            right,
            byte_offset,
        } => {
            let left = Box::new(substitute(left, carriers, at));
            let right = Box::new(substitute(right, carriers, at));
            Expr::Binary {
                op: *op,
                left,
                right,
                byte_offset: *byte_offset,
            }
        }
        Expr::MathAbs(x) => Expr::MathAbs(Box::new(substitute(x, carriers, at))),
        other => other.clone(),
    }
}

/// Is `id` free to name a carrier: no binding of this function in any form,
/// and no member of a facts set keyed by local id?
fn carrier_id_free(ctx: &FnCtx<'_>, id: u32) -> bool {
    !(ctx.locals.contains_key(&id)
        || ctx.u8_lane_locals.contains_key(&id)
        || ctx.scoped_temp_roots.iter().any(|(bound, _)| *bound == id)
        || ctx.local_type_hint(&id).is_some()
        || ctx.boxed_vars.contains(&id)
        || ctx.closure_captures.contains_key(&id)
        || ctx.module_globals.contains_key(&id)
        || ctx.facts_number_locals.contains(&id)
        || ctx.facts_number_cells.contains(&id)
        || ctx.facts_int32_locals.contains(&id))
}

/// A facts-verification build checks a value that goes into, or comes out
/// of, the unscanned key slot of an element update's exit
/// (`typed_array_update::lower_kind_lane`, the miss arm's slot): it is a
/// Number or `undefined`, never a reference. One tag test; a failure stops
/// the program with the witness exit (86).
pub(crate) fn slot_witness(ctx: &mut FnCtx<'_>, value: &str, what: &str) {
    if !crate::verify_facts::enabled() {
        return;
    }
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(value);
    let number = crate::codegen::emit_plain_number_bits_test(blk, &bits);
    let undefined = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let plain = blk.or(I1, &number, &undefined);
    crate::verify_facts::covered(
        crate::verify_facts::Fact::LaneLocal,
        || serde_json::json!({ "key_slot": what }),
    );
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("u8.slot.verify_miss");
    let next = ctx.new_cold_block("u8.slot.verified");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(&plain, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!("key slot value ({what})"),
        crate::verify_facts::Fact::LaneLocal,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, value)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

/// A facts-verification build checks the carrier of the missed read `read`:
/// its slot holds the `[[Get]]` result `missed`, and that is a Number or
/// `undefined`, not a heap reference.
fn carrier_witness(ctx: &mut FnCtx<'_>, slot: &str, missed: &str, read: usize) {
    if !crate::verify_facts::enabled() {
        return;
    }
    let blk = ctx.block();
    let held = blk.load(DOUBLE, slot);
    let bits = blk.bitcast_double_to_i64(&held);
    let got = blk.bitcast_double_to_i64(missed);
    let same = blk.icmp_eq(I64, &bits, &got);
    let number = crate::codegen::emit_plain_number_bits_test(blk, &bits);
    let undefined = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let plain = blk.or(I1, &number, &undefined);
    let right = blk.and(I1, &same, &plain);
    crate::verify_facts::covered(
        crate::verify_facts::Fact::LaneLocal,
        || serde_json::json!({ "miss_arm_read": read }),
    );
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("u8.miss.verify_miss");
    let next = ctx.new_cold_block("u8.miss.verified");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(&right, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!("miss arm value of read {read}"),
        crate::verify_facts::Fact::LaneLocal,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, &held)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

/// The cold arm of a read of the open miss arm, in the current block:
/// `missed` is the `[[Get]]` result of the read of `receiver`. Evaluates the
/// rest of the statement's value as ordinary JavaScript over the reads done
/// so far (the hot path's values) and `missed`, leaves it in the arm's slot
/// and branches to the statement's store. The block is terminated on return.
pub(crate) fn miss_arm_finish(ctx: &mut FnCtx<'_>, receiver: &str, missed: &str) -> Result<()> {
    let Some(arm) = ctx.u8_miss_arm.take() else {
        anyhow::bail!("R-U8-ARITH: no miss arm is open");
    };
    let mut values = Vec::with_capacity(arm.done.len() + 1);
    for v in &arm.done {
        values.push(ctx.block().sitofp(I32, v, DOUBLE));
    }
    values.push(match miss_arm_sabotaged() {
        None => missed.to_owned(),
        Some(Wrong::Zero) => "0.0".to_owned(),
        Some(Wrong::Reference) => receiver.to_owned(),
    });
    // Private bindings that hold those values while the rest is lowered.
    // A carrier's slot is an entry alloca outside the frame homes, which the
    // collector does not scan, and the rest of the tree runs calls. It holds
    // no reference: a hot read's value is a Number, and the missed `[[Get]]`
    // gives a Number or `undefined` (the module docs, (b)). Its id is one no
    // binding, lane local, scoped root or facts set of this function names.
    let mut carriers = Vec::with_capacity(values.len());
    let mut carrier = u32::MAX - 1;
    for value in &values {
        while !carrier_id_free(ctx, carrier) {
            carrier -= 1;
        }
        let slot = ctx.func.alloca_entry(DOUBLE);
        ctx.block().store(DOUBLE, value, &slot);
        ctx.locals.insert(carrier, slot.clone());
        if carriers.len() == arm.done.len() {
            carrier_witness(ctx, &slot, missed, arm.done.len());
        }
        carriers.push(carrier);
        carrier -= 1;
    }
    let rest = substitute(&arm.value, &carriers, &mut 0);
    // The hot path goes on after this block, so lowering the rest must leave
    // nothing behind that says "computed" about code only the exit runs. A
    // tree of binary operators, `Math.abs`, literals and locals (`arm_tree`)
    // leaves: frame slots recorded as bound (`shadow_slots_bound` only lets
    // a clear of a never-bound slot be skipped, so one more entry is one
    // more clear), the native representation log, interned strings and
    // module helpers.
    let lowered = super::lower_expr(ctx, &rest);
    for carrier in &carriers {
        ctx.locals.remove(carrier);
    }
    let value = lowered?;
    assert_eq!(
        ctx.scoped_temp_roots.len(),
        arm.depth,
        "R-U8-ARITH miss arm: the exit leaves a rooting scope open"
    );
    slot_witness(ctx, &value, "miss arm store");
    let blk = ctx.block();
    blk.store(DOUBLE, &value, &arm.slot);
    blk.br(&arm.store_label);
    ctx.u8_miss_arm = Some(arm);
    Ok(())
}

/// Reads of local `id` in `e` that stand in a lane position: reached from
/// `e` through lane operators only.
fn lane_reads(e: &Expr, id: u32) -> usize {
    match e {
        Expr::LocalGet(got) => usize::from(*got == id),
        Expr::Binary { .. }
        | Expr::Compare { .. }
        | Expr::Logical { .. }
        | Expr::MathAbs(_)
        | Expr::Conditional { .. } => {
            let mut reads = 0;
            perry_hir::walker::walk_expr_children(e, &mut |child| reads += lane_reads(child, id));
            reads
        }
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
    if !locals_enabled()
        || !(read_parts(init).is_some()
            || matches!(
                init,
                Expr::Binary { .. } | Expr::MathAbs(_) | Expr::Conditional { .. }
            ))
    {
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
    if all > 0 && all == lane {
        return Some(*id);
    }
    // R-TOINT32-LOCAL: one element read whose every later read is a direct
    // operand of `& | ^ << >> >>>`. The operator takes ToInt32 of it, which
    // the lane holds; the binding's own slot is written as before.
    if all == 0 || !toint32_local_enabled() || read_parts(init).is_none() {
        return None;
    }
    let mut converted = 0usize;
    let is_read = |e: &Expr| usize::from(matches!(e, Expr::LocalGet(got) if got == id));
    crate::collectors::for_each_expr_in_stmts(rest, &mut |e| {
        if let Expr::Binary {
            op:
                BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::Shl
                | BinaryOp::Shr
                | BinaryOp::UShr,
            left,
            right,
            ..
        } = e
        {
            converted += is_read(left) + is_read(right);
        }
    });
    (all == converted).then_some(*id)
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
        || ctx
            .scoped_temp_roots
            .iter()
            .any(|(bound, _)| *bound == carrier)
    {
        carrier -= 1;
    }
    ctx.locals.insert(carrier, value_slot);
    let declared =
        crate::stmt::lower_let(ctx, id, name, Some(&Expr::LocalGet(carrier)), ty, mutable);
    ctx.locals.remove(&carrier);
    declared?;
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::LaneLocal,
        || serde_json::json!({ "local": id }),
    );
    ctx.u8_lane_locals.insert(
        id,
        LaneLocal {
            v: v_slot,
            nan: nan_slot,
            range,
            miss,
            bare: read_parts(init).is_some(),
        },
    );
    Ok(true)
}

#[cfg(test)]
#[path = "u8_arith_tests.rs"]
mod tests;
