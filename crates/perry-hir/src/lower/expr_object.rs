//! Object literal lowering: `ast::Expr::Object`.
//!
//! Tier 2.3 follow-up (v0.5.338) — extracts the 477-LOC `Object` arm
//! from `lower_expr` into a focused module. This is the largest single
//! arm extraction so far. The lowered shape depends on whether the
//! literal is a "closed shape" (no spreads, all fixed string keys) —
//! such literals lower to `new __AnonShape_N()` so downstream property
//! access hits the codegen direct-GEP fast path. Open-shape literals
//! (spreads, computed keys, getters/setters) fall through to a generic
//! `Object` / `ObjectSpread` HIR node that the runtime resolves
//! dynamically.
//!
//! Pattern matches `expr_misc.rs` and `expr_function.rs`: free
//! `pub(super) fn` helpers, recursion through `super::lower_expr`.

use crate::types::{LocalId, Type};
use anyhow::Result;
use swc_common::Spanned;
use swc_ecma_ast as ast;

use crate::analysis::{
    closure_uses_this, collect_assigned_locals_stmt, collect_local_refs_expr,
    collect_local_refs_stmt, uses_this_stmt,
};
use crate::ir::{EnumValue, Expr, Function, Param, Stmt};
use crate::lower_decl::{
    append_synthetic_arguments_param, body_uses_arguments, lower_fn_body_block_stmt,
    mapped_argument_parameter_ids, params_are_simple_arguments_list, params_use_arguments,
};
use crate::lower_patterns::{
    generate_param_destructuring_stmts, get_param_default, get_pat_name, is_destructuring_pattern,
    is_rest_param,
};
use crate::lower_types::{extract_param_type_with_ctx, extract_ts_type_with_ctx};

use super::{class_binding_read, lower_expr, LoweringContext};

/// Lower an object-literal property *value* with NamedEvaluation: when the
/// value is an anonymous function / arrow / class expression and the property
/// has a static string key, the resulting function's `.name` is the key
/// (spec PropertyDefinitionEvaluation → SetFunctionName). Mirrors the
/// assignment / destructuring-default paths via `ctx.assignment_inferred_name`;
/// a *named* function expression ignores the hint and keeps its own name.
fn lower_prop_value_named(ctx: &mut LoweringContext, key: &str, value: &ast::Expr) -> Result<Expr> {
    if crate::lower::expr_assign::rhs_accepts_assignment_name(value) {
        let old = ctx.assignment_inferred_name.replace(key.to_string());
        let lowered = lower_expr(ctx, value);
        ctx.assignment_inferred_name = old;
        lowered
    } else {
        lower_expr(ctx, value)
    }
}

fn is_fetch_global_value_name(name: &str) -> bool {
    matches!(
        name,
        "fetch" | "Blob" | "File" | "FormData" | "Headers" | "Request" | "Response"
    )
}

fn builtin_global_value_expr(ctx: &mut LoweringContext, name: &str) -> Option<Expr> {
    if !crate::analysis::is_builtin_global_value_name(name) {
        return None;
    }
    if is_fetch_global_value_name(name) {
        ctx.uses_fetch = true;
    }
    Some(Expr::PropertyGet {
        byte_end: 0,
        byte_offset: 0,
        object: Box::new(Expr::GlobalGet(0)),
        property: name.to_string(),
    })
}

/// A string-literal key that is not valid UTF-8: SWC keeps a key holding a
/// lone surrogate (a `D800`..`DFFF` escape) as WTF-8 bytes. The static-key
/// paths carry Rust `String`s, which cannot hold it, so such a key is lowered
/// as the computed key `[WtfString]` (same value, same definition order).
fn wtf8_string_key(s: &ast::Str) -> Option<Expr> {
    s.value
        .as_str()
        .is_none()
        .then(|| Expr::WtfString(s.value.as_bytes().to_vec()))
}

/// Whether `key` is a string literal that only a computed key can represent.
fn is_wtf8_string_key(key: &ast::PropName) -> bool {
    matches!(key, ast::PropName::Str(s) if s.value.as_str().is_none())
}

/// Resolution of an object-literal `KeyValue` property key.
enum KeyResolution {
    /// A statically-known string key (`x:`, `"x":`, `1:`, `[Enum.M]:`,
    /// `["lit"]:`, `[1]:`).
    Static(String),
    /// A computed key whose value is only known at runtime
    /// (`[symLocal]:`, `[TypeId]:`, `[expr]:`).
    Dynamic(Expr),
    /// Key shape we don't model — skip the property.
    Skip,
}

/// Resolve a `KeyValue` property name to a static string, a dynamic key
/// expression, or skip. Extracted (verbatim) from the legacy `lower_object`
/// loop so the spread path can reuse the identical resolution rules.
fn resolve_keyvalue_key(ctx: &mut LoweringContext, key: &ast::PropName) -> KeyResolution {
    match key {
        ast::PropName::Ident(ident) => KeyResolution::Static(ident.sym.to_string()),
        ast::PropName::Str(s) => match wtf8_string_key(s) {
            Some(key) => KeyResolution::Dynamic(key),
            None => KeyResolution::Static(s.value.as_str().unwrap_or("").to_string()),
        },
        ast::PropName::Num(n) => KeyResolution::Static(super::number_to_js_key(n.value)),
        ast::PropName::Computed(computed) => {
            // Handle computed property keys like [ChainName.ETHEREUM]
            // Try to resolve enum member access to string keys first.
            match computed.expr.as_ref() {
                ast::Expr::Member(member) => {
                    if let (ast::Expr::Ident(obj), ast::MemberProp::Ident(prop)) =
                        (member.obj.as_ref(), &member.prop)
                    {
                        let enum_name = obj.sym.to_string();
                        let member_name = prop.sym.to_string();
                        if let Some(value) = ctx.lookup_enum_member(&enum_name, &member_name) {
                            match value {
                                EnumValue::String(s) => KeyResolution::Static(s.clone()),
                                EnumValue::Number(n) => {
                                    KeyResolution::Static(crate::js_number_to_string(*n))
                                }
                                EnumValue::Computed => {
                                    match lower_expr(ctx, computed.expr.as_ref()) {
                                        Ok(e) => KeyResolution::Dynamic(e),
                                        Err(_) => KeyResolution::Skip,
                                    }
                                }
                            }
                        } else {
                            // Non-enum member access: lower as a dynamic expression.
                            match lower_expr(ctx, computed.expr.as_ref()) {
                                Ok(e) => KeyResolution::Dynamic(e),
                                Err(_) => KeyResolution::Skip,
                            }
                        }
                    } else {
                        match lower_expr(ctx, computed.expr.as_ref()) {
                            Ok(e) => KeyResolution::Dynamic(e),
                            Err(_) => KeyResolution::Skip,
                        }
                    }
                }
                // Even literal computed keys must flow through ToPropertyKey:
                // `[1e55]` is `"1e+55"` in JS, not Rust's default decimal
                // spelling, and symbols must survive without stringification.
                _ => match lower_expr(ctx, computed.expr.as_ref()) {
                    Ok(e) => KeyResolution::Dynamic(e),
                    Err(_) => KeyResolution::Skip,
                },
            }
        }
        _ => KeyResolution::Skip,
    }
}

fn is_noncomputed_proto_key(key: &ast::PropName) -> bool {
    match key {
        ast::PropName::Ident(ident) => ident.sym == *"__proto__",
        ast::PropName::Str(s) => s.value.as_str().unwrap_or("") == "__proto__",
        _ => false,
    }
}

/// Resolution of an object-literal `Method` property key.
enum MethodKeyKind {
    Static(String),
    Computed(Expr),
}

