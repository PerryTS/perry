//! The method-call site: `recv.m(args)` as a [[Get]] of `m` and a call with
//! `recv` as `this` (object model step 5, OBJECT_MODEL_2026-10-13.md §3.6,
//! §3.7). The site holds no state: no memo, no learned word, nothing primed.
//!
//! ```text
//!   t   = bits - RECEIVER_BIAS ; t <u SPAN                 else SLOW
//!   [static ConstFn lanes: [recv] == lane.word -> call @B(slot, recv, args)]
//!   v   = perry_probe_get(dir, t, key, hash)      (own, then the chain)
//!         a primitive: perry_probe_get_value(dir, recv, key, hash)
//!   v is a heap pointer, [v-8] & 0x80FF == CLOSURE,
//!   [v].capture_count has no `this` capture                 else SLOW
//!   [v.info.code == @B for a compile-time candidate body B -> call @B]
//!   CALL: r = js_closure_call{N}(v, recv, args...)
//!   SLOW: js_method_call_slow(feedback_site, recv, key, method_id, args)
//!         (the universal by-name dispatcher)
//! ```
//!
//! The probe answers only data properties, so the slow path's own [[Get]]
//! never repeats an observable read. A closure that reads `this` from a
//! capture (an object-literal method, #6475) is rebound by the dispatcher.
//!
//! #11910 (the split site): when the arguments can observe WHEN the method is
//! read ([`args_may_observe_lookup`]), ECMA-262 13.3.6.1 requires the read
//! before them, so the site splits into one runtime call on each side:
//!
//! ```text
//!   LOOKUP (before the args):
//!     v = js_method_lookup(dir, recv, key, hash, method_id)
//!         (the probe's function value, else the one [[Get]] that can run a
//!          getter/trap, or a by-name answer)
//!     v rooted across the arguments
//!   CALL (after the args):
//!     v a plain closure: the candidate bodies, else js_closure_call{N}(v, recv, args...)
//!     else: r = js_method_call_split(v, site, recv, method_id, args)
//!           (BY_NAME / BY_NAME_DIRECT -> by-id dispatch, else call v)
//! ```

use super::FnCtx;
use crate::types::{DOUBLE, I1, I16, I32, I64, PTR};

const EMPTY_SHAPE_DIR: &str = "@PERRY_EMPTY_SHAPE_DIR";

/// Is the One Path method site available for this call?
pub(crate) fn method_site_enabled(ctx: &FnCtx<'_>, property: &str, argc: usize) -> bool {
    site_target_enabled(ctx)
        && !(property.is_empty()
            || property.starts_with('#')
            || property.starts_with("__perry_")
            || property.starts_with("@@")
            || property == "constructor"
            || argc > 16)
}

/// Is the keyed method site ([`emit_keyed_method_site`]) available for a
/// computed-key call `recv[key](argc args)`?
pub(crate) fn keyed_method_site_enabled(ctx: &FnCtx<'_>, argc: usize) -> bool {
    site_target_enabled(ctx) && argc <= 16
}

/// The method site's target and build conditions, independent of the key.
fn site_target_enabled(ctx: &FnCtx<'_>) -> bool {
    // The site addresses 8-byte slots behind the 16-byte object header and
    // compares an 8-byte receiver word. Both are the same on the LP64 targets
    // and on wasm32 (NaN-boxed words; `target_layout` pads the ILP32 header
    // to 16), and every pointer-width-dependent offset the site reads comes
    // from `target_layout`. Other 32-bit targets have no lowering yet.
    let triple = ctx.target_triple;
    let lp64 = (triple.starts_with("x86_64")
        || triple.starts_with("aarch64")
        || triple.starts_with("arm64"))
        && !triple.contains("32");
    if !(lp64 || crate::target_layout::wasm32_lowering(triple)) {
        return false;
    }
    // A typed-feedback (profiling) build records every method call in the
    // dispatcher; a site hit would skip that recording.
    !super::typed_feedback::typed_feedback_emission_enabled()
}

/// The computed-key method site: `recv[key](args)` whose arguments cannot
/// observe the method read. The key's atom probes the receiver's own layout,
/// then its prototypes' (`perry_probe_get_keyed`: data properties only, a
/// GC leaf); a function value that takes `this` as its parameter is called
/// with `recv` as `this`, exactly as the static-key site calls its probe's
/// answer. Anything else (a decline, a key that is no atom, an accessor, a
/// closure reading `this` from a capture) calls `slow` with the same
/// operands. `recv_box`, `key_box` and `lowered_args` are evaluated and
/// re-read from their roots.
pub(crate) fn emit_keyed_method_site(
    ctx: &mut FnCtx<'_>,
    recv_box: &str,
    key_box: &str,
    lowered_args: &[String],
    slow: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> String {
    let slow_idx = ctx.new_cold_block("ksite.slow");
    let merge_idx = ctx.new_block("ksite.merge");
    let slow_l = ctx.block_label(slow_idx);
    let merge_l = ctx.block_label(merge_idx);
    let dir = crate::expr::agent_ptr::emit_agent_ptr_or(
        ctx,
        crate::runtime_abi::AGENT_PTR_SHAPE_DIR,
        EMPTY_SHAPE_DIR,
    );
    // An array element (`fs[i](x)`): the indexed read's dense-prefix arm
    // (an ordinary Array, the key an index below its dense prefix P, so the
    // element is an own non-hole data property) is the [[Get]]'s value, and
    // `this` is the array. Any other receiver or key asks the probe.
    let probe_idx = ctx.new_block("ksite.probe");
    let value_idx = ctx.new_block("ksite.value");
    let probe_l = ctx.block_label(probe_idx);
    let value_l = ctx.block_label(value_idx);
    let recv_bits = ctx.block().bitcast_double_to_i64(recv_box);
    let index = crate::expr::index_key::normalize_unsigned(ctx, key_box, None);
    crate::expr::note_site("keyed-array-element");
    let element = crate::expr::index_get::guarded_array::emit_dense_prefix_element(
        ctx, &recv_bits, &index, &probe_l,
    );
    let element_end = ctx.block().label.clone();
    ctx.block().br(&value_l);
    ctx.current_block = probe_idx;
    let probed = {
        let blk = ctx.block();
        let key_bits = blk.bitcast_double_to_i64(key_box);
        let answered = blk.call(
            DOUBLE,
            "perry_probe_get_keyed",
            &[(PTR, &dir), (I64, &recv_bits), (I64, &key_bits)],
        );
        blk.bitcast_double_to_i64(&answered)
    };
    let probe_end = ctx.block().label.clone();
    ctx.block().br(&value_l);
    ctx.current_block = value_idx;
    let answered_bits = ctx.block().phi(
        I64,
        &[
            (element.as_str(), element_end.as_str()),
            (probed.as_str(), probe_end.as_str()),
        ],
    );
    crate::expr::note_site("probe-keyed-method");
    let mut results: Vec<(String, String)> = Vec::new();
    emit_function_value_call(
        ctx,
        &answered_bits,
        recv_box,
        lowered_args,
        &[],
        CallExits {
            decline_l: &slow_l,
            merge_l: &merge_l,
        },
        &mut results,
    );
    ctx.current_block = slow_idx;
    let slow_value = slow(ctx);
    let slow_end = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_l);
    }
    results.push((slow_value, slow_end));
    ctx.current_block = merge_idx;
    let incoming: Vec<(&str, &str)> = results
        .iter()
        .map(|(v, l)| (v.as_str(), l.as_str()))
        .collect();
    ctx.block().phi(DOUBLE, &incoming)
}

/// Can evaluating `args` observe WHEN the method is read (#11910)? Only an
/// argument that runs code, writes state or reads state that code run by the
/// read (a getter, a Proxy trap) could write. Such a call takes the split site
/// ([`emit_method_site_lookup`]); every other call keeps the fused one.
///
/// Order-free: literals, `this`, a function reference, a closure or a literal
/// of order-free parts (creation runs no user code), a local no other
/// function can write: not boxed (a boxed local is captured and written by
/// some closure) and not a module global (any function may write it), and
/// operators over order-free parts that run no user code (`!`, `typeof`, `void`,
/// `===`, `&&`, `?:`, and arithmetic the type analysis proved primitive).
pub(crate) fn args_may_observe_lookup(ctx: &FnCtx<'_>, args: &[perry_hir::Expr]) -> bool {
    args.iter().any(|a| !arg_is_order_free(ctx, a, false))
}

/// Can evaluating `e` run code of the program: a call, a getter, a conversion,
/// or anything not known to run none? Reading a variable runs none.
pub(crate) fn may_run_user_code(ctx: &FnCtx<'_>, e: &perry_hir::Expr) -> bool {
    !arg_is_order_free(ctx, e, true)
}

