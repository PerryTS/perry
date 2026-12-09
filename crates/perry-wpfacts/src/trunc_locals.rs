//! TRUNC-ONLY locals (NXETAG1): a Number local whose every read is
//! truncated by ToInt32 holds its ToInt32 image.
//!
//! The rule. A `let` local `L` is admitted when
//!
//! * (V) the facts prove it holds only Numbers, each an integer strictly inside
//!   ±2^53 (`BindingFacts::int_range` exact, not ⊤ nor `BIG`), and not every
//!   one an int32 (those already take I32 by the interval proof);
//! * (W) every write is a `Stmt::Let` with an initializer or an
//!   `Expr::LocalSet` whose value is dropped (an expression statement, a
//!   non-final `Sequence` element, a `for` update), `L` is no parameter, catch
//!   binding or update target, no closure or hoisted function captures it, and
//!   no other id-bearing HIR form names it;
//! * (R) every `LocalGet(L)` reaches a TRUNCATION POINT through only binary
//!   `+ - *` and unary `-`: an operand of `& | ^ << >> >>>`, of `~`, of
//!   `Math.imul`, or the value of an admitted local's write. Every node of
//!   that path has an exact interval strictly inside ±2^53 computed from
//!   integer literals, locals with exact Number intervals (an admitted local
//!   counts as the hull of its interval and the int32 range) and bitwise
//!   results; any other leaf fails the path.
//!
//! The admitted set is the greatest fixpoint of (R) over the candidates of
//! (V) and (W): a local dropped from the set takes away the truncation point
//! its writes were.
//!
//! Why it is exact. Let P' be the program with every write `L = X` of an
//! admitted local made `L = X | 0` (`perry_hir::trunc_writes`, the driver
//! applies it). Every value P' computes is the value P computes, except that
//! an admitted local holds ToInt32 of its P value: a read of `L` feeds a
//! `+ - *` path that is exact in both programs (below 2^53, with the hull
//! bound in P'), so both paths compute integers congruent modulo 2^32
//! (`+ - *` and negation are ring homomorphisms onto Z/2^32), and the
//! truncation point applies ToInt32/ToUint32, which reads only that residue.
//! No read escapes a truncation point and no write's value is used, so
//! nothing observes the difference. The leaves are Numbers (no `+`
//! concatenation, no `valueOf`); `-0` truncates to `0` in both.
//!
//! `-0` never reaches a path node: every node's interval comes from
//! `range::eval` without tolerance, which gives ⊤ (no exact interval, so
//! the path fails) to any `*` or unary `-` that may produce `-0`, and the
//! facts' `int_range` excludes `-0` from every leaf. A truncation point
//! would erase the sign anyway (ToInt32(-0) = +0).
//!
//! What a direct eval can see. A direct eval reaches a function's bindings
//! only through the getter/setter closures `perry_hir` builds for it
//! (`lower/dynamic_eval.rs`); those capture every visible local, and a
//! captured local fails (W). Module-level bindings are never admitted. So
//! a local an eval can name is never admitted: no module is skipped.
//!
//! The binding facts given here are those of P': `I32` with the int32
//! interval (its writes are `| 0`).

use std::collections::{HashMap, HashSet};

use perry_hir::{BinaryOp, Expr, Function, Module, Stmt, UnaryOp, WithSetFallback};

use crate::bindings::{BindingFacts, ModuleBindings, Rep};
use crate::model::range::eval;
use crate::model::{prim, Iv, RangeOp};

/// Bounds strictly inside which a double holds every integer exactly.
const SAFE: i64 = 1 << 53;

/// An interval of exact integers: bounded, strictly inside ±2^53.
fn exact(iv: Iv) -> bool {
    !iv.is_empty() && !iv.is_top() && iv.lo > -SAFE && iv.hi < SAFE
}

/// The exact Number interval a binding's facts give, if it has one.
fn number_interval(b: &BindingFacts) -> Option<Iv> {
    if b.other || !b.class_ids.is_empty() || b.prims != prim::NUM {
        return None;
    }
    let (lo, hi) = b.int_range?;
    let iv = Iv { lo, hi, nz: false };
    exact(iv).then_some(iv)
}

fn is_int32(iv: Iv) -> bool {
    iv.within(Iv::I32)
}

