//! A class expression's evaluation (rule C: one class object per evaluation).

use crate::r#gen::{Fx, Gen};
use crate::gen_expr::properties::stores::StoreOwner;
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// The static blocks of class expression `template` that one
    /// evaluation runs (`ClassFreshStaticInit::Block`, an index into the
    /// template's `__perry_static_init_N` functions in source order): a
    /// call of each with `this` the evaluated class object `cv`.
    fn fresh_static_blocks(
        &mut self,
        fx: &Fx,
        template: &str,
        order: &[perry_hir::ClassFreshStaticInit],
        cv: NodeId,
    ) {
        let mi = fx.module;
        let module = self.modules[mi as usize].1;
        let Some(c) = module.classes.iter().find(|c| c.name == template) else {
            return;
        };
        let blocks: Vec<u32> = c
            .static_methods
            .iter()
            .filter(|m| m.name.starts_with("__perry_static_init_"))
            .map(|m| m.id)
            .collect();
        for step in order {
            let perry_hir::ClassFreshStaticInit::Block(i) = step else {
                continue;
            };
            let Some(&f) = blocks
                .get(*i as usize)
                .and_then(|id| self.mods[mi as usize].funcs.get(id))
            else {
                continue;
            };
            let t = self.m.funcs[f as usize].token;
            let callee = self.tok_node(t);
            let _ = self.call_value(callee, ThisArg::Node(cv), vec![], vec![]);
        }
    }

    /// The first evaluation's own steps (`ClassExprFresh::
    /// shared_first_evaluation`), which codegen runs after the evaluation
    /// stored the shared class into its owner
    /// (`class_first_evaluation::lower`: `store_evaluation_owner`, then
    /// `first_init`). Rule R-OWNER-CV: the snapshot of the class's own
    /// captures in that sequence reads the owner after its store, so a
    /// capture that is the owner is the evaluated class `cv`, as
    /// `captured_args` is; never the owner's entry `undefined`.
    fn shared_first_init(
        &mut self,
        fx: &Fx,
        template: &str,
        owner: Option<u32>,
        cv: NodeId,
        s: &Expr,
    ) {
        let mi = fx.module;
        let steps: &[Expr] = match s {
            Expr::Sequence(steps) => steps,
            other => std::slice::from_ref(other),
        };
        for step in steps {
            match (step, owner) {
                (
                    Expr::RegisterClassCaptures {
                        class_name,
                        captures,
                    },
                    Some(o),
                ) if class_name == template && !self.cell_locals.contains(&(mi, o)) => {
                    for (i, c) in captures.iter().enumerate() {
                        let v = match c {
                            Expr::LocalGet(g) if *g == o => cv,
                            _ => self.snapshot_read(fx, c),
                        };
                        let env = self.class_env(mi, template, i);
                        self.m.edge(v, env);
                    }
                }
                _ => {
                    let _ = self.expr(fx, step);
                }
            }
        }
    }

    /// A class expression's evaluation.
    pub(in crate::gen_expr) fn expr_class_expr(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::ClassExprFresh {
                template,
                evaluation_owner,
                named_statics,
                computed_keys,
                computed_statics,
                static_init_order,
                captured_args,
                shared_first_evaluation,
                evaluated_parent,
                definition_steps,
                ..
            } => {
                let cv = self.class_value(mi, template);
                // Rule C (DECISIONS 251): one template, one class object per
                // evaluation. Rule ONCE: an expression whose first evaluation
                // is the shared class, evaluated at most once (at loop depth
                // 0 of an at-most-once body), has only that evaluation. An
                // inlined factory copies the expression, so two calls of it
                // are two evaluations of the template at one site each.
                let site = std::ptr::from_ref(e).addr();
                let only_site = self
                    .resolve_class_name(mi, template)
                    .is_none_or(|tm| *self.class_eval_site.entry(tm).or_insert(site) == site);
                let once = shared_first_evaluation.is_some()
                    && self.at_most_once_pos
                    && self.loop_depth == 0
                    && only_site;
                let publish = |g: &mut Self| {
                    if let Some(tm) = g.resolve_class_name(mi, template) {
                        g.m.tmpls[tm as usize].per_evaluation = true;
                    }
                };
                #[cfg(test)]
                if !once {
                    self.packet_class_effect(
                        mi,
                        template,
                        crate::summary::packet::ClassAction::PerEvaluation,
                        publish,
                    );
                }
                #[cfg(not(test))]
                if !once {
                    publish(self);
                }
                if let Some(id) = evaluation_owner {
                    // The class's self binding gets the class before its
                    // statics run. A binding the HIR made a cell (codegen's
                    // `store_evaluation_owner`) gets it in element 0, not in
                    // the binding: the binding holds the cell (DECISIONS 50).
                    let l = self.local(mi, *id);
                    if self.cell_locals.contains(&(mi, *id)) {
                        self.store(
                            fx,
                            l,
                            Key::any(),
                            cv,
                            "owner[0]=".into(),
                            StoreOwner {
                                owner: None,
                                birth: false,
                            },
                        );
                    } else {
                        self.m.edge(cv, l);
                        // The store happens before the statics run, so a
                        // narrowed read of the binding in them sees the class.
                        self.narrowed_write(mi, *id, cv);
                    }
                }
                for (name, v) in named_statics {
                    let vn = self.expr(fx, v);
                    // A `#x` is stored under the class's private key, which its
                    // reads use (ECMA-262 DefineField: PrivateFieldAdd).
                    let a = self.static_field_atom(mi, template, name);
                    self.store(
                        fx,
                        cv,
                        Key::Named(a),
                        vn,
                        format!("static.{name}"),
                        StoreOwner {
                            owner: None,
                            birth: false,
                        },
                    );
                }
                // ComputedPropertyName of each field (ECMA-262 15.7.10
                // ClassFieldDefinitionEvaluation): ToPropertyKey at class
                // definition.
                for (_, v) in computed_keys {
                    let k = self.expr(fx, v);
                    self.convert_to_property_key(k);
                }
                for (_, v) in computed_statics {
                    let vn = self.expr(fx, v);
                    self.store(
                        fx,
                        cv,
                        Key::any(),
                        vn,
                        "static[k]".into(),
                        StoreOwner {
                            owner: None,
                            birth: false,
                        },
                    );
                }
                // Each static block runs at this evaluation with `this` the
                // evaluated class object: codegen calls the template's block
                // function directly (`js_static_this_arm_value`), no lookup.
                self.fresh_static_blocks(fx, template, static_init_order, cv);
                for (i, a) in captured_args.iter().enumerate() {
                    // The environment is published after the evaluation's
                    // store into its self-binding, so the binding's capture
                    // is the evaluated class.
                    let v = match (evaluation_owner, a) {
                        (Some(o), perry_hir::Expr::LocalGet(g)) if g == o => cv,
                        _ => self.snapshot_read(fx, a),
                    };
                    let env = self.class_env(mi, template, i);
                    self.m.edge(v, env);
                }
                if let Some(s) = shared_first_evaluation {
                    self.shared_first_init(fx, template, *evaluation_owner, cv, s);
                }
                if let Some(p) = evaluated_parent {
                    let v = self.expr(fx, p);
                    let publish = |g: &mut Self| {
                        let tm = g.resolve_class_name(mi, template);
                        g.feed_parent(v, tm, "E11 class expression with an evaluated parent");
                    };
                    #[cfg(test)]
                    self.packet_class_effect(
                        mi,
                        template,
                        crate::summary::packet::ClassAction::EvaluatedParent(v),
                        publish,
                    );
                    #[cfg(not(test))]
                    publish(self);
                }
                for d in definition_steps {
                    let _ = self.expr(fx, d);
                }
                cv
            }
            Expr::ClassIsFirstEvaluation { value, .. } => {
                let _ = self.expr(fx, value);
                self.prim_node(prim::BOOL)
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_class_expr"
            ),
        }
    }
}
