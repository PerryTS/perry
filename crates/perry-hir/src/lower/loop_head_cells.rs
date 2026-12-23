//! One binding per iteration for a classic `for` head that is written after a
//! closure captured it.
//!
//! ECMA-262 14.7.4.4 CreatePerIterationEnvironment: every iteration of
//! `for (let j = ...; test; update)` has its own `j`. It is created from the
//! CURRENT value of the previous iteration's `j`, after the body and before the
//! update; the closures of an iteration, the body after them, and the copy all
//! see that one binding.
//!
//! Codegen captures a head binding by value and steps one stack slot. That is
//! exact while nothing writes the binding after a closure of the same iteration
//! captured it, which is every ordinary counter. Where something does,
//!
//! ```js
//! for (let j = 0; j < 6; j++) { const b = () => { j += 1; }; b(); o.push(j); }
//! ```
//!
//! the binding becomes a one-element cell, the form
//! [`super::shared_mutable_capture`] gives a class capture, and the copy is a
//! fresh cell made in front of the update:
//!
//! ```js
//! for (let j = [0]; j[0] < 6; j = [j[0]], j[0]++) { ... j[0] += 1 ... }
//! ```
//!
//! The slot now holds a reference no closure writes, so the capture by value is
//! exact again, in plain, async and generator bodies alike. `continue` reaches
//! the copy because it stands in the update.

use std::collections::HashSet;

use crate::ir::*;
use crate::types::{LocalId, Type};
use crate::walker::{walk_expr_children, walk_expr_children_mut};

use super::shared_mutable_capture::{
    collect_assigned_deep_expr, copy_cells, find_cap_arg_news_expr, find_regs_expr,
    for_each_child_stmt, for_each_top_expr, rewrite_stmts, run_before_update, DeclCensus,
};

/// Rewrite every head binding of `module` that needs a cell. `class_cells` are
/// the bindings the class-capture pass already turned into cells.
pub(crate) fn share_written_head_bindings(module: &mut Module, class_cells: &HashSet<LocalId>) {
    let pass = Pass {
        prelude: &module.classic_for_lexical_bindings,
        class_cells,
    };
    pass.list(&mut module.init);
    for f in &mut module.functions {
        pass.function(f);
    }
    for c in &mut module.classes {
        for m in c.methods.iter_mut().chain(&mut c.static_methods) {
            pass.function(m);
        }
        for (_, f) in c.getters.iter_mut().chain(&mut c.setters) {
            pass.function(f);
        }
        for member in &mut c.computed_members {
            pass.function(&mut member.function);
        }
        if let Some(ctor) = &mut c.constructor {
            pass.function(ctor);
        }
        for field in c.fields.iter_mut().chain(&mut c.static_fields) {
            for e in field.init.iter_mut().chain(&mut field.key_expr) {
                pass.expr(e);
            }
        }
    }
}

struct Pass<'a> {
    /// Head bindings declared by the statements in front of their loop
    /// (`Module::classic_for_lexical_bindings`).
    prelude: &'a HashSet<LocalId>,
    class_cells: &'a HashSet<LocalId>,
}

