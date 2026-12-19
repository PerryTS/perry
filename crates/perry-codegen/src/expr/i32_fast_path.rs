//! i32-native expression fast path + flat-const 2D-table lowering
//! (extracted from `expr.rs`, issue #1098). Pure move — no logic changes.

use anyhow::{bail, Result};
use perry_hir::{BinaryOp, Expr, UnaryOp};

use super::{
    array_kind_fact, lower_expr, raw_f64_layout_fact, unbox_str_handle, unbox_to_i64,
    FlatConstInfo, FnCtx, PackedNumericLoopKind,
};
use crate::native_value::{
    materialize_js_value_bits, BoundsState, BufferAccessMode, ExpectedNativeRep, LoweredValue,
    MaterializationReason, NativeRep,
};
use crate::type_analysis::{
    expr_may_return_boxed_value_from_raw_f64_fallback, is_numeric_expr,
    string_value_is_runtime_guaranteed,
};
use crate::types::{DOUBLE, F32, I16, I32, I64, I8};

#[cfg(test)]
mod bits_tests;
mod native_narrow;
pub(crate) mod exact;
pub(crate) mod temps;

use native_narrow::{
    lower_expr_native_i16, lower_expr_native_i8, lower_expr_native_isize, lower_expr_native_u16,
    lower_expr_native_u8,
};

/// Returns true if `e` is proven to fit a signed i32 at this program point.
///
/// `toint32_fast` currently emits `fptosi f64 -> i64` followed by `trunc`, but
/// LLVM's optimized output may combine that pair into `fptosi f64 -> i32`.
/// Its caller therefore needs an i32-range proof, not merely finiteness or an
/// i64-range magnitude bound. In particular, `integer_locals` proves only that
/// every write is integer-valued: a mutable local can hold the out-of-i32
/// result of a prior `*=` or `+=`. Treating that coarse fact as a 32-bit bound
/// made the final `c &= 0x7fffffff` in #7232 convert a ~1.5e18 double with
/// poison and print `0` instead of applying ECMAScript ToInt32 wrapping.
pub(crate) fn is_known_i32_range(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    super::range_facts::int_range_expr(ctx, e)
        .is_some_and(|range| range.min >= i64::from(i32::MIN) && range.max <= i64::from(i32::MAX))
        || is_int32_bitwise_result(ctx, e)
}

/// `&`, `|`, `^`, `<<` and `>>` compute a BigInt only when BOTH operands are
/// BigInts (a mixed pair throws) and otherwise return a ToInt32 result, so
/// once either operand provably is not a BigInt the value is an int32 Number
/// whatever the other one holds (#10511). The operand itself may be unproven:
/// `(B & C) ^ ((B ^ -1) & D)` over destructured locals is an int32 because
/// `-1` is a Number.
///
/// Deliberately an i32 fact rather than an `int_range_expr` range: range
/// consumers such as the integer typed-array store may lower an in-range
/// expression natively, operands included, which an unproven operand must
/// not be. `>>>` yields a Uint32 and is left to the range walk.
fn is_int32_bitwise_result(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    let Expr::Binary {
        op, left, right, ..
    } = e
    else {
        return false;
    };
    matches!(
        op,
        BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::Shl | BinaryOp::Shr
    ) && (crate::type_analysis::is_provably_not_bigint(ctx, left)
        || crate::type_analysis::is_provably_not_bigint(ctx, right))
}

/// The flat-const table, row and column an `IndexGet { object, index }`
/// reads when [`try_lower_flat_const_index_get`] lowers it: an inline
/// `X[i][j]` or an aliased `krow[j]` (`krow = X[i]`) over a folded flat-const
/// 2D int array `X`, at keys that are not strings. `None` means that lowering
/// does not take the read.
///
/// This is the single admission for that lowering and for the Number proof
/// `type_analysis` gives the same read (the lowering always yields
/// `sitofp i32 -> double`, a raw Number), so the two cannot disagree.
pub(crate) fn flat_const_index_get_target(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> Option<(FlatConstInfo, Box<Expr>, Box<Expr>)> {
    let (info, row_expr, col_expr): (FlatConstInfo, Box<Expr>, Box<Expr>) = match object {
        // Inline: IndexGet(IndexGet(LocalGet(X), i), j)
        Expr::IndexGet {
            object: outer_obj,
            index: outer_idx,
            ..
        }
        | Expr::RegionOut {
            object: outer_obj,
            index: outer_idx,
            ..
        } => {
            let Expr::LocalGet(id) = outer_obj.as_ref() else {
                return None;
            };
            let info = ctx.flat_const_arrays.get(id).cloned()?;
            (info, outer_idx.clone(), Box::new(index.clone()))
        }
        // Aliased: IndexGet(LocalGet(krow), j) where krow was init'd
        // as `IndexGet(LocalGet(X), i)` for a flat-const X.
        Expr::LocalGet(alias_id) => {
            let (const_id, row_expr) = ctx.array_row_aliases.get(alias_id).cloned()?;
            let info = ctx.flat_const_arrays.get(&const_id).cloned()?;
            (info, row_expr, Box::new(index.clone()))
        }
        _ => return None,
    };

    // A string-keyed access (`m["1"]["0"]`) must NOT take the integer flat
    // path: `fptosi` on a NaN-boxed string collapses to index 0, so every
    // string-keyed read returned the matrix's element 0. Bail to the caller's
    // tag-aware dispatch, which resolves a canonical numeric-string index to
    // the real element (`m` itself materializes as a heap array; only the
    // separately-tracked `const row = m[i]` alias does not). Proven-numeric /
    // loop-counter indices keep the flat path.
    let row_is_string = matches!(row_expr.as_ref(), Expr::String(_))
        || crate::type_analysis::is_string_expr(ctx, &row_expr);
    let col_is_string = matches!(col_expr.as_ref(), Expr::String(_))
        || crate::type_analysis::is_string_expr(ctx, &col_expr);
    if row_is_string || col_is_string {
        return None;
    }
    Some((info, row_expr, col_expr))
}

/// (Issue #50) If `IndexGet { object, index }` is a flat-const access
/// (inline `X[i][j]` or aliased `krow[j]`), lower it directly against
/// the `[N x i32]` global and return the NaN-boxed-double form of the
/// element. Returns `Ok(None)` when the pattern doesn't apply.
pub(crate) fn try_lower_flat_const_index_get(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> Result<Option<String>> {
    let Some((info, row_expr, col_expr)) = flat_const_index_get_target(ctx, object, index) else {
        return Ok(None);
    };

    // Compute `row_i32` and `col_i32` as i32 SSA values. Use the existing
    // integer lowering when possible (both operands are likely small
    // loop-derived values); otherwise fall back to the double path and
    // fptosi.
    let i32_slots = ctx.i32_counter_slots.clone();
    let flat_ca = ctx.flat_const_arrays.clone();
    let ara = ctx.array_row_aliases.clone();
    let int_locals = ctx.integer_locals.clone();
    let row_i32 = if can_lower_expr_as_i32(
        &row_expr,
        &i32_slots,
        &flat_ca,
        &ara,
        &int_locals,
        &ctx.const_number_locals,
        ctx.clamp3_functions,
        ctx.clamp_u8_functions,
        ctx.integer_returning_functions,
        ctx.i32_identity_functions,
    ) {
        lower_expr_as_i32(ctx, &row_expr)?
    } else {
        let d = lower_expr(ctx, &row_expr)?;
        ctx.block().fptosi(DOUBLE, &d, I32)
    };
    let col_i32 = if can_lower_expr_as_i32(
        &col_expr,
        &i32_slots,
        &flat_ca,
        &ara,
        &int_locals,
        &ctx.const_number_locals,
        ctx.clamp3_functions,
        ctx.clamp_u8_functions,
        ctx.integer_returning_functions,
        ctx.i32_identity_functions,
    ) {
        lower_expr_as_i32(ctx, &col_expr)?
    } else {
        let d = lower_expr(ctx, &col_expr)?;
        ctx.block().fptosi(DOUBLE, &d, I32)
    };

    // flat_idx = row * cols + col  (i32)
    let blk = ctx.block();
    let cols_str = info.cols.to_string();
    let row_scaled = blk.mul(I32, &row_i32, &cols_str);
    let flat_idx = blk.add(I32, &row_scaled, &col_i32);

    // GEP into the `[N x i32]` global: ptr = &global[0][flat_idx]
    let reg = blk.fresh_reg();
    let n = info.rows * info.cols;
    let ty = format!("[{} x i32]", n);
    blk.emit_raw(format!(
        "{} = getelementptr inbounds {}, ptr @{}, i32 0, i32 {}",
        reg, ty, info.global_name, flat_idx
    ));
    let v_i32 = blk.load(I32, &reg);
    Ok(Some(blk.sitofp(I32, &v_i32, DOUBLE)))
}

/// (Issue #50) Detect module-level `const X = [[int, ...], ...]` that
/// qualifies as a flat-const 2D int array: rectangular shape, all
/// elements are `Expr::Integer(n)` with n in i32, at least 1 row.
/// Returns (rows, cols, flat_values).
pub(crate) fn try_flat_const_2d_int(e: &Expr) -> Option<(usize, usize, Vec<i32>)> {
    let rows = match e {
        Expr::Array(r, _) => r,
        _ => return None,
    };
    if rows.is_empty() {
        return None;
    }
    let mut cols: Option<usize> = None;
    let mut vals = Vec::new();
    for row in rows {
        let row_elems = match row {
            Expr::Array(re, _) => re,
            _ => return None,
        };
        match cols {
            None => cols = Some(row_elems.len()),
            Some(c) if c != row_elems.len() => return None,
            _ => {}
        }
        for el in row_elems {
            match el {
                Expr::Integer(n) => {
                    let v = i32::try_from(*n).ok()?;
                    vals.push(v);
                }
                _ => return None,
            }
        }
    }
    Some((rows.len(), cols?, vals))
}

/// (Issue #49) Return `true` if `e` can be lowered as an i32-native
/// expression: every leaf is sourced from an i32 slot, a typed-array byte
/// load, or an integer literal, and the combining operators are
/// `Add/Sub/Mul`. Used by the `LocalSet` fast path to decide whether the
/// rhs can bypass the fp round-trip.
///
/// The fallback `lower_expr_as_i32` path is fptosi(lower_expr()), which
/// handles Uint8ArrayGet / BufferIndexGet (their existing lowering already
/// produces an i32 → sitofp → double chain that LLVM's instcombine
/// collapses). We only commit to the fast path when every leaf is
/// recognizably int-sourced so the overall rhs lowers to a short chain of
/// `add/sub/mul i32` instructions.
/// An integer literal is usable as an i32 leaf of an i32-native chain when its
/// value fits in 32 bits under EITHER a signed or an unsigned interpretation.
/// The i32 lowering truncates to the low 32 bits (`*n as i32`), and every
/// combining operator in an i32 chain — add/sub/mul, bitwise, shift, and
/// `Math.imul` — preserves low-32-bit two's-complement semantics, so a `>i32::MAX`
/// bit-mask/hash multiplier such as `0x9e3779b1` (2654435761) lowers to the
/// correct `mul i32` operand instead of falling off the fast path. Values that
/// exceed 32 bits (e.g. `2**32+3`) stay off the fast path so the runtime helper
/// applies JS `ToUint32`/`ToInt32` first.
fn integer_is_i32_bit_representable(n: i64) -> bool {
    i32::try_from(n).is_ok() || u32::try_from(n).is_ok()
}

/// A `Math.imul` operand is i32-lowerable in the current region when it is any
/// ordinary i32-native expression OR a 32-bit-representable integer literal.
/// The literal relaxation is confined to `Math.imul` — whose result is defined
/// as `ToInt32(ToUint32 * ToUint32 mod 2^32)` — because only there is the low-32
/// truncation of a `>i32::MAX` literal exact (unlike a plain `*`, whose product
/// is evaluated in f64 and loses precision above 2^53).
pub(crate) fn imul_operand_i32_lowerable_in_current_region(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    matches!(e, Expr::Integer(n) if integer_is_i32_bit_representable(*n))
        || can_lower_expr_as_i32_in_current_region(ctx, e)
}

/// Lower a `Math.imul` operand to an i32 SSA value. A 32-bit-representable
/// integer literal is truncated directly (`*n as i32` == its ToInt32, since a
/// JS numeric literal that fits in 32 bits is exact in f64) so the multiply
/// stays a clean `mul i32` with a constant operand instead of a fold-only
/// `fptosi`; every other operand routes through the normal i32-native lowering.
pub(crate) fn lower_imul_operand_i32(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    if let Expr::Integer(n) = e {
        if integer_is_i32_bit_representable(*n) {
            return Ok((*n as i32).to_string());
        }
    }
    Ok(lower_expr_native_i32(ctx, e)?.value)
}

/// Every integer with `|v| <= 2^53` is exactly representable as an IEEE-754
/// double; past that the ulp exceeds 1 and a JS `*`/`+` result is a *rounded*
/// integer. This is the constant that makes an i32-native chain agree with JS —
/// see [`i32_chain_magnitude_bits`].
const F64_EXACT_INTEGER_BITS: u32 = 53;

/// Magnitude bound of a leaf that is only known to be i32/u32-shaped.
const I32_CHAIN_LEAF_BITS: u32 = 32;

/// `|n| < 2^bits`.
fn integer_magnitude_bits(n: i64) -> u32 {
    64 - n.unsigned_abs().leading_zeros()
}

/// Cap an intermediate at the double's exact-integer range. `None` once the
/// value could reach 2^53, which is where JS rounds and exact integer
/// arithmetic does not.
fn f64_exact_bits(bits: u32) -> Option<u32> {
    (bits <= F64_EXACT_INTEGER_BITS).then_some(bits)
}

/// The combining operators an i32-native chain admits.
fn is_i32_chain_op(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::UShr
    )
}

/// Magnitude bound of `left <op> right` from the operands' bounds.
///
/// `Add`/`Sub` grow the bound by one bit and `Mul` sums them, capped at 2^53
/// because this bound gates exact integer arithmetic rather than ToInt32
/// materialization.
///
/// The ToInt32/ToUint32-wrapped operators reset the bound to 32. Two of them
/// carry a tighter one, which is what keeps masked/shifted hash mixing on the
/// fast path once the cap exists: `x & m` with a non-negative literal mask
/// lands in `[0, m]`, and `x >> k` / `x >>> k` by a literal `k` in `1..32` drop
/// `k` bits off a 32-bit value. (Shift counts outside that range take the
/// untightened 32 — JS masks the count to 5 bits, which this does not model.)
fn combine_i32_chain_bits(op: BinaryOp, left: &Expr, right: &Expr, l: u32, r: u32) -> Option<u32> {
    match op {
        BinaryOp::Add | BinaryOp::Sub => f64_exact_bits(l.max(r) + 1),
        BinaryOp::Mul => f64_exact_bits(l + r),
        BinaryOp::BitAnd => {
            let mask_bits = |e: &Expr| match e {
                Expr::Integer(m) if *m >= 0 => Some(integer_magnitude_bits(*m)),
                _ => None,
            };
            Some(
                mask_bits(left)
                    .into_iter()
                    .chain(mask_bits(right))
                    .min()
                    .unwrap_or(I32_CHAIN_LEAF_BITS),
            )
        }
        BinaryOp::Shr | BinaryOp::UShr => Some(match right {
            Expr::Integer(k) if (1..32).contains(k) => I32_CHAIN_LEAF_BITS - *k as u32,
            _ => I32_CHAIN_LEAF_BITS,
        }),
        BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::Shl => Some(I32_CHAIN_LEAF_BITS),
        _ => None,
    }
}

/// Magnitude bound of a `const` local bound to a numeric literal — an exact
/// integer, or `None` to leave the caller on the untightened 32-bit default.
/// Never *widens* past 32: the i32 chain reads the local's i32 slot, so the
/// value it computes with is ToInt32-shaped whatever the literal was.
fn const_number_magnitude_bits(v: f64) -> Option<u32> {
    if !v.is_finite() || v.trunc() != v {
        return None;
    }
    let as_i64 = v as i64;
    (as_i64 as f64 == v).then(|| integer_magnitude_bits(as_i64).min(I32_CHAIN_LEAF_BITS))
}

/// Borrowed view of the fact tables the i32-chain rules consult, so the
/// recursion carries one argument instead of nine.
#[derive(Clone, Copy)]
struct I32ChainEnv<'a> {
    i32_slots: &'a std::collections::HashMap<u32, String>,
    flat_const_arrays: &'a std::collections::HashMap<u32, FlatConstInfo>,
    array_row_aliases: &'a std::collections::HashMap<u32, (u32, Box<Expr>)>,
    integer_locals: &'a std::collections::HashSet<u32>,
    const_number_locals: &'a std::collections::HashMap<u32, f64>,
    clamp3_fns: &'a std::collections::HashSet<u32>,
    clamp_u8_fns: &'a std::collections::HashSet<u32>,
    integer_returning_fns: &'a std::collections::HashSet<u32>,
    i32_identity_fns: &'a std::collections::HashSet<u32>,
    /// R-CONST-LEAF: the bindings the facts prove one integer Number
    /// ([`FactConstLeaf`]); `None` where no function context is at hand.
    fact_consts: Option<&'a dyn FactConstLeaf>,
}

