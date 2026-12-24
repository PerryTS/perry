//! `new C(args)` expression lowering: `ast::Expr::New`.
//!
//! Tier 2.3 round 3 (v0.5.339) — extracts the 393-LOC `New` arm from
//! `lower_expr`. Handles three constructor families: (a) user-defined
//! classes (lowered to `Expr::New { class_name, args }`), (b)
//! built-in JS classes routed to specialised HIR variants
//! (`new Date()` → `Expr::DateNew`, `new Map()` → `Expr::MapNew`,
//! `new RegExp()` → `Expr::RegExp`, `new Int32Array(...)` →
//! `Expr::TypedArrayNew`, etc.), (c) the dynamic
//! `new (someFn)(args)` form via `Expr::NewDynamic`.

use crate::types::LocalId;
use anyhow::Result;
use swc_ecma_ast as ast;

use crate::ir::Expr;
use crate::lower_types::extract_ts_type_with_ctx;

use super::expr_new_builtins::{is_reified_global_builtin_constructor, module_constructor_name};
use super::{lower_expr, LoweringContext};

/// `new Error(a, b, c...)` / `new AggregateError(e, m, o, x...)` / spread
/// arguments: JS evaluates EVERY operand left to right before the constructor
/// runs. The fast `Expr::*ErrorNew*` nodes carry only the operands the
/// constructor reads, so when the call has more operands (or a spread) the
/// leading operands are bound to scoped temps, the surplus operands are
/// evaluated for their effects, and the constructor then reads the temps.
/// `ctor` receives the first `n` operand values.
fn error_ctor_all_operands(
    ctx: &mut LoweringContext,
    ast_args: &[ast::ExprOrSpread],
    n: usize,
    ctor: impl FnOnce(Vec<Expr>) -> Expr,
) -> Result<Option<Expr>> {
    let has_spread = ast_args.iter().any(|a| a.spread.is_some());
    if !has_spread && ast_args.len() <= n {
        return Ok(None);
    }
    let mut lowered = Vec::new();
    for a in ast_args {
        lowered.push(lower_expr(ctx, &a.expr)?);
    }
    if has_spread {
        let tmp = ctx.fresh_local();
        let value = Expr::ArraySpread(
            ast_args
                .iter()
                .zip(&lowered)
                .map(|(a, e)| {
                    if a.spread.is_some() {
                        crate::ArrayElement::Spread(e.clone())
                    } else {
                        crate::ArrayElement::Expr(e.clone())
                    }
                })
                .collect(),
        );
        let ops = (0..n)
            .map(|i| Expr::IndexGet {
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
                object: Box::new(Expr::LocalGet(tmp)),
                index: Box::new(Expr::Number(i as f64)),
            })
            .collect();
        return Ok(Some(Expr::ScopedTemp {
            id: tmp,
            value: Box::new(value),
            body: Box::new(ctor(ops)),
        }));
    }
    let extras = lowered.split_off(n);
    let temps: Vec<LocalId> = (0..n).map(|_| ctx.fresh_local()).collect();
    let mut body_seq: Vec<Expr> = extras;
    body_seq.push(ctor(temps.iter().map(|t| Expr::LocalGet(*t)).collect()));
    let mut body = Expr::Sequence(body_seq);
    for (t, v) in temps.into_iter().zip(lowered).rev() {
        body = Expr::ScopedTemp {
            id: t,
            value: Box::new(v),
            body: Box::new(body),
        };
    }
    Ok(Some(body))
}

mod helpers;
mod member;
mod non_ident;
pub(in crate::lower) mod written_global;

pub(crate) use helpers::{
    callee_is_generic_construct_shape, global_name_has_user_binding, global_property_new_dynamic,
    is_depd_wrapfunction_shape, is_fetch_constructor_name, is_global_object_expr,
    is_url_encoding_constructor_name, is_worker_messaging_constructor_name,
    is_worker_threads_module_name, lower_imported_worker_threads_new, lower_new_spread_args,
    lower_optional_args, lower_text_decoder_new, lower_url_encoding_constructor,
    lower_worker_messaging_new, lower_worker_new, nonconstructable_builtin_throw_expr,
    peel_new_callee,
};
pub(crate) use member::lower_new_member_native;
pub(crate) use non_ident::lower_new_non_ident;

// A named import and the same namespace property must reach the same
// allocator. Stream aliases Socket in both forms.
fn net_constructor(export: &str) -> Option<&str> {
    match export {
        "Stream" => Some("Socket"),
        "Socket" | "Server" | "BlockList" | "SocketAddress" => Some(export),
        _ => None,
    }
}

/// Keep the resolved module property as the constructor operand of [[Construct]].
fn lower_module_export_new(
    ctx: &mut LoweringContext,
    expression: &ast::NewExpr,
    module: &str,
    export: &str,
) -> Result<Expr> {
    let callee = Expr::PropertyGet {
        byte_end: 0,
        byte_offset: expression.span.lo.0,
        object: Box::new(Expr::NativeModuleRef(module.to_owned())),
        property: export.to_owned(),
    };
    construct_value(ctx, expression, callee)
}

/// `expression` with `callee` as the constructor it runs.
fn construct_value(
    ctx: &mut LoweringContext,
    expression: &ast::NewExpr,
    callee: Expr,
) -> Result<Expr> {
    let byte_offset = expression.span.lo.0;
    let callee = Box::new(callee);
    let args = expression.args.as_deref().unwrap_or_default();
    if args.iter().any(|arg| arg.spread.is_some()) {
        Ok(Expr::NewDynamicSpread {
            callee,
            args: lower_new_spread_args(ctx, args)?,
            byte_offset,
            byte_end: 0,
            callee_text: None,
        })
    } else {
        Ok(Expr::NewDynamic {
            cjs_class_ref: None,
            callee,
            args: lower_optional_args(ctx, Some(args))?,
            byte_offset,
            byte_end: 0,
            callee_text: None,
        })
    }
}