/// Lower an object-literal method (`m() {}`, `[Symbol.x]() {}`) into its
/// value expression (a `FuncRef` for capture-free non-`this` methods, else a
/// dynamic-`this` `Closure`) plus its key.
///
/// Returns `Ok(None)` for key shapes the legacy loop skipped (a `Num`/other
/// non-computed PropName, or a computed key that failed to lower). Extracted
/// verbatim from the legacy `lower_object` loop so both the spread and
/// non-spread paths share one implementation (no behavioral drift).
fn lower_method_prop(
    ctx: &mut LoweringContext,
    method: &ast::MethodProp,
) -> Result<Option<(MethodKeyKind, Expr)>> {
    let method_key = match &method.key {
        ast::PropName::Ident(ident) => MethodKeyKind::Static(ident.sym.to_string()),
        ast::PropName::Str(s) => match wtf8_string_key(s) {
            Some(key) => MethodKeyKind::Computed(key),
            None => MethodKeyKind::Static(s.value.as_str().unwrap_or("").to_string()),
        },
        // A numeric-keyed method shorthand (`{ 900(e,t,r){} }`) — its key is the
        // stringified number per spec (`{900(){}}` has own key "900"). Without
        // this arm it fell through to `_ => Ok(None)` and the method was DROPPED
        // entirely (invisible to `obj[900]` and `Object.keys`), so a webpack
        // bundle's numeric-keyed module-factory table (`{900(e,t,r){…}}`,
        // `t[900].call(…)`) lost its factories — Next.js's
        // `app-page-turbo.runtime.prod.js` entry `a(900)`. Mirrors the KeyValue
        // and closed-shape numeric-key handling (`number_to_js_key`).
        ast::PropName::Num(n) => MethodKeyKind::Static(super::number_to_js_key(n.value)),
        ast::PropName::Computed(computed) => match lower_expr(ctx, computed.expr.as_ref()) {
            Ok(e) => MethodKeyKind::Computed(e),
            Err(_) => return Ok(None),
        },
        _ => return Ok(None),
    };
    let key_label: String = match &method_key {
        MethodKeyKind::Static(s) => s.clone(),
        MethodKeyKind::Computed(_) => format!("computed_{}", ctx.next_func_id),
    };
    let key: String = key_label.clone();
    let func_id = ctx.fresh_func();
    super::capture_native_function_source(
        ctx,
        func_id,
        &method.span(),
        8 | (u32::from(method.function.is_async) << 1)
            | (u32::from(method.function.is_generator) << 2),
    );
    // Generator methods already carry their non-constructible body kind,
    // and retain their required own prototype object.
    if !method.function.is_generator {
        ctx.non_constructor_funcs.insert(func_id);
    }
    // #2076: an object-literal shorthand method's `fn.name` is the
    // property key per spec (`{m(){}}.m.name === "m"`). The synthetic
    // function name we mint below (`__obj_method_<key>_<id>`) starts
    // with `_`, so the artifacts.rs registration loop would skip it
    // without this override.
    if let MethodKeyKind::Static(s) = &method_key {
        if !s.is_empty() {
            ctx.closure_display_names.insert(func_id, s.clone());
        }
    }
    // Use a unique synthetic name to avoid collisions
    let func_name = format!("__obj_method_{}_{}", key, func_id);

    // Snapshot outer locals for capture analysis
    let outer_locals: Vec<(String, LocalId)> = ctx
        .locals
        .iter()
        .map(|(name, id, _)| (name.clone(), *id))
        .collect();

    let type_params = method
        .function
        .type_params
        .as_ref()
        .map(|tp| crate::lower_types::extract_type_params(tp))
        .unwrap_or_default();
    ctx.enter_type_param_scope(&type_params);

    let scope_mark = ctx.enter_scope();
    let class_expr_capture_mark = ctx.body_class_expr_captures.len();
    let saved_in_nonarrow_fn = ctx.in_nonarrow_fn;
    ctx.in_nonarrow_fn = true;
    // Object-literal methods are NOT implicitly strict (unlike class bodies):
    // strictness is inherited from the enclosing code or introduced by the
    // method's own directive prologue. A blanket `true` here made every
    // direct `eval` inside a sloppy object method apply strict-mode early
    // errors (test262 language/eval-code direct/*meth*-declare-arguments,
    // super-prop-method).
    let method_strict = ctx.current_strict_mode()
        || method
            .function
            .body
            .as_ref()
            .map(|b| crate::lower_decl::body_has_use_strict(&b.stmts))
            .unwrap_or(false);
    ctx.enter_strict_mode(method_strict);
    let mut params = Vec::new();
    let mut default_param_pats: Vec<ast::Pat> = Vec::new();
    // Destructuring method params (`method([x, y]) {}` / `m({a, b}) {}`) need
    // extraction statements prepended to the body, mirroring `fn_decl` /
    // `expr_function`. Without this the bound names (`x`, `y`, `a`, `b`) never
    // get a `Let`, so the body throws `ReferenceError: identifier is not
    // defined` — every `dstr/{,gen-,async-gen-}meth-*` test262 case.
    let mut destructuring_params: Vec<(LocalId, ast::Pat)> = Vec::new();
    for param in method.function.params.iter() {
        let param_name = get_pat_name(&param.pat)?;
        // TypeScript's `this: T` is a TYPE-only marker (SWC emits it as a
        // regular `Param { pat: Ident("this") }`), so skip it — it must not
        // become a runtime parameter. Mirrors the `fn_decl.rs` /
        // `expr_function.rs` sites. Without this skip, an object-literal
        // method `m(this: T, fin) {}` is lowered as a 2-arg function, so
        // when it dispatches through the `Object.create(proto)` chain (which
        // binds `this` separately) the real `fin` arg lands in the `this`
        // slot and the declared `fin` reads undefined (effect's
        // `ScopeImplProto.addFinalizer(this, fin)` Layer/Scope blocker, #321).
        if param_name == "this" {
            continue;
        }
        let param_type = extract_param_type_with_ctx(&param.pat, Some(ctx));
        let param_id = ctx.define_local_spanned(param_name.clone(), param_type.clone(), param.span);
        ctx.shadow_native_instance_if_present(&param_name);
        params.push(Param {
            byte_offset: param.span.lo.0,
            id: param_id,
            name: param_name,
            ty: param_type,
            default: None,
            decorators: Vec::new(),
            is_rest: is_rest_param(&param.pat),
            arguments_object: None,
        });
        default_param_pats.push(param.pat.clone());
        // Unwrap `Pat::Assign` (`[x, y] = [1, 2]`) to the inner array/object
        // pattern — the default value is applied separately via
        // `build_default_param_stmts`, and the destructuring extracts from the
        // (possibly defaulted) param. Mirrors `lower_decl/class_members.rs`.
        let inner_pat = if let ast::Pat::Assign(assign) = &param.pat {
            assign.left.as_ref()
        } else {
            &param.pat
        };
        if is_destructuring_pattern(inner_pat) {
            destructuring_params.push((param_id, inner_pat.clone()));
        }
    }
    // Object methods inherit strictness and use the same parameter mapping
    // rules as ordinary functions. Bind arguments before lowering defaults:
    // a default that refers to arguments sees this method's object.
    let simple_parameters = params_are_simple_arguments_list(&method.function.params);
    let user_has_arguments_param = method
        .function
        .params
        .iter()
        .any(|p| get_pat_name(&p.pat).ok().as_deref() == Some("arguments"));
    let needs_arguments_synth = !user_has_arguments_param
        && (method
            .function
            .body
            .as_ref()
            .is_some_and(|b| body_uses_arguments(&b.stmts))
            || params_use_arguments(&method.function.params));
    if needs_arguments_synth {
        let mapped = !method_strict && simple_parameters;
        let mapped_parameter_ids = if mapped {
            mapped_argument_parameter_ids(&params, method.function.body.as_ref())
        } else {
            Vec::new()
        };
        append_synthetic_arguments_param(
            ctx,
            &mut params,
            method_strict,
            simple_parameters,
            !mapped,
            mapped_parameter_ids,
            method.function.span.lo.0,
        );
    }
    for (param, pat) in params.iter_mut().zip(default_param_pats.iter()) {
        param.default = get_param_default(ctx, pat)?;
    }
    // Generate extraction `Let`s BEFORE lowering the body so the destructured
    // bindings are in scope when the body references them.
    let mut destructuring_stmts = Vec::new();
    for (param_id, pat) in &destructuring_params {
        let stmts = generate_param_destructuring_stmts(ctx, pat, *param_id)?;
        destructuring_stmts.extend(stmts);
    }
    let destructuring_prologue_len = destructuring_stmts.len();
    let return_type = method
        .function
        .return_type
        .as_ref()
        .map(|rt| extract_ts_type_with_ctx(&rt.type_ann, Some(ctx)))
        .unwrap_or(Type::Any);

    crate::lower::unrebound_params::note(
        ctx,
        &params,
        method.function.params.iter().map(|p| &p.pat),
        method.function.body.as_ref(),
    );
    let mut body = if let Some(ref block) = method.function.body {
        lower_fn_body_block_stmt(ctx, block.span, &block.stmts)?
    } else {
        Vec::new()
    };
    // Prepend destructuring extraction statements (mirrors expr_function).
    if !destructuring_stmts.is_empty() {
        let mut new_body = destructuring_stmts;
        new_body.append(&mut body);
        body = new_body;
    }
    // Prepend default-parameter fill statements. Object-literal methods never
    // dispatch through the `__perry_wrap_<name>` prologue that applies a
    // top-level function's defaults, so the body must carry the
    // `if (p === undefined) p = <default>` checks itself — otherwise
    // `{ m(a = 23) {} }; obj.m(undefined)` reads `a === undefined`. Defaults
    // must run BEFORE destructuring (`m([x] = [1]) {}`), so prepend them last.
    let default_stmts = crate::lower_decl::build_default_param_stmts(&params);
    // Record the param-prologue length for generator methods so the generator
    // transform lifts param binding (default guards + destructuring) into the
    // outer wrapper and runs it synchronously at call time (spec
    // FunctionDeclarationInstantiation). Without this, `{ *m({}) {} }.m(null)`
    // and async-generator equivalents defer the destructuring TypeError into
    // the state machine instead of throwing at the call. Mirrors fn_decl.rs.
    if method.function.is_generator {
        let prologue_len = default_stmts.len() + destructuring_prologue_len;
        if prologue_len > 0 {
            ctx.gen_param_prologue_len.insert(func_id, prologue_len);
        }
    }
    if !default_stmts.is_empty() {
        let mut new_body = default_stmts;
        new_body.append(&mut body);
        body = new_body;
    }
    let class_expr_entries = ctx
        .body_class_expr_captures
        .split_off(class_expr_capture_mark);
    crate::lower::expr_function::apply_class_expr_capture_refreshes(&mut body, class_expr_entries);
    ctx.exit_strict_mode();
    ctx.exit_scope(scope_mark);
    ctx.exit_type_param_scope();
    ctx.in_nonarrow_fn = saved_in_nonarrow_fn;

    // #5846: retain the method's own source for `Function.prototype.toString`.
    // Per spec a concise/object-literal method's toString is
    // `PropertyName ( params ) { body }` — no "function" keyword — so slice
    // from the key's start (the `[` for a computed key) through the function
    // body's closing brace, mirroring `capture_function_source`'s use for
    // declarations/expressions/arrows. Without this, `{ a(){} }.a` fell back
    // to the synthesized `function a() { [native code] }` form, which is
    // wrong when that source is itself used (e.g. as a ToPropertyKey
    // coercion target for a computed key elsewhere) — test262
    // toString/method-computed-property-name.
    //
    // Scoped to plain (non-async, non-generator) methods only: an
    // `async`/`*` modifier sits BEFORE the key in source (`async *[k](){}`),
    // so `method_key_span.lo` would truncate it off the front — and
    // toString/{async,generator}-method* were already passing via the
    // synthesized-native-form fallback (which conforms to the loose
    // NativeFunction-syntax check `assertToStringOrNativeFunction` falls
    // back to on an exact-match miss); capturing a truncated real slice here
    // would regress them to neither an exact match nor valid NativeFunction
    // syntax. TODO: extend to async/generator methods once the modifier
    // (and any comments before the key) can be included in the span.
    if !method.function.is_async && !method.function.is_generator {
        let method_key_span = match &method.key {
            ast::PropName::Ident(i) => i.span,
            ast::PropName::Str(s) => s.span,
            ast::PropName::Num(n) => n.span,
            ast::PropName::Computed(c) => c.span,
            ast::PropName::BigInt(b) => b.span,
        };
        let method_src_span = swc_common::Span::new(method_key_span.lo, method.function.span.hi);
        super::capture_function_source(ctx, func_id, &method_src_span, false, false);
    }

    // Capture analysis (same pattern as arrow/function expressions)
    let mut all_refs = Vec::new();
    let mut visited_closures = std::collections::HashSet::new();
    for stmt in &body {
        collect_local_refs_stmt(stmt, &mut all_refs, &mut visited_closures);
    }
    let outer_local_ids: std::collections::HashSet<LocalId> =
        outer_locals.iter().map(|(_, id)| *id).collect();
    let method_param_ids: std::collections::HashSet<LocalId> =
        params.iter().map(|p| p.id).collect();
    let mut captures: Vec<LocalId> = all_refs
        .into_iter()
        .filter(|id| outer_local_ids.contains(id) && !method_param_ids.contains(id))
        .collect();
    captures.sort();
    captures.dedup();
    captures = ctx.filter_module_level_captures(captures);

    // A method whose body uses `this` is emitted as a Closure even with no
    // outer-scope captures: a closure value is what reads its call receiver
    // (`%js_this`). An object-literal method is a REGULAR function, so its
    // `this` is the receiver of each call (`Object.create(proto).m()` binds
    // the instance, `m.call(other)` binds `other`), never the object the
    // literal built. Every literal path therefore takes the closure as a
    // dynamic-`this` value (`captures_this: false`), exactly like accessors
    // (`lower_accessor_prop`) and the function-expression spelling: no
    // reserved `this` capture, no post-construction patch, and a method call
    // through any receiver stays on the probe's ordinary call path.
    let uses_this = closure_uses_this(&body);

    let value_expr: Expr = if captures.is_empty() && !uses_this {
        // No captures and no `this`: keep as standalone Function + FuncRef
        ctx.register_func(func_name.clone(), func_id);
        let defaults: Vec<Option<Expr>> = params.iter().map(|p| p.default.clone()).collect();
        let param_ids: Vec<LocalId> = params.iter().map(|p| p.id).collect();
        let rest_idx = params.iter().position(|p| p.is_rest);
        let has_synth_args = params.last().is_some_and(|p| p.arguments_object.is_some());
        ctx.func_defaults
            .push((func_id, defaults, param_ids, rest_idx, has_synth_args));
        ctx.pending_functions.push(Function {
            byte_offset: method.function.span.lo.0,
            id: func_id,
            name: func_name,
            type_params,
            params,
            return_type,
            body,
            is_async: method.function.is_async,
            is_generator: method.function.is_generator,
            is_strict: method_strict,
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
        });
        Expr::FuncRef(func_id)
    } else {
        // Has captures or reads `this`: emit as a dynamic-`this` Closure
        let mut all_assigned = Vec::new();
        for stmt in &body {
            collect_assigned_locals_stmt(stmt, &mut all_assigned);
        }
        let assigned_set: std::collections::HashSet<LocalId> = all_assigned.into_iter().collect();
        let mutable_captures: Vec<LocalId> = captures
            .iter()
            .filter(|id| assigned_set.contains(id) || ctx.var_hoisted_ids.contains(id))
            .copied()
            .collect();
        Expr::Closure {
            byte_offset: method.function.span.lo.0,
            func_id,
            params,
            type_params,
            return_type,
            body,
            captures,
            mutable_captures,
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: false,
            is_async: method.function.is_async,
            is_generator: method.function.is_generator,
            is_strict: method_strict,
        }
    };
    Ok(Some((method_key, value_expr)))
}

