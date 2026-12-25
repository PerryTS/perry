//! R-ATOMICS-INLINE: `Atomics.load/store/add/sub/and/or/xor/exchange/
//! compareExchange` on a receiver declared as an integer typed array run as
//! one LLVM `seq_cst` atomic instruction on the element.
//!
//! ECMA-262 makes every `Atomics` access a SeqCst event. LLVM's `seq_cst`
//! load, store, `atomicrmw` and `cmpxchg` are the C++ `memory_order_seq_cst`
//! operations, the mapping the JavaScript memory model was written against
//! (on AArch64: `ldar`, `stlr`, and the LSE `ldaddal`/`swpal`/`casal`
//! family), and the runtime's own entries (`atomics_cell::apply_raw`, Rust
//! `SeqCst`) use the same instructions, so an inline access and a runtime
//! access to one element are ordered with each other.
//!
//! The declaration only selects the element width. At run time the inline
//! arm needs, in order, with no call and no safepoint between:
//!
//! 1. the receiver's header admits the declared kind (`byte_cell`: an owner
//!    of the kind, or a fixed-length view of it over a plain owner or a
//!    fixed-length SharedArrayBuffer, R-SAB-VIEW), from the hoisted entry
//!    proof when the binding has one;
//! 2. the index is a Number holding an exact integer below the live length
//!    (ValidateAtomicAccess for such an index is the identity);
//! 3. every value operand is a Number with |v| < 2^63, whose ToIntegerOrInfinity
//!    is `fptosi` and whose element conversion is the low bits of it (for the
//!    BigInt kinds: a BigInt, whose ToBigInt64/ToBigUint64 bits are its first
//!    limb);
//! 4. the element address is aligned to the element size.
//!
//! None of these tests runs user code, so a miss at any of them can still
//! take the unchanged runtime entry with the evaluated arguments: it repeats
//! the spec steps in order and throws the TypeError / RangeError, or coerces
//! an object operand, exactly as before. `PERRY_ATOMICS_INLINE=0` keeps
//! every call on the runtime entry.

use perry_hir::Expr;

use crate::expr::byte_cell::Owners;
use crate::expr::FnCtx;
use crate::types::{DOUBLE, I1, I16, I32, I64, I8};

/// One of the nine element operations.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    Load,
    Store,
    Add,
    Sub,
    And,
    Or,
    Xor,
    Exchange,
    CompareExchange,
}

impl Op {
    pub(crate) fn of(property: &str) -> Option<Op> {
        Some(match property {
            "load" => Op::Load,
            "store" => Op::Store,
            "add" => Op::Add,
            "sub" => Op::Sub,
            "and" => Op::And,
            "or" => Op::Or,
            "xor" => Op::Xor,
            "exchange" => Op::Exchange,
            "compareExchange" => Op::CompareExchange,
            _ => return None,
        })
    }

    /// Value operands after the receiver and the index.
    fn operands(self) -> usize {
        match self {
            Op::Load => 0,
            Op::CompareExchange => 2,
            _ => 1,
        }
    }

    fn rmw(self) -> Option<&'static str> {
        Some(match self {
            Op::Add => "add",
            Op::Sub => "sub",
            Op::And => "and",
            Op::Or => "or",
            Op::Xor => "xor",
            Op::Exchange => "xchg",
            _ => return None,
        })
    }
}

/// `Atomics.<op>(receiver, ...)` for one of the nine element operations:
/// its receiver expression. The callee shape is the one
/// `atomics::try_lower_atomics_static_call` lowers.
pub(crate) fn element_receiver(expr: &Expr) -> Option<&Expr> {
    let Expr::Call { callee, args, .. } = expr else {
        return None;
    };
    let Expr::PropertyGet {
        object, property, ..
    } = callee.as_ref()
    else {
        return None;
    };
    let global = matches!(object.as_ref(), Expr::PropertyGet { object, property, .. }
        if property == "Atomics" && matches!(object.as_ref(), Expr::GlobalGet(_)));
    let op = Op::of(property)?;
    (global && enabled() && args.len() >= 2 + op.operands())
        .then(|| args.first())
        .flatten()
}

/// On unless `PERRY_ATOMICS_INLINE` is `0`, `off` or `false`.
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_ATOMICS_INLINE").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

