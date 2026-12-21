//! Single-definition receivers across the class-capture lowering.
//! A class environment rebind names the outer local only if every
//! registration copies that local and no member changes the slot.
//! Shared mutable captures use a compiler cell, initialized to [undefined]
//! with a synthetic store and reads of index zero (shared_mutable_capture).

use super::{addr, ModuleExports, Refs};
use crate::pts::{FxHashMap, FxHashSet};
use perry_hir::{tdz_check, Expr, Module, Stmt};

type Slot = (String, u32);

fn local(e: &Expr) -> Option<u32> {
    match e {
        Expr::LocalGet(id) => Some(*id),
        _ => None,
    }
}

pub(super) fn cell_read(e: &Expr) -> Option<u32> {
    match e {
        Expr::IndexGet {
            object,
            index,
            byte_offset: 0,
            element_offset: 0,
            byte_end: 0,
        } if matches!(index.as_ref(), Expr::Integer(0)) => local(object),
        _ => None,
    }
}

pub(super) fn captures(module: &Module, refs: &Refs, out: &mut ModuleExports) {
    if out.calls.is_empty() {
        return;
    }
    let mut slots: FxHashMap<Slot, Option<u32>> = FxHashMap::default();
    let mut rebinds = Vec::new();
    let mut cells = FxHashSet::default();
    let mut publish = Vec::new();
    let mut ctor = FxHashMap::default();
    tdz_check::for_each_module_stmt_list(module, &mut |ss| {
        for s in ss {
            let Stmt::Let {
                id, init: Some(v), ..
            } = s
            else {
                continue;
            };
            if refs.lets.get(id) != Some(&1)
                || refs.opaque.contains(id)
                || refs.writes.contains_key(id)
            {
                continue;
            }
            match v {
                Expr::ClassEnvGet {
                    class_name, index, ..
                } => rebinds.push((*id, (class_name.clone(), *index))),
                Expr::Array(a, None) if matches!(a.as_slice(), [Expr::Undefined]) => {
                    cells.insert(*id);
                }
                _ => {}
            }
        }
    });
    tdz_check::for_each_module_expr(module, &mut |e| match e {
        Expr::RegisterClassCaptures {
            class_name,
            captures,
        }
        | Expr::RefreshClassExprCaptures {
            template: class_name,
            captures,
            ..
        }
        | Expr::ClassExprFresh {
            template: class_name,
            captured_args: captures,
            ..
        } => {
            for (i, c) in captures.iter().enumerate() {
                let id = local(c);
                let src = slots.entry((class_name.clone(), i as u32)).or_insert(id);
                if *src != id {
                    *src = None;
                }
            }
        }
        Expr::ClassEnvSet {
            class_name,
            index,
            value,
            publish: p,
            ..
        } => {
            let slot = (class_name.clone(), *index);
            if *p {
                publish.push((slot, local(value)));
            } else {
                slots.insert(slot, None);
            }
        }
        Expr::LocalSet(id, v) if refs.writes.get(id) == Some(&1) && !refs.opaque.contains(id) => {
            if let Expr::ClassCaptureValue {
                class_name,
                index,
                fallback: Some(f),
                ..
            } = v.as_ref()
            {
                if local(f) == Some(*id) {
                    ctor.insert(*id, (class_name.clone(), *index));
                }
            }
        }
        _ => {}
    });
    // The constructor republishes a hidden argument from this very slot.
    for (slot, arg) in publish {
        if let Some(id) = arg.filter(|id| ctor.get(id) == Some(&slot)) {
            rebinds.push((id, slot));
        } else {
            slots.insert(slot, None);
        }
    }
    let mut outer = FxHashMap::default();
    for (id, slot) in rebinds {
        if let Some(&Some(src)) = slots.get(&slot) {
            outer.insert(id, src);
            if let Some(&k) = out.locals.get(&src) {
                out.locals.insert(id, k);
            }
        }
    }
    // Account for every use of a candidate cell, including constructor
    // forwarding. A second store or any read exposing the handle rules it out.
    let mut writes = FxHashMap::default();
    let mut uses = FxHashMap::<u32, u32>::default();
    tdz_check::for_each_module_expr(module, &mut |e| {
        let mut consume = |v: &Expr| {
            if let Some(id) = local(v) {
                *uses.entry(id).or_default() += 1;
            }
        };
        match e {
            Expr::IndexGet { object, .. } if cell_read(e).is_some() => consume(object),
            Expr::IndexSet {
                object,
                index,
                value,
                byte_offset: 0,
                byte_end: 0,
                element_offset: 0,
            } if matches!(index.as_ref(), Expr::Integer(0)) => {
                let Some(id) = local(object) else { return };
                consume(object);
                let src = outer.get(&id).copied().unwrap_or(id);
                if id != src || writes.insert(src, addr(value)).is_some() {
                    cells.remove(&src);
                }
            }
            Expr::RegisterClassCaptures { captures, .. }
            | Expr::RefreshClassExprCaptures { captures, .. }
            | Expr::ClassExprFresh {
                captured_args: captures,
                ..
            } => captures.iter().for_each(consume),
            Expr::ClassEnvSet {
                publish: true,
                value,
                ..
            } => consume(value),
            Expr::ClassCaptureValue {
                fallback: Some(v), ..
            } => consume(v),
            Expr::New {
                args,
                cap_args_appended,
                ..
            } => {
                args.iter()
                    .rev()
                    .take(*cap_args_appended as usize)
                    .for_each(consume);
            }
            _ => {}
        }
    });
    let closed = |id: &u32| refs.reads.get(id) == uses.get(id);
    cells.retain(|id| closed(id));
    for (id, src) in &outer {
        if !closed(id) {
            cells.remove(src);
        }
    }
    for src in cells {
        if let Some(&i) = writes.get(&src).and_then(|at| out.calls.get(at)) {
            out.cells.insert(src, i);
        }
    }
    for (id, src) in outer {
        if let Some(&i) = out.cells.get(&src) {
            out.cells.insert(id, i);
        }
    }
}