/// Lower an object-literal accessor (`get k() {}` / `set k(v) {}`) into its
/// key plus a `Closure` value. Getters take no params; setters take exactly
/// one. The closure is always emitted with `captures_this` reflecting whether
/// the body reads `this`, so the runtime installer (`js_object_define_accessor`)
/// can rebind `this` to the receiver object — mirroring how the
/// `Object.defineProperty(obj, k, { get(){...} })` path binds accessors (#450).
///
/// Returns `Ok(None)` for key/param shapes we don't model (a destructuring
/// setter param, or a computed key that failed to lower) so the caller skips
/// the entry rather than aborting the whole literal. (#2442)
fn lower_accessor_prop(
    ctx: &mut LoweringContext,
    key: &ast::PropName,
    source_span: swc_common::Span,
    setter_param: Option<&ast::Pat>,
    body: Option<&ast::FunctionBody>,
) -> Result<Option<(MethodKeyKind, Expr)>> {
    let byte_offset = source_span.lo.0;
    let accessor_key = match key {
        ast::PropName::Ident(ident) => MethodKeyKind::Static(ident.sym.to_string()),
        ast::PropName::Str(s) => match wtf8_string_key(s) {
            Some(key) => MethodKeyKind::Computed(key),
            None => MethodKeyKind::Static(s.value.as_str().unwrap_or("").to_string()),
        },
        ast::PropName::Num(n) => MethodKeyKind::Static(super::number_to_js_key(n.value)),
        ast::PropName::Computed(computed) => match lower_expr(ctx, computed.expr.as_ref()) {
            Ok(e) => MethodKeyKind::Computed(e),
            Err(_) => return Ok(None),
        },
        _ => return Ok(None),
    };

    let func_id = ctx.fresh_func();
    super::capture_native_function_source(ctx, func_id, &source_span, 8);
    ctx.non_constructor_funcs.insert(func_id);
    // #9468: accessor definitions run SetFunctionName with the `get`/`set`
    // prefix. Class accessors already acquire this name when reflected from a
    // descriptor; object-literal accessors are ordinary closure values and
    // therefore need the same metadata recorded at lowering.
    if let MethodKeyKind::Static(key) = &accessor_key {
        let prefix = if setter_param.is_some() {
            "set "
        } else {
            "get "
        };
        ctx.closure_display_names
            .insert(func_id, format!("{prefix}{key}"));
    }
    let outer_locals: Vec<(String, LocalId)> = ctx
        .locals
        .iter()
        .map(|(name, id, _)| (name.clone(), *id))
        .collect();

    let scope_mark = ctx.enter_scope();
    let class_expr_capture_mark = ctx.body_class_expr_captures.len();
    let saved_in_nonarrow_fn = ctx.in_nonarrow_fn;
    ctx.in_nonarrow_fn = true;
    // Accessors in object literals inherit strictness (see lower_method_prop).
    let accessor_strict = ctx.current_strict_mode()
        || body
            .map(|b| crate::lower_decl::body_has_use_strict(&b.stmts))
            .unwrap_or(false);
    ctx.enter_strict_mode(accessor_strict);
    let mut params = Vec::new();
    if let Some(pat) = setter_param {
        // Setters take a single param. Skip the TS `this:` type-only marker
        // (mirrors `lower_method_prop`). Destructuring setter params aren't
        // modeled here — bail to `None` rather than crash.
        let param_name = match get_pat_name(pat) {
            Ok(n) => n,
            Err(_) => {
                ctx.exit_strict_mode();
                ctx.exit_scope(scope_mark);
                return Ok(None);
            }
        };
        if param_name != "this" {
            let param_type = extract_param_type_with_ctx(pat, Some(ctx));
            let param_default = get_param_default(ctx, pat)?;
            let param_id =
                ctx.define_local_spanned(param_name.clone(), param_type.clone(), pat.span());
            ctx.shadow_native_instance_if_present(&param_name);
            params.push(Param {
                byte_offset: pat.span().lo.0,
                id: param_id,
                name: param_name,
                ty: param_type,
                default: param_default,
                decorators: Vec::new(),
                is_rest: false,
                arguments_object: None,
            });
        }
    }
    // Accessors are ordinary (non-arrow) functions with their own `arguments`
    // object (`{ get g() { return arguments.length } }` is 0; a setter's is its
    // single value). Without the synthetic binding the reference fell through
    // to an unresolved global and threw ReferenceError. Mapped in sloppy mode:
    // the setter's single identifier parameter is a simple parameter list.
    let user_has_arguments_param =
        setter_param.is_some_and(|pat| get_pat_name(pat).ok().as_deref() == Some("arguments"));
    if !user_has_arguments_param && body.is_some_and(|b| body_uses_arguments(&b.stmts)) {
        let mapped = !accessor_strict;
        let mapped_parameter_ids = if mapped {
            mapped_argument_parameter_ids(
                &params,
                body.map(|b| {
                    let b: &ast::FunctionBody = b;
                    b
                }),
            )
        } else {
            Vec::new()
        };
        append_synthetic_arguments_param(
            ctx,
            &mut params,
            accessor_strict,
            true,
            !mapped,
            mapped_parameter_ids,
            byte_offset,
        );
    }

    let mut body = if let Some(block) = body {
        lower_fn_body_block_stmt(ctx, block.span, &block.stmts)?
    } else {
        Vec::new()
    };
    let default_stmts = crate::lower_decl::build_default_param_stmts(&params);
    if !default_stmts.is_empty() {
        let mut new_body = default_stmts;
        new_body.append(&mut body);
        body = new_body;
    }
    let class_expr_entries = ctx
        .body_class_expr_captures
        .split_off(class_expr_capture_mark);
    crate::lower::expr_function::apply_class_expr_capture_refreshes(&mut body, class_expr_entries);
    ctx.exit_strict_mode();
    ctx.exit_scope(scope_mark);
    ctx.in_nonarrow_fn = saved_in_nonarrow_fn;

    // Capture analysis — identical pattern to `lower_method_prop`.
    let mut all_refs = Vec::new();
    let mut visited_closures = std::collections::HashSet::new();
    for stmt in &body {
        collect_local_refs_stmt(stmt, &mut all_refs, &mut visited_closures);
    }
    let outer_local_ids: std::collections::HashSet<LocalId> =
        outer_locals.iter().map(|(_, id)| *id).collect();
    let param_ids: std::collections::HashSet<LocalId> = params.iter().map(|p| p.id).collect();
    let mut captures: Vec<LocalId> = all_refs
        .into_iter()
        .filter(|id| outer_local_ids.contains(id) && !param_ids.contains(id))
        .collect();
    captures.sort();
    captures.dedup();
    captures = ctx.filter_module_level_captures(captures);

    let mut all_assigned = Vec::new();
    for stmt in &body {
        collect_assigned_locals_stmt(stmt, &mut all_assigned);
    }
    let assigned_set: std::collections::HashSet<LocalId> = all_assigned.into_iter().collect();
    let mutable_captures: Vec<LocalId> = captures
        .iter()
        .filter(|id| assigned_set.contains(id) || ctx.var_hoisted_ids.contains(id))
        .copied()
        .collect();
    // An object-literal accessor (`get k() {}`) is a REGULAR (non-arrow)
    // function: `this` binds dynamically to the receiver at call time, NOT to
    // the object the accessor is defined on. Emitting `captures_this: true`
    // (mirroring `uses_this`) captured `this` at object-construction time, so an
    // inherited read (`Object.create(proto).k`, where the getter lives on
    // `proto`) saw `this === proto` instead of the instance — @hono/node-server's
    // request prototype `get method() { return this[incomingKey].method }`
    // crashed because `this[incomingKey]` was undefined on the prototype. The
    // runtime accessor-invocation path binds `this` via IMPLICIT_THIS (the same
    // way `Object.defineProperty(obj, k, { get(){…} })` already worked), so the
    // closure must NOT capture it.
    let closure = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: byte_offset,
        func_id,
        params,
        return_type: Type::Any,
        body,
        captures,
        mutable_captures,
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: false,
        is_async: false,
        is_generator: false,
        is_strict: ctx.current_strict,
    };
    Ok(Some((accessor_key, closure)))
}

