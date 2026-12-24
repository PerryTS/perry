//! Which literal methods have a function object the program never reads.
//!
//! Each evaluation of an object literal makes new function objects for its
//! methods (ECMA-262 15.4.5). A program can tell them apart only after it
//! has read one as a value: a call `o.m()` does not hand it out. For the
//! methods named here codegen shares one object between the evaluations.
//!
//! The function's token must not have escaped, and no node may hold it but
//! the properties themselves, the ones that lead there and the callee of a
//! call (`BIRTH`). Every other node is taken for a read.

use crate::model::{FnIdx, Model, NodeId, TokKind};
use crate::pts::FxHashSet;
use perry_hir::fn_proto::FnProtoKind;
use perry_hir::{Expr, Module};
use std::collections::BTreeSet;

/// The labels of the nodes a literal's method passes on its way into the
/// property (the function value, the parameter of the literal's shape, their
/// copies per call), and of the callee of a method call. A value read makes a
/// node of its own (`load`, `idxload`, `ownvalues`, ...), and an observation
/// node of a shared body holds it for every call (`Node::obs`).
const BIRTH: &[&str] = &["tok", "local", "inst", "callee-relay"];

/// The literal methods without a capture that no program code reads, as
/// `(module, func_id)`. A generator is none of them: `getPrototypeOf(o.g())`
/// shows its own `prototype`.
pub(crate) fn unread(m: &Model, modules: &[(&str, &Module)]) -> BTreeSet<(u32, u32)> {
    if m.aborted {
        return BTreeSet::new();
    }
    let mut plain: FxHashSet<(u32, u32)> = FxHashSet::default();
    for (at, (_, module)) in modules.iter().enumerate() {
        if module.non_constructor_funcs.is_empty() {
            continue;
        }
        perry_hir::walker::module_for_each_expr(module, &mut |e| {
            if let Expr::Closure {
                func_id,
                captures,
                captures_this: false,
                captures_new_target: false,
                is_arrow: false,
                is_async,
                is_generator,
                body,
                ..
            } = e
            {
                let kind =
                    FnProtoKind::of_closure(module, *func_id, *is_async, *is_generator, body);
                if captures.is_empty()
                    && module.non_constructor_funcs.contains(func_id)
                    && matches!(kind, FnProtoKind::Function | FnProtoKind::Async)
                {
                    plain.insert((at as u32, *func_id));
                }
            }
        });
    }
    let mut unread: FxHashSet<FnIdx> = m
        .funcs
        .iter()
        .enumerate()
        .filter(|(_, f)| plain.contains(&(f.module, f.func_id)))
        .map(|(i, _)| i as FnIdx)
        .collect();
    let read = |t: u32, unread: &mut FxHashSet<FnIdx>| {
        if let TokKind::Func(f, _) = m.toks[t as usize] {
            unread.remove(&f);
        }
    };
    for &t in m.escaped.keys() {
        read(t, &mut unread);
    }
    let properties: FxHashSet<NodeId> = m
        .fields
        .values()
        .chain(m.field_any.values())
        .chain(m.all_fields.values())
        .copied()
        .collect();
    // Nodes share the storage of equal sets: each is read once.
    let mut seen: FxHashSet<usize> = FxHashSet::default();
    let mut toks = Vec::new();
    for (n, node) in m.nodes.iter().enumerate() {
        if unread.is_empty() {
            break;
        }
        if properties.contains(&(n as NodeId))
            || BIRTH.contains(&m.labels[n])
            || node.pts.storage_id().is_some_and(|id| !seen.insert(id))
        {
            continue;
        }
        toks.clear();
        node.pts.sorted_into(&mut toks);
        for &t in &toks {
            read(t, &mut unread);
        }
    }
    unread
        .into_iter()
        .map(|f| (m.funcs[f as usize].module, m.funcs[f as usize].func_id))
        .collect()
}
