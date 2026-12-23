//! Which module-level `const X = [[int, ...], ...]` tables are read through a
//! flat `[N x i32]` constant (issue #50), decided once for the whole module.
//!
//! The flat table is a second copy of the array, and it has no "past the
//! end". So a table is admitted only if EVERY use of it, in every body of the
//! module, is an element read `X[i][j]` whose row is proven an integer in
//! `[0, rows)` and whose column is proven an integer in `[0, cols)`, straight
//! or through a row binding (`const r = X[i]; r[j]`). One read without that
//! proof, one row used as a value, one write, an export: the array keeps its
//! ordinary form and every read of it is the ordinary read. The lowering, the
//! Number proof of `type_analysis` and the int32 judgments of the collectors
//! all follow from membership, so none of them needs a proof of its own.
//!
//! Proofs of a key ([`Scan::window`]): literals, masks and shifts, `+ - * %`
//! of proven ranges, a `const` with a proven range, the counter of a
//! `for (let c = A; c < B; c++)` that only its own update writes, and the
//! whole-program interval of a local.
//!
//! Uses are counted, not listed: the occurrences recognized as proven reads
//! must equal all references to the binding, so an expression kind this file
//! does not know rejects the table.
//!
//! Check mode tests both keys beside every read (exit 86). Negative control:
//! `PERRY_FACTS_SABOTAGE=flat2d` takes every key as proven.

use std::collections::{HashMap, HashSet};

use perry_hir::{BinaryOp, CompareOp, Export, Expr, Module, Param, Stmt, UnaryOp, UpdateOp};

use super::static_index_window;

/// Inclusive integer range.
type Range = (i64, i64);

/// A Number holds every integer of this magnitude exactly.
const EXACT: i64 = 1 << 53;

/// A table the module may read flat.
pub(crate) struct FlatConstTable {
    pub id: u32,
    pub rows: usize,
    pub cols: usize,
    pub vals: Vec<i32>,
}

/// The flat tables among the `const`s of `entry` (the module's top-level
/// statements), in source order. `facts` is the whole-program interval of a
/// local that always holds an integer.
pub(crate) fn flat_const_tables(
    hir: &Module,
    entry: &[&Stmt],
    facts: &dyn Fn(u32) -> Option<Range>,
) -> Vec<FlatConstTable> {
    let mut tables: Vec<FlatConstTable> = entry
        .iter()
        .filter_map(|stmt| match stmt {
            Stmt::Let {
                id,
                name,
                init: Some(init),
                mutable: false,
                lexical: true,
                ..
            } if !is_exported(hir, name) => {
                let (rows, cols, vals) = crate::expr::try_flat_const_2d_int(init)?;
                Some(FlatConstTable {
                    id: *id,
                    rows,
                    cols,
                    vals,
                })
            }
            _ => None,
        })
        .collect();
    if tables.is_empty() {
        return tables;
    }

    let mut refs = Vec::new();
    let mut visited = HashSet::new();
    let mut writes: HashMap<u32, u32> = HashMap::new();
    let mut consts: HashMap<u32, Range> = HashMap::new();
    for_each_root(hir, &mut |root| match root {
        Root::Expr(e) => {
            perry_hir::analysis::collect_local_refs_expr(e, &mut refs, &mut visited);
            count_writes(e, &mut writes);
        }
        Root::Body(body) => {
            for stmt in body {
                perry_hir::analysis::collect_local_refs_stmt(stmt, &mut refs, &mut visited);
            }
            count_stmt_writes(body, &mut writes);
        }
    });
    let mut total: HashMap<u32, u32> = HashMap::new();
    for id in refs {
        *total.entry(id).or_default() += 1;
    }
    perry_hir::tdz_check::for_each_module_stmt_list(hir, &mut |list| {
        for stmt in list {
            if let Stmt::Let {
                id,
                init: Some(init),
                mutable: false,
                lexical: true,
                ..
            } = stmt
            {
                if let Some(range) = window(init, &|id| consts.get(&id).copied()) {
                    consts.insert(*id, range);
                }
            }
        }
    });

    let mut scan = Scan {
        dims: tables.iter().map(|t| (t.id, (t.rows, t.cols))).collect(),
        facts,
        consts,
        writes,
        proven: HashMap::new(),
        rows: HashMap::new(),
        bound: Vec::new(),
        counters: Vec::new(),
        sabotage: std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("flat2d"),
    };
    for_each_root(hir, &mut |root| match root {
        Root::Expr(e) => scan.expr(e),
        Root::Body(body) => scan.body(body),
    });
    let all_proven = |id: u32| {
        total.get(&id).copied().unwrap_or(0) == scan.proven.get(&id).copied().unwrap_or(0)
    };
    tables.retain(|t| {
        all_proven(t.id)
            && scan
                .rows
                .iter()
                .all(|(row, table)| *table != t.id || all_proven(*row))
    });
    tables
}

