//! Function call expression lowering: `ast::Expr::Call`.
//!
//! Tier 2.3 round 4 (v0.5.339) — extracts the 3,986-LOC `Call` arm
//! from `lower_expr`. By far the largest single arm in the entire
//! codebase. This is a giant dispatcher: figure out what's being
//! called (built-in like Math.floor, native module method like
//! `mysql.query()`, user function, closure, etc.) and emit the right
//! HIR variant.
//!
//! Pattern matches the prior expr_*.rs extractions: free
//! `pub(super) fn` entry, recursion through `super::lower_expr`.
//! Module is intentionally one big function; further sub-extraction
//! by call category (Math / JSON / fetch / native / class-static /
//! …) is a follow-up — splitting them all in a single PR would
//! balloon the diff and the borrow-checker dance is non-trivial.

use anyhow::Result;
use swc_ecma_ast as ast;

use crate::ir::*;
use crate::lower_types::extract_ts_type_with_ctx;
use crate::types::Type;

use super::lower_expr::{lower_chain_reference_call, parenthesized_chain_member};
use super::{FuncDefaults, LoweringContext, lower_expr};

/// A remaining qualified name does not establish an Array receiver.
fn is_qualified_type_name(name: &str) -> bool {
    name.contains('.')
}

/// A generic base that names an array type. Any other generic base (`Pick`,
/// `Omit`, `Readonly`, a user generic) describes some other value whose own
/// methods may share names with `Array.prototype`.
fn is_array_generic_base(base: &str) -> bool {
    matches!(base, "Array" | "ReadonlyArray")
}

fn is_typed_array_type(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Named(name)
            if matches!(
                name.as_str(),
                "Int8Array"
                    | "Int16Array"
                    | "Int32Array"
                    | "Uint8Array"
                    | "Uint8ClampedArray"
                    | "Uint16Array"
                    | "Uint32Array"
                    | "Float16Array"
                    | "Float32Array"
                    | "Float64Array"
                    | "BigInt64Array"
                    | "BigUint64Array"
            )
    )
}

fn typed_array_lacks_array_method(name: &str) -> bool {
    matches!(
        name,
        "flat" | "flatMap" | "push" | "pop" | "shift" | "unshift" | "splice" | "toSpliced"
    )
}

mod array_only_methods;
#[cfg(test)]
mod array_only_methods_tests;
#[cfg(test)]
mod builtin_named_user_methods_tests;
mod crypto;
mod globals;
mod imported_array_methods;
mod inline_array_methods;
pub(crate) mod intrinsics;
mod local_array_methods;
#[cfg(test)]
mod missing_argument_tests;
mod module_class_static;
#[cfg(test)]
mod module_class_static_tests;
#[cfg(test)]
mod module_object_prototype_tests;
mod module_static;
pub(crate) use module_static::math_intrinsic;
mod name_fold;
mod native_module;
pub(super) use native_module::{
    esm_export_cell, written_module_namespace_member, written_node_member_callee,
};
mod native_module_spread_tests;

/// Does this call pass any argument with `...`?
///
/// Lowered call arguments are flat: a spread operand arrives as ONE argument
/// holding the whole array. An intrinsic arm that consumes `args`
/// positionally therefore computes the wrong thing for a spread call —
/// `Object.assign({}, ...sources)` copied the array's indices ("0", "1")
/// instead of each source's properties (prettier's option table, which then
/// threw `Unexpected type undefined`), `JSON.stringify(...[v])` printed `[v]`,
/// `parseInt(...["ff", 16])` was NaN. Such an arm declines a spread call, and
/// the generic tail builds an `Expr::CallSpread` over the callee, which
/// materializes the arguments and calls the real built-in.
pub(super) fn call_has_spread_arg(call: &ast::CallExpr) -> bool {
    call.args.iter().any(|arg| arg.spread.is_some())
}

/// The callee of a built-in static call that the member-shaped call paths do not
/// take: a spread call (`JSON.stringify(...xs)`, `Array.of(...xs)`,
/// `Reflect.has(...xs)`), or a callee inside parentheses or a TS-only wrapper
/// (`(Array.isArray)(x)`, `(Math.max as any)(1, 2)`, `JSON.parse!(s)`). A direct
/// non-spread `Ns.method(x)` keeps the collapsed shape: the intrinsic arms and
/// codegen's member-call path dispatch it on the namespace.
///
/// In member-object position a built-in namespace collapses to the intrinsic
/// static surface `PropertyGet { GlobalGet(0), method }` — the receiver is
/// dropped (`expr_member::member_tail`, #973/#4139) because the positional
/// intrinsic arms recognise that shape. A spread call takes none of those arms
/// (`call_has_spread_arg`), and a wrapped callee is not the member expression they
/// match on; the generic dispatch then has no receiver to find `method` on. Give it
/// the real namespace object back, so the call dispatches `method` by name on it, as
/// `globalThis.JSON.stringify(...xs)` does. `console` keeps the collapsed
/// shape: codegen's `console.log(...xs)` arm matches it.
fn restore_builtin_static_receiver(
    ctx: &LoweringContext,
    ast_callee: &ast::Expr,
    callee: Expr,
) -> Expr {
    let Expr::PropertyGet {
        object,
        property,
        byte_offset,
        byte_end,
    } = callee
    else {
        return callee;
    };
    let namespace = match unwrap_call_callee_ts_wrappers(ast_callee) {
        ast::Expr::Member(member) if matches!(object.as_ref(), Expr::GlobalGet(0)) => {
            match member.obj.as_ref() {
                ast::Expr::Ident(ident) => Some(ident.sym.as_ref()),
                _ => None,
            }
        }
        _ => None,
    };
    let (object, byte_end) = match namespace {
        Some(name)
            if !matches!(name, "console" | "globalThis" | "global")
                && crate::analysis::is_builtin_global_value_name(name)
                && !ctx.shadows_unqualified_global(name) =>
        {
            let namespace = Expr::PropertyGet {
                byte_end: 0,
                object,
                property: name.to_string(),
                byte_offset: 0,
            };
            (Box::new(namespace), 0)
        }
        // The callee is unchanged: it keeps the span that names the call.
        _ => (object, byte_end),
    };
    Expr::PropertyGet {
        byte_end,
        object,
        property,
        byte_offset,
    }
}
mod nested_namespace;
mod object_static;
mod os;
mod patched_builtin_call;
pub(in crate::lower) use patched_builtin_call::report_written_builtin;
mod patched_proto_call;
mod post_args_dispatch;
mod prescans;
mod reflect_args;
mod regex_string;
mod sequence_callee;
#[cfg(test)]
mod sequence_callee_tests;
#[cfg(test)]
mod server_response_call_tests;
mod static_and_instance;
mod static_receiver;
mod stream;
mod suspended_receiver;
mod textencoder;
mod url_date_instance;
mod url_search_params;
#[cfg(test)]
mod wrapped_static_callee_tests;

