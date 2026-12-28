//! Scope context objects for captured-and-mutated bindings.
//!
//! A binding that a closure captures and someone mutates needs shared heap
//! storage. #11179 gave each such binding its own movable GC cell. Every cell
//! was then a separate GC root in the defining frame and a separate capture
//! slot in each closure, and under RS4GC statepoints the relocation work is
//! (#live GC pointers) × (#safepoints). A webpack-style module factory keeps
//! ~300 cells live across thousands of safepoints.
//!
//! This module groups those bindings into **scope objects** (V8 `Context`,
//! SpiderMonkey environment objects): one `GC_TYPE_SCOPE` cell per activation
//! of a group, with one NaN-boxed slot per binding. The defining frame keeps
//! ONE root per group and a capturing closure keeps ONE capture slot per group.
//!
//! # Where a group lives in the HIR
//!
//! A group is a `Stmt::PreallocateBoxes` / `Stmt::PreallocateTdzBoxes`
//! statement. [`group_scope_boxes`] (run by the driver after the async and
//! generator transforms) rewrites those statements and inserts new ones, and
//! codegen allocates ONE scope object per statement for the ids in it that
//! [`ScopeMap`] accepts. Reusing the existing statement keeps every existing
//! rule about preallocated bindings (a later `Stmt::Let` stores instead of
//! allocating, TDZ seeding, re-execution per block entry) intact.
//!
//! # Grouping rule
//!
//! Two bindings share an object only when
//! 1. their homes (first declaration in pre-order) are statements of the SAME
//!    statement list, so one allocation at the earliest home runs once per
//!    activation of that list. A loop body list is activated once per
//!    iteration, so a loop-body group is fresh per iteration (per-iteration
//!    `let`/`const` semantics);
//! 2. they agree on TDZ seeding.
//!
//! Every captured binding in an activation shares that activation's lifetime.
//! This removes capture-set partitions and their separate heap allocations,
//! roots and closure slots. A surviving closure can retain sibling slots in
//! the same lexical scope; nested scopes still have separate records.
//!
//! A binding is eligible only when its home dominates every reference and
//! every other declaration of it (they all sit in the home statement itself or
//! in later siblings of it), it appears in at most one preallocation statement
//! in the module, and it is declared by a `Stmt::Let`, a preallocation or the
//! parameter list (not a catch parameter or `for` head). Anything else keeps
//! its own per-binding cell, exactly as before.
//!
//! A captured-and-mutated parameter is bound before the body's first
//! statement runs, so its home is the entry of the body list, which dominates
//! every reference. It joins the body's top-level (non-TDZ) group, whose
//! statement the pass then places first in the body ([`seed_params`] names
//! the exclusions). The parameter is not listed in that statement: codegen
//! appends it to the group and seeds its slot from the incoming argument
//! there, before any closure exists. A body without such a group keeps the
//! parameter's own cell.
//!
//! Nested scopes are not chained through parent pointers: a closure captures
//! each scope object it needs directly. That costs one capture slot per group
//! it names, and buys one dereference per access and no retention of an outer
//! scope a closure never names.

pub(crate) mod access;
mod analysis;
pub mod captures;
pub(crate) mod int_cell;
pub mod pass;

use std::collections::{HashMap, HashSet};

use perry_hir::{Expr, Module as HirModule, Param, Stmt};

pub(crate) use analysis::{collect_shallow_prealloc_ids, for_each_closure_in_stmts};
pub use pass::group_scope_boxes;

/// Upper bound on one scope object's slot count. Mirrors the runtime's
/// `SCOPE_MAX_SLOTS`; the pass splits larger groups.
pub(crate) const SCOPE_MAX_SLOTS: usize = 4096;

/// A binding's place in its scope object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopeSlot {
    /// The group's representative id: its first member. The representative's
    /// frame slot is the group's root, and closures key the group's capture
    /// slot by it.
    pub rep: u32,
    /// Slot index inside the object.
    pub index: u32,
    /// Number of slots in the object.
    pub len: u32,
    /// The group is seeded with the TDZ sentinel (`PreallocateTdzBoxes`), so
    /// a read must check for it.
    pub tdz: bool,
    /// The binding is a parameter: the statement that allocates the object
    /// seeds this slot from the parameter's incoming value.
    pub param: bool,
    /// R-INT-CELL (`int_cell`): the slot holds the binding's int32 as the
    /// I32-at-rest word, never a NaN-boxed value. Decided once per module.
    pub int32: bool,
}

/// `id` is a parameter that joins a scope group: its entry binding is a plain
/// value slot, and the group statement moves the value into the object.
pub(crate) fn is_seeded_param(scope_map: &ScopeMap, id: u32) -> bool {
    scope_map.slot(id).is_some_and(|s| s.param)
}

