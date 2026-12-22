//! How far a `var` declarator's proof about its value reaches.
//!
//! Lowering records what an initializer proves about its binding
//! (`FnCtx::proven_local_types` and the alias and range facts of
//! `lower_let`) where it meets the `Let`, and every read lowered later may
//! use it. For a `let` or `const` that is exact: the scope of the binding is
//! the statement list of its declaration. A `var` is one binding for the
//! whole function, so a read outside that list may run when the declarator
//! did not (`if (c) { var w = 3 } w === undefined`) or after another
//! declarator of the same name. [`collect`] names the `var`s with such a
//! read; `stmt::end_var_proofs` ends their proofs with the statement list
//! that holds the declarator.

use std::collections::{HashMap, HashSet};

use perry_hir::walker::stmt_for_each_child;
use perry_hir::{Expr, Module, Stmt};

use super::read_before_write::reads_before_write;

/// The reach of a declarator's proof; a `var` not in the map keeps its proof
/// at every later read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProofScope {
    /// The rest of the statement list that holds the declarator.
    List,
    /// No read: a loop runs a second declarator, so a read inside the loop
    /// sees the value of either.
    Nowhere,
}

pub(crate) type VarProofScopes = HashMap<u32, ProofScope>;

/// The declarators of one `var` in a body.
#[derive(Default)]
struct Declarators {
    count: usize,
    nested: bool,
}

/// The `var`s of every body of the module whose proofs do not reach all
/// later reads.
pub(crate) fn collect(hir: &Module) -> VarProofScopes {
    let mut out = VarProofScopes::new();
    crate::scope_env::for_each_body(hir, &mut |_, body| judge(body, &mut out));
    out
}

fn judge(body: &[Stmt], out: &mut VarProofScopes) {
    let declared = declarators(body);
    let nested = |single: bool| -> HashSet<u32> {
        declared
            .iter()
            .filter(|(_, d)| d.nested && (d.count == 1) == single)
            .map(|(id, _)| *id)
            .collect()
    };
    let once = nested(true);
    if !once.is_empty() {
        let early = reads_before_write(body, &once);
        out.extend(early.into_iter().map(|id| (id, ProofScope::List)));
    }
    let several = nested(false);
    if !several.is_empty() {
        out.extend(several.iter().map(|id| (*id, ProofScope::List)));
        for stmt in body {
            judge_loops(stmt, &several, &declared, out);
        }
    }
}

/// A proof made before a loop reaches the reads of its first iteration only,
/// when the loop declares the `var` again after them.
fn judge_loops(
    stmt: &Stmt,
    several: &HashSet<u32>,
    declared: &HashMap<u32, Declarators>,
    out: &mut VarProofScopes,
) {
    if matches!(
        stmt,
        Stmt::While { .. } | Stmt::DoWhile { .. } | Stmt::For { .. }
    ) {
        let list = std::slice::from_ref(stmt);
        let again: HashSet<u32> = declarators(list)
            .into_iter()
            .filter(|(id, d)| several.contains(id) && d.count < declared[id].count)
            .map(|(id, _)| id)
            .collect();
        if !again.is_empty() {
            let early = reads_before_write(list, &again);
            out.extend(early.into_iter().map(|id| (id, ProofScope::Nowhere)));
        }
    }
    stmt_for_each_child(stmt, &mut |s| judge_loops(s, several, declared, out));
}

/// The `var` declarators of `body` by binding. The `undefined` that hoisting
/// stores at the top of the body is the binding's start value, not one.
fn declarators(body: &[Stmt]) -> HashMap<u32, Declarators> {
    fn visit(stmt: &Stmt, nested: bool, out: &mut HashMap<u32, Declarators>) {
        match stmt {
            Stmt::Let {
                id,
                init,
                lexical: false,
                ..
            } => {
                if nested || !matches!(init, None | Some(Expr::Undefined)) {
                    let d = out.entry(*id).or_default();
                    d.count += 1;
                    d.nested |= nested;
                }
            }
            // The initializer of a `for` runs whenever the statement does.
            Stmt::For {
                init: Some(init),
                body,
                ..
            } => {
                visit(init, nested, out);
                body.iter().for_each(|s| visit(s, true, out));
            }
            _ => stmt_for_each_child(stmt, &mut |s| visit(s, true, out)),
        }
    }
    let mut out = HashMap::new();
    body.iter().for_each(|s| visit(s, false, &mut out));
    out
}

/// The `var`s of `body` that a read can find holding something other than one
/// declarator's value: a second declarator's, or the `undefined` of a
/// declarator that has not run.
pub(crate) fn several_valued(body: &[Stmt]) -> HashSet<u32> {
    let declared = declarators(body);
    let once = declared
        .iter()
        .filter(|(_, d)| d.count == 1)
        .map(|(id, _)| *id)
        .collect();
    let mut out = reads_before_write(body, &once);
    out.extend(declared.keys().filter(|id| !once.contains(id)));
    out
}

/// The `var`s `list` declares itself, not in a nested list.
pub(crate) fn declared_in_list(list: &[Stmt]) -> impl Iterator<Item = u32> + '_ {
    list.iter().filter_map(|stmt| {
        let decl = match stmt {
            Stmt::For {
                init: Some(init), ..
            } => init.as_ref(),
            other => other,
        };
        match decl {
            Stmt::Let {
                id, lexical: false, ..
            } => Some(*id),
            _ => None,
        }
    })
}

#[cfg(test)]
#[path = "var_proof_scope_tests.rs"]
mod tests;
