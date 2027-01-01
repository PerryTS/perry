//! The `ast::Expr::Class` (class-expression-as-value) arm of `lower_expr_impl`,
//! extracted to a helper. Pure code move — no behavior change.

use super::*;
use crate::lower_decl::{define_static_over_accessor, static_accessor_can_own};
use anyhow::Result;
use swc_ecma_ast as ast;

pub(crate) fn lower_class_expr(
    ctx: &mut LoweringContext,
    class_expr: &ast::ClassExpr,
) -> Result<Expr> {
    // NamedEvaluation names this class only, nothing inside it.
    let assignment_name = ctx.assignment_inferred_name.take();
    let is_default = std::mem::take(&mut ctx.class_is_default);
    let source_inner_name = class_expr.ident.as_ref().map(|i| i.sym.to_string());
    let at_module_top = ctx.scope_depth == 0 && ctx.inside_block_scope == 0;
    let ident_name = class_expr.ident.as_ref().map(|i| i.sym.to_string());
    // A registry key holds for the whole module: a class of a function may not
    // take the name of a built-in that `extends` outside it still means.
    let shadows_builtin_parent =
        |name: &str| !at_module_top && crate::ir::is_name_keyed_builtin_parent(name);
    // A NAMED class EXPRESSION used as a VALUE whose name collides
    // with an existing module-scope class — a TOP-LEVEL `class X`
    // declaration OR an imported class binding — must NOT reuse that
    // class's name / ClassId. Per JS spec a class-expression's name
    // binds only inside its own body, so the two are distinct
    // classes. Reusing the id silently overwrote the real class with
    // the (often nearly empty) nested expression. minimatch's
    // `defaults()` returns
    //   `Object.assign(m, { Minimatch: class Minimatch extends
    //      orig.Minimatch {…}, AST: class AST extends orig.AST {…} })`
    // — `Minimatch` collides with the top-level `export class
    // Minimatch` (caught via `module_class_decl_names`), and `AST`
    // collides with the IMPORTED `import { AST } from './ast.js'`
    // (caught via `lookup_class`, since named class imports are
    // registered too). Both nested expressions hijacked the real
    // class id: `new Minimatch(pattern)` built a body-less instance,
    // and `AST.fromGlob(...)` inside `Minimatch.parse` dispatched to
    // the wrong (empty) class. Rename the colliding expression to a
    // fresh unique name so it gets its own ClassId; the value
    // position (object property / `new` site) holds the resulting
    // ClassRef directly, so the original name is not needed at module
    // scope. The enclosing class is no exception: an expression of its name
    // inside its body (`class C { static C = class C {…} }`) is another class.
    let (ident_name, named_display_override) = match ident_name {
        Some(n)
            if (ctx.module_class_decl_names.contains(&n)
                || shadows_builtin_parent(&n)
                || ctx.lookup_class(&n).is_some()
                || ctx.names_import(&n)
                // A named class expression's identifier is visible only in
                // its ClassBody.  When the surrounding binding has a different
                // name (or there is no inferred binding), never publish that
                // inner identifier as the registry key visible to outer code.
                || assignment_name.as_deref() != Some(n.as_str())) =>
        {
            let synthetic = format!("{}__class_expr_{}", n, ctx.fresh_class(&n));
            (Some(synthetic), Some(n))
        }
        other => (other, None),
    };
    // When the HIR registration key we pick below diverges from the
    // class's user-visible `.name`, record the real name here so codegen
    // registers it instead of the synthetic key (#5592).
    let mut display_override: Option<String> = named_display_override;
    let synthetic_name = match ident_name {
        Some(n) => n,
        None => {
            let inferred = if !anonymous_class_has_static_name_member(&class_expr.class) {
                assignment_name
                    .as_ref()
                    .filter(|name| !name.is_empty())
                    .cloned()
            } else {
                None
            };
            match inferred {
                // The name only: its binding does not prove which class it holds.
                Some(name)
                    if is_default
                        || ctx
                            .assigned_bindings
                            .rebound_class_exprs
                            .contains(&class_expr.class.span.lo.0) =>
                {
                    ctx.inferred_class_bindings.mark_contested(&name);
                    let key = format!("{}__default_{}", name, ctx.fresh_class(&name));
                    display_override = Some(name);
                    key
                }
                // First class expression to claim this inferred binding name —
                // reuse it directly as the registration key (and thus `.name`).
                // An imported name stays the import's outside this binding's scope.
                Some(name)
                    if ctx.lookup_class(&name).is_none()
                        && !ctx.names_import(&name)
                        && !shadows_builtin_parent(&name) =>
                {
                    // Record that this binding's local holds ITS OWN class, so
                    // `new <name>()` keeps the exact static construct path
                    // (see `inferred_class_bindings`).
                    ctx.inferred_class_bindings.insert(name.clone());
                    name
                }
                // #5592: a second anonymous class expression assigned to the
                // SAME binding (`C = class {…}; C = class {…}`) infers the same
                // name. Reusing the key would alias both onto one ClassId
                // (`lower_class_from_ast` dedups by name via `lookup_class`),
                // silently dropping the second body. Give it a fresh, unique
                // registration key but keep its user-visible `.name` as the
                // binding name.
                Some(name) => {
                    // The binding's local still holds ITS OWN class even when
                    // the registration key is disambiguated (#5592) — or when
                    // the Phase-1.5 pre-scan already claimed the inferred name
                    // for this same expression. Record the BINDING name so
                    // `new <name>()` keeps the static construct path.
                    ctx.inferred_class_bindings.insert(name.clone());
                    ctx.inferred_class_bindings.mark_contested(&name);
                    display_override = Some(name.clone());
                    format!("{}__anon_dup_{}", name, ctx.fresh_class(&name))
                }
                None => {
                    // The registry key must be unique. The observable name is
                    // that of the declarator or assignment, else "".
                    let names = &ctx.assigned_bindings.class_expr_names;
                    let name = names.get(&class_expr.class.span.lo.0).cloned();
                    display_override = Some(name.unwrap_or_default());
                    format!("__anon_class_{}", ctx.fresh_class("__anon_class_"))
                }
            }
        }
    };
    // #11153: members of an anonymous class close over the enclosing local.
    // Resolve it dynamically while lowering the body, before capture analysis;
    // the inferred name is not proof that the local holds a template class.
    if !at_module_top
        && source_inner_name.is_none()
        && let Some(name) = assignment_name.as_ref()
        && let Some(local) = ctx.lookup_local(name)
    {
        ctx.inferred_class_bindings.remove(name);
        ctx.inferred_class_bindings.remove_binding(local);
    }
    // Record the source-level inner binding name for the const-assignment
    // guard (assigning to it inside the body throws a TypeError).
    ctx.pending_class_inner_name = source_inner_name.clone();
    // A named class expression evaluated in a function needs a real lexical
    // value for its inner binding. Register a compiler-private local while its
    // body is lowered: members can capture their own evaluation, and a nested
    // class can capture the outer evaluated class rather than re-deriving the
    // shared template ref. Module-top expressions evaluate once and retain the
    // cheaper ClassRef representation.
    let self_binding = if !at_module_top {
        source_inner_name.as_ref().map(|source_name| {
            let id = ctx.define_local(
                format!("__perry_class_expr_self_{synthetic_name}"),
                crate::types::Type::Any,
            );
            ctx.class_expr_self_bindings
                .push((source_name.clone(), ctx.scope_depth, id));
            // A class expression evaluated in a function always lowers to a
            // fresh class object (#11298 `identity_only`; heritage and every
            // other per-evaluation state take `ClassExprFresh` too), so
            // `new Inner()` and `x instanceof Inner` in its body must use
            // this evaluation, exactly as a per-evaluation declaration's do
            // (#11142). Routing them to the shared template built instances
            // whose prototype was the template's, which `instanceof` against
            // the evaluated class rejects: prosemirror-model's
            // `F = class Fragment { static from(v) { if (v instanceof
            // Fragment) ... } ... new Fragment(..) }` inside a lazy `__esm`
            // init threw "Can not convert <paragraph> to a Fragment".
            ctx.class_decl_self_binding_ids.push(id);
            id
        })
    } else {
        None
    };
    // An anonymous class expression has no inner binding, but `this` in its
    // static field initializers is still this evaluation's class object: it
    // gets the same compiler-private local, without a name.
    let self_binding = self_binding.or_else(|| {
        (!at_module_top && has_static_field_initializer(&class_expr.class)).then(|| {
            ctx.define_local(
                format!("__perry_class_expr_self_{synthetic_name}"),
                crate::types::Type::Any,
            )
        })
    });
    // Inside a function body a capturing class expression lowers to a fresh
    // class object per evaluation (`ClassExprFresh` below), which is what the
    // guarded class environment keys evaluations by.
    ctx.pending_fresh_class_expr = !at_module_top;
    ctx.pending_class_static_this = self_binding;
    let class_result = lower_class_from_ast(ctx, &class_expr.class, &synthetic_name, false);
    ctx.pending_fresh_class_expr = false;
    ctx.pending_class_static_this = None;
    if let Some(self_id) = self_binding.filter(|_| source_inner_name.is_some()) {
        let (_, _, popped_id) = ctx
            .class_expr_self_bindings
            .pop()
            .expect("named class-expression self binding is balanced");
        debug_assert_eq!(popped_id, self_id);
        if let Some(pos) = ctx
            .class_decl_self_binding_ids
            .iter()
            .rposition(|binding| *binding == self_id)
        {
            ctx.class_decl_self_binding_ids.truncate(pos);
        }
    }
    let class = class_result?;
    let has_private_elements = class.has_private_elements();
    if let Some(display) = display_override {
        ctx.class_display_names.insert(class.id, display);
    }
    // Mixin factories like `function WithA(B) { return class extends B {} }`
    // produce a class whose super is the function-parameter `B` — a
    // runtime value, not a statically-known class. The class-decl arm
    // at the top of this file only pushes a `RegisterClassParentDynamic`
    // statement for top-level class declarations; an anonymous class
    // expression inside a function body never has that side effect
    // fire, so `new (class extends WithA(Base) {})().baseMethod()`
    // walks subclass → inner factory class and stops at the unwired
    // grandparent edge (TypeError on the inherited method). Sequence
    // the dynamic-parent registration in front of the ClassRef so the
    // edge is wired every time the factory function executes; the
    // Sequence yields its last element, so the value remains the
    // ClassRef the call site expects.
    // Preserve native initialization metadata while recording the actual
    // constructor value at ClassDefinitionEvaluation, before any new.
    let parent_expr = match class.extends_expr.clone() {
        Some(parent) => Some(parent),
        None if class.native_extends.is_some() => class_expr
            .class
            .super_class
            .as_deref()
            .map(|parent| crate::lower_decl::lower_class_heritage_expr(ctx, parent).map(Box::new))
            .transpose()?,
        None => None,
    };
    // Computed names and static elements run here, at the evaluation of the
    // class expression (#894: effect's `make()` returns
    // `class { static [TypeId] = variance }`, read right after the call).
    let (computed_name_evaluations, computed_keys) =
        crate::lower_decl::prepare_ordered_class_computed_names(
            &class_expr.class.body,
            &class,
            &synthetic_name,
        );
    let computed_statics: Vec<(String, Expr)> = class
        .static_fields
        .iter()
        .filter_map(|sf| {
            sf.key_expr
                .as_ref()
                .map(|_| (sf.name.clone(), sf.init.clone().unwrap_or(Expr::Undefined)))
        })
        .collect();
    let static_init_order = crate::lower_decl::fresh_class_static_init_order(
        &class_expr.class.body,
        &class.static_fields,
    );
    // Issue #1772: regular-named static fields with an initializer
    // (`static ast = ast`). #894 only handled the Symbol-key case;
    // these need the same per-evaluation treatment, otherwise a class
    // expression returned from a factory (effect's `make`) shares one
    // template class and `.ast` is undefined/clobbered.
    // Each named static's declaration offset, in `named_statics` order.
    let named_static_offsets: Vec<u32> = class
        .static_fields
        .iter()
        .filter(|sf| sf.key_expr.is_none())
        .map(|sf| sf.byte_offset)
        .collect();
    let named_statics: Vec<(String, Expr)> = class
        .static_fields
        .iter()
        .filter_map(|sf| match sf.key_expr.as_ref() {
            None => Some((sf.name.clone(), sf.init.clone().unwrap_or(Expr::Undefined))),
            Some(_) => None,
        })
        .collect();
    let captured_args: Vec<Expr> = ctx
        .lookup_class_captures(&synthetic_name)
        .map(|ids| ids.iter().map(|id| Expr::LocalGet(*id)).collect())
        .unwrap_or_default();
    // Static block synthetic-method names (`__perry_static_init_N`), in
    // source order — emitted as inline `StaticMethodCall`s on the
    // shared-template path so blocks run at class-evaluation time (the
    // same treatment the class-declaration path gives them).
    let static_block_names: Vec<String> = class
        .static_methods
        .iter()
        .filter(|m| m.name.starts_with("__perry_static_init_"))
        .map(|m| m.name.clone())
        .collect();
    let self_binding_used = self_binding.is_some_and(|self_id| {
        let uses_self = |expr: &Expr| {
            let mut refs = Vec::new();
            let mut visited = std::collections::HashSet::new();
            crate::analysis::collect_local_refs_expr(expr, &mut refs, &mut visited);
            refs.contains(&self_id)
        };
        captured_args.iter().any(&uses_self)
            || named_statics.iter().any(|(_, value)| uses_self(value))
            || computed_keys.iter().any(|(_, key)| uses_self(key))
            || computed_statics.iter().any(|(_, value)| uses_self(value))
            || computed_name_evaluations.iter().any(uses_self)
    });
    let native_parent = class.native_extends.is_some();
    ctx.pending_classes.push(class);
    // #1772/#5893: a class EXPRESSION that carries per-evaluation static
    // fields, captures, or private elements lowers to a
    // fresh heap class object per evaluation (`ClassExprFresh`), so
    // `make(a) !== make(b)` and each holds its own statics as own
    // properties. Private elements need the same path because every class
    // evaluation creates a distinct private brand, even though Perry keeps a
    // shared compile-time template for method dispatch.
    // A class expression evaluated at module top level runs exactly
    // once, so it needs no per-evaluation freshness — route it through
    // the shared-template `ClassRef` path (identical to a class
    // declaration), where a static method's `this` resolves to the class-ref. The `ClassExprFresh` path is reserved for class
    // expressions inside a function body (factories like effect's
    // `make()`), which produce a distinct class object per call.
    let per_evaluation_state = !at_module_top
        && (!named_statics.is_empty()
            || !computed_keys.is_empty()
            || !captured_args.is_empty()
            || !static_block_names.is_empty()
            || has_private_elements
            || self_binding_used
            // A factory-created superclass is a fresh class object with its
            // own mutable prototype. A shared ClassRef for the child links to
            // the template prototype instead of that evaluated parent (e.g.
            // Effect's Base.prototype.name = tag). Keep the runtime parent
            // value on a fresh child class. The shared path remains for class
            // expressions with static methods until those methods can be
            // installed on fresh class objects.
            || parent_expr.is_some());
    // #11298: every evaluation of a class expression creates a distinct
    // constructor and prototype (ClassDefinitionEvaluation), even when the
    // class has none of the per-evaluation state above, so a capture-free, statically-parented
    // class expression in a function must not share one `ClassRef` (`makeClass() ===
    // makeClass()` would hold). A native-module parent (`extends AsyncResource`)
    // stays on the shared template: an implicit constructor constructed through a
    // fresh class value does not forward its `new` arguments to the native
    // base's init (#10623).
    let identity_only =
        !at_module_top && !per_evaluation_state && parent_expr.is_none() && !native_parent;
    let fresh_evaluation = per_evaluation_state || identity_only;
    if fresh_evaluation {
        // The alias names this evaluated class object, not just its shared
        // template. Static construction forwards field captures but loses
        // the evaluation's prototype, including public data and accessors.
        // Construct through the binding for every fresh class expression;
        // module-top expressions keep their ordinary static alias.
        ctx.inferred_class_bindings.remove(&synthetic_name);
        if let Some(name) = assignment_name.as_ref() {
            ctx.inferred_class_bindings.remove(name);
        }
    }
    // #6604/#6654: register this capturing class EXPRESSION with the enclosing
    // body's end-of-body capture-refresh machinery (#6037/#6052), which otherwise sees class
    // DECLARATION statements only. Without the refresh, a captured var assigned AFTER the class
    // expression (semver's `var Comparator = class _Comparator { … }; …; var parseOptions =
    // require_parse_options()`) stays `undefined` in the decl-site snapshot,
    // and dynamic construction of the escaped class value replays that stale
    // snapshot. #6654 keeps the refresh target in a compiler-private local:
    // a template-name-keyed snapshot lets a later `make("b")` overwrite the
    // captures used by the class object returned from `make("a")`. The local
    // is initialized at the owning body/module entry and assigned the fresh
    // class object at this exact evaluation site; guarded refreshes therefore
    // update only the object that was actually evaluated in this invocation.
    // Module top is skipped — module-level ids are stripped from capture lists
    // by `filter_module_level_captures`, so there is nothing to refresh.
    let env_class = ctx
        .is_class_env(&synthetic_name)
        .then(|| synthetic_name.clone());
    let capture_owner = if !at_module_top && (!captured_args.is_empty() || self_binding_used) {
        let ids = ctx
            .lookup_class_captures(&synthetic_name)
            .map(<[_]>::to_vec)
            .unwrap_or_default();
        if self_binding_used {
            let owner = self_binding.expect("used class-expression self binding has a local");
            // Even an empty capture list needs the owner declaration: static
            // initializers can read the self-binding before ClassExprFresh
            // returns. Empty entries materialize that local without emitting a
            // capture refresh.
            ctx.body_class_expr_captures.push(ClassExprCaptures {
                owner,
                captured: ids,
                template: synthetic_name.clone(),
                env_class: env_class.clone(),
                byte_offset: class_expr.class.span.lo.0,
            });
            Some(owner)
        } else if ids.is_empty() {
            None
        } else {
            let owner = ctx.define_local(
                format!("__perry_class_expr_capture_owner_{synthetic_name}"),
                crate::types::Type::Any,
            );
            ctx.body_class_expr_captures.push(ClassExprCaptures {
                owner,
                captured: ids,
                template: synthetic_name.clone(),
                env_class: env_class.clone(),
                byte_offset: class_expr.class.span.lo.0,
            });
            Some(owner)
        }
    } else {
        None
    };
    if fresh_evaluation {
        // #6438: a class expression WITH heritage (`class extends <expr>`) is not excluded
        // here: the shared-template `ClassRef` path would be the very thing #1772's comment
        // above warns about, "shares one template class and `.ast` is undefined/clobbered".
        // effect's Schema.ts hits exactly that shape:
        //
        //   function makeDeclareClass(typeParameters, ast) {
        //     return class DeclareClass extends make(ast) {
        //       static typeParameters = [...typeParameters]
        //     }
        //   }
        //
        // `makeDeclareClass` runs 5+ times during Schema.ts init, so all five
        // DeclareClasses shared ONE `@perry_static_…__DeclareClass__typeParameters`
        // module global whose initializer is hoisted to module init — where the
        // enclosing `typeParameters` parameter is not in scope. Every instance
        // then read `undefined`, and `this.typeParameters` inside the inherited
        // static `annotations` fed `[...undefined]` → "TypeError: undefined is
        // not iterable", taking down the whole @effect/platform HttpApi server.
        //
        // Heritage is orthogonal to per-evaluation static storage: sequence the
        // dynamic-parent registration (which wires the runtime parent edge for
        // method dispatch, exactly as the shared-template path below does)
        // AHEAD of the fresh class object, so the parent edge is registered
        // before the object is materialized and the Sequence still yields the
        // class value as its last element.
        //
        // #1787: snapshot the class's captured outer-scope values so a
        // later `new <classObjectValue>()` can run the instance-field
        // initializers / constructor body with the right environment.
        // `synthesize_class_captures` (run during `lower_class_from_ast`
        // above) appended one `__perry_cap_<id>` constructor param per
        // captured outer id, in `captures_vec` order — read them back in
        // that same order as `LocalGet(outer_id)`, evaluated here where
        // the captures are still live.
        ctx.fresh_evaluation_classes.insert(synthetic_name.clone());
        // #11759 (c′) for class expressions: an expression that may be
        // evaluated more than once keeps the shared class for its FIRST
        // evaluation, which is what an expression that runs once is: its
        // runtime heritage and computed member names recorded on the shared
        // class, its static initialization against it, its captures in the
        // guarded class environment. Each later evaluation is the fresh class
        // object below. Private brands and computed FIELD names (hidden slots
        // of the shared class, read at every construction) stay per
        // evaluation, as for a declaration (`lower_decl/body_stmt.rs`).
        let shares_first_evaluation = !native_parent
            && !has_private_elements
            && computed_keys.is_empty()
            && (captured_args.is_empty() || ctx.is_class_env(&synthetic_name))
            && !ctx.class_definition_runs_once(class_expr.class.span);
        let shared_first_evaluation = shares_first_evaluation.then(|| {
            // The runtime heritage is registered by codegen ahead of the
            // shared class (`class_first_evaluation::lower`).
            let mut first: Vec<Expr> = Vec::new();
            first.extend(computed_name_evaluations.iter().cloned());
            if !captured_args.is_empty() {
                first.push(Expr::RegisterClassCaptures {
                    class_name: synthetic_name.clone(),
                    captures: captured_args.clone(),
                });
            }
            first.extend(template_static_init(
                &class_expr.class,
                &synthetic_name,
                &static_init_order,
                &named_statics,
                &named_static_offsets,
                &computed_statics,
                &static_block_names,
            ));
            Box::new(Expr::Sequence(first))
        });
        let fresh_expr = Expr::ClassExprFresh {
            template: synthetic_name.clone(),
            evaluation_owner: self_binding.filter(|_| self_binding_used),
            named_statics,
            computed_keys,
            computed_statics,
            static_init_order,
            captured_args,
            shared_first_evaluation,
            evaluated_parent: parent_expr,
            definition_steps: computed_name_evaluations,
        };
        let mut seq: Vec<Expr> = Vec::new();
        let fresh_expr = if let Some(owner) = capture_owner {
            Expr::Sequence(vec![
                Expr::LocalSet(owner, Box::new(fresh_expr)),
                Expr::LocalGet(owner),
            ])
        } else {
            fresh_expr
        };
        if seq.is_empty() {
            return Ok(fresh_expr);
        }
        seq.push(fresh_expr);
        return Ok(Expr::Sequence(seq));
    }
    let mut seq: Vec<Expr> = Vec::new();
    if let Some(p) = parent_expr {
        seq.push(Expr::RegisterClassParentDynamic {
            class_name: synthetic_name.clone(),
            parent_expr: p,
        });
    }
    seq.extend(computed_name_evaluations);
    // #5437 (p-queue PQueue undefined-`.default` capture): a class EXPRESSION
    // that captures enclosing-scope locals AND reaches the shared-template
    // (`ClassRef`) path — i.e. one with heritage (`class extends t { … uses
    // n … }`) or evaluated at module top — must snapshot its decl-site capture
    // values, exactly like the class-DECLARATION path does
    // (`lower_decl/body_stmt.rs`). The `ClassExprFresh` path above carries
    // captures via `captured_args` at construction, but the shared-template
    // path produces a stable `ClassRef` constructed later through the runtime
    // construct path (`construct_registered_class_ref` →
    // `replay_registered_class_constructor`), which fills the synthesized
    // `__perry_cap_*` ctor params SOLELY from `CLASS_CAPTURE_VALUES`. Without a
    // registered snapshot those params arrive `undefined`. The Next.js route
    // bundle's p-queue `PQueue` (`c.default = class extends t { … queueClass:
    // n.default … }`, instantiated via `new (tH())()` → the runtime construct
    // path) read its captured module ref `n` (idx 1) as `undefined` and threw
    // `Cannot read properties of undefined (reading 'default')`. Emitting the
    // snapshot here mirrors the class-decl path's `RegisterClassCaptures` and
    // closes the gap for every heritage/module-top capturing class expression.
    //
    // Known limitation (matches the class-DECLARATION path): the snapshot is
    // keyed by `synthetic_name`, which is stable per source location, so it
    // occupies a single `CLASS_CAPTURE_VALUES` slot. A heritage class
    // expression re-evaluated with different captures (e.g. inside a function
    // called more than once) overwrites the previous snapshot; a `ClassRef`
    // from an earlier evaluation that is *constructed* after a later evaluation
    // would observe the newer capture values. The shared-template `ClassRef`
    // mechanism is name-keyed by design, so this is not made per-evaluation
    // here — the captured-at-construction `ClassExprFresh` path above is the
    // per-instance route. In practice the snapshot is written immediately
    // before the class is registered/constructed, so the common case (build
    // then construct, including the p-queue `PQueue` repro) is unaffected.
    if !captured_args.is_empty() {
        seq.push(Expr::RegisterClassCaptures {
            class_name: synthetic_name.clone(),
            captures: captured_args.clone(),
        });
    }
    // The shared-template path must obey the same source-order plan as the
    // fresh-object path. Computed names were all resolved above, but their
    // initializers still interleave with named fields and static blocks.
    seq.extend(template_static_init(
        &class_expr.class,
        &synthetic_name,
        &static_init_order,
        &named_statics,
        &named_static_offsets,
        &computed_statics,
        &static_block_names,
    ));
    if seq.is_empty() {
        Ok(Expr::ClassRef(synthetic_name))
    } else {
        seq.push(Expr::ClassRef(synthetic_name));
        Ok(Expr::Sequence(seq))
    }
}

