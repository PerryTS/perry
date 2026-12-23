//! `new X(..)` of a built-in constructor the program replaces on the global
//! object (`globalThis.Date = f; new Date()`).
//!
//! `new X` evaluates the identifier `X`, a read of the global object, each time
//! (ECMA-262 13.3.5.1.1 step 2, 9.1.1.4.6). `lower_new` allocates a built-in
//! by its name instead, which is the same value only while nothing replaces
//! it. The rule is the one for calls (`expr_call::patched_builtin_call`), from
//! the same scan: a constructor the program stores on the global object by name
//! ([`global_constructor_written`]) is read from it. Every other `new X` stays
//! direct; it does not see a store under a run-time key, or of the name onto an
//! object the scan could not tell from the global.

use anyhow::Result;
use swc_ecma_ast as ast;

use super::super::expr_call::report_written_builtin;
use super::super::LoweringContext;
use super::{
    global_name_has_user_binding, global_property_new_dynamic,
    is_reified_global_builtin_constructor, lower_new_spread_args, lower_optional_args,
    peel_new_callee,
};
use crate::ir::Expr;
use crate::patched_builtins::{global_constructor_written, static_member_name};

/// The built-in constructor `new_expr` names on the global object: a bare `X`
/// that no binding shadows, or `globalThis.X`. `Function` keeps its own
/// lowering, which records the dynamic code it creates.
fn named_constructor(ctx: &LoweringContext, new_expr: &ast::NewExpr) -> Option<String> {
    let name = match peel_new_callee(new_expr.callee.as_ref()) {
        ast::Expr::Ident(id) => {
            let name = id.sym.as_ref();
            if ctx.dead_binding_named(name).is_some()
                || ctx.lookup_native_module(name).is_some()
                || global_name_has_user_binding(ctx, name)
            {
                return None;
            }
            name.to_string()
        }
        ast::Expr::Member(member) => {
            let ast::Expr::Ident(root) = peel_new_callee(member.obj.as_ref()) else {
                return None;
            };
            if !matches!(root.sym.as_ref(), "globalThis" | "global")
                || ctx.shadows_unqualified_global(root.sym.as_ref())
            {
                return None;
            }
            static_member_name(&member.prop)?
        }
        _ => return None,
    };
    (name != "Function" && is_reified_global_builtin_constructor(&name)).then_some(name)
}

/// Does `new_expr` construct the value of a global the program replaces? The
/// result then has no built-in type.
pub(crate) fn constructs_written_global(ctx: &LoweringContext, new_expr: &ast::NewExpr) -> bool {
    named_constructor(ctx, new_expr).is_some_and(|name| global_constructor_written(&name))
}

/// `new X(..)` of a written constructor: construct the value of the global.
/// With facts on, a read that is proven to give the built-in is direct again.
pub(super) fn try_written_new(
    ctx: &mut LoweringContext,
    new_expr: &ast::NewExpr,
) -> Result<Option<Expr>> {
    let Some(name) = named_constructor(ctx, new_expr).filter(|n| global_constructor_written(n))
    else {
        return Ok(None);
    };
    report_written_builtin(&format!("new.{name}"), None, &name);
    let byte_offset = new_expr.span.lo.0;
    // A bare name whose global was deleted is a ReferenceError, `globalThis.X`
    // then reads `undefined`.
    let bare = matches!(
        peel_new_callee(new_expr.callee.as_ref()),
        ast::Expr::Ident(_)
    );
    let read = |args: Vec<Expr>| {
        let mut construct = global_property_new_dynamic(&name, args, byte_offset);
        if let (true, Expr::NewDynamic { callee, .. }) = (bare, &mut construct) {
            **callee = crate::lower::unresolved_global_get_expr(name.clone(), byte_offset);
        }
        construct
    };
    let args = new_expr.args.as_deref();
    if args.is_some_and(|args| args.iter().any(|a| a.spread.is_some())) {
        let args = lower_new_spread_args(ctx, args.unwrap_or_default())?;
        let Expr::NewDynamic { callee, .. } = read(Vec::new()) else {
            return Ok(None);
        };
        return Ok(Some(Expr::NewDynamicSpread {
            byte_end: 0,
            callee,
            args,
            byte_offset,
            callee_text: None,
        }));
    }
    let args = lower_optional_args(ctx, args)?;
    Ok(Some(read(args)))
}