/// Map a resolved accessor key to the `js_object_define_accessor` key argument.
fn accessor_key_expr(key: MethodKeyKind) -> Expr {
    match key {
        MethodKeyKind::Static(s) => Expr::String(s),
        MethodKeyKind::Computed(e) => e,
    }
}

/// The type a closed-shape literal's property contributes to the synthesized
/// `__AnonShape_*` record — which is NOT merely a hint (#10348).
///
/// Codegen turns these field types into the class's compile-time GC masks
/// (`typed_shape::typed_layout_from_fields`), the class birth ShapeId
/// registers them against a dedicated ShapeId, and every allocation of the
/// record then stamps `SIDE_MASK | TYPED_LAYOUT_INTACT` from the baked header
/// image (#8405) — with no per-object validation and no downgrade. A field the
/// pointer mask omits is a field the collector never scans: its child is
/// neither marked nor rewritten.
///
/// `Type::Null` / `Type::Void` are the two types that say "this slot can never
/// hold a heap pointer" while being trivially wrong about a *variable*. Perry
/// infers `var head = null` as `Type::Null` and the later `head = { … }`
/// repairs it only in the post-lowering widening pass
/// (`lower::type_widening`), which runs long after this class is minted. So
/// `{ next: head }` recorded `next: Null`, the mask dropped that slot, and the
/// chain it pointed at was collected underneath a live object — #10348's
/// silently truncated and cross-linked graphs.
///
/// The claim is therefore taken only from an expression that *is* the value: a
/// literal `null` / `undefined`. Anything else contributes `Any`, which is what
/// the property's provable type is. A literal keeps its exact type, so the
/// ubiquitous `{ next: null }` record is unchanged — both its mask and its
/// `POINTER_FREE` eligibility — and nothing that was already true gets slower.
fn record_field_type(ty: &Type, value: &Expr) -> Type {
    if matches!(ty, Type::Null | Type::Void) && !matches!(value, Expr::Null | Expr::Undefined) {
        return Type::Any;
    }
    ty.clone()
}