pub(super) fn lower_new(ctx: &mut LoweringContext, new_expr: &ast::NewExpr) -> Result<Expr> {
    let callee_expr = peel_new_callee(new_expr.callee.as_ref());
    // #6726: consume the one-shot "this callee is an unambiguous global
    // intrinsic" flag set by the `new globalThis.<Builtin>()` re-dispatch below.
    // Taken here (before any argument lowering) so it applies ONLY to the
    // synthesized bare-identifier callee and never leaks into arguments or
    // nested `new` expressions.
    let force_global_intrinsic = std::mem::take(&mut ctx.global_intrinsic_new_once);
    // #5253: source byte offset of this `new` expression, captured once and
    // threaded into every `New`/`NewDynamic`/`NewDynamicSpread` we build below.
    // Under `--debug-symbols`, codegen resolves it to a `file:line` for the
    // runtime "X is not a constructor" TypeError. Mirrors `Call.byte_offset`
    // (#5247). `_byte_offset` because not every arm below builds a New variant.
    let new_byte_offset = new_expr.span.lo.0;
    #[cfg(feature = "native-frontend-host")]
    if let Some(expr) = super::native_host::lower_new(ctx, new_expr)? {
        return Ok(expr);
    }
    // A constructor the program may have replaced on the global object is read
    // from it, before any arm below allocates by its name.
    if let Some(expr) = written_global::try_written_new(ctx, new_expr)? {
        return Ok(expr);
    }

    // `new <callee>(...args)` — spread arguments. Every per-constructor branch
    // below collapses spreads into a plain array argument (they map over
    // `a.expr` and drop `a.spread`), so `new f(...[1,2])` would pass a single
    // array instead of two arguments. When any argument is a spread AND the
    // callee is a generic constructable shape (function/class expression, IIFE,
    // arrow, or a user-class identifier), route through `NewDynamicSpread` so
    // the spread positions survive lowering. Built-in/native special
    // constructors (URL, TypedArray, net.Socket, …) keep their existing
    // behavior — calling those with a spread argument is vanishingly rare and
    // already unsupported.
    if let Some(args_ast) = new_expr.args.as_deref() {
        if args_ast.iter().any(|a| a.spread.is_some())
            && callee_is_generic_construct_shape(ctx, callee_expr)
        {
            let callee = lower_expr(ctx, callee_expr)?;
            let args = lower_new_spread_args(ctx, args_ast)?;
            return Ok(Expr::NewDynamicSpread {
                byte_end: 0,
                callee: Box::new(callee),
                args,
                byte_offset: new_byte_offset,
                callee_text: None,
            });
        }
    }

    // A built-in constructor with a spread argument (`new Date(...ymd)`,
    // `new Map(...[entries])`): every per-constructor branch below consumes
    // its arguments positionally, so the spread operand arrived as ONE
    // argument holding the whole array (`new Date(...[2020, 0, 2])` was NaN,
    // `new Set(...[[1]])` was empty). Construct the real global by value so
    // the spread positions survive, as `new Function(...parts)` does below.
    // `Function` keeps its own arm: it records the dynamic-eval site. A local
    // or a user class of the same name never gets here (the generic construct
    // shape above takes it); an import, a function or a hoisted class of the
    // same name is tested below.
    if let (Some(args_ast), ast::Expr::Ident(callee_ident)) =
        (new_expr.args.as_deref(), callee_expr)
    {
        let name = callee_ident.sym.as_ref();
        if args_ast.iter().any(|a| a.spread.is_some())
            && name != "Function"
            && is_reified_global_builtin_constructor(name)
            && ctx.lookup_native_module(name).is_none()
            && !global_name_has_user_binding(ctx, name)
        {
            let args = lower_new_spread_args(ctx, args_ast)?;
            return Ok(Expr::NewDynamicSpread {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: new_byte_offset,
                    object: Box::new(Expr::GlobalGet(0)),
                    property: name.to_string(),
                }),
                args,
                byte_offset: new_byte_offset,
                callee_text: None,
            });
        }
    }

    if let ast::Expr::Ident(callee_ident) = callee_expr {
        let local = callee_ident.sym.as_ref();
        if let Some((module, Some(export))) = ctx.lookup_native_module(local)
            && crate::is_bs3_owner(module)
            && ctx.lookup_local(local).is_none()
            && ctx.lookup_class(local).is_none()
        {
            let export = export.to_owned();
            return lower_module_export_new(ctx, new_expr, "better-sqlite3", &export);
        }
        // Bun.Terminal returns an already-built runtime object. Like
        // bun:ffi's explicit-return constructors below, a named import must
        // call the native export directly instead of falling through to the
        // generic class path, which would manufacture an empty instance.
        if matches!(
            ctx.lookup_native_module(callee_ident.sym.as_ref()),
            Some(("bun", Some("Terminal")))
        ) {
            return Ok(Expr::NativeMethodCall {
                byte_offset: new_expr.span.lo.0,
                module: "bun".to_string(),
                class_name: None,
                object: None,
                method: "Terminal".to_string(),
                args: lower_optional_args(ctx, new_expr.args.as_deref())?,
            });
        }
        // node:sqlite `Database` / `DatabaseSync` are one constructor, under
        // whatever local alias the import gave it. A distinct class name keeps
        // it apart from better-sqlite3's `Database`.
        if let Some((module, Some("Database" | "DatabaseSync"))) =
            ctx.lookup_native_module(callee_ident.sym.as_ref())
        {
            if module.strip_prefix("node:").unwrap_or(module) == "sqlite" {
                return Ok(Expr::New {
                    byte_end: 0,
                    class_name: "NodeSqliteDatabaseSync".to_string(),
                    args: lower_optional_args(ctx, new_expr.args.as_deref())?,
                    type_args: Vec::new(),
                    byte_offset: new_byte_offset,
                    cap_args_appended: 0,
                });
            }
        }
        // Keep Bun's `Database` distinct from better-sqlite3's same-named
        // constructor while still allocating the shared native SQLite handle.
        if matches!(
            ctx.lookup_native_module(callee_ident.sym.as_ref()),
            Some(("bun:sqlite", Some("Database")))
        ) {
            return Ok(Expr::New {
                byte_end: 0,
                class_name: "BunSqliteDatabase".to_string(),
                args: lower_optional_args(ctx, new_expr.args.as_deref())?,
                type_args: Vec::new(),
                byte_offset: new_byte_offset,
                cap_args_appended: 0,
            });
        }
        let module_constructor = ctx
            .lookup_native_module(callee_ident.sym.as_ref())
            .map(|(module_name, method)| {
                (module_name == "module"
                    && matches!(
                        method.as_deref(),
                        Some("Module") | Some("SourceMap") | Some("default")
                    ))
                .then(|| {
                    if method.as_deref() == Some("SourceMap") {
                        "SourceMap"
                    } else {
                        "Module"
                    }
                })
            })
            .flatten();
        if let Some(method) = module_constructor {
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
            return Ok(Expr::NativeMethodCall {
                byte_offset: new_expr.span.lo.0,
                module: "module".to_string(),
                class_name: None,
                object: None,
                method: method.to_string(),
                args,
            });
        }
        // #10430: `new Stream()` for the legacy `node:stream` `Stream`
        // constructor — the named export (any alias) or the default import,
        // which IS that constructor. The by-name `Expr::New { "Stream" }`
        // fallback built a prototype-less placeholder with no `on`/`emit`;
        // construct the export value instead, so the runtime makes the
        // instance inherit `Stream.prototype` (and through it EventEmitter).
        // A namespace import keeps its builtin-module alias and is excluded.
        let callee_name = callee_ident.sym.as_ref();
        let is_stream_constructor_value = ctx.lookup_local(callee_name).is_none()
            && match ctx.lookup_native_module(callee_name) {
                Some(("stream" | "node:stream", Some("Stream"))) => true,
                Some(("stream" | "node:stream", None)) => {
                    ctx.lookup_builtin_module_alias(callee_name).is_none()
                }
                _ => false,
            };
        let has_spread_arg = new_expr
            .args
            .as_deref()
            .is_some_and(|args| args.iter().any(|arg| arg.spread.is_some()));
        if is_stream_constructor_value && !has_spread_arg {
            return Ok(Expr::NewDynamic {
                cjs_class_ref: None,
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: new_byte_offset,
                    object: Box::new(Expr::NativeModuleRef("stream".to_string())),
                    property: "Stream".to_string(),
                }),
                args: lower_optional_args(ctx, new_expr.args.as_deref())?,
                byte_offset: new_byte_offset,
                callee_text: None,
            });
        }
        if ctx.lookup_local(callee_name).is_none() {
            // A callable data export owns its [[Construct]] behavior even when
            // capitalized. Keep the actual value instead of allocating an
            // empty instance for a class that was never declared.
            if let Some((module, Some(export))) = ctx.lookup_native_module(callee_name)
                && ctx.lookup_class(callee_name).is_none()
                && perry_api_manifest::module_has_symbol(module, export).is_some_and(|entry| {
                    matches!(entry.kind, perry_api_manifest::ApiKind::Property)
                })
                && perry_dispatch::native_callable_exports::export_value_symbol(module, export)
                    .is_some()
            {
                let (module, export) = (module.to_owned(), export.to_owned());
                return lower_module_export_new(ctx, new_expr, &module, &export);
            }
            let export = match ctx.lookup_native_module(callee_name) {
                Some(("events" | "node:events", Some("EventEmitter"))) => Some("EventEmitter"),
                Some(("events" | "node:events", None | Some("default"))) => Some("default"),
                _ if ctx.lookup_builtin_module_alias(callee_name) == Some("events") => {
                    Some("default")
                }
                _ => None,
            };
            if let Some(export) = export {
                return lower_module_export_new(ctx, new_expr, "events", export);
            }
        }
    }

    // Issue #422: `new net.Socket()` over a `net` module alias. The
    // generic Member-callee path below would lower this to
    // `Expr::NewDynamic`, whose codegen fallback returns an empty
    // ObjectHeader placeholder — every subsequent `sock.connect/.on/.write`
    // would silently no-op. Reroute to a receiver-less `NativeMethodCall`
    // whose method name is the class name; the dispatch table in
    // `lower_call.rs::NATIVE_MODULE_TABLE` has a `("net", "Socket")` row
    // pointing at `js_net_socket_alloc`, and the let-stmt machinery in
    // `lower.rs` registers the result as a `("net", "Socket")` native
    // instance so subsequent method calls dispatch correctly.
    if let Some(expr) = lower_new_member_native(ctx, new_expr, callee_expr, new_byte_offset)? {
        return Ok(expr);
    }

    // #6726: `new globalThis.<Builtin>(...)` must construct the exact same
    // intrinsic as `new <Builtin>(...)`. The bare-identifier arm below routes
    // every built-in constructor to its real allocator (`Set` → `Expr::SetNew`,
    // `Map` → `MapNew`, `Date` → `DateNew`, `RegExp`, the Error family, the
    // typed arrays, boxed primitives, `Proxy`, `WeakRef`, …), but the
    // member-expression callee never reaches it — it fell through to
    // `lower_new_non_ident` → `Expr::NewDynamic`, and for the data-structure
    // builtins (whose construction lives in a dedicated HIR variant, not in
    // codegen's `lower_builtin_new`) codegen's `try_static_class_name` reroute
    // dead-ended at an empty-object placeholder. So `new globalThis.Set().has(x)`
    // threw "has is not a function". Detect the `globalThis.<Ident>` callee
    // (the real global object — `globalThis` not lexically rebound — and a
    // built-in constructor name that isn't already handled by
    // `lower_new_member_native` above) and re-dispatch through a synthesized
    // bare-identifier `new <Ident>(...)`. The recursion terminates because the
    // synthesized callee is an `Ident`, not a `Member`.
    //
    // Two subtleties (both raised in review):
    //  - The `globalThis` guard uses `shadows_unqualified_global` (locals,
    //    functions, imports AND classes), not just `lookup_local`, so a
    //    `function globalThis` / `class globalThis` / imported `globalThis` that
    //    rebinds the name suppresses the rewrite — the member then reads that
    //    user binding, matching Node.
    //  - `globalThis.Set` is the intrinsic even when a lexical `class Set {}`
    //    shadows the bare name, so the re-dispatch sets
    //    `global_intrinsic_new_once` to tell the recursive call to ignore that
    //    shadowing (consumed at the top of `lower_new`, above).
    //  - #10359: ignoring the shadow only helps the arms that build a dedicated
    //    HIR node (`SetNew`, `ErrorNew`, …). A name with no such arm (`Event`,
    //    `Request`, `MessageChannel`, a multi-argument typed array) reaches the
    //    by-name tail, which a same-named user binding still captured; the
    //    recursive call builds `global_property_new_dynamic` there instead.
    if let ast::Expr::Member(member) = callee_expr {
        if let (ast::Expr::Ident(obj_ident), ast::MemberProp::Ident(prop_ident)) =
            (peel_new_callee(member.obj.as_ref()), &member.prop)
        {
            if obj_ident.sym.as_ref() == "globalThis"
                && !ctx.shadows_unqualified_global("globalThis")
                && is_reified_global_builtin_constructor(prop_ident.sym.as_ref())
            {
                if prop_ident.sym.as_ref() == "Map" {
                    return Ok(global_property_new_dynamic(
                        "Map",
                        lower_optional_args(ctx, new_expr.args.as_deref())?,
                        new_byte_offset,
                    ));
                }
                let mut synthetic = new_expr.clone();
                synthetic.callee = Box::new(ast::Expr::Ident(ast::Ident::new(
                    prop_ident.sym.clone(),
                    prop_ident.span,
                    Default::default(),
                )));
                ctx.global_intrinsic_new_once = true;
                return lower_new(ctx, &synthetic);
            }
        }
    }

    // Issue #237: pre-register the controller param of every
    // `start` / `pull` / `cancel` / `transform` / `flush` callback passed to
    // `new ReadableStream({...})` / `new TransformStream({...})` as a native
    // instance so `controller.enqueue(...)` etc. dispatch through the streams
    // arms in lower_call.rs.

    // Try to extract class name from callee
    match callee_expr {
        ast::Expr::Ident(ident) => {
            let source_class_name = ident.sym.as_str();
            // A binding in its dead zone reaches here only inside a `with`,
            // whose object may hold the constructor.
            if ctx.dead_binding_named(source_class_name).is_some() {
                return Ok(Expr::NewDynamic {
                    cjs_class_ref: None,
                    byte_end: 0,
                    callee: Box::new(lower_expr(ctx, callee_expr)?),
                    args: lower_optional_args(ctx, new_expr.args.as_deref())?,
                    byte_offset: new_byte_offset,
                    callee_text: None,
                });
            }
            // #11142: inside a per-evaluation class declaration, `new C()`
            // constructs this evaluation, as `new C()` outside the body does.
            if !force_global_intrinsic {
                if let Some(self_id) =
                    crate::lower_decl::fresh_class_decl_self_binding(ctx, source_class_name)
                {
                    return Ok(Expr::NewDynamic {
                        cjs_class_ref: None,
                        byte_end: 0,
                        callee: Box::new(Expr::LocalGet(self_id)),
                        args: lower_optional_args(ctx, new_expr.args.as_deref())?,
                        byte_offset: new_byte_offset,
                        callee_text: None,
                    });
                }
            }
            // Hidden dynamic-function constructors reached through
            // `<function literal>.constructor` are pre-classified by
            // `fn_ctor_env`. Their call form already const-folds; construction
            // must use the same kind-aware path (`new GeneratorFunction()`,
            // `new AsyncFunction(...)`, and async generators) instead of the
            // generic object-construction fallback.
            if !force_global_intrinsic && ctx.local_decl_scope_depth(ident.sym.as_ref()) == Some(0)
            {
                if let Some(super::fn_ctor_env::FnCtorShape::DynCtor(kind)) =
                    ctx.fn_ctor_env.entries.get(ident.sym.as_str()).cloned()
                {
                    let args = new_expr.args.as_deref().unwrap_or(&[]);
                    if let Some(folded) =
                        super::const_fold_fn::try_const_fold_function_construct_kind(
                            ctx,
                            args,
                            crate::eval_classifier::EvalSurface::NewFunction,
                            new_expr.span,
                            kind,
                        )?
                    {
                        return Ok(folded);
                    }
                }
            }
            // The inner name of the class currently being lowered is a lexical
            // binding that wins over same-named OUTER locals. A nearer method
            // parameter/local still shadows it: `class C { static make(C) {
            // return new C(); } }` constructs the parameter, not the class.
            // Minified webpack bundles also commonly have a module-wide `var h`
            // and a factory-local `class h`; inside `h`'s static `instance()`
            // method, `new h` must construct the class, not capture that outer
            // (usually still-undefined) `var h`.
            //
            // Use `current_class` rather than merely resolving the source name:
            // it also carries the unique registration key for collision-renamed
            // declarations (`h$0`) and named class expressions. All other
            // identifiers continue through the ordinary scope-local rename map.
            let class_inner_binding = ctx.resolve_class_inner_binding(ident.sym.as_ref());
            let is_current_class_self = class_inner_binding.is_some();
            // #10359: a re-dispatched `globalThis.<name>` is the global's own
            // name — never a collision-renamed or enclosing user class key.
            let mut class_name = if force_global_intrinsic {
                source_class_name.to_string()
            } else if let Some(class) = class_inner_binding {
                class
            } else {
                ctx.resolve_class_name(source_class_name)
            };
            // Snapshot the callee identifier's local/param binding at the TOP
            // of the ident arm, before any argument lowering or native-module
            // probing below runs. Two distinct hazards make a later lookup
            // unreliable, and both surface as the same bug — `new C(args)`
            // where `C` is a function parameter (the `function _f(Class,
            // params) { return new Class(params); }` factory shape that
            // zod-style libraries use heavily) silently falling through to an
            // empty-object `Expr::New { class_name }` placeholder whose
            // constructor body never runs, so `Object.defineProperty(this, …)`
            // / `this.x = …` writes are lost and the constructed value is
            // missing all its prototype methods:
            //
            //   1. Lowering an argument expression (e.g. a spread object
            //      literal `new C({ ...f(x) })`, which lowers to a synthesized
            //      IIFE closure) opens and closes nested lexical scopes;
            //      `exit_scope` truncates the locals stack and can drop the
            //      enclosing function's OWN parameters from view, so a later
            //      `lookup_local` misses the param.
            //
            //   2. A local/param `C` lexically shadows a same-named outer
            //      `const C = class {}` alias, but `let_class_aliases` is
            //      name-keyed and NOT scope-aware, so `resolve_class_alias`
            //      returns the stale enclosing-scope alias even though the
            //      param shadows it — and the `resolve_class_alias().is_none()`
            //      guard on the reroute block below would then skip it.
            //
            // Capturing the binding here keeps the reroute stable against both.
            //
            // Snapshotted UNCONDITIONALLY, not only when no class of
            // this name exists: a lexical local shadows a same-named
            // module-scope class for every reference in scope, `new`
            // included. Minified bundles hit this constantly — mysql2's
            // chunk has `class e{...}` (PacketParser) at module scope AND
            // factory-local `let e = E.r(76464)` (PoolConfig); `new e(o)`
            // must construct the LOCAL's value, not the name-keyed class
            // (myairank wall 7: the wrong class's ctor ran, silently). A
            // class-decl name only carries a local slot when the module
            // reassigns it (#5833), and for a reassigned binding reading the
            // slot is the spec-correct behavior for `new` too.
            // #6726: when this callee was re-dispatched from
            // `new globalThis.<Builtin>()`, the name is an unambiguous global
            // intrinsic — a lexical `class Set {}` / `const Set = …` must NOT
            // capture it. Suppress the local snapshot (and the shadow flag
            // below) so the built-in arms fire.
            // #8040: …but a `class <name>` declared NEARER the reference than
            // the local wins over it, exactly as the bare-ident read arm
            // already resolved it (`arm_ident.rs`). Inside a method body of `class A` declared in a
            // nested factory, a module-scope `var A` is still visible to `lookup_local`, but a method
            // compiles to its own function, where that slot index names an unrelated local, so
            // `new A()` must not reroute to `NewDynamic { LocalGet(<outer slot>) }` (#8040).
            // Next 16's webpack chunk hits this on the bundled `@opentelemetry/api`.
            // The depth rule keeps the mysql2 case working: a module-scope
            // `class e` does NOT beat a factory-local `let e`.
            let class_shadows_callee_local =
                !force_global_intrinsic && ctx.forward_class_shadows_local(ident.sym.as_str());
            let callee_local_at_entry: Option<LocalId> = if force_global_intrinsic {
                None
            } else if class_shadows_callee_local {
                None
            } else {
                // Per-evaluation declarations bind C under its source name,
                // even when the template key is C$0. A template-key lookup
                // loses that evaluation and constructs the first prototype.
                // Run-once block declarations retain their template-keyed
                // local, which must keep shadowing an outer source-name local.
                let binding_name = if ctx.per_evaluation_class_decls.contains(&class_name)
                    || ctx.renamed_class_has_forward_cell(source_class_name)
                {
                    source_class_name
                } else {
                    &class_name
                };
                ctx.lookup_local(binding_name)
            };
            // #11160: class-expression metadata survives its block. Match the
            // identifier-read precedence: a visible function wins over that
            // metadata, unless a nearer local/class or class self-name wins.
            // Snapshot before lowering arguments, just like the local above.
            let callee_func_at_entry = if !force_global_intrinsic
                && !is_current_class_self
                && !class_shadows_callee_local
                && callee_local_at_entry.is_none()
            {
                ctx.lookup_func(&class_name)
            } else {
                None
            };
            // The binding a static construct resolved through (its value is the
            // class evaluation; see `Expr::ClassEnvStamp` below).
            let mut class_binding: Option<LocalId> = None;
            // #6233: a user-declared binding — `class Symbol extends Base {}`,
            // a local/param, a `function` declaration, or an imported binding —
            // lexically shadows the same-named global for every reference in
            // scope, `new` expressions included. Every built-in constructor arm
            // below (Map/Set/Date/RegExp, the Symbol/BigInt/Math/JSON
            // non-constructible rejection, Proxy, the boxed primitives, the
            // Error family, WeakRef, FinalizationRegistry, AggregateError,
            // typed arrays, …) must back off when the name is shadowed so the
            // construct falls through to the user-class / local-dispatch paths
            // at the bottom. Snapshotted ONCE here, next to
            // `callee_local_at_entry`, for the same reason it is: argument
            // lowering inside an arm can disturb the locals scope stack, so a
            // fresh lookup later is unreliable. `forward_class_names` covers a
            // sibling `class X` declared later in the same function body
            // (pre-registered by the Phase-1.5 scan but not yet lowered).
            let shadowed_by_user_binding = !force_global_intrinsic
                && (ctx.lookup_class(&class_name).is_some()
                    || callee_local_at_entry.is_some()
                    || ctx.lookup_func(&class_name).is_some()
                    || ctx.lookup_imported_func(&class_name).is_some()
                    || ctx.forward_class_names.contains(source_class_name));
            // #10359: the re-dispatched counterpart. Here the shadowing binding
            // must NOT win, so every arm that would construct by name backs
            // off and the tail builds `global_property_new_dynamic`. Snapshotted
            // with the flags above, for the same scope-stack reason.
            let global_intrinsic_shadowed =
                force_global_intrinsic && global_name_has_user_binding(ctx, source_class_name);
            if matches!(
                ctx.lookup_native_module(&class_name),
                Some(("url", Some("Url")))
            ) {
                return Ok(Expr::NativeMethodCall {
                    byte_offset: new_expr.span.lo.0,
                    module: "url".to_string(),
                    class_name: None,
                    object: None,
                    method: "Url".to_string(),
                    args: Vec::new(),
                });
            }

            // The member form constructs through the export's own [[Construct]].
            // The typed X509Certificate path takes one positional argument.
            let crypto_export = match ctx.lookup_native_module(&class_name) {
                Some(("crypto" | "node:crypto", Some(export @ "X509Certificate"))) => new_expr
                    .args
                    .as_deref()
                    .is_some_and(|args| args.iter().any(|arg| arg.spread.is_some()))
                    .then_some(export),
                _ => ctx.crypto_handle_constructor(&class_name),
            };
            if let Some(export) = crypto_export
                .filter(|_| !shadowed_by_user_binding)
                .map(str::to_string)
            {
                return lower_module_export_new(ctx, new_expr, "crypto", &export);
            }

            // #17822: codegen has no arm for these classes, so the by-name
            // `Expr::New` at the end would allocate an empty object. Construct
            // the value the import reads. This precedes the arms of the global
            // constructors, whose names an import may take (`X as Date`).
            if !force_global_intrinsic
                && !shadowed_by_user_binding
                && ctx.resolve_class_alias(&class_name).is_none()
                && ctx.constructed_through_export(&class_name).is_some()
            {
                let callee = lower_expr(ctx, callee_expr)?;
                return construct_value(ctx, new_expr, callee);
            }

            if let Some(expr) = lower_imported_worker_threads_new(ctx, &class_name, new_expr)? {
                return Ok(expr);
            }

            // #4873: bare `new MessageChannel()` / `new BroadcastChannel()`
            // with NO worker_threads import is the *global* constructor form
            // (React's scheduler feature-detects exactly this way). Lower as
            // `Expr::New` so codegen's `lower_builtin_new` emits the
            // always-linked `js_message_channel_new` /
            // `js_broadcast_channel_new` (perry-runtime). The previous
            // worker_threads NativeMethodCall routing referenced the
            // stdlib-only `js_worker_threads_*_new` symbols, which fail to
            // link unless something else pulls in `node:worker_threads`. The
            // runtime globals delegate to the registered worker_threads
            // factories when the stdlib is present, so ports stay fully
            // functional in graphs that have it.
            if is_worker_messaging_constructor_name(&class_name)
                && !shadowed_by_user_binding
                && !global_intrinsic_shadowed
            {
                return Ok(Expr::New {
                    byte_end: 0,
                    class_name: class_name.to_string(),
                    args: lower_optional_args(ctx, new_expr.args.as_deref())?,
                    type_args: Vec::new(),
                    byte_offset: new_byte_offset,
                    cap_args_appended: 0,
                });
            }

            let construct_fold =
                ctx.lookup_native_module(&class_name)
                    .and_then(|(module_name, export_name)| {
                        let export_name = export_name?;
                        crate::folded_call::native_construct_fold(module_name, export_name)
                            .then(|| (module_name.to_string(), export_name.to_string()))
                    });
            if let Some((module_name, export_name)) = construct_fold {
                let args = lower_optional_args(ctx, new_expr.args.as_deref())?;
                return Ok(Expr::NativeMethodCall {
                    byte_offset: new_expr.span.lo.0,
                    module: module_name,
                    class_name: None,
                    object: None,
                    method: export_name,
                    args,
                });
            }

            let repl_constructor = ctx.lookup_native_module(&class_name).and_then(
                |(module_name, export_name)| match (module_name, export_name) {
                    ("repl", Some("Recoverable" | "REPLServer")) => {
                        export_name.map(|name| (module_name.to_string(), name.to_string()))
                    }
                    _ => None,
                },
            );
            if let Some((module_name, method_name)) = repl_constructor {
                let args = lower_optional_args(ctx, new_expr.args.as_deref())?;
                return Ok(Expr::NewDynamic {
                    cjs_class_ref: None,
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: new_byte_offset,
                        object: Box::new(Expr::NativeModuleRef(module_name)),
                        property: method_name,
                    }),
                    args,
                    byte_offset: new_byte_offset,
                    callee_text: None,
                });
            }

            // #4904: bare-ident construction of the http classes —
            // `const { ClientRequest } = require('http'); new
            // ClientRequest(...)` (also IncomingMessage / ServerResponse,
            // joining the existing OutgoingMessage route).
            let http_class_export =
                ctx.lookup_native_module(&class_name)
                    .and_then(|(module, export)| match (module, export) {
                        (
                            "http",
                            Some(
                                x @ ("OutgoingMessage" | "ClientRequest" | "IncomingMessage"
                                | "ServerResponse"),
                            ),
                        ) => Some(x.to_string()),
                        _ => None,
                    });
            if let Some(export) = http_class_export {
                let args = lower_optional_args(ctx, new_expr.args.as_deref())?;
                return Ok(Expr::NewDynamic {
                    cjs_class_ref: None,
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: new_byte_offset,
                        object: Box::new(Expr::NativeModuleRef("http".to_string())),
                        property: export,
                    }),
                    args,
                    byte_offset: new_byte_offset,
                    callee_text: None,
                });
            }

            // #4904: bare-ident `new Agent(opts)` where Agent came from
            // `require('http')` / `require('https')` (named import,
            // destructure, or member alias). Route to the same
            // receiver-less NativeMethodCall as the `new http.Agent()`
            // member form so the dispatch row runs `js_*_agent_new` and the
            // let-stmt machinery tags the local for Agent method dispatch.
            let http_agent_module =
                ctx.lookup_native_module(&class_name)
                    .and_then(|(module, export)| match (module, export) {
                        (m @ ("http" | "https"), Some("Agent")) => Some(m.to_string()),
                        _ => None,
                    });
            if let Some(agent_module) = http_agent_module {
                let args = lower_optional_args(ctx, new_expr.args.as_deref())?;
                return Ok(Expr::NativeMethodCall {
                    byte_offset: new_expr.span.lo.0,
                    module: agent_module,
                    class_name: None,
                    object: None,
                    method: "Agent".to_string(),
                    args,
                });
            }

            // Named v8 class imports take the namespace member form, whose
            // codegen arms build the native instances.
            let v8_class = match ctx.lookup_native_module(&class_name) {
                Some((
                    "v8",
                    Some(
                        export @ ("GCProfiler"
                        | "Serializer"
                        | "DefaultSerializer"
                        | "Deserializer"
                        | "DefaultDeserializer"),
                    ),
                )) => Some(export.to_string()),
                _ => None,
            };
            if let Some(export) = v8_class {
                let args = lower_optional_args(ctx, new_expr.args.as_deref())?;
                return Ok(Expr::NewDynamic {
                    cjs_class_ref: None,
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: new_byte_offset,
                        object: Box::new(Expr::NativeModuleRef("v8".to_string())),
                        property: export,
                    }),
                    args,
                    byte_offset: new_byte_offset,
                    callee_text: None,
                });
            }

            if matches!(class_name.as_str(), "MIMEType" | "MIMEParams") {
                if let Some((module_name, Some(method_name))) =
                    ctx.lookup_native_module(&class_name)
                {
                    if matches!(module_name, "util" | "sys")
                        && matches!(method_name, "MIMEType" | "MIMEParams")
                    {
                        let module_name = module_name.to_string();
                        let method_name = method_name.to_string();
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
                        return Ok(Expr::NativeMethodCall {
                            byte_offset: new_expr.span.lo.0,
                            module: module_name,
                            class_name: None,
                            object: None,
                            method: method_name,
                            args,
                        });
                    }
                }
            }

            if let Some((module_name, method_name)) = ctx.lookup_native_module(&class_name) {
                // Bun.SQL constructs and returns a callable tagged-template
                // client. Preserve that explicit return instead of letting
                // generic `new` manufacture a blank ObjectHeader instance.
                if module_name == "bun" && method_name == Some("SQL") {
                    return Ok(Expr::NativeMethodCall {
                        byte_offset: new_expr.span.lo.0,
                        module: "bun".to_string(),
                        class_name: None,
                        object: None,
                        method: "SQL".to_string(),
                        args: lower_optional_args(ctx, new_expr.args.as_deref())?,
                    });
                }
                // #6562: Bun exposes JSCallback as a constructor, but Perry's
                // native-module export returns the already-built
                // `{ ptr, threadsafe, close }` object. Route the named import
                // through the module call directly so `new JSCallback(...)`
                // observes that explicit object return instead of generic
                // `Expr::New` manufacturing and retaining a blank instance.
                if module_name == "bun:ffi"
                    && matches!(method_name, Some("JSCallback") | Some("CFunction"))
                {
                    let method = method_name.unwrap_or("JSCallback").to_string();
                    return Ok(Expr::NativeMethodCall {
                        byte_offset: new_expr.span.lo.0,
                        module: "bun:ffi".to_string(),
                        class_name: None,
                        object: None,
                        method,
                        args: lower_optional_args(ctx, new_expr.args.as_deref())?,
                    });
                }
                if module_name == "module"
                    && matches!(method_name, Some("Module") | Some("SourceMap"))
                {
                    let method = method_name.unwrap_or("Module").to_string();
                    let args = lower_optional_args(ctx, new_expr.args.as_deref())?;
                    return Ok(Expr::NativeMethodCall {
                        byte_offset: new_expr.span.lo.0,
                        module: "module".to_string(),
                        class_name: None,
                        object: None,
                        method,
                        args,
                    });
                }
                if let Some(class_name) = module_constructor_name(module_name, method_name) {
                    if let Some(expr) =
                        lower_url_encoding_constructor(ctx, class_name, new_expr.args.as_deref())?
                    {
                        return Ok(expr);
                    }
                }
            }

            // Issue #5912 (CodeRabbit follow-up): an alias like
            // `const MyURL = URL; new MyURL()` must not bind to the native
            // constructor either when the ALIASED name is itself shadowed
            // (`function URL(url) {...}` in scope) — `resolve_class_alias`
            // is name-keyed and not scope-aware, so it happily maps
            // `MyURL` -> `"URL"` without knowing `URL` was ever shadowed.
            if let Some(resolved) = ctx.resolve_class_alias(&class_name) {
                if is_url_encoding_constructor_name(&resolved)
                    && !ctx.shadows_unqualified_global(&resolved)
                {
                    if let Some(expr) =
                        lower_url_encoding_constructor(ctx, &resolved, new_expr.args.as_deref())?
                    {
                        return Ok(expr);
                    }
                }
            }

            if class_name == "Worker" {
                // Bun and browsers expose Worker as a global constructor. The
                // AOT representation is the same dedicated WorkerNew node used
                // by node:worker_threads: collect_modules discovers and
                // compiles its entry, and codegen passes the entry function to
                // the in-process worker runtime. Preserve ordinary lexical
                // shadowing (`class Worker {}` / a parameter named Worker).
                if !shadowed_by_user_binding {
                    return lower_worker_new(ctx, new_expr);
                }
            }

            // `var GeneratorFunction = Object.getPrototypeOf(function*() {})
            // .constructor; class G extends GeneratorFunction {}`. Perry is
            // ahead-of-time compiled, so a constant construction site can use
            // the same kind-aware fold as a direct dynamic-function-constructor
            // call. The trivial explicit constructor supplies no arguments;
            // the implicit constructor forwards the new-site arguments.
            if let Some((kind, forward_args)) = ctx
                .dynamic_function_subclasses
                .get(&class_name)
                .copied()
                .filter(|_| !global_intrinsic_shadowed)
            {
                let empty_args: &[ast::ExprOrSpread] = &[];
                let args_slice = if forward_args {
                    new_expr.args.as_deref().unwrap_or(empty_args)
                } else {
                    empty_args
                };
                if let Some(folded) = super::const_fold_fn::try_const_fold_function_construct_kind(
                    ctx,
                    args_slice,
                    crate::eval_classifier::EvalSurface::NewFunction,
                    new_expr.span,
                    kind,
                )? {
                    return Ok(folded);
                }
            }

            // #1677 `new Function(...)` handling, when `Function` is not
            // shadowed. Phase 1 (#1679) first: when every argument is a
            // compile-time-constant string, fold the call into a real
            // native function. Otherwise Phase 0 (#1678): refuse the
            // runtime-unknown bucket with a precise diagnostic; log the
            // const/known-codegen buckets and fall through to the existing
            // placeholder lowering.
            if class_name == "Function" && !shadowed_by_user_binding {
                let args_slice = new_expr.args.as_deref().unwrap_or(&[]);
                if let Some(folded) = super::const_fold_fn::try_const_fold_function_construct(
                    ctx,
                    args_slice,
                    crate::eval_classifier::EvalSurface::NewFunction,
                    new_expr.span,
                )? {
                    return Ok(folded);
                }
                // depd `wrapfunction` builds its deprecation wrapper with a
                // runtime-constructed body (`'…return function ('+a+') {…'`), so
                // it isn't const-foldable and the classifier would defer it to a
                // throw-on-call value — which Next.js' `send` invokes eagerly at
                // startup (`new Function(…)(fn,…)`), crashing before `✓ Ready`.
                // The runtime `js_function_ctor_from_strings` recognizes this
                // exact template and returns the wrapped fn (the deprecation log
                // is a non-essential warning), so PROCEED to the codegen
                // `Expr::New { "Function" }` path for it instead of deferring.
                // Any other runtime-unknown body still defers. NO general eval.
                if is_depd_wrapfunction_shape(args_slice) {
                    // fall through to `Expr::New { class_name: "Function" }`.
                } else {
                    // Not fully const-foldable — body is the last argument
                    // (`new Function(p1, p2, body)`); earlier args are param names.
                    let body_arg = args_slice.last().map(|a| a.expr.as_ref());
                    match crate::eval_classifier::check_site(
                        crate::eval_classifier::EvalSurface::NewFunction,
                        body_arg,
                        &ctx.source_file_path,
                        new_expr.span,
                    )? {
                        crate::eval_classifier::EvalDecision::Proceed => {}
                        // #6559: a runtime-constructed body now EVALUATES —
                        // fall through to `Expr::New { "Function" }`, which
                        // codegen routes to `js_function_ctor_from_strings`
                        // (the perry-runtime dyn-eval interpreter). The site
                        // stays recorded for the end-of-compile notice, and
                        // strict-eval mode already refused inside
                        // `check_site` before this arm can be reached. The
                        // interpreter throws its own precise error (parse
                        // SyntaxError / named unsupported-construct
                        // TypeError) if the generated source is beyond it —
                        // still catchable, still located, never a crash.
                        crate::eval_classifier::EvalDecision::Interpret => {}
                    }
                    // #10421: whichever bucket the body landed in (a
                    // known-library body, or constant strings the fold could
                    // not use), the function is built at runtime, so the
                    // auto-optimized runtime must keep the interpreter.
                    crate::eval_classifier::note_dynamic_function_reachable();
                    // #10424: a spread argument list (`new Function(...parts)`)
                    // must reach the constructor element by element. The
                    // by-name `Expr::New` below lowers each argument as one
                    // value, so the whole array became a single non-string
                    // argument and the function got an empty body.
                    if args_slice.iter().any(|a| a.spread.is_some()) {
                        let callee = Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: new_byte_offset,
                            object: Box::new(Expr::GlobalGet(0)),
                            property: "Function".to_string(),
                        };
                        let args = lower_new_spread_args(ctx, args_slice)?;
                        return Ok(Expr::NewDynamicSpread {
                            byte_end: 0,
                            callee: Box::new(callee),
                            args,
                            byte_offset: new_byte_offset,
                            callee_text: None,
                        });
                    }
                }
            }

            // Inline and bound constructors both need their providers.
            if is_fetch_constructor_name(&class_name)
                || matches!(
                    class_name.as_str(),
                    "ReadableStream"
                        | "ReadableStreamBYOBReader"
                        | "WritableStream"
                        | "TransformStream"
                )
            {
                ctx.uses_fetch = true;
            }

            // Handle built-in types
            if class_name == "Object" && !shadowed_by_user_binding {
                let mut args = new_expr
                    .args
                    .as_ref()
                    .map(|args| {
                        args.iter()
                            .map(|a| lower_expr(ctx, &a.expr))
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?
                    .unwrap_or_default();
                let arg = args.drain(..).next().unwrap_or(Expr::Undefined);
                return Ok(Expr::ObjectCoerce(Box::new(arg)));
            }
            if (class_name == "Map"
                || crate::lower::buffer_constructor_options_index(&class_name).is_some())
                && !shadowed_by_user_binding
                && (force_global_intrinsic || ctx.lookup_native_module(&class_name).is_none())
            {
                // A bare identifier is a read of the live global binding.
                // Get the constructor once, before evaluating its arguments.
                return Ok(global_property_new_dynamic(
                    &class_name,
                    lower_optional_args(ctx, new_expr.args.as_deref())?,
                    new_byte_offset,
                ));
            }
            if class_name == "Set" && !shadowed_by_user_binding {
                // new Set() or new Set(iterable)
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
                if args.is_empty() {
                    return Ok(Expr::SetNew);
                } else {
                    return Ok(Expr::SetNewFromArray(Box::new(
                        args.into_iter().next().unwrap(),
                    )));
                }
            }
            if class_name == "Date" && !shadowed_by_user_binding {
                // new Date() / new Date(ts) / new Date(year, month, day, h?, m?, s?, ms?).
                // The multi-arg form is what dayjs's parseDate uses
                // (`new Date(d[1], m, d[3] || 1, ...)`) — without it the
                // codegen used to silently discard all but the first
                // argument, so a string year "2024" got parsed as
                // 2024 ms-since-epoch (issue: dayjs format prints
                // "292278994-08" because $d.getTime() ends up garbage).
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
                return Ok(Expr::DateNew(args));
            }
            if class_name == "RegExp" && !shadowed_by_user_binding {
                // new RegExp(pattern[, flags]) — for string-literal args,
                // route to the same `Expr::RegExp { pattern, flags }`
                // variant the literal `/foo/g` syntax produces. The
                // codegen interns both strings and calls
                // `js_regexp_new(pattern_handle, flags_handle)`.
                //
                // Without this branch, the New expression falls through
                // to generic class instantiation, which silently fails
                // (no user class named RegExp), leaving an unusable
                // ObjectHeader that makes regex.exec() return null and
                // any subsequent indexing on that null crash.
                let args_ast = new_expr.args.as_ref();
                let pattern_lit =
                    args_ast
                        .and_then(|args| args.first())
                        .and_then(|a| match a.expr.as_ref() {
                            ast::Expr::Lit(ast::Lit::Str(s)) => {
                                Some(s.value.as_str().unwrap_or("").to_string())
                            }
                            _ => None,
                        });
                let flags_lit = args_ast
                    .and_then(|args| args.get(1))
                    .and_then(|a| match a.expr.as_ref() {
                        ast::Expr::Lit(ast::Lit::Str(s)) => {
                            Some(s.value.as_str().unwrap_or("").to_string())
                        }
                        _ => None,
                    })
                    .unwrap_or_default();
                // Only take the constant-folded literal path when the flags
                // argument is absent or itself a string literal. If a flags
                // argument is present but NOT a string literal (e.g. an object
                // `{ toString() {…} }`, a variable, or a number), it must be
                // `ToString`-coerced at runtime — and a throwing `toString`
                // must propagate — so fall through to `RegExpDynamic`. Folding
                // those to `Expr::RegExp` here silently dropped the flags.
                let flags_arg_is_string_literal_or_absent = match args_ast {
                    Some(args) => match args.get(1) {
                        None => true,
                        Some(a) => matches!(a.expr.as_ref(), ast::Expr::Lit(ast::Lit::Str(_))),
                    },
                    None => true,
                };
                if let Some(pattern) = pattern_lit {
                    if flags_arg_is_string_literal_or_absent {
                        return Ok(Expr::RegExp {
                            pattern,
                            flags: flags_lit,
                        });
                    }
                }
                // Dynamic-arg `new RegExp(...)`: pattern (or flags) is
                // a runtime value. Fold to the same `RegExpDynamic`
                // variant the bare-call recognizer in expr_call.rs
                // produces — both lower to `js_regexp_new` with
                // dynamically-resolved string handles. Followup to
                // #957 / PR #959.
                if let Some(args) = args_ast {
                    if !args.is_empty() && args.iter().all(|a| a.spread.is_none()) {
                        let pattern = lower_expr(ctx, &args[0].expr)?;
                        let flags = if args.len() >= 2 {
                            Some(Box::new(lower_expr(ctx, &args[1].expr)?))
                        } else {
                            None
                        };
                        return Ok(Expr::RegExpDynamic {
                            pattern: Box::new(pattern),
                            flags,
                            // `new RegExp(x)` always constructs a fresh object —
                            // never the identity shortcut (#5586).
                            is_call: false,
                        });
                    }
                }
            }
            if matches!(
                class_name.as_str(),
                "Symbol"
                    | "BigInt"
                    | "Math"
                    | "JSON"
                    | "Atomics"
                    | "Reflect"
                    | "global"
                    | "decodeURI"
                    | "decodeURIComponent"
                    | "encodeURI"
                    | "encodeURIComponent"
                    | "eval"
                    | "isFinite"
                    | "isNaN"
                    | "parseFloat"
                    | "parseInt"
            ) && !shadowed_by_user_binding
            {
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
                return Ok(nonconstructable_builtin_throw_expr(
                    &class_name,
                    args,
                    new_byte_offset,
                ));
            }
            if class_name == "Proxy" && !shadowed_by_user_binding {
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
                let mut it = args.into_iter();
                let target = it.next().unwrap_or(Expr::Undefined);
                let handler = it.next().unwrap_or(Expr::Object(vec![]));
                return Ok(Expr::ProxyNew {
                    target: Box::new(target),
                    handler: Box::new(handler),
                });
            }
            if matches!(class_name.as_str(), "Number" | "String" | "Boolean")
                && !shadowed_by_user_binding
            {
                let mut args = new_expr
                    .args
                    .as_ref()
                    .map(|args| {
                        args.iter()
                            .map(|a| lower_expr(ctx, &a.expr))
                            .collect::<Result<Vec<_>>>()
                    })
                    .transpose()?
                    .unwrap_or_default();
                let kind = match class_name.as_str() {
                    "Number" => crate::BoxedPrimitiveKind::Number,
                    "String" => crate::BoxedPrimitiveKind::String,
                    "Boolean" => crate::BoxedPrimitiveKind::Boolean,
                    _ => unreachable!(),
                };
                // A *present* argument is coerced per spec: `new Number(x)` →
                // ToNumber(x), `new String(x)` → ToString(x). This matters for
                // an explicit `undefined`: `new Number(undefined)` is NaN and
                // `new String(undefined)` is "undefined" — distinct from the
                // *no-arg* forms `new Number()`/`new String()` which box +0/"".
                // `Number`/`Boolean` disambiguate for free: `NumberCoerce`/
                // `BooleanCoerce` always produce a non-`undefined` primitive
                // (NaN / `false`) for a present `undefined` argument. `String`
                // cannot use the same trick — `Expr::StringCoerce`
                // (`js_string_coerce`) is the *lenient* ToString used by the
                // `String(x)` call form, which renders a Symbol as its
                // descriptive string ("Symbol(desc)") instead of throwing
                // (ECMA-262 §22.1.1 step 2b requires the `new String(sym)`
                // TypeError, test262 `symbol-wrapping.js`) — so the argument is
                // passed raw and `js_boxed_string_new` applies `ToString` +
                // the Symbol rejection itself, gated on the explicit
                // `arg_present` flag below rather than an `undefined` sentinel
                // (a present-but-`undefined`-valued argument must still box to
                // `"undefined"`, not the no-arg `""` default).
                let arg_present = !args.is_empty();
                let arg = match args.drain(..).next() {
                    Some(inner) => match kind {
                        crate::BoxedPrimitiveKind::Number => Expr::NumberCoerce(Box::new(inner)),
                        crate::BoxedPrimitiveKind::String => inner,
                        crate::BoxedPrimitiveKind::Boolean => Expr::BooleanCoerce(Box::new(inner)),
                    },
                    None => Expr::Undefined,
                };
                return Ok(Expr::BoxedPrimitiveNew {
                    kind,
                    arg: Box::new(arg),
                    arg_present,
                });
            }
            if !global_intrinsic_shadowed && ctx.is_proxy_local(&class_name) {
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
                if let Some(id) = ctx.lookup_local(&class_name) {
                    return Ok(Expr::ProxyConstruct {
                        proxy: Box::new(Expr::LocalGet(id)),
                        args,
                    });
                }
            }
            // Handle AggregateError separately:
            // `new AggregateError(errors, message?, options?)`.
            //
            // #2838: `errors` is forwarded as a raw runtime value (not coerced
            // to an array literal) so the runtime consumes any iterable and
            // throws TypeError on a missing/non-iterable argument — so a
            // missing first arg defaults to `undefined`, NOT an empty array.
            // #2836: the third `options` argument carries `{ cause }`.
            if class_name == "AggregateError" && !shadowed_by_user_binding {
                if let Some(e) = error_ctor_all_operands(
                    ctx,
                    new_expr.args.as_deref().unwrap_or(&[]),
                    3,
                    |mut ops| {
                        let options = ops.pop().unwrap();
                        let message = ops.pop().unwrap();
                        let errors = ops.pop().unwrap();
                        Expr::AggregateErrorNew {
                            errors: Box::new(errors),
                            message: Box::new(message),
                            options: Some(Box::new(options)),
                            byte_offset: new_byte_offset,
                        }
                    },
                )? {
                    return Ok(e);
                }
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
                let mut iter = args.into_iter();
                let errors = iter.next().unwrap_or(Expr::Undefined);
                let message = iter.next().unwrap_or(Expr::String("".to_string()));
                let options = iter.next().map(Box::new);
                return Ok(Expr::AggregateErrorNew {
                    errors: Box::new(errors),
                    message: Box::new(message),
                    options,
                    byte_offset: new_byte_offset,
                });
            }

            // Handle Error and its subclasses
            if (class_name == "Error"
                || class_name == "TypeError"
                || class_name == "RangeError"
                || class_name == "ReferenceError"
                || class_name == "SyntaxError"
                || class_name == "BugIndicatingError")
                && !shadowed_by_user_binding
            {
                // new Error() / new Error(message) / new Error(message, { cause })
                //
                // 2-arg form detection runs at AST level (not HIR) because Phase 3
                // synthesises anon classes for closed-shape object literals — the
                // options `{ cause: e }` would become `Expr::New { __AnonShape_N }`
                // after lower_expr, and the `Expr::Object(fields)` match below
                // would miss it. Pull `cause` directly from the AST first, then
                // fall through to the standard argument lowering for other shapes.
                let ast_args = new_expr.args.as_deref().unwrap_or(&[]);
                {
                    let kind: u32 = match class_name.as_str() {
                        "TypeError" => 1,
                        "RangeError" => 2,
                        "ReferenceError" => 3,
                        "SyntaxError" => 4,
                        _ => 0,
                    };
                    let plain = class_name == "BugIndicatingError";
                    if let Some(e) = error_ctor_all_operands(ctx, ast_args, 2, |mut ops| {
                        let options = ops.pop().unwrap();
                        let message = ops.pop().unwrap();
                        if plain {
                            Expr::ErrorNew(Some(Box::new(message)), new_byte_offset)
                        } else {
                            Expr::ErrorNewWithOptions {
                                kind,
                                message: Box::new(message),
                                options: Box::new(options),
                                byte_offset: new_byte_offset,
                            }
                        }
                    })? {
                        return Ok(e);
                    }
                }
                // #2836: a 2-argument constructor — `new <ErrorKind>(message,
                // options)` — applies the ES2022 `{ cause }` option across the
                // base `Error` AND every native subclass. `BugIndicatingError`
                // (an effect-internal Error subclass) keeps its plain shape.
                if ast_args.len() == 2 && class_name != "BugIndicatingError" {
                    let msg = lower_expr(ctx, &ast_args[0].expr)?;
                    // Peel `Expr::Paren(({ cause: e }))` — SWC preserves paren
                    // nodes, so without unwrapping the literal fast path below
                    // would miss `new Error(msg, ({ cause }))`.
                    let mut opts_expr: &ast::Expr = &ast_args[1].expr;
                    while let ast::Expr::Paren(p) = opts_expr {
                        opts_expr = &p.expr;
                    }
                    // Fast path for base `Error` with a literal `{ cause: <e> }`
                    // / `{ cause }`: emits `ErrorNewWithCause` (no runtime
                    // options read). Subclasses and dynamic option objects
                    // fall through to the runtime helper below.
                    if class_name == "Error" {
                        // Only the cause-only literal: one `cause` property and
                        // nothing else. A spread or another property can change
                        // the completed object's `cause` (`{ cause: 1, ...{ cause:
                        // 2 } }` installs 2) or run code, so any other literal
                        // takes the runtime options read below.
                        'fast: {
                            if let ast::Expr::Object(opts_obj) = opts_expr {
                                if let [ast::PropOrSpread::Prop(p)] = opts_obj.props.as_slice() {
                                    match p.as_ref() {
                                        ast::Prop::KeyValue(kv) => {
                                            let key = match &kv.key {
                                                ast::PropName::Ident(i) => i.sym.to_string(),
                                                ast::PropName::Str(s) => {
                                                    s.value.as_str().unwrap_or("").to_string()
                                                }
                                                _ => break 'fast,
                                            };
                                            if key == "cause" {
                                                let cause = lower_expr(ctx, &kv.value)?;
                                                return Ok(Expr::ErrorNewWithCause {
                                                    message: Box::new(msg),
                                                    cause: Box::new(cause),
                                                    byte_offset: new_byte_offset,
                                                });
                                            }
                                        }
                                        ast::Prop::Shorthand(ident) => {
                                            let name = ident.sym.to_string();
                                            if name != "cause" {
                                                break 'fast;
                                            }
                                            let cause = if let Some(func_id) =
                                                ctx.lookup_func(&name)
                                            {
                                                Expr::FuncRef(func_id)
                                            } else if let Some(local_id) = ctx.lookup_local(&name) {
                                                Expr::LocalGet(local_id)
                                            } else if ctx.lookup_class(&name).is_some() {
                                                crate::lower::class_binding_read(
                                                    ctx,
                                                    &name,
                                                    ident.span.lo.0,
                                                )
                                            } else {
                                                break 'fast;
                                            };
                                            return Ok(Expr::ErrorNewWithCause {
                                                message: Box::new(msg),
                                                cause: Box::new(cause),
                                                byte_offset: new_byte_offset,
                                            });
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    // General case: lower the options as a runtime value and let
                    // the runtime read `.cause`. Works for `new TypeError(m,
                    // { cause })`, `new RangeError(m, opts)`, base Error with a
                    // variable-held options object, etc. ERROR_KIND_* values are
                    // hardcoded here (perry-hir has no perry-runtime dep): Error=0,
                    // TypeError=1, RangeError=2, ReferenceError=3, SyntaxError=4.
                    let kind: u32 = match class_name.as_str() {
                        "TypeError" => 1,
                        "RangeError" => 2,
                        "ReferenceError" => 3,
                        "SyntaxError" => 4,
                        _ => 0,
                    };
                    let options = lower_expr(ctx, &ast_args[1].expr)?;
                    return Ok(Expr::ErrorNewWithOptions {
                        kind,
                        message: Box::new(msg),
                        options: Box::new(options),
                        byte_offset: new_byte_offset,
                    });
                }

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

                if args.is_empty() {
                    return match class_name.as_str() {
                        "TypeError" => Ok(Expr::TypeErrorNew(
                            Box::new(Expr::Undefined),
                            new_byte_offset,
                        )),
                        "RangeError" => Ok(Expr::RangeErrorNew(
                            Box::new(Expr::Undefined),
                            new_byte_offset,
                        )),
                        "ReferenceError" => Ok(Expr::ReferenceErrorNew(
                            Box::new(Expr::Undefined),
                            new_byte_offset,
                        )),
                        "SyntaxError" => Ok(Expr::SyntaxErrorNew(
                            Box::new(Expr::Undefined),
                            new_byte_offset,
                        )),
                        _ => Ok(Expr::ErrorNew(None, new_byte_offset)),
                    };
                } else {
                    let msg = args.into_iter().next().unwrap();
                    return match class_name.as_str() {
                        "TypeError" => Ok(Expr::TypeErrorNew(Box::new(msg), new_byte_offset)),
                        "RangeError" => Ok(Expr::RangeErrorNew(Box::new(msg), new_byte_offset)),
                        "ReferenceError" => {
                            Ok(Expr::ReferenceErrorNew(Box::new(msg), new_byte_offset))
                        }
                        "SyntaxError" => Ok(Expr::SyntaxErrorNew(Box::new(msg), new_byte_offset)),
                        _ => Ok(Expr::ErrorNew(Some(Box::new(msg)), new_byte_offset)),
                    };
                }
            }

            // Handle URL class. #5912: gated so a local function/const/
            // imported-binding shadowing the global name (e.g. a vendored
            // `function URL(url?) {...}` polyfill, or `import { URL } from
            // "./my-url-polyfill"`) routes through the generic local-dispatch
            // fallback below instead of always binding to perry's native
            // WHATWG URL constructor. Uses the `shadowed_by_user_binding`
            // snapshot (NOT fresh `shadows_unqualified_global` lookups):
            // earlier arms lower `new_expr.args`, which can disturb the
            // locals scope stack before we get here (see the comment above
            // `callee_local_at_entry`).
            if class_name == "URL" && !shadowed_by_user_binding {
                return Ok(
                    lower_url_encoding_constructor(ctx, "URL", new_expr.args.as_deref())?.unwrap(),
                );
            }

            // Handle URLSearchParams / URLPattern classes
            if matches!(class_name.as_str(), "URLSearchParams" | "URLPattern")
                && !shadowed_by_user_binding
            {
                return Ok(lower_url_encoding_constructor(
                    ctx,
                    &class_name,
                    new_expr.args.as_deref(),
                )?
                .unwrap());
            }

            // Handle WeakRef class — wraps a value (object) in a weak reference object.
            // Pragmatic implementation: stores a strong reference and `deref()` always returns it.
            if class_name == "WeakRef" && !shadowed_by_user_binding {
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
                let target = args.into_iter().next().unwrap_or(Expr::Undefined);
                return Ok(Expr::WeakRefNew(Box::new(target)));
            }

            // Handle FinalizationRegistry class — registers cleanup callbacks invoked when
            // tracked targets are GC'd. Pragmatic implementation: stores registrations but
            // never fires the callback (Perry's GC doesn't track weak references yet).
            if class_name == "FinalizationRegistry" && !shadowed_by_user_binding {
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
                let cb = args.into_iter().next().unwrap_or(Expr::Undefined);
                return Ok(Expr::FinalizationRegistryNew(Box::new(cb)));
            }
            // Handle TextEncoder constructor
            if class_name == "TextEncoder" && !shadowed_by_user_binding {
                return Ok(lower_url_encoding_constructor(
                    ctx,
                    "TextEncoder",
                    new_expr.args.as_deref(),
                )?
                .unwrap());
            }
            // Handle TextDecoder constructor: new TextDecoder(label?, opts?).
            // Options that are not a plain object literal construct through
            // the runtime `TextDecoder`, which reads them with [[Get]].
            if class_name == "TextDecoder" && !shadowed_by_user_binding {
                if let Some(decoder) =
                    lower_url_encoding_constructor(ctx, "TextDecoder", new_expr.args.as_deref())?
                {
                    return Ok(decoder);
                }
                // `new globalThis.TextDecoder(...)` reaches here with a bare
                // callee a same-named user binding would capture.
                if force_global_intrinsic {
                    let args = lower_optional_args(ctx, new_expr.args.as_deref())?;
                    return Ok(global_property_new_dynamic(
                        "TextDecoder",
                        args,
                        new_byte_offset,
                    ));
                }
                let callee = lower_expr(ctx, &new_expr.callee)?;
                let args = lower_optional_args(ctx, new_expr.args.as_deref())?;
                return Ok(Expr::NewDynamic {
                    cjs_class_ref: None,
                    byte_end: 0,
                    callee: Box::new(callee),
                    args,
                    byte_offset: new_byte_offset,
                    callee_text: None,
                });
            }

            // Handle Uint8Array constructor
            if class_name == "Uint8Array" && !shadowed_by_user_binding {
                // new Uint8Array() or new Uint8Array(length) or new Uint8Array(array)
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
                if args.is_empty() {
                    return Ok(Expr::Uint8ArrayNew(None));
                } else if args.len() == 1 {
                    return Ok(Expr::Uint8ArrayNew(Some(Box::new(
                        args.into_iter().next().unwrap(),
                    ))));
                }
                // 2+ args: fall through to Expr::New to handle
                // new Uint8Array(buffer, byteOffset, length) etc.
            }

            // Handle other typed-array constructors (Int8/16/32, Uint16/32, Float32/64,
            // Uint8ClampedArray). Uint8Array stays on the Buffer path above.
            if let Some(kind) = crate::ir::typed_array_kind_for_name(class_name.as_str()) {
                if class_name != "Uint8Array" && !shadowed_by_user_binding {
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
                    if args.is_empty() {
                        return Ok(Expr::TypedArrayNew { kind, arg: None });
                    } else if args.len() == 1 {
                        return Ok(Expr::TypedArrayNew {
                            kind,
                            arg: Some(Box::new(args.into_iter().next().unwrap())),
                        });
                    }
                    // Multi-arg form (buffer, byteOffset, length): fall through.
                }
            }

            // #10359: no dedicated intrinsic arm matched a re-dispatched
            // `new globalThis.<name>()` whose name a user binding shares. Every
            // arm below resolves by name (`Expr::New { class_name }`, `FuncRef`,
            // `LocalGet`), so it would construct that binding — construct the
            // global property's value instead.
            if global_intrinsic_shadowed
                || (source_class_name == "MessageEvent"
                    && !global_name_has_user_binding(ctx, source_class_name))
            {
                let args = lower_optional_args(ctx, new_expr.args.as_deref())?;
                return Ok(global_property_new_dynamic(
                    source_class_name,
                    args,
                    new_byte_offset,
                ));
            }

            let mut args = new_expr
                .args
                .as_ref()
                .map(|args| {
                    args.iter()
                        .map(|a| lower_expr(ctx, &a.expr))
                        .collect::<Result<Vec<_>>>()
                })
                .transpose()?
                .unwrap_or_default();
            if let Some(func_id) = callee_func_at_entry {
                return Ok(Expr::NewDynamic {
                    cjs_class_ref: None,
                    byte_end: 0,
                    callee: Box::new(Expr::FuncRef(func_id)),
                    args,
                    byte_offset: new_byte_offset,
                    callee_text: None,
                });
            }
            // Extract explicit type arguments if present (e.g., new Box<number>(42))
            let type_args = new_expr
                .type_args
                .as_ref()
                .map(|ta| {
                    ta.params
                        .iter()
                        .map(|t| extract_ts_type_with_ctx(t, Some(ctx)))
                        .collect()
                })
                .unwrap_or_default();
            if ctx.lookup_class(&class_name).is_none() {
                if let Some(resolved) = ctx.resolve_class_alias(&class_name) {
                    if is_fetch_constructor_name(&resolved) || resolved == "WebSocket" {
                        if is_fetch_constructor_name(&resolved) {
                            ctx.uses_fetch = true;
                        }
                        if ctx.is_global_class_alias(&class_name)
                            && let Some(id) = callee_local_at_entry
                        {
                            return Ok(Expr::NewDynamic {
                                cjs_class_ref: None,
                                byte_end: 0,
                                callee: Box::new(Expr::LocalGet(id)),
                                args,
                                byte_offset: new_byte_offset,
                                callee_text: None,
                            });
                        }
                        // The alias holds the global (`const NativeHeaders =
                        // globalThis.Headers`), but `Expr::New` names its class
                        // by string: a program class of the same name (srvx's
                        // `class Headers` wrapping the native one) would be
                        // constructed in its place. Construct the global's value.
                        if ctx.is_global_class_alias(&class_name)
                            && global_name_has_user_binding(ctx, &resolved)
                        {
                            return Ok(global_property_new_dynamic(
                                &resolved,
                                args,
                                new_byte_offset,
                            ));
                        }
                        return Ok(Expr::New {
                            byte_end: 0,
                            class_name: resolved,
                            args,
                            type_args,
                            byte_offset: new_byte_offset,
                            cap_args_appended: 0,
                        });
                    }
                }
            }
            // A local/param binding lexically shadows any same-named outer
            // `let`/`const` class alias AND any same-named module-scope class
            // declaration. When `callee_local_at_entry` is set (a local was
            // in scope at the top of this arm, before arg lowering could
            // disturb the scope), route the construct through that VALUE —
            // even if `resolve_class_alias` would otherwise resolve
            // `class_name` to a stale enclosing-scope alias (its map is
            // name-keyed, not scope-aware), and even if a class of this name
            // exists (the local shadows it; constructing the class instead
            // ran the WRONG constructor for mysql2's bundled factories).
            if let Some(local_id) = callee_local_at_entry {
                // …but NOT when the local IS the class's own alias binding
                // (`const E2 = class extends Event {}` — `let_class_aliases`
                // maps E2 to its class): the static path carries the exact
                // builtin-parent construction (#6336's Event/Map native
                // attach), which the generic dynamic construct does not.
                // A shadowing local over an UNRELATED same-named class
                // declaration has no alias entry, so wall 7's reroute keeps
                // firing. When two class expressions claimed this name, the
                // binding's OWN class is used (#10489), never the first
                // claimant's.
                match ctx
                    .inferred_class_bindings
                    .class_key_for(local_id, &class_name)
                {
                    Some(key) => {
                        class_name = key.to_string();
                        class_binding = Some(local_id);
                    }
                    None => {
                        return Ok(Expr::NewDynamic {
                            cjs_class_ref: None,
                            byte_end: 0,
                            callee: Box::new(Expr::LocalGet(local_id)),
                            args,
                            byte_offset: new_byte_offset,
                            callee_text: None,
                        });
                    }
                }
            }
            // Issue #838 followup (b): when `<Ident>` is NOT a real
            // class but resolves to a local binding, route through
            // `Expr::NewDynamic { callee: LocalGet(id), … }` so codegen
            // reaches the `js_new_function_construct` helper. dayjs's
            // minified outer `var _ = (function(){function M(){…}; …;
            // return M; })()` flows here: `_`'s init is a `Call` (not a
            // raw `Closure`/`FuncRef`), so the `function_valued_locals`
            // tracking can't prove function-ness at HIR time — but the
            // runtime helper performs its own `CLOSURE_MAGIC` check
            // before dispatching the constructor, so non-callable
            // receivers fall back to a class_id=0 empty-object
            // allocation that matches the pre-fix baseline. Real
            // classes still win — the `lookup_class` check above
            // returns `Expr::New { class_name }` before reaching here.
            if ctx.lookup_class(&class_name).is_none()
                && ctx.resolve_class_alias(&class_name).is_none()
            {
                if let Some(local_id) = callee_local_at_entry.or_else(|| {
                    // #8040: the same nearer-class rule as the snapshot above —
                    // a re-lookup here must not resurrect the outer local the
                    // class shadows.
                    if class_shadows_callee_local {
                        None
                    } else {
                        ctx.lookup_local(&class_name)
                    }
                }) {
                    return Ok(Expr::NewDynamic {
                        cjs_class_ref: None,
                        byte_end: 0,
                        callee: Box::new(Expr::LocalGet(local_id)),
                        args,
                        byte_offset: new_byte_offset,
                        callee_text: None,
                    });
                }
                // #4698: `new <imported-binding>()` where the binding is a
                // function (or a `const`/`let` holding a closure) imported from
                // another module is intentionally NOT rerouted here. At lowering
                // time (single collect_modules pass) an imported class and an
                // imported function are indistinguishable — both are unknown to
                // `lookup_class`/`lookup_func` and both appear in the imported
                // bindings — and the cross-module class-inline machinery in
                // `collect_modules` relies on `new <ImportedClass>()` staying as
                // `Expr::New { class_name }`. Rerouting to `NewDynamic` here
                // broke that (the `dependency_is_transformed_before_importer…`
                // test). Instead, the codegen `lower_new` fallback detects an
                // imported *function/closure* value (a name that is NOT a
                // registered class but IS an imported binding) and constructs it
                // via `js_new_function_construct` — see
                // `perry-codegen/src/lower_call/new.rs`.
            }
            // A named native-module export whose public name is not a class
            // name still has a real runtime function value. Route `new` over
            // that value through the dynamic constructor check instead of the
            // static `Expr::New { class_name }` fallback, which would merely
            // allocate an empty placeholder. This is where Node distinguishes
            // constructable JavaScript wrappers (`repl.start`, `events.init`)
            // from native non-constructors (`path.toNamespacedPath`). The
            // runtime's explicit export metadata makes that decision. Keep
            // capitalized class exports on the specialized paths below, except
            // WASI: its registered runtime constructor owns the native context.
            if let Some((module, Some(export))) = ctx.lookup_native_module(&class_name) {
                // A declared class can fall through to static New below even
                // while the module-global import registry still has its name.
                // Class/value owners must win over that stale import entry.
                if module == "net"
                    && let Some(method) = net_constructor(export)
                    && ctx.lookup_class(&class_name).is_none()
                    && !ctx
                        .resolve_class_alias(&class_name)
                        .is_some_and(|name| ctx.lookup_class(&name).is_some())
                    && callee_local_at_entry.is_none()
                    && ctx.lookup_local(&class_name).is_none()
                {
                    return Ok(Expr::NativeMethodCall {
                        byte_offset: new_expr.span.lo.0,
                        module: "net".to_string(),
                        class_name: None,
                        object: None,
                        method: method.to_string(),
                        args,
                    });
                }
                if (module == "wasi" && export == "WASI")
                    || export
                        .chars()
                        .next()
                        .is_some_and(|first| !first.is_uppercase())
                {
                    return Ok(Expr::NewDynamic {
                        cjs_class_ref: None,
                        byte_end: 0,
                        callee: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: new_byte_offset,
                            object: Box::new(Expr::NativeModuleRef(module.to_string())),
                            property: export.to_string(),
                        }),
                        args,
                        byte_offset: new_byte_offset,
                        callee_text: None,
                    });
                }
            }
            // #wall: an ALIASED named import of a native built-in class
            // (`import { BlockList as Wj4 } from "net"; new Wj4()`) must
            // construct exactly like the un-aliased form. The bare-ident
            // construction below falls through to `Expr::New { class_name }`,
            // and codegen's builtin-`New` dispatch recognizes the class by its
            // LITERAL name ("BlockList", "SocketAddress", "Socket", "Server",
            // "URL", …). Under an alias the local name ("Wj4") misses every
            // arm, so codegen builds an empty placeholder object with no native
            // methods (`q.addSubnet` → "addSubnet is not a function").
            //
            // `lookup_native_module` is already alias-aware: the named-import
            // lowering registers `local → (module, Some(<imported>))`, so a
            // native-class import resolves the alias to its imported export
            // name. Rewrite `class_name` to that export so the alias path is
            // byte-for-byte identical to the un-aliased path. This is a no-op
            // for the un-aliased case (export == local) and only fires for
            // native-module class imports (a user `import { foo as bar }` from
            // a TS module registers as an imported func, NOT a native module,
            // so `lookup_native_module` returns None — no over-trigger). A
            // user class or local of the alias name shadows it (handled by the
            // `lookup_class`/`lookup_local` returns above that precede this).
            if class_name
                .chars()
                .next()
                .map(|c| c.is_uppercase())
                .unwrap_or(false)
            {
                if let Some((_module, Some(export))) = ctx.lookup_native_module(&class_name) {
                    if export != class_name
                        && ctx.lookup_class(&class_name).is_none()
                        && ctx.lookup_local(&class_name).is_none()
                    {
                        class_name = export.to_string();
                    }
                }
            }
            // An identifier that resolves to no lexical, function, class,
            // import, native-module, or global-constructor binding fails while
            // evaluating the constructor reference.  That is a ReferenceError
            // (`new Missing()`), distinct from the TypeError produced when a
            // present binding's value is non-constructable.
            //
            // #8882: the failure must be decided when the `new` EXECUTES, not
            // here. Two shapes the lowering-time lookups cannot see: (1) a
            // class declared in a function body that is lowered LATER — the
            // CJS wrap leaves some top-level classes inside the module IIFE
            // while hoisting their siblings, so a hoisted `LRUCache`
            // constructor's `new SentinelNode()` (Next's `lru-cache.js`) is
            // lowered before the `__perry_cjs_factory` body registers
            // `SentinelNode`; (2) a global that exists only at runtime
            // (`typeof IntersectionObserver === "function" && new
            // IntersectionObserver(…)`). An unconditional, NAMELESS `ReferenceError: identifier is
            // not defined` for both would kill the whole application at init. A
            // name declared as a class anywhere in the module keeps the
            // late-bound by-name `Expr::New` below (codegen resolves it
            // through the module class table), and any other
            // name is read off `globalThis` when the `new` runs, throwing the
            // spec `ReferenceError: <name> is not defined` on a true miss.
            //
            // Consult the native-module registry under BOTH the (possibly
            // rewritten) `class_name` AND the original `source_class_name`.
            // The alias-rewrite block just above replaces `class_name` with a
            // native class's EXPORT name (`Wj4` → `BlockList`) so the
            // construction path below matches the un-aliased form, but the
            // registry is keyed on the LOCAL import name (`Wj4`), so
            // `lookup_native_module(&class_name)` misses under the export name.
            // Checking `source_class_name` recognizes the aliased native import
            // as resolved; without it, an aliased `import { BlockList as Wj4 }`
            // / `{ AsyncLocalStorage as J_z }` / `{ PassThrough as Lrz }` (none
            // of which are reified global builtins) would fall through to this throw
            // at module init even though the binding is perfectly resolvable.
            if ctx.lookup_class(&class_name).is_none()
                && ctx.resolve_class_alias(&class_name).is_none()
                && ctx.lookup_local(&class_name).is_none()
                && ctx.lookup_func(&class_name).is_none()
                && ctx.lookup_imported_func(&class_name).is_none()
                && ctx.lookup_native_module(&class_name).is_none()
                && ctx.lookup_native_module(source_class_name).is_none()
                && !ctx.forward_class_names.contains(source_class_name)
                && !ctx.class_decl_names_any_depth.contains(source_class_name)
                && !is_reified_global_builtin_constructor(&class_name)
            {
                // Same wording as the bare-identifier arm so one grep over the
                // compile log lists every name that will be resolved at
                // runtime — #8882 could not be attributed from the log because
                // the `new` path never said which identifier it gave up on.
                if !ctx.platform_globals.contains(source_class_name) {
                    eprintln!(
                        "  Warning: unknown identifier '{source_class_name}' — assuming global; `new {source_class_name}()` resolves it by name on globalThis at runtime (ReferenceError on a miss)"
                    );
                }
                return Ok(Expr::NewDynamic {
                    cjs_class_ref: None,
                    byte_end: 0,
                    callee: Box::new(super::unresolved_global_get_expr(
                        source_class_name.to_string(),
                        new_byte_offset,
                    )),
                    args,
                    byte_offset: new_byte_offset,
                    callee_text: None,
                });
            }
            // Issue #212: classes nested in a function may capture
            // enclosing-scope locals. `lower_class_decl` extended the
            // constructor with one synthesized param per captured id;
            // pass each as `LocalGet(id)` here so the outer scope's
            // current value is snapshotted onto the new instance.
            //
            // Issue #740: when `class_name` is the name of a `let/const`
            // alias (`const C = Inner` or `const C = makeChild(...)`
            // where the returned class is statically known via a
            // `ClassRef` chain), resolve through the alias before
            // looking up captures. Plain function-return aliases
            // (`const C = makeChild("foo")`) can't be resolved at HIR
            // time — those flow through the closure mechanism in
            // `compile_function` (the function body inlines `new`
            // with the captures forwarded correctly).
            let lookup_name = ctx
                .resolve_class_alias(&class_name)
                .unwrap_or_else(|| class_name.clone());
            let class_captures: Vec<LocalId> = ctx
                .lookup_class_captures(&lookup_name)
                .map(|c| c.to_vec())
                .unwrap_or_default();
            // The class table is module-wide, but a class that captures
            // function locals is only in scope where those locals are. A
            // `new <name>()` with no binding of its own whose class captures
            // locals of a function this site is not inside (a bundle's
            // `var Response = class {..}` in one factory, `new Response(..)`
            // in another) names whatever `<name>` resolves to in the global
            // scope — usually a global the program assigned at runtime
            // (`globalThis.Response = require("undici").Response`). The static
            // construct would forward those foreign locals as the class
            // environment and run the constructor with every capture
            // undefined. Resolve the name on globalThis when the `new` runs.
            if callee_local_at_entry.is_none()
                && class_binding.is_none()
                && !class_captures.is_empty()
                && class_captures
                    .iter()
                    .any(|cid| !ctx.locals.id_set().contains(cid))
            {
                return Ok(Expr::NewDynamic {
                    cjs_class_ref: None,
                    byte_end: 0,
                    callee: Box::new(super::unresolved_global_get_expr(
                        source_class_name.to_string(),
                        new_byte_offset,
                    )),
                    args,
                    byte_offset: new_byte_offset,
                    callee_text: None,
                });
            }
            // #6538: record how many trailing cap forwards we append so codegen
            // reads the provenance explicitly instead of inferring it from the
            // arg shape.
            let cap_args_appended = class_captures.len() as u32;
            for cid in class_captures {
                args.push(Expr::LocalGet(cid));
            }
            let construct = Expr::New {
                byte_end: 0,
                class_name,
                args,
                type_args,
                byte_offset: new_byte_offset,
                cap_args_appended,
            };
            // A guarded class-environment class is constructed statically
            // through its binding; the binding holds this evaluation's class
            // value, which is recorded on the instance once the class has had
            // more than one evaluation (see `Expr::ClassEnvStamp`).
            match class_binding {
                Some(binding) if ctx.is_class_env_guarded(&lookup_name) => {
                    Ok(Expr::ClassEnvStamp {
                        class_name: lookup_name,
                        instance: Box::new(construct),
                        evaluation: Box::new(Expr::LocalGet(binding)),
                    })
                }
                _ => Ok(construct),
            }
        }
        // Non-identifier callee (e.g., new (condition ? A : B)() or new someVar()).
        _ => lower_new_non_ident(ctx, new_expr, callee_expr, new_byte_offset),
    }
}
