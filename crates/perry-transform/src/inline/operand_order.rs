//! Operand evaluation-order summary that gates moving inline setup in front of earlier operands.

use perry_hir::types::LocalId;
use perry_hir::{Expr, Stmt};

/// How an operand that runs before a later sibling can interact with that
/// sibling's inline setup when the setup is moved in front of it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OperandOrder {
    /// Produces the same value wherever it runs, and does nothing.
    Constant,
    /// Does nothing, but reads state that an effect could change.
    Read,
    /// May do something (write, call, throw, run a getter).
    Effect,
}

pub(super) fn operand_order(operand: &Expr) -> OperandOrder {
    match operand {
        Expr::Integer(_)
        | Expr::Number(_)
        | Expr::Bool(_)
        | Expr::String(_)
        | Expr::WtfString(_)
        | Expr::BigInt(_)
        | Expr::Null
        | Expr::Undefined
        | Expr::FuncRef(_)
        | Expr::ClassMethodHome { .. }
        | Expr::ClassRef(_)
        // Creating a closure has no effect, and what it captures does not
        // depend on when it is created: a fresh setup local is never captured,
        // and a mutable capture is shared by reference.
        | Expr::Closure { .. } => OperandOrder::Constant,
        Expr::LocalGet(_) | Expr::GlobalGet(_) | Expr::This => OperandOrder::Read,
        _ => OperandOrder::Effect,
    }
}

/// The operands of one expression already evaluated, left to right, before
/// the operand being inlined.
///
/// Inlining an operand can produce setup statements (the callee's parameter
/// bindings, `let p = <arg>`), and those are spliced in front of the whole
/// enclosing statement, ahead of every operand before this one. The move is
/// unobservable only when no earlier operand does anything the setup could
/// see (`f(x = g(), zp(x))` would bind `zp`'s parameter before the store to
/// `x`), and the setup does nothing an earlier operand could see.
#[derive(Clone, Copy, Default)]
pub(super) struct EarlierOperands {
    reads: bool,
    effects: bool,
    /// Operands whose evaluation is one or the other above, but which nothing
    /// that runs in their place can change (`WriteCensus::is_fixed`).
    fixed: bool,
}

impl EarlierOperands {
    /// The operands a call evaluates before its arguments. A member call
    /// evaluates its receiver first; the member itself is looked up by the
    /// dispatch, after the arguments.
    pub(super) fn before_arguments_of(callee: &Expr) -> Self {
        let mut earlier = Self::default();
        match callee {
            Expr::PropertyGet { object, .. } => earlier.note(operand_order(object)),
            other => earlier.note(operand_order(other)),
        }
        earlier
    }

    pub(super) fn note(&mut self, order: OperandOrder) {
        match order {
            OperandOrder::Constant => {}
            OperandOrder::Read => self.reads = true,
            OperandOrder::Effect => self.effects = true,
        }
    }

    pub(super) fn note_fixed(&mut self) {
        self.fixed = true;
    }

    pub(super) fn note_effect(&mut self) {
        self.effects = true;
    }

    pub(super) fn is_empty(&self) -> bool {
        !self.reads && !self.effects && !self.fixed
    }

    /// `fresh`: the inliner made the locals from here on.
    pub(super) fn admits(&self, setup: &[Stmt], fresh: LocalId) -> bool {
        setup.is_empty()
            || (!self.effects
                && ((!self.reads && !self.fixed)
                    || setup.iter().all(setup_only_reads)
                    || (!self.reads && super::loop_helper::unobserved(setup, fresh))))
    }
}

/// A setup statement that binds a fresh local to a value read without effect.
fn setup_only_reads(stmt: &Stmt) -> bool {
    matches!(
        stmt,
        Stmt::Let { init: Some(init), .. } if operand_order(init) != OperandOrder::Effect
    )
}
