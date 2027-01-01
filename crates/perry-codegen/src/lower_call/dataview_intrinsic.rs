//! DataView accessor method calls: `dv.getUint32(off, le)`, `dv.setFloat64(off, v)`.
//!
//! #6386: a call of the `get*`/`set*` family on a receiver whose static type
//! is `DataView` (or is unknown) lowers to one `js_data_view_{get,set}_direct`
//! call carrying the pre-resolved element-kind code. That runtime entry
//! re-checks the receiver (a variable whose static type was violated at run
//! time, a shadowed method, exotica) and falls back to the generic dispatcher.
//!
//! DVINLINE1/2: the access is inline where the receiver is selected as a
//! DataView, the same contract typed arrays have ("types pick the lowering,
//! the header proves it"): the receiver's declared type names `DataView`
//! (alone or beside `null`/`undefined`), or the whole-program facts prove the
//! site (`native_member_proven`: every receiver value is a DataView birth, no
//! receiver owns the key and no write reaches it on `%DataView.prototype%`,
//! wpfacts `NativeFamily::DataView`). The selection is never trusted: the
//! value's own cell admits it, in O(1), at every access, with no call:
//!
//! 1. the receiver is a heap pointer whose header names exactly a DataView
//!    view (`byte_cell::resolve`; the type compare also rejects a
//!    length-tracking view), whose owner is a plain ArrayBuffer: neither
//!    resizable nor detached, neither shared nor a native arena. `null`,
//!    `undefined` and every other value fail it;
//! 2. (declared sites) the view's link word is its owner, i.e. it has no
//!    property bag: no own `getUint32` and no recorded `[[Prototype]]`; and
//!    `%DataView.prototype%` carries no shadow bit (its agent slot
//!    `INTRINSIC_DATA_VIEW_PROTO`: never written, defined, deleted or relinked
//!    by the program, the runtime's `data_view_prototype_unwritten`). A
//!    facts-proven site needs neither: the facts say no receiver owns the key
//!    and no write reaches the member;
//! 3. the offset is an exact integer `i` in `[0, 2^31)` with
//!    `i + size <= byteLength` (the view's length word: exact for a view over
//!    a fixed-length, attached buffer, which step 1 established). `ToIndex`
//!    of such a Number is the Number itself;
//! 4. `littleEndian` is a literal, absent, or a Boolean / `undefined` at run
//!    time (ToBoolean without a call);
//! 5. (set) the value is a plain Number: ToNumber has no side effect, and an
//!    integer kind's ToIntN is the low bits of `fptosi` for `|v| < 2^63`.
//!
//! Then the bytes are read or written unaligned, byte-swapped for the
//! non-native order. Every other case (out of bounds, a non-index offset, a
//! detached, resized or shared buffer, a bagged or non-DataView receiver, a
//! value needing ToNumber/ToBigInt, the BigInt and Float16 kinds) takes the
//! runtime entry with the operands already evaluated: each operand is
//! evaluated exactly once on every path, and the entry performs the complete
//! GetViewValue / SetViewValue in spec order (the RangeError and TypeError
//! texts are its own). No call or safepoint lies between the cell loads and
//! the access, so a moving collection cannot invalidate the data pointer; the
//! loads are plain loads that LLVM may hoist where nothing can write them.
//!
//! Order at a nullish receiver (NULLDV): the member read of `null` or
//! `undefined` throws the TypeError (7.3.2 GetV, 7.1.18 ToObject) before the
//! arguments are evaluated (13.3.6.1 EvaluateCall). When an argument may run
//! code or throw ([`inert_operand`] fails), the receiver is tested right after
//! it is evaluated. A receiver not proven gets the lookup of the member
//! ([`read_first`]); at a proven one `null`/`undefined` takes a cold block that calls the
//! runtime entry with `undefined` operands, whose fallback performs that
//! member read and throws node's message, then `unreachable`. When every
//! argument is inert, evaluating them first is not observable and the entry
//! (or the cell test) throws the same TypeError after them. Each selection
//! (declared, facts-proven, or the plain entry) has the same order.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::expr::byte_cell::Owners;
use crate::lower_call::property_get::read_first;
use crate::types::{DOUBLE, F32, I1, I8, I16, I32, I64};

/// The offset of a BigInt's first limb (`BigIntHeader::limbs[0]`, after the
/// limb count word); every BigInt holds it inline.
const BIGINT_LIMB0: u32 = 8;

/// The DataView view brand (`GC_TYPE_BUFFER_DATA_VIEW`, without the view bit).
pub(crate) const DATA_VIEW_BRAND: u8 = crate::runtime_abi::GC_TYPE_BUFFER_DATA_VIEW;

