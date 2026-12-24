//! Functions declared in a block: lexical bindings initialized at block entry in
//! both strict and sloppy code (#10079). Only their closure initializers move:
//! Annex B's outer-var copies stay at the textual declaration positions.
//!
//! The cases of a `switch` are one block.

use std::collections::{HashMap, HashSet};

use swc_ecma_ast as ast;

use super::compute_prealloc_for_hoisted_closures;
use crate::ir::{Expr, Stmt};
use crate::lower::LoweringContext;
use crate::types::{LocalId, Type};

/// What [`enter`] bound, for [`leave`].
pub(crate) struct BlockFns {
    ids: HashSet<LocalId>,
    saved: Vec<((u32, String), Option<LocalId>)>,
}

/// Bind the functions `stmts` declare, before any of them is lowered.
pub(crate) fn enter<'a>(
    ctx: &mut LoweringContext,
    stmts: impl IntoIterator<Item = &'a ast::Stmt>,
) -> BlockFns {
    let mut ids = HashSet::new();
    let mut block_ids = HashMap::new();
    let mut saved = Vec::new();
    for stmt in stmts {
        let ast::Stmt::Decl(ast::Decl::Fn(fn_decl)) = stmt else {
            continue;
        };
        if fn_decl.function.body.is_none() {
            continue;
        }
        let name = fn_decl.ident.sym.to_string();
        // Always shadow enclosing bindings, including parameters and Annex
        // B's hoisted var. Duplicate declarations in this block share one id.
        let id = *block_ids
            .entry(name.clone())
            .or_insert_with(|| ctx.define_local(name.clone(), Type::Any));
        let key = (fn_decl.ident.span.lo.0, name);
        let previous = ctx.block_fn_decl_bindings.insert(key.clone(), id);
        saved.push((key, previous));
        ids.insert(id);
    }
    BlockFns { ids, saved }
}

/// The block is lowered: undo [`enter`]. Returns the ids of its functions.
pub(crate) fn leave(ctx: &mut LoweringContext, fns: BlockFns) -> HashSet<LocalId> {
    for (key, previous) in fns.saved.into_iter().rev() {
        if let Some(id) = previous {
            ctx.block_fn_decl_bindings.insert(key, id);
        } else {
            ctx.block_fn_decl_bindings.remove(&key);
        }
    }
    fns.ids
}

/// Take the initializers of the functions `ids` out of the statement lists of
/// their block. Returns what runs when the block is entered.
pub(crate) fn take_out(
    ctx: &LoweringContext,
    ids: &HashSet<LocalId>,
    lists: &mut [&mut Vec<Stmt>],
) -> Vec<Stmt> {
    if ids.is_empty() {
        return Vec::new();
    }
    let mut hoisted = Vec::new();
    for list in lists.iter_mut() {
        for stmt in std::mem::take(*list) {
            let is_hoisted = matches!(
                &stmt,
                Stmt::Let { id, init: Some(Expr::Closure { .. } | Expr::FuncRef(_)), .. }
                    if ids.contains(id)
            );
            if is_hoisted {
                hoisted.push(stmt);
            } else {
                list.push(stmt);
            }
        }
    }
    let combined: Vec<_> = hoisted
        .iter()
        .chain(lists.iter().flat_map(|list| list.iter()))
        .cloned()
        .collect();
    let mut prealloc = compute_prealloc_for_hoisted_closures(&combined, ids);
    // A hoisted closure may capture a forward lexical from this block. Its
    // TDZ cell is already allocated here; never replace it with an ordinary
    // undefined-seeded cell or hoist a nested block's cell into this scope.
    prealloc.retain(|id| !ctx.nested_forward_scope_ids.contains(id));
    if !prealloc.is_empty() {
        hoisted.insert(0, Stmt::PreallocateBoxes(prealloc));
    }
    hoisted
}
