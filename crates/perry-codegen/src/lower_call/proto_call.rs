//! R-PROTO-CALL: `o.k(args)` where `k` is a function expression stored on a
//! prototype object (`P.prototype.k = function (..) {..}`).

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::nanbox::double_literal;

/// `o.k(args)` whose every receiver finds `k` on its prototype chain as a
/// function object of one function expression (`ElisionFacts::proto_calls`),
/// when that body needs no function object (`FnCtx::env_free_closures`): a call
/// of the body with `o` as `this`.
///
/// 13.3.6.1 evaluates `o`, then reads the method, then evaluates the
/// arguments. The read runs no code and its value is known, before and after
/// the arguments, so nothing stands for it here.
pub(crate) fn try_lower(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let Expr::PropertyGet {
        object,
        property,
        byte_offset,
        ..
    } = callee
    else {
        return Ok(None);
    };
    if ctx.wpfacts_off
        || !super::proven_call::native_abi(ctx)
        || !perry_hir::method_call::named_site(property, *byte_offset)
        || ctx.is_static_class_this(object)
        || crate::expr::wpfacts_access::scalar_receiver(ctx, object)
    {
        return Ok(None);
    }
    let at = (*byte_offset, property.clone());
    let Some((body, nullable)) = ctx.wpfacts.proto_calls.get(&at).cloned() else {
        return Ok(None);
    };
    if !body.closure || !ctx.env_free_closures.contains(&body.func_id) {
        return Ok(None);
    }
    let Some(symbol) = super::proven_call::body_symbol(ctx, &body) else {
        return Ok(None);
    };
    crate::facts_consumed::used();
    // The receiver outlives the arguments, each argument the ones after it.
    let mut group = crate::rooting::open_rooted_group(1 + args.len());
    let collects = crate::rooting::any_operand_may_collect(ctx, args.iter());
    let recv_root = group.lower(ctx, object, collects)?;
    // The read of a member of `undefined` / `null` throws, before the arguments
    // (13.3.6.1, 6.2.5.5); a receiver tested before in this block is neither.
    if nullable && !crate::expr::wpfacts_access::tested_in_block(ctx, object) {
        let recv = group.reread(ctx, recv_root)?;
        crate::expr::wpfacts_access::emit_nullish_throw_test(
            ctx,
            object,
            &recv,
            property,
            *byte_offset,
            None,
        );
    }
    if crate::verify_facts::enabled() {
        let recv = group.reread(ctx, recv_root)?;
        super::property_get::witness_method_body(ctx, &recv, property, &symbol, &symbol, false);
    }
    let mut roots = Vec::with_capacity(args.len());
    for (i, a) in args.iter().enumerate() {
        let collects = crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
        roots.push(group.lower(ctx, a, collects)?);
    }
    let recv = group.reread(ctx, recv_root)?;
    let mut values = Vec::with_capacity(args.len());
    for r in roots {
        values.push(group.reread(ctx, r)?);
    }
    // A missing argument is `undefined`; one past the parameters was evaluated
    // and is not passed (the body reads no `arguments`).
    values.resize(
        body.params as usize,
        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
    );
    let this_bits = ctx.block().bitcast_double_to_i64(&recv);
    let value = super::early_branches::emit_known_closure_body_call(
        ctx,
        body.func_id,
        &symbol,
        "0",
        &this_bits,
        &values,
        args,
    );
    group.release(ctx);
    if std::env::var_os("PERRY_FACTS_REPORT").is_some() {
        eprintln!("# proto_call offset={byte_offset} callee={symbol}");
    }
    Ok(Some(value))
}
