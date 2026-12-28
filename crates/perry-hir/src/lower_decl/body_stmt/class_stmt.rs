use super::class_self_binding::{
    decl_self_binding_init, decl_self_binding_owner, lower_body_class_decl,
};
use super::*;
use crate::lower_decl::class_computed::push_deduped_class_computed_keys;

/// Lower a class declaration that appears inside a function body.
pub(super) fn lower_class_decl_stmt(
    ctx: &mut LoweringContext,
    stmt: &ast::Stmt,
    class_decl: &ast::ClassDecl,
) -> Result<Vec<Stmt>> {
    let mut result = Vec::new();
    // A closure created earlier in this scope captured the class
    // binding (`forward_class_bindings`): this declaration initializes
    // it. Out of name resolution until then; see the helper.
    let forward_binding = crate::lower_decl::take_forward_class_binding(ctx, class_decl);
    // Class declared inside a function body (e.g., noble-curves' Point class)
    // Resolve through any scope-local rename: a disambiguated duplicate
    // has a unique name, so it is NOT a real redeclaration and must be
    // lowered (not skipped) under that unique name.
    let class_name = ctx.resolve_class_name(class_decl.ident.sym.as_str());
    // Skip if a class with the same name already exists (avoids duplicate definitions
    // when the same class name appears at both module level and function body level)
    let already_exists = ctx.pending_classes.iter().any(|c| c.name == class_name)
        || ctx.classes_index.contains_key(&class_name);
    if !already_exists {
        let (class, decl_self_binding) = lower_body_class_decl(ctx, class_decl)?;
        let (computed_name_evaluations, computed_keys) =
            crate::lower_decl::prepare_ordered_class_computed_names(
                &class_decl.class.body,
                &class,
                &class.name,
            );

        // A function-nested class that captures enclosing locals
        // (`const n = require('x'); class C { m() { n.f() } }` — the
        // webpack/zod bundle pattern) snapshots the CURRENT capture
        // values at the decl site so dynamic construction of the
        // class VALUE (`exports.C = C; new mod.C()`) can fill the
        // synthesized `__perry_cap_<id>` ctor params. Static `new C()`
        // sites still pass captures as trailing args directly.
        let captured_exprs: Vec<Expr> = ctx
            .lookup_class_captures(&class.name)
            .map(|ids| ids.iter().map(|id| Expr::LocalGet(*id)).collect())
            .unwrap_or_default();
        // #11142: a self-binding capture holds the evaluated class
        // object, so snapshot the captures only once it exists.
        let mut deferred_capture_snapshot = None;
        let mut early_capture_snapshot = None;
        if !captured_exprs.is_empty() {
            let snapshot = Stmt::Expr(Expr::RegisterClassCaptures {
                class_name: class.name.clone(),
                captures: captured_exprs.clone(),
            });
            if decl_self_binding.is_some() {
                deferred_capture_snapshot = Some(snapshot);
            } else {
                early_capture_snapshot = Some(snapshot);
            }
        }
        // Captures (#6465), private brands (#5893), computed names,
        // and dynamic heritage (#9502) belong to each evaluation.
        // The class-id-keyed registries above are last-wins: a factory
        // whose only varying input is its superclass would otherwise
        // return one ClassRef every time, collapsing its heritage chain.
        // ClassExprFresh snapshots the parent on the heap class object
        // as well as carrying that evaluation's captures and statics.
        // Capture-only classes with public static state retain the
        // shared-template path unless another condition requires a
        // fresh evaluation.
        let has_static_state = !class.static_fields.is_empty()
            || class
                .static_methods
                .iter()
                .any(|m| m.name.starts_with("__perry_static_init_"));
        let has_private_elements = class.has_private_elements();
        // Captures alone need a class object per evaluation only when
        // the instances carry them. A class environment never makes
        // them carry: a run-once definition has exactly one
        // environment, whose slots are its only evaluation's (so the
        // template IS the class, the one a member naming a later
        // class through `ClassRef` reaches), and a guarded one
        // (#11759 (c′)) gives the first evaluation the environment's
        // slots and each later one its own capture array.
        // #11759 (c′): a declaration that may be evaluated more than
        // once keeps the shared class for its FIRST evaluation; later
        // ones are fresh. The first evaluation is what a definition
        // that runs once is: its runtime heritage (`evaluated_parent`,
        // registered by codegen before the shared class exists) and
        // its computed member names (`first_definition` below) are
        // evaluated and recorded on the shared class, and each later
        // evaluation records its own on its class object
        // (`definition_steps`).
        // Private brands and computed FIELD names (hidden slots of the
        // shared class, read at every construction) stay per
        // evaluation.
        let evaluates_repeatedly = crate::lower_decl::class_decl::may_evaluate_repeatedly(
            ctx,
            class_decl.class.span,
            class.native_extends.is_some(),
        );
        let per_evaluation_state = has_private_elements
            || !computed_keys.is_empty()
            || (class.extends_expr.is_some() && !evaluates_repeatedly)
            || (!captured_exprs.is_empty() && !has_static_state && !ctx.is_class_env(&class.name));
        let shares_first_evaluation = !per_evaluation_state && evaluates_repeatedly;
        let fresh_binding = per_evaluation_state
            || shares_first_evaluation
            // #11157: members that captured the self-binding need it.
            || decl_self_binding.is_some();
        // Preserve native initialization metadata while recording the actual
        // constructor value at ClassDefinitionEvaluation, before any new.
        let dynamic_parent = match class.extends_expr.clone() {
            Some(parent) => Some(parent),
            None if class.native_extends.is_some() => class_decl
                .class
                .super_class
                .as_deref()
                .map(|parent| {
                    crate::lower_decl::lower_class_heritage_expr(ctx, parent).map(Box::new)
                })
                .transpose()?,
            None => None,
        };
        let mut first_definition: Vec<Expr> = Vec::new();
        let definition_steps = if shares_first_evaluation {
            // The runtime heritage travels as `evaluated_parent`;
            // codegen registers it ahead of the shared class.
            first_definition.extend(computed_name_evaluations.iter().cloned());
            computed_name_evaluations
        } else if fresh_binding {
            computed_name_evaluations
        } else {
            if let Some(parent_expr) = dynamic_parent.clone() {
                result.push(Stmt::Expr(Expr::RegisterClassParentDynamic {
                    class_name: class.name.clone(),
                    parent_expr,
                }));
            } else if let Some(parent) = &class.extends_name {
                result.push(crate::lower::class_tdz::heritage(
                    ctx.fresh_local(),
                    parent,
                    class_decl.class.span.lo.0,
                ));
            }
            result.extend(computed_name_evaluations.into_iter().map(Stmt::Expr));
            Vec::new()
        };
        let named_statics: Vec<(String, Expr)> = if fresh_binding {
            class
                .static_fields
                .iter()
                .filter_map(
                    |field| match (field.key_expr.as_ref(), field.init.as_ref()) {
                        (None, init) => {
                            Some((field.name.clone(), init.cloned().unwrap_or(Expr::Undefined)))
                        }
                        (Some(_), _) => None,
                    },
                )
                .collect()
        } else {
            Vec::new()
        };
        let computed_statics: Vec<(String, Expr)> = if fresh_binding {
            class
                .static_fields
                .iter()
                .filter_map(|field| {
                    field.key_expr.as_ref().map(|_| {
                        (
                            field.name.clone(),
                            field.init.clone().unwrap_or(Expr::Undefined),
                        )
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let static_init_order = crate::lower_decl::fresh_class_static_init_order(
            &class_decl.class.body,
            &class.static_fields,
        );
        // Static field initializers + static blocks for a
        // function-nested class. The module-level path
        // (`lower/stmt.rs`) emits these into `module.init`; here they
        // belong in the function body so they run when the class
        // declaration is evaluated. Without this, an in-function
        // class's `static x = …` fields and `static { … }` blocks
        // silently stayed at their zero default — only top-level
        // classes initialized. Interleaved in source order (see
        // `build_interleaved_static_init_stmts`), with lexical `this`
        // in field initializers bound to the class ref.
        let shared_static_init = (!fresh_binding || shares_first_evaluation).then(|| {
            crate::lower_decl::build_interleaved_static_init_stmts_after_computed_names(
                &class_decl.class.body,
                &class.name,
                &class.static_fields,
                &class.static_methods,
            )
        });
        // #11759 (c′): the template-keyed capture snapshot belongs to
        // the first evaluation (the shared class, constructed by value
        // from it); a later evaluation carries its own array.
        let first_evaluation_snapshot = if shares_first_evaluation {
            early_capture_snapshot
                .take()
                .or_else(|| deferred_capture_snapshot.take())
        } else {
            None
        };
        result.extend(early_capture_snapshot);
        // The first evaluation runs the shared class's static
        // initialization; it is a sequence of expression statements.
        let mut shared_first_evaluation = None;
        if let Some(stmts) = shared_static_init {
            if !fresh_binding {
                result.extend(stmts);
            } else {
                let exprs: Vec<Expr> = first_definition
                    .into_iter()
                    .map(Stmt::Expr)
                    .chain(first_evaluation_snapshot)
                    .chain(stmts)
                    .map(|stmt| match stmt {
                        Stmt::Expr(expr) => expr,
                        other => unreachable!(
                            "static initialization lowers to expression statements, got {other:?}"
                        ),
                    })
                    .collect();
                shared_first_evaluation = Some(Box::new(Expr::Sequence(exprs)));
            }
        }
        let evaluation_owner = decl_self_binding_owner(
            ctx,
            decl_self_binding,
            &class.name,
            &captured_exprs,
            &named_statics,
            &computed_keys,
            &computed_statics,
            class_decl.class.span.lo.0,
        );
        let template_name = class.name.clone();
        let reassigned = ctx
            .assigned_bindings
            .nested_classes
            .contains(&class_decl.ident.span.lo.0);
        let local_binding = fresh_binding || reassigned;
        if local_binding {
            ctx.per_evaluation_class_decls.insert(template_name.clone());
        }
        if shares_first_evaluation {
            // `C.prototype.m = v` writes THIS evaluation's prototype,
            // never the template-keyed side table every evaluation
            // shares (#11134's rule for fresh class expressions).
            ctx.fresh_evaluation_classes.insert(template_name.clone());
        }
        ctx.pending_classes.push(class);
        // A written declaration needs a lexical local even when the class
        // itself runs once. Each invocation must start with its own binding.
        if local_binding {
            // `class_name` is the collision-safe template key (`C$0`),
            // but the lexical binding remains the source identifier
            // (`C`). Binding the local under the template key makes
            // later `C` reads miss it and fall back to `ClassRef(C$0)`,
            // bypassing this evaluation's private brand and own static
            // fields whenever another nested class already claimed C.
            let binding_name = class_decl.ident.sym.to_string();
            let class_local = match forward_binding {
                Some(id) => {
                    ctx.locals.push((binding_name.clone(), id, Type::Any));
                    id
                }
                None => ctx.define_local(binding_name.clone(), Type::Any),
            };
            ctx.record_local_source_span(class_local, class_decl.ident.span);
            if shares_first_evaluation {
                ctx.shared_first_decl_locals
                    .insert(template_name.clone(), class_local);
                // Only an unwritten outer binding guarantees the template's
                // heritage. A written one must supply its value even on the
                // child's first evaluation. The inner self-binding stays fixed.
                if !reassigned {
                    let statics = crate::lower_decl::class_decl::declared_static_field_names(
                        &class_decl.class,
                    );
                    ctx.shared_first_class_bindings
                        .insert(class_local, (template_name.clone(), statics));
                }
            }
            let evaluated_parent = dynamic_parent.or_else(|| {
                ctx.evaluated_parent_bindings
                    .get(&template_name)
                    .map(|id| Box::new(Expr::LocalGet(*id)))
            });
            let init = if fresh_binding {
                decl_self_binding_init(
                    evaluation_owner,
                    Expr::ClassExprFresh {
                        template: template_name,
                        evaluation_owner,
                        named_statics,
                        computed_keys,
                        computed_statics,
                        static_init_order,
                        captured_args: captured_exprs,
                        shared_first_evaluation,
                        evaluated_parent,
                        definition_steps,
                    },
                )
            } else {
                Expr::ClassRef(template_name)
            };
            result.push(Stmt::Let {
                lexical: false,
                byte_offset: stmt.span().lo.0,
                id: class_local,
                name: binding_name,
                ty: Type::Any,
                init: Some(init),
                mutable: reassigned,
            });
        }
        result.extend(deferred_capture_snapshot);
        if let (false, Some(id)) = (local_binding, forward_binding) {
            result.push(Stmt::Let {
                lexical: false,
                byte_offset: stmt.span().lo.0,
                id,
                name: class_decl.ident.sym.to_string(),
                ty: Type::Any,
                init: Some(Expr::ClassRef(class_name.clone())),
                mutable: false,
            });
        }
        // #5251 follow-up — a function-nested `class X { … }` whose
        // name collides with an OUTER same-named local must SHADOW
        // that local within this scope, exactly as a nested
        // `function X(){}` does (see `lower_nested_fn_decl`, which
        // `define_local`s the function name + emits a `Stmt::Let`).
        // Without a scope-local binding, a later in-scope reference to
        // `X` (e.g. the cjs_wrap `exports.X = X` that records the
        // module's named export) falls through `lookup_local` to the
        // enclosing module-scope `const X = _cjs.X` re-export binding —
        // a circular self-read that resolves to `undefined`. That is
        // the class-vs-function export asymmetry that left
        // `require('./code').Name` undefined for ajv's `codegen/code.js`
        // (`class Name`) while an identically-shaped `function Name`
        // exported fine. Bind the name to a `ClassRef` value (the same
        // shape `var C = class {…}` lowers to, recorded by codegen in
        // `local_class_aliases`) so the in-scope read resolves to the
        // class. Gated on a pre-existing outer binding so working
        // packages (no collision) are byte-for-byte unaffected.
        if !local_binding && ctx.lookup_local(&class_name).is_some() {
            let class_local = ctx.define_local(class_name.clone(), Type::Any);
            ctx.record_local_source_span(class_local, class_decl.ident.span);
            result.push(Stmt::Let {
                lexical: false,
                byte_offset: stmt.span().lo.0,
                id: class_local,
                name: class_name.clone(),
                ty: Type::Any,
                init: Some(Expr::ClassRef(class_name.clone())),
                mutable: false,
            });
        }
        // A function declared further down can have run already: it reads the
        // binding, under the names `C` and `new C` look it up by.
        let span_lo = class_decl.ident.span.lo.0;
        if let Some(id) = forward_binding.filter(|_| ctx.early_reached_decls.contains(&span_lo)) {
            for name in [class_name.as_str(), class_decl.ident.sym.as_str()] {
                ctx.locals.push((name.to_string(), id, Type::Any));
            }
        }
    } else {
        // Duplicate same-named class: still evaluate its computed
        // member keys for their spec-mandated side effects. See
        // `push_deduped_class_computed_keys`.
        push_deduped_class_computed_keys(ctx, &class_decl.class, &mut result)?;
        if let Some(id) = forward_binding {
            result.push(Stmt::Let {
                lexical: false,
                byte_offset: stmt.span().lo.0,
                id,
                name: class_decl.ident.sym.to_string(),
                ty: Type::Any,
                init: Some(Expr::ClassRef(class_name.clone())),
                mutable: false,
            });
        }
        // A duplicate-named class is skipped above, so its `extends`
        // expression is never evaluated and its IsConstructor check
        // never fires. Test262's superclass-* / invalid-extends cases
        // reuse the SAME class name (`class C extends X`) across several
        // `assert.throws` blocks, so without this the 2nd+ `class C
        // extends <non-constructor>` silently fails to throw. Re-evaluate
        // a dynamic (non-statically-resolvable) super-class here and run
        // its IsConstructor check via `RegisterClassParentDynamic` (which
        // throws before touching the conflated parent edge).
        if let Some(super_class) = class_decl.class.super_class.as_deref() {
            let dynamic_parent = match super_class {
                ast::Expr::Ident(ident) => {
                    let parent_name = ident.sym.to_string();
                    let is_native = parent_name == "WebSocketServer"
                        || matches!(
                            parent_name.as_str(),
                            "EventEmitter"
                                | "EventEmitterAsyncResource"
                                | "AsyncLocalStorage"
                                | "AsyncResource"
                                | "ReadableStream"
                                | "WritableStream"
                                | "TransformStream"
                        ) && crate::lower_decl::class_decl::native_class_parent(
                            ctx,
                            &parent_name,
                            &parent_name,
                        )
                        .is_some();
                    !is_native && ctx.lookup_class(&parent_name).is_none()
                }
                ast::Expr::Member(_) => false,
                _ => true,
            };
            if dynamic_parent {
                if let Ok(expr) = lower_expr(ctx, super_class) {
                    result.push(Stmt::Expr(Expr::RegisterClassParentDynamic {
                        class_name,
                        parent_expr: Box::new(expr),
                    }));
                }
            }
        }
    }

    Ok(result)
}