/// R-CONST-LEAF: the integer a read of binding `id` folds to
/// ([`super::literals_vars::facts_const_number::leaf`]).
trait FactConstLeaf {
    fn fact_const_leaf(&self, id: u32) -> Option<i64>;
}

impl FactConstLeaf for FnCtx<'_> {
    fn fact_const_leaf(&self, id: u32) -> Option<i64> {
        super::literals_vars::facts_const_number::leaf(self, id)
    }
}

/// R-CONST-LEAF: the int32 a read of `id` folds to, if the facts prove the
/// binding holds that one integer Number at every read.
fn fact_const_i32_leaf(env: I32ChainEnv<'_>, id: u32) -> Option<i64> {
    env.fact_consts?
        .fact_const_leaf(id)
        .filter(|v| i32::try_from(*v).is_ok())
}

/// (Issue #49) `Some(bits)` when `e` can be lowered as an i32-native
/// expression — every leaf sourced from an i32 slot, a typed-array byte load,
/// or an integer literal, combined by `Add/Sub/Mul` and the bitwise ops — where
/// `bits` additionally proves the node's exact integer value satisfies
/// `|v| < 2^bits`. `None` means "do not take the fast path".
///
/// ## The invariant (#7232)
///
/// An i32-native chain computes the **exact** two's-complement low 32 bits of
/// the integer result. JS evaluates the same chain in doubles, rounding at
/// *every* operator. The two agree only while each intermediate is exactly
/// representable as a double, i.e. `|v| <= 2^53`: below that ceiling the JS
/// double *is* the exact integer and `low32(exact) == ToInt32(double)`, above
/// it the double has already discarded low bits the exact chain still carries.
///
/// `(x * 1103515245 + 12345) & 0x7fffffff` — an LCG step — is the shape that
/// exposed this: the product is ~2^61, so Node's mask reads a rounded product
/// (654583808) while an exact `mul i32` reads the true low bits (654583775).
/// Capping the bound at 53 pushes such a chain onto the f64 path, whose
/// `fmul`/`fadd` round exactly where the spec says to.
///
/// The old rule only required every *literal* to fit in i32, which is neither
/// necessary (`Math.imul` is exempt) nor sufficient: `1103515245` fits, and its
/// product with an i32-range local does not.
fn i32_chain_magnitude_bits(e: &Expr, env: I32ChainEnv<'_>) -> Option<u32> {
    match e {
        // Strict i32 range for a general leaf: a `>i32::MAX` literal must NOT
        // enter an arbitrary i32 chain, because the i32 lowering truncates it
        // to the low 32 bits while JS `*` sees the full value. Only
        // `Math.imul` (below) and the runtime helper interpret an operand under
        // exact-low-32 semantics.
        Expr::Integer(n) => i32::try_from(*n).ok().map(|_| integer_magnitude_bits(*n)),
        Expr::LocalGet(id) => {
            // R-CONST-LEAF: a read the facts fold to one int32 Number
            // (`dctCos1 = 4017`, a captured `var` written once) is that
            // literal: the same leaf as `Expr::Integer` above, under the same
            // 2^53 rule. The facts never give `-0`, NaN or a fraction.
            if let Some(v) = fact_const_i32_leaf(env, *id) {
                return Some(integer_magnitude_bits(v));
            }
            if !(env.i32_slots.contains_key(id) || env.integer_locals.contains(id)) {
                return None;
            }
            // A `const` bound to a numeric literal has an exactly-known
            // magnitude, and that is what keeps the dominant strided-index
            // shape on the exact path once the 2^53 cap exists: in
            // `buf[y * WIDTH + x]` the product is measured against WIDTH's
            // actual width, not the 32-bit default a plain local gets.
            Some(
                env.const_number_locals
                    .get(id)
                    .copied()
                    .and_then(const_number_magnitude_bits)
                    .unwrap_or(I32_CHAIN_LEAF_BITS),
            )
        }
        // A byte read without a bounds proof is no leaf of its own: out of
        // range it is `undefined`, which `+ - *` turn into NaN while its i32
        // lowering reads 0. Only a ToInt32 consumer makes the two agree
        // ([`byte_read_operand_bits`]); a bounds-proven read is a region leaf.
        Expr::MathImul(a, b) => {
            // `Math.imul(x, y) == ToInt32(ToUint32(x) * ToUint32(y) mod 2^32)`
            // — defined as an exact low-32 multiply, so it is NOT subject to
            // the 2^53 rule and an integer literal operand is exact under
            // low-32 truncation even past `i32::MAX` (the `0x9e3779b1` mixer
            // constant). Its *result* is an i32.
            let operand_ok = |e: &Expr| {
                matches!(e, Expr::Integer(n) if integer_is_i32_bit_representable(*n))
                    || is_byte_read(e)
                    || i32_chain_magnitude_bits(e, env).is_some()
            };
            (operand_ok(a) && operand_ok(b)).then_some(I32_CHAIN_LEAF_BITS)
        }
        Expr::Binary {
            op: BinaryOp::BitOr,
            left,
            right, ..
        } if matches!(right.as_ref(), Expr::Integer(0)) => Some(
            // `E | 0` is ToInt32(ToNumeric(E)) or a TypeError (a BigInt `E`
            // against the Number `0`): an exact int32 whatever `E` is. A
            // chain `E` keeps its tighter bound and lowers natively; any
            // other `E` is a leaf lowered as the whole `E | 0`
            // ([`lower_toint32_leaf`]).
            i32_chain_magnitude_bits(left, env)
                .or_else(|| byte_read_operand_bits(BinaryOp::BitOr, left))
                .map_or(I32_CHAIN_LEAF_BITS, |l| l.min(I32_CHAIN_LEAF_BITS)),
        ),
        Expr::Binary { op, left, right, .. } if is_i32_chain_op(*op) => {
            let l = i32_chain_magnitude_bits(left, env)
                .or_else(|| byte_read_operand_bits(*op, left))
                .or_else(|| neg_operand_bits(*op, left, env))?;
            let r = i32_chain_magnitude_bits(right, env)
                .or_else(|| byte_read_operand_bits(*op, right))
                .or_else(|| neg_operand_bits(*op, right, env))?;
            combine_i32_chain_bits(*op, left, right, l, r)
        }
        // R-I32-NEG-CLZ: `Math.clz32(x)` is an integer in [0, 32] whatever
        // `x` is (ToUint32, then the leading-zero count), never `-0`: a
        // 6-bit leaf. [`lower_math_clz32_i32`] lowers any operand.
        Expr::MathClz32(_) => Some(6),
        // #10512: over a Number, `~x` IS `x ^ -1` — ToInt32 the operand, flip
        // every bit — so it admits exactly what `x ^ -1` admits and resets
        // the bound to 32 the same way. Without this arm one `~` dropped its
        // whole enclosing chain onto the f64 path.
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        } => (is_byte_read(operand) || i32_chain_magnitude_bits(operand, env).is_some())
            .then_some(I32_CHAIN_LEAF_BITS),
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            let Expr::FuncRef(fid) = callee.as_ref() else {
                return None;
            };
            if !((env.clamp3_fns.contains(fid) && args.len() == 3)
                || (env.clamp_u8_fns.contains(fid) && args.len() == 1)
                || env.integer_returning_fns.contains(fid))
            {
                return None;
            }
            if env.integer_returning_fns.contains(fid)
                && !env.clamp3_fns.contains(fid)
                && !env.clamp_u8_fns.contains(fid)
                && !env.i32_identity_fns.contains(fid)
            {
                return None;
            }
            args.iter()
                .all(|a| i32_chain_magnitude_bits(a, env).is_some())
                .then_some(I32_CHAIN_LEAF_BITS)
        }
        // N1: conditionals and `Math.min`/`max`/`abs` of chains (`temps`).
        Expr::Conditional { .. } | Expr::MathMin(_) | Expr::MathMax(_) | Expr::MathAbs(_) => {
            temps::selection_bits(e, env, i32_chain_magnitude_bits)
        }
        // Issue #50 bridge: element of a flat-const 2D int table.
        Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. } => match object.as_ref() {
            Expr::IndexGet { object: inner, .. } | Expr::RegionOut { object: inner, .. } => {
                matches!(inner.as_ref(), Expr::LocalGet(id) if env.flat_const_arrays.contains_key(id))
            }
            Expr::LocalGet(id) => env
                .array_row_aliases
                .get(id)
                .is_some_and(|(cid, _)| env.flat_const_arrays.contains_key(cid)),
            _ => false,
        }
        .then_some(I32_CHAIN_LEAF_BITS),
        _ => None,
    }
}

