//! Standalone helper functions for `new C(args)` lowering, extracted from
//! `expr_new.rs` so the trunk stays under the file-size budget. Pure code move
//! — no behavior change.

use crate::lower::expr_new_builtins::is_reified_global_builtin_constructor;
use crate::types::Type;
use anyhow::Result;
use swc_ecma_ast as ast;

use crate::ir::Expr;

use super::super::{LoweringContext, lower_expr};

/// Collect the compile-time-constant string fragments of a `+`-concatenation
/// (or template) expression, skipping any dynamic operands. Used to recognize a
/// runtime-constructed `new Function` body by its constant skeleton.
pub(crate) fn collect_const_string_parts(e: &ast::Expr, out: &mut String) {
    match e {
        ast::Expr::Lit(ast::Lit::Str(s)) => out.push_str(s.value.as_str().unwrap_or("")),
        ast::Expr::Bin(b) if b.op == ast::BinaryOp::Add => {
            collect_const_string_parts(&b.left, out);
            collect_const_string_parts(&b.right, out);
        }
        ast::Expr::Paren(p) => collect_const_string_parts(&p.expr, out),
        ast::Expr::Tpl(t) => {
            for q in &t.quasis {
                out.push_str(q.raw.as_str());
            }
        }
        // Dynamic operand (an identifier, call, etc.) — skip it.
        _ => {}
    }
}

/// Recognize depd's `wrapfunction` deprecation-wrapper shape:
/// `new Function("fn","log","deprecate","message","site",
///   '"use strict"\n'+"return function ("+a+") {"+
///   "log.call(deprecate, message, site)\n"+"return fn.apply(this, arguments)\n"+"}")`.
/// The five param-name args are constant string literals; only the body
/// (last arg) is runtime-constructed. The runtime `js_function_ctor_from_strings`
/// re-verifies the full template and returns the wrapped fn, so matching here
/// lets the site proceed to that recognizer instead of being deferred to a
/// throw-on-call value (which `send` invokes eagerly at Next.js startup).
pub(crate) fn is_depd_wrapfunction_shape(args: &[ast::ExprOrSpread]) -> bool {
    if args.len() != 6 {
        return false;
    }
    const PARAM_NAMES: [&str; 5] = ["fn", "log", "deprecate", "message", "site"];
    for (i, name) in PARAM_NAMES.iter().enumerate() {
        if args[i].spread.is_some() {
            return false;
        }
        match crate::eval_classifier::const_string_of(&args[i].expr) {
            Some(s) if s == *name => {}
            _ => return false,
        }
    }
    if args[5].spread.is_some() {
        return false;
    }
    let mut body = String::new();
    collect_const_string_parts(&args[5].expr, &mut body);
    body.contains("return function (")
        && body.contains("log.call(deprecate, message, site)")
        && body.contains("return fn.apply(this, arguments)")
}

/// Lower `new TextDecoder(label?, { fatal?, ignoreBOM? })` into
/// `Expr::TextDecoderNew { label, fatal, ignore_bom }`. Shared by
/// `expr_new.rs` (bound to a local) and `textencoder.rs` (inline
/// `new TextDecoder(...).decode(...)`).
///
/// `None` when the options are not an object literal of plain `key: value`
/// properties (`new TextDecoder(label, opts)`): the caller then constructs
/// through the runtime `TextDecoder`, which reads `fatal` and `ignoreBOM`
/// from whatever value it is given.
pub(crate) fn lower_text_decoder_new(
    ctx: &mut LoweringContext,
    args: Option<&[ast::ExprOrSpread]>,
) -> Result<Option<Expr>> {
    let mut fatal = Expr::Bool(false);
    let mut ignore_bom = Expr::Bool(false);
    let mut options = Vec::new();
    if let Some(opts) = args.and_then(|a| a.get(1)) {
        let ast::Expr::Object(obj) = opts.expr.as_ref() else {
            return Ok(None);
        };
        for prop in &obj.props {
            let ast::PropOrSpread::Prop(p) = prop else {
                return Ok(None);
            };
            let ast::Prop::KeyValue(kv) = p.as_ref() else {
                return Ok(None);
            };
            let key = match &kv.key {
                ast::PropName::Ident(i) => i.sym.to_string(),
                ast::PropName::Str(s) => s.value.as_str().unwrap_or("").to_string(),
                _ => return Ok(None),
            };
            options.push((key, kv.value.as_ref()));
        }
    }
    let label = match args.and_then(|a| a.first()) {
        Some(arg) => lower_expr(ctx, &arg.expr)?,
        None => Expr::Undefined,
    };
    for (key, value) in options {
        match key.as_str() {
            "fatal" => fatal = lower_expr(ctx, value)?,
            "ignoreBOM" => ignore_bom = lower_expr(ctx, value)?,
            _ => {}
        }
    }
    Ok(Some(Expr::TextDecoderNew {
        label: Box::new(label),
        fatal: Box::new(fatal),
        ignore_bom: Box::new(ignore_bom),
    }))
}