use array_only_methods::try_array_only_methods;
use globals::try_global_builtins;
use imported_array_methods::try_imported_array_methods;
use inline_array_methods::try_inline_array_methods;
use intrinsics::{
    check_eval_function_call, try_bare_regexp_call, try_dynamic_require, try_embed_wasm,
    try_function_return_this, try_import_meta_require, try_iterator_from,
    try_native_arena_intrinsics, try_native_arena_public_api, try_native_memory_public_api,
    try_pod_layout_constants, try_precompile, try_require_literal,
    try_strict_eval_arguments_assignment, validate_native_scalar_conversion_call,
};
use local_array_methods::try_local_array_methods;
use module_class_static::try_module_class_static;
use module_static::try_module_static_methods;
use native_module::try_native_module_methods;
use nested_namespace::{
    try_dns_promises_namespace, try_path_subnamespace, try_process_hrtime_bigint,
    try_process_memory_usage_rss, try_punycode_ucs2_namespace, try_util_types_namespace,
    try_web_crypto_subtle,
};
use post_args_dispatch::{
    try_array_static_alias_call, try_object_static_alias_call, try_proxy_call,
};
use prescans::run_call_prescans;
use regex_string::try_regex_string_methods;
use static_and_instance::try_static_method_and_instance;
use textencoder::try_textencoder_decoder;
use url_date_instance::try_url_date_weakref_instance;

pub(crate) fn unwrap_call_callee_ts_wrappers(e: &ast::Expr) -> &ast::Expr {
    let mut cur = e;
    loop {
        match cur {
            ast::Expr::TsAs(x) => cur = &x.expr,
            ast::Expr::TsNonNull(x) => cur = &x.expr,
            ast::Expr::TsSatisfies(x) => cur = &x.expr,
            ast::Expr::TsTypeAssertion(x) => cur = &x.expr,
            ast::Expr::TsConstAssertion(x) => cur = &x.expr,
            ast::Expr::TsInstantiation(x) => cur = &x.expr,
            ast::Expr::Paren(x) => cur = &x.expr,
            _ => return cur,
        }
    }
}

/// How a call of a SuperProperty (`super.m`, `super[k]`) finds its member.
pub(crate) enum SuperCallHome {
    /// A member named in the source of a class: codegen resolves it from the
    /// parent of the class that holds the call.
    Class(String),
    /// The home object by value, and the key evaluated at the call.
    Object(Box<Expr>),
}

/// The member lookup of a super call here, or `None` where no home object is
/// known to the lowering (the callee is then lowered as a plain read).
pub(crate) fn super_call_home(
    ctx: &LoweringContext,
    prop: &ast::SuperProp,
) -> Option<SuperCallHome> {
    if let Some(home_id) = ctx.object_super_home_stack.last().copied() {
        return Some(SuperCallHome::Object(Box::new(Expr::LocalGet(home_id))));
    }
    let literal = match prop {
        ast::SuperProp::Ident(ident) => Some(ident.sym.to_string()),
        ast::SuperProp::Computed(computed) => match computed.expr.as_ref() {
            ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str().map(|s| s.to_string()),
            ast::Expr::Lit(ast::Lit::Num(n))
                if n.value.is_finite()
                    && n.value.fract() == 0.0
                    && n.value >= i64::MIN as f64
                    && n.value <= i64::MAX as f64 =>
            {
                Some(if n.value == 0.0 {
                    "0".to_string()
                } else {
                    (n.value as i64).to_string()
                })
            }
            _ => None,
        },
    };
    match literal {
        Some(method) => Some(SuperCallHome::Class(method)),
        None => super::expr_misc::class_super_home(ctx)
            .map(|home| SuperCallHome::Object(Box::new(home))),
    }
}

