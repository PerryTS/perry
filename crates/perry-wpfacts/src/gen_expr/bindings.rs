//! Local, global and `with` bindings.

use crate::model::*;
use crate::r#gen::{Fx, Gen};
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// HasBinding of a `with` object environment (9.1.1.2.1; perry-runtime
    /// object/with_env.rs `js_with_has_binding`): HasProperty( o, name ),
    /// then Get( o, @@unscopables ) and, on an object, Get( it, name ),
    /// ToBoolean'd. On a Proxy each runs its trap (`has`, `get`).
    fn with_has_binding(&mut self, o: NodeId, property: &str) {
        let a = self.m.atom(property);
        self.m.cons(
            o,
            Cons::HasProp {
                key: Key::Named(a),
                idx: NO_NODE,
                dst: NO_NODE,
            },
        );
        let us = self.m.atom("@@__perry_wk_unscopables");
        let u = self.load(o, Key::Named(us));
        self.load(u, Key::Named(a));
    }

    /// Reads and writes of locals, globals and `with` names.
    pub(in crate::gen_expr) fn expr_binding(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            // `__step_value` in its step's error arm: the throw completion.
            Expr::LocalGet(id) if self.step.arms.last() == Some(&(mi, *id, true)) => {
                let err = self.step.by_value[&(mi, *id)];
                self.region_read(fx, err)
            }
            // In the other arm: the value of a normal completion.
            Expr::LocalGet(id)
                if self.step.arms.last() == Some(&(mi, *id, false))
                    && self.step.value.contains_key(&(mi, *id)) =>
            {
                let val = self.step.value[&(mi, *id)];
                self.region_read(fx, val)
            }
            Expr::LocalGet(id) => match self.for_binding {
                Some((m, l, n)) if m == mi && l == *id => n,
                _ => {
                    // Rule R-OWNER-CV (`gen/owner_cv.rs`): an evaluation
                    // owner read after its store holds the evaluated class.
                    if let Some(n) = self.owner_post_store_read(fx, e) {
                        return self.region_read(fx, n);
                    }
                    // Rule WEB: the read's def-use web (`gen/webs.rs`).
                    let n = self.local_read(mi, crate::r#gen::webs::Site::expr(e), *id);
                    self.region_read(fx, n)
                }
            },
            // Program code never writes a `const` (lowering throws
            // `Assignment to constant variable`): `undefined` written into
            // one that was initialized is the compiler's release of a
            // private binding after its last read (`IteratorRecord::release`),
            // which no read sees.
            Expr::LocalSet(id, v)
                if matches!(v.as_ref(), Expr::Undefined)
                    && self.initialized_consts.contains(&(mi, *id)) =>
            {
                self.prim_node(prim::UNDEF)
            }
            Expr::LocalSet(id, v) => {
                // A method's home binding written apart from its declaration
                // (the generator transform splits `let __perry_method_home =
                // ClassMethodHome` of an async or generator method into a
                // hoisted box and this write): `super` in the step closure
                // names the same home as in the method (ECMA-262 10.2.5
                // MakeMethod, 13.3.7.1).
                if let (Expr::ClassMethodHome { .. }, Some(tm)) = (v.as_ref(), fx.class) {
                    self.class_homes.insert((mi, *id), tm);
                }
                if matches!(v.as_ref(), Expr::Array(x, _) if x.is_empty()) {
                    self.direct_arr = Some(crate::records::ArrBirth::Local(mi, *id));
                }
                let vn = self.expr_zs(fx, v);
                self.direct_arr = None;
                let vn = self.live_gate(fx, vn);
                // R-TRIP-BOUND: `x += k` at a capped site stores at most the
                // cap, and the assignment's value is the stored value.
                let vn = match self.trip_cap(e) {
                    Some((hi, _)) => self.clip_at_most(vn, hi),
                    None => vn,
                };
                let mut defs = self.local_def(mi, crate::r#gen::webs::Site::expr(e), *id);
                // A step's own write of its value parameter (the resume in
                // place) is a normal resume value (`StepSplits`).
                defs.extend(self.step.value.get(&(mi, *id)).copied());
                for l in defs {
                    match fx.guard {
                        Some((t, test)) => self.m.cons(
                            t,
                            Cons::Guard {
                                test,
                                from: vn,
                                dst: l,
                            },
                        ),
                        None => self.m.edge(vn, l),
                    }
                }
                let web = self.def_web(mi, crate::r#gen::webs::Site::expr(e), *id);
                self.narrowed_write_web(mi, *id, vn, web);
                self.last_local_set = Some((mi, *id, vn, fx.guard));
                self.last_local_set_web = web;
                vn
            }
            Expr::ScopedTemp { id, value, body } => {
                let vn = self.expr_zs(fx, value);
                for l in self.local_decl_def(mi, crate::r#gen::webs::Site::expr(e), *id) {
                    self.m.edge(vn, l);
                }
                self.narrowed_write(mi, *id, vn);
                self.expr_zs(fx, body)
            }
            Expr::GlobalGet(id) => {
                let has_real = self.modules[mi as usize]
                    .1
                    .globals
                    .iter()
                    .any(|g| g.id == *id);
                // Rule R-DEAD-REGION (C): a global name read in an `if`
                // arm (the rest after an exiting `if`) holds its values only
                // once the arm can run (`live_gate`), as a local read does.
                let n = if *id == 0 && !has_real {
                    let t = self.m.tok(TokKind::Builtin(BuiltinNs::Other));
                    self.tok_node(t)
                } else {
                    self.global(mi, *id)
                };
                self.live_gate(fx, n)
            }
            Expr::GlobalSet(id, v) => {
                let vn = self.expr(fx, v);
                let vn = self.live_gate(fx, vn);
                let g = self.global(mi, *id);
                self.m.edge(vn, g);
                vn
            }
            Expr::WithGet {
                object,
                property,
                fallback,
            } => {
                // E15: `with (o)` resolves names dynamically on `o`.
                let o = self.expr(fx, object);
                let r = self.m.reason("E15 with-statement object");
                self.m.cons(
                    o,
                    Cons::Hard {
                        kind: Hard::E15With,
                        reason: r,
                    },
                );
                self.with_has_binding(o, property);
                let a = self.m.atom(property);
                let out = self.load(o, Key::Named(a));
                let fb = self.expr(fx, fallback);
                self.m.edge(fb, out);
                out
            }
            Expr::WithSet {
                object,
                property,
                value,
                fallback,
                ..
            } => {
                let o = self.expr(fx, object);
                let r = self.m.reason("E15 with-statement object");
                self.m.cons(
                    o,
                    Cons::Hard {
                        kind: Hard::E15With,
                        reason: r,
                    },
                );
                self.with_has_binding(o, property);
                let v = self.expr(fx, value);
                let a = self.m.atom(property);
                self.store(
                    fx,
                    o,
                    Key::Named(a),
                    v,
                    format!("with.{property}"),
                    None,
                    false,
                );
                match fallback {
                    perry_hir::WithSetFallback::Local(id)
                    | perry_hir::WithSetFallback::SloppyImplicit(id) => {
                        let l = self.local_write(mi, *id);
                        self.m.edge(v, l);
                        self.narrowed_write(mi, *id, v);
                    }
                    _ => {}
                }
                v
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_binding"
            ),
        }
    }
}