/// `any_read`: a variable another function can write may be read too.
fn arg_is_order_free(ctx: &FnCtx<'_>, e: &perry_hir::Expr, any_read: bool) -> bool {
    use perry_hir::{CompareOp, Expr, UnaryOp};
    let private = |id: &perry_hir::types::LocalId| {
        !ctx.boxed_vars.contains(id) && !ctx.module_globals.contains_key(id)
    };
    match e {
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::String(_)
        | Expr::This
        | Expr::FuncRef(_)
        | Expr::Closure { .. } => true,
        Expr::LocalGet(id) => any_read || private(id),
        // `i++` on a number local nothing else can see: a numeric add and a
        // store no getter can observe.
        Expr::Update { id, .. } => private(id) && crate::rooting::expr_is_inert_primitive(ctx, e),
        Expr::Array(items, _) => items.iter().all(|i| arg_is_order_free(ctx, i, any_read)),
        Expr::Object(props) => props
            .iter()
            .all(|(_, v)| arg_is_order_free(ctx, v, any_read)),
        // ToBoolean, `typeof` and strict equality never run user code.
        Expr::TypeOf(operand)
        | Expr::Void(operand)
        | Expr::Unary {
            op: UnaryOp::Not,
            operand,
        } => arg_is_order_free(ctx, operand, any_read),
        Expr::Compare {
            op: CompareOp::Eq | CompareOp::Ne,
            left,
            right,
            ..
        }
        | Expr::Logical { left, right, .. } => {
            arg_is_order_free(ctx, left, any_read) && arg_is_order_free(ctx, right, any_read)
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            arg_is_order_free(ctx, condition, any_read)
                && arg_is_order_free(ctx, then_expr, any_read)
                && arg_is_order_free(ctx, else_expr, any_read)
        }
        // Every other operator converts its operands (ToPrimitive /
        // ToNumeric), which runs user code unless the type analysis proved
        // them primitives.
        Expr::Unary { operand, .. } => {
            crate::rooting::expr_is_inert_primitive(ctx, e)
                && arg_is_order_free(ctx, operand, any_read)
        }
        Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
            crate::rooting::expr_is_inert_primitive(ctx, e)
                && arg_is_order_free(ctx, left, any_read)
                && arg_is_order_free(ctx, right, any_read)
        }
        _ => false,
    }
}

/// Of the order-free operands, those with an effect of their own: an update
/// (`i++`), and `this`, which throws before a derived constructor's `super()`.
pub(crate) fn writes_or_throws(e: &perry_hir::Expr) -> bool {
    use perry_hir::Expr;
    let mut found = matches!(e, Expr::Update { .. } | Expr::This);
    if !matches!(e, Expr::Closure { .. }) {
        perry_hir::walker::walk_expr_children(e, &mut |child| found |= writes_or_throws(child));
    }
    found
}

/// `GC_TYPE_OBJECT` as the `i8` an `obj_type` header byte holds.
///
/// Emit the site. `recv_box` and `lowered_args` are already evaluated and
/// re-read from their roots; `feedback_site` is the typed-feedback site id the
/// miss hands to the dispatcher; `method_id` the static dispatch id.
///
/// The site's key: its atom's bits (loaded from the string pool's handle
/// global), the atom's compile-time hash, and the agent's directory.
pub(crate) fn emit_site_key(ctx: &mut FnCtx<'_>, property: &str) -> (String, String, String) {
    let key_idx = ctx.strings.intern(property);
    let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let dir = crate::expr::agent_ptr::emit_agent_ptr_or(
        ctx,
        crate::runtime_abi::AGENT_PTR_SHAPE_DIR,
        EMPTY_SHAPE_DIR,
    );
    let key_box = ctx.block().load(DOUBLE, &key_handle_global);
    let key_bits = ctx.block().bitcast_double_to_i64(&key_box);
    let hash = (crate::layout_desc::atom_hash(property) as i64).to_string();
    (dir, key_bits, hash)
}

/// Where the call goes on.
#[derive(Clone, Copy)]
pub(crate) struct CallExits<'a> {
    pub(crate) decline_l: &'a str,
    pub(crate) merge_l: &'a str,
}

/// Call the function value `value_bits` (`i64`) with `recv_box` as `this`
/// when it is a live closure that takes `this` as its parameter: a
/// compile-time candidate body (a static lane's body) directly, any other
/// body through `js_closure_call{N}`. Anything else branches to `decline_l`.
/// Pushes each call's (result, end label); every call block branches to
/// `merge_l`.
pub(crate) fn emit_function_value_call(
    ctx: &mut FnCtx<'_>,
    value_bits: &str,
    recv_box: &str,
    lowered_args: &[String],
    lanes: &[crate::codegen::static_constfn::StaticMethodLane],
    CallExits { decline_l, merge_l }: CallExits<'_>,
    results: &mut Vec<(String, String)>,
) {
    use crate::expr::receiver_range::{RECEIVER_BIAS, RECEIVER_SPAN, emit_field_ptr, emit_handle};
    let kind_offset = -(crate::runtime_abi::GC_HEADER_SIZE as i64);
    let kind_mask = (0xFFu16 | (u16::from(crate::runtime_abi::GC_FLAG_FORWARDED) << 8)).to_string();
    let closure_kind = crate::runtime_abi::GC_TYPE_CLOSURE.to_string();
    let info_offset = crate::target_layout::closure_info_offset_bytes(ctx.target_triple) as i64;
    let ilp32 = crate::target_layout::target_is_ilp32(ctx.target_triple);
    let this_flag = (crate::runtime_abi::CLOSURE_CAPTURES_THIS_FLAG as i32).to_string();
    let kind_idx = ctx.new_block("msite.kind");
    let call_idx = ctx.new_block("msite.call");
    let kind_l = ctx.block_label(kind_idx);
    let call_l = ctx.block_label(call_idx);
    let u = {
        let blk = ctx.block();
        let u = blk.sub(I64, value_bits, &(RECEIVER_BIAS as i64).to_string());
        let heap = blk.icmp_ult(I64, &u, &(RECEIVER_SPAN as i64).to_string());
        blk.cond_br(&heap, &kind_l, decline_l);
        u
    };
    ctx.current_block = kind_idx;
    {
        let blk = ctx.block();
        let kp = emit_field_ptr(blk, &u, kind_offset);
        let kind = blk.load(I16, &kp);
        let kind = blk.and(I16, &kind, &kind_mask);
        let is_closure = blk.icmp_eq(I16, &kind, &closure_kind);
        let cp = emit_field_ptr(blk, &u, 0);
        let count = blk.load(I32, &cp);
        let this_bit = blk.and(I32, &count, &this_flag);
        let plain_this = blk.icmp_eq(I32, &this_bit, "0");
        let ok = blk.and(I1, &is_closure, &plain_this);
        blk.cond_br(&ok, &call_l, decline_l);
    }
    ctx.current_block = call_idx;
    let handle = emit_handle(ctx.block(), &u);
    let recv_bits = ctx.block().bitcast_double_to_i64(recv_box);
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let mut seen: Vec<&str> = Vec::new();
    if !lanes.is_empty() {
        let code = {
            let blk = ctx.block();
            let ip = emit_field_ptr(blk, &u, info_offset);
            let info = blk.load(PTR, &ip);
            // `JsFunctionInfo.code` is a pointer: 4 bytes (a table index) on
            // wasm32, so it is read at its own width there.
            if ilp32 {
                let code = blk.load(PTR, &info);
                blk.ptrtoint(&code, I64)
            } else {
                blk.load(I64, &info)
            }
        };
        for lane in lanes {
            if seen.contains(&lane.body.as_str()) {
                continue;
            }
            seen.push(&lane.body);
            // An inherited candidate can belong to another module. Naming
            // its entry as a pointer needs the same lazy declare as a call.
            ctx.pending_declares.push((
                lane.body.clone(),
                DOUBLE,
                crate::expr::body_call::js_body_param_types(lane.arity),
            ));
            let direct_idx = ctx.new_block("msite.candidate");
            let next_idx = ctx.new_block("msite.candidate_next");
            let direct_l = ctx.block_label(direct_idx);
            let next_l = ctx.block_label(next_idx);
            {
                let blk = ctx.block();
                let body_addr = blk.ptrtoint(&format!("@{}", lane.body), I64);
                let same = blk.icmp_eq(I64, &code, &body_addr);
                blk.cond_br(&same, &direct_l, &next_l);
            }
            ctx.current_block = direct_idx;
            let mut args: Vec<String> = lowered_args.iter().take(lane.arity).cloned().collect();
            args.resize(lane.arity, undefined.clone());
            let blk = ctx.block();
            let r = crate::expr::body_call::emit_js_body_call(
                blk,
                crate::expr::body_call::JsBody::Symbol(&lane.body),
                &handle,
                &recv_bits,
                &args,
            );
            let end = blk.label.clone();
            if !blk.is_terminated() {
                blk.br(merge_l);
            }
            results.push((r, end));
            ctx.current_block = next_idx;
        }
    }
    let r = crate::lower_call::emit_closure_cell_call_this(ctx, &handle, &recv_bits, lowered_args);
    let end = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(merge_l);
    }
    results.push((r, end));
}

/// Link name of `hasOwnProperty`'s semantics with the agent's shape
/// directory, `this` and the key as arguments (runtime
/// `has_own::js_has_own_in`).
const HAS_OWN_CALL: &str = "js_has_own_in";