/// Classify a DataView accessor method name: `Some((is_set, kind_code))` for
/// the `get*`/`set*` numeric family. `kind_code` is the ABI contract with
/// `DataViewKind` in `perry-runtime/src/buffer/dataview.rs` (`repr(i32)`
/// discriminants) — keep the two in sync.
fn classify_data_view_accessor(method: &str) -> Option<(bool, i32)> {
    let (is_set, suffix) = if let Some(s) = method.strip_prefix("get") {
        (false, s)
    } else {
        let s = method.strip_prefix("set")?;
        (true, s)
    };
    let kind_code = match suffix {
        "Int8" => 0,
        "Uint8" => 1,
        "Int16" => 2,
        "Uint16" => 3,
        "Int32" => 4,
        "Uint32" => 5,
        "Float32" => 6,
        "Float64" => 7,
        "BigInt64" => 8,
        "BigUint64" => 9,
        "Float16" => 10,
        _ => return None,
    };
    Some((is_set, kind_code))
}

/// The byte width of an inline kind; `None` for Float16, which rounds
/// through the runtime's binary16 helpers. BigInt64/BigUint64 are inline
/// unless [`bigint_inline`] is off: a get boxes the loaded word into a new
/// BigInt, a set of a BigInt value stores its low 64 bits.
fn inline_width(kind_code: i32) -> Option<u32> {
    match kind_code {
        0 | 1 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        7 => Some(8),
        8 | 9 if bigint_inline() => Some(8),
        _ => None,
    }
}

/// `PERRY_DV_BIGINT=0` keeps `get/setBigInt64` and `get/setBigUint64` on the
/// runtime entry.
fn bigint_inline() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_DV_BIGINT"))
}

fn lane_type(width: u32) -> crate::types::LlvmType {
    match width {
        1 => I8,
        2 => I16,
        4 => I32,
        _ => I64,
    }
}

/// The byte order the `littleEndian` operand selects, where it is static:
/// absent or a `false` literal is big-endian, a `true` literal little-endian.
fn static_little(args: &[Expr], index: usize) -> Option<bool> {
    match args.get(index) {
        None => Some(false),
        Some(Expr::Bool(b)) => Some(*b),
        Some(Expr::Undefined) => Some(false),
        _ => None,
    }
}

/// How a site lowers: the runtime entry alone, the inline arm behind the
/// declared receiver's full admission (step 2 included), or the inline arm
/// at a facts-proven site (step 2 dropped).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Admission {
    Declared,
    Proven,
}

/// R-DV-LANE: `PERRY_DV_LANE=0` (`off`, `false`) restores the lowering
/// without the lane note and without the ToInt32 operand leaf.
pub(crate) fn lane_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_DV_LANE"))
}

/// R-DV-LANE: `e` is `dv.getInt8/Uint8/Int16/Uint16/Int32/Uint32(..)` at a
/// facts-proven site ([`Admission::Proven`]: every receiver is a DataView
/// birth and the member is the intrinsic). Such a call returns an integer
/// Number of the element type's range or throws (ECMA-262 25.3.1.5
/// GetViewValue step 13, 25.1.3.17 RawBytesToNumeric), whichever lowering
/// takes it: ToNumeric of it is the identity and its ToInt32 (7.1.6) is its
/// low 32 bits. `Some(bits)`: the value `v` satisfies `|v| < 2^bits`.
pub(crate) fn int_read_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    if !lane_enabled() {
        return None;
    }
    let Expr::Call { callee, .. } = e else {
        return None;
    };
    let Expr::PropertyGet { property, .. } = callee.as_ref() else {
        return None;
    };
    let (false, kind_code @ 0..=5) = classify_data_view_accessor(property)? else {
        return None;
    };
    if !crate::builtin_proto::native_member_proven(ctx, callee) {
        return None;
    }
    inline_width(kind_code).map(|bytes| bytes * 8)
}

/// Does the receiver's declared type name `DataView` (alone, or beside
/// `null` / `undefined`)? Only a selector: the cell test decides.
pub(crate) fn declared_data_view(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    if crate::type_analysis::receiver_class_name(ctx, object).as_deref() == Some("DataView") {
        return true;
    }
    let Expr::LocalGet(id) = object else {
        return false;
    };
    // The annotation only selects the checked arm (even for a reassigned
    // binding): the cell test admits the live value at every access.
    let members = match ctx.local_type_hint(id) {
        Some(perry_hir::types::Type::Named(n)) => return n == "DataView",
        Some(perry_hir::types::Type::Union(members)) => members,
        _ => return false,
    };
    let mut named = false;
    for member in members {
        match member {
            perry_hir::types::Type::Named(n) if n == "DataView" => named = true,
            perry_hir::types::Type::Null | perry_hir::types::Type::Void => {}
            _ => return false,
        }
    }
    named
}

