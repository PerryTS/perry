//! `Atomics.<op>(...)` namespace static calls.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::nanbox::double_literal;

fn is_global_this_atomics_expr(e: &Expr) -> bool {
    matches!(
        e,
        Expr::PropertyGet { object, property, .. }
            if property == "Atomics" && matches!(object.as_ref(), Expr::GlobalGet(_))
    )
}

pub fn try_lower_atomics_static_call(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let Expr::PropertyGet {
        object, property, ..
    } = callee
    else {
        return Ok(None);
    };
    if !is_global_this_atomics_expr(object) {
        return Ok(None);
    }

    let (runtime_fn, arity) = match property.as_str() {
        "load" => ("js_atomics_load", 2),
        "isLockFree" => ("js_atomics_is_lock_free", 1),
        "store" => ("js_atomics_store", 3),
        "add" => ("js_atomics_add", 3),
        "sub" => ("js_atomics_sub", 3),
        "and" => ("js_atomics_and", 3),
        "or" => ("js_atomics_or", 3),
        "xor" => ("js_atomics_xor", 3),
        "exchange" => ("js_atomics_exchange", 3),
        "compareExchange" => ("js_atomics_compare_exchange", 4),
        "notify" => ("js_atomics_notify", 3),
        "wait" => ("js_atomics_wait", 4),
        "waitAsync" => ("js_atomics_wait_async", 4),
        _ => return Ok(None),
    };

    let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    // #11789 sweep: every argument, the surplus ones included, is evaluated
    // left to right and each is held across the ones after it, so they are
    // one group read back below the last.
    let (lowered_all, group) = super::lower_call_args_rooted(ctx, args)?;
    let lowered: Vec<String> = (0..arity)
        .map(|i| {
            lowered_all
                .get(i)
                .cloned()
                .unwrap_or_else(|| undefined.clone())
        })
        .collect();

    let mut runtime_call = |ctx: &mut FnCtx<'_>| runtime_call(ctx, runtime_fn, &lowered);
    // R-ATOMICS-INLINE: an element operation on a declared integer typed
    // array is one seq_cst instruction behind the receiver, index and operand
    // tests; every miss makes the call below with the same arguments.
    let result = super::atomics_inline::try_emit(ctx, property, args, &lowered, &mut runtime_call)
        .unwrap_or_else(|| runtime_call(ctx));
    group.release(ctx);
    Ok(Some(result))
}

/// The call of the runtime body `runtime_fn` (`js_atomics_*`) with the
/// evaluated arguments. The natives are JS bodies (the function objects
/// `Atomics.load` &c. run): no environment, and they never read their
/// receiver.
pub(crate) fn runtime_call(ctx: &mut FnCtx<'_>, runtime_fn: &str, lowered: &[String]) -> String {
    crate::expr::body_call::emit_js_body_call(
        ctx.block(),
        crate::expr::body_call::JsBody::Symbol(runtime_fn),
        "0",
        crate::expr::body_call::JS_THIS_UNDEFINED,
        lowered,
    )
}
