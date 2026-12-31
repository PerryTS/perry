//! Small AST→HIR lowering arms extracted from `lower::lower_expr`.
//!
//! Tier 2.3 of the compiler-improvement plan, v0.5.337 (pilot scope).
//! `lower_expr` was a 6,687-line single-`match` function that handled
//! 32 AST variant categories. This module extracts the smallest,
//! self-contained variants — `Cond`, `Await`, `SuperProp`, `Update`,
//! `Tpl`, `Seq`, `MetaProp`, `Yield` — into focused free functions.
//! Each helper takes `&mut LoweringContext` and the SWC AST node, and
//! returns the same `Result<Expr>` that `lower_expr`'s arm did.
//!
//! The match arms in `lower_expr` collapse to one-line delegations.
//! Pattern is the same as Tier 2.1 (compile.rs split) and Tier 2.2
//! (ui_styling extracted from lower_call.rs): `pub(super)` helpers,
//! recursion goes through `super::lower_expr`.
//!
//! **Why these eight specifically**: each arm is well-bounded (10-65
//! LOC), uses only public methods on `LoweringContext`, and doesn't
//! introduce nested helper fns of its own. They're also low-traffic in
//! recent CLAUDE.md history — touching them rarely produces merge
//! conflicts. The bigger arms (`Call` 3986, `Object` 479, `New` 393,
//! `Member` 405, `Assign` 312) are followups: they'd benefit more from
//! extraction in absolute LOC, but each carries its own helper fns and
//! cross-references that need careful coordination.

use anyhow::{Result, anyhow};
use swc_ecma_ast as ast;

use crate::ir::{BinaryOp, Expr, UpdateOp};
use crate::lower::expr_assign::throw_type_error_const_assignment;
use crate::lower_patterns::unescape_template;

use super::{LoweringContext, lower_expr};

pub(super) fn lower_cond(ctx: &mut LoweringContext, cond: &ast::CondExpr) -> Result<Expr> {
    // A conditional in callee position — `(c ? a : JSON.parse)(x)` — is itself
    // the callee; its branches are values, not the immediate callee member, so
    // `lowering_call_callee` must not leak into them. Left set, the member-tail
    // reroute-undo collapses a builtin-namespace member in a branch
    // (`JSON.parse`) to the value-less intrinsic form, which lowers to
    // `undefined` → the result throws "value is not a function" when called.
    // See `arm_bin.rs` for the full rationale; a nested *call* branch re-sets
    // the flag for its own callee, so direct intrinsic calls are unaffected.
    let prev_call_callee = ctx.lowering_call_callee;
    ctx.lowering_call_callee = false;
    let condition = lower_expr(ctx, &cond.test);
    let then_expr = lower_expr(ctx, &cond.cons);
    let else_expr = lower_expr(ctx, &cond.alt);
    ctx.lowering_call_callee = prev_call_callee;
    Ok(Expr::Conditional {
        byte_offset: cond.span.lo.0,
        condition: Box::new(condition?),
        then_expr: Box::new(then_expr?),
        else_expr: Box::new(else_expr?),
    })
}

pub(super) fn lower_await(ctx: &mut LoweringContext, await_expr: &ast::AwaitExpr) -> Result<Expr> {
    let inner = Box::new(lower_expr(ctx, &await_expr.arg)?);
    Ok(Expr::Await(inner, await_expr.span.lo.0))
}