/// A `Uint8Array` / `Buffer` element read (`Uint8ArrayGet`, `BufferIndexGet`).
fn is_byte_read(e: &Expr) -> bool {
    matches!(e, Expr::Uint8ArrayGet { .. } | Expr::BufferIndexGet { .. })
}

/// R-I32-NEG-CLZ: the `x` of a `-x` read by the ToInt32 operator `op`
/// (`& | ^ << >> >>>`).
///
/// For every Number `v`, ToInt32(-v) = -ToInt32(v) mod 2^32 (NaN and the
/// infinities give 0 on both sides), so under such a consumer `-x` is
/// `sub i32 0, x` over `x`'s own i32. Only there: a materialized `-x` keeps
/// `-0` (x = 0) and 2^31 (x = -2^31), which an i32 cannot hold, so a bare
/// `-x`, or one under `+ - *`, is no chain node.
fn neg_under_toint32(op: BinaryOp, e: &Expr) -> Option<&Expr> {
    match e {
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
        } if is_toint32_operand_op(op) => Some(operand),
        _ => None,
    }
}

/// [`neg_under_toint32`] admission for the ctx-free chain: the negated
/// operand is itself an operand `op` admits.
fn neg_operand_bits(op: BinaryOp, e: &Expr, env: I32ChainEnv<'_>) -> Option<u32> {
    let x = neg_under_toint32(op, e)?;
    i32_chain_magnitude_bits(x, env)
        .or_else(|| byte_read_operand_bits(op, x))
        .or_else(|| neg_operand_bits(op, x, env))
}

/// Is `op` one of `& | ^ << >> >>>`, whose operands each take ToInt32 (a
/// shift count ToUint32)?
fn is_toint32_operand_op(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::UShr
    )
}

/// A byte read as the direct operand of a ToInt32 operator: 8 bits wide.
/// Its i32 lowering (`lower_uint8array_get_i32`) is ToInt32 of the element
/// read, 0 for an out-of-range index, which is exactly ToInt32(`undefined`):
/// `(h[i] ^ k) | 0` is right for every `i`. Under `+ - *` it is not:
/// `h[i] + 1` is NaN out of range, so there the read needs a bounds proof
/// ([`byte_read_is_bounds_proven`]).
fn byte_read_operand_bits(op: BinaryOp, e: &Expr) -> Option<u32> {
    (is_toint32_operand_op(op) && is_byte_read(e)).then_some(8)
}

/// A byte read whose index is proven in bounds of its view (a loop
/// `i < buf.length`, a guarded window): it reads an integer in `[0, 255]`.
fn byte_read_is_bounds_proven(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    let (Expr::Uint8ArrayGet {
        array: object,
        index,
        ..
    }
    | Expr::BufferIndexGet {
        buffer: object,
        index,
        ..
    }) = e
    else {
        return false;
    };
    let Expr::LocalGet(id) = object.as_ref() else {
        return false;
    };
    // The loop rule: `for (let i = 0; i < buf.length; i++)` whose body keeps
    // `i` and `buf.length` (the hoisted-length classification) makes
    // `buf[i]` in bounds in the body, a view or not.
    if matches!(index.as_ref(), Expr::LocalGet(i) if ctx.receiver_descriptors.has_bounded_index(*id, *i))
    {
        return true;
    }
    !ctx.disable_buffer_fast_path
        && ctx.receiver_descriptors.buffer_view(id).is_some()
        && super::bounds_for_buffer_access_width(ctx, *id, index, 1).allows_inbounds()
}

/// (Issue #49) Return `true` if `e` can be lowered as an i32-native
/// expression. Used by the `LocalSet` fast path to decide whether the rhs can
/// bypass the fp round-trip.
///
/// The fallback `lower_expr_as_i32` path is `toint32(lower_expr())`, which is
/// always correct — it evaluates the chain in doubles exactly as the spec
/// requires — so returning `false` is always the safe direction. We only commit
/// to the fast path when every leaf is recognizably int-sourced AND the whole
/// chain is provably f64-exact ([`i32_chain_magnitude_bits`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn can_lower_expr_as_i32(
    e: &Expr,
    i32_slots: &std::collections::HashMap<u32, String>,
    flat_const_arrays: &std::collections::HashMap<u32, FlatConstInfo>,
    array_row_aliases: &std::collections::HashMap<u32, (u32, Box<Expr>)>,
    integer_locals: &std::collections::HashSet<u32>,
    const_number_locals: &std::collections::HashMap<u32, f64>,
    clamp3_fns: &std::collections::HashSet<u32>,
    clamp_u8_fns: &std::collections::HashSet<u32>,
    integer_returning_fns: &std::collections::HashSet<u32>,
    i32_identity_fns: &std::collections::HashSet<u32>,
) -> bool {
    i32_chain_magnitude_bits(
        e,
        I32ChainEnv {
            i32_slots,
            flat_const_arrays,
            array_row_aliases,
            integer_locals,
            const_number_locals,
            clamp3_fns,
            clamp_u8_fns,
            integer_returning_fns,
            i32_identity_fns,
            fact_consts: None,
        },
    )
    .is_some()
}

/// `object[index]` on a width-tracked typed-array local whose element kind is
/// integral and value-representable in a signed i32 (I8/U8/U8Clamped/I16/U16/
/// I32 — NOT U32, whose upper half doesn't round-trip through an i32 slot, and
/// not the float kinds), with the index bounds proven against the tracked view
/// length. In-bounds loads of these kinds are integers by construction, so the
/// access is an i32-native leaf — this is what keeps bcrypt-style S-box chains
/// (`(s + S[x & 1023]) | 0`) in `add i32` instead of a per-element
/// f64 round-trip through the branchless ToInt32 tower. Out-of-bounds reads
/// (which produce `undefined`) are excluded by the same bounds proof the
/// unchecked native load itself requires.
fn ta_int_elem_load_is_i32_provable(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    use crate::native_value::{BufferElem, BufferIndexUnit};
    if ctx.disable_buffer_fast_path {
        return false;
    }
    let Expr::LocalGet(id) = object else {
        return false;
    };
    let Some(view) = ctx.receiver_descriptors.buffer_view(id) else {
        return false;
    };
    if !view.pointer_state.is_stable()
        || view.index_unit != BufferIndexUnit::Element
        || !view.alias.allows_noalias()
        || view.scope_idx.is_none()
    {
        return false;
    }
    if !matches!(
        view.elem,
        BufferElem::I8
            | BufferElem::U8
            | BufferElem::U8Clamped
            | BufferElem::I16
            | BufferElem::U16
            | BufferElem::I32
    ) {
        return false;
    }
    if ctx.closure_captures.contains_key(id)
        || matches!(
            ctx.buffer_hazard_reasons.get(id),
            Some(MaterializationReason::ClosureCapture)
        )
    {
        return false;
    }
    super::bounds_for_buffer_access_width(ctx, *id, index, 1).allows_inbounds()
}

/// Access uses the common cell header and current owner storage. Any derived
/// data address is consumed without collection, or retained with its owner.
fn declared_typed_array_class_i32(ctx: &FnCtx<'_>, id: &u32) -> Option<String> {
    if ctx.reassigned_locals.contains(id) {
        return None;
    }
    match ctx.local_type_hint(id)? {
        perry_hir::types::Type::Named(name) => Some(name.clone()),
        _ => None,
    }
}

fn checked_typed_array_i32_kind(
    ctx: &FnCtx<'_>,
    object: &Expr,
) -> Option<(u8, crate::types::LlvmType, bool, u32)> {
    if ctx.disable_buffer_fast_path {
        return None;
    }
    // Must be a plain local/param read so the receiver value is re-fetched at
    // every access — reassignment / closure capture stay correct because the
    // emission caches nothing across accesses.
    let Expr::LocalGet(id) = object else {
        return None;
    };
    // A tracked buffer view (proven-bounds unchecked path, or a Buffer param)
    // owns this receiver; don't shadow it.
    if ctx.receiver_descriptors.contains_buffer_view(id) {
        return None;
    }
    // Class proof: function-local first, then — for a MODULE-GLOBAL typed array
    // (allocated once at module scope, read inside functions) — the
    // module-global runtime-type proof. Sound because the load below is
    // guard-protected (a wrong class misses the runtime KIND cache and defers
    // to `js_typed_array_read_int32`); a reassigned binding is still excluded.
    // Mirrors the f64 sibling (`ta_param_f64_read.rs`).
    let class = crate::type_analysis::receiver_class_name(ctx, object)
        .or_else(|| {
            if ctx.reassigned_locals.contains(id) {
                return None;
            }
            match ctx.module_global_proven_types.get(id) {
                Some(perry_hir::types::Type::Named(name)) => Some(name.clone()),
                _ => None,
            }
        })
        .or_else(|| declared_typed_array_class_i32(ctx, id))?;
    i32_kind_from_class(&class)
}

/// `(kind_tag, elem_llvm_ty, signed, elem_size_bytes)` for an integer-kind
/// typed-array class, or `None` for a non-i32-representable / non-typed-array
/// class. Shared by the local-proof and module-global-proof arms.
fn i32_kind_from_class(name: &str) -> Option<(u8, crate::types::LlvmType, bool, u32)> {
    match name {
        "Int8Array" => Some((0, I8, true, 1)),
        "Uint8Array" => Some((1, I8, false, 1)),
        "Uint8ClampedArray" => Some((8, I8, false, 1)),
        "Int16Array" => Some((2, I16, true, 2)),
        "Uint16Array" => Some((3, I16, false, 2)),
        "Int32Array" => Some((4, I32, false, 4)),
        _ => None,
    }
}