/// The parameters of one body that join its top-level scope group, in
/// parameter order: the captured-and-mutated ones (`module_boxed`) that no
/// preallocation statement names, except
/// - all of them when the body has an `arguments` object (a sloppy one aliases
///   the parameters; a strict one copies them at entry, before the group
///   statement runs);
/// - all of them when a parameter default contains a closure (the separate
///   parameter scope);
/// - a parameter the body declares again (`var p`).
pub(crate) fn seed_params(
    params: &[Param],
    stmts: &[Stmt],
    module_boxed: &HashSet<u32>,
    counts: &HashMap<u32, u32>,
) -> Vec<u32> {
    if stmts.is_empty() || params.iter().any(|p| p.arguments_object.is_some()) {
        return Vec::new();
    }
    let mut closure_default = false;
    for d in params.iter().filter_map(|p| p.default.as_ref()) {
        analysis::for_each_closure_in_expr(d, &mut |_, _| closure_default = true);
    }
    if closure_default {
        return Vec::new();
    }
    let mut redeclared = HashSet::new();
    crate::collectors::collect_let_ids(stmts, &mut redeclared);
    params
        .iter()
        .map(|p| p.id)
        .filter(|id| {
            module_boxed.contains(id)
                && !redeclared.contains(id)
                && counts.get(id).copied().unwrap_or(0) == 0
        })
        .collect()
}

/// Module-wide binding → scope-slot map. Local ids are module-unique, so one
/// flat map serves every function, closure and method body.
#[derive(Default, Debug)]
pub struct ScopeMap {
    slots: HashMap<u32, ScopeSlot>,
    members: HashMap<u32, Vec<u32>>,
    /// R-INT-CELL: the int cells' source names (check-mode messages).
    int_cell_names: HashMap<u32, String>,
    /// The constructor parameters that live in cells.
    boxed_constructor_params: HashSet<u32>,
}

impl ScopeMap {
    /// Does constructor parameter `id` live in a cell? Any body can inline a
    /// constructor, and a closure body's own set (`FnCtx::boxed_vars`) names
    /// only the ids its source refers to.
    pub(crate) fn is_boxed_constructor_param(&self, id: u32) -> bool {
        self.boxed_constructor_params.contains(&id)
    }

    pub fn slot(&self, id: u32) -> Option<ScopeSlot> {
        self.slots.get(&id).copied()
    }

    /// The group's members in slot order (`rep` first). Empty for an id that
    /// is not a representative.
    pub fn members(&self, rep: u32) -> &[u32] {
        self.members.get(&rep).map_or(&[], Vec::as_slice)
    }

    /// The id a closure's capture layout uses for `id`: its group's
    /// representative, or `id` itself.
    pub fn capture_key(&self, id: u32) -> u32 {
        self.slots.get(&id).map_or(id, |slot| slot.rep)
    }

    /// `id` and the key of its group: what a set of cell bindings must hold
    /// for a body that names `id`, since a nested closure captures the key.
    pub(crate) fn with_capture_key(&self, id: u32) -> [u32; 2] {
        [id, self.capture_key(id)]
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// R-INT-CELL: mark the module's int cells (`int_cell::admit`), once,
    /// before any body is lowered, so every body sees the same set.
    pub(crate) fn admit_int_cells(&mut self, cells: HashMap<u32, String>) {
        for id in cells.keys() {
            if let Some(slot) = self.slots.get_mut(id) {
                slot.int32 = true;
            }
        }
        self.int_cell_names = cells;
    }

    /// The source name of int cell `id`.
    pub(crate) fn int_cell_name(&self, id: u32) -> Option<&str> {
        self.int_cell_names.get(&id).map(String::as_str)
    }

    pub fn binding_count(&self) -> usize {
        self.slots.len()
    }

    /// Collapse a closure's capture id list onto its layout: every grouped id
    /// is replaced by its group's representative at the position of the
    /// group's first occurrence. Creation site and body both call this on the
    /// same list, so they agree on every index.
    pub fn collapse_captures(&self, ids: Vec<u32>) -> Vec<u32> {
        if self.slots.is_empty() {
            return ids;
        }
        let mut seen = HashSet::with_capacity(ids.len());
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let key = self.capture_key(id);
            if seen.insert(key) {
                out.push(key);
            }
        }
        out
    }

