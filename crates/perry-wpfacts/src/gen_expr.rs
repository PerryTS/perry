//! Constraint generation, part 2: expressions.
//!
//! `expr` returns the node holding the expression's value. The match in
//! `expr` has no wildcard arm: every HIR variant is either modeled here,
//! grouped as a primitive-only operation (`prim_op`), or fails closed
//! (`fail_closed`: operands escape to ⊤, the result is ⊤). A new HIR variant
//! is therefore a compile error, never a silent hole (design 3.5).

use crate::gen::{Fx, Gen};
use crate::model::*;
use perry_hir::{CompareOp, Expr, LogicalOp, UnaryOp};

mod calls;
mod classes;
mod literals;
mod properties;

/// The sink reason of an unmodeled construct's operands (`Gen::fail_closed`).
pub(crate) const UNMODELED_OPERAND: &str = "operand of unmodeled HIR construct";

impl<'a> Gen<'a> {
    pub(crate) fn tmp(&mut self, what: &'static str) -> NodeId {
        let n = self.m.node_l(what);
        self.m.own(n);
        n
    }

    pub(crate) fn tok_node(&mut self, t: Tok) -> NodeId {
        let n = self.m.node_l("tok");
        self.m.own(n);
        self.m.add_tok(n, t);
        n
    }

    /// An eval-like source site runs interpreted code when its body runs
    /// (`Cons::InterpRuns`), not from the start of the solve.
    pub(crate) fn interp_site(&mut self, why: &str) {
        let gt = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
        let n = self.tok_node(gt);
        let r = self.m.reason(why);
        self.m.cons(n, Cons::InterpRuns { reason: r });
    }

    pub(crate) fn to_sink(&mut self, v: NodeId, why: &str) {
        let r = self.m.reason(why);
        self.m.sink_node(v, r);
    }

    /// Operands only ever read as primitives by the runtime: objects get the
    /// protocol touch (ToPrimitive / toString …), functions escape (the
    /// runtime may call them back).
    pub(crate) fn prim_op(
        &mut self,
        fx: &Fx,
        operands: &[&Expr],
        result: u16,
        why: &str,
        proto: Protocol,
    ) -> NodeId {
        let r = self.m.reason(why);
        for o in operands {
            let v = self.expr(fx, o);
            self.m.cons(
                v,
                Cons::Implicit {
                    reason: r,
                    proto,
                    region: self.m.thrown,
                },
            );
        }
        let out = self.tmp("primop");
        self.m.add_prim(out, result);
        out
    }

    /// A primitive operation whose result may be a runtime container of
    /// primitives (path.parse, os.cpus, process.memoryUsage …).
    pub(crate) fn prim_box_op(
        &mut self,
        fx: &Fx,
        operands: &[&Expr],
        why: &str,
        proto: Protocol,
    ) -> NodeId {
        let out = self.prim_op(fx, operands, prim::ALL, why, proto);
        let tm = self.new_bobj_template(fx.module, "primbox");
        let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
        let fa = self.m.field_any(t);
        self.m.add_prim(fa, prim::ALL);
        // Nested containers (os.cpus() elements ...) are the site's own.
        self.m.add_tok(fa, t);
        self.m.add_tok(out, t);
        out
    }

    /// Fail closed: every operand escapes, the result is ⊤.
    /// The node a conditional's test reads and the guards of its two
    /// branches: a comparison with `undefined`/`null` tests its operand,
    /// anything else tests its own value's truthiness.
    pub(crate) fn guard_test(&mut self, fx: &Fx, condition: &Expr) -> (NodeId, u8, u8) {
        use crate::model::guard::*;
        if let Expr::Compare {
            op, left, right, ..
        } = condition
        {
            let (operand, nil) = match (left.as_ref(), right.as_ref()) {
                (x, Expr::Undefined) | (Expr::Undefined, x) => (Some(x), Expr::Undefined),
                (x, Expr::Null) | (Expr::Null, x) => (Some(x), Expr::Null),
                _ => (None, Expr::Undefined),
            };
            if let Some(x) = operand {
                let strict_undef = matches!(nil, Expr::Undefined);
                let tests = match op {
                    CompareOp::Eq if strict_undef => Some((UNDEF, NOT_UNDEF)),
                    CompareOp::Ne if strict_undef => Some((NOT_UNDEF, UNDEF)),
                    CompareOp::LooseEq => Some((NULLISH, NOT_NULLISH)),
                    CompareOp::LooseNe => Some((NOT_NULLISH, NULLISH)),
                    _ => None,
                };
                if let Some((then_test, else_test)) = tests {
                    let v = self.expr_zs(fx, x);
                    return (v, then_test, else_test);
                }
            }
        }
        (self.expr_zs(fx, condition), TRUTHY, FALSY)
    }