pub(crate) fn peel_new_callee(mut expr: &ast::Expr) -> &ast::Expr {
    loop {
        match expr {
            ast::Expr::Paren(paren) => expr = paren.expr.as_ref(),
            ast::Expr::TsAs(ts_as) => expr = ts_as.expr.as_ref(),
            ast::Expr::TsTypeAssertion(ts_ta) => expr = ts_ta.expr.as_ref(),
            ast::Expr::TsNonNull(ts_non_null) => expr = ts_non_null.expr.as_ref(),
            ast::Expr::TsConstAssertion(ts_const) => expr = ts_const.expr.as_ref(),
            _ => return expr,
        }
    }
}

pub(crate) fn nonconstructable_builtin_throw_expr(
    name: &str,
    mut args: Vec<Expr>,
    byte_offset: u32,
) -> Expr {
    let helper = match name {
        "Symbol" => "js_throw_symbol_constructor_type_error",
        "BigInt" => "js_throw_bigint_constructor_type_error",
        "Math" => "js_throw_math_constructor_type_error",
        "JSON" => "js_throw_json_constructor_type_error",
        // No primitive constructs: this `new` only runs `args` and throws.
        _ => {
            return Expr::NewDynamic {
                callee: Box::new(Expr::Undefined),
                args,
                byte_offset,
                byte_end: 0,
                callee_text: Some(name.into()),
                cjs_class_ref: None,
            };
        }
    };
    let throw_expr = Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: helper.to_string(),
            param_types: Vec::new(),
            return_type: Type::Any,
        }),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset,
        callee_text: None,
    };

    if args.is_empty() {
        throw_expr
    } else {
        args.push(throw_expr);
        Expr::Sequence(args)
    }
}

pub(crate) fn lower_optional_args(
    ctx: &mut LoweringContext,
    args: Option<&[ast::ExprOrSpread]>,
) -> Result<Vec<Expr>> {
    args.map(|args| {
        args.iter()
            .map(|a| lower_expr(ctx, &a.expr))
            .collect::<Result<Vec<_>>>()
    })
    .transpose()
    .map(|args| args.unwrap_or_default())
}

/// Lower a `new` argument list preserving spread positions as
/// `CallArg::Spread`, for the `NewDynamicSpread` path.
pub(crate) fn lower_new_spread_args(
    ctx: &mut LoweringContext,
    args: &[ast::ExprOrSpread],
) -> Result<Vec<crate::ir::CallArg>> {
    use crate::ir::CallArg;
    args.iter()
        .map(|a| {
            let e = lower_expr(ctx, &a.expr)?;
            Ok(if a.spread.is_some() {
                CallArg::Spread(e)
            } else {
                CallArg::Expr(e)
            })
        })
        .collect()
}

/// Does `new <callee>(...args)` construct the callee's value? Every such `new`
/// does: a spread has no positions a by-name construction could fill, so the
/// constructor is evaluated and called with the argument list (ECMA-262
/// 13.3.5.1.1 EvaluateNew). Two names keep their own spread lowering: a
/// built-in global (constructed from the global object; `Function` also records
/// its dynamic code) and `Worker` (its script is compiled with the program).
/// `callee` must already be peeled (see `peel_new_callee`).
pub(crate) fn spread_new_takes_the_value(ctx: &LoweringContext, callee: &ast::Expr) -> bool {
    let ast::Expr::Ident(ident) = callee else {
        return true;
    };
    let name = ident.sym.as_ref();
    if ctx.lookup_local(name).is_some()
        || ctx.lookup_class(&ctx.resolve_class_name(name)).is_some()
        || ctx.lookup_func(name).is_some()
        || ctx.lookup_imported_func(name).is_some()
        || global_name_has_user_binding(ctx, name)
    {
        return true;
    }
    if let Some((module, _)) = ctx.lookup_native_module(name) {
        return !is_worker_threads_module_name(module);
    }
    name != "Worker" && !is_reified_global_builtin_constructor(name)
}