/// A call whose callee is a SuperProperty, whatever its argument list looks
/// like: `super.m(x)`, `super.m(...xs)`, `super[k](...xs)`, and the tagged
/// template super.m`..`. The member is looked up from the parent of the home
/// object and called with `this` = the current `this` (ECMA-262 13.3.7.1
/// SuperProperty, 6.2.5.2 GetThisValue, 13.3.6.2 EvaluateCall). Every such
/// call is lowered here, so none loses its receiver or its spread.
pub(crate) fn lower_super_member_call(
    ctx: &mut LoweringContext,
    super_prop: &ast::SuperPropExpr,
    home: SuperCallHome,
    args: Vec<CallArg>,
    byte_offset: u32,
) -> Result<Expr> {
    let spread = args.iter().any(|a| matches!(a, CallArg::Spread(_)));
    let positional = |args: Vec<CallArg>| -> Vec<Expr> {
        args.into_iter()
            .map(|(CallArg::Expr(e) | CallArg::Spread(e))| e)
            .collect()
    };
    let home = match home {
        SuperCallHome::Class(method) if spread => {
            return Ok(Expr::SuperMethodCallSpread { method, args });
        }
        SuperCallHome::Class(method) => {
            return Ok(Expr::SuperMethodCall {
                method,
                args: positional(args),
            });
        }
        SuperCallHome::Object(home) => home,
    };
    let key = Box::new(match &super_prop.prop {
        ast::SuperProp::Ident(ident) => Expr::String(ident.sym.to_string()),
        ast::SuperProp::Computed(computed) => lower_expr(ctx, &computed.expr)?,
    });
    let receiver = Box::new(Expr::This);
    if spread {
        return Ok(Expr::CallSpread {
            byte_offset: 0,
            byte_end: 0,
            callee: Box::new(Expr::ObjectSuperPropertyGet {
                home,
                key,
                receiver,
            }),
            args,
            type_args: Vec::new(),
            callee_text: None,
        });
    }
    Ok(Expr::ObjectSuperMethodCall {
        byte_offset,
        home,
        key,
        receiver,
        args: positional(args),
    })
}

/// #6677 — the method name of a namespace-builtin call callee, for EITHER the
/// dot form (`Math.max(...)`) or the string-literal computed form
/// (`Math["max"](...)`). Per spec `obj.m()` and `obj["m"]()` are equivalent for
/// a string key, so the call-dispatch arms that statically devirtualize
/// `Math`/`JSON`/`Object`/… methods must fire for both forms — otherwise a
/// string-literal computed key never matches the `MemberProp::Ident`-only gate,
/// falls through to generic dispatch (which drops the namespace receiver and
/// lowers the callee to an undefined global), and throws
/// `TypeError: value is not a function` at runtime. The property-READ side
/// already normalizes both forms via `expr_member::static_member_prop_name`;
/// this is the borrowing (`&str`, no allocation) call-side twin, mirroring the
/// `Symbol['for']`/`Symbol['keyFor']` precedent in `native_module.rs`. Returns
/// `None` for a dynamic (non-string-literal) computed key, which must keep the
/// runtime index path.
pub(super) fn static_call_prop_name(prop: &ast::MemberProp) -> Option<&str> {
    match prop {
        ast::MemberProp::Ident(p) => Some(p.sym.as_ref()),
        ast::MemberProp::Computed(c) => match c.expr.as_ref() {
            ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str(),
            _ => None,
        },
        ast::MemberProp::PrivateName(_) => None,
    }
}

/// A call that `text_marks` put in.
fn try_text_mark(ctx: &mut LoweringContext, call: &ast::CallExpr) -> Result<Option<Expr>> {
    if !matches!(&call.callee, ast::Callee::Expr(callee) if matches!(callee.as_ref(),
        ast::Expr::Ident(name) if name.sym == crate::text_marks::MARK))
    {
        return Ok(None);
    }
    let args = call.args.iter().map(|arg| lower_expr(ctx, &arg.expr));
    let args = args.collect::<Result<Vec<_>>>()?;
    Ok(Some(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: "js_text_mark".into(),
            param_types: vec![Type::Any; 2],
            return_type: Type::Any,
        }),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }))
}

/// `process.env.f()` calls with `process.env` as `this`: the callee is a member
/// of that object, not a read of a variable. Only a call that gives the result
/// of `lowered` is meant.
pub(super) fn env_method_receiver(lowered: &mut Expr) {
    match lowered {
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            env_method_receiver(then_expr);
            env_method_receiver(else_expr);
        }
        Expr::ScopedTemp { value, body, .. } => {
            env_method_receiver(value);
            env_method_receiver(body);
        }
        result => env_callee_as_member(result),
    }
}

fn env_callee_as_member(call: &mut Expr) {
    let (Expr::Call { callee, .. } | Expr::CallSpread { callee, .. }) = call else {
        return;
    };
    let callee = callee.as_mut();
    let object = Box::new(Expr::ProcessEnv);
    *callee = match std::mem::replace(callee, Expr::Undefined) {
        Expr::EnvGet(property) => Expr::PropertyGet {
            object,
            property,
            byte_offset: 0,
            byte_end: 0,
        },
        Expr::EnvGetDynamic(index) => Expr::IndexGet {
            object,
            index,
            byte_offset: 0,
            byte_end: 0,
            element_offset: 0,
        },
        other => other,
    };
}