    /// Rule R2 (ECMA-262 14.6.2: an `if`'s branch runs only when its
    /// test selects it): inside a branch whose test is a presence test
    /// (`x === undefined`, `x !== undefined`, `x == null`, `x != null`),
    /// a read of a local or of `this` holds the read node's values only
    /// once the tested value can select the branch (`Cons::Guard`, the
    /// gate the branch's local writes already pass). A branch the test
    /// never selects reads nothing: its calls find no receiver or callee,
    /// its stores no object, so none of its effects apply. The gate opens
    /// once and stays open (values only grow), so the fixpoint is the same
    /// one. `PERRY_FACTS_GUARD_REGIONS=0` turns it off.
    pub(crate) fn region_read(&mut self, fx: &Fx, n: NodeId) -> NodeId {
        let n = self.presence_read(fx, n);
        let g = self.live_gate(fx, n);
        if g != n {
            // The gated read is a read of the same name (`Model::name_of`).
            let name = self.m.name_of.get(&n).copied().unwrap_or(n);
            self.m.name_of.insert(g, name);
        }
        g
    }

    /// DEADARM (ECMA-262 14.6.2): `n` as seen inside the innermost `if`
    /// arm, which runs only once its test can select it: its values pass
    /// once the arm's `live` node holds one (`Fx::live`). The gate opens
    /// once and stays open (values only grow). `PERRY_FACTS_DEADARM=0`
    /// turns it off.
    pub(crate) fn live_gate(&mut self, fx: &Fx, n: NodeId) -> NodeId {
        let Some(l) = fx.live else {
            return n;
        };
        let g = self.tmp("live-read");
        self.zs_carrier(g);
        self.m.cons(
            l,
            Cons::Guard {
                test: crate::model::guard::NOT_UNDEF,
                from: n,
                dst: g,
            },
        );
        g
    }

    /// DEADARM: the `live` node of an `if` arm whose test node is `t` and
    /// selecting test `test`, inside the arm `fx` (outer `live`, or none:
    /// a body's own statements always run once the body does).
    pub(crate) fn arm_live(&mut self, fx: &Fx, t: NodeId, test: u8) -> Option<NodeId> {
        if !dead_arm_on() {
            return fx.live;
        }
        let from = match fx.live {
            Some(l) => l,
            None => self.prim_node(crate::model::prim::TRUE),
        };
        let l = self.tmp("arm-live");
        self.m.arm_live.insert(l);
        self.m.cons(t, Cons::Guard { test, from, dst: l });
        Some(l)
    }

    fn presence_read(&mut self, fx: &Fx, n: NodeId) -> NodeId {
        use crate::model::guard::*;
        let Some((t, test)) = fx.guard else {
            return n;
        };
        if !matches!(test, UNDEF | NOT_UNDEF | NULLISH | NOT_NULLISH) || !guard_regions_on() {
            return n;
        }
        let g = self.tmp("guard-read");
        self.zs_carrier(g);
        self.m.cons(
            t,
            Cons::Guard {
                test,
                from: n,
                dst: g,
            },
        );
        g
    }

    pub(crate) fn fail_closed(&mut self, fx: &Fx, e: &Expr, name: &str) -> NodeId {
        let why = format!("{UNMODELED_OPERAND} {name}");
        let mut kids: Vec<&Expr> = Vec::new();
        perry_hir::walker::walk_expr_children(e, &mut |c| kids.push(c));
        for c in kids {
            let v = self.expr(fx, c);
            self.to_sink(v, &why);
        }
        self.m
            .top_val(&format!("result of unmodeled HIR construct {name}"))
    }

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