/// Admit the TRUNC-ONLY locals of every module and give them the facts of
/// the rewritten program (module docs).
pub(crate) fn collect(
    modules: &[(&str, &Module)],
    bindings: &mut [ModuleBindings],
    mut probe: Option<&mut Vec<String>>,
) {
    for (mi, mb) in bindings.iter_mut().enumerate().take(modules.len()) {
        let (_, module) = modules[mi];
        let ranges: HashMap<u32, Iv> = mb
            .locals
            .iter()
            .filter_map(|(id, b)| number_interval(b).map(|iv| (*id, iv)))
            .collect();
        let seed: HashSet<u32> = ranges
            .iter()
            .filter(|(_, iv)| !is_int32(**iv))
            .map(|(id, _)| *id)
            .collect();
        if seed.is_empty() {
            continue;
        }
        let admitted = admit(module, &ranges, seed);
        for (id, b) in mb.locals.iter_mut() {
            if !admitted.contains(id) {
                continue;
            }
            if let Some(p) = probe.as_deref_mut() {
                let (lo, hi) = b.int_range.unwrap_or_default();
                p.push(format!("# trunc module={mi} local={id} range=[{lo},{hi}]"));
            }
            b.rep = Rep::I32;
            b.int_range = Some((i64::from(i32::MIN), i64::from(i32::MAX)));
            b.zero_tol = false;
        }
        mb.trunc_locals = admitted.into_iter().collect();
        mb.trunc_locals.sort_unstable();
    }
}

/// The greatest fixpoint of (W) and (R) over `seed` (module docs). `ranges`
/// holds every local with an exact Number interval.
pub(crate) fn admit(
    module: &Module,
    ranges: &HashMap<u32, Iv>,
    seed: HashSet<u32>,
) -> HashSet<u32> {
    let mut cands = seed;
    loop {
        let mut w = Walk {
            cands: &cands,
            ranges,
            declared: HashSet::new(),
            kill: HashSet::new(),
        };
        w.module(module);
        let Walk { declared, kill, .. } = w;
        let next: HashSet<u32> = cands
            .iter()
            .copied()
            .filter(|id| declared.contains(id) && !kill.contains(id))
            .collect();
        if next.len() == cands.len() {
            return next;
        }
        cands = next;
    }
}

/// How the value of an expression is used.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// Anything may observe it.
    Other,
    /// It reaches a truncation point directly.
    Trunc,
    /// Nothing reads it.
    Dropped,
}

struct Walk<'a> {
    cands: &'a HashSet<u32>,
    ranges: &'a HashMap<u32, Iv>,
    /// Candidates declared by a `let` inside a function or closure body.
    declared: HashSet<u32>,
    /// Candidates a mention refutes.
    kill: HashSet<u32>,
}