/// OHOP: `o.hasOwnProperty(a0, ..)` the facts prove reads the realm's
/// `Object.prototype.hasOwnProperty` (`ElisionFacts::has_own_methods`):
/// every receiver is an object whose chain gives that intrinsic, or nullish,
/// at every copy of the site. `o` is evaluated first. Then the member read's
/// own first step (13.3.2.1, GetValue 6.2.5.5, RequireObjectCoercible via
/// ToObject 7.1.18): a nullish `o` takes the complete read of
/// `hasOwnProperty`, which throws its TypeError before any argument runs
/// (`wpfacts_access::emit_complete_read_throw`). That test is the
/// operation's, not a guard: on an object the proof makes the member the
/// fixed intrinsic, so the rest of the read is unobservable and gone. Then
/// the arguments left to right, and hasOwnProperty with `this = o` and key
/// `a0` (an absent one `undefined`, further arguments evaluated and
/// ignored): `js_has_own_in`, which runs ToPropertyKey(a0) before
/// ToObject(o) (20.1.3.2). No member lookup and no closure call.
pub(crate) fn try_lower_proven_has_own_method(
    ctx: &mut FnCtx<'_>,
    callee: &perry_hir::Expr,
    args: &[perry_hir::Expr],
) -> anyhow::Result<Option<String>> {
    let perry_hir::Expr::PropertyGet {
        object,
        property,
        byte_offset,
        ..
    } = callee
    else {
        return Ok(None);
    };
    if ctx.wpfacts_off
        || property != "hasOwnProperty"
        || !ctx.wpfacts.has_own_methods.contains(byte_offset)
    {
        return Ok(None);
    }
    crate::facts_consumed::used();
    let mut roots = crate::rooting::open_rooted_group(1 + args.len());
    let recv_collects = crate::rooting::any_operand_may_collect(ctx, args.iter());
    let recv_idx = roots.lower(ctx, object, recv_collects)?;
    let recv_box = roots.reread(ctx, recv_idx)?;
    emit_nullish_member_throw(ctx, &recv_box, property, *byte_offset);
    let mut idxs = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        let collects = crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
        idxs.push(roots.lower(ctx, a, collects)?);
    }
    let this_box = roots.reread(ctx, recv_idx)?;
    let key = match idxs.first() {
        Some(&idx) => roots.reread(ctx, idx)?,
        None => crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
    };
    // The directory the site's probes read (`emit_site_key`).
    let dir = crate::expr::agent_ptr::emit_agent_ptr_or(
        ctx,
        crate::runtime_abi::AGENT_PTR_SHAPE_DIR,
        EMPTY_SHAPE_DIR,
    );
    ctx.pending_declares
        .push((HAS_OWN_CALL.to_string(), DOUBLE, vec![PTR, DOUBLE, DOUBLE]));
    let r = ctx.block().call(
        DOUBLE,
        HAS_OWN_CALL,
        &[(PTR, &dir), (DOUBLE, &this_box), (DOUBLE, &key)],
    );
    roots.release(ctx);
    Ok(Some(r))
}

/// OHOP: the member read's RequireObjectCoercible step on `recv_box`
/// (`undefined` or `null` exactly: every other receiver of the site is a
/// proven object, or a proven primitive string): the nullish edge throws the complete read's TypeError
/// and never returns; the current block is left on the other edge.
pub(crate) fn emit_nullish_member_throw(
    ctx: &mut FnCtx<'_>,
    recv_box: &str,
    property: &str,
    offset: u32,
) {
    crate::expr::calls::emit_call_location_at(ctx, offset);
    let nullish_idx = ctx.new_block("ohop.nullish");
    let obj_idx = ctx.new_block("ohop.obj");
    let nullish_l = ctx.block_label(nullish_idx);
    let obj_l = ctx.block_label(obj_idx);
    let bits = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(recv_box);
        let undef = blk.icmp_eq(I64, &bits, &crate::nanbox::TAG_UNDEFINED.to_string());
        let null = blk.icmp_eq(I64, &bits, &crate::nanbox::TAG_NULL.to_string());
        let nullish = blk.or(I1, &undef, &null);
        blk.cond_br(&nullish, &nullish_l, &obj_l);
        bits
    };
    ctx.current_block = nullish_idx;
    crate::expr::wpfacts_access::emit_complete_read_throw(ctx, &bits, property);
    ctx.current_block = obj_idx;
}

/// HASOWN6: `X.call(a0, a1, ..)` the facts prove calls the realm's
/// `Object.prototype.hasOwnProperty` through the intrinsic
/// `Function.prototype.call` (`ElisionFacts::has_own_calls`): X is exactly
/// that function and `call` is the intrinsic member at every copy of the
/// site. The call is hasOwnProperty with `this = a0` and key `a1` (an absent
/// one `undefined`, further arguments evaluated and ignored), the entry
/// the call half's stub (`js_call_value*`) takes for that target. X is
/// evaluated first (its value is proven, its effects are all it adds), then
/// the arguments left to right (13.3.6.1: the member is read before them;
/// the proof makes it the fixed intrinsic, so the read is unobservable).
/// No member lookup and no lane test: the proof replaces both.
/// HASOWN7: X is not evaluated at all when it is a path of pure reads
/// ([`pure_member_path`]): its value is proven and evaluating it is
/// unobservable.
pub(crate) fn try_lower_proven_has_own_call(
    ctx: &mut FnCtx<'_>,
    callee: &perry_hir::Expr,
    args: &[perry_hir::Expr],
) -> anyhow::Result<Option<String>> {
    let perry_hir::Expr::PropertyGet {
        object,
        property,
        byte_offset,
        ..
    } = callee
    else {
        return Ok(None);
    };
    if ctx.wpfacts_off || property != "call" || !ctx.wpfacts.has_own_calls.contains(byte_offset) {
        return Ok(None);
    }
    crate::facts_consumed::used();
    if crate::verify_facts::enabled() || !pure_member_path(ctx, object) {
        let function = crate::expr::lower_expr(ctx, object)?;
        crate::verify_facts::builtin_method(ctx, &function, property);
    }
    let mut roots = crate::rooting::open_rooted_group(args.len());
    let mut idxs = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        let collects = crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
        idxs.push(roots.lower(ctx, a, collects)?);
    }
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let operand = |ctx: &mut FnCtx<'_>, i: usize| -> anyhow::Result<String> {
        match idxs.get(i) {
            Some(&idx) => roots.reread(ctx, idx),
            None => Ok(undefined.clone()),
        }
    };
    let this_box = operand(ctx, 0)?;
    let key = operand(ctx, 1)?;
    // The directory the site's probes read (`emit_site_key`).
    let dir = crate::expr::agent_ptr::emit_agent_ptr_or(
        ctx,
        crate::runtime_abi::AGENT_PTR_SHAPE_DIR,
        EMPTY_SHAPE_DIR,
    );
    ctx.pending_declares
        .push((HAS_OWN_CALL.to_string(), DOUBLE, vec![PTR, DOUBLE, DOUBLE]));
    let r = ctx.block().call(
        DOUBLE,
        HAS_OWN_CALL,
        &[(PTR, &dir), (DOUBLE, &this_box), (DOUBLE, &key)],
    );
    roots.release(ctx);
    Ok(Some(r))
}

/// NativeMember establishes the property value, while the allocation
/// proof establishes which native body and receiver ABI it uses. Neither
/// alone suffices. Leave argument evaluation and conversions to the normal
/// call site for calls with arguments.
pub(crate) fn try_lower_proven_blob_method(
    ctx: &mut FnCtx<'_>,
    callee: &perry_hir::Expr,
    args: &[perry_hir::Expr],
) -> anyhow::Result<Option<String>> {
    use perry_hir::types::Type;
    let perry_hir::Expr::PropertyGet {
        object, property, ..
    } = callee
    else {
        return Ok(None);
    };
    if !args.is_empty() || !crate::builtin_proto::native_member_proven(ctx, callee) {
        return Ok(None);
    }
    let (body, result) = match property.as_str() {
        "stream" => ("js_blob_stream", DOUBLE),
        "arrayBuffer" => ("js_blob_array_buffer", I64),
        "bytes" => ("js_blob_bytes", I64),
        "text" => ("js_blob_text", I64),
        _ => return Ok(None),
    };
    if !matches!(crate::type_analysis::proven_type_from_init(ctx, object), Some(Type::Named(name))
        if perry_hir::lower::buffer_constructor_options_index(&name).is_some())
    {
        return Ok(None);
    }
    crate::facts_consumed::used();
    let receiver = super::lower_expr(ctx, object)?;
    crate::verify_facts::builtin_method(ctx, &receiver, property);
    let value = ctx.block().call(result, body, &[(DOUBLE, &receiver)]);
    Ok(Some(if result == I64 {
        super::nanbox_pointer_inline(ctx.block(), &value)
    } else {
        value
    }))
}

/// HASOWN7: `e` is a chain of named reads over the global object
/// (`GlobalGet(0)`: `Object.prototype.hasOwnProperty`), each a pure read
/// (`ElisionFacts::pure_reads`: an own data property no store reaches, so
/// no getter or Proxy trap runs and nothing throws). Evaluating it has no
/// effect.
pub(super) fn pure_member_path(ctx: &FnCtx<'_>, e: &perry_hir::Expr) -> bool {
    let perry_hir::Expr::PropertyGet {
        object,
        property,
        byte_offset,
        ..
    } = e
    else {
        return false;
    };
    ctx.wpfacts
        .pure_reads
        .contains(&(*byte_offset, property.clone()))
        && (matches!(object.as_ref(), perry_hir::Expr::GlobalGet(0))
            || pure_member_path(ctx, object))
}