/// Whether `class` has a static field with an initializer (whose `this` is
/// the class being defined).
fn has_static_field_initializer(class: &swc_ecma_ast::Class) -> bool {
    class.body.iter().any(|member| match member {
        swc_ecma_ast::ClassMember::ClassProp(prop) => prop.is_static && prop.value.is_some(),
        swc_ecma_ast::ClassMember::PrivateProp(prop) => prop.is_static && prop.value.is_some(),
        _ => false,
    })
}

/// The static initialization of a class expression's shared template, in
/// ClassBody order: named static fields, computed-key static fields and
/// static blocks (`static_init_order`), each against the template.
fn template_static_init(
    class: &ast::Class,
    synthetic_name: &str,
    static_init_order: &[ClassFreshStaticInit],
    named_statics: &[(String, Expr)],
    named_static_offsets: &[u32],
    computed_statics: &[(String, Expr)],
    static_block_names: &[String],
) -> Vec<Expr> {
    let synthetic_name = synthetic_name.to_string();
    let mut seq = Vec::new();
    for step in static_init_order.iter().copied() {
        match step {
            ClassFreshStaticInit::Named(index) => {
                let Some((name, value)) = named_statics.get(index as usize).cloned() else {
                    continue;
                };
                if static_accessor_can_own(&class.body, &name) {
                    seq.push(define_static_over_accessor(&synthetic_name, &name, value));
                    continue;
                }
                seq.push(Expr::StaticFieldSet {
                    byte_offset: named_static_offsets[index as usize],
                    class_name: synthetic_name.clone(),
                    field_name: name,
                    value: Box::new(value),
                });
            }
            ClassFreshStaticInit::Computed(index) => {
                let Some((slot, value)) = computed_statics.get(index as usize).cloned() else {
                    continue;
                };
                seq.push(Expr::RegisterClassStaticSymbol {
                    class_name: synthetic_name.clone(),
                    key_expr: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::ClassRef(synthetic_name.clone())),
                        property: slot,
                        byte_offset: 0,
                    }),
                    value_expr: Box::new(value),
                });
            }
            ClassFreshStaticInit::Block(index) => {
                let Some(block_name) = static_block_names.get(index as usize).cloned() else {
                    continue;
                };
                // The call stands at the static block it runs.
                let Some(block_offset) = class
                    .body
                    .iter()
                    .filter_map(|m| match m {
                        ast::ClassMember::StaticBlock(b) => Some(b.span.lo.0),
                        _ => None,
                    })
                    .nth(index as usize)
                else {
                    continue;
                };
                seq.push(Expr::StaticMethodCall {
                    callee_text: None,
                    byte_offset: block_offset,
                    class_name: synthetic_name.clone(),
                    method_name: block_name,
                    args: Vec::new(),
                });
            }
        }
    }
    seq
}