/// Issue #1132 — scope the native-instance param tags that
/// `lower_call_inner`'s pre-scans register (createServer's
/// `(req, res)`, http.get's `(res)`, fastify's `(req, reply)`, …) to the call expression that owns the
/// handler arrow.
///
/// Those pre-scans `register_native_instance(...)` BEFORE the handler
/// arrow's `lower_arrow` runs (so the arrow body can see the tag),
/// which means the tag is pushed at the *enclosing* scope position —
/// before the arrow's own `enter_scope` mark — so the arrow's
/// `exit_scope` does NOT truncate it, so the tag would leak into the enclosing scope.
///
/// This function snapshots `native_instances.len()` here, runs the real
/// lowering (which registers + uses the pre-scan tags while the
/// handler arrow body is lowered, all within this call), then
/// truncate back to the snapshot on the way out. The pre-scan tags
/// only ever matter while their handler arrow's body is being lowered
/// — which happens inside this `lower_call` invocation — so dropping
/// them when the call returns restores any outer binding of the same
/// name without affecting correctness. Nested calls each get their
/// own snapshot, so an inner http.get's `(res)` tag is dropped when
/// the inner call returns, re-exposing the outer createServer's
/// `(res)` for any later use in the outer body.
pub(super) fn lower_call(ctx: &mut LoweringContext, call: &ast::CallExpr) -> Result<Expr> {
    let ni_mark = ctx.native_instances.len();
    // #1723: snapshot/restore the one-shot #503 suppression flag around the
    // whole call. `lower_call_inner` may set it (for a `ns[dynamicKey].method()`
    // receiver) but a dispatch arm could `return` before the receiver is
    // lowered, leaving the flag set. Restoring here keeps it from leaking into
    // a sibling expression.
    let prev_suppress = ctx.suppress_stdlib_dispatch_guard_once;
    // #12643: a namespace call dynamic code may redirect is lowered as usual
    // and then guarded by its namespace's shadow bit.
    let mut ns_guard = None;
    let named = patched_builtin_call::named_builtin_call(ctx, call);
    let result = lower_call_inner(ctx, call, &mut ns_guard).map(|mut fast| {
        env_method_receiver(&mut fast);
        match ns_guard {
            Some(guard) => guard.wrap(fast),
            None => fast,
        }
    });
    let result =
        result.and_then(|lowered| suspended_receiver::read_before_arguments(ctx, call, lowered));
    if let (Some(mut named), Ok(lowered)) = (named, &result) {
        // A namespace pair is noted as one: which of its arms the call takes
        // is not decided yet (`namespace_pairs`).
        let lowered = match lowered {
            Expr::Conditional {
                condition,
                else_expr,
                ..
            } if matches!(**condition, Expr::NamespacePatched(_)) => {
                named.paired = true;
                &**else_expr
            }
            lowered => lowered,
        };
        if !patched_builtin_call::reads_member(lowered, &named, call.args.len()) {
            crate::patched_builtins::note_direct_call(&ctx.source_file_path, named);
        }
    }
    ctx.suppress_stdlib_dispatch_guard_once = prev_suppress;
    // Restore: drop any native-instance tags this call's pre-scans
    // added (and anything nested calls left above the mark — those
    // are likewise out of scope once we unwind past their owning
    // call). `truncate` is a no-op when nothing was added.
    if ctx.native_instances.len() > ni_mark {
        ctx.truncate_native_instances(ni_mark);
    }
    result
}