/// Emit the site. `recv_box` and `lowered_args` are already evaluated and
/// re-read from their roots; `feedback_site` is the typed-feedback site id the
/// slow call hands to the dispatcher; `method_id` the static dispatch id.
pub(crate) fn emit_method_site(
    ctx: &mut FnCtx<'_>,
    property: &str,
    recv_box: &str,
    lowered_args: &[String],
    feedback_site: &str,
    method_id: &str,
    lanes: &[crate::codegen::static_constfn::StaticMethodLane],
) -> String {
    use crate::expr::receiver_range::{
        RECEIVER_BIAS, emit_field_ptr, emit_fused_receiver_test, emit_handle,
    };
    let probe_idx = ctx.new_block("msite.probe");
    let slow_idx = ctx.new_cold_block("msite.slow");
    let merge_idx = ctx.new_block("msite.merge");
    let probe_l = ctx.block_label(probe_idx);
    let slow_l = ctx.block_label(slow_idx);
    let merge_l = ctx.block_label(merge_idx);
    let mut results: Vec<(String, String)> = Vec::new();

    // Only a lane the receiver may itself carry is compared; every lane's
    // body is a candidate of the probe's answer below.
    let compared: Vec<&crate::codegen::static_constfn::StaticMethodLane> =
        lanes.iter().filter(|lane| lane.own).collect();
    let lanes_idx = (!compared.is_empty()).then(|| ctx.new_block("msite.static"));
    let lanes_l = match lanes_idx {
        Some(idx) => ctx.block_label(idx),
        None => probe_l.clone(),
    };
    // A create family's object: the method through its chain's carried
    // layouts (`create_families::HolderRead`), else the lanes and the probe.
    let holder = ctx.create_families.method_holder.take();
    let holder_idx = holder.as_ref().map(|_| ctx.new_block("msite.holder"));
    let first_l = match holder_idx {
        Some(idx) => ctx.block_label(idx),
        None => lanes_l.clone(),
    };
    // The slow call takes a native handle, and a heap receiver the key's
    // direct entry (`emit_slow_call`) names a builtin of: the entry
    // proves the receiver's kind, that it has no own key of the name and that
    // its family's prototype is unmodified, and otherwise takes the universal
    // dispatcher, so the probe's prototype walk would only find the same
    // builtin. Of the names an entry serves, those of a String alone, or of a
    // String and an Array, leave every other heap receiver to the probe.
    let families = crate::builtin_proto::builtin_entry_families(property, lowered_args.len());
    let beyond_string = families & !crate::builtin_proto::STRING_FAMILY;
    let builtin = beyond_string != 0;
    let only_array = beyond_string == crate::builtin_proto::ARRAY_FAMILY;
    let kind_idx = builtin.then(|| ctx.new_block("msite.kind"));
    // MAPMIXED R-KIND-ARM (`SITE_DIRECT_MAP_ARM`): a heap receiver whose cell
    // kind is not an ordinary object is a realm-born Map whose member is the
    // intrinsic one, so that edge of the kind test is the kind-typed entry;
    // a primitive keeps the slow call.
    let map_idx =
        (std::mem::take(&mut ctx.map_kind_arm) && builtin).then(|| ctx.new_block("msite.map_arm"));
    let on_object = match kind_idx {
        Some(idx) => ctx.block_label(idx),
        None => first_l.clone(),
    };
    // A primitive has no layout word: `perry_probe_get_value` reads its family's
    // prototype. With a direct entry for the name, the entry takes it.
    let primitive_idx = (families == 0).then(|| ctx.new_block("msite.primitive"));
    let answered_idx = primitive_idx.map(|_| ctx.new_block("msite.answered"));
    let on_other = primitive_idx.map_or_else(|| slow_l.clone(), |idx| ctx.block_label(idx));
    let biased = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(recv_box);
        let fused = emit_fused_receiver_test(blk, &bits);
        blk.cond_br(&fused.is_object_pointer, &on_object, &on_other);
        fused.biased
    };
    // A WeakMap/WeakSet is an ordinary cell: its birth layout word names it
    // (Z2), and with its family's prototype pristine the call is the runtime
    // operation itself; any other ordinary object takes the probe.
    let weak = crate::builtin_proto::weak_method_entry(property, lowered_args.len());
    let weak_idx = weak.map(|_| ctx.new_block("msite.weak"));
    if let Some(idx) = kind_idx {
        ctx.current_block = idx;
        let on_ordinary = match weak_idx {
            Some(w) => ctx.block_label(w),
            None => first_l.clone(),
        };
        let blk = ctx.block();
        // GcHeader precedes the cell: obj_type @-8 (i8).
        let tp = emit_field_ptr(blk, &biased, -8);
        let ty = blk.load(crate::types::I8, &tp);
        if only_array && map_idx.is_none() {
            let array = crate::target_layout::emit_gc_type_is_array(blk, crate::types::I8, &ty);
            blk.cond_br(&array, &slow_l, &on_ordinary);
        } else {
            let ordinary = crate::target_layout::emit_gc_type_is_object(blk, crate::types::I8, &ty);
            let other = match map_idx {
                Some(m) => ctx.block_label(m),
                None => slow_l.clone(),
            };
            ctx.block().cond_br(&ordinary, &on_ordinary, &other);
        }
    }
    if let Some(idx) = map_idx {
        ctx.current_block = idx;
        let blk = ctx.block();
        let map = crate::expr::unbox_to_i64(blk, recv_box);
        let r =
            crate::lower_call::property_get::emit_map_kind_entry(blk, property, &map, lowered_args);
        let end = blk.label.clone();
        blk.br(&merge_l);
        results.push((r, end));
    }
    if let (Some(idx), Some((entry, births))) = (weak_idx, weak) {
        ctx.current_block = idx;
        let word = {
            let blk = ctx.block();
            let wp = emit_field_ptr(blk, &biased, 4);
            blk.load(I32, &wp)
        };
        for (i, (birth, family)) in births.iter().enumerate() {
            let born_idx = ctx.new_block("msite.weak_born");
            let call_idx = ctx.new_block("msite.weak_call");
            let born_l = ctx.block_label(born_idx);
            let call_l = ctx.block_label(call_idx);
            let next = (i + 1 < births.len()).then(|| ctx.new_block("msite.weak"));
            let next_l = match next {
                Some(n) => ctx.block_label(n),
                None => first_l.clone(),
            };
            {
                let blk = ctx.block();
                let eq = blk.icmp_eq(I32, &word, &(*birth as i32).to_string());
                blk.cond_br(&eq, &born_l, &next_l);
            }
            ctx.current_block = born_idx;
            let patched = crate::builtin_proto::emit_patched_test(ctx, *family);
            ctx.block().cond_br(&patched, &slow_l, &call_l);
            ctx.current_block = call_idx;
            let mut operands: Vec<(crate::types::LlvmType, &str)> = vec![(DOUBLE, recv_box)];
            operands.extend(lowered_args.iter().map(|a| (DOUBLE, a.as_str())));
            let blk = ctx.block();
            let r = blk.call(DOUBLE, entry, &operands);
            let end = blk.label.clone();
            blk.br(&merge_l);
            results.push((r, end));
            if let Some(n) = next {
                ctx.current_block = n;
            }
        }
    }
    if let (Some(idx), Some(read)) = (holder_idx, holder.as_ref()) {
        ctx.current_block = idx;
        let value =
            crate::layout_desc::create_families::emit_holder_load(ctx, read, &biased, &lanes_l);
        emit_function_value_call(
            ctx,
            &value,
            recv_box,
            lowered_args,
            lanes,
            CallExits {
                decline_l: &slow_l,
                merge_l: &merge_l,
            },
            &mut results,
        );
    }
    // Static ConstFn lanes: the receiver's completed shape names the body, so
    // the hit is a direct call. The slot value is the callee environment only
    // (factory objects share a body, not captures); the shape proves it is a
    // closure of that body.
    if let Some(idx) = lanes_idx {
        ctx.current_block = idx;
        let w = {
            let blk = ctx.block();
            let wp = emit_field_ptr(blk, &biased, 0);
            blk.load(I64, &wp)
        };
        let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        for (i, lane) in compared.iter().enumerate() {
            let hit_idx = ctx.new_block("msite.static_hit");
            let hit_l = ctx.block_label(hit_idx);
            let next_l = if i + 1 < compared.len() {
                let n = ctx.new_block("msite.static");
                (Some(n), ctx.block_label(n))
            } else {
                (None, probe_l.clone())
            };
            {
                let blk = ctx.block();
                let eq = blk.icmp_eq(I64, &w, &lane.word.packed(lane.class_id));
                blk.cond_br(&eq, &hit_l, &next_l.1);
            }
            ctx.current_block = hit_idx;
            let mut call_args: Vec<String> =
                lowered_args.iter().take(lane.arity).cloned().collect();
            call_args.resize(lane.arity, undefined.clone());
            let header =
                crate::target_layout::object_slot_base_bytes(ctx.target_triple, lane.form()) as i64;
            let blk = ctx.block();
            let vp = emit_field_ptr(blk, &biased, header + 8 * i64::from(lane.slot));
            let v = blk.load(I64, &vp);
            let ub = blk.sub(I64, &v, &(RECEIVER_BIAS as i64).to_string());
            let env = emit_handle(blk, &ub);
            let recv_bits = blk.bitcast_double_to_i64(recv_box);
            let r = crate::expr::body_call::emit_js_body_call(
                blk,
                crate::expr::body_call::JsBody::Symbol(&lane.body),
                &env,
                &recv_bits,
                &call_args,
            );
            let end = blk.label.clone();
            if !blk.is_terminated() {
                blk.br(&merge_l);
            }
            results.push((r, end));
            if let Some(n) = next_l.0 {
                ctx.current_block = n;
            }
        }
    }

    // The probe: the receiver's own layout, then its prototypes'.
    ctx.current_block = probe_idx;
    let (dir, key_bits, hash) = emit_site_key(ctx, property);
    let family_words = crate::layout_desc::methods::family_words(&ctx.program_layouts, property);
    if !family_words.is_empty() {
        let family_call = ctx.new_block("msite.family_call");
        let ordinary_probe = ctx.new_block("msite.ordinary_probe");
        let family_l = ctx.block_label(family_call);
        let ordinary_l = ctx.block_label(ordinary_probe);
        let family_probe = ctx.new_block("msite.family_probe");
        let family_probe_l = ctx.block_label(family_probe);
        let wp = emit_field_ptr(ctx.block(), &biased, 4);
        let word = ctx.block().load(I32, &wp);
        // Only rows whose emitted index contains this name can answer. The
        // runtime still checks the live receiver, holders, and call ABI.
        if family_words.iter().any(|word| word.in_cell()) {
            // A switch takes constants only.
            let blk = ctx.block();
            let mut any = "false".to_string();
            for family_word in family_words.iter() {
                let same = blk.icmp_eq(I32, &word, &family_word.to_string());
                any = blk.or(I1, &any, &same);
            }
            blk.cond_br(&any, &family_probe_l, &ordinary_l);
        } else {
            let mut dispatch = format!("switch i32 {word}, label %{ordinary_l} [");
            for word in family_words.iter() {
                dispatch.push_str(&format!(" i32 {word}, label %{family_probe_l}"));
            }
            dispatch.push_str(" ]");
            ctx.block().emit_raw(dispatch);
            ctx.block().mark_terminated();
        }
        ctx.current_block = family_probe;
        let callee = ctx.block().call(
            I64,
            "perry_probe_family_method",
            &[
                (PTR, &dir),
                (I64, &biased),
                (I64, &key_bits),
                (I64, &hash),
                (I32, &lowered_args.len().to_string()),
            ],
        );
        let present = ctx.block().icmp_ne(I64, &callee, "0");
        ctx.block().cond_br(&present, &family_l, &ordinary_l);
        ctx.current_block = family_call;
        let recv_bits = ctx.block().bitcast_double_to_i64(recv_box);
        let ptr = ctx.block().inttoptr(I64, &callee);
        let closure_info = crate::target_layout::closure_info_offset_bytes(ctx.target_triple);
        let ip = ctx
            .block()
            .gep(crate::types::I8, &ptr, &[(I64, &closure_info.to_string())]);
        let info = ctx.block().load(PTR, &ip);
        let code = ctx.block().load(PTR, &info);
        let r = crate::expr::body_call::emit_js_body_call(
            ctx.block(),
            crate::expr::body_call::JsBody::Pointer(&code),
            &callee,
            &recv_bits,
            lowered_args,
        );
        let end = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        results.push((r, end));
        ctx.current_block = ordinary_probe;
    }
    // A coloured key (some program layout holds it as an own key at its
    // colour slot): the receiver's own record says whether it holds the key
    // there as data (`layout_read`, case 2c), and then the slot is the
    // [[Get]]'s value. Everything else asks the probe. A hole at the slot
    // fails the closure test below and takes the complete call.
    let colour_arm = {
        let recv_bits = ctx.block().bitcast_double_to_i64(recv_box);
        crate::expr::layout_read::begin_method_value(ctx, &recv_bits, property)
    };
    crate::expr::note_site("probe-method");
    let answered = ctx.block().call(
        DOUBLE,
        "perry_probe_get",
        &[(PTR, &dir), (I64, &biased), (I64, &key_bits), (I64, &hash)],
    );
    let answered = match colour_arm {
        Some(arm) => crate::expr::layout_read::finish(ctx, arm, &answered),
        None => answered,
    };
    let answered = match (primitive_idx, answered_idx) {
        (Some(primitive), Some(join)) => {
            let join_l = ctx.block_label(join);
            let probed_end = ctx.block().label.clone();
            ctx.block().br(&join_l);
            ctx.current_block = primitive;
            let (dir, key_bits, hash) = emit_site_key(ctx, property);
            let recv_bits = ctx.block().bitcast_double_to_i64(recv_box);
            let value = ctx.block().call(
                DOUBLE,
                "perry_probe_get_value",
                &[
                    (PTR, &dir),
                    (I64, &recv_bits),
                    (I64, &key_bits),
                    (I64, &hash),
                ],
            );
            let primitive_end = ctx.block().label.clone();
            ctx.block().br(&join_l);
            ctx.current_block = join;
            ctx.block().phi(
                DOUBLE,
                &[
                    (answered.as_str(), probed_end.as_str()),
                    (value.as_str(), primitive_end.as_str()),
                ],
            )
        }
        _ => answered,
    };
    let answered_bits = ctx.block().bitcast_double_to_i64(&answered);
    emit_function_value_call(
        ctx,
        &answered_bits,
        recv_box,
        lowered_args,
        lanes,
        CallExits {
            decline_l: &slow_l,
            merge_l: &merge_l,
        },
        &mut results,
    );

    // slow: a builtin receiver's direct entry when the key names a builtin
    // method (§3.6), else the universal dispatcher.
    ctx.current_block = slow_idx;
    let slow_value = emit_slow_call(
        ctx,
        property,
        recv_box,
        lowered_args,
        feedback_site,
        method_id,
    );
    let slow_end = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_l);
    }
    results.push((slow_value, slow_end));

    ctx.current_block = merge_idx;
    let incoming: Vec<(&str, &str)> = results
        .iter()
        .map(|(v, l)| (v.as_str(), l.as_str()))
        .collect();
    ctx.block().phi(DOUBLE, &incoming)
}

