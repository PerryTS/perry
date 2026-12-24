//! The `ast::Expr::Unary` arm of `lower_expr_impl`, extracted to a helper.
//! Pure code move — no behavior change.

use super::*;
use crate::types::Type;
use anyhow::{anyhow, Result};
use swc_ecma_ast as ast;

pub(crate) fn lower_unary_expr(ctx: &mut LoweringContext, unary: &ast::UnaryExpr) -> Result<Expr> {
    // AST-level typeof fold for `typeof Object.<known>` /
    // `typeof Array.<known>`. Lowering the operand would yield a
    // generic property-get on the global Object/Array (which
    // currently returns 0/undefined and makes `=== "function"`
    // checks fail). The static methods are real functions in
    // Node, so fold to the literal "function" string here.
    if matches!(unary.op, ast::UnaryOp::TypeOf) {
        // `typeof(x)` parenthesizes the operand, so the AST-level folds
        // below — which match a bare `Ident` / `Member` — would miss it
        // and fall through to a normal operand lowering. For an
        // unresolved identifier that means `typeof(zzz)` emitted a
        // ReferenceError-throwing get instead of folding to "undefined"
        // (the spec's GetValue-skips-on-typeof rule). Peel transparent
        // `Paren` wrappers so the operand-shape folds see through them.
        let typeof_arg = {
            let mut e = unary.arg.as_ref();
            while let ast::Expr::Paren(p) = e {
                e = p.expr.as_ref();
            }
            e
        };
        // A deferred non-export of a core module is a value use under `typeof`
        // too, so it skips every ident fold and the ident arm raises U006.
        #[cfg(feature = "native-frontend-host")]
        if let Some(expr) =
            super::super::native_host::lower_typeof(ctx, typeof_arg, unary.span.lo.0)?
        {
            return Ok(expr);
        }
        let typeof_ident = match typeof_arg {
            ast::Expr::Ident(id)
                if !ctx
                    .deferred_unknown_native_imports
                    .contains_key(id.sym.as_ref()) =>
            {
                Some(id)
            }
            _ => None,
        };
        if let Some(id) = typeof_ident {
            let n = id.sym.as_ref();
            // #5373: in compiled external / compilePackages modules a
            // bare `require` is bound to a createRequire-backed closure
            // (see the ident-read arm), so `typeof require` is
            // "function" — matching Node CJS and enabling the common
            // `typeof require === 'function'` capability guard. Without
            // this, the generic non-throwing fold below reports
            // "undefined". Gated to external modules to mirror the
            // ident binding exactly.
            if n == "require" && ctx.is_external_module && ctx.lookup_local(n).is_none() {
                return Ok(Expr::String("function".to_string()));
            }
            if ctx.lookup_local(n).is_none()
                && ctx.lookup_func(n).is_none()
                && ctx.lookup_native_module(n).is_none()
                && ctx.lookup_imported_func(n).is_none()
                && ctx.lookup_class(n).is_none()
                && !ctx.forward_class_names.contains(n)
                // A named class expression can use a synthetic registry key
                // while its source-level inner binding keeps the written
                // name. Let ordinary identifier lowering resolve that binding
                // to the current class instead of treating it as an optional
                // global. For example, `var B = class l { static f() {
                // return typeof l } }` registers the class under a generated
                // `l__class_expr_*` key, but `l` is still lexically bound in
                // the class body.
                && ctx.resolve_class_inner_binding(n).is_none()
                && !is_builtin_function(n)
                && !is_known_global_identifier_name(n)
                && !matches!(n, "undefined" | "null" | "NaN" | "Infinity")
            {
                // Not foldable to a compile-time "undefined": sloppy
                // implicit globals are runtime globalThis properties
                // (#3575), so `g = 5; typeof g` must observe the live
                // binding. Non-throwing lookup per the spec's
                // GetValue-skips-on-typeof rule. A `with` object or a
                // function's dynamic eval scope (`lower::dynamic_eval`) may
                // bind the name first, so it is consulted before the global.
                let global = Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::ExternFuncRef {
                        name: "js_global_get_optional".to_string(),
                        param_types: vec![Type::Any],
                        return_type: Type::Any,
                    }),
                    args: vec![Expr::String(n.to_string())],
                    type_args: Vec::new(),
                    byte_offset: unary.span.lo.0,
                    callee_text: None,
                };
                let with_envs = ctx.active_with_envs_for_ident(n);
                // The read of either folds to the module's path (`arm_ident`),
                // in an ES module too; only CommonJS has the two bindings.
                let bound = ctx.commonjs_locals && matches!(n, "__dirname" | "__filename");
                if bound && with_envs.is_empty() {
                    return Ok(Expr::String("string".to_string()));
                }
                // Behind a `with` object only the type of the binding counts.
                let outer = if bound {
                    Expr::String(String::new())
                } else {
                    global
                };
                return Ok(Expr::TypeOf(Box::new(super::helpers::wrap_with_gets(
                    n, outer, with_envs,
                ))));
            }
        }
        // #1395: `typeof process.memoryUsage.rss` is a nested member
        // (`(process.memoryUsage).rss`) so it bypasses the
        // ident-receiver fold below. Node exposes `rss` as a fast-path
        // function hung off `process.memoryUsage`; fold to "function".
        if let ast::Expr::Member(outer) = typeof_arg {
            if let ast::MemberProp::Ident(outer_prop) = &outer.prop {
                if outer_prop.sym.as_ref() == "rss" {
                    if let ast::Expr::Member(inner) = outer.obj.as_ref() {
                        if let (ast::Expr::Ident(root), ast::MemberProp::Ident(mid)) =
                            (inner.obj.as_ref(), &inner.prop)
                        {
                            if root.sym.as_ref() == "process"
                                && mid.sym.as_ref() == "memoryUsage"
                                && ctx.lookup_local("process").is_none()
                            {
                                return Ok(Expr::String("function".to_string()));
                            }
                        }
                    }
                }
            }
        }
        if let ast::Expr::Member(member) = typeof_arg {
            if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
                if let ast::MemberProp::Ident(prop_ident) = &member.prop {
                    let obj_name = obj_ident.sym.as_ref();
                    let prop_name = prop_ident.sym.as_ref();
                    let is_process_object = ctx.lookup_local(obj_name).is_none()
                        && (obj_name == "process"
                            || matches!(
                                ctx.lookup_builtin_module_alias(obj_name),
                                Some("process" | "node:process")
                            )
                            || matches!(
                                ctx.lookup_native_module(obj_name),
                                Some((
                                    "process"
                                        | "node:process"
                                        | "process.namespace"
                                        | "node:process.namespace"
                                        | "process.default"
                                        | "node:process.default",
                                    None
                                ))
                            ));
                    // `loadEnvFile` has no value export yet: the call form
                    // lowers directly and a value read gives `undefined`.
                    if is_process_object && prop_name == "loadEnvFile" {
                        return Ok(Expr::String("function".to_string()));
                    }
                    // `readline.Interface` is a native handle whose
                    // value-read members lower as zero-arg native
                    // calls. For shape probes, fold `typeof` at the
                    // AST layer so we report Node's public surface
                    // without invoking those methods.
                    if matches!(
                        ctx.lookup_native_instance(obj_name),
                        Some(("readline", "Interface"))
                    ) {
                        if matches!(
                            prop_name,
                            "close"
                                | "pause"
                                | "resume"
                                | "prompt"
                                | "setPrompt"
                                | "getPrompt"
                                | "question"
                                | "write"
                                | "getCursorPos"
                                | "on"
                        ) {
                            return Ok(Expr::String("function".to_string()));
                        }
                        if prop_name == "line" {
                            return Ok(Expr::String("string".to_string()));
                        }
                        if prop_name == "terminal" {
                            return Ok(Expr::String("boolean".to_string()));
                        }
                    }
                    // A dotted read of a native instance's method takes a
                    // direct-call path (`req.json` calls the body method,
                    // `obs.observe` is a zero-argument native call), while the
                    // computed form `req["json"]` reads the live property: an
                    // own override, else the prototype's method. `typeof` is
                    // the type of that value.
                    let native_instance = ctx.lookup_native_instance(obj_name);
                    if matches!(
                        native_instance,
                        Some(("Request", "Request")) | Some(("fetch", "Response"))
                    ) && matches!(
                        prop_name,
                        "json" | "text" | "arrayBuffer" | "blob" | "bytes" | "formData" | "clone"
                    ) || native_instance == Some(("fetch", "Response"))
                        && prop_name == "textStream"
                        || matches!(
                            native_instance,
                            Some(("async_hooks", "AsyncHook" | "AsyncResource"))
                        )
                        || matches!(native_instance, Some(("perf_hooks", _)))
                            && matches!(prop_name, "observe" | "disconnect" | "takeRecords")
                    {
                        return Ok(Expr::TypeOf(Box::new(Expr::IndexGet {
                            object: Box::new(lower_expr(ctx, member.obj.as_ref())?),
                            index: Box::new(Expr::String(prop_name.to_string())),
                            byte_offset: 0,
                            byte_end: 0,
                            element_offset: 0,
                        })));
                    }
                }
            }
        }
    }
    // Static `delete` folding only applies when no `with` environment
    // is active: inside `with(o) { delete x }`, `x` may resolve to a
    // configurable property of `o` and must be deleted at runtime
    // (Test262 11.4.1-4.a-6), so we leave those to the dynamic path.
    if unary.op == ast::UnaryOp::Delete && ctx.with_env_stack.is_empty() {
        // Peel parens: `delete (x)` deletes the inner reference.
        let mut bare = unary.arg.as_ref();
        while let ast::Expr::Paren(p) = bare {
            bare = p.expr.as_ref();
        }
        if let ast::Expr::Member(member) = bare {
            if let (ast::Expr::Ident(obj), ast::MemberProp::Ident(prop)) =
                (member.obj.as_ref(), &member.prop)
            {
                let obj_name = obj.sym.as_ref();
                let prop_name = prop.sym.as_ref();
                let is_global =
                    ctx.lookup_local(obj_name).is_none() && ctx.lookup_func(obj_name).is_none();
                // Global helper `.length` reads normally fold to a numeric
                // constant. Under `delete`, preserve the reference so the
                // configurable synthesized closure slot is actually removed.
                if is_global
                    && prop_name == "length"
                    && matches!(
                        obj_name,
                        "decodeURI"
                            | "decodeURIComponent"
                            | "encodeURI"
                            | "encodeURIComponent"
                            | "eval"
                            | "isFinite"
                            | "isNaN"
                            | "parseFloat"
                            | "parseInt"
                    )
                {
                    let object = lower_expr(ctx, member.obj.as_ref())?;
                    return Ok(Expr::Delete(Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(object),
                        property: "length".to_string(),
                        byte_offset: crate::lower::member_token(member),
                    })));
                }
                if is_global
                    && obj_name == "Number"
                    && matches!(
                        prop_name,
                        "NaN"
                            | "POSITIVE_INFINITY"
                            | "NEGATIVE_INFINITY"
                            | "MAX_VALUE"
                            | "MIN_VALUE"
                            | "EPSILON"
                            | "MAX_SAFE_INTEGER"
                            | "MIN_SAFE_INTEGER"
                    )
                {
                    return Ok(Expr::Bool(false));
                }
                // `Math`'s numeric constants are non-configurable, so
                // `delete Math.PI` is `false` (Math's *methods* stay
                // configurable, hence `delete Math.abs` is `true` and
                // is left to the generic path). Test262 S8.12.7_A1.
                if is_global
                    && obj_name == "Math"
                    && matches!(
                        prop_name,
                        "E" | "LN10" | "LN2" | "LOG10E" | "LOG2E" | "PI" | "SQRT1_2" | "SQRT2"
                    )
                {
                    return Ok(Expr::Bool(false));
                }
            }
        }
        // `delete <BindingIdentifier>` — deleting a reference to a
        // resolvable binding (var / let / const / function / param /
        // class / import) is non-configurable, so it evaluates to
        // `false` without removing anything (spec 13.5.1.2). The bare
        // globals `undefined` / `NaN` / `Infinity` are likewise
        // non-configurable global properties → `false`. Any other
        // unresolvable bare identifier (an implicit global from
        // `x = 1`, or a configurable global builtin) is `true` in
        // sloppy mode — lowering it as a literal avoids the spurious
        // ReferenceError the operand-evaluation path would throw.
        if let ast::Expr::Ident(id) = bare {
            let name = id.sym.as_ref();
            // Bare globals that are non-configurable → false.
            if name == "arguments" || matches!(name, "undefined" | "NaN" | "Infinity") {
                return Ok(Expr::Bool(false));
            }
            if let Some(lid) = ctx.lookup_local(name) {
                // `x = 1` with no declaration creates a *configurable*
                // global property (`delete x` → true); a real
                // var/let/const/param binding is non-configurable
                // (→ false). Distinguish via the implicit-global set.
                if ctx.sloppy_implicit_global_ids.contains(&lid) {
                    return Ok(Expr::Bool(true));
                }
                // Any resolvable binding NOT in the implicit-global set is a
                // real `var`/`let`/`const`/param declaration — non-configurable,
                // so `delete <ident>` is `false` (spec 13.5.1.2), at module top
                // level too. A module-level bare `x = 1` implicit global is
                // distinguishable: `define_sloppy_implicit_global` records it in
                // `sloppy_implicit_global_ids` even at scope depth 0, so it took
                // the `true` arm above (Test262 S11.4.1_A3.2_T1). Reaching here
                // therefore means a genuine `var x = 1` / `let` / `const`
                // binding, which must be `false` (Test262 S11.4.1_A3.1) rather
                // than deferred to a runtime delete that removes it and returns
                // `true`.
                return Ok(Expr::Bool(false));
            } else if ctx.lookup_func(name).is_some()
                || ctx.lookup_class(name).is_some()
                || ctx.lookup_imported_func(name).is_some()
            {
                return Ok(Expr::Bool(false));
            } else {
                // Truly unresolvable bare identifier (no binding, no
                // known global) → `true` in sloppy mode; lowering it as
                // a literal avoids a spurious ReferenceError from the
                // operand-evaluation path.
                return Ok(Expr::Bool(true));
            }
        }
    }
    let uses_fetch = ctx.uses_fetch;
    let operand = Box::new(lower_expr(ctx, &unary.arg)?);
    match unary.op {
        ast::UnaryOp::Minus => {
            // Fold -Number into Number(-val) to simplify codegen
            // (e.g., array literals with negative numbers avoid Unary wrapper)
            if let Expr::Number(val) = *operand {
                Ok(Expr::Number(-val))
            } else if let Expr::Integer(val) = *operand {
                // Special case: -0 must be preserved as -0.0 (negative zero)
                // because integers collapse +0 and -0 into the same bit pattern.
                // JS distinguishes these in `console.log`, `Object.is`, and
                // `1/x` — so fold to Number(-0.0) instead of Integer(0).
                if val == 0 {
                    Ok(Expr::Number(-0.0))
                } else {
                    Ok(Expr::Integer(-val))
                }
            } else {
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    operand,
                })
            }
        }
        ast::UnaryOp::Plus => Ok(Expr::Unary {
            op: UnaryOp::Pos,
            operand,
        }),
        ast::UnaryOp::Bang => Ok(Expr::Unary {
            op: UnaryOp::Not,
            operand,
        }),
        ast::UnaryOp::Tilde => Ok(Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        }),
        ast::UnaryOp::TypeOf => {
            // Fast path: known Symbol-producing expressions resolve to "symbol"
            // at compile time (avoids needing runtime js_value_typeof to
            // recognize the SymbolHeader magic).
            if matches!(
                &*operand,
                Expr::SymbolNew(_) | Expr::SymbolFor(_) | Expr::WellKnownSymbol(_)
            ) {
                return Ok(Expr::String("symbol".to_string()));
            }
            if is_fixed_builtin_function(ctx, &unary.arg, &operand) {
                // The constant reads no global: `typeof fetch` alone links no
                // HTTP client.
                ctx.uses_fetch = uses_fetch;
                return Ok(Expr::String("function".to_string()));
            }
            Ok(Expr::TypeOf(operand))
        }
        ast::UnaryOp::Delete => {
            // `delete super.prop` / `delete super[expr]` is always a
            // ReferenceError (the operand is a SuperProperty reference,
            // which `delete` rejects). Peel parens to catch
            // `delete (super.x)`. Args of a computed super key are
            // evaluated first for side effects.
            let mut del_arg = unary.arg.as_ref();
            while let ast::Expr::Paren(p) = del_arg {
                del_arg = p.expr.as_ref();
            }
            if let ast::Expr::SuperProp(super_prop) = del_arg {
                let throw = throw_reference_error_expr("js_throw_reference_error_super_delete");
                if let ast::SuperProp::Computed(computed) = &super_prop.prop {
                    let key = lower_expr(ctx, computed.expr.as_ref())?;
                    return Ok(Expr::Sequence(vec![key, throw]));
                }
                return Ok(throw);
            }
            // Proxy delete: rewrite `delete proxy.key` as ProxyDelete.
            if let Expr::ProxyGet { proxy, key } = &*operand {
                return Ok(Expr::ProxyDelete {
                    proxy: proxy.clone(),
                    key: key.clone(),
                });
            }
            Ok(Expr::Delete(operand))
        }
        ast::UnaryOp::Void => Ok(Expr::Void(operand)),
        // #853: `ast::UnaryOp` is `#[non_exhaustive]` upstream — keep
        // this catch-all as a forward-compat safety net.
        #[allow(unreachable_patterns)]
        _ => Err(anyhow!("Unsupported unary operator: {:?}", unary.op)),
    }
}

