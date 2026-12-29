//! Branch gates: the guard a conditional's test selects, rule R2 presence
//! reads and DEADARM `live` gates.

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::{CompareOp, Expr};

impl<'a> Gen<'a> {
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
        self.m.nodes[g as usize].set_relay(true);
        self.m.cons(
            l,
            Cons::Guard {
                test: crate::model::guard::NOT_UNDEF,
                from: n,
                dst: g,
            },
        );
        self.m.gate_src.insert(
            g,
            crate::model::GateSrc {
                from: n,
                live: Some(l),
            },
        );
        g
    }

    /// DEADARM-CALL (ECMA-262 14.6.2, 7.3.14 Call, 7.3.15 Construct, 14.14):
    /// the callee or receiver `n` a call or a `new` in an `if` arm runs on,
    /// or the value a `throw` there completes with: nothing until the arm
    /// can run. A read of a local or of `this` is that gate already; a name
    /// the source fixes (a function, a class, a namespace, a builtin) is
    /// not. Only the constraint moves to the gate: the site keeps `n`.
    ///
    /// Not for a direct call of a program function (`f()`, a private
    /// method, `Reflect.apply(f, ..)`): the caller's summary holds the
    /// callee's own effects (`summary/compose.rs`), found by the function
    /// the callee node holds. Such a call counts as run, as it did.
    pub(crate) fn callee_gate(&mut self, fx: &Fx, n: NodeId) -> NodeId {
        let gated = fx.live.is_some() && self.m.gate_src.get(&n).is_some_and(|s| s.live == fx.live);
        if gated || self.dead_arm_call_sabotage {
            return n;
        }
        self.live_gate(fx, n)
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

    /// R-LOOP-EXIT: the `ret_live` of the statements after a break-free
    /// loop whose test node is `t`, inside `fx`: the loop ends once its
    /// test can be falsy and the loop itself can be passed (`fx.ret_live`,
    /// or none: no earlier loop gates it). A control node, as an arm's
    /// `live` (`Model::arm_live`).
    pub(crate) fn loop_exit_live(&mut self, fx: &Fx, t: NodeId) -> Option<NodeId> {
        if !dead_arm_on() {
            return fx.ret_live;
        }
        let from = match fx.ret_live {
            Some(l) => l,
            None => self.prim_node(crate::model::prim::TRUE),
        };
        let l = self.tmp("loop-exit-live");
        self.m.arm_live.insert(l);
        self.m.cons(
            t,
            Cons::Guard {
                test: crate::model::guard::FALSY,
                from,
                dst: l,
            },
        );
        Some(l)
    }

    /// R-LOOP-EXIT: a returned value `n` passes once the `return` can be
    /// reached past the loops before it (`Fx::ret_live`).
    pub(crate) fn ret_gate(&mut self, fx: &Fx, n: NodeId) -> NodeId {
        let Some(l) = fx.ret_live else {
            return n;
        };
        let g = self.tmp("ret-live");
        self.zs_carrier(g);
        self.m.nodes[g as usize].set_relay(true);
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

    /// The presence test a read at `fx` passes (`region_read`).
    pub(crate) fn presence_guard(&self, fx: &Fx) -> Option<(NodeId, u8)> {
        use crate::model::guard::*;
        fx.guard.filter(|&(_, test)| {
            matches!(test, UNDEF | NOT_UNDEF | NULLISH | NOT_NULLISH) && guard_regions_on()
        })
    }

    fn presence_read(&mut self, fx: &Fx, n: NodeId) -> NodeId {
        let Some((t, test)) = self.presence_guard(fx) else {
            return n;
        };
        let g = self.tmp("guard-read");
        self.zs_carrier(g);
        self.m.nodes[g as usize].set_relay(true);
        self.m.cons(
            t,
            Cons::Guard {
                test,
                from: n,
                dst: g,
            },
        );
        self.m.gate_src.insert(
            g,
            crate::model::GateSrc {
                from: n,
                live: None,
            },
        );
        g
    }
}

fn dead_arm_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_DEADARM").as_deref() != Ok("0"))
}

/// `PERRY_FACTS_GUARD_REGIONS=0`: branch reads are not gated (rule R2 off).
fn guard_regions_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_GUARD_REGIONS").as_deref() != Ok("0"))
}