/// Access uses the common cell header and current owner storage. Any derived
/// data address is consumed without collection, or retained with its owner.
fn lower_checked_typed_array_i32_load(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    kind: u8,
    elem_ty: crate::types::LlvmType,
    signed: bool,
    elem_size: u32,
) -> Result<String> {
    let obj_box = lower_expr(ctx, object)?;
    let idx_i32 = lower_expr_as_i32(ctx, index)?;
    // Admission can branch to the runtime before producing an Access. Keep
    // the receiver's raw handle in the dominating block for that fallback.
    let obj_bits = ctx.block().bitcast_double_to_i64(&obj_box);
    let raw = ctx
        .block()
        .and(I64, &obj_bits, crate::nanbox::POINTER_MASK_I64);

    let chk_idx = ctx.new_block("cta.get.chk");
    let load_idx = ctx.new_block("cta.get.load");
    let oob_idx = ctx.new_block("cta.get.oob");
    let slow_idx = ctx.new_cold_block("cta.get.slow");
    let merge_idx = ctx.new_block("cta.get.merge");
    let chk_label = ctx.block_label(chk_idx);
    let load_label = ctx.block_label(load_idx);
    let oob_label = ctx.block_label(oob_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);

    let access = super::byte_cell::resolve_read(
        ctx,
        object,
        &obj_box,
        &[super::byte_cell::brand_for_kind(kind)],
        &slow_label,
    );
    ctx.block().br(&chk_label);

    // ---- chk: bounds check against header length (u32 at offset 0) ----
    ctx.current_block = chk_idx;
    {
        let blk = ctx.block();
        let len = &access.len;
        // `ult` also rejects a negative i32 index (wraps to a huge unsigned) —
        // matching JS: `S[-1]` is undefined -> ToInt32 -> 0 (via the oob arm).
        let in_bounds = blk.icmp_ult(I32, &idx_i32, len);
        blk.cond_br(&in_bounds, &load_label, &oob_label);
    }

    // ---- load: bare per-kind element load (data base = raw + 16) ----
    ctx.current_block = load_idx;
    let (load_val, load_end) = {
        let blk = ctx.block();
        let data_base = &access.data;
        let idx_i64 = blk.zext(I32, &idx_i32, I64);
        let shift = elem_size.trailing_zeros().to_string();
        let off = blk.shl(I64, &idx_i64, &shift);
        let addr = blk.add(I64, &data_base, &off);
        let ptr = blk.inttoptr(I64, &addr);
        let raw_elem = blk.load(elem_ty, &ptr);
        let val = if elem_size == 4 {
            raw_elem // i32 element: already the target width
        } else if signed {
            blk.sext(elem_ty, &raw_elem, I32)
        } else {
            blk.zext(elem_ty, &raw_elem, I32)
        };
        let end = blk.label.clone();
        blk.br(&merge_label);
        (val, end)
    };

    // ---- oob: in-kind out-of-bounds -> 0 (== ToInt32(undefined)) ----
    ctx.current_block = oob_idx;
    let oob_end = {
        let blk = ctx.block();
        let end = blk.label.clone();
        blk.br(&merge_label);
        end
    };

    // ---- slow: view / detached / wrong-kind -> full runtime read+ToInt32 ----
    ctx.current_block = slow_idx;
    let slow_val = ctx.block().call(
        I32,
        "js_typed_array_read_int32",
        &[(I64, &raw), (I32, &idx_i32)],
    );
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    // ---- merge ----
    ctx.current_block = merge_idx;
    Ok(ctx.block().phi(
        I32,
        &[
            (load_val.as_str(), load_end.as_str()),
            ("0", oob_end.as_str()),
            (slow_val.as_str(), slow_end.as_str()),
        ],
    ))
}

fn packed_i32_loop_index_get_fact(ctx: &FnCtx<'_>, e: &Expr) -> Option<super::PackedF64LoopFact> {
    let (Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }) = e else {
        return None;
    };
    let (Expr::LocalGet(arr_id), Expr::LocalGet(idx_id)) = (object.as_ref(), index.as_ref()) else {
        return None;
    };
    ctx.receiver_descriptors
        .packed_f64_loop_facts()
        .find(|fact| {
            fact.array_local_id == *arr_id
                && fact.index_local_id == *idx_id
                && fact.array_kind == PackedNumericLoopKind::I32
        })
        .cloned()
}

fn packed_u32_loop_index_get_fact(ctx: &FnCtx<'_>, e: &Expr) -> Option<super::PackedF64LoopFact> {
    let (Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }) = e else {
        return None;
    };
    let (Expr::LocalGet(arr_id), Expr::LocalGet(idx_id)) = (object.as_ref(), index.as_ref()) else {
        return None;
    };
    ctx.receiver_descriptors
        .packed_f64_loop_facts()
        .find(|fact| {
            fact.array_local_id == *arr_id
                && fact.index_local_id == *idx_id
                && fact.array_kind == PackedNumericLoopKind::U32
        })
        .cloned()
}

/// The fact tables [`i32_chain_magnitude_bits`] consults, taken from `ctx`.
fn ctx_i32_chain_env<'a>(ctx: &'a FnCtx<'_>) -> I32ChainEnv<'a> {
    I32ChainEnv {
        i32_slots: &ctx.i32_counter_slots,
        flat_const_arrays: ctx.flat_const_arrays,
        array_row_aliases: &ctx.array_row_aliases,
        integer_locals: ctx.native_facts.integer_locals(),
        const_number_locals: &ctx.const_number_locals,
        clamp3_fns: ctx.clamp3_functions,
        clamp_u8_fns: ctx.clamp_u8_functions,
        integer_returning_fns: ctx.integer_returning_functions,
        i32_identity_fns: ctx.i32_identity_functions,
        fact_consts: Some(ctx),
    }
}

/// [`can_lower_expr_as_i32_in_current_region`] with the chain's bound:
/// `Some(bits)` when the i32 lowering of `e` is ToInt32 of its value and the
/// exact integer value satisfies `|v| < 2^bits`.
pub(crate) fn region_i32_chain_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    region_i32_chain_magnitude_bits(ctx, e)
}

pub(crate) fn can_lower_expr_as_i32_in_current_region(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    region_i32_chain_magnitude_bits(ctx, e).is_some()
}

/// Region-aware [`i32_chain_magnitude_bits`]: the ctx-free leaf set plus the
/// per-scope proofs (packed-loop element reads, bounds-proven typed-array
/// loads, masked-window loads), all of which are i32-valued leaves. The 2^53
/// exactness cap (#7232) is the same one, applied through the same combiner —
/// a region leaf is not a licence to evaluate past double precision.
fn region_i32_chain_magnitude_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    if matches!(e, Expr::IterResultGetValue) {
        return Some(I32_CHAIN_LEAF_BITS);
    }
    // Before the ctx-free walk, which would give every `E | 0` the leaf
    // default: a region leaf `E` keeps its tighter bound.
    if let Some(left) = toint32_leaf_operand(e) {
        return Some(
            region_chain_operand_bits(ctx, BinaryOp::BitOr, left)
                .map_or(I32_CHAIN_LEAF_BITS, |l| l.min(I32_CHAIN_LEAF_BITS)),
        );
    }
    if byte_read_is_bounds_proven(ctx, e) {
        return Some(8);
    }
    if let Some(bits) = i32_chain_magnitude_bits(e, ctx_i32_chain_env(ctx)) {
        return Some(bits);
    }
    if packed_i32_loop_index_get_fact(ctx, e).is_some() {
        return Some(I32_CHAIN_LEAF_BITS);
    }
    match e {
        Expr::MathImul(left, right) => (imul_operand_i32_lowerable_in_current_region(ctx, left)
            && imul_operand_i32_lowerable_in_current_region(ctx, right))
        .then_some(I32_CHAIN_LEAF_BITS),
        Expr::Binary {
            op, left, right, ..
        } if is_i32_chain_op(*op) => {
            let l = region_chain_operand_bits(ctx, *op, left)?;
            let r = region_chain_operand_bits(ctx, *op, right)?;
            combine_i32_chain_bits(*op, left, right, l, r)
        }
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        } => (is_byte_read(operand) || region_i32_chain_magnitude_bits(ctx, operand).is_some())
            .then_some(I32_CHAIN_LEAF_BITS),
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            let Expr::FuncRef(fid) = callee.as_ref() else {
                return None;
            };
            (((ctx.clamp3_functions.contains(fid) && args.len() == 3)
                || (ctx.clamp_u8_functions.contains(fid) && args.len() == 1)
                || ctx.i32_identity_functions.contains(fid))
                && args.iter().all(|arg| {
                    !ta_read_maybe_undefined(ctx, arg)
                        && can_lower_expr_as_i32_in_current_region(ctx, arg)
                }))
            .then_some(I32_CHAIN_LEAF_BITS)
        }
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            (ta_int_elem_load_is_i32_provable(ctx, object, index)
            || super::masked_window::masked_window_i32_load_is_provable(ctx, object, index)
            // R-TA-I32-LEAF: the site's proven or binding int kind.
            || super::typed_element::read_i32_is_lowerable(
                ctx,
                object,
                index,
                match e {
                    Expr::IndexGet { element_offset, .. } => *element_offset,
                    _ => 0,
                },
            )
            // The checked-kind fast path lowers `index` through `fptosi`
            // (ToInt32), so a fractional index like `S[3.9]` would read
            // element 3 — JS reads a fractional typed-array index as
            // `undefined` (→ 0 in this ToInt32 consumer). Only take it with a
            // proven integer index (the same gate the sibling typed-array
            // read paths use in `index_get.rs`).
            || (checked_typed_array_i32_kind(ctx, object).is_some()
                && super::index_get::numeric_index_has_integer_array_index_proof(ctx, index)))
            .then_some(I32_CHAIN_LEAF_BITS)
        }
        _ => None,
    }
}

/// R-TA-KIND-READ: an element read the IndexGet arm of
/// [`region_i32_chain_magnitude_bits`] admits through its R-TA-I32-LEAF or
/// checked-kind lowering, that the facts do not prove in bounds at every
/// copy (`facts_canonical::Num::Number`: never `undefined`). Both lowerings
/// read `undefined` as 0, ToInt32(`undefined`): the read's value only for a
/// ToInt32 operator. Under `+ - *`, as a call argument it is NaN.
fn ta_read_maybe_undefined(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    let (Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }) = e else {
        return false;
    };
    let offset = match e {
        Expr::IndexGet { element_offset, .. } => *element_offset,
        _ => 0,
    };
    let toint32_lowering = super::typed_element::read_i32_is_lowerable(ctx, object, index, offset)
        || (checked_typed_array_i32_kind(ctx, object).is_some()
            && super::index_get::numeric_index_has_integer_array_index_proof(ctx, index));
    toint32_lowering
        && !ta_int_elem_load_is_i32_provable(ctx, object, index)
        && !super::masked_window::masked_window_i32_load_is_provable(ctx, object, index)
        && super::facts_canonical::of(ctx, e) != Some(super::facts_canonical::Num::Number)
}

/// An operand of a chain operator: a chain node, (CHAIN-LEAF) a Number
/// local read by a bitwise operator, or a byte read by one
/// ([`byte_read_operand_bits`]).
fn region_chain_operand_bits(ctx: &FnCtx<'_>, op: BinaryOp, e: &Expr) -> Option<u32> {
    if !is_toint32_operand_op(op) && ta_read_maybe_undefined(ctx, e) {
        return None;
    }
    region_i32_chain_magnitude_bits(ctx, e)
        .or_else(|| number_local_bitwise_leaf(ctx, op, e).then_some(I32_CHAIN_LEAF_BITS))
        .or_else(|| byte_read_operand_bits(op, e))
        .or_else(|| region_chain_operand_bits(ctx, op, neg_under_toint32(op, e)?))
        .or_else(|| data_view_read_operand_bits(ctx, op, e))
        .or_else(|| conditional_operand_bits(ctx, op, e))
}

/// R-DV-LANE (a): a facts-proven DataView integer read
/// ([`crate::lower_call::dataview_intrinsic::int_read_bits`]) as the operand
/// of a ToInt32 operator. Its value is an integer Number in
/// [-2^31, 2^32 - 1], so the operator's ToNumeric is the identity and its
/// ToInt32 is the value's low 32 bits: the i32 lane the read loaded. Only
/// under such an operator: a `getUint32` result past 2^31 - 1 is no int32,
/// so under `+ - *` the read stays the Number it is.
fn data_view_read_operand_bits(ctx: &FnCtx<'_>, op: BinaryOp, e: &Expr) -> Option<u32> {
    if !is_toint32_operand_op(op) {
        return None;
    }
    crate::lower_call::dataview_intrinsic::int_read_bits(ctx, e)
}

/// R-DV-LANE (b): ToInt32 distributes over `?:`. `(c ? a : b) OP y` with OP
/// one of `& | ^ << >> >>>` evaluates exactly one arm (ECMA-262 13.14.1) and
/// converts that arm's value, so ToInt32(c ? a : b) = c ? ToInt32(a) :
/// ToInt32(b). Each arm is asked as an operand of OP: a chain node, or a
/// leaf that is one only under such an operator (a Number local, a byte
/// read, a DataView integer read). Every such arm is a Number or
/// `undefined`, on which ToNumeric runs no code, so converting inside the
/// arm, before OP's other operand is evaluated, is not observable. The test
/// is [`temps::pure_test`], as for a selection of chains.
fn conditional_operand_bits(ctx: &FnCtx<'_>, op: BinaryOp, e: &Expr) -> Option<u32> {
    if !is_toint32_operand_op(op)
        || !temps::enabled()
        || !crate::lower_call::dataview_intrinsic::lane_enabled()
    {
        return None;
    }
    let Expr::Conditional {
        condition,
        then_expr,
        else_expr,
        ..
    } = e
    else {
        return None;
    };
    if !temps::pure_test(condition) {
        return None;
    }
    let t = region_chain_operand_bits(ctx, op, then_expr)?;
    let f = region_chain_operand_bits(ctx, op, else_expr)?;
    Some(t.max(f))
}