/// Another module may read or write the array under `name`.
fn is_exported(hir: &Module, name: &str) -> bool {
    hir.exported_objects.iter().any(|n| n == name)
        || hir
            .exports
            .iter()
            .any(|e| matches!(e, Export::Named { local, .. } if local == name))
}

enum Root<'a> {
    Expr(&'a Expr),
    Body(&'a [Stmt]),
}

/// Every top-level body and free-standing expression of the module, each once.
/// Closures are reached from there.
fn for_each_root<'a>(hir: &'a Module, f: &mut dyn FnMut(Root<'a>)) {
    fn body<'a>(params: &'a [Param], stmts: &'a [Stmt], f: &mut dyn FnMut(Root<'a>)) {
        for default in params.iter().filter_map(|p| p.default.as_ref()) {
            f(Root::Expr(default));
        }
        f(Root::Body(stmts));
    }
    body(&[], &hir.init, f);
    for g in &hir.globals {
        g.init.iter().for_each(|e| f(Root::Expr(e)));
    }
    for func in &hir.functions {
        body(&func.params, &func.body, f);
    }
    for c in &hir.classes {
        c.extends_expr.iter().for_each(|e| f(Root::Expr(e)));
        for member in &c.computed_members {
            f(Root::Expr(&member.key_expr));
        }
        for field in c.fields.iter().chain(&c.static_fields) {
            field.key_expr.iter().for_each(|e| f(Root::Expr(e)));
            field.init.iter().for_each(|e| f(Root::Expr(e)));
        }
        let functions = c
            .constructor
            .iter()
            .chain(&c.methods)
            .chain(&c.static_methods)
            .chain(c.getters.iter().map(|(_, g)| g))
            .chain(c.setters.iter().map(|(_, s)| s))
            .chain(c.computed_members.iter().map(|m| &m.function));
        for func in functions {
            body(&func.params, &func.body, f);
        }
    }
}

fn count_stmt_writes(stmts: &[Stmt], writes: &mut HashMap<u32, u32>) {
    perry_hir::tdz_check::for_each_stmts_expr_shallow(stmts, &mut |e| count_write(e, writes));
    perry_hir::tdz_check::for_each_stmt_shallow(stmts, &mut |stmt| {
        if let Stmt::ReleaseBoxes(ids) = stmt {
            for id in ids {
                *writes.entry(*id).or_default() += 1;
            }
        }
    });
}

fn count_writes(e: &Expr, writes: &mut HashMap<u32, u32>) {
    count_write(e, writes);
    perry_hir::walker::walk_expr_children(e, &mut |child| count_writes(child, writes));
}

/// The write `e` itself makes; a closure's body counts here.
fn count_write(e: &Expr, writes: &mut HashMap<u32, u32>) {
    match e {
        Expr::LocalSet(id, _) | Expr::Update { id, .. } => *writes.entry(*id).or_default() += 1,
        Expr::Closure { body, .. } => count_stmt_writes(body, writes),
        _ => {}
    }
}