/// An accessor call of a DataView binding with a static byte order, of a
/// Number kind with an inline lane.
pub(crate) struct ViewAccess<'a> {
    pub receiver: u32,
    pub offset: &'a Expr,
    /// The stored value; `None` for a get.
    pub value: Option<&'a Expr>,
    /// The element-kind code (0 Int8 to 7 Float64).
    pub kind: i32,
    /// The bytes the access touches.
    pub width: u32,
    pub little: bool,
    callee: &'a Expr,
}

impl ViewAccess<'_> {
    /// The facts or the declared type name the receiver a DataView. A
    /// selector, as for the inline arm: the live cell decides.
    pub(crate) fn selected(&self, ctx: &FnCtx<'_>) -> bool {
        declared_data_view(ctx, &Expr::LocalGet(self.receiver))
            || crate::builtin_proto::native_member_proven(ctx, self.callee)
    }
}

/// `e` as a [`ViewAccess`], from its shape alone.
pub(crate) fn view_access(e: &Expr) -> Option<ViewAccess<'_>> {
    let Expr::Call { callee, args, .. } = e else {
        return None;
    };
    let Expr::PropertyGet {
        object, property, ..
    } = callee.as_ref()
    else {
        return None;
    };
    let Expr::LocalGet(receiver) = object.as_ref() else {
        return None;
    };
    let (is_set, kind @ 0..=7) = classify_data_view_accessor(property)? else {
        return None;
    };
    let order = if is_set { 2 } else { 1 };
    if args.len() < order || args.len() > order + 1 {
        return None;
    }
    Some(ViewAccess {
        receiver: *receiver,
        offset: &args[0],
        value: is_set.then(|| &args[1]),
        kind,
        width: inline_width(kind)?,
        little: static_little(args, order)?,
        callee,
    })
}

/// Try to lower `object.<property>(args)` as a DataView accessor call.
/// Returns `Ok(None)` when the method/arity doesn't match the direct form —
/// the generic dispatch path then handles it (missing REQUIRED arguments stay
/// on the generic path so its argument-defaulting behavior is preserved
/// exactly; extra arguments beyond the accessor's arity likewise).
pub(super) fn try_emit_data_view_accessor(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    object: &Expr,
    property: &str,
    args: &[Expr],
    call_byte_offset: u32,
) -> Result<Option<String>> {
    let Some((is_set, kind_code)) = classify_data_view_accessor(property) else {
        return Ok(None);
    };
    let (min_args, max_args) = if is_set { (2, 3) } else { (1, 2) };
    if args.len() < min_args || args.len() > max_args {
        return Ok(None);
    }
    // Decided before any operand is emitted: the inline arm and the runtime
    // entry share the one evaluation of the operands below.
    let admission = if ctx.disable_buffer_fast_path || inline_width(kind_code).is_none() {
        None
    } else if crate::builtin_proto::native_member_proven(ctx, callee) {
        Some(Admission::Proven)
    } else if declared_data_view(ctx, object) {
        Some(Admission::Declared)
    } else {
        None
    };
    let inline = admission.and_then(|a| inline_width(kind_code).map(|w| (w, a)));
    let access = |ctx: &mut FnCtx<'_>, recv: &str, lowered: &[String], argc: usize| {
        let little_index = if is_set { 2 } else { 1 };
        match inline {
            Some((width, admission)) => {
                let little = static_little(args, little_index);
                let proof = crate::expr::u8_buffer_read::byte_view_param_for(
                    ctx,
                    object,
                    recv,
                    &[DATA_VIEW_BRAND],
                    Owners::Unshared,
                );
                emit_inline(
                    ctx,
                    proof.as_ref(),
                    recv,
                    lowered,
                    DataViewOp {
                        is_set,
                        kind_code,
                        width,
                        admission,
                        little,
                        argc,
                        call_byte_offset,
                    },
                )
            }
            None => emit_direct_call(
                ctx,
                recv,
                lowered,
                is_set,
                kind_code,
                argc,
                call_byte_offset,
            ),
        }
    };
    // The entries read the member after the arguments. A facts-proven member
    // is never replaced.
    if read_first::needed(ctx, args) && !crate::builtin_proto::native_member_proven(ctx, callee) {
        let call = read_first::Call {
            object,
            property,
            args,
            byte_offset: call_byte_offset,
        };
        let argc = args.len() | crate::runtime_abi::DATA_VIEW_LOOKED_UP as usize;
        return read_first::lower(ctx, call, emit_builtin_view, |ctx, recv, lowered| {
            access(ctx, recv, lowered, argc)
        })
        .map(Some);
    }
    // #11789 sweep: the receiver is held across every argument and each
    // argument across the ones after it. A nullish receiver throws before an
    // argument that can run code (module docs, "Order").
    let receiver_first = !args.iter().all(|a| inert_operand(ctx, a));
    let mut nullish_test = |ctx: &mut FnCtx<'_>, recv: &str| {
        emit_nullish_receiver_throw(ctx, recv, is_set, kind_code, args.len(), call_byte_offset);
    };
    let check: crate::lower_call::OperandCheck<'_> = if receiver_first {
        Some(&mut nullish_test)
    } else {
        None
    };
    let (recv, lowered, group) = super::lower_operands_rooted_checked(ctx, object, args, check)?;
    if crate::builtin_proto::native_member_proven(ctx, callee) {
        crate::verify_facts::builtin_method(ctx, &recv, property);
    }
    let result = access(ctx, &recv, &lowered, args.len());
    group.release(ctx);
    Ok(Some(result))
}