impl Walk<'_> {
    fn kill(&mut self, id: u32) {
        if self.cands.contains(&id) {
            self.kill.insert(id);
        }
    }

    fn module(&mut self, m: &Module) {
        // Module-level bindings are not function locals: walked for their
        // mentions only (a `let` there is never declared here).
        self.stmts(&m.init, false);
        for f in &m.functions {
            self.function(f);
        }
        for c in &m.classes {
            if let Some(e) = &c.extends_expr {
                self.expr(e, Use::Other);
            }
            for d in &c.decorators {
                self.exprs(&d.args);
            }
            for field in c.fields.iter().chain(&c.static_fields) {
                if let Some(e) = &field.key_expr {
                    self.expr(e, Use::Other);
                }
                if let Some(e) = &field.init {
                    self.expr(e, Use::Other);
                }
                for d in &field.decorators {
                    self.exprs(&d.args);
                }
            }
            for f in c
                .constructor
                .iter()
                .chain(&c.methods)
                .chain(c.getters.iter().map(|(_, f)| f))
                .chain(c.setters.iter().map(|(_, f)| f))
                .chain(&c.static_methods)
            {
                self.function(f);
            }
            for cm in &c.computed_members {
                self.expr(&cm.key_expr, Use::Other);
                self.function(&cm.function);
            }
        }
    }

    fn exprs(&mut self, es: &[Expr]) {
        for e in es {
            self.expr(e, Use::Other);
        }
    }

    fn function(&mut self, f: &Function) {
        for id in &f.captures {
            self.kill(*id);
        }
        for d in &f.decorators {
            self.exprs(&d.args);
        }
        self.params(&f.params);
        self.stmts(&f.body, true);
    }

    fn params(&mut self, params: &[perry_hir::Param]) {
        for p in params {
            // A parameter's incoming argument is a write no rewrite reaches
            // (`function f(x) { var x = … }` reuses its id).
            self.kill(p.id);
            if let Some(d) = &p.default {
                self.expr(d, Use::Other);
            }
            for d in &p.decorators {
                self.exprs(&d.args);
            }
        }
    }

    fn stmts(&mut self, ss: &[Stmt], local: bool) {
        for s in ss {
            self.stmt(s, local);
        }
    }

    fn stmt(&mut self, s: &Stmt, local: bool) {
        match s {
            Stmt::Let { id, init, .. } => {
                match init {
                    Some(e) => {
                        let u = if self.cands.contains(id) {
                            Use::Trunc
                        } else {
                            Use::Other
                        };
                        self.expr(e, u);
                    }
                    None => self.kill(*id),
                }
                if local {
                    self.declared.insert(*id);
                } else {
                    self.kill(*id);
                }
            }
            Stmt::Expr(e) => self.expr(e, Use::Dropped),
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    self.expr(e, Use::Other);
                }
            }
            Stmt::Throw(e) => self.expr(e, Use::Other),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition, Use::Other);
                self.stmts(then_branch, local);
                if let Some(b) = else_branch {
                    self.stmts(b, local);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.expr(condition, Use::Other);
                self.stmts(body, local);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(i, local);
                }
                if let Some(c) = condition {
                    self.expr(c, Use::Other);
                }
                if let Some(u) = update {
                    self.expr(u, Use::Dropped);
                }
                self.stmts(body, local);
            }
            Stmt::Labeled { body, .. } => self.stmt(body, local),
            Stmt::Try {
                body,
                catch,
                finally,
                forof_completion,
                ..
            } => {
                if let Some(id) = forof_completion {
                    self.kill(*id);
                }
                self.stmts(body, local);
                if let Some(c) = catch {
                    if let Some((id, _)) = &c.param {
                        self.kill(*id);
                    }
                    self.stmts(&c.body, local);
                }
                if let Some(f) = finally {
                    self.stmts(f, local);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant, Use::Other);
                for c in cases {
                    if let Some(t) = &c.test {
                        self.expr(t, Use::Other);
                    }
                    self.stmts(&c.body, local);
                }
            }
            Stmt::PreallocateBoxes(ids)
            | Stmt::PreallocateTdzBoxes(ids)
            | Stmt::ReleaseBoxes(ids) => {
                for id in ids {
                    self.kill(*id);
                }
            }
            Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
        }
    }

    fn expr(&mut self, e: &Expr, u: Use) {
        match e {
            Expr::LocalGet(id) => {
                if u != Use::Trunc {
                    self.kill(*id);
                }
            }
            Expr::LocalSet(id, value) => {
                if self.cands.contains(id) {
                    if u != Use::Dropped {
                        self.kill(*id);
                    }
                    self.expr(value, Use::Trunc);
                } else {
                    self.expr(value, Use::Other);
                }
            }
            Expr::Update { id, .. } => self.kill(*id),
            Expr::Sequence(es) => {
                if let Some((last, rest)) = es.split_last() {
                    for e in rest {
                        self.expr(e, Use::Dropped);
                    }
                    self.expr(last, u);
                }
            }
            Expr::Binary {
                op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul,
                ..
            }
            | Expr::Unary {
                op: UnaryOp::Neg, ..
            } => {
                if u == Use::Trunc && self.range(e).is_some() {
                    self.path(e);
                } else {
                    perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c, Use::Other));
                }
            }
            Expr::Binary {
                op:
                    BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Shl
                    | BinaryOp::Shr
                    | BinaryOp::UShr,
                left,
                right,
                ..
            }
            | Expr::MathImul(left, right) => {
                self.expr(left, Use::Trunc);
                self.expr(right, Use::Trunc);
            }
            Expr::Unary {
                op: UnaryOp::BitNot,
                operand,
            } => self.expr(operand, Use::Trunc),
            Expr::Closure {
                params,
                body,
                captures,
                mutable_captures,
                ..
            } => {
                for id in captures.iter().chain(mutable_captures) {
                    self.kill(*id);
                }
                self.params(params);
                self.stmts(body, true);
            }
            Expr::ScopedTemp { id, value, body } => {
                self.kill(*id);
                self.expr(value, Use::Other);
                self.expr(body, Use::Other);
            }
            Expr::WithSet { fallback, .. } => {
                if let WithSetFallback::Local(id) | WithSetFallback::SloppyImplicit(id) = fallback {
                    self.kill(*id);
                }
                perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c, Use::Other));
            }
            Expr::ArrayPush { array_id, .. }
            | Expr::ArrayPushSpread { array_id, .. }
            | Expr::ArrayUnshift { array_id, .. }
            | Expr::ArraySplice { array_id, .. }
            | Expr::ArrayCopyWithin { array_id, .. }
            | Expr::ArrayPop(array_id)
            | Expr::ArrayShift(array_id)
            | Expr::SetAdd {
                set_id: array_id, ..
            }
            | Expr::ClassExprFresh {
                evaluation_owner: Some(array_id),
                ..
            } => {
                self.kill(*array_id);
                perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c, Use::Other));
            }
            Expr::LinkGeneratorPrototype {
                i32_controls,
                i1_controls,
                ..
            } => {
                for id in i32_controls.iter().chain(i1_controls) {
                    self.kill(*id);
                }
                perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c, Use::Other));
            }
            _ => perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c, Use::Other)),
        }
    }

    /// The leaves of an exact `+ - *` path (`range` holds): a local read
    /// there reaches the path's truncation point; any other leaf is a
    /// bitwise result or a literal, walked as itself.
    fn path(&mut self, e: &Expr) {
        match e {
            Expr::Binary {
                op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul,
                left,
                right,
                ..
            } => {
                self.path(left);
                self.path(right);
            }
            Expr::Unary {
                op: UnaryOp::Neg,
                operand,
            } => self.path(operand),
            Expr::LocalGet(_) => {}
            _ => self.expr(e, Use::Other),
        }
    }

    /// The exact interval of a path node in both programs (module docs), or
    /// `None` when some node of it is not exact or a leaf is not admitted.
    fn range(&self, e: &Expr) -> Option<Iv> {
        let r = match e {
            Expr::Integer(n) => Iv::literal(*n as f64),
            Expr::Number(v) => Iv::literal(*v),
            Expr::LocalGet(id) => {
                let iv = *self.ranges.get(id)?;
                if self.cands.contains(id) {
                    iv.join(Iv::I32)
                } else {
                    iv
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let rop = match op {
                    BinaryOp::Add => RangeOp::Add,
                    BinaryOp::Sub => RangeOp::Sub,
                    BinaryOp::Mul => RangeOp::Mul,
                    BinaryOp::BitAnd => {
                        return Some(self.int32_result(RangeOp::BitAnd, left, right))
                    }
                    BinaryOp::BitOr => return Some(self.int32_result(RangeOp::BitOr, left, right)),
                    BinaryOp::BitXor => {
                        return Some(self.int32_result(RangeOp::BitXor, left, right))
                    }
                    BinaryOp::Shl => return Some(self.int32_result(RangeOp::Shl, left, right)),
                    BinaryOp::Shr => return Some(self.int32_result(RangeOp::Shr, left, right)),
                    BinaryOp::UShr => return Some(self.int32_result(RangeOp::UShr, left, right)),
                    BinaryOp::Div | BinaryOp::Mod | BinaryOp::Pow => return None,
                };
                eval(rop, self.range(left)?, self.range(right)?)
            }
            Expr::Unary {
                op: UnaryOp::Neg,
                operand,
            } => eval(RangeOp::Neg, self.range(operand)?, Iv::TOP),
            Expr::Unary {
                op: UnaryOp::BitNot,
                operand,
            } => eval(
                RangeOp::BitNot,
                self.range(operand).unwrap_or(Iv::TOP),
                Iv::TOP,
            ),
            Expr::MathImul(..) => Iv::I32,
            _ => return None,
        };
        exact(r).then_some(r)
    }

    /// A bitwise result: an int32 whatever its operands hold (tighter when
    /// their intervals say so).
    fn int32_result(&self, op: RangeOp, l: &Expr, r: &Expr) -> Iv {
        let iv = eval(
            op,
            self.range(l).unwrap_or(Iv::TOP),
            self.range(r).unwrap_or(Iv::TOP),
        );
        if iv.within(Iv::I32) {
            iv
        } else {
            Iv::I32
        }
    }
}