/// R-DV-LANE: the i32 of `e` as the operand of a ToInt32 operator
/// (`& | ^ << >> >>>`, `~`), when `e` is an operand only such an operator
/// admits: a facts-proven DataView integer read
/// ([`data_view_read_operand_bits`]) or a conditional of operands
/// ([`conditional_operand_bits`]). `None` for every other expression, chain
/// nodes included: their own lowering takes them.
pub(crate) fn try_lower_toint32_only_operand(
    ctx: &mut FnCtx<'_>,
    e: &Expr,
) -> Result<Option<String>> {
    // The six operators admit the same operands; `|` stands for them.
    let op = BinaryOp::BitOr;
    if !matches!(e, Expr::Call { .. } | Expr::Conditional { .. })
        || region_i32_chain_magnitude_bits(ctx, e).is_some()
    {
        return Ok(None);
    }
    if data_view_read_operand_bits(ctx, op, e).is_some()
        || conditional_operand_bits(ctx, op, e).is_some()
    {
        return lower_chain_operand_i32(ctx, op, e).map(Some);
    }
    Ok(None)
}

/// Lower a conditional [`conditional_operand_bits`] admitted: the test, then
/// each arm as the operand of `op` it is, merged as i32.
fn lower_conditional_operand_i32(ctx: &mut FnCtx<'_>, op: BinaryOp, e: &Expr) -> Result<String> {
    let Expr::Conditional {
        condition,
        then_expr,
        else_expr,
        ..
    } = e
    else {
        unreachable!("conditional_operand_bits admitted a conditional");
    };
    let _fallback = crate::fallback_diag::enter_expr(ctx, e);
    let _consumed = crate::facts_consumed::enter(e, &ctx.func.name);
    crate::verify_facts::dead_site(ctx, e);
    let test = crate::lower_conditional::lower_test(ctx, condition)?;
    let then_b = ctx.new_block("i32op.then");
    let else_b = ctx.new_block("i32op.else");
    let merge = ctx.new_block("i32op.merge");
    let then_l = ctx.block_label(then_b);
    let else_l = ctx.block_label(else_b);
    let merge_l = ctx.block_label(merge);
    ctx.block().cond_br(&test, &then_l, &else_l);
    ctx.current_block = then_b;
    let t = lower_chain_operand_i32(ctx, op, then_expr)?;
    let t_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = else_b;
    let f = lower_chain_operand_i32(ctx, op, else_expr)?;
    let f_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = merge;
    Ok(ctx.block().phi(
        I32,
        &[(t.as_str(), t_end.as_str()), (f.as_str(), f_end.as_str())],
    ))
}

/// CHAIN-LEAF: `x OP y` with OP one of `& | ^ << >> >>>` applies
/// ToInt32/ToUint32 to each Number operand itself (a shift count is ToUint32
/// of its operand, masked to 5 bits), and reading a local has no effect. So a
/// Number local without an i32 slot, read directly by such an operator, is an
/// int32 leaf: its i32 is `toint32_wrap` of the slot (the bitwise operators'
/// own operand path, [`super::lower_bitwise_operand_i32`]), never the lean
/// index `toint32`. The leaf is 32 bits wide and the operator bounds its
/// result as before, so the 2^53 rule (#7232) is untouched:
/// `(h + (f >>> 16)) | 0` with `f` a double lowers as `add i32`.
fn number_local_bitwise_leaf(ctx: &FnCtx<'_>, op: BinaryOp, e: &Expr) -> bool {
    matches!(
        op,
        BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::UShr
    ) && matches!(e, Expr::LocalGet(id)
        if !ctx.i32_counter_slots.contains_key(id)
            && crate::type_analysis::local_is_number(ctx, *id))
}

/// A chain operator's operand as i32: a CHAIN-LEAF goes through the bitwise
/// operand path (spec ToInt32), every other operand through the chain.
fn lower_chain_operand_i32(ctx: &mut FnCtx<'_>, op: BinaryOp, e: &Expr) -> Result<String> {
    // R-I32-NEG-CLZ: `-x` under a ToInt32 operator is `0 - ToInt32(x)`.
    if let Some(x) = neg_under_toint32(op, e) {
        if region_chain_operand_bits(ctx, op, x).is_some() {
            let v = lower_chain_operand_i32(ctx, op, x)?;
            return Ok(ctx.block().sub(I32, "0", &v));
        }
    }
    if number_local_bitwise_leaf(ctx, op, e) {
        if let Some(v) = super::lower_bitwise_operand_i32(ctx, e)? {
            return Ok(v);
        }
    }
    // R-DV-LANE: the operands only a ToInt32 operator admits. A chain node
    // (a selection of chains included) keeps the chain's lowering.
    if region_i32_chain_magnitude_bits(ctx, e).is_none() {
        if data_view_read_operand_bits(ctx, op, e).is_some() {
            // The read's own lowering, then ToInt32 of its Number: the lane
            // where the read merged one (`note_exact_double`), the complete
            // inline ToInt32 where it took the runtime entry alone.
            let d = lower_expr(ctx, e)?;
            return Ok(ctx.toint32_wrap(&d));
        }
        if conditional_operand_bits(ctx, op, e).is_some() {
            return lower_conditional_operand_i32(ctx, op, e);
        }
    }
    Ok(lower_expr_native_i32(ctx, e)?.value)
}

/// An operand of the native form of `op` in [`lower_expr_native_i32`]: a
/// chain operand, or a value proven to be a Number (never a string, an
/// object or a BigInt), on which ToNumeric is the identity.
fn bitwise_operand_is_number(ctx: &FnCtx<'_>, op: BinaryOp, e: &Expr) -> bool {
    region_chain_operand_bits(ctx, op, e).is_some()
        || super::dispatch::math_operand_is_proven_number(ctx, e)
}

/// The i32 of an operand [`bitwise_operand_is_number`] admits: a chain
/// operand through the chain, any other Number through the bitwise operand
/// path (ToInt32: NaN, fractions and magnitudes past 2^32 wrap exactly).
fn native_bitwise_operand_i32(ctx: &mut FnCtx<'_>, op: BinaryOp, e: &Expr) -> Result<String> {
    if region_chain_operand_bits(ctx, op, e).is_some() {
        return lower_chain_operand_i32(ctx, op, e);
    }
    if let Some(v) = super::lower_bitwise_operand_i32(ctx, e)? {
        return Ok(v);
    }
    let d = lower_expr(ctx, e)?;
    Ok(ctx.toint32_wrap(&d))
}

/// R-I32-NEG-CLZ: `Math.clz32(o)` as an i32, `llvm.ctlz.i32` with a defined
/// zero input (32 for 0). ToUint32 and ToInt32 share the low 32 bits, so an
/// operand a ToInt32 operator admits (a chain node, a Number local, a byte
/// read, `-x` of one) feeds its i32 directly; any other operand is coerced
/// once ([`super::dispatch::lower_math_operand`]: `valueOf`, strings, the
/// BigInt TypeError) and takes the exact inline ToInt32 (`toint32_wrap`:
/// NaN, +-Infinity, fractions, magnitudes past 2^32).
pub(crate) fn lower_math_clz32_i32(ctx: &mut FnCtx<'_>, o: &Expr) -> Result<String> {
    let bits = if region_chain_operand_bits(ctx, BinaryOp::BitOr, o).is_some() {
        lower_chain_operand_i32(ctx, BinaryOp::BitOr, o)?
    } else {
        let v = super::dispatch::lower_math_operand(ctx, o)?;
        ctx.toint32_wrap(&v)
    };
    Ok(ctx.block().call(
        I32,
        "llvm.ctlz.i32",
        &[(I32, &bits), (crate::types::I1, "false")],
    ))
}

/// Typed native-expression lowering entry point. It deliberately returns a
/// `LoweredValue` so callers keep the JS semantic meaning separate from the
/// LLVM representation chosen for the hot path.
pub(crate) fn lower_expr_native(
    ctx: &mut FnCtx<'_>,
    e: &Expr,
    expected: ExpectedNativeRep,
) -> Result<LoweredValue> {
    let _fallback = crate::fallback_diag::enter_expr(ctx, e);
    let _consumed = crate::facts_consumed::enter(e, &ctx.func.name);
    crate::verify_facts::dead_site(ctx, e);
    match expected {
        ExpectedNativeRep::JsValueBits => lower_expr_native_js_value_bits(ctx, e),
        ExpectedNativeRep::I8 => lower_expr_native_i8(ctx, e),
        ExpectedNativeRep::I16 => lower_expr_native_i16(ctx, e),
        ExpectedNativeRep::I32 => lower_expr_native_i32(ctx, e),
        ExpectedNativeRep::I64 => lower_expr_native_i64(ctx, e),
        ExpectedNativeRep::U8 => lower_expr_native_u8(ctx, e),
        ExpectedNativeRep::U16 => lower_expr_native_u16(ctx, e),
        ExpectedNativeRep::U32 => lower_expr_native_u32(ctx, e),
        ExpectedNativeRep::U64 => lower_expr_native_u64(ctx, e),
        ExpectedNativeRep::USize => lower_expr_native_usize(ctx, e),
        ExpectedNativeRep::ISize => lower_expr_native_isize(ctx, e),
        ExpectedNativeRep::I1 => lower_expr_native_i1(ctx, e),
        ExpectedNativeRep::F64 => lower_expr_native_f64(ctx, e),
        ExpectedNativeRep::F32 => lower_expr_native_f32(ctx, e),
        ExpectedNativeRep::StringRef => lower_expr_native_string_ref(ctx, e),
        ExpectedNativeRep::BufferLen => lower_expr_native_buffer_len(ctx, e),
        ExpectedNativeRep::HandleId => lower_expr_native_handle_id(ctx, e),
        ExpectedNativeRep::NativeHandle => lower_expr_native_handle(ctx, e),
        ExpectedNativeRep::PromiseBoundary => lower_expr_native_promise_boundary(ctx, e),
    }
}

/// (Issue #49) Lower `e` as an i32 SSA value. Must be called only after
/// `can_lower_expr_as_i32` returned true for the same expression.
pub(crate) fn lower_expr_as_i32(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    Ok(lower_expr_native(ctx, e, ExpectedNativeRep::I32)?.value)
}

fn i32_lowered(value: String) -> LoweredValue {
    LoweredValue::i32(value)
}

fn i8_lowered(value: String) -> LoweredValue {
    LoweredValue::i8(value)
}

fn i16_lowered(value: String) -> LoweredValue {
    LoweredValue::i16(value)
}

fn i64_lowered(value: String) -> LoweredValue {
    LoweredValue::i64(value)
}

fn u32_lowered(value: String) -> LoweredValue {
    LoweredValue::u32(value)
}

fn u8_lowered(value: String) -> LoweredValue {
    LoweredValue::u8(value)
}

fn u16_lowered(value: String) -> LoweredValue {
    LoweredValue::u16(value)
}

fn u64_lowered(value: String) -> LoweredValue {
    LoweredValue::u64(value)
}

fn usize_lowered(value: String) -> LoweredValue {
    LoweredValue::usize(value)
}

fn isize_lowered(value: String) -> LoweredValue {
    LoweredValue::isize(value)
}

fn i1_lowered(value: String) -> LoweredValue {
    LoweredValue::i1(value)
}

fn f64_lowered(value: String) -> LoweredValue {
    LoweredValue::f64(value)
}

fn f32_lowered(value: String) -> LoweredValue {
    LoweredValue::f32(value)
}

fn string_ref_lowered(value: String) -> LoweredValue {
    LoweredValue::string_ref(value)
}

fn buffer_len_lowered(value: String) -> LoweredValue {
    LoweredValue::buffer_len(value)
}

fn handle_id_lowered(value: String) -> LoweredValue {
    LoweredValue::handle_id(value)
}

fn js_value_bits_lowered(value: String) -> LoweredValue {
    LoweredValue::js_value_bits(value)
}

fn native_expr_kind(e: &Expr) -> &'static str {
    match e {
        Expr::Integer(_) => "Integer",
        Expr::Bool(_) => "Bool",
        Expr::LocalGet(_) => "LocalGet",
        Expr::Compare { .. } => "Compare",
        Expr::Unary { .. } => "Unary",
        Expr::BooleanCoerce(_) => "BooleanCoerce",
        Expr::MathImul(_, _) => "MathImul",
        Expr::Binary { .. } => "Binary",
        Expr::Call { .. } | Expr::RegionCall { .. } => "Call",
        Expr::Uint8ArrayGet { .. } => "Uint8ArrayGet",
        Expr::BufferIndexGet { .. } => "BufferIndexGet",
        Expr::IndexGet { .. } | Expr::RegionOut { .. } => "IndexGet",
        _ => "Expr",
    }
}