/// `i1`: `recv` is a DataView with no property bag (its own properties and its
/// `[[Prototype]]` live there) and `DataView.prototype` is as it was born.
fn emit_builtin_view(ctx: &mut FnCtx<'_>, recv: &str) -> String {
    use crate::expr::receiver_range::{emit_field_ptr, emit_fused_receiver_test};
    let word = crate::expr::agent_ptr::emit_intrinsic_shadow_word(
        ctx,
        crate::runtime_abi::INTRINSIC_DATA_VIEW_PROTO,
    );
    let blk = ctx.block();
    let pristine = crate::proto_constants::emit_word_unshadowed(blk, &word);
    let bits = blk.bitcast_double_to_i64(recv);
    let fused = emit_fused_receiver_test(blk, &bits);
    let ask = blk.and(I1, &fused.is_object_pointer, &pristine);
    let [kind_idx, link_idx, join_idx] =
        ["dv.kind", "dv.link", "dv.builtin"].map(|name| ctx.new_block(name));
    let [kind_l, link_l, join_l] = [kind_idx, link_idx, join_idx].map(|i| ctx.block_label(i));
    let start = ctx.block().label.clone();
    ctx.block().cond_br(&ask, &kind_l, &join_l);
    ctx.current_block = kind_idx;
    let blk = ctx.block();
    let kind_ptr = emit_field_ptr(blk, &fused.biased, -8);
    let kind = blk.load(I8, &kind_ptr);
    let brand = DATA_VIEW_BRAND | crate::runtime_abi::BYTES_TYPE_VIEW;
    let view = blk.icmp_eq(I8, &kind, &brand.to_string());
    blk.cond_br(&view, &link_l, &join_l);
    ctx.current_block = link_idx;
    let blk = ctx.block();
    let link_ptr = emit_field_ptr(blk, &fused.biased, crate::runtime_abi::BYTES_LINK as i64);
    let link = blk.load(I64, &link_ptr);
    let linked = crate::expr::byte_cell::header_word(blk, &link);
    let linked_type = blk.and(I64, &linked, "255");
    let bagged = crate::target_layout::emit_object_has_meta_word(blk, I64, &linked_type);
    let unbagged = blk.xor(I1, &bagged, "true");
    blk.br(&join_l);
    ctx.current_block = join_idx;
    ctx.block().phi(
        I1,
        &[
            ("false", start.as_str()),
            ("false", kind_l.as_str()),
            (&unbagged, &link_l),
        ],
    )
}

/// An operand whose evaluation runs no code and cannot throw, so evaluating
/// it before a nullish receiver's TypeError is not observable: a literal, a
/// read of a local that is never in its temporal dead zone (no box, capture,
/// module binding or TDZ-seeded scope slot), and arithmetic, bitwise and
/// logical-not operators over such operands when both are proven Numbers (no
/// ToPrimitive, no BigInt mix). Converting the value (ToIndex, ToBoolean,
/// ToNumber) is GetViewValue's / SetViewValue's work after the receiver test.
pub(crate) fn inert_operand(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    use perry_hir::{BinaryOp, UnaryOp};
    let numeric = |e: &Expr| inert_operand(ctx, e) && crate::type_analysis::is_numeric_expr(ctx, e);
    match e {
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::String(_) => true,
        Expr::LocalGet(id) => {
            !ctx.boxed_vars.contains(id)
                && !ctx.closure_captures.contains_key(id)
                && !ctx.module_globals.contains_key(id)
                && !ctx.tdz_boxes.contains(id)
                && !ctx.strings.tdz_binding_names.contains_key(id)
                && crate::scope_env::access::slot(ctx, *id).is_none_or(|s| !s.tdz)
        }
        Expr::Binary {
            op:
                BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::Div
                | BinaryOp::Mod
                | BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::Shl
                | BinaryOp::Shr
                | BinaryOp::UShr,
            left,
            right,
            ..
        } => numeric(left) && numeric(right),
        Expr::Unary {
            op: UnaryOp::Neg | UnaryOp::Pos | UnaryOp::BitNot,
            operand,
            ..
        } => numeric(operand),
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
            ..
        } => inert_operand(ctx, operand),
        _ => false,
    }
}