/// `Some((lo, hi))`: the value of `e` is an integer in `[lo, hi]` at every
/// evaluation, given that of the locals `leaf` knows.
fn window(e: &Expr, leaf: &dyn Fn(u32) -> Option<Range>) -> Option<Range> {
    let exact = |(lo, hi): Range| (lo >= -EXACT && hi <= EXACT).then_some((lo, hi));
    match e {
        Expr::LocalGet(id) => leaf(*id),
        Expr::Unary {
            op: UnaryOp::Neg,
            operand,
        } => window(operand, leaf).map(|(lo, hi)| (-hi, -lo)),
        Expr::Binary {
            op, left, right, ..
        } => {
            // A mask or a shift bounds its result whatever its operand is.
            if let Some(range) = static_index_window(e) {
                return exact(range);
            }
            let (ll, lh) = window(left, leaf)?;
            let (rl, rh) = window(right, leaf)?;
            exact(match op {
                BinaryOp::Add => (ll + rl, lh + rh),
                BinaryOp::Sub => (ll - rh, lh - rl),
                BinaryOp::Mul => {
                    let ends = [
                        ll.checked_mul(rl)?,
                        ll.checked_mul(rh)?,
                        lh.checked_mul(rl)?,
                        lh.checked_mul(rh)?,
                    ];
                    (*ends.iter().min()?, *ends.iter().max()?)
                }
                BinaryOp::Mod if ll >= 0 && rl > 0 => (0, lh.min(rh - 1)),
                BinaryOp::BitOr
                    if (rl, rh) == (0, 0)
                        && ll >= i64::from(i32::MIN)
                        && lh <= i64::from(i32::MAX) =>
                {
                    (ll, lh)
                }
                _ => return None,
            })
        }
        _ => static_index_window(e).and_then(exact),
    }
}

struct Scan<'a> {
    /// Candidate table -> (rows, cols).
    dims: HashMap<u32, (usize, usize)>,
    facts: &'a dyn Fn(u32) -> Option<Range>,
    /// `const`s with a proven range.
    consts: HashMap<u32, Range>,
    /// Writes to a local anywhere in the module, its `let` excluded.
    writes: HashMap<u32, u32>,
    /// References to a table or a row binding that are proven reads.
    proven: HashMap<u32, u32>,
    /// `const r = X[i]` with a proven row -> X.
    rows: HashMap<u32, u32>,
    /// The row bindings whose declaration ran before the current statement:
    /// those declared earlier in an enclosing statement list of this body.
    /// Another `case` of a `switch`, or a closure, is not covered.
    bound: Vec<u32>,
    /// The counters of the enclosing `for` loops of this body.
    counters: Vec<(u32, Range)>,
    sabotage: bool,
}

