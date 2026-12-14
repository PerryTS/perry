//! Callee kinds, native parents, and `new.target`.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_callees(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::ThisInst { call, ft } => {
                for &t in toks {
                    self.bind_layout(call, ft, Some(t), 0);
                }
                if prim != 0 {
                    self.bind_layout(call, ft, None, prim);
                }
            }
            // Rule PXCALL: a value of Proxy `p`'s target that may be
            // callable (not an ordinary object without [[Call]],
            // `no_call_tok`; a marker, ⊤ or a builtin may be one) gives `p`
            // its [[Call]]. A Proxy here reaches `proxy_apply` instead.
            Cons::ProxyCallee { p } => {
                if toks.iter().any(|&t| !self.no_call_tok(t)) {
                    self.proxy_callable(p);
                }
            }
            Cons::BuiltinCallee => {
                for &t in toks {
                    if self.per_receiver_callee(t) {
                        self.builtin_callee.insert(n);
                        let sites = self.callee_sites.get(&n).cloned().unwrap_or_default();
                        for (call, origin) in sites {
                            // R-TOP-ARM: no native model at a call whose
                            // callee holds ⊤.
                            if self.top_arm_skips(n, t, call) {
                                continue;
                            }
                            self.call_tok(call, t, Some(origin));
                        }
                    }
                }
            }
            Cons::NativeParent {
                tm,
                expected,
                reason,
            } => {
                // Rule NULLPARENT: a `null` among the values makes no
                // instance. ClassDefinitionEvaluation (ECMA-262 15.7.14 step
                // 8.b) gives the class object %Function.prototype% as its
                // [[Prototype]]; the derived [[Construct]] binds no `this`
                // before `super()` (10.2.2), and SuperCall finds no
                // constructor there and throws a TypeError (13.3.7.1 steps
                // 4-5). No instance exists under the null and nothing reaches
                // unknown code; the instances the other values make are the
                // only ones.
                let mut other = false;
                let mut class_parent = false;
                for &t in toks {
                    if t == expected {
                        continue;
                    }
                    match self.toks[t as usize] {
                        // A program class (`g[k] = P` lets the global name
                        // `Error` read `P`) is modeled code, not unknown
                        // code: `super()` follows the live edge and runs its
                        // constructor, the class object's [[Prototype]]
                        // receives it (`feed_parent`), and the instances'
                        // chain continues at its prototype object
                        // (ClassDefinitionEvaluation: protoParent is the
                        // value's `prototype`, which a class keeps
                        // non-writable). As for a name-linked program parent
                        // whose evaluated value is not one class
                        // (`settle_parent_values`), the instance is hard E11
                        // and its parent unsettled; nothing escapes. A class
                        // with `tm` on its own chain does not exist yet when
                        // the `extends` of `tm` is evaluated: never its value.
                        TokKind::ClassObj(p) => {
                            class_parent = true;
                            if !self.has_ancestor(p, tm) {
                                let own = self.tok(TokKind::Proto(self.constructor_origin(tm)));
                                let pn = self.proto_node(own);
                                let pp = self.tok(TokKind::Proto(self.constructor_origin(p)));
                                self.add_tok(pn, pp);
                            }
                        }
                        _ => {
                            self.escape(t, reason);
                            other = true;
                        }
                    }
                }
                if other || class_parent {
                    let inst = self.tok(TokKind::Obj(tm, NO_CTX));
                    if other {
                        self.escape(inst, reason);
                    }
                    self.mark_hard(inst, Hard::E11ReflectConstruct, reason);
                }
            }
            Cons::NewTargetHard { reason } => {
                for &t in toks {
                    match self.toks[t as usize] {
                        TokKind::ClassObj(tm) => {
                            let inst = self.tok(TokKind::Obj(tm, NO_CTX));
                            self.mark_hard(inst, Hard::E11ReflectConstruct, reason);
                        }
                        // DECISIONS 210: another unit's constructor function:
                        // the hard mark lands on its owner's layout (a census
                        // report); unpublished, the function escapes.
                        TokKind::Func(f, _) if self.foreign_ctor.contains_key(&f) => {
                            match self.foreign_ctor[&f] {
                                Some((_, tm)) => {
                                    let inst = self.tok(TokKind::Obj(tm, NO_CTX));
                                    self.mark_hard(inst, Hard::E11ReflectConstruct, reason);
                                }
                                None => self.escape(t, reason),
                            }
                        }
                        TokKind::Func(f, _) => {
                            let tm = self.fn_inst_template(f);
                            let inst = self.tok(TokKind::Obj(tm, NO_CTX));
                            self.fn_inst_proto_from(t, inst);
                            self.mark_hard(inst, Hard::E11ReflectConstruct, reason);
                        }
                        _ => {}
                    }
                }
            }
            _ => unreachable!(),
        }
    }
}