fn lower_expr_native_string_ref(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    if !string_value_is_runtime_guaranteed(ctx, e) {
        bail!("cannot lower expression as native StringRef without a string proof");
    }
    let boxed = lower_expr(ctx, e)?;
    let raw = unbox_str_handle(ctx.block(), &boxed);
    Ok(string_ref_lowered(raw))
}

/// DESIGN-FLOOR C1: `e`, written to a loop-carried int32 local, produces an
/// exact int32 at every evaluation, and its i32 chain lowers with `slots` as
/// the only i32 locals. The top operator must itself yield an int32 (an i32
/// literal, an i32 local, `& | ^ << >>`, `~`, `Math.imul`): a chain topped by
/// `+ - *` computes low 32 bits of a value that can leave int32. Leaves are
/// judged without `integer_locals` (an integer-valued local is not an
/// i32-range one) and without i32 slots other than `slots`, which stay
/// published for the whole loop copy, so the `LocalSet` lowering takes the
/// i32 path at every one of these writes.
pub(crate) fn is_exact_int32_write(
    ctx: &FnCtx<'_>,
    e: &Expr,
    slots: &std::collections::HashMap<u32, String>,
) -> bool {
    let top = match e {
        Expr::Integer(n) => i32::try_from(*n).is_ok(),
        Expr::LocalGet(id) => slots.contains_key(id),
        Expr::Binary { op, .. } => matches!(
            op,
            BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::Shl | BinaryOp::Shr
        ),
        Expr::Unary {
            op: UnaryOp::BitNot,
            ..
        }
        | Expr::MathImul(..) => true,
        _ => false,
    };
    let no_integer_locals = std::collections::HashSet::new();
    top && i32_chain_magnitude_bits(
        e,
        I32ChainEnv {
            i32_slots: slots,
            integer_locals: &no_integer_locals,
            ..ctx_i32_chain_env(ctx)
        },
    )
    .is_some()
}

/// The `E` of an `E | 0` node.
fn toint32_leaf_operand(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::Binary {
            op: BinaryOp::BitOr,
            left,
            right,
            ..
        } if matches!(right.as_ref(), Expr::Integer(0)) => Some(left),
        _ => None,
    }
}

/// `e` = `left | 0` as an i32. A chain `left` lowers natively. Any other
/// `left` lowers through the ordinary `|` (`expr/binary.rs`: ToNumeric with
/// `valueOf` / string coercion, the BigInt TypeError, the guarded ToInt32),
/// whose Number result is an exact int32, so `fptosi` to i32 is exact and
/// folds against the `sitofp` that lowering ends in. `left` is evaluated
/// once, at this point of the chain, so source order is kept.
fn lower_toint32_leaf(ctx: &mut FnCtx<'_>, e: &Expr, left: &Expr) -> Result<String> {
    if region_i32_chain_magnitude_bits(ctx, left).is_some() || is_byte_read(left) {
        return Ok(lower_expr_native_i32(ctx, left)?.value);
    }
    // A Number local is the CHAIN-LEAF case: the bitwise operand path
    // (`toint32_wrap`) is `ToInt32` of it, with no effects to order.
    // So is every other operand `|` admits without being a chain node: `-x`
    // of one, a DataView integer read, a conditional of them (R-DV-LANE).
    if region_chain_operand_bits(ctx, BinaryOp::BitOr, left).is_some() {
        return lower_chain_operand_i32(ctx, BinaryOp::BitOr, left);
    }
    let d = lower_expr(ctx, e)?;
    Ok(ctx.block().fptosi(DOUBLE, &d, I32))
}

fn try_lower_expr_native_i32_structural(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<Option<String>> {
    if let Some(v) = temps::lower_selection(ctx, e)? {
        return Ok(Some(v));
    }
    let value = match e {
        Expr::Integer(n) => Some((*n as i32).to_string()),
        Expr::LocalGet(id) => match ctx.i32_counter_slots.get(id).cloned() {
            Some(slot) => Some(ctx.block().load(I32, &slot)),
            // INT64D: ToInt32 of an i64-slot local is its low half.
            None => super::int64_local::load(ctx, *id)
                .map(|k| ctx.block().trunc(crate::types::I64, &k, I32)),
        },
        Expr::MathImul(a, b) => {
            let l = lower_imul_operand_i32(ctx, a)?;
            let r = lower_imul_operand_i32(ctx, b)?;
            Some(ctx.block().mul(I32, &l, &r))
        }
        Expr::Binary {
            op: BinaryOp::BitOr,
            left,
            right,
            ..
        } if matches!(right.as_ref(), Expr::Integer(0)) => Some(lower_toint32_leaf(ctx, e, left)?),
        Expr::Binary {
            op, left, right, ..
        } if matches!(
            op,
            BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::Shl
                | BinaryOp::Shr
                | BinaryOp::UShr
        ) =>
        {
            let l = lower_chain_operand_i32(ctx, *op, left)?;
            let mut r = lower_chain_operand_i32(ctx, *op, right)?;
            crate::verify_facts::zero_sign::absorb_i32(ctx, e, &l, &r);
            let blk = ctx.block();
            if matches!(op, BinaryOp::Shl | BinaryOp::Shr | BinaryOp::UShr) {
                r = blk.js_shift_count(&r);
            }
            Some(match op {
                BinaryOp::Add => blk.add(I32, &l, &r),
                BinaryOp::Sub => blk.sub(I32, &l, &r),
                BinaryOp::Mul => blk.mul(I32, &l, &r),
                BinaryOp::BitAnd => blk.and(I32, &l, &r),
                BinaryOp::BitOr => blk.or(I32, &l, &r),
                BinaryOp::BitXor => blk.xor(I32, &l, &r),
                BinaryOp::Shl => blk.shl(I32, &l, &r),
                BinaryOp::Shr => blk.ashr(I32, &l, &r),
                BinaryOp::UShr => blk.lshr(I32, &l, &r),
                _ => unreachable!(),
            })
        }
        // `xor i32 %x, -1`. The operand goes through the binary bitwise
        // operators' own operand path, which ToInt32-wraps a bare integer
        // local that has no i32 slot (see `lower_bitwise_operand_i32`).
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        } => {
            super::lower_bitwise_operand_i32(ctx, operand)?.map(|v| ctx.block().xor(I32, &v, "-1"))
        }
        Expr::MathClz32(operand) => Some(lower_math_clz32_i32(ctx, operand)?),
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            let fid = if let Expr::FuncRef(id) = callee.as_ref() {
                *id
            } else {
                0
            };
            if ctx.clamp3_functions.contains(&fid) && args.len() == 3 {
                let v = lower_expr_native_i32(ctx, &args[0])?.value;
                let lo = lower_expr_native_i32(ctx, &args[1])?.value;
                let hi = lower_expr_native_i32(ctx, &args[2])?.value;
                let blk = ctx.block();
                let r1 = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{} = call i32 @llvm.smax.i32(i32 {}, i32 {})",
                    r1, v, lo
                ));
                let r2 = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{} = call i32 @llvm.smin.i32(i32 {}, i32 {})",
                    r2, r1, hi
                ));
                Some(r2)
            } else if ctx.clamp_u8_functions.contains(&fid) && args.len() == 1 {
                let v = lower_expr_native_i32(ctx, &args[0])?.value;
                let blk = ctx.block();
                let r1 = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{} = call i32 @llvm.smax.i32(i32 {}, i32 0)",
                    r1, v
                ));
                let r2 = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{} = call i32 @llvm.smin.i32(i32 {}, i32 255)",
                    r2, r1
                ));
                Some(r2)
            } else if ctx.i32_identity_functions.contains(&fid) && args.len() == 1 {
                Some(lower_expr_native_i32(ctx, &args[0])?.value)
            } else {
                None
            }
        }
        Expr::Uint8ArrayGet {
            array,
            index,
            element_offset,
        } if super::typed_element::site_kind(ctx, *element_offset).is_some()
            && super::typed_element::read_i32_is_lowerable(ctx, array, index, *element_offset) =>
        {
            // R-TA-SITE-DECL: the proven site's single path.
            super::typed_element::try_lower_read_i32(ctx, array, index, *element_offset)?
        }
        Expr::BufferIndexGet {
            buffer,
            index,
            element_offset,
        } if super::typed_element::site_kind(ctx, *element_offset).is_some()
            && super::typed_element::read_i32_is_lowerable(ctx, buffer, index, *element_offset) =>
        {
            super::typed_element::try_lower_read_i32(ctx, buffer, index, *element_offset)?
        }
        Expr::Uint8ArrayGet { array, index, .. } => {
            let lowered = super::arrays_finds::lower_uint8array_get_i32(ctx, array, index)?;
            Some(i32_from_indexed_get_lowered(ctx, lowered))
        }
        Expr::BufferIndexGet { buffer, index, .. } => {
            let lowered = super::arrays_finds::lower_buffer_index_get_i32(ctx, buffer, index)?;
            Some(i32_from_indexed_get_lowered(ctx, lowered))
        }
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            if ta_int_elem_load_is_i32_provable(ctx, object, index) {
                super::lower_typed_array_load(ctx, object, index)?
                    .map(|lowered| i32_from_indexed_get_lowered(ctx, lowered))
            } else if let Some(v) =
                super::masked_window::lower_masked_window_index_get_i32(ctx, object, index)?
            {
                Some(v)
            } else if let Some(v) = super::typed_element::try_lower_read_i32(
                ctx,
                object,
                index,
                match e {
                    Expr::IndexGet { element_offset, .. } => *element_offset,
                    _ => 0,
                },
            )? {
                // R-TA-I32-LEAF: the site's proven or binding kind.
                Some(v)
            } else if let Some((kind, elem_ty, signed, elem_size)) =
                checked_typed_array_i32_kind(ctx, object)
            {
                Some(lower_checked_typed_array_i32_load(
                    ctx, object, index, kind, elem_ty, signed, elem_size,
                )?)
            } else {
                None
            }
        }
        _ => None,
    };
    Ok(value)
}

/// Bridge an indexed-get helper's `LoweredValue` into a guaranteed-i32 SSA
/// value. `lower_uint8array_get_i32`'s unproven-key escape (the mysql2
/// MockBuffer probe fix in `arrays_finds.rs`) returns the keyed
/// property read as a boxed JS VALUE (`F64` rep). The i32-context callers
/// here used to grab `.value` blindly and label that double register `i32`,
/// emitting malformed IR — `error: '%rN' defined with type 'double' but
/// expected 'i32'` — which the pi bundle hit (#6593) once its inliner
/// frontier left a `buf[k]` index insufficiently proven-numeric. Apply the
/// JS `ToInt32(ToNumber(v))` bridge instead.
fn i32_from_indexed_get_lowered(ctx: &mut FnCtx<'_>, lowered: LoweredValue) -> String {
    match lowered.rep {
        NativeRep::I32 | NativeRep::U32 => lowered.value,
        _ => {
            let number = ctx
                .block()
                .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &lowered.value)]);
            ctx.block().toint32(&number)
        }
    }
}

