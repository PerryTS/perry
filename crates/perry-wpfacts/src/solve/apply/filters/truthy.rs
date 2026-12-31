//! Truthiness filters, fulfilment, and the ⊤-if rules.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_truthy(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::FieldTruthy { key, test, dst } => {
                // Rule G2: `x` where `x.key` was truthy; rule G1: where
                // `x.key === b` (a Boolean constant) was decided. Reading `key` on
                // `null`/`undefined` throws, so neither reaches `dst`. Every
                // other primitive kind is judged like a token, per kind: its
                // read of `key` is GetV (7.3.2: ToObject, then the wrapper
                // prototype's chain; a String's own index and `length` keys),
                // the solver's primitive load (`builtins::prim_load`: builtin
                // members, program stores on the chain, a computed-key store,
                // replayed on a later store). The kind, with the host's
                // interval and constants, passes once that read may pass `test`.
                let strip = prim::NULL | prim::UNDEF;
                let mut kinds = prim & !strip;
                while kinds != 0 {
                    let k = kinds.isolate_lowest_one();
                    kinds &= !k;
                    let one = self.node_l("field-truthy-prim");
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(one, &[], k, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                    let read = self.node_l("field-truthy-prim-read");
                    self.cons(
                        read,
                        Cons::Guard {
                            test,
                            from: one,
                            dst,
                        },
                    );
                    self.cons(
                        one,
                        Cons::Load {
                            key,
                            dst: read,
                            region: self.read_region(),
                        },
                    );
                }
                for &t in toks {
                    if t == TOP {
                        self.add_tok(dst, t);
                        continue;
                    }
                    // The token's own read of `key` (the test's `Load`, on
                    // this token alone): it passes once that read may pass
                    // `test` (`guard::TRUTHY`: an object, function,
                    // ⊤, or any primitive kind but `undefined`/`null`/`false`;
                    // `IS_FALSE`: the `false` kind, ⊤; ...).
                    // The read depends on (token, key) alone: one pair per
                    // (token, key) for every test and output
                    // (`Model::ft_reads`); each test adds its own guard,
                    // which `cons` replays on what the read already holds.
                    let (one, read, fresh) = match self.ft_reads.get(&(t, key)) {
                        Some(&(one, read)) => (one, read, false),
                        None => {
                            let one = self.node_l("field-truthy-token");
                            self.add_tok(one, t);
                            let read = self.node_l("field-truthy-read");
                            self.ft_reads.insert((t, key), (one, read));
                            (one, read, true)
                        }
                    };
                    self.cons(
                        read,
                        Cons::Guard {
                            test,
                            from: one,
                            dst,
                        },
                    );
                    if fresh {
                        // A rule, not a one-off lookup: a later store on the
                        // chain (an `Object.prototype` member) re-runs it.
                        self.cons(
                            one,
                            Cons::Load {
                                key,
                                dst: read,
                                region: self.read_region(),
                            },
                        );
                    }
                }
            }
            Cons::KeySplit { split } => {
                let toks: Vec<Tok> = toks.iter().copied().collect();
                self.key_split_apply(split, &toks);
            }
            Cons::Objects { dst } => {
                // ToObject of an object is the object; a primitive's
                // wrapper is the caller's one `Guard` per kind (`to_object_into`).
                for &t in toks {
                    self.add_tok(dst, t);
                }
            }
            Cons::TypeofObject { function, dst } => {
                // Rule TYPEOF-CALL (13.5.3): [[Call]] decides "object" or
                // "function"; a token whose kind may go either way stays.
                for &t in toks {
                    let pass = t == TOP
                        || if function {
                            !crate::builtins::never_callable(self, t)
                        } else {
                            !self.typeof_function_tok(t)
                        };
                    if pass {
                        self.add_tok(dst, t);
                    }
                }
            }
            Cons::Fulfil { dst } => {
                // Nodes per (constraint, token); per-token read node is a planned follow-up (CWN).
                // A primitive has no `then` (27.2.1.3.2 step 8): it fulfils.
                if prim != 0 {
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
                for &t in toks {
                    if t == TOP {
                        self.add_tok(dst, t);
                        continue;
                    }
                    // The token's own read of `then` (steps 9-13): it fulfils
                    // as itself once that read may hold a value no call
                    // takes; a callable `then` adopts it (`builtins::adopt`).
                    let then_a = self.atom("then");
                    let then = Key::Named(then_a);
                    let one = self.node_l("fulfil-token");
                    self.add_tok(one, t);
                    let read = self.node_l("fulfil-then");
                    self.cons(
                        read,
                        Cons::Guard {
                            test: guard::NOT_CALLABLE,
                            from: one,
                            dst,
                        },
                    );
                    if crate::builtins::locked_chain_defines(self, t, then_a) {
                        // A native promise: its chain ends at a locked
                        // `then` (Promise.prototype.then), so the read is
                        // never the chain end's `undefined`; its own values
                        // (a stored `undefined` among them) count as they are.
                        let chain = self.node_l("fulfil-then-chain");
                        self.cons(chain, Cons::Defined { dst: read });
                        self.cons(
                            one,
                            Cons::Load {
                                key: then,
                                dst: chain,
                                region: self.read_region(),
                            },
                        );
                        let own = self.field_r(t, then_a);
                        self.edge(own, read);
                    } else {
                        self.cons(
                            one,
                            Cons::Load {
                                key: then,
                                dst: read,
                                region: self.read_region(),
                            },
                        );
                    }
                }
            }
            Cons::IterSelf { dst } => {
                // R-ITER-SELF: a primitive keeps the step it had (a String
                // has its own iterator; any other primitive throws).
                if prim != 0 {
                    let strs = self.nodes[n as usize].strs;
                    let saved = self.cur_range.replace(self.rg(n));
                    self.add_sy(dst, &[], prim, strs, self.nodes[n as usize].syms);
                    self.cur_range = saved;
                }
                for &t in toks {
                    // An array-like keeps its place: the runtime's array arm
                    // iterates it (`js_get_iterator`), and the consumers
                    // that hold it as their record's payload step it there.
                    // A Map or a Set has no such arm: its `@@iterator` makes
                    // the iterator that a payload holds.
                    let collection = self.tmpl_of(t).is_some_and(|tm| {
                        matches!(self.tmpls[tm as usize].kind,
                            TmplKind::BObj { what, .. } if crate::builtins::is_collection(what))
                    });
                    if t == TOP || (self.is_array_like(t) && !collection) {
                        self.add_tok(dst, t);
                        continue;
                    }
                    // The token's own `@@iterator` read: it is its own
                    // iterator once that read may hold a value GetIterator
                    // calls no closure for (`guard::ITER_SELF`).
                    let ia = self.atom(crate::builtins::WK_ITERATOR);
                    let one = self.node_l("iter-self-token");
                    self.add_tok(one, t);
                    let read = self.node_l("iter-self-method");
                    self.cons(
                        read,
                        Cons::Guard {
                            test: guard::ITER_SELF,
                            from: one,
                            dst,
                        },
                    );
                    if crate::builtins::locked_chain_defines(self, t, ia) {
                        // Its chain ends at a locked intrinsic `@@iterator`
                        // (a native function): only its own values count.
                        let chain = self.node_l("iter-self-chain");
                        self.cons(chain, Cons::Defined { dst: read });
                        self.cons(
                            one,
                            Cons::Load {
                                key: Key::Named(ia),
                                dst: chain,
                                region: self.read_region(),
                            },
                        );
                        let own = self.field_r(t, ia);
                        self.edge(own, read);
                    } else {
                        self.cons(
                            one,
                            Cons::Load {
                                key: Key::Named(ia),
                                dst: read,
                                region: self.read_region(),
                            },
                        );
                    }
                }
            }
            Cons::Falsy { dst } => {
                // ES ToBoolean: every object is truthy, so no object or
                // function token is the result; ⊤ is, as its falsy
                // primitives.
                let falsy = guard::prims(guard::FALSY);
                let mut p = prim & falsy;
                for &t in toks {
                    if t == TOP {
                        p |= falsy;
                    }
                }
                // Rule KEY2c, ECMA-262 7.1.2 ToBoolean: the one falsy String
                // is "": a host of constants without "" gives no String,
                // any other host "" alone.
                let str_falsy = p & prim::STR != 0;
                p &= !prim::STR;
                if p != 0 {
                    // TOP can add falsy numbers outside the known interval.
                    let own = !toks.iter().any(|&t| t == TOP);
                    let host = own.then(|| self.rg(n));
                    let saved = std::mem::replace(&mut self.cur_range, host);
                    self.add_prim(dst, p);
                    self.cur_range = saved;
                }
                if str_falsy {
                    let x = &self.nodes[n as usize];
                    let plain = !x.pts.contains_tok(TOP) && x.strs >= STRS_SET0;
                    let may_empty = !plain
                        || self
                            .str_atoms(x.strs)
                            .iter()
                            .any(|&a| match self.atom_span(a) {
                                Some(sp) => sp.may_empty(),
                                None => self.atom_is_mark(a) || self.atoms[a as usize].is_empty(),
                            });
                    if may_empty {
                        let e = self.atom("");
                        let s = self.str_set(&[e]);
                        let s = self.run_born(s);
                        self.add_s(dst, &[], prim::STR, s);
                    }
                }
            }
            Cons::TopIfAny { dst, from, reason } => {
                if !toks.is_empty() || prim != 0 {
                    if let Some(r) = reason {
                        self.add_top(dst, |m| m.reasons[r as usize].clone());
                        self.add_prim(dst, prim::ALL);
                    }
                    if from != dst {
                        self.edge(from, dst);
                    }
                }
            }
            Cons::RequireSpec { call } => {
                // R-SPEC: each string constant resolves once, as that
                // literal does, and each entry of a known part once, as the
                // names it may spell; any string, a token or ⊤ once as a
                // value no constant spells.
                let strs = self.nodes[n as usize].strs;
                let any_str = prim & prim::STR != 0 && crate::model::strs_unrestricted(strs);
                if prim & prim::STR != 0 && !any_str {
                    let atoms = self.flat_atoms(strs);
                    for a in atoms {
                        if self.require_spec_done.insert((call, Some(a))) {
                            self.with_b(|m| builtins::require_by_spec(m, call, Some(a)));
                        }
                    }
                }
                if (any_str || !toks.is_empty()) && self.require_spec_done.insert((call, None)) {
                    self.with_b(|m| builtins::require_by_spec(m, call, None));
                }
            }
            Cons::ImportSpec { call, loaders } => {
                // As RequireSpec: each string constant once, as that
                // literal; any string, a token or ⊤ once as a value no
                // constant spells. Other primitives convert to strings no
                // fallback outcome but the rejection takes.
                let strs = self.nodes[n as usize].strs;
                let any_str = prim & prim::STR != 0 && self.strs_any(strs);
                if prim & prim::STR != 0 && !any_str {
                    let atoms = self.flat_atoms(strs);
                    for a in atoms {
                        if self.require_spec_done.insert((call, Some(a))) {
                            self.with_b(|m| builtins::import_by_spec(m, call, Some(a), loaders));
                        }
                    }
                }
                if (any_str || !toks.is_empty()) && self.require_spec_done.insert((call, None)) {
                    self.with_b(|m| builtins::import_by_spec(m, call, None, loaders));
                }
            }
            Cons::TopIfTop { dst, reason } => {
                if toks.contains(&TOP) {
                    // An accessor unknown code installed: a value it holds.
                    self.add_top_bounded(
                        dst,
                        Some(crate::family_reach::TopBound::Propagated),
                        |m| m.reasons[reason as usize].clone(),
                    );
                    self.add_prim(dst, prim::ALL);
                }
            }
            _ => unreachable!(),
        }
    }
}
