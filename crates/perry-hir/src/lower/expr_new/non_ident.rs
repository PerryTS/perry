//! Non-identifier `new` callee lowering plus the ReadableStream/TransformStream
//! controller-param registration hook, extracted from `expr_new.rs`. Pure code
//! move — no behavior change.

use super::*;

use crate::types::LocalId;
use anyhow::Result;
use swc_ecma_ast as ast;

use crate::ir::Expr;
use crate::lower_decl::{lower_class_from_ast, prepare_ordered_class_computed_names};
use crate::lower_types::extract_ts_type_with_ctx;

use super::super::{lower_expr, LoweringContext};

/// Non-identifier callee (e.g. `new (condition ? A : B)()` or `new someVar()`),
/// including the `new (class extends X { ... })()` class-expression form.
pub(crate) fn lower_new_non_ident(
    ctx: &mut LoweringContext,
    new_expr: &ast::NewExpr,
    callee_expr: &ast::Expr,
    new_byte_offset: u32,
) -> Result<Expr> {
    // Check for class expressions: new (class extends X { ... })()
    let class_expr_opt = match callee_expr {
        ast::Expr::Class(ce) => Some(ce),
        ast::Expr::Paren(paren) => match paren.expr.as_ref() {
            ast::Expr::Class(ce) => Some(ce),
            _ => None,
        },
        _ => None,
    };
    if let Some(class_expr) = class_expr_opt {
        // Static fields and blocks are part of ClassDefinitionEvaluation: they
        // run when the class expression is evaluated, before its constructor
        // is called. This fast path used to lower `new class { ... }()` straight
        // to `New { class_name }`, bypassing `lower_class_expr` and therefore
        // dropping its inline static-initializer plan. In a lazy `__esm` chunk,
        // the late module-init fallback then ran the block before the chunk had
        // assigned helper bindings it captured (T3 Code's TerminalRegExpVisitor
        // is one instance). Route classes with static initializers through the
        // ordinary class-expression lowering, then construct the resulting
        // evaluated class value.
        let has_static_initializers = class_expr.class.body.iter().any(|member| {
            matches!(
                member,
                ast::ClassMember::StaticBlock(_)
                    | ast::ClassMember::ClassProp(ast::ClassProp {
                        is_static: true,
                        ..
                    })
                    | ast::ClassMember::PrivateProp(ast::PrivateProp {
                        is_static: true,
                        ..
                    })
                    | ast::ClassMember::AutoAccessor(ast::AutoAccessor {
                        is_static: true,
                        ..
                    })
            )
        });
        if has_static_initializers {
            let class_value = lower_expr(ctx, callee_expr)?;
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
            return Ok(Expr::NewDynamic {
                callee: Box::new(class_value),
                args,
                byte_offset: new_byte_offset,
                byte_end: 0,
                callee_text: None,
            });
        }

        let synthetic_name = format!("__anon_class_{}", ctx.fresh_class());
        let source_class_name = class_expr.ident.as_ref().map(|i| i.sym.to_string());
        ctx.pending_class_inner_name = source_class_name.clone();
        let class = lower_class_from_ast(ctx, &class_expr.class, &synthetic_name, false)?;
        // #9413: `__anon_class_N` is a registration key minted so this in-place
        // class expression gets its own ClassId — it is not a name. Per spec
        // the constructor's `.name` is the class expression's own binding
        // identifier, or `""` when it has none. The general class-expression
        // arm (`lower_expr/arm_class.rs`) already records exactly this override
        // via `display_override`; this arm, which lowers straight to a `New` on
        // the synthetic name, never did — so
        // `new (class extends Error {})("m").constructor.name` answered
        // `"__anon_class_8"` and `new (class Q {})().constructor.name`
        // answered `"__anon_class_6"` instead of `"Q"`.
        ctx.class_display_names
            .insert(class.id, source_class_name.unwrap_or_default());
        // #6336: a class expression's `Subclass → Parent` registry edge is a SIDE
        // EFFECT of evaluating the expression — `lower_class_expr` sequences a
        // `RegisterClassParentDynamic` in front of the `ClassRef` it yields
        // (`const K = class extends Event {}` works because of it). This arm
        // never went through `lower_class_expr`: it lowers the class straight to
        // a `New` on the synthetic name, so for a class expression constructed
        // IN PLACE the registration never ran and the instance came out
        // parentless — `new (class extends Event {})("tick") instanceof Event`
        // was `false`, and every chain walk that identifies a receiver by its
        // base (`instanceof`, the native-base init, Event/EventTarget dispatch)
        // bailed. Sequence the same registration in front of the `New` so the
        // edge is wired before the constructor runs.
        //
        // Only heritage that resolves to a runtime VALUE carries `extends_expr`
        // (a builtin like `Event`, a factory call, a captured local). A parent
        // that is a known user class in this module carries a static `extends`
        // link instead and needs no registration — which is why the user-parent
        // form of this shape already worked.
        let parent_expr = class.extends_expr.clone();
        // This arm bypasses `lower_class_expr`, which normally evaluates and
        // registers computed member keys at class-definition time. Without
        // that prelude, an inline `new (class { *[Symbol.iterator]() {} })()`
        // constructs an instance before its iterator method is registered.
        let (computed_name_evaluations, _) =
            prepare_ordered_class_computed_names(&class_expr.class.body, &class, &synthetic_name);
        ctx.pending_classes.push(class);
        let mut args: Vec<Expr> = new_expr
            .args
            .as_ref()
            .map(|args| {
                args.iter()
                    .map(|a| lower_expr(ctx, &a.expr))
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();
        // Issue #212 (anon-class-expression parity): a class expression
        // nested in a function may capture enclosing-scope locals.
        // `lower_class_from_ast` → `synthesize_class_captures` extended
        // the synthesized constructor with one param per captured id and
        // rewrote the METHOD bodies to read `this.__perry_cap_<id>`. The
        // named-class `new C()` path above forwards those captures as
        // `LocalGet(id)`; the directly-constructed anonymous form
        // (`new class { m() { return outer } }()`) must do the same, or
        // the cap params receive `undefined` and every method that reads
        // a captured local sees `undefined`. Refs Next.js bundled tracer
        // (`getActiveScopeSpan` → `trace.getSpan` on undefined `trace`).
        let class_captures: Vec<LocalId> = ctx
            .lookup_class_captures(&synthetic_name)
            .map(|c| c.to_vec())
            .unwrap_or_default();
        // #6538: record the appended cap-forward count explicitly (see the
        // named-class arm in `expr_new.rs` and the `Expr::New` docs).
        let cap_args_appended = class_captures.len() as u32;
        for cid in class_captures {
            args.push(Expr::LocalGet(cid));
        }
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
        let construct = Expr::New {
            byte_end: 0,
            class_name: synthetic_name.clone(),
            args,
            type_args,
            byte_offset: new_byte_offset,
            cap_args_appended,
        };
        // The `Sequence` yields its LAST element, so the `new` site still sees
        // the constructed instance — the registration is pure side effect,
        // ordered before it.
        let mut definition_steps = Vec::new();
        if let Some(parent_expr) = parent_expr {
            definition_steps.push(Expr::RegisterClassParentDynamic {
                class_name: synthetic_name,
                parent_expr,
            });
        }
        definition_steps.extend(computed_name_evaluations);
        if definition_steps.is_empty() {
            return Ok(construct);
        }
        definition_steps.push(construct);
        return Ok(Expr::Sequence(definition_steps));
    }

    let callee = Box::new(lower_expr(ctx, callee_expr)?);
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
    if let Expr::PropertyGet {
        object, property, ..
    } = callee.as_ref()
    {
        if is_global_object_expr(ctx, object.as_ref())
            && matches!(property.as_str(), "Symbol" | "BigInt" | "Math")
        {
            return Ok(nonconstructable_builtin_throw_expr(
                property,
                args,
                new_expr.span.lo.0,
            ));
        }
        if is_global_object_expr(ctx, object.as_ref())
            && matches!(
                property.as_str(),
                "Blob" | "File" | "FormData" | "Headers" | "Request" | "Response" | "WebSocket"
            )
        {
            if is_fetch_constructor_name(property) {
                ctx.uses_fetch = true;
            }
            // #10359: a same-named user binding would capture the by-name
            // `Expr::New`; construct the global property's value instead.
            if global_name_has_user_binding(ctx, property) {
                return Ok(global_property_new_dynamic(property, args, new_byte_offset));
            }
            return Ok(Expr::New {
                byte_end: 0,
                class_name: property.clone(),
                args,
                type_args: Vec::new(),
                byte_offset: new_byte_offset,
                cap_args_appended: 0,
            });
        }
        if matches!(object.as_ref(), Expr::NativeModuleRef(module)
            if module == "buffer" || module == "node:buffer")
            && matches!(property.as_str(), "Blob" | "File")
        {
            ctx.uses_fetch = true;
            return Ok(Expr::New {
                byte_end: 0,
                class_name: property.clone(),
                args,
                type_args: Vec::new(),
                byte_offset: new_byte_offset,
                cap_args_appended: 0,
            });
        }
    }
    Ok(Expr::NewDynamic {
        byte_end: 0,
        callee,
        args,
        byte_offset: new_byte_offset,
        callee_text: None,
    })
}