const KIND_BIGINT64: u8 = 9;
const KIND_BIGUINT64: u8 = 10;

/// The element kinds `Atomics` accepts (ValidateIntegerTypedArray): the
/// integer kinds, not Uint8Clamped, not the floats.
pub(crate) fn atomic_kind(kind: u8) -> bool {
    matches!(kind, 0..=5 | KIND_BIGINT64 | KIND_BIGUINT64)
}

/// The integer element kind a receiver's declaration names.
pub(crate) fn declared_kind(ctx: &FnCtx<'_>, receiver: &Expr) -> Option<u8> {
    if ctx.disable_buffer_fast_path {
        return None;
    }
    let kind = match receiver {
        Expr::LocalGet(id) => {
            crate::expr::ta_element_read::receiver_kind(ctx, receiver).or_else(|| {
                if ctx.reassigned_locals.contains(id)
                    || ctx.receiver_descriptors.contains_buffer_view(id)
                {
                    return None;
                }
                ctx.local_type_hint(id)
                    .or_else(|| ctx.module_global_proven_types.get(id))
                    .and_then(crate::expr::typed_element::type_kind)
            })
        }
        _ => crate::expr::typed_element::declared_kind(ctx, receiver),
    }?;
    atomic_kind(kind).then_some(kind)
}

/// The lane type and byte width of an atomic kind.
pub(crate) fn lane(kind: u8) -> (crate::types::LlvmType, u32) {
    match kind {
        0 | 1 => (I8, 1),
        2 | 3 => (I16, 2),
        4 | 5 => (I32, 4),
        _ => (I64, 8),
    }
}

fn is_bigint(kind: u8) -> bool {
    matches!(kind, KIND_BIGINT64 | KIND_BIGUINT64)
}

/// The previous lane value as the JavaScript value `Atomics` returns.
pub(crate) fn lane_value(blk: &mut crate::block::LlBlock, kind: u8, lane_reg: &str) -> String {
    match kind {
        0 => blk.sitofp(I8, lane_reg, DOUBLE),
        1 => blk.uitofp(I8, lane_reg, DOUBLE),
        2 => blk.sitofp(I16, lane_reg, DOUBLE),
        3 => blk.uitofp(I16, lane_reg, DOUBLE),
        4 => blk.sitofp(I32, lane_reg, DOUBLE),
        5 => blk.uitofp(I32, lane_reg, DOUBLE),
        _ => {
            let birth = if kind == KIND_BIGINT64 {
                "js_bigint_from_i64"
            } else {
                "js_bigint_from_u64"
            };
            let big = blk.call(I64, birth, &[(I64, lane_reg)]);
            crate::expr::nanbox_inline::nanbox_bigint_inline(blk, &big)
        }
    }
}

/// Admission of one value operand (step 3), accumulated into `ok`. Reads
/// nothing but the operand's own bits.
fn operand_ok(blk: &mut crate::block::LlBlock, kind: u8, value: &str, ok: &mut String) {
    let bits = blk.bitcast_double_to_i64(value);
    let admitted = if is_bigint(kind) {
        let tag = blk.and(
            I64,
            &bits,
            &crate::nanbox::i64_literal(crate::nanbox::TAG_MASK),
        );
        blk.icmp_eq(I64, &tag, crate::nanbox::BIGINT_TAG_I64)
    } else {
        // |v| < 2^63 (biased exponent below 1086): a finite Number whose
        // ToIntegerOrInfinity is `fptosi i64` and whose ToIntN / ToUintN is
        // its low bits. NaN, infinities, huge values and every NaN-boxed
        // value have a larger exponent field.
        let doubled = blk.shl(I64, &bits, "1");
        let exponent = blk.lshr(I64, &doubled, "53");
        blk.icmp_ult(I64, &exponent, "1086")
    };
    *ok = blk.and(I1, ok, &admitted);
}