pub(super) fn lower_super_prop(
    ctx: &mut LoweringContext,
    super_prop: &ast::SuperPropExpr,
) -> Result<Expr> {
    // `super.<prop>` as a value (NOT followed by a call). Call-form
    // `super.method(...)` is detected in lower_call.rs and routed through
    // SuperMethodCall before this function ever runs, so we only land
    // here for value-form reads like `super._next` (rxjs's
    // OperatorSubscriber), `super.value` (NestJS adapter chains), etc.
    //
    // Ident form (`super.foo`) routes through Expr::SuperPropertyGet so
    // codegen can do an explicit parent-class vtable lookup (issue
    // #774); strict JS resolves through the parent prototype.
    //
    // Computed form (`super[expr]`) is kept on the `this[expr]`
    // fallback — computed super needs a runtime dispatch
    // that's out of scope for #774 (the dominant PR #754 rxjs /
    // NestJS patterns are all ident-form method calls, which go
    // through SuperMethodCall anyway).
    match &super_prop.prop {
        ast::SuperProp::Ident(ident) => {
            if let Some(home_id) = ctx.object_super_home_stack.last().copied() {
                Ok(Expr::ObjectSuperPropertyGet {
                    home: Box::new(Expr::LocalGet(home_id)),
                    key: Box::new(Expr::String(ident.sym.to_string())),
                    receiver: Box::new(Expr::This),
                })
            } else {
                Ok(Expr::SuperPropertyGet {
                    property: ident.sym.to_string(),
                })
            }
        }
        ast::SuperProp::Computed(computed) => {
            if let Some(home_id) = ctx.object_super_home_stack.last().copied() {
                let index = Box::new(lower_expr(ctx, &computed.expr)?);
                Ok(Expr::ObjectSuperPropertyGet {
                    home: Box::new(Expr::LocalGet(home_id)),
                    key: index,
                    receiver: Box::new(Expr::This),
                })
            } else if let Some(key) = match computed.expr.as_ref() {
                ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str().map(|s| s.to_string()),
                ast::Expr::Lit(ast::Lit::Num(n))
                    if n.value.is_finite()
                        && n.value.fract() == 0.0
                        // Outside the safe-integer range, formatting an exact
                        // f64 integer through i64 is not ECMAScript Number::
                        // toString (for example 2^63 becomes the property key
                        // "9223372036854776000"). Let runtime ToPropertyKey
                        // perform the shortest-decimal conversion instead.
                        && n.value.abs() <= 9_007_199_254_740_991.0 =>
                {
                    Some(if n.value == 0.0 {
                        "0".to_string()
                    } else {
                        (n.value as i64).to_string()
                    })
                }
                _ => None,
            } {
                // `super['fromA']` in a CLASS method with a string-literal key:
                // route through the same parent-prototype-chain lookup as the
                // ident form `super.fromA` (Expr::SuperPropertyGet). The previous
                // `this[index]` fallback read the property off the CHILD instance,
                // shadowing the parent value (test262
                // super/prop-expr-cls-val{,-from-arrow}). A truly dynamic computed
                // key (not a literal) still falls back below.
                Ok(Expr::SuperPropertyGet { property: key })
            } else if let Some(home) = class_super_home(ctx) {
                // A dynamic key is still a SuperProperty reference: the
                // lookup starts at the home object's prototype, the receiver
                // is the current `this` (same reference as the call form).
                Ok(Expr::ObjectSuperPropertyGet {
                    home: Box::new(home),
                    key: Box::new(lower_expr(ctx, &computed.expr)?),
                    receiver: Box::new(Expr::This),
                })
            } else {
                let index = Box::new(lower_expr(ctx, &computed.expr)?);
                Ok(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: crate::lower::super_member_token(super_prop),
                    byte_end: 0,
                    object: Box::new(Expr::This),
                    index,
                })
            }
        }
    }
}

/// The [[HomeObject]] of the class member being lowered, of the evaluation of
/// the class that runs: `this` in a static element (ECMA-262 15.7.10), the
/// `prototype` of the class otherwise. `super[key]` looks `key` up on that
/// home's prototype. `None` outside a class body.
pub(super) fn class_super_home(ctx: &LoweringContext) -> Option<Expr> {
    let class_name = ctx.current_class.clone()?;
    Some(if ctx.current_class_member_is_static {
        Expr::This
    } else {
        Expr::ClassMethodHome {
            class_name,
            is_static: false,
        }
    })
}

/// The home object of a `super` property here: the binding of the enclosing
/// member, or else [`class_super_home`].
pub(super) fn super_home(ctx: &LoweringContext) -> Option<Expr> {
    match ctx.object_super_home_stack.last() {
        Some(id) => Some(Expr::LocalGet(*id)),
        None => class_super_home(ctx),
    }
}