impl Pass<'_> {
    fn function(&self, f: &mut Function) {
        for p in &mut f.params {
            if let Some(default) = &mut p.default {
                self.expr(default);
            }
        }
        self.list(&mut f.body);
    }

    fn expr(&self, e: &mut Expr) {
        if let Expr::Closure { body, .. } = e {
            self.list(body);
        }
        walk_expr_children_mut(e, &mut |child| self.expr(child));
    }

    fn list(&self, stmts: &mut Vec<Stmt>) {
        for s in stmts.iter_mut() {
            each_part_mut(s, &mut |part| match part {
                Part::List(list) => self.list(list),
                Part::Expr(e) => self.expr(e),
            });
        }
        // A loop together with the statements in front of it that declare the
        // rest of its head.
        let mut head = None;
        let mut i = 0;
        while i < stmts.len() {
            if as_for(&stmts[i]).is_none() {
                if head.is_none() && self.declares_head(&stmts[i]) {
                    head = Some(i);
                }
            } else {
                let start = head.take().unwrap_or(i);
                if let Some(first_copy) = self.rewrite(&mut stmts[start..=i]) {
                    stmts.insert(i, first_copy);
                    i += 1;
                }
            }
            i += 1;
        }
    }

    fn declares_head(&self, stmt: &Stmt) -> bool {
        if self.prelude.is_empty() {
            return false;
        }
        let mut ids = HashSet::new();
        collect_lets(stmt, &mut ids);
        !ids.is_disjoint(self.prelude)
    }

    /// `region` is a loop's head statements followed by the loop. Returns the
    /// copy to run between them: the first iteration has its own binding too,
    /// which only a closure of the head can tell from the head's.
    fn rewrite(&self, region: &mut [Stmt]) -> Option<Stmt> {
        let (loop_stmt, head) = region.split_last()?;
        let (init, condition, update, body) = as_for(loop_stmt)?;

        let mut declared = HashSet::new();
        for s in head {
            collect_lets(s, &mut declared);
        }
        declared.retain(|id| self.prelude.contains(id));
        if let Some(Stmt::Let { id, .. }) = init {
            declared.insert(*id);
        }
        if declared.is_empty() {
            return None;
        }

        let part = |e: Option<&Expr>| {
            let mut part = Uses::default();
            if let Some(e) = e {
                part.expr(e);
            }
            part
        };
        let test = part(condition);
        let step = part(update);
        let body: Vec<Uses> = body.iter().map(Uses::of).collect();
        let head: Vec<Uses> = head.iter().map(Uses::of).collect();
        let parts = || head.iter().chain(&body).chain([&test, &step]);

        let captured_in_head = |id: &LocalId| head.iter().any(|u| u.captured.contains(id));
        let needs_cell = |id: &LocalId| {
            if parts().any(|u| u.unrewritable.contains(id)) {
                return false;
            }
            if parts().any(|u| u.closure_writes.contains(id)) {
                return true;
            }
            // Only the loop itself writes it. A closure of one part of an
            // iteration misses the writes of the same part and the later ones;
            // the update opens the iteration that the test and the body follow.
            let mut captured = false;
            [&step, &test].into_iter().chain(&body).any(|u| {
                captured |= u.captured.contains(id);
                captured && u.writes.contains(id)
            })
        };
        let mut cells: HashSet<LocalId> = declared
            .iter()
            .copied()
            .filter(|id| !self.class_cells.contains(id) && needs_cell(id))
            .collect();
        // A cell the class-capture pass made of a head binding is copied like
        // any other; that pass did so only for the one in the `For::init` slot.
        let mut copied: Vec<LocalId> = declared
            .iter()
            .copied()
            .filter(|id| self.class_cells.contains(id) && self.prelude.contains(id))
            .collect();
        if !cells.is_empty() {
            let census = DeclCensus::of_body(&[], region);
            cells.retain(|id| census.is_one_binding(*id));
        }
        let in_init_slot = match as_for(&region[region.len() - 1]) {
            Some((Some(Stmt::Let { id, .. }), ..)) => Some(*id),
            _ => None,
        };
        // `rewrite_stmts` adds the copy of the binding in the `For::init` slot.
        copied.extend(cells.iter().copied().filter(|id| Some(*id) != in_init_slot));
        copied.sort_unstable();
        let mut first: Vec<LocalId> = copied.iter().copied().filter(captured_in_head).collect();
        first.dedup();

        if !cells.is_empty() {
            for s in region.iter_mut() {
                prepare(s, &cells);
            }
            rewrite_stmts(region, &cells, &cells);
        }
        if !copied.is_empty() {
            run_before_update(as_for_update_mut(region.last_mut()?)?, copy_cells(&copied));
        }
        (!first.is_empty()).then(|| Stmt::Expr(copy_cells(&first)))
    }
}

/// How one part of a loop uses the locals in scope.
#[derive(Default)]
struct Uses {
    /// Named inside a closure or by a class.
    captured: HashSet<LocalId>,
    /// Written inside a closure.
    closure_writes: HashSet<LocalId>,
    /// Written outside closures.
    writes: HashSet<LocalId>,
    /// In a form a cell cannot stand in for: captured by a class whose members
    /// expect the value itself, or the fallback of a `with` store.
    unrewritable: HashSet<LocalId>,
}

impl Uses {
    fn of(stmt: &Stmt) -> Self {
        let mut uses = Uses::default();
        uses.stmt(stmt);
        uses
    }

    fn stmt(&mut self, stmt: &Stmt) {
        for_each_child_stmt(stmt, &mut |s| self.stmt(s));
        for_each_top_expr(stmt, &mut |e| self.expr(e));
    }

    fn expr(&mut self, e: &Expr) {
        let mut classes = Vec::new();
        find_regs_expr(e, &mut classes);
        find_cap_arg_news_expr(e, &mut classes);
        for (_, ids) in classes {
            self.captured.extend(&ids);
            self.unrewritable.extend(ids);
        }
        self.uses(e);
    }

    fn uses(&mut self, e: &Expr) {
        match e {
            Expr::Closure { .. } => {
                let mut refs = Vec::new();
                crate::analysis::collect_local_refs_expr(e, &mut refs, &mut HashSet::new());
                self.captured.extend(refs);
                collect_assigned_deep_expr(e, &mut self.closure_writes);
                self.with_fallbacks(e);
                return;
            }
            Expr::LocalSet(id, _) | Expr::Update { id, .. } => {
                self.writes.insert(*id);
            }
            _ => self.with_fallback(e),
        }
        walk_expr_children(e, &mut |child| self.uses(child));
    }

