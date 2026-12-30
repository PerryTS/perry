//! R5: a method call whose arms come from the site's own record.
//!
//! The facts name, per receiver class of the call, the one method body every
//! instance of the class resolves the key to: one holder, no own value, no
//! prototype write on the way (`ElisionFacts::class_method_calls`). Where
//! nothing but those instances (and `null` / `undefined`) reaches the
//! receiver, the class id selects the body: one load, a switch, a direct
//! call per distinct body. A receiver class that lacks the method (R-ABSENT-ARM,
//! `ClassMethodCall::absent`) selects a cold arm that throws. It needs no receiver binding and no entry of a
//! class in this module's table; a body another module defines is declared
//! with its own ABI.

use super::*;
use crate::expr::wpfacts_access;
use crate::lower_call::property_get::dynamic_dispatch::RestShape;
use crate::types::PTR;

/// The most distinct bodies a site switches over (each is one call with its
/// own argument list; past it the site is larger than the method lookup).
const SWITCH_BODIES: usize = 16;

/// R-ABSENT-ARM: the arm of a receiver class that lacks the method. The member
/// read gave `undefined` and the arguments have run, so the call throws
/// `<callee> is not a function` (ECMA-262 13.3.6.2 EvaluateCall steps 4-5); the
/// block ends in `unreachable`.
pub(super) fn emit_not_a_function(ctx: &mut FnCtx<'_>, property: &str, call_byte_offset: u32) {
    crate::expr::calls::emit_call_location_at(ctx, call_byte_offset);
    // The call site's callee text names the whole callee, as the runtime's
    // own lookup does; without one the method's name stands alone.
    let text = ctx
        .strings
        .pending_callee_text()
        .map_or_else(|| property.to_string(), |text| text.to_string());
    let idx = ctx.strings.intern(&text);
    let entry = ctx.strings.entry(idx);
    let (bytes, len) = (format!("@{}", entry.bytes_global), entry.byte_len);
    let blk = ctx.block();
    blk.call_void(
        "js_throw_type_error_not_a_function",
        &[
            (PTR, "null"),
            (I64, "0"),
            (PTR, &bytes),
            (I64, &len.to_string()),
        ],
    );
    blk.unreachable();
}

