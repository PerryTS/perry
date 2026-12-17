//! R-TOINT-USES: a binding no use can tell from its ToInt32.
//!
//! A local `L` is admitted (`ModuleBindings::toint_locals`) when
//!
//! * (V) the facts prove it holds Numbers and nothing but `undefined` and
//!   `null` beside them (no object, no class, no other primitive), and every
//!   Number it holds is an integer inside the int32 range
//!   (`BindingFacts::int_range`), but it is not a plain int32 Number binding
//!   (those are `int32_inputs` already);
//! * (U) every read of it (`LocalGet`) is an **absorbing use**: an operand of
//!   `& | ^ << >> >>>`, of `~` or of `Math.imul` (ToInt32 / ToUint32); a
//!   truthiness test (an `if`/`while`/`for` condition, `!`, the test of `?:`,
//!   an operand of `&&`/`||` whose value is itself only tested or dropped);
//!   an `==`, `!=`, `===` or `!==` against a nonzero int32 literal; or a
//!   dropped value. It is no `++`/`--` target, and no other id-bearing HIR
//!   form names it (a scoped temp, an array-method owner, a `with` fallback,
//!   a catch or for-of completion binding, a generator control list).
//!
//! Why such a binding may hold ToInt32 of its value. Its values are an int32
//! `n` (ToInt32(n) = n), `undefined` or `null` (ToInt32 = 0). Every absorbing
//! use gives the same answer for `undefined`, `null` and `0`: ToInt32 and
//! ToUint32 give 0 for all three; all three are falsy; none is `==` or `===`
//! to a nonzero int32. The sign of a zero is not observable either (ToInt32,
//! ToBoolean and a compare with a nonzero literal erase it). A write is not a
//! use (`(L = e)` yields `e`, not `L`). The classification is fail-closed:
//! anything not listed is an observing use and refutes `L`. A capture is no
//! use: the closure's reads are walked as the body's.
//!
//! `PERRY_FACTS_TOINT_USES=0` turns the rule off. Negative control
//! `PERRY_FACTS_SABOTAGE=toint`: every (V) candidate is admitted, observing
//! uses (`=== undefined`, `== 0`, `+ 1`) included.

use std::collections::HashSet;

use perry_hir::{
    BinaryOp, CompareOp, Expr, Function, LogicalOp, Module, Stmt, UnaryOp, WithSetFallback,
};

use crate::bindings::{BindingFacts, ModuleBindings};
use crate::model::prim;

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_TOINT_USES").as_deref() != Ok("0"))
}

/// Condition (V) on a binding's facts.
fn candidate(b: &BindingFacts) -> bool {
    !b.other
        && b.class_ids.is_empty()
        && b.prims & prim::NUM != 0
        && b.prims & !(prim::NUM | prim::UNDEF | prim::NULL) == 0
        && b.prims != prim::NUM
        && b.int_range
            .is_some_and(|(lo, hi)| lo >= i64::from(i32::MIN) && hi <= i64::from(i32::MAX))
}

/// Admit the R-TOINT-USES locals of every module (module docs).
pub(crate) fn collect(
    modules: &[(&str, &Module)],
    bindings: &mut [ModuleBindings],
    sabotage: bool,
) {
    if !enabled() {
        return;
    }
    for (mi, mb) in bindings.iter_mut().enumerate().take(modules.len()) {
        let cands: HashSet<u32> = mb
            .locals
            .iter()
            .filter(|(_, b)| candidate(b))
            .map(|(id, _)| *id)
            .collect();
        if cands.is_empty() {
            continue;
        }
        let mut w = Walk {
            cands: &cands,
            kill: HashSet::new(),
        };
        w.module(modules[mi].1);
        if sabotage {
            w.kill.clear();
        }
        let mut out: Vec<u32> = cands.difference(&w.kill).copied().collect();
        out.sort_unstable();
        mb.toint_locals = out;
    }
}

