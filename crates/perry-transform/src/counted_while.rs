//! Two source spellings of a counted reduction, rewritten to the one the loop
//! tiers match.
//!
//! **A counted `while`** (R-WHILE-FOR). `let i = 0; ... while (i < n) { B; i++ }`
//! becomes `for (let i = 0; i < n; i++) { B }`. The two run the same
//! evaluations in the same order when
//!
//! * the update is the body's last statement and no `continue` reaches the end
//!   of this loop's body past it (a `continue` skips the update in a `while`
//!   and runs it in a `for`);
//! * the counter's declaration stands in the loop's own statement list, its
//!   initializer is an integer literal (moving it past the statements between
//!   runs nothing), and every other occurrence of the counter in the module is
//!   inside the loop, so nothing sees the shorter scope;
//! * no closure or class expression stands in the loop: a `for (let ...)` head
//!   gives each iteration its own binding, which only a capture can tell.
//!
//! Only a counter the loop writes once, tested by the loop's own ordered
//! compare, is rewritten: any other loop gains nothing.
//!
//! **A coerced store** (R-COERCED-STORE). `s = a + b; s = s >>> 0;` becomes
//! `s = (a + b) >>> 0;` for an adjacent pair whose first value is arithmetic
//! and whose second applies one bitwise operator with an integer literal to
//! `s`. Arithmetic yields a primitive, so the operator runs no code. It can
//! throw only when both operands were BigInts; then the first store has
//! happened in the source and not here, so the rule also needs that nothing
//! can read `s` after the throw: `s` is a local of a function with no `try`,
//! and no closure mentions it.
//!
//! Async and generator bodies are left alone (their locals are frame cells),
//! and so are top-level declarations of module init (registered globals).
//! `PERRY_COUNTED_WHILE=0` and `PERRY_COERCED_STORE=0` turn the rules off.

use std::collections::HashMap;

use perry_hir::types::LocalId;
use perry_hir::walker::{walk_expr_children, walk_expr_children_mut};
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Stmt};

use crate::local_occurrences::{count_list_occurrences, count_module_occurrences};

