//! Receiver-shape predicates that route a `for await` / `for...of` target to a
//! native async-iteration arm (web `ReadableStream`, node:stream `Readable`,
//! `FileHandle.readLines`, `fs.Dir`, `fs.promises.glob`, readline). Split out of
//! `stmt_loops.rs` to keep it under the 2,000-line cap (#10750).

use crate::types::Type;
use swc_ecma_ast as ast;

use super::super::LoweringContext;

fn unwrap_stream_expr(mut expr: &ast::Expr) -> &ast::Expr {
    loop {
        expr = match expr {
            ast::Expr::TsAs(ts_as) => &ts_as.expr,
            ast::Expr::TsNonNull(non_null) => &non_null.expr,
            ast::Expr::TsConstAssertion(assertion) => &assertion.expr,
            ast::Expr::TsTypeAssertion(assertion) => &assertion.expr,
            ast::Expr::Paren(paren) => &paren.expr,
            _ => break,
        };
    }
    expr
}

pub(crate) fn web_readable_stream_values_receiver(expr: &ast::Expr) -> Option<&ast::Expr> {
    let ast::Expr::Call(call) = unwrap_stream_expr(expr) else {
        return None;
    };
    let ast::Callee::Expr(callee_expr) = &call.callee else {
        return None;
    };
    let ast::Expr::Member(member) = callee_expr.as_ref() else {
        return None;
    };
    if !matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym.as_ref() == "values") {
        return None;
    }
    Some(member.obj.as_ref())
}

pub(crate) fn is_web_readable_stream_expr(ctx: &LoweringContext, expr: &ast::Expr) -> bool {
    match unwrap_stream_expr(expr) {
        ast::Expr::Ident(ident) => {
            let name = ident.sym.as_ref();
            matches!(
                ctx.lookup_native_instance(name),
                Some((_, "ReadableStream"))
            ) || matches!(
                ctx.lookup_local_type(name),
                Some(Type::Named(n)) if n == "ReadableStream"
            )
        }
        ast::Expr::New(new_expr) => matches!(
            new_expr.callee.as_ref(),
            ast::Expr::Ident(callee) if callee.sym.as_ref() == "ReadableStream"
        ),
        _ => false,
    }
}

fn strip_for_of_expr_wrappers(mut expr: &ast::Expr) -> &ast::Expr {
    loop {
        expr = match expr {
            ast::Expr::TsAs(x) => &x.expr,
            ast::Expr::TsNonNull(x) => &x.expr,
            ast::Expr::TsConstAssertion(x) => &x.expr,
            ast::Expr::Paren(x) => &x.expr,
            _ => return expr,
        };
    }
}

fn is_node_readable_class_ref(expr: &ast::Expr) -> bool {
    match strip_for_of_expr_wrappers(expr) {
        ast::Expr::Ident(ident) => ident.sym.as_ref() == "Readable",
        ast::Expr::Member(member) => {
            matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym.as_ref() == "Readable")
        }
        _ => false,
    }
}

fn is_node_readable_static_factory(expr: &ast::Expr) -> bool {
    let ast::Expr::Call(call) = strip_for_of_expr_wrappers(expr) else {
        return false;
    };
    let ast::Callee::Expr(callee) = &call.callee else {
        return false;
    };
    let ast::Expr::Member(member) = strip_for_of_expr_wrappers(callee.as_ref()) else {
        return false;
    };
    let ast::MemberProp::Ident(prop) = &member.prop else {
        return false;
    };
    matches!(prop.sym.as_ref(), "from" | "of") && is_node_readable_class_ref(&member.obj)
}

pub(crate) fn is_node_readable_expr(ctx: &LoweringContext, expr: &ast::Expr) -> bool {
    is_node_readable_static_factory(expr)
        || is_node_readable_helper_chain(ctx, expr)
        || matches!(
            crate::lower_types::infer_type_from_expr(strip_for_of_expr_wrappers(expr), ctx),
            Type::Named(name) if name == "Readable"
        )
}