/// How the value of an expression is used.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// Anything may observe it.
    Other,
    /// ToInt32 / ToUint32, or `==`/`===` against a nonzero int32 literal.
    Absorb,
    /// Only its truthiness.
    Truthy,
    /// Nothing reads it.
    Dropped,
}

struct Walk<'a> {
    cands: &'a HashSet<u32>,
    kill: HashSet<u32>,
}

/// A nonzero int32 literal.
fn nonzero_int32(e: &Expr) -> bool {
    match e {
        Expr::Integer(n) => *n != 0 && i32::try_from(*n).is_ok(),
        Expr::Number(v) => {
            *v != 0.0 && v.fract() == 0.0 && *v >= f64::from(i32::MIN) && *v <= f64::from(i32::MAX)
        }
        _ => false,
    }
}

impl Walk<'_> {
    fn kill(&mut self, id: u32) {
        if self.cands.contains(&id) {
            self.kill.insert(id);
        }
    }

    fn module(&mut self, m: &Module) {
        self.stmts(&m.init);
        for g in &m.globals {
            if let Some(e) = &g.init {
                self.expr(e, Use::Other);
            }
        }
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
        for d in &f.decorators {
            self.exprs(&d.args);
        }
        self.params(&f.params);
        self.stmts(&f.body);
    }

    fn params(&mut self, params: &[perry_hir::Param]) {
        for p in params {
            if let Some(d) = &p.default {
                self.expr(d, Use::Other);
            }
            for d in &p.decorators {
                self.exprs(&d.args);
            }
        }
    }

    fn stmts(&mut self, ss: &[Stmt]) {
        for s in ss {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { init, .. } => {
                if let Some(e) = init {
                    self.expr(e, Use::Other);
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
                self.expr(condition, Use::Truthy);
                self.stmts(then_branch);
                if let Some(b) = else_branch {
                    self.stmts(b);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.expr(condition, Use::Truthy);
                self.stmts(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(i);
                }
                if let Some(c) = condition {
                    self.expr(c, Use::Truthy);
                }
                if let Some(u) = update {
                    self.expr(u, Use::Dropped);
                }
                self.stmts(body);
            }
            Stmt::Labeled { body, .. } => self.stmt(body),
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
                self.stmts(body);
                if let Some(c) = catch {
                    if let Some((id, _)) = &c.param {
                        self.kill(*id);
                    }
                    self.stmts(&c.body);
                }
                if let Some(f) = finally {
                    self.stmts(f);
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
                    self.stmts(&c.body);
                }
            }
            Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => {}
            Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
        }
    }

    fn expr(&mut self, e: &Expr, u: Use) {
        match e {
            Expr::LocalGet(id) => {
                if u == Use::Other {
                    self.kill(*id);
                }
            }
            // A write is no use of the binding: `(L = e)` yields `e`.
            Expr::LocalSet(_, value) => self.expr(value, Use::Other),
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
                self.expr(left, Use::Absorb);
                self.expr(right, Use::Absorb);
            }
            Expr::Unary {
                op: UnaryOp::BitNot,
                operand,
            } => self.expr(operand, Use::Absorb),
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
            } => self.expr(operand, Use::Truthy),
            Expr::Compare {
                op: CompareOp::Eq | CompareOp::Ne | CompareOp::LooseEq | CompareOp::LooseNe,
                left,
                right,
                ..
            } => {
                let l = if nonzero_int32(right) {
                    Use::Absorb
                } else {
                    Use::Other
                };
                let r = if nonzero_int32(left) {
                    Use::Absorb
                } else {
                    Use::Other
                };
                self.expr(left, l);
                self.expr(right, r);
            }
            Expr::Logical {
                op: LogicalOp::And | LogicalOp::Or,
                left,
                right,
                ..
            } if matches!(u, Use::Truthy | Use::Dropped) => {
                self.expr(left, Use::Truthy);
                self.expr(right, u);
            }
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                self.expr(condition, Use::Truthy);
                self.expr(then_expr, u);
                self.expr(else_expr, u);
            }
            Expr::Closure { params, body, .. } => {
                self.params(params);
                self.stmts(body);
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
}