    fn with_fallback(&mut self, e: &Expr) {
        if let Expr::WithSet {
            fallback: WithSetFallback::Local(id) | WithSetFallback::SloppyImplicit(id),
            ..
        } = e
        {
            self.unrewritable.insert(*id);
        }
    }

    fn with_fallbacks(&mut self, e: &Expr) {
        self.with_fallback(e);
        if let Expr::Closure { body, .. } = e {
            for s in body {
                self.with_fallbacks_stmt(s);
            }
        }
        walk_expr_children(e, &mut |child| self.with_fallbacks(child));
    }

    fn with_fallbacks_stmt(&mut self, s: &Stmt) {
        for_each_child_stmt(s, &mut |s| self.with_fallbacks_stmt(s));
        for_each_top_expr(s, &mut |e| self.with_fallbacks(e));
    }
}

type ForParts<'a> = (
    Option<&'a Stmt>,
    Option<&'a Expr>,
    Option<&'a Expr>,
    &'a [Stmt],
);

/// The classic loop `stmt` is, under any labels.
fn as_for(stmt: &Stmt) -> Option<ForParts<'_>> {
    match stmt {
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => Some((init.as_deref(), condition.as_ref(), update.as_ref(), body)),
        Stmt::Labeled { body, .. } => as_for(body),
        _ => None,
    }
}

fn as_for_update_mut(stmt: &mut Stmt) -> Option<&mut Option<Expr>> {
    match stmt {
        Stmt::For { update, .. } => Some(update),
        Stmt::Labeled { body, .. } => as_for_update_mut(body),
        _ => None,
    }
}

/// Every id `stmt` declares outside closures.
fn collect_lets(stmt: &Stmt, out: &mut HashSet<LocalId>) {
    if let Stmt::Let { id, .. } = stmt {
        out.insert(*id);
    }
    for_each_child_stmt(stmt, &mut |s| collect_lets(s, out));
}

/// A cell holds whatever its closures store, not the type the head declared,
/// and no closure writes the slot that names it.
fn prepare(stmt: &mut Stmt, cells: &HashSet<LocalId>) {
    if let Stmt::Let { id, ty, .. } = stmt {
        if cells.contains(id) {
            *ty = Type::Any;
        }
    }
    if let Stmt::For {
        init: Some(init), ..
    } = stmt
    {
        if let Stmt::Let { id, ty, .. } = init.as_mut() {
            if cells.contains(id) {
                *ty = Type::Any;
            }
        }
    }
    each_part_mut(stmt, &mut |part| match part {
        Part::List(list) => list.iter_mut().for_each(|s| prepare(s, cells)),
        Part::Expr(e) => prepare_expr(e, cells),
    });
}

fn prepare_expr(e: &mut Expr, cells: &HashSet<LocalId>) {
    if let Expr::Closure {
        body,
        mutable_captures,
        ..
    } = e
    {
        mutable_captures.retain(|id| !cells.contains(id));
        body.iter_mut().for_each(|s| prepare(s, cells));
    }
    walk_expr_children_mut(e, &mut |child| prepare_expr(child, cells));
}

enum Part<'a> {
    List(&'a mut Vec<Stmt>),
    Expr(&'a mut Expr),
}

/// Call `f` on each statement list and each expression directly inside `stmt`.
fn each_part_mut(stmt: &mut Stmt, f: &mut dyn FnMut(Part<'_>)) {
    match stmt {
        Stmt::Let { init, .. } => {
            if let Some(e) = init {
                f(Part::Expr(e));
            }
        }
        Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Return(Some(e), _) => f(Part::Expr(e)),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            f(Part::Expr(condition));
            f(Part::List(then_branch));
            if let Some(list) = else_branch {
                f(Part::List(list));
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            f(Part::Expr(condition));
            f(Part::List(body));
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(init) = init {
                each_part_mut(init, f);
            }
            for e in condition.iter_mut().chain(update) {
                f(Part::Expr(e));
            }
            f(Part::List(body));
        }
        Stmt::Labeled { body, .. } => each_part_mut(body, f),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            f(Part::List(body));
            if let Some(c) = catch {
                f(Part::List(&mut c.body));
            }
            if let Some(list) = finally {
                f(Part::List(list));
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            f(Part::Expr(discriminant));
            for case in cases {
                if let Some(test) = &mut case.test {
                    f(Part::Expr(test));
                }
                f(Part::List(&mut case.body));
            }
        }
        Stmt::Return(None, _)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
    }
}

#[cfg(test)]
#[path = "loop_head_cells_tests.rs"]
mod tests;