/// The receiver test of the module docs' "Order": `null`/`undefined` calls
/// the runtime entry with `undefined` operands, whose fallback's member read
/// throws the TypeError; the block never continues.
fn emit_nullish_receiver_throw(
    ctx: &mut FnCtx<'_>,
    recv: &str,
    is_set: bool,
    kind_code: i32,
    argc: usize,
    call_byte_offset: u32,
) {
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(recv);
    let is_null = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_NULL_I64);
    let is_undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let nullish = blk.or(I1, &is_null, &is_undef);
    let throw_b = ctx.new_block("dv.nullish");
    let cont = ctx.new_block("dv.recv");
    let throw_l = ctx.block_label(throw_b);
    let cont_l = ctx.block_label(cont);
    ctx.block().cond_br(&nullish, &throw_l, &cont_l);
    ctx.current_block = throw_b;
    let undef = ctx
        .block()
        .bitcast_i64_to_double(crate::nanbox::TAG_UNDEFINED_I64);
    let operands = vec![undef; argc];
    emit_direct_call(
        ctx,
        recv,
        &operands,
        is_set,
        kind_code,
        argc,
        call_byte_offset,
    );
    ctx.block().unreachable();
    ctx.current_block = cont;
}

/// The runtime entry `js_data_view_{get,set}_direct` on the evaluated
/// operands.
fn emit_direct_call(
    ctx: &mut FnCtx<'_>,
    recv: &str,
    lowered: &[String],
    is_set: bool,
    kind_code: i32,
    argc: usize,
    call_byte_offset: u32,
) -> String {
    // Absent littleEndian lowers to undefined — the runtime evaluates its
    // truthiness exactly like the generic path's `truthy(args[2])`.
    let undef = ctx
        .block()
        .bitcast_i64_to_double(crate::nanbox::TAG_UNDEFINED_I64);
    // The accessors can throw (RangeError on an out-of-bounds offset, the
    // offset's `valueOf`) — record the call location for the error message.
    crate::expr::calls::emit_call_location_at(ctx, call_byte_offset);
    let argc = argc.to_string();
    let kind = kind_code.to_string();
    let blk = ctx.block();
    if is_set {
        let little = lowered.get(2).unwrap_or(&undef);
        blk.call(
            DOUBLE,
            "js_data_view_set_direct",
            &[
                (DOUBLE, recv),
                (DOUBLE, &lowered[0]),
                (DOUBLE, &lowered[1]),
                (DOUBLE, little),
                (I32, &kind),
                (I32, &argc),
            ],
        )
    } else {
        let little = lowered.get(1).unwrap_or(&undef);
        blk.call(
            DOUBLE,
            "js_data_view_get_direct",
            &[
                (DOUBLE, recv),
                (DOUBLE, &lowered[0]),
                (DOUBLE, little),
                (I32, &kind),
                (I32, &argc),
            ],
        )
    }
}

/// The DataView method that is called.
struct DataViewOp {
    is_set: bool,
    kind_code: i32,
    width: u32,
    admission: Admission,
    little: Option<bool>,
    argc: usize,
    call_byte_offset: u32,
}