/// Does `arg`, lowered to `operand`, read a builtin function that no store of
/// the program can reach (`crate::patched_builtins`, `reach`)? Its `typeof`
/// is a constant, so `typeof fetch` links no HTTP client. `operand` says that
/// the name resolved to the global: a local, an import, a declared name or a
/// `with` object lowers to another node.
fn is_fixed_builtin_function(ctx: &LoweringContext, arg: &ast::Expr, operand: &Expr) -> bool {
    use crate::patched_builtins::{
        array_prototype_function_fixed, global_function_fixed, namespace_function_fixed, peel,
        static_member_name,
    };
    let global = |name: &str| {
        // A native host's realm has its own globals.
        #[cfg(feature = "native-frontend-host")]
        if super::super::native_host::global_reference(ctx, name) {
            return false;
        }
        !ctx.shadows_unqualified_global(name)
            && ctx.lookup_native_module(name).is_none()
            && ctx.resolve_class_inner_binding(name).is_none()
            && !ctx.forward_class_names.contains(name)
            && ctx.active_with_envs_for_ident(name).is_empty()
    };
    match (peel(arg), operand) {
        (ast::Expr::Ident(id), operand) => {
            let name = id.sym.as_ref();
            let reads_global = match operand {
                Expr::ExternFuncRef { name: read, .. } => read == name,
                Expr::PropertyGet {
                    object, property, ..
                } => property == name && matches!(**object, Expr::GlobalGet(0)),
                _ => false,
            };
            reads_global && global(name) && global_function_fixed(name)
        }
        (ast::Expr::Member(m), Expr::PropertyGet { property, .. })
            if static_member_name(&m.prop).as_ref() == Some(property) =>
        {
            match peel(&m.obj) {
                ast::Expr::Ident(ns) => {
                    global(&ns.sym) && namespace_function_fixed(&ns.sym, property)
                }
                ast::Expr::Member(proto) => {
                    matches!(peel(&proto.obj), ast::Expr::Ident(id) if id.sym == "Array")
                        && static_member_name(&proto.prop).as_deref() == Some("prototype")
                        && global("Array")
                        && array_prototype_function_fixed(property)
                }
                _ => false,
            }
        }
        _ => false,
    }
}