/// The site's call once the probe declined: `js_bm_<property><argc>` (a
/// builtin receiver's direct call, `builtin_proto::BUILTIN_METHODS`) when the
/// key and argument count name a builtin method, which itself takes the
/// universal dispatcher for any other receiver; else the dispatcher
/// (`js_method_call_slow`) with the arguments in a buffer. Both take the
/// site's callee text for their not-a-function TypeError.
fn emit_slow_call(
    ctx: &mut FnCtx<'_>,
    property: &str,
    recv_box: &str,
    lowered_args: &[String],
    feedback_site: &str,
    method_id: &str,
) -> String {
    let slow_key = {
        let key_idx = ctx.strings.intern(property);
        let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
        let key_box = ctx.block().load(DOUBLE, &key_handle_global);
        ctx.block().bitcast_double_to_i64(&key_box)
    };
    if let Some(entry) = crate::builtin_proto::builtin_method(property, lowered_args.len()) {
        let text = ctx.strings.pending_callee_text_operand();
        let mut operands: Vec<(crate::types::LlvmType, &str)> = vec![
            (I64, feedback_site),
            (DOUBLE, recv_box),
            (I64, &slow_key),
            (I64, method_id),
        ];
        operands.extend(lowered_args.iter().map(|a| (DOUBLE, a.as_str())));
        operands.push((PTR, &text));
        return ctx.block().call(DOUBLE, &entry, &operands);
    }
    let (args_ptr, argc) = crate::lower_call::emit_method_args_buffer(ctx, lowered_args);
    crate::lower_call::call_naming_callee(
        ctx,
        "js_method_call_slow",
        &[
            (I64, feedback_site),
            (DOUBLE, recv_box),
            (I64, &slow_key),
            (I64, method_id),
            (PTR, &args_ptr),
            (I64, &argc),
        ],
    )
}

/// What a split site's lookup half read (#11910), consumed by
/// [`emit_method_site_call`] after the arguments.
pub(crate) struct SiteLookup {
    /// `double`: the method value the read produced, or a by-name answer. A
    /// GC value: the caller roots it across the arguments.
    pub(crate) value: String,
    pub(crate) lanes: Vec<crate::codegen::static_constfn::StaticMethodLane>,
    /// The site's key: a by-name answer for a builtin receiver calls its
    /// direct entry (`builtin_proto::builtin_method`).
    pub(crate) property: String,
    /// MAPMIXED R-KIND-ARM: the `i1` that holds when the lookup took the
    /// Map arm (`SITE_DIRECT_MAP_ARM`); `None` on a site without one.
    pub(crate) on_map: Option<String>,
}