pub(super) fn lower_update(ctx: &mut LoweringContext, update: &ast::UpdateExpr) -> Result<Expr> {
    // Handle ++x, x++, --x, x--
    let binary_op = match update.op {
        ast::UpdateOp::PlusPlus => BinaryOp::Add,
        ast::UpdateOp::MinusMinus => BinaryOp::Sub,
    };

    // Unwrap compile-time-only wrappers: `obj.x!++` (TS non-null assertion),
    // `(obj.x)++` (parenthesized) and the TS casts (`(x as any)++`,
    // `(<any>x)++`, `(x satisfies number)++`) are all transparent to
    // update-expression lowering (#6300).
    let mut arg = update.arg.as_ref();
    loop {
        match arg {
            ast::Expr::TsNonNull(inner) => arg = inner.expr.as_ref(),
            ast::Expr::Paren(inner) => arg = inner.expr.as_ref(),
            ast::Expr::TsAs(inner) => arg = inner.expr.as_ref(),
            ast::Expr::TsTypeAssertion(inner) => arg = inner.expr.as_ref(),
            ast::Expr::TsSatisfies(inner) => arg = inner.expr.as_ref(),
            _ => break,
        }
    }

    match arg {
        // Simple identifier: x++ or ++x
        ast::Expr::Ident(ident) => {
            let name = ident.sym.to_string();
            if !ctx.active_with_envs_for_ident(&name).is_empty() {
                let read = lower_expr(ctx, arg)?;
                return super::expr_assign::read_step_store(ctx, update, read, |ctx, value| {
                    super::expr_assign::lower_ident_assignment(
                        ctx,
                        name,
                        Box::new(value),
                        update.span.lo.0,
                    )
                });
            }
            let Some(id) = ctx.lookup_local(&name) else {
                // `++x` / `x--` on a name with no lexical binding is a (sloppy)
                // global property reference: read-modify-write globalThis[x] at
                // runtime (`for (i = 0; i < n; i++)` with an undeclared `i` —
                // #3575). The helper throws the spec ReferenceError only when
                // the property is genuinely absent (`++neverDeclared` —
                // test262 prefix/postfix S11.4.4_A2.1_T2), so this still both
                // compiles and throws at the right time; `if (false) { ++x }`
                // never reaches the helper at runtime.
                let is_increment = matches!(update.op, ast::UpdateOp::PlusPlus);
                return Ok(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::ExternFuncRef {
                        name: "js_global_update".to_string(),
                        param_types: vec![
                            crate::types::Type::Any,
                            crate::types::Type::Any,
                            crate::types::Type::Any,
                        ],
                        return_type: crate::types::Type::Any,
                    }),
                    args: vec![
                        Expr::String(name),
                        Expr::Bool(is_increment),
                        Expr::Bool(update.prefix),
                    ],
                    type_args: vec![],
                    byte_offset: update.span.lo.0,
                    callee_text: None,
                });
            };
            if ctx.is_local_immutable(id) {
                // #6300: `const c = 1; c++` (and `(c as any)--`, `(c!)++`, …) is
                // a PutValue on an immutable binding →
                // `TypeError: Assignment to constant variable.` Emitting
                // `Expr::Update` here silently mutated the `const` instead.
                //
                // The throw is NOT unconditional-first: per ES `++`/`--`
                // (13.4.2.1 / 13.4.3.1) the operand is run through
                // `ToNumeric(GetValue(lhs))` *before* `PutValue` rejects the
                // immutable binding, and that coercion is itself observable —
                // `const s = Symbol(); s++` throws "Cannot convert a Symbol
                // value to a number", not the const TypeError (a BigInt, by
                // contrast, passes ToNumeric cleanly and does get the const
                // TypeError). Sequence the same `js_to_numeric` the normal
                // update path uses in front of the throw so both orders match
                // V8.
                return Ok(Expr::Sequence(vec![
                    Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::ExternFuncRef {
                            name: "js_to_numeric".to_string(),
                            param_types: vec![crate::types::Type::Any],
                            return_type: crate::types::Type::Any,
                        }),
                        args: vec![Expr::LocalGet(id)],
                        type_args: vec![],
                        byte_offset: update.span.lo.0,
                        callee_text: None,
                    },
                    throw_type_error_const_assignment(&name, update.span.lo.0),
                ]));
            }
            let op = match update.op {
                ast::UpdateOp::PlusPlus => UpdateOp::Increment,
                ast::UpdateOp::MinusMinus => UpdateOp::Decrement,
            };
            Ok(Expr::Update {
                id,
                op,
                prefix: update.prefix,
            })
        }
        ast::Expr::SuperProp(target) => super::expr_assign::lower_super_update(ctx, update, target),
        // Member expression: this.count++ or obj.prop++ or obj[key]++
        ast::Expr::Member(member) => {
            let object = lower_expr(ctx, &member.obj)?;
            match &member.prop {
                ast::MemberProp::Ident(ident) => {
                    let property = ident.sym.to_string();
                    // Desugar: this.count++ becomes (tmp = this.count, this.count = tmp + 1, tmp)
                    // For prefix ++this.count becomes (this.count = this.count + 1, this.count)
                    // We simplify to just: this.count = this.count + 1
                    // The return value semantics are handled at codegen
                    Ok(Expr::PropertyUpdate {
                        object: Box::new(object),
                        property,
                        op: binary_op,
                        prefix: update.prefix,
                        strict: ctx.current_strict,
                        byte_offset: 0,
                        byte_end: 0,
                    })
                }
                ast::MemberProp::PrivateName(priv_name) => {
                    let private_name = format!("#{}", priv_name.name);
                    let object = crate::lower::expr_member::wrap_private_guard(
                        ctx,
                        Box::new(object),
                        &private_name,
                        crate::lower::expr_member::PRIV_OP_READ,
                    );
                    let object = crate::lower::expr_member::wrap_private_guard(
                        ctx,
                        object,
                        &private_name,
                        crate::lower::expr_member::PRIV_OP_WRITE,
                    );
                    let property =
                        crate::lower::expr_member::private_storage_property(ctx, &private_name);
                    Ok(Expr::PropertyUpdate {
                        object,
                        property,
                        op: binary_op,
                        prefix: update.prefix,
                        strict: ctx.current_strict,
                        byte_offset: 0,
                        byte_end: 0,
                    })
                }
                ast::MemberProp::Computed(comp) => {
                    // Computed property: obj[key]++
                    let index = lower_expr(ctx, &comp.expr)?;
                    Ok(Expr::IndexUpdate {
                        object: Box::new(object),
                        index: Box::new(index),
                        op: binary_op,
                        prefix: update.prefix,
                        strict: ctx.current_strict,
                        element_offset: update.span.lo.0,
                        byte_offset: update.span.lo.0,
                        byte_end: 0,
                    })
                }
            }
        }
        _ => Err(anyhow!(
            "Update expression only supports identifiers and member expressions"
        )),
    }
}