    pub(crate) fn load(&mut self, recv: NodeId, key: Key) -> NodeId {
        let dst = self.tmp("load");
        self.m.cons(recv, Cons::Load { key, dst });
        dst
    }

    /// The values `Object.values` / `Object.entries` read from `recv`:
    /// EnumerableOwnProperties takes the keys of `[[OwnPropertyKeys]]` and
    /// `[[Get]]`s each one, so an inherited member (Object.prototype's
    /// `constructor` and methods) is never among them (`Cons::OwnValues`).
    pub(crate) fn own_values(&mut self, recv: NodeId) -> NodeId {
        let dst = self.tmp("ownvalues");
        self.m.cons(recv, Cons::OwnValues { dst });
        dst
    }

    /// The keys `Object.entries` reads from `recv` (`Cons::OwnKeys`).
    pub(crate) fn own_keys(&mut self, recv: NodeId) -> NodeId {
        let dst = self.tmp("ownkeys");
        self.m.cons(recv, Cons::OwnKeys { dst });
        dst
    }

    /// Rule RP2: what the protocol arm of a guarded iterator record sees of
    /// `v` (`Cons::RecordEntry`).
    pub(crate) fn record_entry(&mut self, v: NodeId) -> NodeId {
        let dst = self.tmp("recordentry");
        self.m.cons(v, Cons::RecordEntry { dst });
        dst
    }

    /// Every node an expression makes belongs to the function walking it.
    pub(crate) fn expr(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let prev = std::mem::replace(&mut self.m.cur_fn, fx.f);
        let zs_ok = std::mem::take(&mut self.zs_ok);
        let seq = self.expr_seq;
        self.expr_seq += 1;
        let member_ops = self.member_ops.len();
        let pos0 = match self.m.stop_top.as_mut() {
            Some(s) => {
                let p0 = (s.gen_pos, s.gen_kind);
                s.gen_kind = crate::topstop::expr_kind(e);
                if let Some(k) = crate::topstop::unlocated_kind(e) {
                    *s.self_gap.entry(k).or_default() += 1;
                    if std::env::var("PERRY_HIRPOS_SAMPLE").is_ok_and(|v| v == k) {
                        let d = format!("{e:?}");
                        let path = s.paths.get(fx.module as usize).map_or("", |p| p.as_str());
                        eprintln!(
                            "HPSAMPLE {k} m{} {path} near {} {}",
                            fx.module,
                            s.gen_pos.1,
                            &d[..d.len().min(600)]
                        );
                    }
                }
                if let Some(o) = crate::topstop::expr_offset(e) {
                    s.gen_pos = (fx.module, o);
                }
                Some(p0)
            }
            None => None,
        };
        let n = self.expr_inner(fx, e);
        if let (Some(p0), Some(s)) = (pos0, self.m.stop_top.as_mut()) {
            (s.gen_pos, s.gen_kind) = p0;
        }
        self.member_op_class(fx.module, e, member_ops);
        // A namespace pair's argument (`namespace_pair`): the pair is built
        // from one argument list (perry-hir `try_patched_builtin_call`), so
        // the intrinsic arm holds each argument once, as subtrees that do not
        // nest (each is evaluated once, ECMA-262 13.3.8.1). A structural
        // match found while this expression was walked (at or after `seq`)
        // lies inside it: when this expression is itself an argument, that
        // match is part of it, not another argument (`Math.max(h(f()), f())`:
        // the inner `f()` is not the second argument), so it is dropped and
        // the argument it took is matched again by what follows.
        if let Some(pa) = self.pair_args.as_mut() {
            if let Some(i) = pa
                .iter()
                .position(|(a, s)| s.is_none() && perry_hir::stable_hash::same_expr_structure(a, e))
            {
                for (_, s) in pa.iter_mut() {
                    if s.is_some_and(|(_, q)| q >= seq) {
                        *s = None;
                    }
                }
                pa[i].1 = Some((n, seq));
            }
        }
        self.zs_mark(n, zs_ok);
        self.note_element_value(fx, e, n);
        if self.diagnostic.is_some() {
            self.diagnostic_expr(fx, e, n);
        }
        self.m.cur_fn = prev;
        n
    }

