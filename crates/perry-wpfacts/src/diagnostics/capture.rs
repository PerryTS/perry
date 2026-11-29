//! The HIR sites generation records (`Gen::diagnostic_expr`) for the dump and the ledger census.
use crate::model::*;
use crate::pts::FxHashMap;
use crate::r#gen::{Fx, Gen};
use perry_hir::Expr;
use std::collections::BTreeSet;

#[derive(Default)]
pub(crate) struct Capture {
    pub values: FxHashMap<usize, NodeId>,
    pub calls: FxHashMap<NodeId, CallId>,
    pub namespace_receivers: BTreeSet<NodeId>,
    pub(super) sites: Vec<Site>,
}
pub(super) struct Site {
    pub(super) module: u32,
    pub(super) function: FnIdx,
    pub(super) start: u32,
    pub(super) end: u32,
    pub(super) kind: &'static str,
    pub(super) key: String,
    pub(super) origin: &'static str,
    pub(super) receiver: Option<NodeId>,
    pub(super) index: Option<NodeId>,
    pub(super) callee: Option<NodeId>,
    pub(super) result: NodeId,
    pub(super) call: Option<CallId>,
    /// The HIR expression's address (`ledger::census` compares the
    /// recorded sites with the HIR).
    pub(super) addr: usize,
}

impl Gen<'_> {
    pub(crate) fn diagnostic_expr(&mut self, fx: &Fx, e: &Expr, result: NodeId) {
        let Some(d) = &mut self.diagnostic else {
            return;
        };
        let get = |e: &Expr| d.values.get(&(e as *const Expr as usize)).copied();
        let (start, end, kind, key, receiver, index, callee) = match e {
            Expr::PropertyGet {
                object,
                property,
                byte_offset,
                byte_end,
            } => (
                *byte_offset,
                *byte_end,
                "property",
                property.clone(),
                get(object),
                None,
                None,
            ),
            Expr::IndexGet {
                object,
                index,
                element_offset: _,
                byte_offset,
                byte_end,
            } => (
                *byte_offset,
                *byte_end,
                "element",
                "[]".into(),
                get(object),
                get(index),
                None,
            ),
            Expr::Call {
                callee,
                byte_offset,
                byte_end,
                ..
            }
            | Expr::CallSpread {
                callee,
                byte_offset,
                byte_end,
                ..
            } => {
                let (recv, idx, key) = match callee.as_ref() {
                    Expr::PropertyGet {
                        object, property, ..
                    } => (get(object), None, property.clone()),
                    Expr::IndexGet { object, index, .. } => (get(object), get(index), "[]".into()),
                    _ => (None, None, "()".into()),
                };
                (
                    *byte_offset,
                    *byte_end,
                    if perry_hir::tdz_check::is_dead_zone_op(e) {
                        "tdz-check"
                    } else {
                        "value-call"
                    },
                    key,
                    recv,
                    idx,
                    get(callee),
                )
            }
            Expr::PropertySet {
                object,
                property,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "write",
                property.clone(),
                get(object),
                None,
                None,
            ),
            Expr::PutValueSet {
                target,
                key,
                byte_offset,
                byte_end,
                ..
            } => match key.as_ref() {
                Expr::String(k) => (
                    *byte_offset,
                    *byte_end,
                    "write",
                    k.clone(),
                    get(target),
                    None,
                    None,
                ),
                _ => (
                    *byte_offset,
                    *byte_end,
                    "element-write",
                    "[]".into(),
                    get(target),
                    get(key),
                    None,
                ),
            },
            Expr::PropertyUpdate {
                object,
                property,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "update",
                property.clone(),
                get(object),
                None,
                None,
            ),
            Expr::IndexSet {
                object,
                index,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "element-write",
                "[]".into(),
                get(object),
                get(index),
                None,
            ),
            Expr::IndexUpdate {
                object,
                index,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "element-update",
                "[]".into(),
                get(object),
                get(index),
                None,
            ),
            Expr::New {
                class_name,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "new",
                class_name.clone(),
                None,
                None,
                None,
            ),
            Expr::NewDynamic {
                callee,
                byte_offset,
                byte_end,
                ..
            }
            | Expr::NewDynamicSpread {
                callee,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "new",
                "new".into(),
                None,
                None,
                get(callee),
            ),
            _ => {
                d.values.insert(e as *const Expr as usize, result);
                return;
            }
        };
        // Namespace lowering may not walk the syntactic receiver as an expression.
        let receiver = receiver.or_else(|| {
            self.read_sites
                .iter()
                .rev()
                .find(|s| s.module == fx.module && s.byte_offset == start && s.func == fx.f)
                .map(|s| s.recv)
        });
        let namespace = receiver.is_some_and(|n| d.namespace_receivers.contains(&n));
        let origin = if namespace {
            if end == 0 {
                "synthesized-namespace"
            } else {
                "namespace"
            }
        } else if start == 0 {
            // No source position: a lowering gap, not a kind of site.
            "unlocated"
        } else if end == 0 {
            "transformed"
        } else {
            "source"
        };
        d.sites.push(Site {
            module: fx.module,
            function: fx.f,
            start,
            end,
            kind,
            key,
            origin,
            receiver,
            index,
            callee,
            result,
            call: d.calls.get(&result).copied(),
            addr: e as *const Expr as usize,
        });
        d.values.insert(e as *const Expr as usize, result);
    }
}

/// The HIR sites this analysis recorded: address, module path, kind, start.
pub(crate) fn recorded(g: &Gen) -> Vec<(usize, String, &'static str, u32)> {
    g.diagnostic.as_ref().map_or_else(Vec::new, |d| {
        d.sites
            .iter()
            .map(|s| {
                (
                    s.addr,
                    g.modules[s.module as usize].0.to_owned(),
                    s.kind,
                    s.start,
                )
            })
            .collect()
    })
}