pub(super) fn lower_tpl(ctx: &mut LoweringContext, tpl: &ast::Tpl) -> Result<Expr> {
    // Template literal: `Hello, ${name}!`
    // quasis = ["Hello, ", "!"], exprs = [name]
    // We desugar this to string concatenation.
    if tpl.quasis.is_empty() {
        return Ok(Expr::String(String::new()));
    }

    // Start with the first quasi — but only when it's non-empty. Every
    // *interior* quasi already skips itself below (`if !quasi_str.is_empty()`)
    // — the leading one just never got the same guard, so `` `${x}...` `` (a
    // template that OPENS on a substitution, the common case) unconditionally
    // seeded the chain with `Expr::String("")`. That part survives HIR/codegen
    // all the way to `js_string_concat_chain` as a real, always-empty entry: a
    // wasted classification slot (tag decode + three `StringHeader` field
    // loads for zero contributed bytes) on every single evaluation, and for a
    // template with only one substitution and no other literal text
    // (`` `${x}` ``) it also defeated the 3-part minimum for the n-way
    // concat-chain fold, forcing the pairwise `js_string_concat_box` path to
    // concatenate a literal empty string for no reason. Seed with `None`
    // instead and only fall back to `Expr::String("")` once we know the whole
    // template turned out to have no substitutions at all (`` ` ` ``).
    let first_raw = tpl.quasis.first().map(|q| q.raw.as_ref()).unwrap_or("");
    let mut result: Option<Expr> = if first_raw.is_empty() {
        None
    } else {
        Some(Expr::String(unescape_template(first_raw)))
    };

    // Interleave expressions and remaining quasis
    for (i, expr) in tpl.exprs.iter().enumerate() {
        let lowered = lower_expr(ctx, expr)?;
        // #6078: template substitutions use ToString, NOT the `+` operator's
        // ToPrimitive(default) hint. `+` with a string operand coerces the other
        // side valueOf-first, so `` `${obj}` `` (obj with both valueOf+toString)
        // disagreed with `String(obj)`. The template coercion is string-hint
        // and also rejects Symbols (#10609), unlike explicit `String(symbol)`.
        let coerced = Expr::TemplateStringCoerce(Box::new(lowered));
        result = Some(match result.take() {
            None => coerced,
            Some(prev) => Expr::Binary {
                byte_offset: tpl.span.lo.0,
                op: BinaryOp::Add,
                left: Box::new(prev),
                right: Box::new(coerced),
            },
        });

        // Add the next quasi (if it's non-empty)
        if let Some(quasi) = tpl.quasis.get(i + 1) {
            let quasi_str: &str = quasi.raw.as_ref();
            if !quasi_str.is_empty() {
                result = Some(Expr::Binary {
                    byte_offset: tpl.span.lo.0,
                    op: BinaryOp::Add,
                    left: Box::new(result.take().expect("substitution just set result")),
                    right: Box::new(Expr::String(unescape_template(quasi_str))),
                });
            }
        }
    }

    Ok(result.unwrap_or_else(|| Expr::String(String::new())))
}