/// Steps 1 to 5 of the module docs, the access, and the runtime entry on
/// every miss. `little`: the static byte order, or `None` to test the
/// operand at run time.
fn emit_inline(
    ctx: &mut FnCtx<'_>,
    proof: Option<&crate::collectors::ByteViewParamAccess>,
    recv: &str,
    lowered: &[String],
    DataViewOp {
        is_set,
        kind_code,
        width,
        admission,
        little,
        argc,
        call_byte_offset,
    }: DataViewOp,
) -> String {
    // An integer read at a facts-proven site merges its lane as an i32 and
    // converts once after the merge (`int_merge` below).
    let int_merge = !is_set && kind_code <= 5 && admission == Admission::Proven;
    let slow = ctx.new_cold_block("dv.slow");
    let access_b = ctx.new_block("dv.access");
    let done = ctx.new_block("dv.done");
    let slow_l = ctx.block_label(slow);
    let access_l = ctx.block_label(access_b);
    let done_l = ctx.block_label(done);

    let (cell, unbagged) = admit_cell(ctx, proof, recv, admission == Admission::Declared, &slow_l);
    let blk = ctx.block();
    // Step 3: an exact integer offset in [0, 2^31) with offset + width <= length.
    let key = &lowered[0];
    let (exact, non_negative, index) = match blk.exact_double_source(key) {
        // The key is `sitofp` of an exact i64 (an integer chain, an
        // i64-slot local): an offset iff `0 <= k < 2^31`, one unsigned
        // compare, and no conversion back.
        Some(k) => {
            let in_range = blk.icmp_ult(I64, &k, "2147483648");
            (String::from("true"), in_range, k)
        }
        None => {
            let converted = blk.fptosi(DOUBLE, key, I32);
            // Out of range or NaN, `fptosi` is poison; frozen, it is some
            // i32 that cannot convert back to the key, so the round trip
            // rejects it.
            let index = blk.freeze(I32, &converted);
            let back = blk.sitofp(I32, &index, DOUBLE);
            let exact = blk.fcmp("oeq", &back, key);
            let non_negative = blk.icmp_sge(I32, &index, "0");
            (exact, non_negative, blk.zext(I32, &index, I64))
        }
    };
    let end = blk.add(I64, &index, &width.to_string());
    let len = blk.zext(I32, &cell.len, I64);
    let in_bounds = blk.icmp_ule(I64, &end, &len);
    let mut ok = blk.and(I1, &unbagged, &exact);
    ok = blk.and(I1, &ok, &non_negative);
    ok = blk.and(I1, &ok, &in_bounds);
    // Step 4: the byte order.
    let little_index = if is_set { 2 } else { 1 };
    let dynamic_little = match little {
        Some(_) => None,
        None => {
            let bits = blk.bitcast_double_to_i64(&lowered[little_index]);
            let is_true = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
            let is_false = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_FALSE_I64);
            let is_undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
            let known = blk.or(I1, &is_true, &is_false);
            let known = blk.or(I1, &known, &is_undef);
            ok = blk.and(I1, &ok, &known);
            Some(is_true)
        }
    };
    // Step 5: a plain Number value, or a BigInt for the BigInt kinds (their
    // ToBigInt is the value itself, with no side effect).
    if is_set {
        let bits = blk.bitcast_double_to_i64(&lowered[1]);
        let number = if kind_code >= 8 {
            let tag = blk.and(
                I64,
                &bits,
                &crate::nanbox::i64_literal(crate::nanbox::TAG_MASK),
            );
            blk.icmp_eq(I64, &tag, crate::nanbox::BIGINT_TAG_I64)
        } else if kind_code <= 5 {
            // |v| < 2^63 (biased exponent below 1086): a finite Number whose
            // ToIntN is the low bits of `fptosi i64`. NaN, infinities, huge
            // values and every NaN-boxed value have a larger exponent field.
            let doubled = blk.shl(I64, &bits, "1");
            let exponent = blk.lshr(I64, &doubled, "53");
            blk.icmp_ult(I64, &exponent, "1086")
        } else {
            crate::codegen::emit_plain_number_bits_test(blk, &bits)
        };
        ok = blk.and(I1, &ok, &number);
    }
    blk.cond_br(&ok, &access_l, &slow_l);

    ctx.current_block = access_b;
    let blk = ctx.block();
    let addr = blk.add(I64, &cell.data, &index);
    let ptr = blk.inttoptr(I64, &addr);
    let ty = lane_type(width);
    let native_little = cfg!(target_endian = "little");
    // Raw lane bits <-> the requested order: swap when it differs from the
    // target's. A dynamic order selects between the two.
    let to_order = |blk: &mut crate::block::LlBlock, raw: &str| -> String {
        if width == 1 {
            return raw.to_string();
        }
        let intrinsic = format!("llvm.bswap.i{}", width * 8);
        match (little, &dynamic_little) {
            (Some(l), _) if l == native_little => raw.to_string(),
            (Some(_), _) => blk.call(ty, &intrinsic, &[(ty, raw)]),
            (None, Some(is_little)) => {
                let swapped = blk.call(ty, &intrinsic, &[(ty, raw)]);
                let (when_little, when_big) = if native_little {
                    (raw.to_string(), swapped)
                } else {
                    (swapped, raw.to_string())
                };
                blk.select(I1, is_little, ty, &when_little, &when_big)
            }
            (None, None) => unreachable!("a dynamic order has its test"),
        }
    };
    let fast = if is_set {
        let value = &lowered[1];
        let raw = match kind_code {
            6 => {
                let narrowed = blk.fptrunc(DOUBLE, value, F32);
                let r = blk.fresh_reg();
                blk.emit_raw(format!("{r} = bitcast float {narrowed} to i32"));
                r
            }
            7 => blk.bitcast_double_to_i64(value),
            // The BigInt's low 64 bits in two's complement, its first limb:
            // ToBigInt64 / ToBigUint64 of it share that bit pattern.
            8 | 9 => {
                let bits = blk.bitcast_double_to_i64(value);
                let raw = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
                let limb = blk.add(I64, &raw, &BIGINT_LIMB0.to_string());
                let limb = blk.inttoptr(I64, &limb);
                blk.load(I64, &limb)
            }
            _ => {
                // In range (checked above): truncation, then the low bits,
                // is ToIntN / ToUintN.
                let wide = blk.fptosi(DOUBLE, value, I64);
                if ty == I64 {
                    wide
                } else {
                    blk.trunc(I64, &wide, ty)
                }
            }
        };
        let ordered = to_order(blk, &raw);
        blk.store_aligned(ty, &ordered, &ptr, 1);
        blk.bitcast_i64_to_double(crate::nanbox::TAG_UNDEFINED_I64)
    } else {
        let raw = blk.load_aligned(ty, &ptr, 1);
        let lane = to_order(blk, &raw);
        match kind_code {
            0 | 2 if int_merge => blk.sext(ty, &lane, I32),
            1 | 3 if int_merge => blk.zext(ty, &lane, I32),
            4 | 5 if int_merge => lane,
            0 | 2 | 4 => blk.sitofp(ty, &lane, DOUBLE),
            1 | 3 | 5 => blk.uitofp(ty, &lane, DOUBLE),
            6 => {
                let f = blk.bitcast_i32_to_float(&lane);
                let f = blk.fpext(F32, &f, DOUBLE);
                crate::expr::nanbox_inline::canonicalize_lane_f64(blk, &f)
            }
            8 | 9 => {
                let birth = if kind_code == 8 {
                    "js_bigint_from_i64"
                } else {
                    "js_bigint_from_u64"
                };
                let big = blk.call(I64, birth, &[(I64, &lane)]);
                crate::expr::nanbox_inline::nanbox_bigint_inline(blk, &big)
            }
            _ => {
                let f = blk.bitcast_i64_to_double(&lane);
                crate::expr::nanbox_inline::canonicalize_lane_f64(blk, &f)
            }
        }
    };
    let fast_end = ctx.block().label.clone();
    ctx.block().br(&done_l);

    ctx.current_block = slow;
    let _fallback_decision = crate::fallback_diag::decision(
        "DataView accessor guard declined; complete GetViewValue/SetViewValue required",
        "receiver brand/bag/offset/order/value admissibility",
    );
    let slow_value = emit_direct_call(
        ctx,
        recv,
        lowered,
        is_set,
        kind_code,
        argc,
        call_byte_offset,
    );
    if int_merge {
        // At a facts-proven site every receiver is a DataView birth whose
        // accessor is the intrinsic, so the runtime entry answers a Number of
        // the element type's range (GetViewValue, RawBytesToNumeric) or
        // throws: its i32 bits are exact (`fptoui` for Uint32). Frozen, a
        // conversion can never be poison. The merged lane converts to a Number
        // once.
        //
        // R-DV-LANE: that Number is exactly the lane's integer, and the
        // function says so (`note_exact_double`, INTSUM1's record: an i64
        // with |v| < 2^53 defined beside its double). A ToInt32 / ToUint32
        // consumer (`Math.imul`, `|`, `&`, `^`, the shifts, an integer
        // typed-array store or key) in any later block then takes the
        // integer: `toint32_wrap` is `trunc` of it, the lane itself. Without
        // the record the consumer ran the complete inline ToInt32 on the
        // double (LLVM folds `fptosi (uitofp x)`, not the guarded tower).
        let blk = ctx.block();
        let converted = if kind_code == 5 {
            blk.fptoui(DOUBLE, &slow_value, I32)
        } else {
            blk.fptosi(DOUBLE, &slow_value, I32)
        };
        let slow_lane = blk.freeze(I32, &converted);
        let slow_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = done;
        let blk = ctx.block();
        let merged = blk.phi(I32, &[(&fast, &fast_end), (&slow_lane, &slow_end)]);
        let unsigned = matches!(kind_code, 1 | 3 | 5);
        if !lane_enabled() {
            return if unsigned {
                blk.uitofp(I32, &merged, DOUBLE)
            } else {
                blk.sitofp(I32, &merged, DOUBLE)
            };
        }
        let (wide, number) = if unsigned {
            (
                blk.zext(I32, &merged, I64),
                blk.uitofp(I32, &merged, DOUBLE),
            )
        } else {
            (
                blk.sext(I32, &merged, I64),
                blk.sitofp(I32, &merged, DOUBLE),
            )
        };
        blk.note_exact_double(&number, &wide);
        return number;
    }
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&done_l);

    ctx.current_block = done;
    ctx.block()
        .phi(DOUBLE, &[(&fast, &fast_end), (&slow_value, &slow_end)])
}