pub(super) fn try_lower(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    args: &[Expr],
    call_byte_offset: u32,
    member: &Expr,
) -> Result<Option<String>> {
    let Some((nullish, targets, absent)) =
        wpfacts_access::class_method_switch(ctx, object, member, property)
    else {
        return Ok(None);
    };
    let Expr::PropertyGet { byte_offset, .. } = member else {
        return Ok(None);
    };
    let mut bodies: Vec<(&str, crate::DirectAbi)> = Vec::new();
    for (_, symbol, abi) in &targets {
        if symbol.starts_with("perry_static_") {
            return Ok(None);
        }
        if !bodies.iter().any(|(s, _)| s == symbol) {
            bodies.push((symbol, *abi));
        }
    }
    if bodies.len() > SWITCH_BODIES {
        return Ok(None);
    }
    for (symbol, abi) in &bodies {
        // A class of this module defines its method, an imported one has it
        // declared already (`method_registry.rs`).
        if !ctx.methods.values().any(|f| f == symbol) {
            let params = vec![DOUBLE; abi.params as usize + 1];
            ctx.pending_declares
                .push((symbol.to_string(), DOUBLE, params));
        }
    }
    crate::facts_consumed::used();

    let bundles = bodies
        .iter()
        .any(|(_, abi)| abi.rest || abi.synthetic_arguments);
    let mut roots = crate::rooting::open_rooted_group(1 + args.len());
    let recv_collects = bundles || crate::rooting::any_operand_may_collect(ctx, args.iter());
    let recv_idx = roots.lower(ctx, object, recv_collects)?;
    if nullish {
        let recv = roots.reread(ctx, recv_idx)?;
        wpfacts_access::emit_nullish_throw_test(ctx, object, &recv, property, *byte_offset, None);
    }
    let mut arg_idxs = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        let collects =
            bundles || crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
        arg_idxs.push(roots.lower(ctx, a, collects)?);
    }
    let recv_box = roots.reread(ctx, recv_idx)?;
    let mut user_args = Vec::with_capacity(args.len());
    for &idx in &arg_idxs {
        user_args.push(roots.reread(ctx, idx)?);
    }

    let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let call = |ctx: &mut FnCtx<'_>, (symbol, abi): (&str, crate::DirectAbi)| {
        let direct = build_direct_method_args(
            ctx,
            &recv_box,
            &user_args,
            RestShape {
                has_rest: abi.rest,
                has_synthetic_arguments: abi.synthetic_arguments,
                has_user_rest: abi.user_rest,
                arguments_length_only: false,
            },
            abi.params as usize,
            &undefined,
        );
        let slices: Vec<(crate::types::LlvmType, &str)> =
            direct.iter().map(|s| (DOUBLE, s.as_str())).collect();
        crate::codegen::closed_targets::note_closed_call(ctx.func, symbol, bodies.len());
        ctx.block().call(DOUBLE, symbol, &slices)
    };

    let witness = crate::verify_facts::witnesses();
    if bodies.len() == 1 && absent.is_empty() && !witness {
        let value = call(ctx, bodies[0]);
        roots.release(ctx);
        return Ok(Some(value));
    }

    crate::verify_facts::tick(ctx);
    let class_id = wpfacts_access::emit_class_id(ctx, &recv_box, false);
    let merge_idx = ctx.new_block("classswitch.merge");
    let merge = ctx.block_label(merge_idx);
    let arms: Vec<usize> = (0..bodies.len())
        .map(|i| ctx.new_block(&format!("classswitch.body{i}")))
        .collect();
    let body_of = |symbol: &str| {
        bodies
            .iter()
            .position(|(s, _)| *s == symbol)
            .expect("every target's body is listed")
    };
    // The receiver is one of the classes, so the last body is the default; a
    // verification build lists every class and its default is the witness.
    let miss_idx = witness.then(|| ctx.new_cold_block("classswitch.miss"));
    let last = bodies.len() - 1;
    let default = ctx.block_label(miss_idx.unwrap_or(arms[last]));
    let mut switch = format!("switch i32 {class_id}, label %{default} [");
    for (class, symbol, _) in &targets {
        let body = body_of(symbol);
        if witness || body != last {
            switch.push_str(&format!(
                " i32 {class}, label %{}",
                ctx.block_label(arms[body])
            ));
        }
    }
    let absent_idx = (!absent.is_empty()).then(|| ctx.new_cold_block("classswitch.absent"));
    if let Some(absent_idx) = absent_idx {
        for class in &absent {
            switch.push_str(&format!(
                " i32 {class}, label %{}",
                ctx.block_label(absent_idx)
            ));
        }
    }
    switch.push_str(" ]");
    ctx.block().emit_raw(switch);
    ctx.block().mark_terminated();

    if let Some(absent_idx) = absent_idx {
        ctx.current_block = absent_idx;
        emit_not_a_function(ctx, property, call_byte_offset);
    }

    if let Some(miss_idx) = miss_idx {
        ctx.current_block = miss_idx;
        let ids: Vec<u32> = targets
            .iter()
            .map(|(class, ..)| *class)
            .chain(absent.iter().copied())
            .collect();
        let site = crate::verify_facts::site_arg(
            ctx,
            &format!("method .{property} receiver class_ids={ids:?}"),
            crate::verify_facts::Fact::Receiver,
            &ids,
        );
        let _ = crate::verify_facts::check(
            ctx,
            I32,
            "perry_wpfacts_check_miss",
            &[(DOUBLE, &recv_box)],
            &site,
        );
        ctx.block().unreachable();
    }
    let mut incoming: Vec<(String, String)> = Vec::new();
    for (i, &arm) in arms.iter().enumerate() {
        ctx.current_block = arm;
        let value = call(ctx, bodies[i]);
        if !ctx.block().is_terminated() {
            let end = ctx.block().label.clone();
            ctx.block().br(&merge);
            incoming.push((value, end));
        }
    }
    ctx.current_block = merge_idx;
    let phi: Vec<(&str, &str)> = incoming
        .iter()
        .map(|(v, l)| (v.as_str(), l.as_str()))
        .collect();
    let value = ctx.block().phi(DOUBLE, &phi);
    roots.release(ctx);
    Ok(Some(value))
}