fn on(var: &str) -> bool {
    !matches!(
        std::env::var(var).as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

struct Cx {
    /// Occurrences of every local in the whole module.
    all: HashMap<LocalId, usize>,
    counted: bool,
    coerced: bool,
}

pub fn run(module: &mut Module) {
    let cx = Cx {
        counted: on("PERRY_COUNTED_WHILE"),
        coerced: on("PERRY_COERCED_STORE"),
        all: count_module_occurrences(module),
    };
    if !cx.counted && !cx.coerced {
        return;
    }
    for f in &mut module.functions {
        rewrite_function(f, &cx);
    }
    for class in &mut module.classes {
        for f in class
            .constructor
            .iter_mut()
            .chain(&mut class.methods)
            .chain(&mut class.static_methods)
            .chain(class.getters.iter_mut().map(|(_, f)| f))
            .chain(class.setters.iter_mut().map(|(_, f)| f))
            .chain(class.computed_members.iter_mut().map(|m| &mut m.function))
        {
            rewrite_function(f, &cx);
        }
    }
    // Module init: its top-level declarations are globals; no local of it is
    // unobservable after a throw.
    for stmt in &mut module.init {
        nested(stmt, &cx, &HashMap::new());
    }
}

fn rewrite_function(f: &mut Function, cx: &Cx) {
    let suspends = f.is_async || f.is_generator;
    body(&mut f.body, suspends, cx);
}

/// One function body. `private`: the locals a throw leaves unobservable, with
/// their count of occurrences, all in this body and outside closures.
fn body(stmts: &mut Vec<Stmt>, suspends: bool, cx: &Cx) {
    if suspends {
        // Closures in it are bodies of their own.
        for s in stmts {
            each_expr(s, &mut |e| closures(e, cx));
        }
        return;
    }
    let mut private = HashMap::new();
    if cx.coerced && !has_try(stmts) {
        private = count_list_occurrences(stmts);
        let mut captured = HashMap::new();
        for s in stmts.iter() {
            closure_occurrences(s, &mut captured);
        }
        private.retain(|id, n| !captured.contains_key(id) && cx.all.get(id) == Some(n));
    }
    list(stmts, cx, &private);
}

fn list(stmts: &mut Vec<Stmt>, cx: &Cx, private: &HashMap<LocalId, usize>) {
    for s in stmts.iter_mut() {
        nested(s, cx, private);
    }
    let mut i = 0;
    while i < stmts.len() {
        if cx.coerced && i + 1 < stmts.len() {
            if let Some(joined) = coerced_store(&stmts[i], &stmts[i + 1], private) {
                stmts[i] = joined;
                stmts.remove(i + 1);
            }
        }
        if cx.counted {
            if let Some(decl) = counted_while(stmts, i, cx) {
                let Stmt::While {
                    condition,
                    mut body,
                } = std::mem::replace(&mut stmts[i], Stmt::Break)
                else {
                    unreachable!("counted_while matched a while");
                };
                let Some(Stmt::Expr(update)) = body.pop() else {
                    unreachable!("counted_while matched the update");
                };
                let init = stmts.remove(decl);
                i -= 1;
                stmts[i] = Stmt::For {
                    init: Some(Box::new(init)),
                    condition: Some(condition),
                    update: Some(update),
                    body,
                };
            }
        }
        i += 1;
    }
}

/// Lists and closure bodies inside one statement.
fn nested(stmt: &mut Stmt, cx: &Cx, private: &HashMap<LocalId, usize>) {
    own_exprs(stmt, &mut |e| closures(e, cx));
    own_lists(stmt, &mut |l| list(l, cx, private));
    match stmt {
        Stmt::For {
            init: Some(init), ..
        } => nested(init, cx, private),
        Stmt::Labeled { body, .. } => nested(body, cx, private),
        _ => {}
    }
}

fn closures(e: &mut Expr, cx: &Cx) {
    if let Expr::Closure {
        body: stmts,
        is_async,
        is_generator,
        ..
    } = e
    {
        body(stmts, *is_async || *is_generator, cx);
    }
    walk_expr_children_mut(e, &mut |c| closures(c, cx));
}

/// `stmts[at]` is a counted `while` of the rule: the index of its counter's
/// declaration.
fn counted_while(stmts: &[Stmt], at: usize, cx: &Cx) -> Option<usize> {
    let Stmt::While { condition, body } = &stmts[at] else {
        return None;
    };
    let (last, rest) = body.split_last()?;
    if rest.is_empty() {
        return None;
    }
    let is = |e: &Expr, id: LocalId| matches!(e, Expr::LocalGet(l) if *l == id);
    let one = |e: &Expr| matches!(e, Expr::Integer(1));
    let counter = match last {
        Stmt::Expr(Expr::Update { id, .. }) => *id,
        Stmt::Expr(Expr::LocalSet(id, value)) => match value.as_ref() {
            Expr::Binary {
                op: BinaryOp::Add,
                left,
                right,
                ..
            } if is(left, *id) && one(right) => *id,
            _ => return None,
        },
        _ => return None,
    };
    let Expr::Compare {
        op: CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge,
        left,
        right,
        ..
    } = condition
    else {
        return None;
    };
    if is(left, counter) == is(right, counter) {
        return None;
    }
    if reaches_update(rest) || writes(rest, counter) {
        return None;
    }
    let mut plain = true;
    for s in std::slice::from_ref(&stmts[at]) {
        visit(s, &mut |e| plain &= !opaque(e));
    }
    if !plain {
        return None;
    }
    let decl = stmts[..at].iter().rposition(|s| {
        matches!(s, Stmt::Let { id, init: Some(Expr::Integer(_)), mutable: true, .. } if *id == counter)
    })?;
    let inside = count_list_occurrences(std::slice::from_ref(&stmts[at]));
    (cx.all.get(&counter).copied() == inside.get(&counter).map(|n| n + 1)).then_some(decl)
}

/// An expression that may capture a binding or suspend.
fn opaque(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Closure { .. } | Expr::ClassExprFresh { .. } | Expr::Await(..) | Expr::Yield { .. }
    )
}

/// A `continue` in `stmts` that targets the loop they are the body of, or
/// any labeled one.
fn reaches_update(stmts: &[Stmt]) -> bool {
    fn labeled(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|s| {
            matches!(s, Stmt::LabeledContinue(_)) || {
                let mut found = false;
                child_lists(s, &mut |l| found |= labeled(l));
                found
            }
        })
    }
    fn plain(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|s| match s {
            Stmt::Continue => true,
            Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. } => false,
            _ => {
                let mut found = false;
                child_lists(s, &mut |l| found |= plain(l));
                found
            }
        })
    }
    labeled(stmts) || plain(stmts)
}

fn writes(stmts: &[Stmt], id: LocalId) -> bool {
    let mut found = false;
    for s in stmts {
        visit(s, &mut |e| {
            found |= matches!(e, Expr::LocalSet(w, _) | Expr::Update { id: w, .. } if *w == id)
                || matches!(e, Expr::WithSet { .. })
        });
    }
    found
}

/// `s = <arithmetic>; s = s <bitwise op> <integer literal>;` as one store.
fn coerced_store(a: &Stmt, b: &Stmt, private: &HashMap<LocalId, usize>) -> Option<Stmt> {
    let (Stmt::Expr(Expr::LocalSet(s, first)), Stmt::Expr(Expr::LocalSet(t, second))) = (a, b)
    else {
        return None;
    };
    if s != t || !private.contains_key(s) {
        return None;
    }
    if !matches!(
        first.as_ref(),
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul,
            ..
        }
    ) {
        return None;
    }
    let mut joined = second.as_ref().clone();
    let Expr::Binary {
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
    } = &mut joined
    else {
        return None;
    };
    if !matches!(left.as_ref(), Expr::LocalGet(l) if l == s)
        || !matches!(right.as_ref(), Expr::Integer(_))
    {
        return None;
    }
    *left = first.clone();
    Some(Stmt::Expr(Expr::LocalSet(*s, Box::new(joined))))
}