pub(crate) fn lower_url_encoding_constructor(
    ctx: &mut LoweringContext,
    class_name: &str,
    args: Option<&[ast::ExprOrSpread]>,
) -> Result<Option<Expr>> {
    // The nodes below hold no further argument, and a `new` evaluates each one.
    let held = match class_name {
        "TextEncoder" => 0,
        "URLSearchParams" => 1,
        "URL" | "URLPattern" | "TextDecoder" => 2,
        _ => usize::MAX,
    };
    // `new URL()` throws where the constructor runs, which counts its arguments.
    let missing = class_name == "URL" && args.is_none_or(|args| args.is_empty());
    if missing || args.is_some_and(|args| args.len() > held) {
        let args = lower_optional_args(ctx, args)?;
        return Ok(Some(global_property_new_dynamic(class_name, args, 0)));
    }
    match class_name {
        "URL" => {
            let args = lower_optional_args(ctx, args)?;
            let mut args_iter = args.into_iter();
            let url_arg = args_iter.next().unwrap_or(Expr::Undefined);
            let base_arg = args_iter.next();
            Ok(Some(Expr::UrlNew {
                url: Box::new(url_arg),
                base: base_arg.map(Box::new),
            }))
        }
        "URLSearchParams" => {
            let args = lower_optional_args(ctx, args)?;
            let init_arg = args.into_iter().next();
            Ok(Some(Expr::UrlSearchParamsNew(init_arg.map(Box::new))))
        }
        "URLPattern" => {
            let args = lower_optional_args(ctx, args)?;
            let mut args_iter = args.into_iter();
            let input = args_iter.next().unwrap_or(Expr::Undefined);
            let base = args_iter.next();
            Ok(Some(Expr::UrlPatternNew {
                input: Box::new(input),
                base: base.map(Box::new),
            }))
        }
        "TextEncoder" => Ok(Some(Expr::TextEncoderNew)),
        "TextDecoder" => lower_text_decoder_new(ctx, args),
        _ => Ok(None),
    }
}

pub(crate) fn is_url_encoding_constructor_name(name: &str) -> bool {
    matches!(
        name,
        "URL" | "URLSearchParams" | "URLPattern" | "TextEncoder" | "TextDecoder"
    )
}

pub(crate) fn is_worker_messaging_constructor_name(name: &str) -> bool {
    matches!(name, "MessageChannel" | "BroadcastChannel")
}

/// WorkerNew is also the signal that makes module collection retain the child entry.
pub(crate) fn lower_imported_worker_threads_new(
    ctx: &mut LoweringContext,
    local_name: &str,
    new_expr: &ast::NewExpr,
) -> Result<Option<Expr>> {
    let export = ctx
        .lookup_native_module(local_name)
        .filter(|(module, _)| is_worker_threads_module_name(module))
        .and_then(|(_, export)| export.map(str::to_owned));
    match export.as_deref() {
        Some("Worker") => lower_worker_new(ctx, new_expr).map(Some),
        Some(name) if is_worker_messaging_constructor_name(name) => {
            lower_worker_messaging_new(ctx, name, new_expr.args.as_deref(), new_expr.span.lo.0)
                .map(Some)
        }
        _ => Ok(None),
    }
}

pub(crate) fn lower_worker_messaging_new(
    ctx: &mut LoweringContext,
    class_name: &str,
    args: Option<&[ast::ExprOrSpread]>,
    byte_offset: u32,
) -> Result<Expr> {
    if class_name == "BroadcastChannel" {
        let callee = Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset,
            object: Box::new(Expr::NativeModuleRef("worker_threads".to_string())),
            property: class_name.to_string(),
        });
        if let Some(args) = args.filter(|args| args.iter().any(|arg| arg.spread.is_some())) {
            return Ok(Expr::NewDynamicSpread {
                byte_end: 0,
                callee,
                args: lower_new_spread_args(ctx, args)?,
                byte_offset: 0,
                callee_text: None,
            });
        }
        return Ok(Expr::NewDynamic {
            cjs_class_ref: None,
            byte_end: 0,
            callee,
            args: lower_optional_args(ctx, args)?,
            byte_offset: 0,
            callee_text: None,
        });
    }
    Ok(Expr::NativeMethodCall {
        byte_offset,
        module: "worker_threads".to_string(),
        class_name: None,
        object: None,
        method: class_name.to_string(),
        args: lower_optional_args(ctx, args)?,
    })
}