fn lower_call_inner(
    ctx: &mut LoweringContext,
    call: &ast::CallExpr,
    ns_guard: &mut Option<patched_builtin_call::NamespaceGuard>,
) -> Result<Expr> {
    // Safety net for the receiver-lowering memo (see
    // `LoweringContext::prelowered_member_receiver`): the memo is set by
    // `try_static_method_and_instance` only to be consumed by the immediately
    // following fall-through tail's `lower_member_inner`. It is single-shot and
    // span-keyed, but in case a code path sets it without the tail consuming it,
    // drop any stale entry here so it can never leak across calls. This runs
    // before the callee tail (which lowers a Member, not a Call), so it never
    // clobbers an in-flight memo for the call currently being lowered.
    ctx.prelowered_member_receiver = None;
    if let Some(expr) = try_text_mark(ctx, call)? {
        return Ok(expr);
    }
    #[cfg(feature = "native-frontend-host")]
    if let Some(expr) = super::native_host::lower_call(ctx, call)? {
        return Ok(expr);
    }
    // `(0, ns.m)(args)` on a node-core module namespace lowers as `ns.m(args)`.
    if let Some(expr) = sequence_callee::try_sequence_member_callee(ctx, call)? {
        return Ok(expr);
    }
    // Check if any argument has spread
    let has_spread = call.args.iter().any(|arg| arg.spread.is_some());

    // Pre-scans: register native-instance tags for handler params
    // (fastify/http/ws/streams) BEFORE the arrow bodies are lowered,
    // and run the perry/ui reactive Text/animate desugars. If a
    // reactive desugar fires, return it directly.
    if let Some(desugared) = run_call_prescans(ctx, call)? {
        return Ok(desugared);
    }
    // STATICWRITE1: a constructor static or global binding the program
    // writes is called through its value, before any arm binds it by name.
    if let Some(expr) = patched_builtin_call::try_written_static_call(ctx, call)? {
        return Ok(expr);
    }

    // Compile-time intrinsics + legacy CJS/UMD bare-callee shapes
    // (require/embedWasm/IIFE.call/Function('return this')/RegExp).
    if let Some(expr) = try_import_meta_require(ctx, call)? {
        return Ok(expr);
    }
    if let Some(expr) = try_require_literal(ctx, call)? {
        return Ok(expr);
    }
    // #5389 Tier 2: a computed `require(expr)` in a compiled external module
    // lowers to a synchronous dynamic-require node (resolved + dispatched like
    // dynamic `import()`, but returning the namespace value directly).
    if let Some(expr) = try_dynamic_require(ctx, call)? {
        return Ok(expr);
    }
    if let Some(expr) = try_embed_wasm(ctx, call)? {
        return Ok(expr);
    }
    // #1681: `precompile(EXPR)` build-time codegen — capture stage emits the
    // build-time-evaluated source; main compile substitutes the compiled fn.
    if let Some(expr) = try_precompile(ctx, call)? {
        return Ok(expr);
    }
    if let Some(expr) = try_pod_layout_constants(ctx, call, has_spread)? {
        return Ok(expr);
    }
    if let Some(expr) = try_native_arena_public_api(ctx, call, has_spread)? {
        return Ok(expr);
    }
    if let Some(expr) = try_native_memory_public_api(ctx, call, has_spread)? {
        return Ok(expr);
    }
    if let Some(expr) = try_native_arena_intrinsics(ctx, call, has_spread)? {
        return Ok(expr);
    }
    validate_native_scalar_conversion_call(ctx, call, has_spread)?;
    if let Some(expr) = borrowed_call_folds(ctx, call, has_spread)? {
        return Ok(expr);
    }
    if let Some(expr) = try_function_return_this(ctx, call, has_spread) {
        return Ok(expr);
    }
    // Strict-mode early errors in a literal eval body must throw the
    // SyntaxError at the eval() call — checked BEFORE the const-fold so a
    // foldable body carrying a violation doesn't compile through.
    if let Some(expr) = try_strict_eval_arguments_assignment(ctx, call) {
        return Ok(expr);
    }
    // #1679 (Phase 1): const-fold a literal `Function(...)` body into a
    // native function, and fold the `(0, eval)('this')` globalThis idiom.
    // Runs after the `Function('return this')()` fold; before the Phase 0
    // refusal so const-foldable sites compile instead of being classified.
    if let Some(expr) = super::const_fold_fn::try_eval_function_member_call_fold(ctx, call)? {
        crate::eval_refusal::compiled(call.span);
        return Ok(expr);
    }
    if let Some(expr) = super::const_fold_fn::try_eval_function_call_fold(ctx, call)? {
        crate::eval_refusal::compiled(call.span);
        return Ok(expr);
    }
    // What is left of `Function(...)` / `eval(...)` goes to the interpreter.
    if let Some(expr) = check_eval_function_call(ctx, call)? {
        return Ok(expr);
    }
    if let Some(expr) = try_bare_regexp_call(ctx, call, has_spread)? {
        return Ok(expr);
    }
    // #2874: `Iterator.from(x)` — wrap an iterable in a lazy iterator-helper.
    if let Some(expr) = try_iterator_from(ctx, call, has_spread)? {
        return Ok(expr);
    }

    let args = call
        .args
        .iter()
        .map(|arg| lower_expr(ctx, &arg.expr))
        .collect::<Result<Vec<_>>>()?;

    // #10848: a built-in member the program replaces anywhere must not bind
    // to its intrinsic — call whatever the property holds at runtime. One
    // dynamic code may replace binds it under a `Pristine(namespace)` guard.
    let args = match patched_builtin_call::try_patched_builtin_call(ctx, call, args)? {
        patched_builtin_call::NamespaceCall::Dynamic(expr) => return Ok(expr),
        patched_builtin_call::NamespaceCall::Plain(args) => args,
        patched_builtin_call::NamespaceCall::Guarded(args, guard) => {
            *ns_guard = Some(guard);
            args
        }
    };
    // #11394: likewise a method the program writes onto a builtin PROTOTYPE —
    // no receiver-specific arm may fold the call to its intrinsic.
    let mut args = match patched_proto_call::try_patched_proto_call(ctx, call, args)? {
        Ok(expr) => return Ok(expr),
        Err(args) => args,
    };

    if !has_spread
        && let ast::Callee::Expr(callee_expr) = &call.callee
        && let ast::Expr::Ident(ident) = unwrap_call_callee_ts_wrappers(callee_expr.as_ref())
        && let Some((module_name, Some(method_name))) = ctx.lookup_native_module(ident.sym.as_ref())
        && module_name.strip_prefix("node:").unwrap_or(module_name) == "sqlite"
        && matches!(method_name, "Database" | "DatabaseSync")
    {
        return Ok(Expr::NativeMethodCall {
            byte_offset: crate::lower::call_token(call),
            module: "sqlite".to_string(),
            class_name: None,
            object: None,
            method: "DatabaseSync".to_string(),
            args,
        });
    }

    // #1723: `<stdlib-ns>[dynamicKey].method(args)` — a method call whose
    // receiver is a dynamic stdlib SUB-namespace selection (`path.win32` /
    // `path.posix`) and whose method is a source-visible static name. The
    // method-call dispatch below lowers the receiver `ns[dynamicKey]` directly
    // — it never routes the `.method` part through `lower_member` — so the #503
    // guard would fire on the receiver. Mark the *next* `ns[dynamicKey]`
    // lowering auditable (same carve-out as the member-access form: the method
    // name is in plaintext, not the `ns[runtimeVar]()` obfuscation). The flag
    // is set AFTER the arguments above are lowered, so a dynamic stdlib key in
    // an ARGUMENT (`ns[dyn].m(fs[evil])`) is still refused; it is consumed by
    // the first guarded access (the receiver) and restored by `lower_call`.
    if let ast::Callee::Expr(callee_expr) = &call.callee {
        let mut callee = callee_expr.as_ref();
        while let ast::Expr::Paren(p) = callee {
            callee = p.expr.as_ref();
        }
        if let ast::Expr::Member(callee_member) = callee
            && super::expr_member::stdlib_ns_subnamespace_static_access(ctx, callee_member)
        {
            ctx.suppress_stdlib_dispatch_guard_once = true;
        }
    }

    // Post-args dispatch hooks: proxy apply/revoke, `Object.<static>`
    // aliased calls, and `Object.prototype.<method>.call(...)` rewrites.
    args = match try_proxy_call(ctx, call, args, has_spread) {
        Ok(expr) => return Ok(expr),
        Err(args) => args,
    };
    args = match try_object_static_alias_call(ctx, call, args, has_spread) {
        Ok(expr) => return Ok(expr),
        Err(args) => args,
    };
    args = match try_array_static_alias_call(ctx, call, args, has_spread) {
        Ok(expr) => return Ok(expr),
        Err(args) => args,
    };

    // If spread is present, create CallSpread instead of Call
    let spread_args: Option<Vec<CallArg>> = if has_spread {
        Some(
            call.args
                .iter()
                .zip(args.iter())
                .map(|(ast_arg, lowered)| {
                    if ast_arg.spread.is_some() {
                        CallArg::Spread(lowered.clone())
                    } else {
                        CallArg::Expr(lowered.clone())
                    }
                })
                .collect(),
        )
    } else {
        None
    };

    match &call.callee {
        ast::Callee::Super(_) => {
            // super() call in constructor. With spread args
            // (`super(...arguments)` — tsc's pass-through-ctor emit) the
            // parent ctor is invoked at runtime via the
            // CLASS_CONSTRUCTORS registry with the materialized args
            // array; the flat lowering would pass the spread operand as
            // ONE positional arg (zod's ZodNumber stored the whole
            // `arguments` object into `this._def`).
            let construct = match spread_args {
                Some(spread_args) => Expr::SuperCallSpread(spread_args),
                None => Expr::SuperCall(args, call.span.lo.0),
            };
            // Its value is the `this` it has bound (`drop_super_value` where
            // nothing uses it).
            Ok(Expr::Sequence(vec![construct, Expr::This]))
        }
        ast::Callee::Expr(expr) => {
            if let Some(chain) = parenthesized_chain_member(expr) {
                let args = spread_args
                    .clone()
                    .unwrap_or_else(|| args.iter().cloned().map(CallArg::Expr).collect());
                if let Some(call) = lower_chain_reference_call(ctx, chain, args)? {
                    return Ok(call);
                }
            }
            // Check for super.method() call
            if let ast::Expr::SuperProp(super_prop) = unwrap_call_callee_ts_wrappers(expr)
                && let Some(home) = super_call_home(ctx, &super_prop.prop)
            {
                let args =
                    spread_args.unwrap_or_else(|| args.into_iter().map(CallArg::Expr).collect());
                let at = crate::lower::call_token(call);
                return lower_super_member_call(ctx, super_prop, home, args, at);
            }

            if let ast::Expr::Member(member) = native_module::unwrap_ts_wrappers(expr)
                && let Some(callee) = written_node_member_callee(ctx, member)?
            {
                return Ok(patched_builtin_call::plain_call(
                    call,
                    Box::new(callee),
                    args,
                ));
            }

            // #7720: a spread argument (`path.join(...parts)`) makes every
            // native fast path below WRONG, not merely unoptimized: each one
            // consumes `args` positionally, so the spread operand is folded in
            // as a single argument holding the whole array. `path.join` then
            // threw `ERR_INVALID_ARG_TYPE` on it, `util.format` inspected it
            // instead of formatting, `fs.existsSync` tested an array for
            // existence. Decline the whole chain for a node-core module call
            // and let the fall-through tail build an `Expr::CallSpread` over
            // the namespace member — the variadic runtime dispatch the
            // value-read form (`const j = path.join; j(...parts)`) already
            // uses. See `native_module::is_node_builtin_module_call` for why
            // this is scoped to node-core (and not ext/npm native modules).
            let node_builtin_spread_call =
                has_spread && native_module::is_node_builtin_module_call(ctx, expr);
            if !node_builtin_spread_call {
                if native_module::named_import_call_needs_esm_binding(ctx, expr) {
                    let ast::Expr::Ident(ident) = native_module::unwrap_ts_wrappers(expr) else {
                        unreachable!("named-import ESM binding guard requires an identifier")
                    };
                    return Ok(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(super::lower_expr::native_module_binding_value(
                            ctx,
                            ident.sym.as_ref(),
                            ident.span.lo.0,
                        )),
                        args,
                        type_args: Vec::new(),
                        byte_offset: crate::lower::call_token(call),
                        callee_text: None,
                    });
                }
                // Nested 3-level Member dispatch: process.hrtime.bigint(),
                // crypto.subtle.<method>(), util.types.<method>(), and
                // path.posix/win32.<method>().
                args = match try_process_hrtime_bigint(ctx, expr, args) {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };
                args = match try_process_memory_usage_rss(ctx, expr, args) {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };
                args = match try_web_crypto_subtle(ctx, expr, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };
                args = match try_util_types_namespace(ctx, expr, args, call.span.lo.0)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };
                args = match try_dns_promises_namespace(ctx, expr, args, call.span.lo.0)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };
                args = match try_punycode_ucs2_namespace(ctx, expr, args, call.span.lo.0)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };
                args = match try_path_subnamespace(ctx, expr, args, call.span.lo.0) {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // TextEncoder/TextDecoder direct methods need to win before
                // native-instance dispatch, because node:util named constructors
                // can leave native tags on the local binding.
                args = match try_textencoder_decoder(ctx, call, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // module.Class.staticMethod() and process.std{in,out} dispatch.
                args = match try_module_class_static(ctx, call, expr, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // Native module method calls (process/tty/os/Buffer/Uint8Array/Object/Symbol/Array/net).
                args = match try_native_module_methods(ctx, call, expr, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // Static class method + native-instance method dispatch.
                args = match try_static_method_and_instance(ctx, call, expr, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // fs/path/JSON/Math/Number/String/crypto/os/Buffer/cp/net/AbortSignal/Date/URL static methods.
                args = match try_module_static_methods(ctx, call, expr, args, has_spread)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // URL/URLSearchParams/Date instance methods + WeakRef/FinalizationRegistry.
                args = match try_url_date_weakref_instance(ctx, call, expr, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // Array method calls on local-variable receivers.
                args = match try_local_array_methods(ctx, call, expr, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // Array methods on imported variables (ExternFuncRef receivers).
                args = match try_imported_array_methods(ctx, call, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // Array methods on inline array literals.
                args = match try_inline_array_methods(ctx, call, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // Array-only methods on arbitrary expressions.
                args = match try_array_only_methods(ctx, call, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // Regex .test()/.exec() + String .match(regex).
                args = match try_regex_string_methods(ctx, call, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };

                // Global builtins (parseInt/parseFloat/Number/String/isNaN/isFinite/...).
                args = match try_global_builtins(ctx, call, expr, args)? {
                    Ok(e) => return Ok(e),
                    Err(a) => a,
                };
            }

            // ---------------------------------------------------------------
            // Fall-through tail: lower the callee, fill in default arguments
            // for known callees, fold namespace-function calls into
            // StaticMethodCall, and emit Call / CallSpread.
            // ---------------------------------------------------------------
            // #3896: mark the callee position so the expr_member read-gate
            // keeps rejecting `ns.foo()` (absent member call) while relaxing a
            // bare value read `ns.foo` to undefined for Node-core namespaces.
            //
            // The flag names the IMMEDIATE callee member, so it is set only when
            // the callee is a member expression (through parens and TS-only
            // wrappers, which lower straight to their operand). Any other callee
            // is a value expression whose sub-expressions are values, never this
            // call's callee member (ECMA-262 13.3.6.1: the callee is evaluated as
            // an ordinary expression; only a property reference supplies a
            // `this`): `pick(Number.isInteger)(x)`, `new F(a)(x)`, `tag`..`(x)`,
            // `(await p)(x)`, `f?.(a)(x)`, `(c ? a : b)(x)`, `(a, b)(x)`. Left set
            // there, the first member lowered inside — e.g. the argument
            // `Number.isInteger` — took it for the direct callee, and the
            // member-tail reroute-undo (#4596/#4627) collapsed it to the
            // value-less `PropertyGet { GlobalGet(0), "isInteger" }`, i.e. the
            // program read `globalThis.isInteger` instead of the function.
            // `lower_member_inner` clears the flag on entry, so it never reaches
            // the member's object or a computed key.
            let prev_callee = ctx.lowering_call_callee;
            ctx.lowering_call_callee = callee_is_member_position(expr);
            let callee_expr = lower_expr(ctx, expr);
            ctx.lowering_call_callee = prev_callee;
            let callee_expr = callee_expr?;

            // Fill in default arguments if callee is a known function
            let mut args = args;
            if let Expr::FuncRef(func_id) = &callee_expr
                && let Some(FuncDefaults {
                    defaults,
                    rest_idx,
                    has_synthetic_arguments,
                    ..
                }) = ctx.lookup_func_defaults(*func_id)
            {
                // Refs #653 followup to v0.5.789's #645 fix: stop the
                // default-fill loop BEFORE the rest param's slot. Pushing
                // `Expr::Undefined` for a rest param turns
                // `function f(name, ...args)` called as `f('a')` into
                // `f('a', undefined)`, which the runtime then spreads into
                // `args[0] = undefined`. Real semantics: trailing positional
                // args get bundled into the rest array at runtime; missing
                // ones produce an empty array, NOT a single-undefined array.
                //
                // Issue #1069: synthetic-`arguments` rest param. For
                // `function f(a, b) { arguments }`, the HIR appends a
                // hidden `arguments`-named rest param so the body can
                // reference it. The codegen call-site synth-args path
                // (`crates/perry-codegen/src/lower_call.rs:974`) uses
                // `args.len()` to size the runtime `arguments` array
                // AND pads missing fixed-param slots with `undefined`
                // itself, so the body's `if (param === undefined) {
                // param = default; }` prefix applies user defaults
                // there. If we let the loop below push Undefined into
                // the fixed-param slots, `args.len()` inflates to the
                // declared fixed-param count and `arguments.length`
                // reads as the declared count regardless of the
                // caller's actual arg count — `f()` reports
                // `arguments.length === 2` instead of `0`. Skip the
                // fill loop entirely for synth-args callees.
                if *has_synthetic_arguments {
                    // Skip the default-fill loop. Codegen handles the
                    // fixed-param padding and the body's default-fill
                    // statements substitute user defaults.
                } else {
                    let num_provided = args.len();
                    let fill_end = match *rest_idx {
                        Some(i) => i,
                        None => defaults.len(),
                    };
                    // Fill missing fixed-parameter slots with `undefined`.
                    // The callee body already starts with default-param
                    // checks, so default expressions must execute there,
                    // in parameter order and inside the function's abrupt
                    // completion boundary. This matters for async
                    // functions: `async function f(x = throws()) {}` must
                    // return a rejected Promise, not throw while building
                    // the call arguments.
                    //
                    // Refs #645 deeper followup / #488 drizzle-sqlite: push
                    // something for EVERY slot from num_provided..defaults.len(),
                    // even when defaults[i] is None — otherwise a later Some
                    // default lands at the wrong positional slot. Drizzle's
                    // tableBase(name, columns, extraConfig, schema?,
                    // baseName=name) is the load-bearing repro: 3-arg
                    // call, slot 3 (schema) has None default and slot 4
                    // (baseName) has Some(name). If slot 3 is skipped,
                    // baseName receives the wrong positional value.
                    for _ in num_provided..fill_end {
                        args.push(Expr::Undefined);
                    }
                } // end of !has_synthetic_arguments branch
            }

            let callee = Box::new(callee_expr);
            // Extract explicit type arguments if present (e.g., identity<number>(x))
            let type_args = call
                .type_args
                .as_ref()
                .map(|ta| {
                    ta.params
                        .iter()
                        .map(|t| extract_ts_type_with_ctx(t, Some(ctx)))
                        .collect()
                })
                .unwrap_or_default();

            // Use CallSpread if any argument has spread
            if let Some(spread_args) = spread_args {
                let callee = Box::new(restore_builtin_static_receiver(ctx, expr, *callee));
                Ok(Expr::CallSpread {
                    byte_offset: 0,
                    byte_end: 0,
                    callee,
                    args: spread_args,
                    type_args,
                    callee_text: None,
                })
            } else {
                let callee = match expr.as_ref() {
                    ast::Expr::Member(member) if !names_a_global_not_a_static(member, &callee) => {
                        callee
                    }
                    wrapped => Box::new(restore_builtin_static_receiver(ctx, wrapped, *callee)),
                };
                Ok(Expr::Call {
                    byte_end: 0,
                    callee,
                    args,
                    type_args,
                    // #5247: capture the call's source byte offset (same source as
                    // DynamicImport's `byte_offset` below). Codegen resolves it to a
                    // `file:line` for the runtime "X is not a function" TypeError.
                    byte_offset: crate::lower::call_token(call),
                    callee_text: None,
                })
            }
        }
        ast::Callee::Import(import) => {
            // Issue #100: dynamic import() — lower to Expr::DynamicImport with
            // an empty `paths` list. `collect_modules` runs the path-const
            // folder and populates `paths`. If the argument can't be folded
            // to a finite set, that pass raises a compile error before codegen
            // sees the empty node.
            let mut args = args.into_iter();
            let arg = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("dynamic import() requires a path argument"))?;
            Ok(Expr::DynamicImport {
                paths: Vec::new(),
                arg: Box::new(arg),
                options: args.next().map(Box::new),
                byte_offset: call.span.lo.0,
                deferred_error: None,
                synchronous: false,
                deferred: import.phase == ast::ImportPhase::Defer,
            })
        }
    }
}

// Guarded borrowing retains the actual source function and the complete call.
#[path = "borrowed_call.rs"]
mod borrowed_call;
use borrowed_call::borrowed_call_folds;

/// `Ns.m(x)` whose `m` is no static function of `Ns` but is the name of a
/// global (`Math.parseInt(x)`, `JSON.isNaN(x)`): the collapsed callee
/// `PropertyGet { GlobalGet(0), m }` would read that global, so the call needs
/// its receiver back (`[[Get]](Ns, "m")`, ECMA-262 13.3.6.1).
fn names_a_global_not_a_static(member: &ast::MemberExpr, callee: &Expr) -> bool {
    let (ast::Expr::Ident(ns), Expr::PropertyGet { property, .. }) = (member.obj.as_ref(), callee)
    else {
        return false;
    };
    crate::analysis::is_builtin_global_value_name(property)
        && !crate::analysis::is_builtin_static_function_member(ns.sym.as_ref(), property)
}

/// The callee is a member expression, possibly under parens and TS-only
/// wrappers (`(o.f)(x)`, `(o.f as any)(x)`, `o.f!(x)`, `o.f<T>(x)`), which
/// lower straight to their operand: the only callee shape whose immediate
/// sub-lowering is the callee member `lowering_call_callee` names. Shares
/// `unwrap_call_callee_ts_wrappers` with `restore_builtin_static_receiver`: the
/// member-tail collapse and the receiver restore must see the same wrappers.
fn callee_is_member_position(e: &ast::Expr) -> bool {
    matches!(unwrap_call_callee_ts_wrappers(e), ast::Expr::Member(_))
}
