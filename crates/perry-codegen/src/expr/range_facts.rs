use perry_hir::{BinaryOp, CompareOp, Expr, UpdateOp};

use crate::native_value::{
    layout_decision_for_type, AliasState, BoundsProof, BoundsState, BufferViewSlot,
    GuardedBufferIndex, LengthSource, MaterializationReason, PodLayoutDecision,
};

use super::FnCtx;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IntRange {
    pub min: i64,
    pub max: i64,
}

impl IntRange {
    pub(crate) fn exact(value: i64) -> Self {
        Self {
            min: value,
            max: value,
        }
    }

    pub(crate) fn is_nonnegative(self) -> bool {
        self.min >= 0
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct IntRangeFact {
    pub local_id: u32,
    pub scope_id: u32,
    pub range: IntRange,
}

fn resolve_native_i32_alias(ctx: &FnCtx<'_>, mut id: u32) -> u32 {
    let mut seen = std::collections::HashSet::new();
    while let Some(next) = ctx.native_i32_aliases.get(&id).copied() {
        if !seen.insert(id) {
            break;
        }
        id = next;
    }
    id
}

pub(crate) fn local_value_alias_root(ctx: &FnCtx<'_>, mut id: u32) -> u32 {
    let mut seen = std::collections::HashSet::new();
    while let Some(next) = ctx.local_value_aliases.get(&id).copied() {
        if !seen.insert(id) {
            break;
        }
        id = next;
    }
    id
}

pub(crate) fn record_local_value_alias_for_write(ctx: &mut FnCtx<'_>, id: u32, value: &Expr) {
    if let Expr::LocalGet(source_id) = value {
        let root = local_value_alias_root(ctx, *source_id);
        if root != id {
            ctx.local_value_aliases.insert(id, root);
            return;
        }
    }
    ctx.local_value_aliases.remove(&id);
}

fn native_i32_alias_chain_mentions(
    aliases: &std::collections::HashMap<u32, u32>,
    alias_id: u32,
    target_id: u32,
) -> bool {
    if alias_id == target_id {
        return true;
    }
    let mut id = alias_id;
    let mut seen = std::collections::HashSet::new();
    while let Some(next) = aliases.get(&id).copied() {
        if next == target_id {
            return true;
        }
        if !seen.insert(id) {
            break;
        }
        id = next;
    }
    false
}

fn native_index_source_local(ctx: &FnCtx<'_>, expr: &Expr) -> Option<u32> {
    match expr {
        Expr::LocalGet(id) => Some(resolve_native_i32_alias(ctx, *id)),
        Expr::Binary {
            op: BinaryOp::BitOr,
            left,
            right,
            ..
        } if matches!(right.as_ref(), Expr::Integer(0)) => native_index_source_local(ctx, left),
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
            if args.len() == 1 =>
        {
            let Expr::FuncRef(fid) = callee.as_ref() else {
                return None;
            };
            if ctx.i32_identity_functions.contains(fid) {
                native_index_source_local(ctx, &args[0])
            } else {
                None
            }
        }
        _ => None,
    }
}

/// 2^53. Up to it every integer is a double and `+`, `-`, `*` of two
/// integers whose exact result stays inside is that result; past it the
/// program's double arithmetic rounds, and the `i64` a rule computes here is
/// no longer the value the program holds (`(i + 2^60) - 2^60` is 0 or 256,
/// never `i`).
const EXACT_LIMIT: u64 = 1 << 53;

/// The range rules of this module are those of doubles: a bound or a
/// constant past ±2^53 proves nothing ([`exact_int`]), a quotient is a range
/// only where it is an integer ([`checked_range_div`],
/// [`truncated_quotient_range`]), and a constant's bitwise operators wrap to
/// int32 as the language does ([`constant_i64_expr`]).
/// `PERRY_INT_RANGE_EXACT=0` (`off`, `false`) restores the `i64` rules
/// before, which claim `b[i / 4]` an integer key in `[0, 2]` for `i` in
/// `[0, 8]` and `x & (6442450944 >> 31)` inside `[0, 3]`.
fn exact_rules() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_INT_RANGE_EXACT").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// `value` when the program's doubles hold it exactly ([`EXACT_LIMIT`]).
fn exact_int(value: i64) -> Option<i64> {
    (!exact_rules() || value.unsigned_abs() <= EXACT_LIMIT).then_some(value)
}

/// The range a rule computed from its operands' bounds with checked `i64`
/// arithmetic: `None` when a bound overflowed or left the exact integers.
fn checked_range(min: Option<i64>, max: Option<i64>) -> Option<IntRange> {
    Some(IntRange {
        min: exact_int(min?)?,
        max: exact_int(max?)?,
    })
}

fn f64_to_i64_constant(value: f64) -> Option<i64> {
    if value.is_finite() && value.fract() == 0.0 {
        let min = i64::MIN as f64;
        let max = i64::MAX as f64;
        // `max` is 2^63, which `as i64` saturates: exclusive.
        if value >= min && value < max {
            return exact_int(value as i64);
        }
        if value == max && !exact_rules() {
            return Some(value as i64);
        }
    }
    None
}

fn checked_range_add(lhs: IntRange, rhs: IntRange) -> Option<IntRange> {
    checked_range(lhs.min.checked_add(rhs.min), lhs.max.checked_add(rhs.max))
}

fn checked_range_sub(lhs: IntRange, rhs: IntRange) -> Option<IntRange> {
    checked_range(lhs.min.checked_sub(rhs.max), lhs.max.checked_sub(rhs.min))
}

fn checked_range_mul(lhs: IntRange, rhs: IntRange) -> Option<IntRange> {
    let candidates = [
        lhs.min.checked_mul(rhs.min)?,
        lhs.min.checked_mul(rhs.max)?,
        lhs.max.checked_mul(rhs.min)?,
        lhs.max.checked_mul(rhs.max)?,
    ];
    checked_range(
        candidates.iter().min().copied(),
        candidates.iter().max().copied(),
    )
}

/// `l / d` as an integer range: one dividend the positive constant divisor
/// divides. A range of dividends has fractions between its bounds (`i / 4`
/// for `i` in `[0, 8]` is 0.25 at 1), and an integer range claims an
/// integer key: its truncation is [`truncated_quotient_range`]'s.
fn checked_range_div(lhs: IntRange, rhs: IntRange) -> Option<IntRange> {
    if rhs.min == rhs.max && rhs.min > 0 && lhs.min % rhs.min == 0 && lhs.max % rhs.min == 0 {
        if exact_rules() && lhs.min != lhs.max {
            return None;
        }
        return Some(IntRange {
            min: lhs.min / rhs.min,
            max: lhs.max / rhs.min,
        });
    }
    None
}

/// `(l / d) | 0` for a positive constant `d`: the quotient truncated toward
/// zero, which is monotone in the dividend, so its bounds are the truncated
/// quotients of the dividend's. Inside int32 the `| 0` adds no wrap.
fn truncated_quotient_range(lhs: IntRange, rhs: IntRange) -> Option<IntRange> {
    if rhs.min != rhs.max || rhs.min <= 0 {
        return None;
    }
    let range = IntRange {
        min: lhs.min / rhs.min,
        max: lhs.max / rhs.min,
    };
    (range.min >= i32::MIN as i64 && range.max <= i32::MAX as i64).then_some(range)
}

/// Smallest all-ones value covering `value` (`255 → 255`, `256 → 511`,
/// `0 → 0`). An upper bound for `a | b` / `a & b` results whose operands are
/// bounded by `value`: OR/AND cannot set a bit above the highest bit of
/// either operand's cover.
fn ones_cover(value: i64) -> i64 {
    debug_assert!(value >= 0);
    if value == 0 {
        return 0;
    }
    ((1u64 << (64 - (value as u64).leading_zeros())) - 1) as i64
}

/// `a & b` where both operands carry non-negative ranges bounded by
/// `i32::MAX`: `ToInt32` of a value in `[0, 2^31)` cannot wrap or change
/// sign, and AND of two non-negative i32 values is bounded by each operand.
fn checked_range_bitand(lhs: IntRange, rhs: IntRange) -> Option<IntRange> {
    if lhs.min >= 0 && rhs.min >= 0 && lhs.max <= i32::MAX as i64 && rhs.max <= i32::MAX as i64 {
        return Some(IntRange {
            min: 0,
            max: lhs.max.min(rhs.max),
        });
    }
    None
}

/// `a | b` where both operands carry non-negative ranges bounded by
/// `i32::MAX`: OR cannot clear bits (so it is at least each operand) and
/// cannot set a bit above either operand's ones-cover.
fn checked_range_bitor(lhs: IntRange, rhs: IntRange) -> Option<IntRange> {
    if lhs.min >= 0 && rhs.min >= 0 && lhs.max <= i32::MAX as i64 && rhs.max <= i32::MAX as i64 {
        return Some(IntRange {
            min: lhs.min.max(rhs.min),
            max: ones_cover(lhs.max) | ones_cover(rhs.max),
        });
    }
    None
}

/// A constant operand of `&` usable as a result mask: a non-negative integer
/// `≤ i32::MAX`, so `ToInt32` leaves it unchanged and its sign bit is clear.
fn bitand_mask_constant(ctx: &FnCtx<'_>, expr: &Expr) -> Option<i64> {
    let mask = constant_i64_expr(ctx, expr)?;
    (0..=i64::from(i32::MAX)).contains(&mask).then_some(mask)
}

/// Value range of an `object[index]` load from a width-tracked integer-element
/// typed array when the index is provably in bounds: the element kind bounds
/// the value (an in-bounds `Int32Array` read is always an i32 integer, a
/// `Uint8Array` read is `[0, 255]`, …). Out of bounds would read `undefined`,
/// so the same static bounds proof the unchecked native load relies on gates
/// the range. The index range is computed through the SAME `seen` set as the
/// enclosing walk so mutually-recursive local aliases keep their cycle
/// breaker.
fn int_typed_array_load_range(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    seen: &mut std::collections::HashSet<u32>,
) -> Option<IntRange> {
    use crate::native_value::{BufferElem, BufferIndexUnit, MaterializationReason};
    if ctx.disable_buffer_fast_path {
        return None;
    }
    let Expr::LocalGet(id) = object else {
        return None;
    };
    let view = ctx.receiver_descriptors.buffer_view(id)?;
    if view.index_unit != BufferIndexUnit::Element
        || !view.alias.allows_noalias()
        || view.scope_idx.is_none()
    {
        return None;
    }
    if ctx.closure_captures.contains_key(id)
        || matches!(
            ctx.buffer_hazard_reasons.get(id),
            Some(MaterializationReason::ClosureCapture)
        )
    {
        return None;
    }
    let elem_range = match view.elem {
        BufferElem::I8 => IntRange {
            min: -128,
            max: 127,
        },
        BufferElem::U8 | BufferElem::U8Clamped => IntRange { min: 0, max: 255 },
        BufferElem::I16 => IntRange {
            min: -32768,
            max: 32767,
        },
        BufferElem::U16 => IntRange { min: 0, max: 65535 },
        BufferElem::I32 => IntRange {
            min: i32::MIN as i64,
            max: i32::MAX as i64,
        },
        BufferElem::U32 => IntRange {
            min: 0,
            max: u32::MAX as i64,
        },
        BufferElem::F32 | BufferElem::F64 => return None,
    };
    let index_range = int_range_expr_inner(ctx, index, seen)?;
    let length_min = view
        .length_source
        .as_ref()
        .and_then(|source| length_source_range(ctx, source))?
        .min;
    if index_range.min >= 0 && index_range.max < length_min {
        Some(elem_range)
    } else {
        None
    }
}

fn pod_layout_constant_i64(ctx: &FnCtx<'_>, expr: &Expr) -> Option<i64> {
    match expr {
        Expr::PodLayoutSizeOf { ty } => match layout_decision_for_type(ctx, ty) {
            PodLayoutDecision::Layout(layout) => Some(i64::from(layout.size)),
            _ => None,
        },
        Expr::PodLayoutAlignOf { ty } => match layout_decision_for_type(ctx, ty) {
            PodLayoutDecision::Layout(layout) => Some(i64::from(layout.alignment)),
            _ => None,
        },
        Expr::PodLayoutOffsetOf { ty, field_path } => match layout_decision_for_type(ctx, ty) {
            PodLayoutDecision::Layout(layout) => layout
                .fields
                .iter()
                .find(|field| field.path == *field_path)
                .map(|field| i64::from(field.offset)),
            _ => None,
        },
        _ => None,
    }
}

fn int_range_for_local(
    ctx: &FnCtx<'_>,
    id: u32,
    seen: &mut std::collections::HashSet<u32>,
) -> Option<IntRange> {
    if let Some(fact) = ctx
        .int_range_facts
        .iter()
        .rev()
        .find(|fact| fact.local_id == id)
    {
        return Some(fact.range);
    }
    if !seen.insert(id) {
        return None;
    }
    let result = if let Some(alias) = ctx.int_range_aliases.get(&id) {
        int_range_expr_inner(ctx, alias, seen)
    } else {
        ctx.compile_time_constants
            .get(&id)
            .and_then(|value| f64_to_i64_constant(*value))
            .map(IntRange::exact)
    };
    // #7286 lever (c): last resort — an interprocedural summary for a numeric
    // parameter. Without it one unbounded parameter leaf poisons the whole
    // index expression and demotes EVERY array access in the function.
    let result = result.or_else(|| ctx.param_int_ranges.get(&id).copied());
    // The whole-program interval of a proven int32 `let`: the weakest proof,
    // read only when nothing local bounds the local.
    let result = result.or_else(|| facts_local_range(ctx, id));
    seen.remove(&id);
    result
}

/// `PERRY_FACTS_LOCAL_RANGES=0` (`off`, `false`): codegen's range proofs do
/// not read the whole-program interval of a proven int32 `let` or of a typed
/// body's I32 parameter (main before this rule).
pub(crate) fn facts_local_ranges() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_FACTS_LOCAL_RANGES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// The whole-program interval (wpfacts `BindingFacts::int_range`) of local
/// `id` when this body holds it as a proven int32 `let`
/// (`FnCtx::facts_int32_locals`): every value the local ever holds is an
/// integer in it, at every read, so it is a range proof that needs no
/// dominating guard. Check mode witnesses the interval at every store into
/// such a local (`codegen::facts_int32_locals::witness_exact`). The negative
/// control `PERRY_FACTS_SABOTAGE=localrange` claims the interval's lower
/// bound alone.
pub(crate) fn facts_local_range(ctx: &FnCtx<'_>, id: u32) -> Option<IntRange> {
    if !facts_local_ranges() || ctx.wpfacts_off {
        return None;
    }
    // INT64D: an i64-slot local's interval is the same proof, one width up.
    if let Some(range) = super::int64_local::range(ctx, id) {
        return Some(range);
    }
    if !ctx.facts_int32_locals.contains(&id) {
        return None;
    }
    let &(min, max) = ctx.wpfacts.int32_ranges.get(&id)?;
    if std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("localrange") {
        return Some(IntRange { min, max: min });
    }
    Some(IntRange { min, max })
}

fn int_range_expr_inner(
    ctx: &FnCtx<'_>,
    expr: &Expr,
    seen: &mut std::collections::HashSet<u32>,
) -> Option<IntRange> {
    match expr {
        Expr::Integer(n) => exact_int(*n).map(IntRange::exact),
        Expr::Number(n) => f64_to_i64_constant(*n).map(IntRange::exact),
        Expr::PodLayoutSizeOf { .. }
        | Expr::PodLayoutAlignOf { .. }
        | Expr::PodLayoutOffsetOf { .. } => pod_layout_constant_i64(ctx, expr).map(IntRange::exact),
        Expr::LocalGet(id) => int_range_for_local(ctx, *id, seen),
        // The literal choices exposed by a private constant-array read retain
        // their integer range through selection. Only literal leaves qualify:
        // an arbitrary condition can write a local before selecting its value.
        Expr::Conditional { .. } => literal_selection_range(ctx, expr),
        // A proven integer is never nullish, so the right operand is not
        // evaluated and cannot affect the result's range.
        Expr::Logical {
            op: perry_hir::LogicalOp::Coalesce,
            left,
            ..
        } => int_range_expr_inner(ctx, left, seen),
        // An update expression is both a read and a write, but its returned
        // value still has an exact range relative to the value on entry:
        // postfix returns the old range, prefix returns the stepped range.
        // Keeping that distinction lets a proven loop counter remain an
        // integer element key in `table[++i]` without truncating a fractional
        // or out-of-range dynamic property key into an i32 index.
        Expr::Update { id, op, prefix } => {
            let old = int_range_for_local(ctx, *id, seen)?;
            if !prefix {
                return Some(old);
            }
            match op {
                UpdateOp::Increment => checked_range_add(old, IntRange::exact(1)),
                UpdateOp::Decrement => checked_range_sub(old, IntRange::exact(1)),
            }
        }
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            int_typed_array_load_range(ctx, object, index, seen)
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            // Result-shape rules that need no range on one (or either)
            // operand. `e & K` with a non-negative i32 constant `K` is
            // `ToInt32(e) & K ∈ [0, K]` for EVERY `e` (NaN, fractional,
            // negative, non-numeric — `ToInt32` coerces first, the mask
            // bounds last), and `e >>> k` is a `ToUint32` result shifted
            // right, bounded by the shift amount alone. Both results are
            // integral by construction, so they are safe to feed the
            // unchecked buffer-bounds proofs (a fractional index would read
            // a named property, not an element — these ops cannot produce
            // one). This is what lets `S[i & 1023]` / `S[x >>> 24]` /
            // `S[0x100 | ((x >> 16) & 0xff)]` (the bcryptjs Blowfish S-box
            // shapes) prove bounds against a known view length.
            if matches!(op, BinaryOp::BitAnd) {
                if let Some(mask) =
                    bitand_mask_constant(ctx, left).or_else(|| bitand_mask_constant(ctx, right))
                {
                    return Some(IntRange { min: 0, max: mask });
                }
            }
            if matches!(op, BinaryOp::UShr) {
                // JS `>>>` shifts by `ToUint32(rhs) & 31`; any result is a
                // Uint32. A constant shift of `k ∈ [1, 31]` tightens the
                // bound to `2^(32-k) - 1`.
                let max = match constant_i64_expr(ctx, right).map(|k| (k as u64) & 31) {
                    Some(k) if k > 0 => (1i64 << (32 - k)) - 1,
                    _ => i64::from(u32::MAX),
                };
                return Some(IntRange { min: 0, max });
            }
            // `(n / d) | 0`: the truncated quotient, where the quotient
            // itself is no integer range.
            if exact_rules() && matches!(op, BinaryOp::BitOr) {
                for (quotient, zero) in [(left, right), (right, left)] {
                    let Expr::Binary {
                        op: BinaryOp::Div,
                        left: dividend,
                        right: divisor,
                        ..
                    } = quotient.as_ref()
                    else {
                        continue;
                    };
                    if constant_i64_expr(ctx, zero) != Some(0) {
                        continue;
                    }
                    let n = int_range_expr_inner(ctx, dividend, seen)?;
                    let d = int_range_expr_inner(ctx, divisor, seen)?;
                    return truncated_quotient_range(n, d);
                }
            }
            let lhs = int_range_expr_inner(ctx, left, seen)?;
            let rhs = int_range_expr_inner(ctx, right, seen)?;
            match op {
                BinaryOp::Add => checked_range_add(lhs, rhs),
                BinaryOp::Sub => checked_range_sub(lhs, rhs),
                BinaryOp::Mul => checked_range_mul(lhs, rhs),
                BinaryOp::Div => checked_range_div(lhs, rhs),
                // `| 0` keeps the (possibly negative) operand range exactly.
                BinaryOp::BitOr if rhs.min == 0 && rhs.max == 0 => {
                    if lhs.min >= i32::MIN as i64 && lhs.max <= i32::MAX as i64 {
                        Some(lhs)
                    } else {
                        None
                    }
                }
                BinaryOp::BitOr if lhs.min == 0 && lhs.max == 0 => {
                    if rhs.min >= i32::MIN as i64 && rhs.max <= i32::MAX as i64 {
                        Some(rhs)
                    } else {
                        None
                    }
                }
                BinaryOp::BitOr => checked_range_bitor(lhs, rhs),
                BinaryOp::BitAnd => checked_range_bitand(lhs, rhs),
                _ => None,
            }
        }
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
            if args.len() == 3 =>
        {
            let Expr::FuncRef(fid) = callee.as_ref() else {
                return None;
            };
            if !ctx.clamp3_functions.contains(fid) {
                return None;
            }
            // The call returns `v` itself where it lies between the bounds:
            // a fraction, NaN or a string `v` is no integer of the range.
            if int_range_expr_inner(ctx, &args[0], seen).is_none()
                && !is_integer_chain(ctx, &args[0])
            {
                return None;
            }
            let lo = int_range_expr_inner(ctx, &args[1], seen)?;
            let hi = int_range_expr_inner(ctx, &args[2], seen)?;
            if lo.max <= hi.min {
                Some(IntRange {
                    min: lo.min,
                    max: hi.max,
                })
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The ctx-free i32 chain admits `e`: its value is an integer Number.
fn is_integer_chain(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    super::can_lower_expr_as_i32(
        e,
        &ctx.i32_counter_slots,
        ctx.flat_const_arrays,
        &ctx.array_row_aliases,
        ctx.native_facts.integer_locals(),
        &ctx.const_number_locals,
        ctx.clamp3_functions,
        ctx.clamp_u8_functions,
        ctx.integer_returning_functions,
        ctx.i32_identity_functions,
        ctx.unsigned_i32_locals,
    )
}

pub(crate) fn int_range_expr(ctx: &FnCtx<'_>, expr: &Expr) -> Option<IntRange> {
    int_range_expr_inner(ctx, expr, &mut std::collections::HashSet::new())
}

fn literal_selection_range(ctx: &FnCtx<'_>, expr: &Expr) -> Option<IntRange> {
    match expr {
        Expr::Integer(n) if i32::try_from(*n).is_ok() => Some(IntRange::exact(*n)),
        Expr::Number(n)
            if n.is_finite()
                && n.fract() == 0.0
                && (*n != 0.0 || !n.is_sign_negative())
                && *n >= i32::MIN as f64
                && *n <= i32::MAX as f64 =>
        {
            Some(IntRange::exact(*n as i64))
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            // Range consumers can lower an enclosing arithmetic tree natively.
            // Its other operands' facts must survive this condition, so do not
            // admit a call, write, getter, or a comparison that can ToPrimitive.
            let primitive = |e: &Expr| {
                matches!(e, Expr::Integer(_) | Expr::Number(_))
                    || matches!(e, Expr::LocalGet(_) if crate::type_analysis::expr_produces_canonical_raw_f64(ctx, e))
            };
            let pure = matches!(condition.as_ref(), Expr::Bool(_))
                || matches!(condition.as_ref(), Expr::Compare { left, right, .. } if primitive(left) && primitive(right));
            if !pure {
                return None;
            }
            let a = literal_selection_range(ctx, then_expr)?;
            let b = literal_selection_range(ctx, else_expr)?;
            Some(IntRange {
                min: a.min.min(b.min),
                max: a.max.max(b.max),
            })
        }
        _ => None,
    }
}

fn exact_i64_expr(ctx: &FnCtx<'_>, expr: &Expr) -> Option<i64> {
    let range = int_range_expr(ctx, expr)?;
    (range.min == range.max).then_some(range.min)
}

/// The integer `expr` is at every evaluation, computed as the program
/// computes it: `+ - * /` exact inside ±2^53 ([`exact_int`]), the bitwise
/// operators and shifts over the operands' ToInt32 (an exact integer's low
/// 32 bits) with the count modulo 32.
fn constant_i64_expr(ctx: &FnCtx<'_>, expr: &Expr) -> Option<i64> {
    match expr {
        Expr::Integer(n) => exact_int(*n),
        Expr::Number(n) => f64_to_i64_constant(*n),
        Expr::PodLayoutSizeOf { .. }
        | Expr::PodLayoutAlignOf { .. }
        | Expr::PodLayoutOffsetOf { .. } => pod_layout_constant_i64(ctx, expr),
        Expr::LocalGet(id) => ctx
            .compile_time_constants
            .get(id)
            .and_then(|value| f64_to_i64_constant(*value))
            .or_else(|| exact_i64_expr(ctx, expr)),
        Expr::Binary {
            op, left, right, ..
        } => {
            let lhs = constant_i64_expr(ctx, left)?;
            let rhs = constant_i64_expr(ctx, right)?;
            if exact_rules() {
                let (a, b) = (lhs as i32, rhs as i32);
                let count = (rhs as u32) & 31;
                return match op {
                    BinaryOp::Add => lhs.checked_add(rhs).and_then(exact_int),
                    BinaryOp::Sub => lhs.checked_sub(rhs).and_then(exact_int),
                    BinaryOp::Mul => lhs.checked_mul(rhs).and_then(exact_int),
                    BinaryOp::Div if rhs != 0 && lhs % rhs == 0 => Some(lhs / rhs),
                    BinaryOp::BitOr => Some(i64::from(a | b)),
                    BinaryOp::BitAnd => Some(i64::from(a & b)),
                    BinaryOp::BitXor => Some(i64::from(a ^ b)),
                    BinaryOp::Shl => Some(i64::from(a.wrapping_shl(count))),
                    BinaryOp::Shr => Some(i64::from(a >> count)),
                    _ => None,
                };
            }
            match op {
                BinaryOp::Add => lhs.checked_add(rhs),
                BinaryOp::Sub => lhs.checked_sub(rhs),
                BinaryOp::Mul => lhs.checked_mul(rhs),
                BinaryOp::Div if rhs != 0 && lhs % rhs == 0 => Some(lhs / rhs),
                BinaryOp::BitOr => Some(lhs | rhs),
                BinaryOp::BitAnd => Some(lhs & rhs),
                BinaryOp::BitXor => Some(lhs ^ rhs),
                BinaryOp::Shl if (0..63).contains(&rhs) => lhs.checked_shl(rhs as u32),
                BinaryOp::Shr if (0..63).contains(&rhs) => lhs.checked_shr(rhs as u32),
                _ => None,
            }
        }
        _ => None,
    }
}

fn length_source_range(ctx: &FnCtx<'_>, source: &LengthSource) -> Option<IntRange> {
    match source {
        LengthSource::Constant(n) => Some(IntRange::exact(*n)),
        LengthSource::Local { id, addend } => {
            let base = int_range_for_local(ctx, *id, &mut std::collections::HashSet::new())?;
            checked_range_add(base, IntRange::exact(*addend))
        }
        LengthSource::Unknown => None,
    }
}

fn length_source_constant(ctx: &FnCtx<'_>, source: &LengthSource) -> Option<i64> {
    let range = length_source_range(ctx, source)?;
    (range.min == range.max).then_some(range.min)
}

pub(crate) fn record_int_facts_for_let(
    ctx: &mut FnCtx<'_>,
    id: u32,
    init: Option<&Expr>,
    mutable: bool,
) {
    keep_copied_ranges(ctx, id);
    let Some(init_expr) = init else {
        ctx.int_range_aliases.remove(&id);
        ctx.nonnegative_integer_locals.remove(&id);
        return;
    };
    let range = int_range_expr(ctx, init_expr);
    if !mutable {
        // What an earlier copy of this declaration kept.
        ctx.int_range_facts.retain(|fact| fact.local_id != id);
    }
    if !mutable && range.is_some()
        || ctx.index_alias_writers.contains_key(&id)
            && super::index_key::is_char_code(ctx, init_expr)
    {
        ctx.int_range_aliases.insert(id, init_expr.clone());
    } else {
        ctx.int_range_aliases.remove(&id);
    }
    if range.is_some_and(IntRange::is_nonnegative)
        && !(mutable && super::loop_carried::shared(ctx, id))
    {
        start_nonnegative(ctx, id);
    } else {
        ctx.nonnegative_integer_locals.remove(&id);
    }
}

/// `id` is a non-negative integer from here to the end of the statement list
/// (`stmt::lower_stmts_from`).
pub(crate) fn start_nonnegative(ctx: &mut FnCtx<'_>, id: u32) {
    if ctx.nonnegative_integer_locals.insert(id) {
        ctx.nonnegative_integer_starts.insert(id);
    }
}

/// `id` is about to change: a constant that was computed from it
/// (`const k = id + 1`) keeps the range it had, and no longer follows what is
/// proved about `id` from here on.
fn keep_copied_ranges(ctx: &mut FnCtx<'_>, id: u32) {
    let copies: Vec<u32> = ctx
        .int_range_aliases
        .iter()
        .filter(|(alias, value)| {
            **alias != id
                && super::loop_carried::reads(value, id)
                && !super::index_key::is_char_code(ctx, value)
        })
        .map(|(alias, _)| *alias)
        .collect();
    for alias in copies {
        let range = int_range_expr(ctx, &Expr::LocalGet(alias));
        ctx.int_range_aliases.remove(&alias);
        if let Some(range) = range {
            ctx.int_range_facts.push(IntRangeFact {
                local_id: alias,
                // Of no loop: the constant never changes.
                scope_id: u32::MAX,
                range,
            });
        }
    }
}

/// A write keeps "a non-negative integer", or ends it. It cannot start it: it
/// may run in one branch only, and what follows the branch is lowered with the
/// same facts. [`starts_nonnegative`] does that where it is known to run.
pub(crate) fn record_int_facts_for_local_set(ctx: &mut FnCtx<'_>, id: u32, value: &Expr) {
    let remains_nonnegative = int_range_expr(ctx, value).is_some_and(IntRange::is_nonnegative);
    keep_copied_ranges(ctx, id);
    ctx.int_range_aliases.remove(&id);
    ctx.int_range_facts.retain(|fact| fact.local_id != id);
    if !remains_nonnegative {
        ctx.nonnegative_integer_locals.remove(&id);
    }
}

/// The local that the statement `expr` makes a non-negative integer.
pub(crate) fn starts_nonnegative(ctx: &FnCtx<'_>, expr: &Expr) -> Option<u32> {
    match expr {
        Expr::LocalSet(id, value)
            if int_range_expr(ctx, value).is_some_and(IntRange::is_nonnegative)
                && !super::loop_carried::shared(ctx, *id) =>
        {
            Some(*id)
        }
        _ => None,
    }
}

/// Drop everything lowering proved about the value of the `var` `id`.
pub(crate) fn forget_var_proofs(ctx: &mut FnCtx<'_>, id: u32) {
    keep_copied_ranges(ctx, id);
    ctx.proven_local_types.remove(&id);
    ctx.array_length_snapshots.remove(&id);
    ctx.int_range_aliases.remove(&id);
    ctx.nonnegative_integer_locals.remove(&id);
    ctx.int_range_facts.retain(|fact| fact.local_id != id);
    invalidate_local_write_facts(ctx, id);
}

pub(crate) fn invalidate_local_write_facts(ctx: &mut FnCtx<'_>, id: u32) {
    invalidate_value_facts(ctx, id);
    ctx.bounded_buffer_index_pairs
        .retain(|fact| fact.index_local_id != id && fact.buffer_local_id != id);
    ctx.guarded_buffer_index_pairs
        .retain(|fact| fact.index_local_id != id && fact.buffer_local_id != id);
    ctx.receiver_descriptors
        .invalidate_bounded_indices_for_local(id);
}

/// The part of [`invalidate_local_write_facts`] about the value `id` has at
/// this point: aliases of it, lengths it is a bound or the source of.
///
/// The rest are facts of a whole loop. The loop that makes one has checked
/// that its body does not write the counter, so they outlive the start of
/// that loop, which ends the facts here (`loop_carried::enter`).
pub(crate) fn invalidate_value_facts(ctx: &mut FnCtx<'_>, id: u32) {
    ctx.guarded_discriminant_aliases.remove(&id);
    // Drop the forward link AND any alias whose chain passes through `id` —
    // a stale `other -> id` link would otherwise resolve `other` to the
    // REASSIGNED `id`'s fresh facts (same chain hygiene as the
    // `native_i32_aliases` retain below).
    let value_aliases = ctx.local_value_aliases.clone();
    ctx.local_value_aliases
        .retain(|alias_id, _| !native_i32_alias_chain_mentions(&value_aliases, *alias_id, id));

    let aliases = ctx.native_i32_aliases.clone();
    ctx.native_i32_aliases
        .retain(|alias_id, _| !native_i32_alias_chain_mentions(&aliases, *alias_id, id));

    ctx.min_length_bounds
        .retain(|bound_id, buffer_ids| *bound_id != id && !buffer_ids.contains(&id));

    let mut stale_length_views = Vec::new();
    let mut owner_reassignment_views = Vec::new();
    for (view_id, view) in ctx.receiver_descriptors.buffer_views_mut() {
        if matches!(
            view.length_source.as_ref(),
            Some(LengthSource::Local { id: source_id, .. }) if *source_id == id
        ) {
            view.length_source = Some(LengthSource::Unknown);
            stale_length_views.push(view_id);
        }
        if view
            .native_owned
            .as_ref()
            .is_some_and(|native| native.owner_local_id == id)
        {
            view.alias = AliasState::MayAlias;
            view.scope_idx = None;
            if let Some(native) = view.native_owned.as_mut() {
                native.owner_rooted = false;
            }
            owner_reassignment_views.push(view_id);
        }
    }
    for view_id in stale_length_views {
        ctx.buffer_hazard_reasons
            .insert(view_id, MaterializationReason::StaleViewLength);
    }
    for view_id in owner_reassignment_views {
        ctx.buffer_hazard_reasons
            .insert(view_id, MaterializationReason::MissingOwnerRoot);
    }
}

pub(crate) fn record_int_facts_for_update(ctx: &mut FnCtx<'_>, id: u32, op: UpdateOp) {
    keep_copied_ranges(ctx, id);
    ctx.int_range_aliases.remove(&id);
    let was_nonnegative = ctx.nonnegative_integer_locals.contains(&id);

    // A dominating loop/branch fact remains useful after ++/--, but the write
    // must not make it narrower. Dropping the fact made the second `P[++i]` in
    // a Blowfish round opaque even after the first one had proved `[1, 16]`.
    // Widen each active fact to cover both the old and stepped intervals. The
    // union is conservative even when an update is conditional: lowering one
    // branch cannot make the fact assume that the other branch updated too.
    ctx.int_range_facts.retain_mut(|fact| {
        if fact.local_id != id {
            return true;
        }
        let shifted = match op {
            UpdateOp::Increment => checked_range_add(fact.range, IntRange::exact(1)),
            UpdateOp::Decrement => checked_range_sub(fact.range, IntRange::exact(1)),
        };
        if let Some(range) = shifted {
            fact.range = IntRange {
                min: fact.range.min.min(range.min),
                max: fact.range.max.max(range.max),
            };
            true
        } else {
            false
        }
    });

    let active_range = int_range_for_local(ctx, id, &mut std::collections::HashSet::new());
    let remains_nonnegative = active_range.is_some_and(IntRange::is_nonnegative)
        || matches!(op, UpdateOp::Increment) && was_nonnegative;
    if !remains_nonnegative {
        ctx.nonnegative_integer_locals.remove(&id);
    }
}

fn index_local_with_addend(expr: &Expr) -> Option<(u32, i64)> {
    match expr {
        Expr::LocalGet(id) => Some((*id, 0)),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(id), Expr::Integer(addend)) => {
                let addend = if matches!(op, BinaryOp::Sub) {
                    addend.checked_neg()?
                } else {
                    *addend
                };
                Some((*id, addend))
            }
            (Expr::Integer(addend), Expr::LocalGet(id)) if matches!(op, BinaryOp::Add) => {
                Some((*id, *addend))
            }
            _ => None,
        },
        _ => None,
    }
}

/// `i < K` / `i <= K` at the top of a `while` body: `i` is in `[0, K]` when it
/// is a non-negative integer in every iteration.
pub(crate) fn while_condition_range_fact(
    ctx: &FnCtx<'_>,
    condition: &Expr,
    scope_id: u32,
) -> Option<IntRangeFact> {
    let Expr::Compare {
        op, left, right, ..
    } = condition
    else {
        return None;
    };
    if !matches!(op, CompareOp::Lt | CompareOp::Le) {
        return None;
    }
    let (local_id, addend) = index_local_with_addend(left)?;
    let upper = exact_i64_expr(ctx, right)?
        .checked_sub(addend)?
        .checked_sub(if matches!(op, CompareOp::Lt) { 1 } else { 0 })?;
    // A call in the body can write a shared counter.
    if super::loop_carried::shared(ctx, local_id) {
        return None;
    }
    // The entry of the loop left only what every iteration keeps
    // (`loop_carried::enter`).
    let lower = if ctx.nonnegative_integer_locals.contains(&local_id) {
        0
    } else {
        int_range_for_local(ctx, local_id, &mut std::collections::HashSet::new())
            .filter(|range| range.is_nonnegative())?
            .min
    };
    (lower <= upper).then_some(IntRangeFact {
        local_id,
        scope_id,
        range: IntRange {
            min: lower,
            max: upper,
        },
    })
}

pub(crate) fn bounds_for_buffer_access_width(
    ctx: &FnCtx<'_>,
    buffer_local_id: u32,
    index: &Expr,
    bounds_width_units: u32,
) -> BoundsState {
    let bounds_width_units = bounds_width_units.max(1);
    // A planned-bare access of a loop region over a typed-array view: the
    // region's guard (or its last re-check) proved every index of this
    // access below the length it read, and nothing that can run JS has run
    // since (decision 69).

    if let Some(index_local_id) = native_index_source_local(ctx, index) {
        if let Some(bounds) = ctx
            .bounded_buffer_index_pairs
            .iter()
            .rev()
            .find(|fact| {
                fact.index_local_id == index_local_id
                    && fact.buffer_local_id == buffer_local_id
                    && fact.bounds_width_units >= bounds_width_units
            })
            .map(|fact| fact.bounds.clone())
        {
            return bounds;
        }
        if let Some(bounds) = ctx
            .guarded_buffer_index_pairs
            .iter()
            .rev()
            .find(|fact| {
                fact.index_local_id == index_local_id
                    && fact.buffer_local_id == buffer_local_id
                    && fact.bounds_width_units >= bounds_width_units
            })
            .map(|fact| BoundsState::Guarded {
                guard_id: fact.guard_id.clone(),
            })
        {
            return bounds;
        }
    }
    // A COMPOUND index (`(y + ky) * SIZE + (x + kx)`) is neither a single
    // index local with a bounded-pair fact nor a constant, so both routes above
    // decline and the read falls back to a per-element runtime call
    // (`js_uint8array_index_get_value`: 54 calls per pixel in
    // benchmarks/suite/bench_int_arithmetic.ts). The interval analysis can
    // still bound it: every leaf is a counter with an `int_range_facts` range
    // or a compile-time constant, and `int_range_expr` composes those with
    // checked arithmetic, returning `None` the moment a leaf is unknown or a
    // step overflows. When the whole interval sits inside a CONSTANT buffer
    // length, the access is in bounds for every iteration.
    //
    // Deliberately narrow: a non-constant length (a parameter, a grown array)
    // still declines, because then there is nothing to compare the interval
    // against.
    if let Some(view) = ctx.receiver_descriptors.buffer_view(buffer_local_id) {
        if let Some(length) = view
            .length_source
            .as_ref()
            .and_then(|source| length_source_constant(ctx, source))
        {
            if let Some(range) = int_range_expr(ctx, index) {
                let width = i64::from(bounds_width_units);
                if range.min >= 0
                    && range
                        .max
                        .checked_add(width)
                        .is_some_and(|end| end <= length)
                {
                    return BoundsState::Proven {
                        proof: BoundsProof::ExplicitGuard,
                    };
                }
            }
        }
    }
    if let Some(index_value) = constant_i64_expr(ctx, index) {
        let Some(view) = ctx.receiver_descriptors.buffer_view(buffer_local_id) else {
            return BoundsState::Unknown;
        };
        let length = view
            .length_source
            .as_ref()
            .and_then(|source| length_source_constant(ctx, source));
        if let Some(length) = length {
            let width = i64::from(bounds_width_units);
            if index_value >= 0
                && index_value
                    .checked_add(width)
                    .is_some_and(|end| end <= length)
            {
                return BoundsState::Proven {
                    proof: BoundsProof::ExplicitGuard,
                };
            }
            return BoundsState::Unknown;
        }
    }
    range_bounds_for_buffer_access(ctx, buffer_local_id, index, bounds_width_units)
}

fn range_bounds_for_buffer_access(
    ctx: &FnCtx<'_>,
    buffer_local_id: u32,
    index: &Expr,
    bounds_width_units: u32,
) -> BoundsState {
    let Some(view) = ctx.receiver_descriptors.buffer_view(buffer_local_id) else {
        return BoundsState::Unknown;
    };
    // Ctx-aware range facts first; fall back to the ctx-free syntactic window
    // (`collectors::static_index_window`) — it proves the masked/shift index
    // shapes (`x >>> 24`, `0x100 | (x & 0xff)`) for ANY operand, which the
    // local-fact ranges cannot see for untyped/param-seeded values. Together
    // with a constant-length view this turns the bcryptjs S-box reads into
    // bare in-bounds loads.
    let index_range = int_range_expr(ctx, index).or_else(|| {
        crate::collectors::static_index_window(index).map(|(lo, hi)| IntRange { min: lo, max: hi })
    });
    let Some(index_range) = index_range else {
        return BoundsState::Unknown;
    };
    let Some(length_range) = view
        .length_source
        .as_ref()
        .and_then(|source| length_source_range(ctx, source))
    else {
        return BoundsState::Unknown;
    };
    let width = i64::from(bounds_width_units.max(1));
    if index_range.min >= 0
        && index_range
            .max
            .checked_add(width)
            .is_some_and(|end| end <= length_range.min)
    {
        BoundsState::Proven {
            proof: BoundsProof::LoopGuard,
        }
    } else {
        BoundsState::Unknown
    }
}

pub(crate) fn guarded_buffer_indices_for_condition(
    ctx: &FnCtx<'_>,
    condition: &Expr,
    scope_id: u32,
) -> Vec<GuardedBufferIndex> {
    use perry_hir::{CompareOp, Expr, LogicalOp};
    match condition {
        Expr::Logical {
            op: LogicalOp::And,
            left,
            right,
            ..
        } => {
            let mut out = guarded_buffer_indices_for_condition(ctx, left, scope_id);
            out.extend(guarded_buffer_indices_for_condition(ctx, right, scope_id));
            out
        }
        Expr::Compare {
            op, left, right, ..
        } => match op {
            CompareOp::Le => guarded_buffer_indices_from_ordered_cmp(
                ctx,
                left,
                right,
                GuardComparison::LessEqual,
                scope_id,
            )
            .into_iter()
            .collect(),
            CompareOp::Lt => guarded_buffer_indices_from_ordered_cmp(
                ctx,
                left,
                right,
                GuardComparison::LessThan,
                scope_id,
            )
            .into_iter()
            .collect(),
            CompareOp::Ge => guarded_buffer_indices_from_ordered_cmp(
                ctx,
                right,
                left,
                GuardComparison::LessEqual,
                scope_id,
            )
            .into_iter()
            .collect(),
            CompareOp::Gt => guarded_buffer_indices_from_ordered_cmp(
                ctx,
                right,
                left,
                GuardComparison::LessThan,
                scope_id,
            )
            .into_iter()
            .collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

#[derive(Clone, Copy)]
enum GuardComparison {
    LessEqual,
    LessThan,
}

fn guarded_buffer_indices_from_ordered_cmp(
    ctx: &FnCtx<'_>,
    left: &Expr,
    right: &Expr,
    cmp: GuardComparison,
    scope_id: u32,
) -> Option<GuardedBufferIndex> {
    if let Some((index_local_id, addend)) = index_expr_plus_constant(ctx, left) {
        if let Some(buffer_local_id) = local_buffer_length_expr(right) {
            let width = match cmp {
                GuardComparison::LessEqual => addend,
                GuardComparison::LessThan => addend.checked_add(1)?,
            };
            return guarded_buffer_index(ctx, index_local_id, buffer_local_id, width, scope_id);
        }
    }
    let (buffer_local_id, subtrahend) = local_buffer_length_minus_constant(ctx, right)?;
    let (index_local_id, addend) = index_expr_plus_constant(ctx, left)?;
    let width = match cmp {
        GuardComparison::LessEqual => subtrahend.checked_add(addend)?,
        GuardComparison::LessThan => subtrahend.checked_add(addend)?.checked_add(1)?,
    };
    guarded_buffer_index(ctx, index_local_id, buffer_local_id, width, scope_id)
}

fn guarded_buffer_index(
    ctx: &FnCtx<'_>,
    index_local_id: u32,
    buffer_local_id: u32,
    width: i64,
    scope_id: u32,
) -> Option<GuardedBufferIndex> {
    if width < 1 || width > u32::MAX as i64 {
        return None;
    }
    // The guard read the length once; the guarded body may run JS before the
    // access, and JS can detach a receiver whose length is not fixed
    // (`buffer.transfer()` zeroes it), which would leave a bare access past
    // the end.
    if !ctx
        .receiver_descriptors
        .buffer_view(buffer_local_id)
        .is_some_and(|view| view.length_fixed)
    {
        return None;
    }
    if super::loop_carried::shared(ctx, index_local_id) || ctx.boxed_vars.contains(&buffer_local_id)
    {
        return None;
    }
    let nonnegative = ctx.nonnegative_integer_locals.contains(&index_local_id)
        || int_range_for_local(ctx, index_local_id, &mut std::collections::HashSet::new())
            .is_some_and(|range| range.min >= 0);
    if !nonnegative {
        return None;
    }
    Some(GuardedBufferIndex {
        index_local_id,
        buffer_local_id,
        scope_id,
        bounds_width_units: width as u32,
        guard_id: format!("explicit_guard_width_{}", width),
    })
}

fn index_expr_plus_constant(ctx: &FnCtx<'_>, expr: &Expr) -> Option<(u32, i64)> {
    match expr {
        Expr::LocalGet(id) => Some((resolve_native_i32_alias(ctx, *id), 0)),
        Expr::Binary {
            op, left, right, ..
        } if matches!(op, BinaryOp::Add | BinaryOp::Sub) => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(id), Expr::Integer(addend)) => {
                let addend = if matches!(op, BinaryOp::Sub) {
                    addend.checked_neg()?
                } else {
                    *addend
                };
                Some((resolve_native_i32_alias(ctx, *id), addend))
            }
            (Expr::Integer(addend), Expr::LocalGet(id)) if matches!(op, BinaryOp::Add) => {
                Some((resolve_native_i32_alias(ctx, *id), *addend))
            }
            _ => None,
        },
        _ => None,
    }
}

fn local_buffer_length_expr(expr: &Expr) -> Option<u32> {
    match expr {
        Expr::Uint8ArrayLength(inner) | Expr::BufferLength(inner) => match inner.as_ref() {
            Expr::LocalGet(id) => Some(*id),
            _ => None,
        },
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => match object.as_ref() {
            Expr::LocalGet(id) => Some(*id),
            _ => None,
        },
        _ => None,
    }
}

fn local_buffer_length_minus_constant(ctx: &FnCtx<'_>, expr: &Expr) -> Option<(u32, i64)> {
    match expr {
        Expr::Binary {
            op: BinaryOp::Sub,
            left,
            right,
            ..
        } => {
            let id = local_buffer_length_expr(left)?;
            let n = exact_i64_expr(ctx, right)?;
            Some((id, n))
        }
        _ => None,
    }
}

pub(crate) fn effective_alias_state_for_access(
    ctx: &FnCtx<'_>,
    view: &BufferViewSlot,
) -> AliasState {
    if !view.alias.allows_noalias() || view.scope_idx.is_none() {
        return view.alias.clone();
    }
    if view.native_owned.is_some() {
        return if native_owned_view_has_overlapping_alias(ctx, view) {
            AliasState::MayAlias
        } else {
            view.alias.clone()
        };
    }
    let noalias_candidate_count = ctx
        .receiver_descriptors
        .buffer_views()
        .map(|(_, view)| view)
        .filter(|slot| slot.scope_idx.is_some() && slot.alias.allows_noalias())
        .count();
    if noalias_candidate_count >= 2 {
        view.alias.clone()
    } else {
        AliasState::MayAlias
    }
}

fn native_owned_view_has_overlapping_alias(ctx: &FnCtx<'_>, view: &BufferViewSlot) -> bool {
    let Some(native) = view.native_owned.as_ref() else {
        return false;
    };
    let scope_idx = view.scope_idx;
    ctx.receiver_descriptors.buffer_views().any(|(_, other)| {
        if other.scope_idx == scope_idx {
            return false;
        }
        let Some(other_native) = other.native_owned.as_ref() else {
            return false;
        };
        other_native.owner_local_id == native.owner_local_id
            && native_owned_ranges_may_overlap(
                native.byte_offset,
                native.byte_length,
                other_native.byte_offset,
                other_native.byte_length,
            )
    })
}

fn native_owned_ranges_may_overlap(
    a_offset: Option<i64>,
    a_len: Option<i64>,
    b_offset: Option<i64>,
    b_len: Option<i64>,
) -> bool {
    let (Some(a_offset), Some(a_len), Some(b_offset), Some(b_len)) =
        (a_offset, a_len, b_offset, b_len)
    else {
        return true;
    };
    if a_len <= 0 || b_len <= 0 {
        return false;
    }
    let a_start = a_offset as i128;
    let a_end = a_start + a_len as i128;
    let b_start = b_offset as i128;
    let b_end = b_start + b_len as i128;
    a_start < b_end && b_start < a_end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(min: i64, max: i64) -> IntRange {
        IntRange { min, max }
    }

    #[test]
    fn a_range_past_2_53_proves_nothing() {
        let exact = 1i64 << 53;
        // `(i + 2^60) - 2^60`: the sum rounds, so it has no range.
        assert_eq!(checked_range_add(r(0, 200), r(1 << 60, 1 << 60)), None);
        assert_eq!(
            checked_range_add(r(0, 200), r(1 << 52, 1 << 52)),
            Some(r(1 << 52, (1 << 52) + 200))
        );
        assert_eq!(
            checked_range_add(r(0, 1), r(exact - 1, exact - 1)),
            Some(r(exact - 1, exact))
        );
        assert_eq!(checked_range_add(r(0, 2), r(exact - 1, exact - 1)), None);
        assert_eq!(checked_range_sub(r(-exact, 0), r(1, 1)), None);
        assert_eq!(
            checked_range_sub(r(1 - exact, 0), r(1, 1)),
            Some(r(-exact, -1))
        );
        // int32 x int32 leaves the exact integers; i64 overflow is no range.
        assert_eq!(checked_range_mul(r(0, 1 << 31), r(0, 1 << 31)), None);
        assert_eq!(
            checked_range_mul(r(-46341, 46341), r(0, 46341)),
            Some(r(-2147488281, 2147488281))
        );
        assert_eq!(checked_range_mul(r(i64::MAX, i64::MAX), r(2, 2)), None);
        assert_eq!(f64_to_i64_constant(9007199254740992.0), Some(exact));
        assert_eq!(f64_to_i64_constant(9007199254740994.0), None);
        // 2^63 is `i64::MAX as f64`, which `as i64` saturates.
        assert_eq!(f64_to_i64_constant(9223372036854775808.0), None);
        assert_eq!(f64_to_i64_constant(0.5), None);
        assert_eq!(f64_to_i64_constant(f64::NAN), None);
    }

    #[test]
    fn a_quotient_is_an_integer_range_for_one_divisible_dividend() {
        assert_eq!(checked_range_div(r(8, 8), r(4, 4)), Some(r(2, 2)));
        // `i / 4` over [0, 8] is 0.25 at 1: no integer range.
        assert_eq!(checked_range_div(r(0, 8), r(4, 4)), None);
        assert_eq!(checked_range_div(r(8, 8), r(3, 3)), None);
        assert_eq!(checked_range_div(r(8, 8), r(0, 0)), None);
        // `(i / 4) | 0` truncates toward zero.
        assert_eq!(truncated_quotient_range(r(0, 15), r(4, 4)), Some(r(0, 3)));
        assert_eq!(truncated_quotient_range(r(-7, 7), r(2, 2)), Some(r(-3, 3)));
        assert_eq!(truncated_quotient_range(r(0, 15), r(0, 4)), None);
        assert_eq!(truncated_quotient_range(r(0, 15), r(-4, -4)), None);
        // Past int32 the `| 0` wraps.
        assert_eq!(truncated_quotient_range(r(0, 1 << 40), r(2, 2)), None);
    }
}