/// The site's lookup half, emitted BEFORE a call's arguments when they can
/// run code (#11910: ECMA-262 13.3.6.1 reads `o.m` before the arguments).
/// One call: `js_method_lookup` answers the probe's function value, else
/// performs the spec read, which runs a getter, a Proxy trap or a nullish
/// receiver's TypeError now, or answers "by name" for a receiver whose read
/// nothing can observe. The caller roots [`SiteLookup::value`] across the
/// arguments and then calls [`emit_method_site_call`].
pub(crate) fn emit_method_site_lookup(
    ctx: &mut FnCtx<'_>,
    property: &str,
    recv_box: &str,
    method_id: &str,
    lanes: &[crate::codegen::static_constfn::StaticMethodLane],
) -> SiteLookup {
    let map_arm = std::mem::take(&mut ctx.map_kind_arm);
    let mut on_map = None;
    let (dir, key_bits, hash) = emit_site_key(ctx, property);
    // A key that names a builtin method: a builtin receiver whose family's
    // pristine prototype answers it reads nothing observable
    // (`js_bm_lookup`).
    // An ordinary object (not a weak collection on its birth layout, Z2)
    // is no builtin receiver: its lookup is `js_method_lookup` at once.
    let families = crate::builtin_proto::builtin_method_families(property);
    let lookup = |ctx: &mut FnCtx<'_>| {
        ctx.block().call(
            DOUBLE,
            "js_method_lookup",
            &[
                (PTR, &dir),
                (DOUBLE, recv_box),
                (I64, &key_bits),
                (I64, &hash),
                (I64, method_id),
            ],
        )
    };
    let builtin_lookup = |ctx: &mut FnCtx<'_>| {
        ctx.block().call(
            DOUBLE,
            "js_bm_lookup",
            &[
                (PTR, &dir),
                (DOUBLE, recv_box),
                (I64, &key_bits),
                (I64, &hash),
                (I64, method_id),
                (I64, &families.to_string()),
            ],
        )
    };
    let value = if is_function_member_key(property) {
        // `call`/`apply`: one leaf for every receiver, whose answer is always
        // the VALUE read (never a by-name answer). A key some program layout
        // colours reads the realm's `Function.prototype` from this slot,
        // never from a thread-local of its own; an uncoloured one passes no
        // colour, and the leaf's decline reads the prototype's static slot.
        let (proto, packed) = match super::layout_read::admitted(ctx, property) {
            Some((colour, slot)) => (
                crate::expr::agent_ptr::emit_intrinsic_proto_object(
                    ctx,
                    crate::runtime_abi::BuiltinProto::Function as usize,
                ),
                ((u64::from(colour) << 32) | u64::from(slot)) as i64,
            ),
            None => (
                "null".to_string(),
                crate::runtime_abi::FUNCTION_MEMBER_NO_COLOUR as i64,
            ),
        };
        // Only the decline needs the key: the address of its handle, a
        // link-time constant (the runtime loads the atom and hashes it).
        let key_idx = ctx.strings.intern(property);
        let key_handle = format!("@{}", ctx.strings.entry(key_idx).handle_global);
        ctx.block().call(
            DOUBLE,
            "js_function_member_lookup",
            &[
                (PTR, &dir),
                (DOUBLE, recv_box),
                (PTR, &key_handle),
                (I64, method_id),
                (I64, &packed.to_string()),
                (PTR, &proto),
            ],
        )
    } else if families != 0 && crate::verify_facts::in_cold_body() {
        // The builtin arm alone answers for every receiver. A Map or Set is
        // "by name" there and the call half takes its direct entry: neither
        // needs its prototype.
        builtin_lookup(ctx)
    } else if families != 0 {
        use crate::expr::receiver_range::{emit_field_ptr, emit_fused_receiver_test};
        let kind_idx = ctx.new_block("msite.lookup_kind");
        let builtin_idx = ctx.new_block("msite.lookup_builtin");
        let plain_idx = ctx.new_block("msite.lookup_plain");
        let join_idx = ctx.new_block("msite.lookup_join");
        let kind_l = ctx.block_label(kind_idx);
        let builtin_l = ctx.block_label(builtin_idx);
        let plain_l = ctx.block_label(plain_idx);
        let join_l = ctx.block_label(join_idx);
        let biased = {
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(recv_box);
            let fused = emit_fused_receiver_test(blk, &bits);
            blk.cond_br(&fused.is_object_pointer, &kind_l, &builtin_l);
            fused.biased
        };
        ctx.current_block = kind_idx;
        {
            let blk = ctx.block();
            let tp = emit_field_ptr(blk, &biased, -8);
            let ty = blk.load(crate::types::I8, &tp);
            let ordinary = crate::target_layout::emit_gc_type_is_object(blk, crate::types::I8, &ty);
            if map_arm {
                // MAPMIXED R-KIND-ARM: the cell kind's other edge is the Map
                // arm; the ordinary edge tells a born weak collection apart.
                let ord_idx = ctx.new_block("msite.lookup_ordinary");
                let map_idx = ctx.new_block("msite.lookup_map");
                let ord_l = ctx.block_label(ord_idx);
                let map_l = ctx.block_label(map_idx);
                ctx.block().cond_br(&ordinary, &ord_l, &map_l);
                ctx.current_block = map_idx;
                ctx.block().br(&join_l);
                ctx.current_block = ord_idx;
                on_map = Some(map_l);
            }
            let blk = ctx.block();
            let plain = if crate::builtin_proto::weak_families(families) {
                let wp = emit_field_ptr(blk, &biased, 4);
                let word = blk.load(I32, &wp);
                let base = (crate::runtime_abi::WEAKMAP_BIRTH_LAYOUT_WORD as i32).to_string();
                let off = blk.sub(I32, &word, &base);
                let born = blk.icmp_ult(I32, &off, "2");
                let not_born = blk.xor(I1, &born, "true");
                if map_arm {
                    not_born
                } else {
                    blk.and(I1, &ordinary, &not_born)
                }
            } else if map_arm {
                "true".to_string()
            } else {
                ordinary
            };
            blk.cond_br(&plain, &plain_l, &builtin_l);
        }
        ctx.current_block = plain_idx;
        let plain_v = lookup(ctx);
        let plain_end = ctx.block().label.clone();
        ctx.block().br(&join_l);
        ctx.current_block = builtin_idx;
        let builtin_v = builtin_lookup(ctx);
        let builtin_end = ctx.block().label.clone();
        ctx.block().br(&join_l);
        ctx.current_block = join_idx;
        let mut incoming = vec![
            (plain_v.clone(), plain_end.clone()),
            (builtin_v.clone(), builtin_end.clone()),
        ];
        if let Some(map_l) = on_map.take() {
            // The Map arm reads nothing: the proof makes the member the
            // intrinsic, so its answer is by name.
            let by_name = crate::nanbox::double_literal(f64::from_bits(
                crate::runtime_abi::METHOD_SITE_BY_NAME_DIRECT,
            ));
            incoming.push((by_name, map_l.clone()));
            on_map = Some(ctx.block().phi(
                I1,
                &[
                    ("false", plain_end.as_str()),
                    ("false", builtin_end.as_str()),
                    ("true", map_l.as_str()),
                ],
            ));
        }
        let incoming: Vec<(&str, &str)> = incoming
            .iter()
            .map(|(v, l)| (v.as_str(), l.as_str()))
            .collect();
        ctx.block().phi(DOUBLE, &incoming)
    } else {
        lookup(ctx)
    };
    SiteLookup {
        value,
        lanes: lanes.to_vec(),
        property: property.to_string(),
        on_map,
    }
}

/// [`emit_method_site_lookup`] behind a guard: when `skip` (an `i1`) holds,
/// no lookup runs and the answer is by name: the caller answers from `skip`
/// itself before the call half, or takes the by-name half. The interface tower's implementor arms read nothing and
/// skip it.
pub(crate) fn emit_method_site_lookup_unless(
    ctx: &mut FnCtx<'_>,
    property: &str,
    recv_box: &str,
    method_id: &str,
    lanes: &[crate::codegen::static_constfn::StaticMethodLane],
    skip: &str,
) -> SiteLookup {
    let lookup_idx = ctx.new_block("msite.lookup");
    let join_idx = ctx.new_block("msite.lookup_join");
    let lookup_l = ctx.block_label(lookup_idx);
    let join_l = ctx.block_label(join_idx);
    let skip_end = ctx.block().label.clone();
    ctx.block().cond_br(skip, &join_l, &lookup_l);
    ctx.current_block = lookup_idx;
    let looked = emit_method_site_lookup(ctx, property, recv_box, method_id, lanes);
    debug_assert!(looked.on_map.is_none(), "a guarded lookup has no Map arm");
    let looked_end = ctx.block().label.clone();
    ctx.block().br(&join_l);
    ctx.current_block = join_idx;
    let by_name = crate::nanbox::double_literal(f64::from_bits(
        crate::runtime_abi::METHOD_SITE_BY_NAME_DIRECT,
    ));
    let value = ctx.block().phi(
        DOUBLE,
        &[(&looked.value, &looked_end), (&by_name, &skip_end)],
    );
    SiteLookup { value, ..looked }
}