/// `super(..)` is lowered to the call and a read of `this`, its value. Drop
/// the read where nothing uses the value.
pub(crate) fn drop_super_value(expr: &mut Expr) {
    let Expr::Sequence(steps) = expr else {
        return;
    };
    if matches!(
        steps.as_slice(),
        [Expr::SuperCall(_, _) | Expr::SuperCallSpread(_), Expr::This]
    ) {
        *expr = steps.swap_remove(0);
    }
}

pub(super) fn lower_seq(ctx: &mut LoweringContext, seq: &ast::SeqExpr) -> Result<Expr> {
    // Comma operator: evaluate all expressions left-to-right, return
    // the last value. e.g., `(a++, b++, c)` evaluates a++, then b++,
    // then returns c. All sub-exprs run for side effects (the for-loop
    // update slot uses this when chaining `it3--, i++`).
    // A comma sequence in callee position — `(a, JSON.parse)(x)` — is itself
    // the callee; its elements are values, not the immediate callee member, so
    // `lowering_call_callee` must not leak into them (else a builtin-namespace
    // member collapses to the value-less intrinsic form → `undefined` → "value
    // is not a function" when called). See `arm_bin.rs` for the full rationale.
    let prev_call_callee = ctx.lowering_call_callee;
    ctx.lowering_call_callee = false;
    let lowered: Result<Vec<Expr>> = seq.exprs.iter().map(|e| lower_expr(ctx, e)).collect();
    ctx.lowering_call_callee = prev_call_callee;
    let mut exprs = lowered?;
    if exprs.len() == 1 {
        Ok(exprs.pop().unwrap())
    } else {
        // `super(a), this.x = a`: only the last value is read.
        if let Some((_, unused)) = exprs.split_last_mut() {
            unused.iter_mut().for_each(drop_super_value);
        }
        Ok(Expr::Sequence(exprs))
    }
}