fn is_node_readable_helper_chain(ctx: &LoweringContext, expr: &ast::Expr) -> bool {
    let ast::Expr::Call(call) = strip_for_of_expr_wrappers(expr) else {
        return false;
    };
    let ast::Callee::Expr(callee) = &call.callee else {
        return false;
    };
    let ast::Expr::Member(member) = strip_for_of_expr_wrappers(callee.as_ref()) else {
        return false;
    };
    let ast::MemberProp::Ident(prop) = &member.prop else {
        return false;
    };
    match prop.sym.as_ref() {
        "from" | "of" => is_node_readable_class_ref(&member.obj),
        "map" | "filter" | "flatMap" | "take" | "drop" | "compose" => {
            is_node_readable_expr(ctx, &member.obj)
        }
        _ => false,
    }
}

pub(super) fn is_node_readable_for_await_target(ctx: &LoweringContext, expr: &ast::Expr) -> bool {
    is_node_readable_expr(ctx, expr)
}

pub(super) fn is_filehandle_readlines_for_await_target(
    ctx: &LoweringContext,
    expr: &ast::Expr,
) -> bool {
    matches!(
        crate::lower_types::infer_type_from_expr(strip_for_of_expr_wrappers(expr), ctx),
        Type::Named(name) if name == crate::lower_types::FILEHANDLE_READLINES_ITERATOR_TYPE
    )
}

fn is_fs_dir_type(ty: Type) -> bool {
    matches!(ty, Type::Named(name) if name == "Dir" || name == "fs.Dir")
}

pub(crate) fn is_fs_dir_for_await_target(ctx: &LoweringContext, expr: &ast::Expr) -> bool {
    let expr = strip_for_of_expr_wrappers(expr);
    if is_fs_dir_type(crate::lower_types::infer_type_from_expr(expr, ctx)) {
        return true;
    }

    let ast::Expr::Call(call) = expr else {
        return false;
    };
    let ast::Callee::Expr(callee) = &call.callee else {
        return false;
    };
    let ast::Expr::Member(member) = strip_for_of_expr_wrappers(callee.as_ref()) else {
        return false;
    };
    if !matches!(&member.prop, ast::MemberProp::Ident(prop) if prop.sym.as_ref() == "entries") {
        return false;
    }
    is_fs_dir_type(crate::lower_types::infer_type_from_expr(
        strip_for_of_expr_wrappers(&member.obj),
        ctx,
    ))
}

pub(super) fn is_fs_promises_glob_for_await_target(
    ctx: &LoweringContext,
    expr: &ast::Expr,
) -> bool {
    let ast::Expr::Call(call) = strip_for_of_expr_wrappers(expr) else {
        return false;
    };
    let ast::Callee::Expr(callee_expr) = &call.callee else {
        return false;
    };
    match strip_for_of_expr_wrappers(callee_expr.as_ref()) {
        ast::Expr::Ident(ident) => {
            ctx.lookup_native_module(ident.sym.as_ref())
                .is_some_and(|(module, method)| {
                    module.strip_prefix("node:").unwrap_or(module) == "fs/promises"
                        && method == Some("glob")
                })
                || ctx.lookup_imported_func(ident.sym.as_ref()) == Some("glob")
        }
        ast::Expr::Member(member) => {
            let ast::MemberProp::Ident(prop) = &member.prop else {
                return false;
            };
            if prop.sym.as_ref() != "glob" {
                return false;
            }
            match strip_for_of_expr_wrappers(&member.obj) {
                ast::Expr::Ident(obj) => {
                    ctx.lookup_native_module(obj.sym.as_ref())
                        .is_some_and(|(module, method)| {
                            method.is_none()
                                && module.strip_prefix("node:").unwrap_or(module) == "fs/promises"
                        })
                        || ctx
                            .lookup_builtin_module_alias(obj.sym.as_ref())
                            .is_some_and(|module| {
                                module.strip_prefix("node:").unwrap_or(module) == "fs/promises"
                            })
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// `for await (const line of rl)` where `rl = readline.createInterface(...)`.
/// The interface is registered as a `("readline", "Interface")` native
/// instance, so its method calls (`.on`, `.close`, and now `.iterator`)
/// dispatch to the readline runtime. Mirrors the node:stream Readable arm.
pub(crate) fn is_readline_interface_for_await_target(
    ctx: &LoweringContext,
    expr: &ast::Expr,
) -> bool {
    matches!(
        strip_for_of_expr_wrappers(expr),
        ast::Expr::Ident(ident)
            if matches!(
                ctx.lookup_native_instance(ident.sym.as_ref()),
                Some(("readline", "Interface"))
            )
    )
}