/// Steps 1 and 2 of the module docs for an evaluated receiver `recv`: the
/// DataView cell (from the entry proof `proof` when there is one, else
/// resolved here; every other value branches to `slow_l`), and the i1 "no
/// own property and a pristine `%DataView.prototype%`" test, the constant
/// `true` unless `declared` (a facts-proven site needs neither). Shared by the
/// accessor methods and the `byteLength` / `byteOffset` / `buffer` reads
/// (`property_get::data_view_named`).
pub(crate) fn admit_cell(
    ctx: &mut FnCtx<'_>,
    proof: Option<&crate::collectors::ByteViewParamAccess>,
    recv: &str,
    declared: bool,
    slow_l: &str,
) -> (crate::expr::byte_cell::Access, String) {
    // Step 1: header, owner, store (no call, no safepoint). An immutable
    // binding whose loops call accessors holds the entry proof instead: one
    // resolution (and the bag test) per entry and after each call.
    let (cell, bag_tested) = match proof {
        Some(param) => {
            let bits = ctx.block().bitcast_double_to_i64(recv);
            let raw = ctx.block().and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
            let admitted = ctx.new_block("dv.hoisted");
            let admitted_l = ctx.block_label(admitted);
            ctx.block().cond_br(&param.valid_i1, &admitted_l, slow_l);
            ctx.current_block = admitted;
            let len = ctx.block().load(I32, &param.length_slot);
            let owner = ctx.block().load(I64, &param.owner_raw_slot);
            let cell = crate::expr::byte_cell::Access {
                shared: "false".to_string(),
                raw,
                word: String::new(),
                owner,
                data: param.data_i64.clone(),
                len,
            };
            (cell, true)
        }
        None => (
            // A DataView access is unaligned and may be byte-swapped: no single
            // LLVM atomic expresses it, so shared storage keeps the runtime arm.
            crate::expr::byte_cell::resolve(
                ctx,
                recv,
                &[DATA_VIEW_BRAND],
                Owners::Unshared,
                slow_l,
            ),
            false,
        ),
    };
    // Step 2 (declared sites): the prototype's shadow bit, then no bag (an
    // unbagged view links its owner directly). A proof's refresh tested both
    // (`byte_cell::refresh_param`), and only a call, which dirties the
    // proof, can change either.
    let unbagged = if !declared || bag_tested {
        "true".to_string()
    } else {
        let word = crate::expr::agent_ptr::emit_intrinsic_shadow_word(
            ctx,
            crate::runtime_abi::INTRINSIC_DATA_VIEW_PROTO,
        );
        let blk = ctx.block();
        let pristine = crate::proto_constants::emit_word_unshadowed(blk, &word);
        let link_addr = blk.add(I64, &cell.raw, &crate::runtime_abi::BYTES_LINK.to_string());
        let link_ptr = blk.inttoptr(I64, &link_addr);
        let link = blk.load(I64, &link_ptr);
        let own = blk.icmp_eq(I64, &link, &cell.owner);
        blk.and(I1, &own, &pristine)
    };
    (cell, unbagged)
}

