//! What a class definition registers: its dynamic parent, its captures and its computed members.

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// The registrations a class definition runs.
    pub(in crate::gen_expr) fn expr_class_registration(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::RegisterClassParentDynamic {
                class_name,
                parent_expr,
            } => {
                let p = self.expr(fx, parent_expr);
                let publish = |g: &mut Self| {
                    let tm = g.resolve_class_name(mi, class_name);
                    if !g.parent_to_cell(mi, class_name, tm, p) {
                        g.feed_parent(p, tm, "E11 dynamic class parent");
                    }
                };
                #[cfg(test)]
                self.packet_class_effect(
                    mi,
                    class_name,
                    crate::summary::packet::ClassAction::DynamicParent(p),
                    publish,
                );
                #[cfg(not(test))]
                publish(self);
                self.prim_node(prim::UNDEF)
            }
            // Rule R-OWNER-CV: a snapshot before the class's one evaluation,
            // which snapshots every capture again, reaches no read.
            Expr::RegisterClassCaptures { captures, .. } if self.owner_dead_snapshot(fx, e) => {
                for c in captures {
                    let _ = self.expr(fx, c);
                }
                self.prim_node(prim::UNDEF)
            }
            Expr::RegisterClassCaptures {
                class_name,
                captures,
            } => {
                for (i, c) in captures.iter().enumerate() {
                    let v = self.snapshot_read(fx, c);
                    let env = self.class_env(mi, class_name, i);
                    self.m.edge(v, env);
                }
                self.prim_node(prim::UNDEF)
            }
            // The refresh rewrites the evaluated class object's capture
            // array (and, for a class-environment class, its environment):
            // the slots the template's members read (`ClassCaptureValue`,
            // `ClassEnvGet`) and its evaluation's `captured_args` fill. A
            // class keeping per-instance snapshots receives them from that
            // array at `new <class value>()`, the same slots.
            Expr::RefreshClassExprCaptures {
                class_value,
                captures,
                ..
            } if self.owner_dead_snapshot(fx, e) => {
                for c in captures {
                    let _ = self.expr(fx, c);
                }
                self.expr(fx, class_value)
            }
            Expr::RefreshClassExprCaptures {
                class_value,
                captures,
                template,
                ..
            } => {
                let cv = self.expr(fx, class_value);
                for (i, c) in captures.iter().enumerate() {
                    let v = self.snapshot_read(fx, c);
                    let env = self.class_env(mi, template, i);
                    self.m.edge(v, env);
                }
                cv
            }
            Expr::ClassEnvGet {
                class_name, index, ..
            } => self.class_env(mi, class_name, *index as usize),
            Expr::ClassEnvSet {
                class_name,
                index,
                value,
                ..
            } => {
                let v = self.expr(fx, value);
                let env = self.class_env(mi, class_name, *index as usize);
                self.m.edge(v, env);
                v
            }
            Expr::ClassEnvStamp {
                instance,
                evaluation,
                ..
            } => {
                let i = self.expr(fx, instance);
                let _ = self.expr(fx, evaluation);
                i
            }
            // The evaluation the enclosing member of the class runs in
            // (perry-runtime class_env.rs `js_class_env_current`): the
            // evaluation recorded for the member's lexical brand, its static
            // owner or its receiver (`member_evaluation`), each a class value
            // of this class, or `undefined` while the class has had a single
            // evaluation and for its first one. Every evaluation of the class
            // is its class object here, the value `ClassRef` of the name has.
            Expr::ClassEnvCurrent { class_name } => {
                let out = self.tmp("class.evaluation");
                let c = self.class_value(mi, class_name);
                self.m.edge(c, out);
                let u = self.prim_node(prim::UNDEF);
                self.m.edge(u, out);
                out
            }
            Expr::ClassCaptureValue {
                class_name,
                index,
                fallback,
                ..
            } => {
                let env = self.class_env(mi, class_name, *index as usize);
                let out = self.tmp("capture");
                self.m.edge(env, out);
                if let Some(f) = fallback {
                    let v = self.expr(fx, f);
                    self.m.edge(v, out);
                }
                out
            }
            Expr::RegisterClassComputedMethod {
                class_name,
                key_expr,
                method_name,
                is_static,
                ..
            } => {
                // ECMA-262 15.4.4 / 13.2.5.4 ComputedPropertyName: ToPropertyKey
                // of the key value when the class is defined.
                let key_value = self.expr(fx, key_expr);
                self.to_property_key(key_value);
                let publish = |g: &mut Self| {
                    if let Some(tm) = g.resolve_class_name(mi, class_name) {
                        let holder = if *is_static {
                            g.m.tok(TokKind::ClassObj(tm))
                        } else {
                            g.m.tok(TokKind::Proto(tm))
                        };
                        let a = g.m.atom(method_name);
                        let src = g.m.field(holder, a);
                        let fa = g.m.field_any(holder);
                        g.m.edge(src, fa);
                    }
                };
                #[cfg(test)]
                self.packet_class_effect(
                    mi,
                    class_name,
                    crate::summary::packet::ClassAction::ComputedMethod {
                        key: key_value,
                        method: method_name.clone(),
                        is_static: *is_static,
                    },
                    publish,
                );
                #[cfg(not(test))]
                publish(self);
                self.prim_node(prim::UNDEF)
            }
            Expr::RegisterClassComputedAccessor {
                class_name,
                key_expr,
                getter_name,
                setter_name,
                is_static,
                ..
            } => {
                // ECMA-262 15.4.4 / 13.2.5.4 ComputedPropertyName: ToPropertyKey
                // of the key value when the class is defined.
                let key_value = self.expr(fx, key_expr);
                self.to_property_key(key_value);
                // Under a key that names one property key it is that key's
                // accessor, under any other key the accessor under a key not
                // known: both are installed with the class
                // (`Gen::named_computed`, rule CLS-ACC-ANY), nothing more here.
                let named = self.accessor_key(mi, key_expr).is_some();
                let publish = |_: &mut Self| {};
                #[cfg(not(test))]
                let _ = (class_name, getter_name, setter_name, is_static, named);
                #[cfg(test)]
                self.packet_class_effect(
                    mi,
                    class_name,
                    crate::summary::packet::ClassAction::ComputedAccessor {
                        key: key_value,
                        getter: getter_name.clone(),
                        setter: setter_name.clone(),
                        is_static: *is_static,
                        named,
                    },
                    publish,
                );
                #[cfg(not(test))]
                publish(self);
                self.prim_node(prim::UNDEF)
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_class_registration"
            ),
        }
    }
}