/// An admitted operand's lane bits, and for a Number its
/// ToIntegerOrInfinity (what `Atomics.store` returns).
fn operand_lane(blk: &mut crate::block::LlBlock, kind: u8, value: &str) -> (String, String) {
    let (ty, _) = lane(kind);
    if is_bigint(kind) {
        // ToBigInt of a BigInt is the value itself; its low 64 bits in two's
        // complement are its first limb (`BigIntHeader::limbs[0]`), which
        // ToBigInt64 and ToBigUint64 share.
        let bits = blk.bitcast_double_to_i64(value);
        let raw = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        let limb = blk.add(I64, &raw, &BIGINT_LIMB0.to_string());
        let limb = blk.inttoptr(I64, &limb);
        return (blk.load(I64, &limb), value.to_string());
    }
    let wide = blk.fptosi(DOUBLE, value, I64);
    let integer = blk.sitofp(I64, &wide, DOUBLE);
    let lane_bits = if ty == I64 {
        wide
    } else {
        blk.trunc(I64, &wide, ty)
    };
    (lane_bits, integer)
}

/// The offset of a BigInt's first limb, after the limb count word.
const BIGINT_LIMB0: u32 = 8;

/// Emit `op` on the element `index` of the cell at `data` with the lane
/// width of `kind`; returns the raw previous lane (`None` for a store).
pub(crate) fn emit_access(
    blk: &mut crate::block::LlBlock,
    op: Op,
    kind: u8,
    ptr: &str,
    a: &str,
    b: &str,
) -> Option<String> {
    let (ty, align) = lane(kind);
    match op {
        Op::Load => Some(blk.load_atomic_seq_cst(ty, ptr, align)),
        Op::Store => {
            // GC_STORE_AUDIT(POINTER_FREE): an integer typed-array lane, never a managed pointer.
            blk.emit_raw(format!(
                "store atomic {ty} {a}, ptr {ptr} seq_cst, align {align}"
            ));
            None
        }
        Op::CompareExchange => {
            let pair = blk.fresh_reg();
            blk.emit_raw(format!(
                "{pair} = cmpxchg ptr {ptr}, {ty} {a}, {ty} {b} seq_cst seq_cst, align {align}"
            ));
            let previous = blk.fresh_reg();
            blk.emit_raw(format!(
                "{previous} = extractvalue {{ {ty}, i1 }} {pair}, 0"
            ));
            Some(previous)
        }
        _ => {
            let previous = blk.fresh_reg();
            let name = op.rmw().expect("read-modify-write op");
            blk.emit_raw(format!(
                "{previous} = atomicrmw {name} ptr {ptr}, {ty} {a} seq_cst, align {align}"
            ));
            Some(previous)
        }
    }
}

/// The inline arm of `Atomics.<property>(args)` with the evaluated arguments
/// `lowered`, or `None` when this site keeps the runtime call alone.
/// `slow` emits that call in the current block and returns its value.
pub(crate) fn try_emit(
    ctx: &mut FnCtx<'_>,
    property: &str,
    args: &[Expr],
    lowered: &[String],
    slow: &mut dyn FnMut(&mut FnCtx<'_>) -> String,
) -> Option<String> {
    let op = Op::of(property)?;
    if !enabled() || args.len() < 2 + op.operands() {
        return None;
    }
    let kind = declared_kind(ctx, &args[0])?;
    Some(emit(ctx, op, kind, args, lowered, slow, Lane::Number))
}

/// What the inline arm and the runtime arm of [`emit`] merge.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lane {
    /// The call's JavaScript value.
    Number,
    /// ToInt32 of the call's value (`Atomics.load` only, R-ATOMICS-I32).
    Int32,
}