pub(crate) fn lower_worker_new(ctx: &mut LoweringContext, new_expr: &ast::NewExpr) -> Result<Expr> {
    // Parse `eval: true` from the raw AST options object BEFORE lowering (the
    // lowered options become an anonymous shape-class `New`, which is much
    // harder to inspect). This is the authoritative eval-mode signal.
    let is_eval = worker_options_is_eval(new_expr);
    let args = new_expr
        .args
        .as_ref()
        .map(|args| {
            args.iter()
                .map(|a| lower_expr(ctx, &a.expr))
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?
        .unwrap_or_default();
    let mut args = args.into_iter();
    let filename = args.next().unwrap_or(Expr::Undefined);
    let options = args.next().map(Box::new);
    Ok(Expr::WorkerNew {
        partial: false,
        paths: Vec::new(),
        filename: Box::new(filename),
        options,
        is_eval,
    })
}

/// True when `new Worker(src, { eval: true })` — the second argument is an
/// object literal with a literal `eval: true` member.
fn worker_options_is_eval(new_expr: &ast::NewExpr) -> bool {
    let Some(args) = new_expr.args.as_ref() else {
        return false;
    };
    let Some(opts) = args.get(1) else {
        return false;
    };
    let ast::Expr::Object(obj) = &*opts.expr else {
        return false;
    };
    // Evaluate props in order so the LAST `eval` wins (JS duplicate-key
    // semantics), and a spread conservatively clears any earlier static
    // `eval: true` — its runtime value could override it, and misclassifying a
    // file Worker as eval-mode is worse than missing an obscure spread case.
    let mut eval = false;
    for prop in &obj.props {
        match prop {
            ast::PropOrSpread::Spread(_) => eval = false,
            ast::PropOrSpread::Prop(prop) => {
                let ast::Prop::KeyValue(kv) = &**prop else {
                    continue;
                };
                let is_eval_key = match &kv.key {
                    ast::PropName::Ident(i) => &*i.sym == "eval",
                    ast::PropName::Str(s) => &*s.value == "eval",
                    _ => false,
                };
                if is_eval_key {
                    eval = matches!(&*kv.value, ast::Expr::Lit(ast::Lit::Bool(b)) if b.value);
                }
            }
        }
    }
    eval
}

pub(crate) fn is_worker_threads_module_name(module_name: &str) -> bool {
    module_name == "worker_threads" || module_name == "node:worker_threads"
}

pub(crate) fn is_fetch_constructor_name(name: &str) -> bool {
    crate::lower::buffer_constructor_options_index(name).is_some()
        || matches!(name, "FormData" | "Headers" | "Request" | "Response")
}

pub(crate) fn is_global_object_expr(ctx: &LoweringContext, expr: &Expr) -> bool {
    match expr {
        Expr::GlobalGet(_) => true,
        Expr::LocalGet(id) => ctx.global_this_aliases.contains(id),
        Expr::PropertyGet {
            object, property, ..
        } => property == "globalThis" && matches!(object.as_ref(), Expr::GlobalGet(_)),
        _ => false,
    }
}

/// #10359: does a binding in this module share a global constructor's name?
///
/// A `globalThis.<name>` member callee names the global object's property,
/// never a module binding — a class declaration, function, import, or local
/// does not create a property on the global object. But the construct arms
/// that lower such a callee by NAME (`Expr::New { class_name }`, and the
/// bare-identifier arm's `FuncRef` / `LocalGet` reroutes) are resolved against
/// the module's bindings, so a same-named binding captures them: with
/// `import { Event } from "./ev"` in scope, `new globalThis.Event("ping")`
/// built the imported class. Those arms consult this and, when it holds, build
/// [`global_property_new_dynamic`] instead.
///
/// Covers every table a by-name construct resolves through: locals, functions,
/// imports and classes in scope (`shadows_unqualified_global`), `let`/`const`
/// class aliases, a sibling class declared later in the body, and a class
/// declared at any depth (codegen's class table is module-wide).
pub(crate) fn global_name_has_user_binding(ctx: &LoweringContext, name: &str) -> bool {
    ctx.shadows_unqualified_global(name)
        || ctx.resolve_class_alias(name).is_some()
        || ctx.forward_class_names.contains(name)
        || ctx.class_decl_names_any_depth.contains(name)
}

/// Construct the live global property, independent of module bindings.
pub(crate) fn global_property_new_dynamic(name: &str, args: Vec<Expr>, byte_offset: u32) -> Expr {
    Expr::NewDynamic {
        cjs_class_ref: None,
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset,
            object: Box::new(Expr::GlobalGet(0)),
            property: name.to_string(),
        }),
        args,
        byte_offset,
        callee_text: None,
    }
}