pub(super) fn lower_meta_prop(
    ctx: &mut LoweringContext,
    meta_prop: &ast::MetaPropExpr,
) -> Result<Expr> {
    // import.meta / new.target. Property access on either (e.g.
    // `import.meta.url`) is intercepted at the Member expression arm
    // (`expr_member::lower_member`) and folded directly to a literal —
    // the Object synthesis below is the fallback for the rare bare
    // `import.meta` use (spread, destructure, JSON.stringify, etc.).
    match meta_prop.kind {
        ast::MetaPropKind::ImportMeta => {
            #[cfg(feature = "native-frontend-host")]
            if crate::NATIVE_FRONTEND_HOST {
                return Ok(super::native_compiled_module::import_meta());
            }
            // Bare `import.meta` reference. Property access goes through
            // the Member arm and folds to a literal directly; a use of the
            // value as an object (spread / destructure / `Object.keys` /
            // passed to a function) reads the module's one object.
            Ok(import_meta_object_value(ctx, meta_prop.span.lo.0))
        }
        ast::MetaPropKind::NewTarget => {
            // `new.target` always lowers to the runtime meta-property read
            // (#2768). Codegen resolves it to the active constructor's leaf
            // class ref: for an inlined `new C()` via a `new_target_stack`
            // slot holding `C`'s class ref, and for dynamic dispatch
            // (`Reflect.construct`, imported classes) via the `js_new_target_*`
            // cell the construct path sets. The previous in-constructor
            // approximation hardcoded `{ name: <enclosing-class> }`, which made
            // `new.target` the class whose BODY runs (a base class via super())
            // rather than the actual constructed class, and broke
            // `new.target === C` identity (a fresh object never equals the
            // class ref). `ctx.in_constructor_class` is no longer consulted
            // here.
            //
            // Member reads (`new.target.x`, `new.target?.x`, `new.target[k]`)
            // must reach this arm through the generic member and optional-chain
            // lowerings rather than a spelling-specific fold: that is what keeps
            // the `?.` nullish guard (new.target is `undefined` in a plain call)
            // and the field-initializer rule below (#449).
            //
            // ES2025 §15.7.10: class field initializers are invoked with
            // [[Call]] (not [[Construct]]), so [[NewTarget]] is `undefined`
            // throughout the initializer, including inside arrow functions
            // (which inherit it lexically) and direct eval bodies
            // (which share the calling context's new.target binding).
            if ctx.in_class_field_init {
                return Ok(Expr::Undefined);
            }
            Ok(Expr::NewTarget)
        }
    }
}

/// Reuse one module-owned loader for first-class `import.meta.require` reads.
/// Its initializer is prepended after lowering has discovered every use.
pub(crate) fn import_meta_require_value(ctx: &mut LoweringContext, byte_offset: u32) -> Expr {
    let id = match ctx.import_meta_require_local {
        Some((id, _)) => id,
        None => {
            let id = ctx.next_local_id;
            ctx.next_local_id += 1;
            ctx.import_meta_require_local = Some((id, byte_offset));
            id
        }
    };
    Expr::LocalGet(id)
}

/// The module's one `import.meta` object (ECMA-262 13.3.12.1: created once
/// per module, so every evaluation of `import.meta` is the same object). Its
/// initializer (`import_meta_object_init`) is prepended to the module body.
pub(crate) fn import_meta_object_value(ctx: &mut LoweringContext, byte_offset: u32) -> Expr {
    let id = match ctx.import_meta_object_local {
        Some((id, _)) => id,
        None => {
            // The object holds the module's `require` loader: create it first.
            import_meta_require_value(ctx, byte_offset);
            let id = ctx.next_local_id;
            ctx.next_local_id += 1;
            ctx.import_meta_object_local = Some((id, byte_offset));
            id
        }
    };
    Expr::LocalGet(id)
}

/// Node's `import.meta`: a null-prototype object whose own enumerable data
/// properties are `dirname`, `filename`, `main`, `resolve` and `url`, in
/// that order (`Object.keys(import.meta)` on Node 24+). Perry's Bun-style
/// `require` loader (`import.meta.require`, `const { require } =
/// import.meta`) stays an own property but is not enumerable, so the keys a
/// program enumerates are Node's. Bun's `dir`, `file` and `path` are the same,
/// where the program has them (Bun keeps them on the prototype).
pub(crate) fn import_meta_object_init(
    ctx: &LoweringContext,
    require_local: crate::types::LocalId,
    byte_offset: u32,
) -> Expr {
    let (url, dirname, filename) = import_meta_paths(ctx);
    let data = |value: Expr, enumerable: bool| {
        Expr::Object(vec![
            ("value".to_string(), value),
            ("writable".to_string(), Expr::Bool(true)),
            ("enumerable".to_string(), Expr::Bool(enumerable)),
            ("configurable".to_string(), Expr::Bool(true)),
        ])
    };
    let bun_names = super::import_meta_bun_names::entries(&dirname, &filename);
    let mut properties = vec![
        ("dirname".to_string(), data(Expr::String(dirname), true)),
        ("filename".to_string(), data(Expr::String(filename), true)),
        (
            "main".to_string(),
            data(Expr::Bool(ctx.is_entry_module), true),
        ),
        (
            "resolve".to_string(),
            data(import_meta_resolve_value(ctx, byte_offset), true),
        ),
        ("url".to_string(), data(Expr::String(url), true)),
        (
            "require".to_string(),
            data(Expr::LocalGet(require_local), false),
        ),
    ];
    properties.extend(
        bun_names
            .into_iter()
            .map(|(name, value)| (name.to_string(), data(Expr::String(value), false))),
    );
    Expr::ObjectCreate(
        Box::new(Expr::Null),
        Some(Box::new(Expr::Object(properties))),
    )
}