fn lower_packed_i32_loop_index_get(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<Option<LoweredValue>> {
    let (Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }) = e else {
        return Ok(None);
    };
    let (Expr::LocalGet(arr_id), Expr::LocalGet(idx_id)) = (object.as_ref(), index.as_ref()) else {
        return Ok(None);
    };
    let Some(fact) = packed_i32_loop_index_get_fact(ctx, e) else {
        return Ok(None);
    };
    let Some(i32_slot) = ctx.i32_counter_slots.get(idx_id).cloned() else {
        return Ok(None);
    };

    let arr_box = lower_expr(ctx, object)?;
    let idx_i32 = ctx.block().load(I32, &i32_slot);
    let raw_f64 = {
        let blk = ctx.block();
        let arr_bits = blk.bitcast_double_to_i64(&arr_box);
        let arr_handle = blk.and(I64, &arr_bits, crate::nanbox::POINTER_MASK_I64);
        let idx_i64 = blk.zext(I32, &idx_i32, I64);
        let byte_offset = blk.shl(I64, &idx_i64, "3");
        let elements_addr = blk.array_elements_addr(&arr_handle);
        let element_addr = blk.add(I64, &elements_addr, &byte_offset);
        let element_ptr = blk.inttoptr(I64, &element_addr);
        blk.load(DOUBLE, &element_ptr)
    };
    let value = ctx.block().fptosi(DOUBLE, &raw_f64, I32);
    let lowered = LoweredValue::i32(value);
    let guard_id = fact.guard_id.clone();
    ctx.record_lowered_value_with_access_mode_and_facts(
        "PackedI32LoopLoad",
        Some(*arr_id),
        "packed_i32_loop_load",
        &lowered,
        Some(BoundsState::Guarded {
            guard_id: guard_id.clone(),
        }),
        None,
        Some(BufferAccessMode::CheckedNative),
        None,
        None,
        None,
        vec![
            array_kind_fact(Some(*arr_id), "consumed", "packed_i32", None),
            raw_f64_layout_fact(Some(*arr_id), "consumed", &guard_id, None),
        ],
        Vec::new(),
        false,
        false,
        vec![
            "index_range=nonnegative_i32".to_string(),
            "length_range=guarded_i32".to_string(),
            "storage_layout=raw_f64_numeric_slots".to_string(),
            "integer_materialization=fptosi_guarded_packed_i32".to_string(),
        ],
    );
    Ok(Some(lowered))
}

pub(crate) fn lower_packed_u32_loop_index_get(
    ctx: &mut FnCtx<'_>,
    e: &Expr,
) -> Result<Option<LoweredValue>> {
    let (Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }) = e else {
        return Ok(None);
    };
    let (Expr::LocalGet(arr_id), Expr::LocalGet(idx_id)) = (object.as_ref(), index.as_ref()) else {
        return Ok(None);
    };
    let Some(fact) = packed_u32_loop_index_get_fact(ctx, e) else {
        return Ok(None);
    };
    let Some(i32_slot) = ctx.i32_counter_slots.get(idx_id).cloned() else {
        return Ok(None);
    };

    let arr_box = lower_expr(ctx, object)?;
    let idx_i32 = ctx.block().load(I32, &i32_slot);
    let raw_f64 = {
        let blk = ctx.block();
        let arr_bits = blk.bitcast_double_to_i64(&arr_box);
        let arr_handle = blk.and(I64, &arr_bits, crate::nanbox::POINTER_MASK_I64);
        let idx_i64 = blk.zext(I32, &idx_i32, I64);
        let byte_offset = blk.shl(I64, &idx_i64, "3");
        let elements_addr = blk.array_elements_addr(&arr_handle);
        let element_addr = blk.add(I64, &elements_addr, &byte_offset);
        let element_ptr = blk.inttoptr(I64, &element_addr);
        blk.load(DOUBLE, &element_ptr)
    };
    let value = ctx.block().fptoui(DOUBLE, &raw_f64, I32);
    let lowered = LoweredValue::u32(value);
    let guard_id = fact.guard_id.clone();
    ctx.record_lowered_value_with_access_mode_and_facts(
        "PackedU32LoopLoad",
        Some(*arr_id),
        "packed_u32_loop_load",
        &lowered,
        Some(BoundsState::Guarded {
            guard_id: guard_id.clone(),
        }),
        None,
        Some(BufferAccessMode::CheckedNative),
        None,
        None,
        None,
        vec![
            array_kind_fact(Some(*arr_id), "consumed", "packed_u32", None),
            raw_f64_layout_fact(Some(*arr_id), "consumed", &guard_id, None),
        ],
        Vec::new(),
        false,
        false,
        vec![
            "index_range=nonnegative_i32".to_string(),
            "length_range=guarded_i32".to_string(),
            "storage_layout=raw_f64_numeric_slots".to_string(),
            "integer_materialization=fptoui_guarded_packed_u32".to_string(),
        ],
    );
    Ok(Some(lowered))
}