pub(super) fn lower_object(ctx: &mut LoweringContext, obj: &ast::ObjectLit) -> Result<Expr> {
    // A directly exported object is the producer boundary for #8775. Consume
    // the marker here so nested literals continue through their ordinary
    // lowering paths.
    let prefer_exported_method_shape_seed =
        std::mem::take(&mut ctx.prefer_exported_method_shape_seed);
    // Phase 3: closed-shape object literals lower to `new __AnonShape_N()`
    // so downstream field access hits the direct-GEP fast path. The
    // anon class is synthesized as a shape-only class with constructor
    // parameters for each field. The literal's lowered values move into
    // `Expr::New { args }`, and the constructor assigns them via direct-GEP
    // `PropertySet` because `this` resolves to the anon class via class_stack.
    //
    // Runtime parity for Object.* introspection APIs on anon-shape
    // classes is handled runtime-side in perry-runtime's object module
    // — see that crate's handling of `class_id`-tagged objects on
    // getOwnPropertyDescriptor / Object.keys / JSON.stringify / etc.
    fn is_closed_shape(obj: &ast::ObjectLit) -> bool {
        if obj.props.is_empty() {
            return false;
        }
        for prop in &obj.props {
            let ast::PropOrSpread::Prop(p) = prop else {
                return false;
            };
            match p.as_ref() {
                ast::Prop::KeyValue(kv) => {
                    if is_noncomputed_proto_key(&kv.key) || is_wtf8_string_key(&kv.key) {
                        return false;
                    }
                    match &kv.key {
                        ast::PropName::Ident(_) | ast::PropName::Str(_) | ast::PropName::Num(_) => {
                        }
                        _ => return false,
                    }
                }
                ast::Prop::Shorthand(_) => {}
                // Method shorthand `m() { … }` with a static key lowers exactly
                // like `m: function () { … }` (dynamic `this`, a plain
                // pointer-bearing field slot), so it joins the closed-shape
                // record route instead of falling to the by-name/shape-cache
                // `Expr::Object` path whose field READS degrade to by-name
                // dispatch (114–461 ns per literal on a 3-prop object vs 44 ns
                // for the function-expression spelling). What is NOT admitted:
                // `super` (needs the object home slot the IIFE route
                // provides), async/generator methods (their own lowering
                // shapes), computed keys, and `__proto__`.
                ast::Prop::Method(method) => {
                    if is_noncomputed_proto_key(&method.key) || is_wtf8_string_key(&method.key) {
                        return false;
                    }
                    match &method.key {
                        ast::PropName::Ident(_) | ast::PropName::Str(_) | ast::PropName::Num(_) => {
                        }
                        _ => return false,
                    }
                    if method.function.is_async
                        || method.function.is_generator
                        || function_body_uses_super(&method.function)
                    {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }

    /// Conservative: any `super.x` / `super[x]` / `super(...)` anywhere in the
    /// body — nested functions and classes included — keeps the method on the
    /// home-object-carrying route.
    fn function_body_uses_super(function: &ast::Function) -> bool {
        use swc_ecma_visit::{Visit, VisitWith};
        struct Finder(bool);
        impl Visit for Finder {
            fn visit_super_prop_expr(&mut self, _: &ast::SuperPropExpr) {
                self.0 = true;
            }
            fn visit_callee(&mut self, callee: &ast::Callee) {
                if matches!(callee, ast::Callee::Super(_)) {
                    self.0 = true;
                }
                callee.visit_children_with(self);
            }
        }
        let mut finder = Finder(false);
        function.visit_with(&mut finder);
        finder.0
    }
    // #6812 (w16): `{}` — the builder-pattern seed — lowers to `new
    // __AnonShape_<site-hash>()`, a unique 0-field shape-only class per
    // source site, instead of the legacy class-0 empty object. See
    // `synthesize_empty_site_class` for why: the runtime's learned inline
    // right-sizing and the static-key write PIC both key on a non-zero
    // class_id, so class-0 builder objects could never leave the overflow
    // side-table slow path.
    if obj.props.is_empty() {
        let width_hint = ctx
            .empty_site_width_hints
            .get(&obj.span.lo.0)
            .copied()
            .unwrap_or(0);
        let class_name = ctx.synthesize_empty_site_class(obj.span.lo.0, width_hint);
        return Ok(Expr::New {
            byte_end: 0,
            class_name,
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: obj.span.lo.0,
            cap_args_appended: 0,
        });
    }
    // Directly exported method literals stay on the seeded IIFE route below:
    // a consumer module's guarded direct call on an imported object keys on
    // the producer's shape-only seed class and slot order, and this routing
    // is what that capability was built against.
    let exported_method_literal = prefer_exported_method_shape_seed
        && obj.props.iter().any(|prop| {
            matches!(prop, ast::PropOrSpread::Prop(p) if matches!(p.as_ref(), ast::Prop::Method(_)))
        });
    if is_closed_shape(obj) && !exported_method_literal {
        let mut fields: Vec<(String, Type, Expr)> = Vec::new();
        let mut bail = false;
        let mut seen = std::collections::HashSet::new();
        for prop in &obj.props {
            let ast::PropOrSpread::Prop(p) = prop else {
                unreachable!()
            };
            match p.as_ref() {
                ast::Prop::KeyValue(kv) => {
                    let key = match &kv.key {
                        ast::PropName::Ident(ident) => ident.sym.to_string(),
                        ast::PropName::Str(s) => s.value.as_str().unwrap_or("").to_string(),
                        ast::PropName::Num(n) => super::number_to_js_key(n.value),
                        _ => unreachable!(),
                    };
                    if !seen.insert(key.clone()) {
                        bail = true;
                        break;
                    }
                    let ty = crate::lower_types::infer_type_from_expr(&kv.value, ctx);
                    let value = lower_prop_value_named(ctx, &key, &kv.value)?;
                    fields.push((key, ty, value));
                }
                ast::Prop::Shorthand(ident) => {
                    let name = ident.sym.to_string();
                    if !seen.insert(name.clone()) {
                        bail = true;
                        break;
                    }
                    // Issue #624: prefer LocalGet over FuncRef when both resolve.
                    // A function declaration inside a closure (e.g. an IIFE)
                    // is registered both as a function (functions_index) AND
                    // as a local Let (because the function body lowers to a
                    // Closure assigned to a let-bound name). The FuncRef path
                    // assumes the function id is a top-level user function
                    // (one with a `__perry_wrap_<name>` wrapper emitted in
                    // codegen.rs); inner closures don't get a wrapper, so the
                    // FuncRef-as-value singleton-alloc resolves to the
                    // `__perry_wrap_perry_unknown_func` fallback (returns
                    // TAG_UNDEFINED on every call). LocalGet of the let-bound
                    // closure value produces a real callable NaN-boxed
                    // pointer, matching JS spec where local bindings shadow
                    // outer-scope function names.
                    let (value, ty) = if let Some(local_id) = ctx.lookup_local(&name) {
                        let ty = ctx.lookup_local_type(&name).cloned().unwrap_or(Type::Any);
                        (Expr::LocalGet(local_id), ty)
                    } else if let Some(func_id) = ctx.lookup_func(&name) {
                        (Expr::FuncRef(func_id), Type::Any)
                    } else if let Some(orig_name) = ctx.lookup_imported_func(&name) {
                        // An imported binding (`import { db } from "./client.js"`)
                        // used as a shorthand property (`{ db }`). Resolve it to
                        // the same `ExternFuncRef` the explicit form `{ db: db }`
                        // produces — otherwise the property was silently dropped
                        // (`{ db }` lowered to an EMPTY object), so e.g.
                        // `getContext()` returned a context with `db === undefined`.
                        let (param_types, return_type) = ctx
                            .lookup_extern_func_types(orig_name)
                            .map(|(p, r)| (p.clone(), r.clone()))
                            .unwrap_or_else(|| (Vec::new(), Type::Any));
                        (
                            Expr::ExternFuncRef {
                                name: orig_name.to_string(),
                                param_types,
                                return_type,
                            },
                            Type::Any,
                        )
                    } else if ctx.lookup_class(&name).is_some() {
                        (class_binding_read(ctx, &name, ident.span.lo.0), Type::Any)
                    } else if ctx.lookup_native_module(&name).is_some() {
                        // #5242: a native-module-bound name (`import { relative }
                        // from 'path'`) used as a shorthand property. Resolve it to
                        // the same value the bare identifier produces, so the
                        // property is the callable builtin instead of being dropped
                        // (which left it `undefined` — yargs shim.path.relative).
                        (
                            super::lower_expr::native_module_binding_value(
                                ctx,
                                &name,
                                ident.span.lo.0,
                            ),
                            Type::Any,
                        )
                    } else if let Some(value) = builtin_global_value_expr(ctx, &name) {
                        (value, Type::Any)
                    } else {
                        bail = true;
                        break;
                    };
                    fields.push((name, ty, value));
                }
                ast::Prop::Method(method) => {
                    // `is_closed_shape` admitted only static-key, non-async,
                    // non-generator, super-free methods. The shared method
                    // lowering yields a dynamic-`this` value, so `t.m()` and
                    // `f.call(other)` both bind the call receiver.
                    let Some((mkey, value)) = lower_method_prop(ctx, method)? else {
                        bail = true;
                        break;
                    };
                    let MethodKeyKind::Static(key) = mkey else {
                        bail = true;
                        break;
                    };
                    if !seen.insert(key.clone()) {
                        bail = true;
                        break;
                    }
                    fields.push((key, Type::Any, value));
                }
                _ => unreachable!(),
            }
        }
        if !bail {
            let field_shapes: Vec<(String, Type)> = fields
                .iter()
                .map(|(name, ty, value)| (name.clone(), record_field_type(ty, value)))
                .collect();
            let class_name = ctx.synthesize_anon_shape_class(&field_shapes, obj.span.lo.0);
            let args: Vec<Expr> = fields.into_iter().map(|(_, _, value)| value).collect();
            return Ok(Expr::New {
                byte_end: 0,
                class_name,
                args,
                type_args: Vec::new(),
                byte_offset: obj.span.lo.0,
                cap_args_appended: 0,
            });
        }
    }
    // Legacy path — spread, methods/getters/setters, computed keys,
    // dup keys, or unresolvable shorthand.
    let has_spread = obj
        .props
        .iter()
        .any(|p| matches!(p, ast::PropOrSpread::Spread(_)));
    let has_computed = obj.props.iter().any(|p| {
        matches!(
            p,
            ast::PropOrSpread::Prop(prop)
                if match prop.as_ref() {
                    // A WTF-8 string key lowers as a computed key: same ordered route.
                    ast::Prop::KeyValue(kv) => {
                        matches!(kv.key, ast::PropName::Computed(_)) || is_wtf8_string_key(&kv.key)
                    }
                    ast::Prop::Method(method) => matches!(method.key, ast::PropName::Computed(_)),
                    ast::Prop::Getter(getter) => matches!(getter.key, ast::PropName::Computed(_)),
                    ast::Prop::Setter(setter) => matches!(setter.key, ast::PropName::Computed(_)),
                    _ => false,
                }
        )
    });
    let has_proto_setter = obj.props.iter().any(|p| {
        matches!(
            p,
            ast::PropOrSpread::Prop(prop)
                if match prop.as_ref() {
                    ast::Prop::KeyValue(kv) => is_noncomputed_proto_key(&kv.key),
                    _ => false,
                }
        )
    });
    // #2442: object literals containing getters/setters also go through the
    // fully source-ordered IIFE so the accessor key lands in its source
    // position (`{a, get x(){}, b}` → keys `[a, x, b]`, not `[a, b, x]`).
    // The post-init path used for computed keys appends after all static
    // props, which would mis-order the accessor key.
    let has_accessor = obj.props.iter().any(|p| {
        matches!(
            p,
            ast::PropOrSpread::Prop(prop)
                if matches!(prop.as_ref(), ast::Prop::Getter(_) | ast::Prop::Setter(_))
        )
    });
    let has_method = obj.props.iter().any(|p| {
        matches!(
            p,
            ast::PropOrSpread::Prop(prop) if matches!(prop.as_ref(), ast::Prop::Method(_))
        )
    });
    if has_spread || has_accessor || has_computed || has_method || has_proto_setter {
        // #809: an object literal that mixes a `...spread` with computed
        // keys, methods, and `this`-binding methods. The old code lowered
        // this to `Expr::ObjectSpread { parts }`, whose `parts` list can
        // only express static-string `KeyValue` and spreads — it silently
        // DROPPED every `Prop::Method` and every computed `KeyValue` (the
        // `_ => continue` / `_ => {}` arms). For Effect's `HashRing.ts`
        // `Proto` this dropped `[Symbol.iterator]()`, `pipe()`, the
        // `[TypeId]` computed string key, and the trailing `toJSON()`,
        // leaving only the spread — hence `keys: 2` and the
        // `value is not a function` crash on the first method dispatch.
        //
        // Lower instead to a fully SOURCE-ORDERED IIFE so spreads
        // interleave correctly with the other entries (a later property
        // or spread overrides an earlier same key, per JS semantics — the
        // non-spread fast paths can't be used because they apply every
        // static prop before any post-init, which would let a trailing
        // `...src` clobber the literal's own `toJSON()`):
        //
        //   ((__o) => {
        //       __o["k"] = v;                                  // static / computed
        //       js_object_set_method_by_name(__o, "m", clo);   // static this-method
        //       js_object_set_symbol_method(__o, sym, clo);    // computed this-method
        //       js_object_assign_one(__o, src);                // ...src
        //       return __o;
        //   })({})
        enum SpreadOp {
            /// `__o[key] = value` (key = `String(..)` or a dynamic expr).
            Set {
                key: Expr,
                value: Expr,
                infer_name: bool,
            },
            /// `get k(){}` / `set k(v){}` accessor (#2442). `getter`/`setter`
            /// is either the lowered closure or `Expr::Undefined`; the runtime
            /// merges a separate get/set for the same key.
            DefineAccessor {
                key: Expr,
                getter: Expr,
                setter: Expr,
            },
            /// Non-computed `__proto__: value` special form.
            SetPrototype { value: Expr },
            /// `...src` — copy src's own enumerable string+symbol props.
            Assign { src: Expr },
        }

        let iife_func_id = ctx.fresh_func();
        let scope_mark = ctx.enter_scope();
        let param_id = ctx.define_local("__perry_obj_iife".to_string(), Type::Any);
        let param = Param {
            byte_offset: obj.span.lo.0,
            id: param_id,
            name: "__perry_obj_iife".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        };

        // Pass 1: lower every entry's value while the IIFE parameter is in
        // scope. Object-literal `super` in a method body captures this hidden
        // home object; the method call's dynamic `this` remains separate.
        let mut ops: Vec<SpreadOp> = Vec::new();
        // Set when a computed key names its value (an anonymous function
        // definition or a computed method): such a literal keeps the builder.
        let mut computed_names_value = false;
        for prop in &obj.props {
            match prop {
                ast::PropOrSpread::Spread(spread) => {
                    let src = lower_expr(ctx, &spread.expr)?;
                    ops.push(SpreadOp::Assign { src });
                }
                ast::PropOrSpread::Prop(prop) => match prop.as_ref() {
                    ast::Prop::KeyValue(kv) => match resolve_keyvalue_key(ctx, &kv.key) {
                        KeyResolution::Skip => {}
                        KeyResolution::Static(key) => {
                            if is_noncomputed_proto_key(&kv.key) {
                                let value = lower_expr(ctx, &kv.value)?;
                                ops.push(SpreadOp::SetPrototype { value });
                            } else {
                                let value = lower_prop_value_named(ctx, &key, &kv.value)?;
                                ops.push(SpreadOp::Set {
                                    key: Expr::String(key),
                                    value,
                                    infer_name: false,
                                });
                            }
                        }
                        KeyResolution::Dynamic(key_expr) => {
                            // An anonymous function definition takes its name
                            // from the evaluated key (NamedEvaluation), which
                            // only the complete builder below performs.
                            if crate::lower::expr_assign::rhs_accepts_assignment_name(&kv.value) {
                                computed_names_value = true;
                            }
                            let value = lower_expr(ctx, &kv.value)?;
                            ops.push(SpreadOp::Set {
                                key: key_expr,
                                value,
                                infer_name: true,
                            });
                        }
                    },
                    ast::Prop::Shorthand(ident) => {
                        let name = ident.sym.to_string();
                        // Issue #624: same prefer-local order as the
                        // closed-shape shorthand fold above.
                        let value = if let Some(local_id) = ctx.lookup_local(&name) {
                            Expr::LocalGet(local_id)
                        } else if let Some(func_id) = ctx.lookup_func(&name) {
                            Expr::FuncRef(func_id)
                        } else if let Some(orig_name) = ctx.lookup_imported_func(&name) {
                            // Imported binding used as shorthand in a spread/method
                            // object literal (`{ db, ...rest }` — getContext's exact
                            // shape). Resolve to the `ExternFuncRef` value rather
                            // than dropping the property (which left `db` undefined).
                            let (param_types, return_type) = ctx
                                .lookup_extern_func_types(orig_name)
                                .map(|(p, r)| (p.clone(), r.clone()))
                                .unwrap_or_else(|| (Vec::new(), Type::Any));
                            Expr::ExternFuncRef {
                                name: orig_name.to_string(),
                                param_types,
                                return_type,
                            }
                        } else if ctx.lookup_class(&name).is_some() {
                            class_binding_read(ctx, &name, ident.span.lo.0)
                        } else if let Some(value) = builtin_global_value_expr(ctx, &name) {
                            value
                        } else {
                            // #6143: an unresolvable shorthand is a ReferenceError,
                            // not a silently-dropped property (see the non-spread
                            // path above). Lower a normal identifier read.
                            lower_expr(ctx, &ast::Expr::Ident(ident.clone()))?
                        };
                        ops.push(SpreadOp::Set {
                            key: Expr::String(name),
                            value,
                            infer_name: false,
                        });
                    }
                    ast::Prop::Method(method) => {
                        ctx.object_super_home_stack.push(param_id);
                        let lowered_method = lower_method_prop(ctx, method);
                        ctx.object_super_home_stack.pop();
                        let Some((mkey, value_expr)) = lowered_method? else {
                            continue;
                        };
                        // A method is a data property of the literal
                        // (`CreateDataPropertyOrThrow`); its value reads its
                        // call receiver, so nothing is patched afterwards.
                        ops.push(match mkey {
                            MethodKeyKind::Static(k) => SpreadOp::Set {
                                key: Expr::String(k),
                                value: value_expr,
                                infer_name: false,
                            },
                            MethodKeyKind::Computed(ke) => {
                                computed_names_value = true;
                                SpreadOp::Set {
                                    key: ke,
                                    value: value_expr,
                                    infer_name: true,
                                }
                            }
                        });
                    }
                    // Object-literal getters/setters (#2442): lower to a
                    // `js_object_define_accessor` op at this source position.
                    ast::Prop::Getter(getter) => {
                        ctx.object_super_home_stack.push(param_id);
                        let lowered_getter = lower_accessor_prop(
                            ctx,
                            &getter.key,
                            getter.span(),
                            None,
                            getter.function.body.as_ref(),
                        );
                        ctx.object_super_home_stack.pop();
                        if let Some((gkey, closure)) = lowered_getter? {
                            ops.push(SpreadOp::DefineAccessor {
                                key: accessor_key_expr(gkey),
                                getter: closure,
                                setter: Expr::Undefined,
                            });
                        }
                    }
                    ast::Prop::Setter(setter) => {
                        ctx.object_super_home_stack.push(param_id);
                        let lowered_setter = lower_accessor_prop(
                            ctx,
                            &setter.key,
                            setter.span(),
                            setter.function.params.first().map(|param| &param.pat),
                            setter.function.body.as_ref(),
                        );
                        ctx.object_super_home_stack.pop();
                        if let Some((skey, closure)) = lowered_setter? {
                            ops.push(SpreadOp::DefineAccessor {
                                key: accessor_key_expr(skey),
                                getter: Expr::Undefined,
                                setter: closure,
                            });
                        }
                    }
                    _ => {}
                },
            }
        }

        // A static-key, no-spread method literal does not need the synthetic
        // IIFE once all of its lowered values are independent of the hidden
        // home-object parameter. Emit a normal `Expr::Object` instead: codegen
        // allocates its final shape once and fills slots by index, preserving
        // source evaluation order without allocating/calling a closure merely
        // to mutate `{}` one property at a time.
        //
        // Methods containing `super` capture `param_id` as their home object.
        // Those fail closed and retain the IIFE, as do computed keys, spreads,
        // accessors, prototype setters, and any other source-ordered op. A
        // method that observes `this` is an ordinary value here: it reads its
        // call receiver.
        let value_is_home_independent = |value: &Expr| {
            let mut refs = Vec::new();
            let mut visited_closures = std::collections::HashSet::new();
            collect_local_refs_expr(value, &mut refs, &mut visited_closures);
            !refs.contains(&param_id)
        };
        let can_emit_static_object = !prefer_exported_method_shape_seed
            && has_method
            && !has_spread
            && !has_accessor
            && !has_computed
            && !has_proto_setter
            && ops.iter().all(|op| match op {
                SpreadOp::Set {
                    key: Expr::String(_),
                    value,
                    infer_name: false,
                } => value_is_home_independent(value),
                _ => false,
            });
        if can_emit_static_object {
            let props = ops
                .into_iter()
                .map(|op| match op {
                    SpreadOp::Set {
                        key: Expr::String(key),
                        value,
                        infer_name: false,
                    } => (key, value),
                    _ => unreachable!("static object admission checked every op"),
                })
                .collect();
            ctx.exit_scope(scope_mark);
            return Ok(Expr::object_literal(props));
        }

        // Static data definitions and spreads already have a source-ordered
        // HIR builder. No hidden home object is needed, so allocating and
        // calling an IIFE merely to build the fresh literal is redundant.
        // Check every op: computed definitions that name their value,
        // accessors and prototype setters retain the complete builder above,
        // as does a literal that suspends: `ObjectSpread` is one expression,
        // so a hoisted `yield`/`await` would run before its earlier parts.
        // A computed data definition is a `Computed` part: its key is
        // evaluated and converted (ToPropertyKey) before its value.
        let can_emit_spread_object = has_spread
            && !computed_names_value
            && !super::expr_assign::suspends(obj)
            && ops.iter().all(|op| match op {
                SpreadOp::Set {
                    key: Expr::String(_),
                    value,
                    infer_name: false,
                } => value_is_home_independent(value),
                SpreadOp::Set {
                    key,
                    value,
                    infer_name: true,
                } => value_is_home_independent(key) && value_is_home_independent(value),
                SpreadOp::Assign { src } => value_is_home_independent(src),
                _ => false,
            });
        if can_emit_spread_object {
            let parts = ops
                .into_iter()
                .map(|op| match op {
                    SpreadOp::Set {
                        key: Expr::String(key),
                        value,
                        infer_name: false,
                    } => crate::ir::ObjectPart::Define(key, value),
                    SpreadOp::Set {
                        key,
                        value,
                        infer_name: true,
                    } => crate::ir::ObjectPart::Computed {
                        key: Box::new(key),
                        value,
                    },
                    SpreadOp::Assign { src } => crate::ir::ObjectPart::Spread(src),
                    _ => unreachable!("spread builder admission checked every op"),
                })
                .collect();
            ctx.exit_scope(scope_mark);
            return Ok(Expr::ObjectSpread { parts });
        }

        // Imported-object capabilities need a producer-authoritative non-zero
        // class and stable slot order. Keep directly exported, static-key
        // method literals in the source-ordered IIFE, but seed it with a
        // shape-only anonymous class instead of `{}`. This composes with the
        // direct-object optimization above: non-exported literals still skip
        // the IIFE, while exported literals retain the metadata required by a
        // consumer's guarded direct call.
        let static_shape_seed = if prefer_exported_method_shape_seed
            && !has_spread
            && !has_accessor
            && !has_computed
            && !has_proto_setter
        {
            let mut names = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let mut eligible = true;
            for op in &ops {
                let name = match op {
                    SpreadOp::Set {
                        key: Expr::String(name),
                        infer_name: false,
                        ..
                    } => name,
                    _ => {
                        eligible = false;
                        break;
                    }
                };
                if seen.insert(name.clone()) {
                    names.push(name.clone());
                }
            }
            eligible.then(|| {
                let fields: Vec<(String, Type)> =
                    names.iter().map(|name| (name.clone(), Type::Any)).collect();
                let class_name = ctx.synthesize_anon_shape_class(&fields, obj.span.lo.0);
                Expr::New {
                    byte_end: 0,
                    class_name,
                    args: names.iter().map(|_| Expr::Undefined).collect(),
                    type_args: Vec::new(),
                    byte_offset: obj.span.lo.0,
                    cap_args_appended: 0,
                }
            })
        } else {
            None
        };

        // Pass 2: build the IIFE wrapper. `__o` starts as the exported stable
        // shape seed when eligible, otherwise as an empty object, and each op
        // mutates it in source order.
        let extern_call = |name: &str, args: Vec<Expr>| Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: name.to_string(),
                param_types: Vec::new(),
                return_type: Type::Any,
            }),
            args,
            type_args: Vec::new(),
            byte_offset: obj.span.lo.0,
            callee_text: None,
        };
        let mut body: Vec<Stmt> = Vec::with_capacity(ops.len() * 4 + 1);
        let mut inner_local_ids = vec![param_id];
        for op in ops {
            match op {
                SpreadOp::Set {
                    key,
                    value,
                    infer_name,
                } => {
                    if infer_name {
                        let key_name = format!("__perry_obj_iife_key_{}", body.len());
                        let key_id = ctx.define_local(key_name.clone(), Type::Any);
                        inner_local_ids.push(key_id);
                        body.push(Stmt::Let {
                            lexical: false,
                            byte_offset: 0, /*HPOS*/
                            id: key_id,
                            name: key_name,
                            ty: Type::Any,
                            mutable: false,
                            init: Some(key),
                        });
                        let prop_key_name = format!("__perry_obj_iife_prop_key_{}", body.len());
                        let prop_key_id = ctx.define_local(prop_key_name.clone(), Type::Any);
                        inner_local_ids.push(prop_key_id);
                        body.push(Stmt::Let {
                            lexical: false,
                            byte_offset: 0, /*HPOS*/
                            id: prop_key_id,
                            name: prop_key_name,
                            ty: Type::Any,
                            mutable: false,
                            init: Some(extern_call(
                                "js_object_literal_to_property_key",
                                vec![Expr::LocalGet(key_id)],
                            )),
                        });
                        let value_name = format!("__perry_obj_iife_value_{}", body.len());
                        let value_id = ctx.define_local(value_name.clone(), Type::Any);
                        inner_local_ids.push(value_id);
                        body.push(Stmt::Let {
                            lexical: false,
                            byte_offset: 0, /*HPOS*/
                            id: value_id,
                            name: value_name,
                            ty: Type::Any,
                            mutable: false,
                            init: Some(value),
                        });
                        body.push(Stmt::Expr(extern_call(
                            "js_object_literal_set_computed",
                            vec![
                                Expr::LocalGet(param_id),
                                Expr::LocalGet(prop_key_id),
                                Expr::LocalGet(value_id),
                            ],
                        )));
                        body.push(Stmt::Expr(extern_call(
                            "js_object_literal_infer_computed_function_name",
                            vec![Expr::LocalGet(prop_key_id), Expr::LocalGet(value_id)],
                        )));
                    } else {
                        // A literal property is a definition
                        // (CreateDataPropertyOrThrow), not an assignment: an
                        // `Object.prototype` accessor for the key must not
                        // run. The value is bound first so the operands of
                        // the call are locals, as in the computed arm above.
                        let value_name = format!("__perry_obj_iife_value_{}", body.len());
                        let value_id = ctx.define_local(value_name.clone(), Type::Any);
                        inner_local_ids.push(value_id);
                        body.push(Stmt::Let {
                            lexical: false,
                            byte_offset: 0, /*HPOS*/
                            id: value_id,
                            name: value_name,
                            ty: Type::Any,
                            mutable: false,
                            init: Some(value),
                        });
                        body.push(Stmt::Expr(extern_call(
                            "js_object_literal_define",
                            vec![Expr::LocalGet(param_id), key, Expr::LocalGet(value_id)],
                        )));
                    }
                }
                SpreadOp::DefineAccessor {
                    key,
                    getter,
                    setter,
                } => {
                    body.push(Stmt::Expr(extern_call(
                        "js_object_define_accessor",
                        vec![Expr::LocalGet(param_id), key, getter, setter],
                    )));
                }
                SpreadOp::SetPrototype { value } => {
                    body.push(Stmt::Expr(extern_call(
                        "js_object_literal_set_prototype",
                        vec![Expr::LocalGet(param_id), value],
                    )));
                }
                SpreadOp::Assign { src } => {
                    // CopyDataProperties: the spread DEFINES each property.
                    body.push(Stmt::Expr(extern_call(
                        "js_object_literal_spread",
                        vec![Expr::LocalGet(param_id), src],
                    )));
                }
            }
        }
        body.push(Stmt::Return(Some(Expr::LocalGet(param_id)), obj.span.lo.0));
        ctx.exit_scope(scope_mark);

        let captures = iife_captures(ctx, &body, &inner_local_ids);
        let body_uses_this = body.iter().any(uses_this_stmt);
        let closure = Expr::Closure {
            type_params: Vec::new(),
            byte_offset: obj.span.lo.0,
            func_id: iife_func_id,
            params: vec![param],
            return_type: Type::Any,
            body,
            captures,
            mutable_captures: Vec::new(),
            captures_this: body_uses_this,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: false,
            is_async: false,
            is_generator: false,
            is_strict: ctx.current_strict,
        };
        return Ok(Expr::Call {
            byte_end: 0,
            callee: Box::new(closure),
            args: vec![static_shape_seed.unwrap_or_else(|| Expr::Object(Vec::new()))],
            type_args: vec![],
            byte_offset: obj.span.lo.0,
            callee_text: None,
        });
    }
    let mut props = Vec::new();
    // Computed keys whose value can't be folded to a string at HIR time
    // (typically symbol-typed locals like `{ [symProp]: 42 }`). Deferred
    // and emitted as statements inside an IIFE wrapper after the
    // static-key Object literal is built.
    enum PostInit {
        SetValue { key: Expr, value: Expr },
    }
    let mut computed_post_init: Vec<PostInit> = Vec::new();
    for prop in &obj.props {
        if let ast::PropOrSpread::Prop(prop) = prop {
            match prop.as_ref() {
                ast::Prop::KeyValue(kv) => match resolve_keyvalue_key(ctx, &kv.key) {
                    KeyResolution::Skip => continue,
                    KeyResolution::Static(key) => {
                        let value = lower_expr(ctx, &kv.value)?;
                        props.push((key, value));
                    }
                    KeyResolution::Dynamic(key_expr) => {
                        let value = lower_expr(ctx, &kv.value)?;
                        computed_post_init.push(PostInit::SetValue {
                            key: key_expr,
                            value,
                        });
                    }
                },
                ast::Prop::Shorthand(ident) => {
                    // Shorthand property: { help } → { help: help }
                    let name = ident.sym.to_string();
                    let value = if let Some(func_id) = ctx.lookup_func(&name) {
                        Expr::FuncRef(func_id)
                    } else if let Some(local_id) = ctx.lookup_local(&name) {
                        Expr::LocalGet(local_id)
                    } else if let Some(orig_name) = ctx.lookup_imported_func(&name) {
                        // Imported binding used as a shorthand property — resolve
                        // to its `ExternFuncRef` value instead of dropping it.
                        let (param_types, return_type) = ctx
                            .lookup_extern_func_types(orig_name)
                            .map(|(p, r)| (p.clone(), r.clone()))
                            .unwrap_or_else(|| (Vec::new(), Type::Any));
                        Expr::ExternFuncRef {
                            name: orig_name.to_string(),
                            param_types,
                            return_type,
                        }
                    } else if ctx.lookup_class(&name).is_some() {
                        class_binding_read(ctx, &name, ident.span.lo.0)
                    } else if ctx.lookup_native_module(&name).is_some() {
                        // #5242: native-module-bound shorthand (`{ relative }` from
                        // `import { relative } from 'path'`). Resolve to the builtin
                        // value instead of dropping the property.
                        super::lower_expr::native_module_binding_value(ctx, &name, ident.span.lo.0)
                    } else if let Some(value) = builtin_global_value_expr(ctx, &name) {
                        value
                    } else {
                        // #6143: an unresolvable shorthand (`{ undeclaredName }`) is
                        // a ReferenceError, not a silently-dropped property. Lower a
                        // normal identifier read, which throws for a truly-undeclared
                        // name (and reads a sloppy implicit global if one exists).
                        lower_expr(ctx, &ast::Expr::Ident(ident.clone()))?
                    };
                    props.push((name, value));
                }
                ast::Prop::Method(method) => {
                    // Inline method: `{ help(): string { ... } }`, a
                    // dynamic-`this` value shared with the spread path via
                    // `lower_method_prop`. A computed key is set post-init.
                    let Some((method_key, value_expr)) = lower_method_prop(ctx, method)? else {
                        continue;
                    };
                    match method_key {
                        MethodKeyKind::Static(key_str) => {
                            props.push((key_str, value_expr));
                        }
                        MethodKeyKind::Computed(key_expr) => {
                            computed_post_init.push(PostInit::SetValue {
                                key: key_expr,
                                value: value_expr,
                            });
                        }
                    }
                }
                // Getters/setters are handled by the source-ordered IIFE
                // path above (`has_accessor`), so they never reach here.
                _ => {}
            }
        }
    }
    // No computed-key post-init: emit a plain object literal.
    if computed_post_init.is_empty() {
        return Ok(Expr::object_literal(props));
    }
    // Has computed keys: synthesize an IIFE wrapper that builds the
    // object with static props, then runs IndexSet for each computed
    // key, then applies literal-specific symbol-function name inference,
    // then returns the object. Keeping storage on IndexSet preserves the
    // existing string/number/symbol dispatch while avoiding name inference
    // for later `obj[sym] = fn` assignments.
    //
    // Lowered shape:
    //   ((__o) => {
    //       __o[k1] = v1;
    //       __o[k2] = v2;
    //       return __o;
    //   })({ static_props })
    let iife_func_id = ctx.fresh_func();
    let scope_mark = ctx.enter_scope();
    let param_id = ctx.define_local("__perry_obj_iife".to_string(), Type::Any);
    let param = Param {
        byte_offset: obj.span.lo.0,
        id: param_id,
        name: "__perry_obj_iife".to_string(),
        ty: Type::Any,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        arguments_object: None,
    };
    let mut body: Vec<Stmt> = Vec::with_capacity(computed_post_init.len() * 4 + 1);
    let mut inner_local_ids = vec![param_id];
    let extern_call = |name: &str, args: Vec<Expr>| Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: name.to_string(),
            param_types: Vec::new(),
            return_type: Type::Any,
        }),
        args,
        type_args: Vec::new(),
        byte_offset: obj.span.lo.0,
        callee_text: None,
    };
    for init in computed_post_init {
        match init {
            PostInit::SetValue { key, value } => {
                let key_name = format!("__perry_obj_iife_key_{}", body.len());
                let key_id = ctx.define_local(key_name.clone(), Type::Any);
                inner_local_ids.push(key_id);
                body.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id: key_id,
                    name: key_name,
                    ty: Type::Any,
                    mutable: false,
                    init: Some(key),
                });
                let prop_key_name = format!("__perry_obj_iife_prop_key_{}", body.len());
                let prop_key_id = ctx.define_local(prop_key_name.clone(), Type::Any);
                inner_local_ids.push(prop_key_id);
                body.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id: prop_key_id,
                    name: prop_key_name,
                    ty: Type::Any,
                    mutable: false,
                    init: Some(extern_call(
                        "js_object_literal_to_property_key",
                        vec![Expr::LocalGet(key_id)],
                    )),
                });
                let value_name = format!("__perry_obj_iife_value_{}", body.len());
                let value_id = ctx.define_local(value_name.clone(), Type::Any);
                inner_local_ids.push(value_id);
                body.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id: value_id,
                    name: value_name,
                    ty: Type::Any,
                    mutable: false,
                    init: Some(value),
                });
                body.push(Stmt::Expr(extern_call(
                    "js_object_literal_set_computed",
                    vec![
                        Expr::LocalGet(param_id),
                        Expr::LocalGet(prop_key_id),
                        Expr::LocalGet(value_id),
                    ],
                )));
                body.push(Stmt::Expr(extern_call(
                    "js_object_literal_infer_computed_function_name",
                    vec![Expr::LocalGet(prop_key_id), Expr::LocalGet(value_id)],
                )));
            }
        }
    }
    body.push(Stmt::Return(Some(Expr::LocalGet(param_id)), obj.span.lo.0));
    ctx.exit_scope(scope_mark);
    let captures = iife_captures(ctx, &body, &inner_local_ids);
    // Refs #488 drizzle-sqlite: when a computed-key object literal
    // contains `[this.X]: ...` (drizzle's `{ [this.tableName]: true }`
    // shape from SQLiteSelectQueryBuilderBase ctor), the IIFE wrapper's
    // body must lexically capture `this` from the enclosing scope —
    // otherwise `this` inside the body resolves to undefined and the
    // key expression throws `Cannot read properties of undefined`.
    // Conservatively scan the deferred body for any `this` references
    // and set `captures_this` accordingly. Setting unconditionally is
    // also correctness-safe but adds a small per-call cost for the
    // common non-this-key cases; the scan keeps the existing fast path.
    let body_uses_this = body.iter().any(uses_this_stmt);
    let static_obj = Expr::object_literal(props);
    let closure = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: obj.span.lo.0,
        func_id: iife_func_id,
        params: vec![param],
        return_type: Type::Any,
        body,
        captures,
        mutable_captures: Vec::new(),
        captures_this: body_uses_this,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: false,
        is_async: false,
        is_generator: false,
        is_strict: ctx.current_strict,
    };
    Ok(Expr::Call {
        byte_end: 0,
        callee: Box::new(closure),
        args: vec![static_obj],
        type_args: vec![],
        byte_offset: obj.span.lo.0,
        callee_text: None,
    })
}

/// The captures of an object-literal IIFE wrapper whose scope is popped:
/// the locals its body references that are bindings of the enclosing scope
/// (as `compute_closure_captures` takes them for any closure), never one of
/// its own temporaries. A function value inside the literal references its
/// own parameters and locals; they are that function's bindings, not free
/// in the wrapper.
fn iife_captures(ctx: &LoweringContext, body: &[Stmt], inner: &[LocalId]) -> Vec<LocalId> {
    let mut all_refs = Vec::new();
    let mut visited_closures = std::collections::HashSet::new();
    for stmt in body {
        collect_local_refs_stmt(stmt, &mut all_refs, &mut visited_closures);
    }
    let outer = ctx.locals.id_set();
    let mut captures: Vec<LocalId> = all_refs
        .into_iter()
        .filter(|id| outer.contains(id) && !inner.contains(id))
        .collect();
    captures.sort();
    captures.dedup();
    ctx.filter_module_level_captures(captures)
}