/// Is the method the lookup read nullish (an optional call short-circuits)?
/// A hit holds a closure and a read value is tested; a by-name answer read
/// nothing, so `by_name_guard` (the source guard, whose re-read nothing can
/// observe) answers. Returns an `i1`.
pub(crate) fn emit_lookup_nullish(
    ctx: &mut FnCtx<'_>,
    value: &str,
    by_name_guard: impl FnOnce(&mut FnCtx<'_>) -> anyhow::Result<String>,
) -> anyhow::Result<String> {
    let named_idx = ctx.new_block("msite.opt_named");
    let read_idx = ctx.new_block("msite.opt_read");
    let join_idx = ctx.new_block("msite.opt_join");
    let named_l = ctx.block_label(named_idx);
    let read_l = ctx.block_label(read_idx);
    let join_l = ctx.block_label(join_idx);
    let bits = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(value);
        let named = emit_by_name_test(blk, &bits);
        blk.cond_br(&named, &named_l, &read_l);
        bits
    };
    ctx.current_block = named_idx;
    let g = by_name_guard(ctx)?;
    let named_end = ctx.block().label.clone();
    ctx.block().br(&join_l);
    ctx.current_block = read_idx;
    let r = {
        let blk = ctx.block();
        let undef = blk.icmp_eq(I64, &bits, &crate::nanbox::TAG_UNDEFINED.to_string());
        let null = blk.icmp_eq(I64, &bits, &crate::nanbox::TAG_NULL.to_string());
        let r = blk.or(I1, &undef, &null);
        blk.br(&join_l);
        r
    };
    let read_end = ctx.block_label(read_idx);
    ctx.current_block = join_idx;
    Ok(ctx.block().phi(I1, &[(&g, &named_end), (&r, &read_end)]))
}

/// `bits | 2 == BY_NAME_DIRECT`: either by-name answer (no JS value, and no
/// hit's closure, has either pattern).
pub(crate) fn emit_by_name_test(blk: &mut crate::block::LlBlock, bits: &str) -> String {
    let either = blk.or(I64, bits, "2");
    blk.icmp_eq(
        I64,
        &either,
        &crate::runtime_abi::METHOD_SITE_BY_NAME_DIRECT.to_string(),
    )
}

/// The identities of the site.
#[derive(Clone, Copy)]
pub(crate) struct MethodSiteIds<'a> {
    pub(crate) feedback_site: &'a str,
    pub(crate) method_id: &'a str,
}

/// The call half of a split site: `value` is [`SiteLookup::value`] re-read
/// from its root below the arguments, `recv_box` likewise. A plain function
/// value is called with the receiver as `this` (a compile-time candidate body
/// by name, so it can be inlined); anything else is one runtime call,
/// `js_method_call_split`, which dispatches by name or calls the read value.
/// `args_buffer` emits the dispatcher's argument buffer, on that path only.
pub(crate) fn emit_method_site_call(
    ctx: &mut FnCtx<'_>,
    lookup: &SiteLookup,
    recv_box: &str,
    value: &str,
    lowered_args: &[String],
    MethodSiteIds {
        feedback_site,
        method_id,
    }: MethodSiteIds<'_>,
    args_buffer: impl FnOnce(&mut FnCtx<'_>) -> (String, String),
) -> String {
    if is_function_member_key(&lookup.property) {
        return emit_function_member_call(ctx, &lookup.property, value, recv_box, lowered_args);
    }
    let operands = SplitCall {
        value,
        recv_box,
        feedback_site,
        method_id,
    };
    let small = crate::verify_facts::in_cold_body();
    let has_direct_entry =
        crate::builtin_proto::builtin_method(&lookup.property, lowered_args.len()).is_some();
    if small && !has_direct_entry {
        return emit_split_runtime_call(ctx, operands, args_buffer);
    }
    let named_idx = ctx.new_block("msite.split_named");
    let merge_idx = ctx.new_block("msite.split_merge");
    let named_l = ctx.block_label(named_idx);
    let merge_l = ctx.block_label(merge_idx);
    let mut results: Vec<(String, String)> = Vec::new();
    let value_bits = ctx.block().bitcast_double_to_i64(value);
    if small {
        ctx.block().br(&named_l);
    } else {
        emit_function_value_call(
            ctx,
            &value_bits,
            recv_box,
            lowered_args,
            &lookup.lanes,
            CallExits {
                decline_l: &named_l,
                merge_l: &merge_l,
            },
            &mut results,
        );
    }
    // Not a plain function value: one runtime call dispatches by name or
    // calls the read value. A by-name answer for a key that names a builtin
    // method calls the builtin receiver's direct entry.
    ctx.current_block = named_idx;
    // MAPMIXED R-KIND-ARM: the lookup's Map arm is the kind-typed entry.
    if let Some(on_map) = &lookup.on_map {
        let map_idx = ctx.new_block("msite.split_map");
        let rest_idx = ctx.new_block("msite.split_named_rest");
        let map_l = ctx.block_label(map_idx);
        let rest_l = ctx.block_label(rest_idx);
        ctx.block().cond_br(on_map, &map_l, &rest_l);
        ctx.current_block = map_idx;
        let blk = ctx.block();
        let map = crate::expr::unbox_to_i64(blk, recv_box);
        let r = crate::lower_call::property_get::emit_map_kind_entry(
            blk,
            &lookup.property,
            &map,
            lowered_args,
        );
        results.push((r, blk.label.clone()));
        blk.br(&merge_l);
        ctx.current_block = rest_idx;
    }
    if has_direct_entry {
        let entry_idx = ctx.new_block("msite.split_builtin");
        let value_idx = ctx.new_block("msite.split_value");
        let entry_l = ctx.block_label(entry_idx);
        let value_l = ctx.block_label(value_idx);
        let named = emit_by_name_test(ctx.block(), &value_bits);
        ctx.block().cond_br(&named, &entry_l, &value_l);
        ctx.current_block = entry_idx;
        let looked_up = feedback_site.parse::<u64>().map(|site| {
            let bit = crate::runtime_abi::METHOD_SITE_LOOKED_UP;
            debug_assert_eq!(site & bit, 0, "a site's number leaves the bit free");
            ((site | bit) as i64).to_string()
        });
        let r = emit_slow_call(
            ctx,
            &lookup.property,
            recv_box,
            lowered_args,
            looked_up.as_deref().unwrap_or(feedback_site),
            method_id,
        );
        results.push((r, ctx.block().label.clone()));
        ctx.block().br(&merge_l);
        ctx.current_block = value_idx;
    }
    let r = emit_split_runtime_call(ctx, operands, args_buffer);
    results.push((r, ctx.block().label.clone()));
    ctx.block().br(&merge_l);
    ctx.current_block = merge_idx;
    let incoming: Vec<(&str, &str)> = results
        .iter()
        .map(|(v, l)| (v.as_str(), l.as_str()))
        .collect();
    ctx.block().phi(DOUBLE, &incoming)
}

struct SplitCall<'a> {
    value: &'a str,
    recv_box: &'a str,
    feedback_site: &'a str,
    method_id: &'a str,
}

