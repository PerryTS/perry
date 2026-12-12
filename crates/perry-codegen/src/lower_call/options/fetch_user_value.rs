//! A local the HIR typed as a fetch `Response` (`const r = await fetch(u)`)
//! holds whatever the global `fetch` returned, and a program may replace
//! that global (a test stub returning `{ ok, json() }`). Its Response
//! members therefore take the native FFI only when the value is not an
//! ordinary heap object; a userland object gets the generic member access.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::{lower_expr, FnCtx};
use crate::types::{DOUBLE, I32};

const RESPONSE_GETTERS: &[&str] = &[
    "status",
    "statusText",
    "ok",
    "type",
    "url",
    "redirected",
    "bodyUsed",
    "headers",
    "body",
];
const RESPONSE_METHODS: &[&str] = &[
    "text",
    "json",
    "clone",
    "textStream",
    "arrayBuffer",
    "blob",
    "bytes",
    "formData",
];
const HEADERS_METHODS: &[&str] = &[
    "set",
    "append",
    "get",
    "has",
    "delete",
    "forEach",
    "getSetCookie",
    "keys",
    "values",
    "entries",
];

fn property(object: Expr, name: &str) -> Expr {
    Expr::PropertyGet {
        object: Box::new(object),
        property: name.to_string(),
        byte_offset: 0,
        byte_end: 0,
    }
}

fn call(callee: Expr, args: &[Expr]) -> Expr {
    Expr::Call {
        callee: Box::new(callee),
        args: args.to_vec(),
        type_args: Vec::new(),
        byte_offset: 0,
        byte_end: 0,
        callee_text: None,
    }
}

/// For a Response member on a local, or a Headers method on that local's
/// `.headers`: the local and the generic form of the whole access.
pub(super) fn userland_fallback<'a>(
    module: &str,
    method: &str,
    recv: &'a Expr,
    args: &[Expr],
) -> Option<(&'a Expr, Expr)> {
    match (module, recv) {
        ("fetch", Expr::LocalGet(_)) => {
            if RESPONSE_GETTERS.contains(&method) {
                Some((recv, property(recv.clone(), method)))
            } else if RESPONSE_METHODS.contains(&method) {
                Some((recv, call(property(recv.clone(), method), args)))
            } else {
                None
            }
        }
        (
            "Headers",
            Expr::NativeMethodCall {
                module: inner_module,
                method: inner_method,
                object: Some(base),
                ..
            },
        ) if inner_module == "fetch"
            && inner_method == "headers"
            && matches!(base.as_ref(), Expr::LocalGet(_))
            && HEADERS_METHODS.contains(&method) =>
        {
            let headers = property(base.as_ref().clone(), "headers");
            Some((base.as_ref(), call(property(headers, method), args)))
        }
        _ => None,
    }
}

/// `js_fetch_is_userland_object(base) ? <generic> : <native>`.
pub(super) fn lower_guarded(
    ctx: &mut FnCtx<'_>,
    base: &Expr,
    generic: &Expr,
    native: impl FnOnce(&mut FnCtx<'_>) -> Result<Option<String>>,
) -> Result<String> {
    let base_value = lower_expr(ctx, base)?;
    let flag = ctx
        .block()
        .call(I32, "js_fetch_is_userland_object", &[(DOUBLE, &base_value)]);
    let is_user = ctx.block().icmp_ne(I32, &flag, "0");
    let user_idx = ctx.new_block("fetch.userland");
    let native_idx = ctx.new_block("fetch.native");
    let merge_idx = ctx.new_block("fetch.merge");
    let user_label = ctx.block_label(user_idx);
    let native_label = ctx.block_label(native_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&is_user, &user_label, &native_label);

    ctx.current_block = user_idx;
    let user_value = lower_expr(ctx, generic)?;
    let user_end = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = native_idx;
    let native_value = match native(ctx)? {
        Some(value) => value,
        None => lower_expr(ctx, generic)?,
    };
    let native_end = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = merge_idx;
    Ok(ctx.block().phi(
        DOUBLE,
        &[(&user_value, &user_end), (&native_value, &native_end)],
    ))
}