    fn expr_inner(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::Undefined => self.prim_node(prim::UNDEF),
            Expr::Null => self.prim_node(prim::NULL),
            Expr::Bool(true) => self.prim_node(prim::TRUE),
            Expr::Bool(false) => self.prim_node(prim::FALSE),
            Expr::Number(v) => self.num_literal(*v),
            Expr::Integer(v) => self.num_literal(*v as f64),
            Expr::BigInt(_) => self.prim_node(prim::BIGINT),
            Expr::String(s) => self.str_literal(s),
            Expr::WtfString(_) => self.prim_node(prim::STR),
            Expr::I18nString { params, .. } => {
                let ops: Vec<&Expr> = params.iter().map(|(_, e)| e.as_ref()).collect();
                self.prim_op(fx, &ops, prim::STR, "i18n param", Protocol::ToPrimitive)
            }
            // `__step_value` in its step's error arm: the throw completion.
            Expr::LocalGet(id) if self.step.arms.last() == Some(&(mi, *id)) => {
                let err = self.step.by_value[&(mi, *id)];
                self.region_read(fx, err)
            }
            Expr::LocalGet(id) => match self.for_binding {
                Some((m, l, n)) if m == mi && l == *id => n,
                _ => {
                    let n = match self.narrowed_read(mi, *id) {
                        Some(n) => n,
                        None => self.local(mi, *id),
                    };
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
                if matches!(v.as_ref(), Expr::Array(x, _) if x.is_empty()) {
                    self.direct_arr = Some(crate::records::ArrBirth::Local(mi, *id));
                }
                let vn = self.expr_zs(fx, v);
                self.direct_arr = None;
                let vn = self.live_gate(fx, vn);
                let l = self.local_write(mi, *id);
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
                self.narrowed_write(mi, *id, vn);
                self.last_local_set = Some((mi, *id, vn, fx.guard));
                vn
            }
            Expr::ScopedTemp { id, value, body } => {
                let vn = self.expr_zs(fx, value);
                let l = self.local(mi, *id);
                self.m.edge(vn, l);
                self.narrowed_write(mi, *id, vn);
                self.expr_zs(fx, body)
            }
            Expr::GlobalGet(id) => {
                let has_real = self.modules[mi as usize]
                    .1
                    .globals
                    .iter()
                    .any(|g| g.id == *id);
                if *id == 0 && !has_real {
                    let t = self.m.tok(TokKind::Builtin(BuiltinNs::Other));
                    self.tok_node(t)
                } else {
                    self.global(mi, *id)
                }
            }
            Expr::GlobalSet(id, v) => {
                let vn = self.expr(fx, v);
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
            Expr::Update { id, op, .. } => {
                let l = match self.narrowed_read(mi, *id) {
                    Some(n) => n,
                    None => self.local(mi, *id),
                };
                let r = self.m.reason("ToNumeric");
                self.m.cons(
                    l,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: self.m.thrown,
                    },
                );
                let out = self.tmp("update");
                let step = match op {
                    perry_hir::UpdateOp::Increment => 1,
                    perry_hir::UpdateOp::Decrement => -1,
                };
                self.range_rule(crate::model::RangeOp::Step(step), l, None, out);
                self.m.cons(
                    l,
                    Cons::Arith {
                        dst: out,
                        other: crate::model::NO_NODE,
                    },
                );
                let w = self.local_write(mi, *id);
                self.m.edge(out, w);
                self.narrowed_write(mi, *id, out);
                out
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let shift = matches!(op, perry_hir::BinaryOp::UShr);
                let out = self.tmp("binary");
                let r = self.m.reason("ToPrimitive operand");
                let l = self.expr_zs(fx, left);
                let rv = self.expr_zs(fx, right);
                {
                    use crate::model::RangeOp as R;
                    use perry_hir::BinaryOp as B;
                    let rop = match op {
                        B::Add => Some(R::Add),
                        B::Sub => Some(R::Sub),
                        B::Mul => Some(R::Mul),
                        B::Mod => Some(R::Mod),
                        B::BitAnd => Some(R::BitAnd),
                        B::BitOr => Some(R::BitOr),
                        B::BitXor => Some(R::BitXor),
                        B::Shl => Some(R::Shl),
                        B::Shr => Some(R::Shr),
                        B::UShr => Some(R::UShr),
                        B::Div | B::Pow => None,
                    };
                    // Every Number `out` holds is the operator's: without a
                    // rule (`/`, `**`) it is ⊤ by the fail-closed default.
                    if let Some(rop) = rop {
                        self.range_rule(rop, l, Some(rv), out);
                    }
                }
                for v in [l, rv] {
                    self.m.cons(
                        v,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::ToPrimitive,
                            region: self.m.thrown,
                        },
                    );
                }
                if matches!(op, perry_hir::BinaryOp::Add) {
                    // ECMA-262 13.15.3: after ToPrimitive a String operand
                    // concatenates, so a String operand makes the result a
                    // String, and the numeric kinds of one operand reach
                    // the result only when the other may be no String.
                    use crate::model::guard::NOT_STR;
                    let nl = self.tmp("plus-num");
                    let nr = self.tmp("plus-num");
                    self.m.cons(
                        l,
                        Cons::Plus {
                            str: out,
                            num: nl,
                            other: rv,
                            right: false,
                        },
                    );
                    self.m.cons(
                        rv,
                        Cons::Plus {
                            str: out,
                            num: nr,
                            other: l,
                            right: true,
                        },
                    );
                    self.m.cons(
                        rv,
                        Cons::Guard {
                            test: NOT_STR,
                            from: nl,
                            dst: out,
                        },
                    );
                    self.m.cons(
                        l,
                        Cons::Guard {
                            test: NOT_STR,
                            from: nr,
                            dst: out,
                        },
                    );
                } else {
                    for (v, other) in [(l, rv), (rv, l)] {
                        self.m.cons(v, Cons::Arith { dst: out, other });
                    }
                }
                if shift {
                    // `>>>` is never a BigInt result (TypeError instead).
                    self.m.add_prim(out, prim::NUM);
                }
                out
            }
            Expr::Unary { op, operand } => match op {
                UnaryOp::Not => {
                    let _ = self.expr_zs(fx, operand);
                    self.prim_node(prim::BOOL)
                }
                UnaryOp::Pos => {
                    self.prim_op(fx, &[operand], prim::NUM, "ToNumber", Protocol::ToPrimitive)
                }
                _ => {
                    let v = self.expr_zs(fx, operand);
                    let r = self.m.reason("ToNumeric");
                    self.m.cons(
                        v,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::ToPrimitive,
                            region: self.m.thrown,
                        },
                    );
                    let out = self.tmp("unary");
                    let rop = match op {
                        UnaryOp::Neg => crate::model::RangeOp::Neg,
                        _ => crate::model::RangeOp::BitNot,
                    };
                    self.range_rule(rop, v, None, out);
                    self.m.cons(
                        v,
                        Cons::Arith {
                            dst: out,
                            other: crate::model::NO_NODE,
                        },
                    );
                    out
                }
            },
            Expr::Compare {
                op, left, right, ..
            } => self.compare_expr(fx, op, left, right),
            Expr::Logical {
                op, left, right, ..
            } => {
                let plan = match op {
                    LogicalOp::And => self.own_guard_plan(left, crate::gen::Region::Expr(right)),
                    LogicalOp::Or => match left.as_ref() {
                        Expr::Unary {
                            op: UnaryOp::Not,
                            operand,
                        } => self.own_guard_plan(operand, crate::gen::Region::Expr(right)),
                        _ => None,
                    },
                    _ => None,
                };
                let l = self.expr_zs(fx, left);
                let own = self.own_guard_arm(plan, l);
                let k = match op {
                    LogicalOp::And => self.narrow_guard(fx, left, true),
                    LogicalOp::Or => self.narrow_guard(fx, left, false),
                    LogicalOp::Coalesce => 0,
                };
                let r = self.expr_zs(fx, right);
                self.narrow_pop(k);
                self.own_guard_done(own);
                let out = self.tmp("logical");
                // `l ?? r` is `l` when it is not nullish; `l && r` is `l`
                // when it is falsy.
                match op {
                    LogicalOp::Coalesce => self.m.cons(l, Cons::NotNullish { dst: out }),
                    LogicalOp::And => self.m.cons(l, Cons::Falsy { dst: out }),
                    LogicalOp::Or => self.m.edge(l, out),
                }
                // The right operand is the result only when the left one
                // selects it.
                let test = match op {
                    LogicalOp::And => crate::model::guard::TRUTHY,
                    LogicalOp::Or => crate::model::guard::FALSY,
                    LogicalOp::Coalesce => crate::model::guard::NULLISH,
                };
                self.m.cons(
                    l,
                    Cons::Guard {
                        test,
                        from: r,
                        dst: out,
                    },
                );
                out
            }
            // MATHB1B R2: the namespace pair (`namespace_pair`).
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } if self.m.ns_pairs && matches!(condition.as_ref(), Expr::NamespacePatched(_)) => {
                let Expr::NamespacePatched(ns) = condition.as_ref() else {
                    unreachable!()
                };
                self.namespace_pair(fx, ns, then_expr, else_expr)
            }
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                let plan = self.own_guard_plan(condition, crate::gen::Region::Expr(then_expr));
                let (t, then_test, else_test) = self.guard_test(fx, condition);
                let own = self.own_guard_arm(plan, t);
                let k = self.narrow_guard(fx, condition, true);
                let a = self.expr_zs(fx, then_expr);
                self.narrow_pop(k);
                self.own_guard_done(own);
                let k = self.narrow_guard(fx, condition, false);
                let b = self.expr_zs(fx, else_expr);
                self.narrow_pop(k);
                let out = self.tmp("cond");
                self.m.cons(
                    t,
                    Cons::Guard {
                        test: then_test,
                        from: a,
                        dst: out,
                    },
                );
                self.m.cons(
                    t,
                    Cons::Guard {
                        test: else_test,
                        from: b,
                        dst: out,
                    },
                );
                out
            }
            Expr::TypeOf(x) => {
                let _ = self.expr_zs(fx, x);
                self.prim_node(prim::STR)
            }
            Expr::Void(x) => {
                let _ = self.expr_zs(fx, x);
                self.prim_node(prim::UNDEF)
            }
            Expr::Sequence(es) => {
                let mut last = self.prim_node(prim::UNDEF);
                // A direct write in one element is what the later elements
                // read (`narrow_assigned_expr`); the narrowings end with the
                // sequence.
                let mut pushed = 0;
                for (k, x) in es.iter().enumerate() {
                    self.last_local_set = None;
                    last = self.expr_zs(fx, x);
                    if k + 1 < es.len() {
                        pushed += self.narrow_assigned_expr(fx, x);
                    }
                }
                self.narrow_pop(pushed);
                last
            }
            Expr::InstanceOf { expr, ty, ty_expr } => {
                let lhs = self.expr(fx, expr);
                // The right-hand side is a value: the dynamic type
                // expression, the user class `ty` names (codegen
                // `class_ids`: a local or imported user class, called with
                // its class value), else the global binding `ty` names,
                // which this program site reads (owner 2026-11-24 RTREAD
                // (B): it sees the program's store there).
                // InstanceofOperator runs its `@@hasInstance` (GetMethod)
                // either way.
                let rhs = match ty_expr {
                    Some(t) => Some(self.expr(fx, t)),
                    None => self
                        .instanceof_class(mi, ty)
                        .or_else(|| self.global_binding(ty)),
                };
                if let Some(tv) = rhs {
                    // Symbol.hasInstance is a protocol method, called with
                    // the left-hand side.
                    let r = self.m.reason("Symbol.hasInstance");
                    self.m.cons(
                        tv,
                        Cons::HasInstance {
                            reason: r,
                            arg: lhs,
                        },
                    );
                }
                self.prim_node(prim::BOOL)
            }
            Expr::In { property, object } => {
                let p = self.expr(fx, property);
                self.to_property_key(p);
                // HasProperty on a Proxy runs its `has` trap.
                let o = self.expr(fx, object);
                let (key, idx) = match property.as_ref() {
                    Expr::String(s) => (Key::Named(self.m.atom(s)), NO_NODE),
                    _ => (Key::any(), p),
                };
                // Rule R-IN: the result is what HasProperty may answer
                // for the values of `o` (`Model::has_prop_result`).
                let dst = self.tmp("in");
                self.m.cons(o, Cons::HasProp { key, idx, dst });
                self.raise_on(o);
                dst
            }
            Expr::Await(x, _) => {
                // 27.7.5.3 Await: a rejection resumes the body with a throw
                // completion at the await, into its region (R-JOBTHROW).
                let v = self.expr(fx, x);
                let (out, rj) = self.awaited_r(v);
                let r = self.region();
                if rj != r {
                    self.m.edge(rj, r);
                }
                out
            }
            Expr::Yield { value, .. } => {
                if let Some(v) = value {
                    let vn = self.expr(fx, v);
                    self.to_sink(vn, "untransformed yield");
                }
                self.m.top_val("untransformed yield result")
            }

            Expr::PropertyGet { .. } | Expr::PropertySet { .. } | Expr::PropertyUpdate { .. } => {
                self.expr_named_property(fx, e)
            }
            Expr::PutValueSet { .. } => self.expr_put_value(fx, e),
            Expr::BufferLength(..)
            | Expr::IndexGet { .. }
            | Expr::RegionOut { .. }
            | Expr::Uint8ArrayGet { .. }
            | Expr::BufferIndexGet { .. }
            | Expr::IndexSet { .. }
            | Expr::Uint8ArraySet { .. }
            | Expr::BufferIndexSet { .. }
            | Expr::IndexUpdate { .. } => self.expr_element(fx, e),
            Expr::Delete(..) => self.expr_delete(fx, e),

            Expr::Object(..)
            | Expr::EnumImage { .. }
            | Expr::ObjectSpread { .. }
            | Expr::ObjectAssign { .. }
            | Expr::ObjectRest { .. }
            | Expr::Array(..)
            | Expr::ArraySpread(..) => self.expr_literal(fx, e),

            Expr::Call { .. }
            | Expr::RegionCall { .. }
            | Expr::CallSpread { .. }
            | Expr::FuncRef(..)
            | Expr::ExternFuncRef { .. }
            | Expr::Closure { .. } => self.expr_call(fx, e),

            Expr::New { .. }
            | Expr::LiteralChunks(..)
            | Expr::LiteralChunkObject
            | Expr::LiteralSlotInit { .. }
            | Expr::NewDynamic { .. }
            | Expr::NewDynamicSpread { .. }
            | Expr::NewTarget => self.expr_construct(fx, e),
            Expr::ClassRef(..)
            | Expr::EnumMember { .. }
            | Expr::StaticFieldGet { .. }
            | Expr::StaticFieldSet { .. }
            | Expr::ClassStaticSymbolSet { .. }
            | Expr::RegisterClassStaticSymbol { .. }
            | Expr::StaticMethodCall { .. } => self.expr_class_static(fx, e),
            Expr::RegisterClassParentDynamic { .. }
            | Expr::RegisterClassCaptures { .. }
            | Expr::RefreshClassExprCaptures { .. }
            | Expr::ClassEnvGet { .. }
            | Expr::ClassEnvSet { .. }
            | Expr::ClassEnvStamp { .. }
            | Expr::ClassEnvCurrent { .. }
            | Expr::ClassCaptureValue { .. }
            | Expr::RegisterClassComputedMethod { .. }
            | Expr::RegisterClassComputedAccessor { .. } => self.expr_class_registration(fx, e),
            Expr::ClassExprFresh { .. } | Expr::ClassIsFirstEvaluation { .. } => {
                self.expr_class_expr(fx, e)
            }
            Expr::SetFunctionPrototype { .. }
            | Expr::RegisterPrototypeMethod { .. }
            | Expr::RegisterFunctionPrototypeMethod { .. }
            | Expr::GetFunctionPrototypeMethod { .. } => self.expr_function_proto(fx, e),
            Expr::This
            | Expr::ModuleTopThis
            | Expr::SuperCall(..)
            | Expr::SuperCallSpread(..)
            | Expr::SuperMethodCall { .. }
            | Expr::SuperMethodCallSpread { .. }
            | Expr::SuperPropertyGet { .. }
            | Expr::SuperPropertySet { .. } => self.expr_this_super(fx, e),

            // ----------------------------------------------- the rest
            _ => self.expr_rest(fx, e),
        }
    }
}
/// `PERRY_FACTS_GUARD_REGIONS=0`: branch reads are not gated (rule R2 off).
fn dead_arm_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_DEADARM").as_deref() != Ok("0"))
}

fn guard_regions_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_GUARD_REGIONS").as_deref() != Ok("0"))
}