/// R-RECV-ONCE: a never-reassigned DataView parameter whose loops call its
/// accessors gets the entry proof the byte-cell parameters use
/// (`byte_cell::materialize_param`): its header, owner, data and length are
/// resolved once per entry and again only after a call dirtied the proof.
pub(crate) fn install_param_proof(ctx: &mut FnCtx<'_>, body: &[perry_hir::Stmt], id: u32) {
    if !declared_data_view(ctx, &Expr::LocalGet(id)) || !accessor_in_loop(body, id) {
        return;
    }
    let Some(slot) = ctx.locals.get(&id).cloned() else {
        return;
    };
    let boxed = ctx.block().load(DOUBLE, &slot);
    crate::expr::byte_cell::materialize_param(ctx, id, &boxed, &[DATA_VIEW_BRAND]);
}

/// A loop of `body` calls a DataView accessor on local `id`, or reads its
/// `byteLength` / `byteOffset` / `buffer`.
fn accessor_in_loop(body: &[perry_hir::Stmt], id: u32) -> bool {
    let on_id = |object: &Expr| matches!(object, Expr::LocalGet(r) if *r == id);
    crate::expr::u8_buffer_read::loop_matches(body, &|expr| match expr {
        Expr::Call { callee, .. } => matches!(callee.as_ref(),
            Expr::PropertyGet { object, property, .. }
                if on_id(object) && classify_data_view_accessor(property).is_some()),
        Expr::PropertyGet {
            object, property, ..
        } => {
            on_id(object)
                && crate::expr::property_get::data_view_named::DataViewNamed::of(property).is_some()
        }
        _ => false,
    })
}

/// The DataView brand set of an entry proof: its refresh also admits only an
/// unbagged view (a bag is attached by a runtime call, which dirties the proof).
pub(crate) fn is_data_view_proof(brands: &[u8]) -> bool {
    brands == [DATA_VIEW_BRAND]
}