pub(crate) fn import_meta_resolve_value(ctx: &LoweringContext, byte_offset: u32) -> Expr {
    Expr::NativeMethodCall {
        byte_offset,
        module: "__perry_runtime".into(),
        class_name: None,
        object: None,
        method: "importMetaResolveValue".into(),
        args: vec![Expr::String(ctx.baked_source_path().into_owned())],
    }
}

/// Issue #444: compute the `(url, dirname, filename)` triplet exposed via
/// `import.meta`. Mirrors Node 20+ semantics — `url` is `file://<path>`,
/// `filename` is the absolute file path, `dirname` is its parent directory.
/// Used by both bare-object synthesis and the member-access fast path.
pub(crate) fn import_meta_paths(ctx: &LoweringContext) -> (String, String, String) {
    let filename = ctx.baked_source_path().into_owned();
    let windows = crate::source_remap::is_windows_path(&filename);
    let url = {
        use perry_abi::source_path::{file_url, plain_path};
        file_url(&plain_path(&filename))
    };
    let dirname = match filename.rfind(if windows { '\\' } else { '/' }) {
        // The separator belongs to the root itself: `/` or `C:\`.
        Some(i) if i == 0 || (windows && i == 2) => filename[..=i].to_string(),
        Some(i) => filename[..i].to_string(),
        None => String::new(),
    };
    (url, dirname, filename)
}

pub(super) fn lower_yield(ctx: &mut LoweringContext, y: &ast::YieldExpr) -> Result<Expr> {
    let value = match &y.arg {
        Some(arg) => Some(Box::new(lower_expr(ctx, arg)?)),
        None => None,
    };
    Ok(Expr::Yield {
        byte_offset: y.span.lo.0,
        value,
        delegate: y.delegate,
    })
}

#[cfg(test)]
mod import_meta_path_tests {
    use super::{LoweringContext, import_meta_paths};

    #[test]
    fn windows_verbatim_drive_path_becomes_standard_file_url() {
        let ctx = LoweringContext::new(r"\\?\C:\project\bundle.mjs");
        let (url, dirname, filename) = import_meta_paths(&ctx);
        assert_eq!(url, "file:///C:/project/bundle.mjs");
        assert_eq!(dirname, r"C:\project");
        assert_eq!(filename, r"C:\project\bundle.mjs");
    }

    #[test]
    fn a_file_in_the_root_of_a_drive_keeps_the_root() {
        let ctx = LoweringContext::new("C:/bundle.mjs");
        let (_, dirname, filename) = import_meta_paths(&ctx);
        assert_eq!(dirname, r"C:\");
        assert_eq!(filename, r"C:\bundle.mjs");
    }

    #[test]
    fn the_commonjs_names_are_the_import_meta_paths() {
        let mut ctx = LoweringContext::new(r"\\?\C:\project\bundle.cjs");
        let mut value = |name: &str| {
            let ident = swc_ecma_ast::Ident::new_no_ctxt(name.into(), Default::default());
            match super::lower_expr(&mut ctx, &ident.into()).unwrap() {
                super::Expr::String(value) => value,
                other => panic!("{name}: {other:?}"),
            }
        };
        assert_eq!(value("__dirname"), r"C:\project");
        assert_eq!(value("__filename"), r"C:\project\bundle.cjs");
    }

    #[test]
    fn windows_verbatim_unc_path_becomes_unc_file_url() {
        let ctx = LoweringContext::new(r"\\?\UNC\server\share\bundle.mjs");
        let (url, dirname, filename) = import_meta_paths(&ctx);
        assert_eq!(url, "file://server/share/bundle.mjs");
        assert_eq!(dirname, r"\\server\share");
        assert_eq!(filename, r"\\server\share\bundle.mjs");
    }
}
