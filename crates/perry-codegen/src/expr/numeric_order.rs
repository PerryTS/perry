//! Bridge the structural sign proof to the solved whole-program callee facts.
use super::FnCtx;
use perry_hir::{
    Expr,
    analysis::{NumericCallable, NumericOrder, numeric_order_with},
};

pub(super) fn numeric_order(ctx: &FnCtx<'_>, comparator: &Expr) -> Option<NumericOrder> {
    numeric_order_with(comparator, &|callee| {
        let (id, closure) = match callee {
            Expr::FuncRef(id) => (*id, false),
            Expr::LocalGet(local) => {
                if ctx.wpfacts_off {
                    return None;
                }
                let [body] = ctx.wpfacts.local_bodies.get(local)?.as_slice() else {
                    return None;
                };
                crate::verify_facts::consumed(
                    crate::verify_facts::Fact::NumericBody,
                    || serde_json::json!({"local":local,"body":body.func_id}),
                );
                crate::facts_consumed::used();
                // FVA closes the values, not the temporal dead zone. A direct
                // enclosing statement must also have initialized this binding.
                if !ctx.initialized_lets.ready.is_ready(*local) {
                    return None;
                }
                (body.func_id, body.closure)
            }
            _ => return None,
        };
        if closure {
            let (_, expr) = ctx.numeric_order_closures.iter().find(|(i, _)| *i == id)?;
            NumericCallable::closure(expr)
        } else {
            NumericCallable::function(ctx.numeric_order_functions.iter().find(|f| f.id == id)?)
        }
    })
}

/// Simple parameter lists initialize all bindings before body entry. Defaults
/// desugar into body statements; do not claim readiness ahead of that work.
pub(crate) fn parameters_ready(ctx: &mut FnCtx<'_>, params: &[perry_hir::Param]) {
    if params
        .iter()
        .any(|p| p.default.is_some() || p.is_rest || p.arguments_object.is_some())
    {
        return;
    }
    ctx.initialized_lets.ready.push_list();
    for param in params {
        ctx.initialized_lets.ready.note_stored(param.id);
        ctx.initialized_lets.ready.settle([param.id]);
    }
}