/// `js_method_call_split`: calls the value the lookup read, or dispatches by
/// name.
fn emit_split_runtime_call(
    ctx: &mut FnCtx<'_>,
    call: SplitCall<'_>,
    args_buffer: impl FnOnce(&mut FnCtx<'_>) -> (String, String),
) -> String {
    let (args_ptr, argc) = args_buffer(ctx);
    let text = ctx.strings.pending_callee_text_operand();
    let mut operands = vec![
        (DOUBLE, call.value),
        (I64, call.feedback_site),
        (DOUBLE, call.recv_box),
        (I64, call.method_id),
        (PTR, args_ptr.as_str()),
        (I64, argc.as_str()),
    ];
    let entry = if text == "null" {
        "js_method_call_split"
    } else {
        operands.push((PTR, text.as_str()));
        "js_method_call_split_text"
    };
    ctx.block().call(DOUBLE, entry, &operands)
}

/// `call` and `apply`: the keys whose site reads the member's VALUE before
/// the arguments and hands it to one shared runtime stub per argument count
/// (`js_call_value*` / `js_apply_value*`), which compares the value's code
/// identity with the realm's own body and calls the receiver through its own
/// [[Call]]; any other value is called with the receiver as `this`.
pub(crate) fn is_function_member_key(property: &str) -> bool {
    matches!(property, "call" | "apply")
}

/// Most arguments a `call` stub takes in registers (`js_call_value0..4`,
/// `js_function_call0..4`); more go through a buffer (`_n`).
const CALL_STUB_ARGS: usize = 4;
/// Most arguments an `apply` stub takes in registers (`js_apply_value0..2`).
const APPLY_STUB_ARGS: usize = 2;

/// The call half of a `call`/`apply` site: the stub with the value read,
/// the receiver, the arguments and the site's callee text.
fn emit_function_member_call(
    ctx: &mut FnCtx<'_>,
    property: &str,
    value: &str,
    recv_box: &str,
    lowered_args: &[String],
) -> String {
    let (stem, regs) = if property == "call" {
        ("js_call_value", CALL_STUB_ARGS)
    } else {
        ("js_apply_value", APPLY_STUB_ARGS)
    };
    let text = ctx.strings.pending_callee_text_operand();
    let mut operands: Vec<(crate::types::LlvmType, String)> =
        vec![(DOUBLE, value.to_string()), (DOUBLE, recv_box.to_string())];
    let entry = if lowered_args.len() <= regs {
        operands.extend(lowered_args.iter().map(|a| (DOUBLE, a.clone())));
        format!("{stem}{}", lowered_args.len())
    } else {
        let (args_ptr, argc) = crate::lower_call::emit_method_args_buffer(ctx, lowered_args);
        operands.push((PTR, args_ptr));
        operands.push((I64, argc));
        format!("{stem}_n")
    };
    operands.push((PTR, text));
    let operands: Vec<(crate::types::LlvmType, &str)> =
        operands.iter().map(|(t, v)| (*t, v.as_str())).collect();
    ctx.block().call(DOUBLE, &entry, &operands)
}

/// Does the `apply` site hand its list to the `arguments` forwarder
/// (`js_arguments_forward_apply`): `f.apply(x, arguments)` on a deferred
/// binding or on a value typed as an `arguments` object?
pub(crate) fn apply_forwards_arguments(
    ctx: &FnCtx<'_>,
    property: &str,
    args: &[perry_hir::Expr],
) -> bool {
    property == "apply"
        && args.len() == 2
        && (crate::codegen::arguments::deferred_forward_apply_binding(ctx, &args[1]).is_some()
            || matches!(crate::type_analysis::static_type_of(ctx, &args[1]),
                Some(perry_hir::types::Type::Named(name)) if name == "__perry_arguments_object"))
}

/// `f.call(..)` / `f.apply(..)` whose arguments cannot observe WHEN the
/// member is read ([`args_may_observe_lookup`] is false): `f` and the
/// arguments are evaluated, then ONE runtime call reads the member and calls
/// it (`js_call_member*` / `js_apply_member*`). A function that inherits
/// the realm's own member is entered directly; any other receiver takes the
/// split site's read (a getter, a Proxy trap, a nullish receiver's
/// TypeError) and calls the value read. An `apply` past two arguments
/// evaluates the rest and ignores them.
pub(crate) fn lower_fused_function_member_call(
    ctx: &mut FnCtx<'_>,
    object: &perry_hir::Expr,
    property: &str,
    args: &[perry_hir::Expr],
    call_byte_offset: u32,
) -> anyhow::Result<String> {
    let mut roots = crate::rooting::open_rooted_group(1 + args.len());
    let recv_collects = crate::rooting::any_operand_may_collect(ctx, args.iter());
    let recv_idx = roots.lower(ctx, object, recv_collects)?;
    let mut idxs = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        let collects = crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
        idxs.push(roots.lower(ctx, a, collects)?);
    }
    let f = roots.reread(ctx, recv_idx)?;
    let mut lowered = Vec::with_capacity(idxs.len());
    for &idx in &idxs {
        lowered.push(roots.reread(ctx, idx)?);
    }
    let dir = crate::expr::agent_ptr::emit_agent_ptr_or(
        ctx,
        crate::runtime_abi::AGENT_PTR_SHAPE_DIR,
        EMPTY_SHAPE_DIR,
    );
    let key_idx = ctx.strings.intern(property);
    let key_handle = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let dispatch_global = ctx.strings.static_dispatch_global(key_idx);
    let method_id = crate::strings::emit_static_dispatch_id(ctx.block(), &dispatch_global);
    // A getter or a nullish receiver throws from the stub's read.
    crate::expr::calls::emit_call_location_at(ctx, call_byte_offset);
    let text = ctx.strings.pending_callee_text_operand();
    let (stem, regs) = if property == "call" {
        ("js_call_member", CALL_STUB_ARGS)
    } else {
        ("js_apply_member", APPLY_STUB_ARGS)
    };
    let mut operands: Vec<(crate::types::LlvmType, String)> = vec![(PTR, dir), (DOUBLE, f)];
    let entry = if lowered.len() <= regs {
        operands.extend(lowered.iter().map(|a| (DOUBLE, a.clone())));
        format!("{stem}{}", lowered.len())
    } else {
        let (args_ptr, argc) = crate::lower_call::emit_method_args_buffer(ctx, &lowered);
        operands.push((PTR, args_ptr));
        operands.push((I64, argc));
        format!("{stem}_n")
    };
    operands.push((PTR, key_handle));
    operands.push((I64, method_id));
    operands.push((PTR, text));
    let operands: Vec<(crate::types::LlvmType, &str)> =
        operands.iter().map(|(t, v)| (*t, v.as_str())).collect();
    let r = ctx.block().call(DOUBLE, &entry, &operands);
    roots.release(ctx);
    Ok(r)
}

/// `f.call(..)` / `f.apply(..)` whose facts prove the member read is
/// `Function.prototype`'s own `call` / `apply` (NativeMember on receivers
/// that inherit it, `function_member_calls`; never another builtin's member
/// of that name such as `Reflect.apply`, whose `f` is no function): no lookup
/// and no value test. `f` is evaluated, then the arguments left to
/// right (13.3.6.1 reads the member between them; the proof makes it the
/// fixed intrinsic, so that read is unobservable), then the intrinsic's
/// semantics with `f` as its receiver (`js_function_call*`,
/// `js_function_apply`: `f` is still called through its own [[Call]]). An
/// `apply` past two arguments evaluates the rest and ignores them.
/// `PERRY_VERIFY_FACTS=1` reads the member where the site would and stops on
/// any other value.
pub(crate) fn try_lower_proven_function_member_call(
    ctx: &mut FnCtx<'_>,
    callee: &perry_hir::Expr,
    args: &[perry_hir::Expr],
) -> anyhow::Result<Option<String>> {
    let perry_hir::Expr::PropertyGet {
        object, property, ..
    } = callee
    else {
        return Ok(None);
    };
    if !is_function_member_key(property)
        || !crate::builtin_proto::function_member_proven(ctx, callee)
    {
        return Ok(None);
    }
    crate::facts_consumed::used();
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::NativeMember,
        || serde_json::json!({ "key": property, "site": "function member call" }),
    );
    let mut roots = crate::rooting::open_rooted_group(1 + args.len());
    let recv_collects = crate::rooting::any_operand_may_collect(ctx, args.iter());
    let recv_idx = roots.lower(ctx, object, recv_collects)?;
    if crate::verify_facts::enabled() {
        let recv_box = roots.reread(ctx, recv_idx)?;
        let key_idx = ctx.strings.intern(property);
        let dispatch_global = ctx.strings.static_dispatch_global(key_idx);
        let method_id = crate::strings::emit_static_dispatch_id(ctx.block(), &dispatch_global);
        let looked = emit_method_site_lookup(ctx, property, &recv_box, &method_id, &[]);
        let apply = i32::from(property == "apply").to_string();
        let ok = ctx.block().call(
            I32,
            "js_function_member_is_intrinsic",
            &[(DOUBLE, &looked.value), (I32, &apply)],
        );
        let holds = ctx.block().icmp_ne(I32, &ok, "0");
        let miss = ctx.new_cold_block("fnmember.verify_miss");
        let next = ctx.new_block("fnmember.admitted");
        let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
        crate::verify_facts::tick(ctx);
        ctx.block().cond_br(&holds, &next_l, &miss_l);
        ctx.current_block = miss;
        let what = format!("the member .{property} read here is the realm's own");
        let site =
            crate::verify_facts::site_arg(ctx, &what, crate::verify_facts::Fact::NativeMember, &[]);
        let _ = crate::verify_facts::check(
            ctx,
            I32,
            "perry_wpfacts_check_miss",
            &[(DOUBLE, &looked.value)],
            &site,
        );
        ctx.block().unreachable();
        ctx.current_block = next;
    }
    let mut idxs = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        let collects = crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
        idxs.push(roots.lower(ctx, a, collects)?);
    }
    let f = roots.reread(ctx, recv_idx)?;
    let mut lowered = Vec::with_capacity(idxs.len());
    for &idx in &idxs {
        lowered.push(roots.reread(ctx, idx)?);
    }
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let r = if property == "apply" {
        let a0 = lowered
            .first()
            .cloned()
            .unwrap_or_else(|| undefined.clone());
        let a1 = lowered.get(1).cloned().unwrap_or_else(|| undefined.clone());
        ctx.block().call(
            DOUBLE,
            "js_function_apply",
            &[(DOUBLE, &f), (DOUBLE, &a0), (DOUBLE, &a1)],
        )
    } else if lowered.len() <= CALL_STUB_ARGS {
        let mut operands: Vec<(crate::types::LlvmType, &str)> = vec![(DOUBLE, f.as_str())];
        operands.extend(lowered.iter().map(|a| (DOUBLE, a.as_str())));
        ctx.block().call(
            DOUBLE,
            &format!("js_function_call{}", lowered.len()),
            &operands,
        )
    } else {
        let (args_ptr, argc) = crate::lower_call::emit_method_args_buffer(ctx, &lowered);
        ctx.block().call(
            DOUBLE,
            "js_function_call_n",
            &[(DOUBLE, &f), (PTR, &args_ptr), (I64, &argc)],
        )
    };
    roots.release(ctx);
    Ok(Some(r))
}