fn has_try(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| {
        matches!(s, Stmt::Try { .. }) || {
            let mut found = false;
            child_lists(s, &mut |l| found |= has_try(l));
            found
        }
    })
}

/// Occurrences inside the closures and class expressions of `s`.
fn closure_occurrences(s: &Stmt, out: &mut HashMap<LocalId, usize>) {
    visit(s, &mut |e| {
        if opaque(e) {
            for (id, n) in count_list_occurrences(&[Stmt::Expr(e.clone())]) {
                *out.entry(id).or_insert(0) += n;
            }
        }
    });
}

// ------------------------------------------------------------------ walkers

/// Every expression of `s`, nested statements and subexpressions included;
/// a closure is visited, its body is not.
fn visit(s: &Stmt, f: &mut dyn FnMut(&Expr)) {
    fn deep(e: &Expr, f: &mut dyn FnMut(&Expr)) {
        f(e);
        walk_expr_children(e, &mut |c| deep(c, f));
    }
    match s {
        Stmt::Let { init, .. } => init.iter().for_each(|e| deep(e, f)),
        Stmt::Return(e, _) => e.iter().for_each(|e| deep(e, f)),
        Stmt::Expr(e) | Stmt::Throw(e) => deep(e, f),
        Stmt::If { condition, .. }
        | Stmt::While { condition, .. }
        | Stmt::DoWhile { condition, .. } => deep(condition, f),
        Stmt::For {
            init,
            condition,
            update,
            ..
        } => {
            if let Some(i) = init {
                visit(i, f);
            }
            condition.iter().chain(update).for_each(|e| deep(e, f));
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            deep(discriminant, f);
            cases
                .iter()
                .filter_map(|c| c.test.as_ref())
                .for_each(|e| deep(e, f));
        }
        Stmt::Labeled { .. }
        | Stmt::Try { .. }
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_) => {}
    }
    child_lists(s, &mut |l| l.iter().for_each(|s| visit(s, f)));
}

/// The statement lists directly inside `s`.
fn child_lists(s: &Stmt, f: &mut dyn FnMut(&[Stmt])) {
    match s {
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            f(then_branch);
            if let Some(b) = else_branch {
                f(b);
            }
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => f(body),
        Stmt::Labeled { body, .. } => f(std::slice::from_ref(body)),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            f(body);
            if let Some(c) = catch {
                f(&c.body);
            }
            if let Some(b) = finally {
                f(b);
            }
        }
        Stmt::Switch { cases, .. } => cases.iter().for_each(|c| f(&c.body)),
        _ => {}
    }
}

/// The growable statement lists directly inside `s` (a label's one statement
/// and a `for` init are not lists).
fn own_lists(s: &mut Stmt, f: &mut dyn FnMut(&mut Vec<Stmt>)) {
    match s {
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            f(then_branch);
            if let Some(b) = else_branch {
                f(b);
            }
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => f(body),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            f(body);
            if let Some(c) = catch {
                f(&mut c.body);
            }
            if let Some(b) = finally {
                f(b);
            }
        }
        Stmt::Switch { cases, .. } => cases.iter_mut().for_each(|c| f(&mut c.body)),
        _ => {}
    }
}

/// The expressions `s` holds itself, not those of nested statements.
fn own_exprs(s: &mut Stmt, f: &mut dyn FnMut(&mut Expr)) {
    match s {
        Stmt::Let { init: e, .. } | Stmt::Return(e, _) => e.iter_mut().for_each(f),
        Stmt::Expr(e) | Stmt::Throw(e) => f(e),
        Stmt::If { condition, .. }
        | Stmt::While { condition, .. }
        | Stmt::DoWhile { condition, .. } => f(condition),
        Stmt::For {
            condition, update, ..
        } => condition.iter_mut().chain(update).for_each(f),
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            f(discriminant);
            cases.iter_mut().filter_map(|c| c.test.as_mut()).for_each(f);
        }
        _ => {}
    }
}

/// Every expression directly held by `s` or a statement nested in it.
fn each_expr(s: &mut Stmt, f: &mut dyn FnMut(&mut Expr)) {
    own_exprs(s, f);
    own_lists(s, &mut |l| l.iter_mut().for_each(|s| each_expr(s, f)));
    match s {
        Stmt::For { init: Some(i), .. } => each_expr(i, f),
        Stmt::Labeled { body, .. } => each_expr(body, f),
        _ => {}
    }
}

#[cfg(test)]
#[path = "counted_while_tests.rs"]
mod tests;