fn emit(
    ctx: &mut FnCtx<'_>,
    op: Op,
    kind: u8,
    args: &[Expr],
    lowered: &[String],
    slow: &mut dyn FnMut(&mut FnCtx<'_>) -> String,
    want: Lane,
) -> String {
    let (_, align) = lane(kind);
    let slow_idx = ctx.new_cold_block("atomics.slow");
    let slow_l = ctx.block_label(slow_idx);
    let done_idx = ctx.new_block("atomics.done");
    let done_l = ctx.block_label(done_idx);
    let brands = [crate::expr::byte_cell::brand_for_kind(kind)];
    let access = if op == Op::Load {
        crate::expr::byte_cell::resolve_read(
            ctx,
            &args[0],
            &lowered[0],
            &brands,
            Owners::MaybeShared,
            &slow_l,
        )
    } else {
        crate::expr::byte_cell::resolve_indexed_write(
            ctx,
            &args[0],
            &lowered[0],
            &brands,
            Owners::MaybeShared,
            &slow_l,
        )
    };
    let blk = ctx.block();
    // ValidateAtomicAccess: an integral Number index below the live length.
    let index = blk.fptosi(DOUBLE, &lowered[1], I32);
    let index = blk.freeze(I32, &index);
    let back = blk.sitofp(I32, &index, DOUBLE);
    let exact = blk.fcmp("oeq", &back, &lowered[1]);
    let within = blk.icmp_ult(I32, &index, &access.len);
    let mut ok = blk.and(I1, &exact, &within);
    for value in &lowered[2..2 + op.operands()] {
        operand_ok(blk, kind, value, &mut ok);
    }
    let shift = align.trailing_zeros();
    let wide = blk.zext(I32, &index, I64);
    let offset = blk.shl(I64, &wide, &shift.to_string());
    let address = blk.add(I64, &access.data, &offset);
    if align > 1 {
        // Step 4: `ldar`/`stlr`/`cas` fault on a misaligned address. Every
        // owner store starts 8-aligned and a view's offset is a multiple of
        // its element size, but a host-supplied backing promises neither.
        let low = blk.and(I64, &address, &(align - 1).to_string());
        let aligned = blk.icmp_eq(I64, &low, "0");
        ok = blk.and(I1, &ok, &aligned);
    }
    let fast_idx = ctx.new_block("atomics.inline");
    let fast_l = ctx.block_label(fast_idx);
    ctx.block().cond_br(&ok, &fast_l, &slow_l);
    ctx.current_block = fast_idx;
    let blk = ctx.block();
    let operands: Vec<(String, String)> = lowered[2..2 + op.operands()]
        .iter()
        .map(|value| operand_lane(blk, kind, value))
        .collect();
    let a = operands.first().map(|o| o.0.clone()).unwrap_or_default();
    let b = operands.get(1).map(|o| o.0.clone()).unwrap_or_default();
    let ptr = blk.inttoptr(I64, &address);
    let previous = emit_access(blk, op, kind, &ptr, &a, &b);
    let fast = match (previous, want) {
        (Some(lane_reg), Lane::Int32) => lane_i32(ctx.block(), kind, &lane_reg),
        (Some(lane_reg), Lane::Number) => lane_value(ctx.block(), kind, &lane_reg),
        // `Atomics.store` returns ToIntegerOrInfinity(v) (+0 for -0), or
        // the BigInt itself.
        (None, _) => operands[0].1.clone(),
    };
    let fast_end = ctx.block().label.clone();
    ctx.block().br(&done_l);
    ctx.current_block = slow_idx;
    let mut slow_value = slow(ctx);
    if want == Lane::Int32 {
        // The runtime entry returns a Number, or a BigInt when the receiver
        // is a BigInt64Array / BigUint64Array. `-0 + v` is `v` for a Number;
        // for a BigInt it throws the TypeError the consuming operator would
        // (`js_dynamic_add`: a BigInt mixed with a Number).
        let minus_zero = crate::nanbox::double_literal(-0.0);
        let number = ctx.block().call(
            DOUBLE,
            "js_dynamic_add",
            &[(DOUBLE, &minus_zero), (DOUBLE, &slow_value)],
        );
        slow_value = ctx.toint32_wrap(&number);
    }
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&done_l);
    ctx.current_block = done_idx;
    let ty = match want {
        Lane::Number => DOUBLE,
        Lane::Int32 => I32,
    };
    ctx.block()
        .phi(ty, &[(&fast, &fast_end), (&slow_value, &slow_end)])
}

/// An integer lane as its ToInt32: the 8- and 16-bit lanes extended by
/// their signedness, a 32-bit lane as its bits.
fn lane_i32(blk: &mut crate::block::LlBlock, kind: u8, lane_reg: &str) -> String {
    match kind {
        0 => blk.sext(I8, lane_reg, I32),
        1 => blk.zext(I8, lane_reg, I32),
        2 => blk.sext(I16, lane_reg, I32),
        3 => blk.zext(I16, lane_reg, I32),
        _ => lane_reg.to_string(),
    }
}