fn lower_expr_native_i1(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    if matches!(e, Expr::IterResultGetValue) {
        let value_i32 = ctx.block().call(I32, "js_iter_result_get_value_i1", &[]);
        let value = ctx.block().icmp_ne(I32, &value_i32, "0");
        let lowered = i1_lowered(value);
        ctx.record_lowered_value(
            native_expr_kind(e),
            None,
            "compiler_private_async_iter_result_get_i1",
            &lowered,
            None,
            None,
            None,
            false,
            false,
            vec!["slot_kind=raw_i1_or_truthy_jsvalue".to_string()],
        );
        return Ok(lowered);
    }
    if let Some(lowered) = crate::expr::lower_expr_value(ctx, e)? {
        if matches!(lowered.rep, NativeRep::I1) {
            ctx.record_lowered_value(
                native_expr_kind(e),
                None,
                "lower_expr_native_i1.proven",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            return Ok(lowered);
        }
    }
    let boxed = lower_expr(ctx, e)?;
    let value = crate::lower_conditional::lower_truthy(ctx, &boxed, e);
    let lowered = i1_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_i1.truthy_fallback",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_i32(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    if matches!(e, Expr::IterResultGetValue) {
        let value = ctx.block().call(I32, "js_iter_result_get_value_i32", &[]);
        let lowered = i32_lowered(value);
        ctx.record_lowered_value(
            native_expr_kind(e),
            None,
            "compiler_private_async_iter_result_get_i32",
            &lowered,
            None,
            None,
            None,
            false,
            false,
            vec!["slot_kind=raw_i32_or_toint32_jsvalue".to_string()],
        );
        return Ok(lowered);
    }
    // I32 at rest: `a[k] ?? <int32>` is the slot's word or the literal.
    if let Expr::Logical {
        op: perry_hir::LogicalOp::Coalesce,
        left,
        right,
        ..
    } = e
    {
        if let Some(value) = crate::try_lower!(
            ctx,
            super::rest_elems::try_lower_default_i32(ctx, left, right)
        )? {
            return Ok(i32_lowered(value));
        }
    }
    if let Some(floor) = super::rest_elems::read_floor(ctx, e) {
        let want = super::rest_elems::Want::I32;
        let value = super::rest_elems::lower_read(ctx, e, floor, want)?;
        return Ok(i32_lowered(value));
    }
    // I32 at rest (PR C): an I32 lane's read is the i32 in the slot.
    if let Some(value) = crate::try_lower!(ctx, super::rest_fields::try_lower_i32(ctx, e))? {
        return Ok(i32_lowered(value));
    }
    if let Some(lowered) = lower_packed_i32_loop_index_get(ctx, e)? {
        return Ok(lowered);
    }
    // DYNP E18: a for-in bound (`__keys.length`) is an int32 by contract; its
    // i32 is the begin call's word.
    if let Expr::PropertyGet {
        object, property, ..
    } = e
    {
        if let (Expr::LocalGet(id), "length") = (object.as_ref(), property.as_str()) {
            if let Some(len) = super::dispatch::for_in_bound_slot(ctx, *id) {
                let n = ctx.block().load(crate::types::I64, &len);
                return Ok(i32_lowered(ctx.block().trunc(crate::types::I64, &n, I32)));
            }
        }
    }
    // R-I32-NEG-CLZ: this lowering is ToInt32 of `e` (callers that need the
    // exact value prove the chain first, and a bare `-x` is no chain node),
    // and ToInt32(-x) = 0 - ToInt32(x).
    if let Some(x) = neg_under_toint32(BinaryOp::BitOr, e) {
        if region_chain_operand_bits(ctx, BinaryOp::BitOr, x).is_some() {
            let v = lower_chain_operand_i32(ctx, BinaryOp::BitOr, x)?;
            return Ok(i32_lowered(ctx.block().sub(I32, "0", &v)));
        }
    }
    if can_lower_expr_as_i32_in_current_region(ctx, e) {
        if let Some(value) = crate::try_lower!(ctx, try_lower_expr_native_i32_structural(ctx, e))? {
            let lowered = i32_lowered(value);
            ctx.record_lowered_value(
                native_expr_kind(e),
                None,
                "lower_expr_native_i32.structural",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            return Ok(lowered);
        }
    }
    if let Some(lowered) = crate::expr::lower_expr_value(ctx, e)? {
        let value = match lowered.rep {
            NativeRep::I32 | NativeRep::U32 | NativeRep::BufferLen => Some(lowered.value),
            NativeRep::U8 | NativeRep::I1 => {
                Some(ctx.block().zext(lowered.llvm_ty, &lowered.value, I32))
            }
            NativeRep::F64 => {
                // Index/internal i32 materialization — packed-store RHS and
                // numeric-index consumers prove their ranges upstream, so
                // keep the lean guard here (see toint32 vs toint32_wrap).
                if is_known_i32_range(ctx, e) {
                    Some(ctx.block().toint32_fast(&lowered.value))
                } else {
                    Some(ctx.block().toint32(&lowered.value))
                }
            }
            NativeRep::F32 => {
                let widened = ctx.block().fpext(F32, &lowered.value, DOUBLE);
                Some(ctx.block().toint32(&widened))
            }
            _ => None,
        };
        if let Some(value) = value {
            let lowered = i32_lowered(value);
            ctx.record_lowered_value(
                native_expr_kind(e),
                None,
                "lower_expr_native_i32.from_lowered_value",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            return Ok(lowered);
        }
    }
    let value = match e {
        Expr::Integer(n) => (*n as i32).to_string(),
        Expr::LocalGet(id) => {
            if let Some(slot) = ctx.i32_counter_slots.get(id).cloned() {
                ctx.block().load(I32, &slot)
            } else if let Some(k) = super::int64_local::load(ctx, *id) {
                // INT64D: ToInt32 of an i64-slot local is its low half.
                ctx.block().trunc(crate::types::I64, &k, I32)
            } else if let Some(v) = fact_const_i32_leaf(ctx_i32_chain_env(ctx), *id) {
                // R-CONST-LEAF: the folded read (its check-mode witness
                // included) is the literal.
                let _ = super::literals_vars::facts_const_number::read(ctx, *id);
                v.to_string()
            } else {
                let d = lower_expr(ctx, e)?;
                ctx.block().fptosi(DOUBLE, &d, I32)
            }
        }
        // Math.imul(a, b) → single `mul i32` instruction.
        Expr::MathImul(a, b) => {
            let l = lower_imul_operand_i32(ctx, a)?;
            let r = lower_imul_operand_i32(ctx, b)?;
            ctx.block().mul(I32, &l, &r)
        }
        Expr::Binary {
            op: BinaryOp::BitOr,
            left,
            right,
            ..
        } if matches!(right.as_ref(), Expr::Integer(0)) => lower_toint32_leaf(ctx, e, left)?,
        // Last-resort ARITHMETIC, reached when `lower_expr_value` could not
        // produce a value at all. It is a SECOND emitter of the same
        // `add/sub/mul i32` the structural path above emits, so it carries the
        // same #7232 exactness proof — otherwise a shape that reaches here
        // would evaluate past double precision behind the fixed gate. Without
        // the proof the chain is evaluated in doubles and ToInt32-wrapped,
        // which is what the spec asks for.
        //
        // Scoped to `Add`/`Sub`/`Mul`, the only operators whose exact integer
        // result can leave the double's exact range. The bitwise arms below
        // are ToInt32-wrapped by definition and need no range proof.
        Expr::Binary { op, .. }
            if matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul)
                && region_i32_chain_magnitude_bits(ctx, e).is_none() =>
        {
            let d = lower_expr(ctx, e)?;
            ctx.block().toint32(&d)
        }
        // A bitwise operator applies ToNumeric to each operand (`valueOf`,
        // strings, the BigInt mix TypeError) before ToInt32/ToUint32. Its
        // native `and/or/xor/shl/ashr/lshr i32` is that operator only over
        // operands proven to be Numbers ([`bitwise_operand_is_number`]). Any
        // other operand (an untyped parameter holding `"12"` or an object
        // with `valueOf`) takes the operator's own lowering, whose result is
        // an int32 Number (a uint32 for `>>>`); ToInt32 of it is its i32.
        Expr::Binary {
            op, left, right, ..
        } if is_i32_chain_op(*op)
            && !(bitwise_operand_is_number(ctx, *op, left)
                && bitwise_operand_is_number(ctx, *op, right)) =>
        {
            let d = lower_expr(ctx, e)?;
            ctx.toint32_wrap(&d)
        }
        Expr::Binary {
            op, left, right, ..
        } if is_i32_chain_op(*op) => {
            let l = native_bitwise_operand_i32(ctx, *op, left)?;
            let mut r = native_bitwise_operand_i32(ctx, *op, right)?;
            crate::verify_facts::zero_sign::absorb_i32(ctx, e, &l, &r);
            let blk = ctx.block();
            if matches!(op, BinaryOp::Shl | BinaryOp::Shr | BinaryOp::UShr) {
                r = blk.js_shift_count(&r);
            }
            match op {
                BinaryOp::Add => blk.add(I32, &l, &r),
                BinaryOp::Sub => blk.sub(I32, &l, &r),
                BinaryOp::Mul => blk.mul(I32, &l, &r),
                BinaryOp::BitAnd => blk.and(I32, &l, &r),
                BinaryOp::BitOr => blk.or(I32, &l, &r),
                BinaryOp::BitXor => blk.xor(I32, &l, &r),
                BinaryOp::Shl => blk.shl(I32, &l, &r),
                BinaryOp::Shr => blk.ashr(I32, &l, &r),
                BinaryOp::UShr => blk.lshr(I32, &l, &r),
                _ => unreachable!(),
            }
        }
        // Clamp-pattern calls: emit @llvm.smax.i32 / @llvm.smin.i32 directly
        // in i32, no double round-trip. Produces vectorizable IR.
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            let fid = if let Expr::FuncRef(id) = callee.as_ref() {
                *id
            } else {
                0
            };
            if ctx.clamp3_functions.contains(&fid) && args.len() == 3 {
                let v = lower_expr_native_i32(ctx, &args[0])?.value;
                let lo = lower_expr_native_i32(ctx, &args[1])?.value;
                let hi = lower_expr_native_i32(ctx, &args[2])?.value;
                let blk = ctx.block();
                let r1 = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{} = call i32 @llvm.smax.i32(i32 {}, i32 {})",
                    r1, v, lo
                ));
                let r2 = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{} = call i32 @llvm.smin.i32(i32 {}, i32 {})",
                    r2, r1, hi
                ));
                r2
            } else if ctx.clamp_u8_functions.contains(&fid) && args.len() == 1 {
                let v = lower_expr_native_i32(ctx, &args[0])?.value;
                let blk = ctx.block();
                let r1 = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{} = call i32 @llvm.smax.i32(i32 {}, i32 0)",
                    r1, v
                ));
                let r2 = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{} = call i32 @llvm.smin.i32(i32 {}, i32 255)",
                    r2, r1
                ));
                r2
            } else if ctx.i32_identity_functions.contains(&fid) && args.len() == 1 {
                lower_expr_native_i32(ctx, &args[0])?.value
            } else {
                // Non-clamp integer-returning helpers still route through the
                // typed lowering decision. The callee is marked alwaysinline
                // elsewhere, so optimized IR can still collapse this ABI bridge.
                let d = lower_expr(ctx, e)?;
                ctx.block().fptosi(DOUBLE, &d, I32)
            }
        }
        Expr::Uint8ArrayGet {
            array,
            index,
            element_offset,
        } if super::typed_element::site_kind(ctx, *element_offset).is_some()
            && super::typed_element::read_i32_is_lowerable(ctx, array, index, *element_offset) =>
        {
            // R-TA-SITE-DECL: the proven site's single path.
            super::typed_element::try_lower_read_i32(ctx, array, index, *element_offset)?
                .expect("read_i32_is_lowerable")
        }
        Expr::BufferIndexGet {
            buffer,
            index,
            element_offset,
        } if super::typed_element::site_kind(ctx, *element_offset).is_some()
            && super::typed_element::read_i32_is_lowerable(ctx, buffer, index, *element_offset) =>
        {
            super::typed_element::try_lower_read_i32(ctx, buffer, index, *element_offset)?
                .expect("read_i32_is_lowerable")
        }
        Expr::Uint8ArrayGet { array, index, .. } => {
            let lowered = super::arrays_finds::lower_uint8array_get_i32(ctx, array, index)?;
            i32_from_indexed_get_lowered(ctx, lowered)
        }
        Expr::BufferIndexGet { buffer, index, .. } => {
            let lowered = super::arrays_finds::lower_buffer_index_get_i32(ctx, buffer, index)?;
            i32_from_indexed_get_lowered(ctx, lowered)
        }
        // Fallback for other expressions.
        _ => {
            let d = lower_expr(ctx, e)?;
            ctx.block().fptosi(DOUBLE, &d, I32)
        }
    };
    let lowered = i32_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_i32",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_js_value_bits(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    let boxed_local_id = match e {
        Expr::LocalGet(id)
            if ctx.boxed_vars.contains(id)
                && !ctx.closure_captures.contains_key(id)
                && !ctx.module_globals.contains_key(id) =>
        {
            Some(*id)
        }
        _ => None,
    };
    let bits = if let Some(id) = boxed_local_id {
        let cell_bits = if let Some(bits) = crate::scope_env::access::read_scoped(ctx, id)? {
            Some(bits)
        } else if let Some(slot) = ctx.locals.get(&id).cloned() {
            let box_ptr = ctx.block().load(I64, &slot);
            Some(ctx.block().call(I64, "js_box_get_bits", &[(I64, &box_ptr)]))
        } else {
            None
        };
        if let Some(bits) = cell_bits {
            // A read of the binding like the `LocalGet` arm's: an append
            // target's sole-owned string is marked held before it is handed on.
            let value = ctx.block().bitcast_i64_to_double(&bits);
            crate::expr::demote_extracted_string_binding(ctx, id, &value);
            bits
        } else {
            let value = lower_expr(ctx, e)?;
            materialize_js_value_bits(
                ctx,
                LoweredValue::js_value(value),
                MaterializationReason::FunctionAbi,
            )
        }
    } else if let Some(lowered) = crate::expr::lower_expr_value(ctx, e)? {
        materialize_js_value_bits(ctx, lowered, MaterializationReason::FunctionAbi)
    } else {
        let value = lower_expr(ctx, e)?;
        materialize_js_value_bits(
            ctx,
            LoweredValue::js_value(value),
            MaterializationReason::FunctionAbi,
        )
    };
    let lowered = js_value_bits_lowered(bits);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_js_value_bits",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_u32(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    if let Some(lowered) = lower_packed_u32_loop_index_get(ctx, e)? {
        return Ok(lowered);
    }
    if let Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } = e {
        if let Some(lowered) = crate::try_lower!(
            ctx,
            super::try_lower_proven_view_checked_u32_load(ctx, object, index)
        )? {
            return Ok(lowered);
        }
    }
    if let Some(lowered) = crate::expr::lower_expr_value(ctx, e)? {
        let value = match lowered.rep {
            NativeRep::I32 | NativeRep::U32 | NativeRep::BufferLen => Some(lowered.value),
            NativeRep::U8 | NativeRep::I1 => {
                Some(ctx.block().zext(lowered.llvm_ty, &lowered.value, I32))
            }
            NativeRep::F64 => Some(ctx.block().toint32(&lowered.value)),
            NativeRep::F32 => {
                let widened = ctx.block().fpext(F32, &lowered.value, DOUBLE);
                Some(ctx.block().toint32(&widened))
            }
            _ => None,
        };
        if let Some(value) = value {
            let lowered = u32_lowered(value);
            ctx.record_lowered_value(
                native_expr_kind(e),
                None,
                "lower_expr_native_u32.from_lowered_value",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            return Ok(lowered);
        }
    }
    let value = match e {
        Expr::Integer(n) if *n >= 0 && u32::try_from(*n).is_ok() => (*n as u32).to_string(),
        Expr::LocalGet(id) => {
            if let Some(slot) = ctx.i32_counter_slots.get(id).cloned() {
                ctx.block().load(I32, &slot)
            } else {
                let d = lower_expr(ctx, e)?;
                ctx.block().toint32(&d)
            }
        }
        Expr::Binary {
            op: BinaryOp::UShr,
            left,
            right,
            ..
        } => {
            let l = lower_expr_native_u32(ctx, left)?.value;
            let r = lower_expr_native_u32(ctx, right)?.value;
            let r = ctx.block().js_shift_count(&r);
            ctx.block().lshr(I32, &l, &r)
        }
        _ => {
            let d = lower_expr(ctx, e)?;
            ctx.block().toint32(&d)
        }
    };
    let lowered = u32_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_u32",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_i64(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    let value = match e {
        Expr::Integer(n) => n.to_string(),
        _ => {
            let d = lower_expr(ctx, e)?;
            ctx.block().fptosi(DOUBLE, &d, I64)
        }
    };
    let lowered = i64_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_i64",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_u64(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    let value = match e {
        Expr::Integer(n) if *n >= 0 => (*n as u64).to_string(),
        _ => {
            let d = lower_expr(ctx, e)?;
            ctx.block().fptoui(DOUBLE, &d, I64)
        }
    };
    let lowered = u64_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_u64",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_usize(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    let value = lower_expr_native_u64(ctx, e)?.value;
    let lowered = usize_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_usize",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_f64(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    if matches!(e, Expr::IterResultGetValue) {
        let value = ctx
            .block()
            .call(DOUBLE, "js_iter_result_get_value_f64", &[]);
        let lowered = f64_lowered(value);
        ctx.record_lowered_value(
            native_expr_kind(e),
            None,
            "compiler_private_async_iter_result_get_f64",
            &lowered,
            None,
            None,
            None,
            false,
            false,
            vec!["slot_kind=raw_f64_or_coerced_jsvalue".to_string()],
        );
        return Ok(lowered);
    }
    // I32 at rest (PR C): an I32 lane's read is its i32 as a double.
    if let Some(value) = crate::try_lower!(ctx, super::rest_fields::try_lower_number(ctx, e))? {
        return Ok(f64_lowered(value));
    }
    if let Some(value) =
        crate::expr::property_get::lower_raw_f64_class_field_get_for_number_context(ctx, e)?
    {
        let lowered = f64_lowered(value);
        ctx.record_lowered_value(
            native_expr_kind(e),
            None,
            "lower_expr_native_f64.class_field_number_context",
            &lowered,
            None,
            None,
            None,
            false,
            false,
            Vec::new(),
        );
        return Ok(lowered);
    }
    let stable_numeric_index = crate::stmt::stable_packed_loop::has_numeric_index_fact(ctx, e)
        || super::rest_elems::number_read(ctx, e);
    let needs_raw_f64_fallback_coercion = !stable_numeric_index
        && (expr_may_return_boxed_value_from_raw_f64_fallback(ctx, e)
            || matches!(e, Expr::IndexGet { .. } | Expr::RegionOut { .. })
                && is_numeric_expr(ctx, e));
    let raw = lower_expr(ctx, e)?;
    let value = if needs_raw_f64_fallback_coercion {
        ctx.block()
            .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &raw)])
    } else {
        raw
    };
    let lowered = f64_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_f64",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_f32(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    let stable_numeric_index = crate::stmt::stable_packed_loop::has_numeric_index_fact(ctx, e)
        || super::rest_elems::number_read(ctx, e);
    let needs_raw_f64_fallback_coercion = !stable_numeric_index
        && (expr_may_return_boxed_value_from_raw_f64_fallback(ctx, e)
            || matches!(e, Expr::IndexGet { .. } | Expr::RegionOut { .. })
                && is_numeric_expr(ctx, e));
    let raw = lower_expr(ctx, e)?;
    let d = if needs_raw_f64_fallback_coercion {
        ctx.block()
            .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &raw)])
    } else {
        raw
    };
    let value = ctx.block().fptrunc(DOUBLE, &d, F32);
    let lowered = f32_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_f32",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_buffer_len(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    let value = lower_expr_native_u32(ctx, e)?.value;
    let lowered = buffer_len_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_buffer_len",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_handle_id(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    let value = lower_expr_native_u64(ctx, e)?.value;
    let lowered = handle_id_lowered(value);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_handle_id",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_handle(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    let value = lower_expr(ctx, e)?;
    let handle = unbox_to_i64(ctx.block(), &value);
    let lowered = LoweredValue::native_handle(handle);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_native_handle",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}

fn lower_expr_native_promise_boundary(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<LoweredValue> {
    let value = lower_expr(ctx, e)?;
    let handle = unbox_to_i64(ctx.block(), &value);
    let lowered = LoweredValue::promise_boundary(handle);
    ctx.record_lowered_value(
        native_expr_kind(e),
        None,
        "lower_expr_native_promise_boundary",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    Ok(lowered)
}