impl Scan<'_> {
    fn window(&self, e: &Expr) -> Option<Range> {
        window(e, &|id| {
            self.counters
                .iter()
                .rev()
                .find(|(c, _)| *c == id)
                .map(|(_, range)| *range)
                .or_else(|| self.consts.get(&id).copied())
                .or_else(|| (self.facts)(id))
        })
    }

    fn in_range(&self, key: &Expr, len: usize) -> bool {
        self.sabotage
            || self
                .window(key)
                .is_some_and(|(lo, hi)| lo >= 0 && hi < len as i64)
    }

    fn mark(&mut self, id: u32) {
        *self.proven.entry(id).or_default() += 1;
    }

    /// `e` is `X[i]` over a candidate `X`: the table and `i`.
    fn row_read<'e>(&self, e: &'e Expr) -> Option<(u32, &'e Expr)> {
        let (Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }) = e
        else {
            return None;
        };
        match object.as_ref() {
            Expr::LocalGet(id) if self.dims.contains_key(id) => Some((*id, index)),
            _ => None,
        }
    }

    fn body(&mut self, stmts: &[Stmt]) {
        // A closure may run when an outer counter has moved on, and it does not
        // see the row slot of the function around it.
        let counters = std::mem::take(&mut self.counters);
        let bound = std::mem::take(&mut self.bound);
        self.stmts(stmts);
        self.counters = counters;
        self.bound = bound;
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        let depth = self.bound.len();
        for stmt in stmts {
            self.stmt(stmt);
        }
        self.bound.truncate(depth);
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Let {
                id,
                init: Some(init),
                mutable,
                lexical,
                ..
            } => {
                if let (false, true, Some((table, row))) = (*mutable, *lexical, self.row_read(init))
                {
                    if self.in_range(row, self.dims[&table].0) {
                        self.mark(table);
                        self.rows.insert(*id, table);
                        self.bound.push(*id);
                    }
                    self.expr(row);
                    return;
                }
                self.expr(init);
            }
            Stmt::Let { init: None, .. } => {}
            Stmt::Expr(e) | Stmt::Throw(e) => self.expr(e),
            Stmt::Return(e, _) => e.iter().for_each(|e| self.expr(e)),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                self.stmts(then_branch);
                else_branch.iter().for_each(|b| self.stmts(b));
            }
            Stmt::While { condition, body } => {
                self.expr(condition);
                self.stmts(body);
            }
            Stmt::DoWhile { body, condition } => {
                self.stmts(body);
                self.expr(condition);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                init.iter().for_each(|s| self.stmt(s));
                condition.iter().for_each(|e| self.expr(e));
                let counter =
                    self.for_counter(init.as_deref(), condition.as_ref(), update.as_ref());
                let depth = self.counters.len();
                self.counters.extend(counter);
                self.stmts(body);
                self.counters.truncate(depth);
                update.iter().for_each(|e| self.expr(e));
            }
            Stmt::Labeled { body, .. } => self.stmt(body),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.stmts(body);
                catch.iter().for_each(|c| self.stmts(&c.body));
                finally.iter().for_each(|b| self.stmts(b));
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant);
                for case in cases {
                    case.test.iter().for_each(|e| self.expr(e));
                    self.stmts(&case.body);
                }
            }
            Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
    }

    /// `for (let c = A; c < B; c++)` (or `<=`, and `> >=` with `c--`) whose
    /// update is the only write of `c`: `c` and its range in the loop body.
    fn for_counter(
        &self,
        init: Option<&Stmt>,
        condition: Option<&Expr>,
        update: Option<&Expr>,
    ) -> Option<(u32, Range)> {
        let Stmt::Let {
            id,
            init: Some(start),
            ..
        } = init?
        else {
            return None;
        };
        let Expr::Update {
            id: stepped, op, ..
        } = update?
        else {
            return None;
        };
        let Expr::Compare {
            op: compare,
            left,
            right,
            ..
        } = condition?
        else {
            return None;
        };
        if stepped != id
            || self.writes.get(id) != Some(&1)
            || !matches!(left.as_ref(), Expr::LocalGet(c) if c == id)
        {
            return None;
        }
        let (start_lo, start_hi) = self.window(start)?;
        let (bound_lo, bound_hi) = self.window(right)?;
        let range = match (op, compare) {
            (UpdateOp::Increment, CompareOp::Lt) => (start_lo, bound_hi - 1),
            (UpdateOp::Increment, CompareOp::Le) => (start_lo, bound_hi),
            (UpdateOp::Decrement, CompareOp::Gt) => (bound_lo + 1, start_hi),
            (UpdateOp::Decrement, CompareOp::Ge) => (bound_lo, start_hi),
            _ => return None,
        };
        // An empty range is a body that never runs.
        (range.0 <= range.1).then_some((*id, range))
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
                if let Some((table, row)) = self.row_read(object) {
                    let (rows, cols) = self.dims[&table];
                    if self.in_range(row, rows) && self.in_range(index, cols) {
                        self.mark(table);
                    }
                    self.expr(row);
                    self.expr(index);
                    return;
                }
                if let Expr::LocalGet(id) = object.as_ref() {
                    if let Some(table) = self.rows.get(id).copied() {
                        if self.bound.contains(id) && self.in_range(index, self.dims[&table].1) {
                            self.mark(*id);
                        }
                        self.expr(index);
                        return;
                    }
                }
                self.expr(object);
                self.expr(index);
            }
            // `delete X[i][j]` removes the element: a write, not a read.
            Expr::Delete(target) => {
                if let Expr::IndexGet { object, index, .. } = target.as_ref() {
                    self.expr(object);
                    self.expr(index);
                } else {
                    self.expr(target);
                }
            }
            Expr::Closure { params, body, .. } => {
                for default in params.iter().filter_map(|p| p.default.as_ref()) {
                    self.expr(default);
                }
                self.body(body);
            }
            _ => perry_hir::walker::walk_expr_children(e, &mut |child| self.expr(child)),
        }
    }
}

#[cfg(test)]
#[path = "flat_const_tables_tests.rs"]
mod tests;