    /// Build the map from the module's preallocation statements. The
    /// statement is the group; its members are the ids codegen can prove
    /// dominated (see the module docs). Called after `module_globals` is known:
    /// a globalized binding already has shared storage and never joins.
    pub fn build(
        hir: &HirModule,
        module_boxed_vars: &HashSet<u32>,
        module_globals: &HashMap<u32, String>,
    ) -> Self {
        let mut map = ScopeMap::default();
        if module_boxed_vars.is_empty() {
            return map;
        }
        map.boxed_constructor_params = hir
            .classes
            .iter()
            .filter_map(|class| class.constructor.as_ref())
            .flat_map(|ctor| ctor.params.iter().map(|p| p.id))
            .filter(|id| module_boxed_vars.contains(id))
            .collect();
        let counts = analysis::prealloc_counts(hir);
        for_each_body(hir, &mut |params: &[Param], stmts: &[Stmt]| {
            let mut interest = HashSet::new();
            analysis::collect_shallow_prealloc_ids(stmts, &mut interest);
            interest.retain(|id| {
                counts.get(id) == Some(&1)
                    && module_boxed_vars.contains(id)
                    && !module_globals.contains_key(id)
                    && !params.iter().any(|p| p.id == *id)
            });
            if interest.is_empty() {
                return;
            }
            let facts = analysis::analyze_body(stmts, &interest);
            for prealloc in &facts.preallocs {
                let mut members: Vec<u32> = prealloc
                    .ids
                    .iter()
                    .copied()
                    .filter(|id| {
                        interest.contains(id)
                            && facts
                                .dominating_home(*id)
                                .is_some_and(|h| h.num == prealloc.num)
                    })
                    .take(SCOPE_MAX_SLOTS)
                    .collect();
                let Some(&rep) = members.first() else {
                    continue;
                };
                // The body's first statement is its top-level group: the
                // parameters join it after the declared members.
                let first_params = members.len();
                if prealloc.num == 0 && !prealloc.tdz {
                    let room = SCOPE_MAX_SLOTS - members.len();
                    members.extend(
                        seed_params(params, stmts, module_boxed_vars, &counts)
                            .into_iter()
                            .filter(|id| !module_globals.contains_key(id))
                            .take(room),
                    );
                }
                let len = members.len() as u32;
                for (index, id) in members.iter().enumerate() {
                    map.slots.insert(
                        *id,
                        ScopeSlot {
                            rep,
                            index: index as u32,
                            len,
                            tdz: prealloc.tdz,
                            param: index >= first_params,
                            int32: false,
                        },
                    );
                }
                map.members.insert(rep, members);
            }
        });
        map
    }
}

/// Drop the frame-root slots of non-representative group members (the group
/// root is the representative's slot) and renumber densely in slot order. A
/// parameter member keeps its slot: it roots the incoming value until the
/// group statement copies it into the object.
pub(crate) fn compact_root_slots(
    map: HashMap<u32, u32>,
    scope_map: &ScopeMap,
) -> HashMap<u32, u32> {
    if scope_map.is_empty() {
        return map;
    }
    let mut entries: Vec<(u32, u32)> = map
        .into_iter()
        .filter(|(id, _)| scope_map.slot(*id).is_none_or(|s| s.rep == *id || s.param))
        .collect();
    entries.sort_unstable_by_key(|(_, slot)| *slot);
    entries
        .into_iter()
        .enumerate()
        .map(|(i, (id, _))| (id, i as u32))
        .collect()
}

/// Visit every function-like body in the module: top-level functions, class
/// members, the module init, and every closure body nested anywhere in them.
pub(crate) fn for_each_body(hir: &HirModule, f: &mut dyn FnMut(&[Param], &[Stmt])) {
    let mut roots: Vec<(&[Param], &[Stmt])> = vec![(&[], &hir.init)];
    let mut root_exprs: Vec<&Expr> = Vec::new();
    for func in &hir.functions {
        roots.push((&func.params, &func.body));
        push_param_defaults(&func.params, &mut root_exprs);
    }
    for c in &hir.classes {
        for m in c
            .methods
            .iter()
            .chain(c.static_methods.iter())
            .chain(c.getters.iter().map(|(_, g)| g))
            .chain(c.setters.iter().map(|(_, s)| s))
            .chain(c.computed_members.iter().map(|m| &m.function))
            .chain(c.constructor.iter())
        {
            roots.push((&m.params, &m.body));
            push_param_defaults(&m.params, &mut root_exprs);
        }
        for field in c.fields.iter().chain(c.static_fields.iter()) {
            root_exprs.extend(field.init.iter());
            root_exprs.extend(field.key_expr.iter());
        }
        if let Some(e) = &c.extends_expr {
            root_exprs.push(e);
        }
    }
    for g in &hir.globals {
        root_exprs.extend(g.init.iter());
    }
    for (params, stmts) in roots {
        f(params, stmts);
        analysis::for_each_closure_in_stmts(stmts, &mut |params, body| {
            for_each_body_in_closure(params, body, f)
        });
    }
    for e in root_exprs {
        analysis::for_each_closure_in_expr(e, &mut |params, body| {
            for_each_body_in_closure(params, body, f)
        });
    }
}

/// The parameters of `hir` with a default. The facts of one describe its value
/// after the default (wpfacts `default_args`), not the argument that the
/// default's own `p === undefined` test reads.
pub(crate) fn defaulted_params(hir: &HirModule) -> HashSet<u32> {
    let mut out = HashSet::new();
    for_each_body(hir, &mut |params, _| {
        out.extend(params.iter().filter(|p| p.default.is_some()).map(|p| p.id));
    });
    out
}

fn for_each_body_in_closure(params: &[Param], body: &[Stmt], f: &mut dyn FnMut(&[Param], &[Stmt])) {
    f(params, body);
    analysis::for_each_closure_in_stmts(body, &mut |params, inner| {
        for_each_body_in_closure(params, inner, f)
    });
}

fn push_param_defaults<'a>(params: &'a [perry_hir::Param], out: &mut Vec<&'a Expr>) {
    out.extend(params.iter().filter_map(|p| p.default.as_ref()));
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) fn pointer_scope_store_ir() -> String {
    tests::pointer_scope_store_ir()
}