/// On unless `PERRY_ATOMICS_I32` is `0`, `off` or `false`.
fn i32_leaf_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_ATOMICS_I32").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// R-ATOMICS-I32: `Atomics.load(r, i)` (the bare static call, or the
/// intrinsic arm of its namespace pair where the facts pick that arm) whose
/// receiver is declared a non-BigInt integer typed array: its arguments.
///
/// Such a call returns an integer Number with |v| < 2^32 (any integer
/// element kind: ECMA-262 25.4.3.1 ValidateIntegerTypedArray admits no
/// float kind, and RawBytesToNumeric of an integer kind is an integer of
/// the kind's range), throws, or, when the live receiver is a BigInt64Array
/// or BigUint64Array despite its declaration, returns a BigInt. A ToInt32
/// chain may take it as a 32-bit leaf ([`lower_load_i32`]) where the
/// consuming operator runs right after it, so the BigInt's TypeError
/// (thrown where the leaf is evaluated) is the operator's.
pub(crate) fn load_leaf<'e>(ctx: &FnCtx<'_>, e: &'e Expr) -> Option<&'e [Expr]> {
    if !i32_leaf_enabled() {
        return None;
    }
    let args = load_call(ctx, e)?;
    declared_kind(ctx, &args[0]).filter(|k| !is_bigint(*k))?;
    Some(args)
}

/// `Atomics.load(...)` as this lowering emits it: the bare static call, or
/// a namespace pair the guard lowers as its intrinsic arm alone
/// (`builtin_proto::lower_namespace_guard`, MATHC1, where the facts prove
/// the generic call reads the original member). Its arguments, at least two.
fn load_call<'e>(ctx: &FnCtx<'_>, e: &'e Expr) -> Option<&'e [Expr]> {
    let call = match e {
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            let Expr::NamespacePatched(ns) = condition.as_ref() else {
                return None;
            };
            let callee = perry_hir::namespace_pairs::pair_callee(ns, then_expr)?;
            if ns != "Atomics"
                || !ctx.wpfacts.namespace_pair_arms.get()
                || !crate::builtin_proto::native_member_proven(ctx, callee)
            {
                return None;
            }
            else_expr.as_ref()
        }
        _ => e,
    };
    element_receiver(call)?;
    let Expr::Call { callee, args, .. } = call else {
        return None;
    };
    matches!(callee.as_ref(), Expr::PropertyGet { property, .. } if property == "load")
        .then_some(args.as_slice())
}

/// On unless `PERRY_ATOMICS_REGION` is `0`, `off` or `false`.
fn region_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_ATOMICS_REGION").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// R-ATOMICS-REGION: `Atomics.load(r, i)` with exactly its two arguments
/// ([`load_call`]): the receiver and the index, for the indexed-owner
/// region (`stmt/indexed_owner_loop.rs`). There it is the element read
/// `r[i]` as a `seq_cst` load: the region proves at entry what the inline
/// arm tests per call (an integer-kind owner or fixed-length view whose
/// live length bounds every integer index the loop forms), and for such a
/// receiver and index `Atomics.load` is ValidateIntegerTypedArray,
/// ValidateAtomicAccess (the identity on the index) and a SeqCst
/// GetValueFromBuffer: the element's value.
pub(crate) fn region_load<'e>(ctx: &FnCtx<'_>, e: &'e Expr) -> Option<(&'e Expr, &'e Expr)> {
    if !enabled() || !region_enabled() {
        return None;
    }
    match load_call(ctx, e)? {
        [receiver, index] => Some((receiver, index)),
        _ => None,
    }
}

/// The i32 of a [`load_leaf`] call: ToInt32 of its value, the lane itself on
/// the inline arm. Every argument is evaluated, in order, as the call does.
pub(crate) fn lower_load_i32(ctx: &mut FnCtx<'_>, args: &[Expr]) -> anyhow::Result<String> {
    let kind = declared_kind(ctx, &args[0])
        .filter(|k| !is_bigint(*k))
        .expect("load_leaf admitted the receiver");
    let (lowered_all, group) = super::lower_call_args_rooted(ctx, args)?;
    let lowered: Vec<String> = lowered_all.iter().take(2).cloned().collect();
    let mut runtime =
        |ctx: &mut FnCtx<'_>| super::atomics::runtime_call(ctx, "js_atomics_load", &lowered);
    let value = emit(
        ctx,
        Op::Load,
        kind,
        args,
        &lowered,
        &mut runtime,
        Lane::Int32,
    );
    group.release(ctx);
    Ok(value)
}
