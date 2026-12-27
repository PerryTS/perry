//! A numeric indexed-operation region. The whole-program facts select element
//! widths (R-TA-KIND: a proven `indexed_owner` binding), else declarations;
//! live owner headers, scalar guards and interval guards prove semantics.
//! The fast region has only numeric operations/intrinsics, no user calls or
//! allocations/polls, hence cannot detach,
//! resize, rebind or relocate its storage. No validity state survives it.
//! Misses enter the original loop before any body effect. Aliases are allowed:
//! operations retain source order. Distinct receivers must have disjoint live
//! byte spans before the region may attach its own isolated alias scopes.
use crate::expr::FnCtx;
use crate::expr::byte_cell::{LaneMem, Owners, lane_align, shared_views};
use crate::expr::tdz_module_check::{declared_is_testable, emit_is_declared, read_can_throw};
use crate::types::{DOUBLE, F32, I1, I8, I16, I32, I64};
use anyhow::Result;
use perry_hir::{BinaryOp, CompareOp, Expr, Stmt, UnaryOp, UpdateOp};
use std::collections::{BTreeMap, BTreeSet};

#[path = "indexed_owner_binding.rs"]
mod binding;
pub(super) use binding::is_var_head;
use binding::*;
#[path = "indexed_owner_string.rs"]
mod string;
const STRING_KIND: u8 = 12;
#[path = "indexed_owner_sarray.rs"]
mod sarray;
const SARRAY_KIND: u8 = 13;
#[path = "indexed_owner_data_view.rs"]
mod data_view;
const DATA_VIEW_KIND: u8 = 14;
#[path = "indexed_owner_lane.rs"]
mod lane;
use lane::Lane;
#[path = "indexed_owner_number.rs"]
mod number;
use number::Number;
#[path = "indexed_owner_window.rs"]
mod window;
use window::{Windows, exact_i32, scaled, static_window};
#[path = "indexed_owner_bisect.rs"]
mod bisect;
#[path = "indexed_owner_storage.rs"]
mod storage;
#[path = "indexed_owner_sum.rs"]
mod sum;
pub(super) use bisect::lower as lower_bisection;
use storage::*;

/// Whether the off switch `name` leaves its rule on (`0`, `off`, `false`
/// turn it off).
fn switch_on(name: &str) -> bool {
    !matches!(
        std::env::var(name).as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

#[derive(Default)]
struct Plan {
    counter: u32,
    arrays: BTreeMap<u32, u8>,
    strings: BTreeSet<u32>,
    sarrays: BTreeSet<u32>,
    data_views: BTreeSet<u32>,
    aliases: BTreeMap<u32, u32>,
    defs: BTreeMap<u32, Expr>,
    inputs: BTreeSet<u32>,
    writes: BTreeSet<u32>,
    stores: BTreeSet<u32>,
    /// Receivers with an element access that is not `Atomics.load`.
    plain_lanes: BTreeSet<u32>,
    int_writes: BTreeMap<u32, Lane>,
    nested: BTreeMap<u32, i64>,
    carried: BTreeSet<u32>,
    /// The initializers of the locals the body declares.
    inits: BTreeMap<u32, Expr>,
    depth: u32,
    /// Receiver, index, and the bytes or elements the access reaches past it.
    indices: Vec<(u32, Expr, u32)>,
    locals: BTreeSet<u32>,
    body_bindings: BTreeSet<u32>,
    /// `var` bindings the body declares: the loop leaves their last value
    /// ([`Plan::body`]).
    vars: BTreeSet<u32>,
    /// R-REGION-VAR: nested `var` counters the function already declared,
    /// with the bound they hold once the region exits.
    var_counters: BTreeMap<u32, i64>,
    /// R-REGION-VAR: the body's `let` and `var` bindings that one declaration
    /// writes and nothing else: constants of an iteration.
    fixed: BTreeSet<u32>,
    /// The statement being admitted sits in a nested loop that never runs.
    unreached: bool,
    /// R-REGION-SUM: scalars held as exact i64 sums, with their interval.
    sums: BTreeMap<u32, (f64, f64)>,
    /// R-REGION-BISECT: the body has one step, so no two accesses of an
    /// iteration share their varying terms ([`window::linear_address`]).
    single_step: bool,
}

fn plain_binding(ctx: &FnCtx<'_>, id: u32) -> bool {
    !ctx.boxed_vars.contains(&id)
        && !ctx.closure_captures.contains_key(&id)
        && !ctx.scalar_replaced.contains_key(&id)
        && !ctx.pod_records.contains_key(&id)
        && (ctx.locals.contains_key(&id)
            || ctx.module_globals.contains_key(&id)
            || ctx.local_slot_reps.contains_key(&id))
}

impl Plan {
    /// `site`: the element offset of the access (0: none). R-TA-SITE: the
    /// kind the facts prove at the site selects the width where the binding
    /// has neither a binding fact nor a declaration (a `K | null` binding);
    /// the preheader still proves the live owner, as for a declaration.
    fn receiver(&mut self, ctx: &FnCtx<'_>, e: &Expr, site: u32) -> Option<u32> {
        let Expr::LocalGet(id) = e else { return None };
        let root = *self.aliases.get(id).unwrap_or(id);
        if self.body_bindings.contains(&root) || !plain_binding(ctx, root) {
            return None;
        }
        // R-TA-KIND: the kind the facts prove selects the width, and the
        // preheader needs no owner test for it (`admit_owner`). Without a
        // fact, a declaration or descriptor selects a width only: the
        // preheader still proves the live owner; tracked views/arenas miss it.
        let kind = proven_kind(ctx, root)
            .or_else(|| {
                ctx.local_type_hint(&root)
                    .and_then(crate::expr::typed_element::type_kind)
            })
            .or_else(|| {
                ctx.module_global_proven_types
                    .get(&root)
                    .and_then(crate::expr::typed_element::type_kind)
            })
            .or_else(|| crate::expr::ta_element_read::receiver_kind(ctx, &Expr::LocalGet(root)))
            .or_else(|| self.arrays.get(&root).copied())
            .or_else(|| crate::expr::typed_element::site_kind(ctx, site))?;
        if self.arrays.get(&root).is_some_and(|k| *k != kind) {
            return None;
        }
        if matches!(kind, 9 | 10)
            || self.strings.contains(&root)
            || self.sarrays.contains(&root)
            || self.data_views.contains(&root)
        {
            return None;
        }
        self.arrays.insert(root, kind);
        Some(root)
    }

    fn read<'a>(&mut self, ctx: &FnCtx<'_>, e: &'a Expr) -> Option<(u32, &'a Expr)> {
        let (object, index, site) = match e {
            Expr::IndexGet {
                object,
                index,
                element_offset,
                ..
            } => (object.as_ref(), index.as_ref(), *element_offset),
            Expr::RegionOut { object, index, .. } => (object.as_ref(), index.as_ref(), 0),
            Expr::Uint8ArrayGet { array, index, .. } => (array.as_ref(), index.as_ref(), 0),
            Expr::BufferIndexGet { buffer, index, .. } => (buffer.as_ref(), index.as_ref(), 0),
            _ => {
                // R-ATOMICS-REGION: the element read as a `seq_cst` load,
                // over the integer kinds `Atomics` admits.
                let (object, index) = crate::lower_call::atomics_inline::region_load(ctx, e)?;
                let root = self.receiver(ctx, object, 0)?;
                return crate::lower_call::atomics_inline::atomic_kind(self.arrays[&root])
                    .then_some((root, index));
            }
        };
        let root = self.receiver(ctx, object, site)?;
        self.plain_lanes.insert(root);
        Some((root, index))
    }

    fn string_read<'a>(&mut self, ctx: &FnCtx<'_>, e: &'a Expr) -> Option<(u32, &'a Expr)> {
        let (id, index) = string::read(e)?;
        if self.body_bindings.contains(&id)
            || !plain_binding(ctx, id)
            || self.arrays.contains_key(&id)
            || self.sarrays.contains(&id)
        {
            return None;
        }
        self.strings.insert(id);
        Some((id, index))
    }

    /// `array[i].length` of a declared `string[]` binding.
    fn sarray_read<'a>(&mut self, ctx: &FnCtx<'_>, e: &'a Expr) -> Option<(u32, &'a Expr)> {
        let (id, index) = sarray::read(e)?;
        if !self.sarray_binding(ctx, id) {
            return None;
        }
        self.sarrays.insert(id);
        Some((id, index))
    }

    fn sarray_binding(&self, ctx: &FnCtx<'_>, id: u32) -> bool {
        !self.body_bindings.contains(&id)
            && !self.aliases.contains_key(&id)
            && plain_binding(ctx, id)
            && !self.arrays.contains_key(&id)
            && !self.strings.contains(&id)
            && sarray::declared(ctx, id)
    }

    /// R-REGION-SHAPE: `c ? a : b` is a select of two numeric arms. Both
    /// arms are effect-free numeric expressions whose reads are bounds-guarded
    /// at entry, so evaluating the untaken arm observes nothing.
    fn condition(&mut self, ctx: &FnCtx<'_>, e: &Expr) -> bool {
        match e {
            Expr::Bool(_) => true,
            Expr::Compare { left, right, .. } => {
                self.numeric(ctx, left) && self.numeric(ctx, right)
            }
            _ => false,
        }
    }

    fn numeric(&mut self, ctx: &FnCtx<'_>, e: &Expr) -> bool {
        if let Some((root, index)) = self.string_read(ctx, e) {
            if !self.numeric(ctx, index) {
                return false;
            }
            self.indices.push((root, index.clone(), 0));
            return true;
        }
        if let Some((root, index)) = self.sarray_read(ctx, e) {
            if !self.numeric(ctx, index) {
                return false;
            }
            self.indices.push((root, index.clone(), 0));
            return true;
        }
        if let Some((root, index)) = self.read(ctx, e) {
            if !self.numeric(ctx, index) {
                return false;
            }
            self.indices.push((root, index.clone(), 0));
            return true;
        }
        if let Some(a) = self.view_access(ctx, e, false) {
            if !self.numeric(ctx, a.offset) {
                return false;
            }
            self.indices
                .push((a.receiver, a.offset.clone(), a.width - 1));
            return true;
        }
        match e {
            Expr::MathSqrt(v) => self.numeric(ctx, v),
            Expr::MathImul(l, r) if imul_enabled() => self.numeric(ctx, l) && self.numeric(ctx, r),
            // R-REGION-SHAPE: the intrinsic arm only. A namespace pair the
            // facts did not resolve (`NamespacePatched(..) ? call : MathMin`)
            // is a Conditional whose condition is not numeric: rejected.
            Expr::MathMin(args) | Expr::MathMax(args) => {
                !args.is_empty() && args.iter().all(|a| self.numeric(ctx, a))
            }
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                matches!(condition.as_ref(), Expr::Compare { .. })
                    && self.condition(ctx, condition)
                    && self.numeric(ctx, then_expr)
                    && self.numeric(ctx, else_expr)
            }
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
                numeric_function(ctx, callee).is_some_and(|f| args.len() == f.params.len())
                    && args.iter().all(|a| self.numeric(ctx, a))
            }
            Expr::Integer(_) | Expr::Number(_) => true,
            Expr::LocalGet(id) if *id == self.counter || self.locals.contains(id) => {
                !self.aliases.contains_key(id)
            }
            Expr::LocalGet(id) if !self.body_bindings.contains(id) && plain_binding(ctx, *id) => {
                self.inputs.insert(*id);
                true
            }
            Expr::Binary {
                op, left, right, ..
            } if !matches!(op, BinaryOp::Pow) => {
                self.numeric(ctx, left) && self.numeric(ctx, right)
            }
            Expr::Unary {
                op: UnaryOp::Neg | UnaryOp::Pos | UnaryOp::BitNot,
                operand,
            } => self.numeric(ctx, operand),
            _ => false,
        }
    }

    fn expression(&mut self, ctx: &FnCtx<'_>, e: &Expr) -> bool {
        match e {
            Expr::Update { id, op, .. } => self.expression(
                ctx,
                &Expr::LocalSet(
                    *id,
                    Box::new(Expr::Binary {
                        byte_offset: 0, /*HPOS*/
                        op: if matches!(op, UpdateOp::Increment) {
                            BinaryOp::Add
                        } else {
                            BinaryOp::Sub
                        },
                        left: Box::new(Expr::LocalGet(*id)),
                        right: Box::new(Expr::Integer(1)),
                    }),
                ),
            ),
            Expr::LocalSet(id, value)
                if *id != self.counter
                    && !self.aliases.contains_key(id)
                    && !self.strings.contains(id)
                    && (self.locals.contains(id) || !self.body_bindings.contains(id))
                    && !self.defs.contains_key(id)
                    && (self.locals.contains(id)
                        || (plain_binding(ctx, *id)
                            && (ctx.locals.contains_key(id)
                                || ctx.local_slot_reps.contains_key(id)))) =>
            {
                if self.nested.contains_key(id) || !self.numeric(ctx, value) {
                    return false;
                }
                let lane = Lane::of_write(value);
                self.int_writes
                    .entry(*id)
                    .and_modify(|v| {
                        if *v != lane {
                            *v = Lane::F64;
                        }
                    })
                    .or_insert(lane);
                if self.depth != 0 {
                    self.carried.insert(*id);
                }
                if !self.locals.contains(id) {
                    self.inputs.insert(*id);
                    self.writes.insert(*id);
                }
                true
            }
            Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                element_offset,
                ..
            } => {
                if !matches!((target.as_ref(), receiver.as_ref()),
                    (Expr::LocalGet(a), Expr::LocalGet(b)) if a == b)
                {
                    return false;
                }
                self.expression(
                    ctx,
                    &Expr::IndexSet {
                        object: target.clone(),
                        index: key.clone(),
                        value: value.clone(),
                        element_offset: *element_offset,
                        byte_offset: 0,
                        byte_end: 0,
                    },
                )
            }
            Expr::Uint8ArraySet {
                array,
                index,
                value,
                ..
            } => self.expression(
                ctx,
                &Expr::IndexSet {
                    object: array.clone(),
                    index: index.clone(),
                    value: value.clone(),
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                },
            ),
            Expr::IndexSet {
                object,
                index,
                value,
                element_offset,
                ..
            } => {
                let Some(root) = self.receiver(ctx, object, *element_offset) else {
                    return false;
                };
                // Clamping and half stores keep their existing semantic path.
                if matches!(self.arrays[&root], 8 | 11) {
                    return false;
                }
                if !self.numeric(ctx, index) || !self.numeric(ctx, value) {
                    return false;
                }
                self.stores.insert(root);
                self.plain_lanes.insert(root);
                self.indices.push((root, *index.clone(), 0));
                true
            }
            Expr::Sequence(_) => false,
            _ => {
                let Some(a) = self.view_access(ctx, e, true) else {
                    return self.numeric(ctx, e);
                };
                if !self.numeric(ctx, a.offset) || !a.value.is_some_and(|v| self.numeric(ctx, v)) {
                    return false;
                }
                self.stores.insert(a.receiver);
                self.indices
                    .push((a.receiver, a.offset.clone(), a.width - 1));
                true
            }
        }
    }

    fn body(&mut self, ctx: &FnCtx<'_>, body: &[Stmt]) -> bool {
        for stmt in body {
            match stmt {
                Stmt::Let {
                    id,
                    init: Some(init),
                    mutable,
                    lexical,
                    ..
                } => {
                    // A `var` the function already declared outlives the loop.
                    // Its last value is stored at the region's exit, which
                    // needs every iteration to write it before anything reads
                    // it (`vars`, from `per_iteration_bindings`).
                    if !*lexical && already_bound(ctx, *id) {
                        // In a nested loop, the last iteration's last step
                        // writes it.
                        let nested = self.depth > 0 && nested_vars() && !self.unreached;
                        if !(self.vars.contains(id) || nested)
                            || *id == self.counter
                            || self.nested.contains_key(id)
                            || !plain_binding(ctx, *id)
                            || ctx.module_globals.contains_key(id)
                            || !self.numeric(ctx, init)
                        {
                            return false;
                        }
                        self.vars.insert(*id);
                        if self.fixed.contains(id) {
                            self.defs.insert(*id, init.clone());
                        }
                        self.int_writes.insert(*id, Lane::F64);
                        self.writes.insert(*id);
                        self.locals.insert(*id);
                        continue;
                    }
                    if self.locals.contains(id)
                        || *id == self.counter
                        || ctx.boxed_vars.contains(id)
                        || ctx.closure_captures.contains_key(id)
                    {
                        return false;
                    }
                    if let Some(root) = self.receiver(ctx, init, 0) {
                        if *mutable {
                            return false;
                        }
                        self.aliases.insert(*id, root);
                    } else {
                        if !self.numeric(ctx, init) {
                            return false;
                        }
                        if !*mutable || self.fixed.contains(id) {
                            self.defs.insert(*id, init.clone());
                        }
                        self.inits.insert(*id, init.clone());
                    }
                    self.locals.insert(*id);
                }
                Stmt::If {
                    condition: Expr::Bool(true),
                    then_branch,
                    else_branch: None,
                } => {
                    if !self.body(ctx, then_branch) {
                        return false;
                    }
                }
                Stmt::If {
                    condition,
                    then_branch,
                    else_branch,
                } => {
                    let has_bindings = |branch: &[Stmt]| {
                        let mut found = false;
                        perry_hir::tdz_check::for_each_stmt_deep(branch, &mut |s| {
                            found |= matches!(s, Stmt::Let { .. });
                        });
                        found
                    };
                    if has_bindings(then_branch)
                        || else_branch.as_ref().is_some_and(|b| has_bindings(b))
                        || !self.condition(ctx, condition)
                    {
                        return false;
                    }
                    self.depth += 1;
                    let accepted = self.body(ctx, then_branch)
                        && else_branch.as_ref().is_none_or(|b| self.body(ctx, b));
                    self.depth -= 1;
                    if !accepted {
                        return false;
                    }
                }
                Stmt::For {
                    init: Some(init),
                    condition:
                        Some(Expr::Compare {
                            op: CompareOp::Lt,
                            left,
                            right,
                            ..
                        }),
                    update:
                        Some(Expr::Update {
                            id: updated,
                            op: UpdateOp::Increment,
                            ..
                        }),
                    body,
                } => {
                    let Stmt::Let {
                        id,
                        init: Some(Expr::Integer(0)),
                        lexical,
                        ..
                    } = init.as_ref()
                    else {
                        return false;
                    };
                    // R-REGION-VAR: a nested `var` counter outlives its loop.
                    // Every iteration of the region runs the loop to its end,
                    // so the region leaves the counter at the bound.
                    let outlives = !*lexical && already_bound(ctx, *id);
                    if (outlives
                        && (!nested_vars()
                            || self.unreached
                            || !plain_binding(ctx, *id)
                            || ctx.module_globals.contains_key(id)))
                        || *id == self.counter
                        || self.writes.contains(id)
                        || id != updated
                        || !matches!(left.as_ref(), Expr::LocalGet(i) if i == id)
                        || self.locals.contains(id)
                        || ctx.boxed_vars.contains(id)
                        || ctx.closure_captures.contains_key(id)
                    {
                        return false;
                    }
                    let Some((lo, hi)) = static_interval(ctx, self, right, 0) else {
                        return false;
                    };
                    if lo != hi || lo < 0 || hi > i32::MAX as i64 {
                        return false;
                    }
                    // Two loops may share a `var` counter, not two bounds.
                    if self.nested.insert(*id, hi).is_some_and(|n| n != hi) {
                        return false;
                    }
                    if outlives {
                        self.var_counters.insert(*id, hi);
                    }
                    let outside = self.locals.clone();
                    self.locals.insert(*id);
                    self.depth += 1;
                    let unreached = self.unreached;
                    self.unreached |= hi == 0;
                    let accepted = self.body(ctx, body);
                    self.unreached = unreached;
                    self.depth -= 1;
                    // What the loop declares has no value in the region after
                    // it: a `var` read there runs the original loop.
                    self.locals = outside;
                    if !accepted {
                        return false;
                    }
                }
                Stmt::Expr(e) if self.expression(ctx, e) => {}
                _ => return false,
            }
        }
        true
    }

    fn expand(&self, e: &Expr) -> Expr {
        match e {
            Expr::LocalGet(id) if self.defs.contains_key(id) => self.expand(&self.defs[id]),
            Expr::Binary {
                op,
                left,
                right,
                byte_offset,
            } => Expr::Binary {
                byte_offset: *byte_offset,
                op: *op,
                left: Box::new(self.expand(left)),
                right: Box::new(self.expand(right)),
            },
            _ => e.clone(),
        }
    }

    fn invariant(&self, e: &Expr) -> bool {
        match e {
            Expr::Integer(_) | Expr::Number(_) => true,
            Expr::LocalGet(id) => {
                *id != self.counter
                    && !self.writes.contains(id)
                    && !self.locals.contains(id)
                    && self.inputs.contains(id)
            }
            Expr::Binary {
                op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul,
                left,
                right,
                ..
            } => self.invariant(left) && self.invariant(right),
            Expr::MathMin(args) | Expr::MathMax(args) => {
                !args.is_empty() && args.iter().all(|a| self.invariant(a))
            }
            _ => false,
        }
    }
}

/// R-TA-KIND: the element kind the whole-program facts prove for binding
/// `id`: every value it can hold is an intrinsic `new TA(n)` owner of this kind
/// that never escapes and whose buffer is never exposed (no detach, never
/// resizable, never a view or subclass instance). A declaration selects only
/// where no such fact exists.
fn proven_kind(ctx: &FnCtx<'_>, id: u32) -> Option<u8> {
    if ctx.wpfacts_off || ctx.disable_buffer_fast_path {
        return None;
    }
    ctx.wpfacts.indexed_owners.get(&id).map(|p| p.kind)
}

/// R-TA-KIND: does the loop body index a binding the facts prove a
/// typed-array owner? Such a receiver is never an Array, so the packed-Array
/// tiers before this region would version on a receiver guard that always
/// misses (`stmt/loops/for_loop/tiers.rs`).
pub(super) fn indexes_proven_owner(ctx: &FnCtx<'_>, body: &[Stmt]) -> bool {
    let mut found = false;
    perry_hir::tdz_check::for_each_stmts_expr(body, &mut |e| {
        if let Expr::IndexGet {
            object,
            element_offset,
            ..
        }
        | Expr::IndexSet {
            object,
            element_offset,
            ..
        }
        | Expr::PutValueSet {
            target: object,
            element_offset,
            ..
        } = e
        {
            if let Expr::LocalGet(id) = object.as_ref() {
                found |= proven_kind(ctx, *id).is_some()
                    || crate::expr::typed_element::site_kind(ctx, *element_offset).is_some();
            }
        }
    });
    found
}

/// Does the loop body index a binding whose declaration names a numeric
/// typed array (no facts)? Such a receiver may be a view, which the
/// packed-Array tiers send to their per-access copy, so the region is tried
/// before them (`stmt/loops/for_loop/tiers.rs`); its header guards decide.
pub(super) fn indexes_declared_typed(ctx: &FnCtx<'_>, body: &[Stmt]) -> bool {
    if ctx.disable_buffer_fast_path || !admit_views() {
        return false;
    }
    let mut found = false;
    perry_hir::tdz_check::for_each_stmts_expr(body, &mut |e| {
        let atomic = crate::lower_call::atomics_inline::region_load(ctx, e).map(|(r, _)| r);
        if let Some(object) = atomic {
            if let Expr::LocalGet(id) = object {
                found |= ctx
                    .local_type_hint(id)
                    .and_then(crate::expr::typed_element::type_kind)
                    .is_some_and(crate::lower_call::atomics_inline::atomic_kind);
            }
        }
        if let Expr::IndexGet { object, .. }
        | Expr::IndexSet { object, .. }
        | Expr::PutValueSet { target: object, .. } = e
        {
            if let Expr::LocalGet(id) = object.as_ref() {
                found |= ctx
                    .local_type_hint(id)
                    .and_then(crate::expr::typed_element::type_kind)
                    .is_some_and(|k| !matches!(k, 9 | 10));
            }
        }
    });
    found
}

/// The region uses the known value of `id` without a read of it. A read that
/// can throw needs the entry test of [`undeclared_reads`].
fn admits_unread(ctx: &FnCtx<'_>, id: u32) -> bool {
    !read_can_throw(ctx, id) || declared_is_testable(ctx, id)
}

/// The bindings the loop names whose read can throw. The region runs only
/// where the declaration of each has run; the original loop reads them.
fn undeclared_reads(ctx: &FnCtx<'_>, body: &[Stmt], head: [&Expr; 2]) -> BTreeSet<u32> {
    let (mut refs, mut visited) = (Vec::new(), std::collections::HashSet::new());
    for stmt in body {
        perry_hir::analysis::collect_local_refs_stmt(stmt, &mut refs, &mut visited);
    }
    for e in head {
        perry_hir::analysis::collect_local_refs_expr(e, &mut refs, &mut visited);
    }
    refs.retain(|id| read_can_throw(ctx, *id));
    refs.into_iter().collect()
}

fn numeric_function<'a>(
    ctx: &'a FnCtx<'_>,
    callee: &Expr,
) -> Option<&'a crate::codegen::FactsNumericFunction> {
    if ctx.wpfacts_off {
        return None;
    }
    let id = match callee {
        Expr::FuncRef(id) => *id,
        Expr::LocalGet(id) if admits_unread(ctx, *id) => {
            let bodies = ctx.wpfacts.local_bodies.get(id)?;
            if bodies.len() != 1 || bodies[0].closure {
                return None;
            }
            bodies[0].func_id
        }
        _ => return None,
    };
    let f = ctx.wpfacts.numeric_functions.get(&id);
    if f.is_some() {
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::NumericBody,
            || serde_json::json!({"body":id}),
        );
        crate::facts_consumed::used();
    }
    f
}

/// The owner fact for `id` at `kind`, read without recording a consumption.
fn owner_fact<'a>(
    ctx: &'a FnCtx<'_>,
    id: u32,
    kind: u8,
) -> Option<&'a crate::codegen::FactsIndexedOwner> {
    if ctx.wpfacts_off {
        return None;
    }
    ctx.wpfacts
        .indexed_owners
        .get(&id)
        .filter(|p| p.kind == kind)
}

fn owner_proof<'a>(
    ctx: &'a FnCtx<'_>,
    id: u32,
    kind: u8,
) -> Option<&'a crate::codegen::FactsIndexedOwner> {
    let p = owner_fact(ctx, id, kind);
    if let Some(p) = p {
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::OwnerBrand,
            || serde_json::json!({"local":id,"kind":p.kind}),
        );
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::MinimumExtent,
            || serde_json::json!({"local":id,"length":p.min_len}),
        );
        if let Some(n) = p.exact_len {
            crate::verify_facts::consumed(
                crate::verify_facts::Fact::ExactExtent,
                || serde_json::json!({"local":id,"length":n}),
            );
        }
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::Separation,
            || serde_json::json!({"local":id,"allocations":p.allocations}),
        );
        crate::facts_consumed::used();
    }
    p
}

fn static_interval(ctx: &FnCtx<'_>, p: &Plan, e: &Expr, bound: i64) -> Option<(i64, i64)> {
    if let Some(w) = static_window(e) {
        return Some(w);
    }
    if let Expr::LocalGet(id) = e {
        if !admits_unread(ctx, *id) {
            return None;
        }
        if *id == p.counter {
            return Some((0, bound.saturating_sub(1)));
        }
        if let Some(n) = p.nested.get(id) {
            return Some((0, n.saturating_sub(1)));
        }
        if let Some(n) = ctx
            .compile_time_constants
            .get(id)
            .or_else(|| ctx.const_number_locals.get(id))
        {
            if *n >= 0.0 && *n <= i32::MAX as f64 && n.fract() == 0.0 {
                return Some((*n as i64, *n as i64));
            }
        }
    }
    if let Expr::Binary {
        op, left, right, ..
    } = e
    {
        let (a, b) = static_interval(ctx, p, left, bound)?;
        let (c, d) = static_interval(ctx, p, right, bound)?;
        let r = match op {
            BinaryOp::Add => (a.checked_add(c)?, b.checked_add(d)?),
            BinaryOp::Sub => (a.checked_sub(d)?, b.checked_sub(c)?),
            BinaryOp::Mul if a >= 0 && c >= 0 => (a.checked_mul(c)?, b.checked_mul(d)?),
            _ => return None,
        };
        return (r.0 >= 0 && r.1 <= i32::MAX as i64).then_some(r);
    }
    let r = crate::expr::int_range_expr(ctx, e)?;
    Some((r.min, r.max))
}

/// The loop's start as a compile-time integer in 0..=INT32_MAX. A `-0` has
/// none: the region counts in integers, which have no -0.
fn static_start(ctx: &FnCtx<'_>, p: &Plan, e: &Expr) -> Option<i64> {
    let literal = match e {
        Expr::Number(n) => Some(n),
        Expr::LocalGet(id) => ctx
            .compile_time_constants
            .get(id)
            .or_else(|| ctx.const_number_locals.get(id)),
        _ => None,
    };
    if literal.is_some_and(|n| *n == 0.0 && n.is_sign_negative()) {
        return None;
    }
    static_interval(ctx, p, e, 0)
        .filter(|(a, b)| a == b && *a >= 0 && *b <= i32::MAX as i64)
        .map(|(n, _)| n)
}

/// A facts-verification build (`verify_facts`): the input the facts prove a
/// Number is one, or the witness reports the site.
pub(crate) fn verify_number_input(ctx: &mut FnCtx<'_>, number: &str, value: &str, id: u32) {
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("indexed.owner.verify_miss");
    let miss_l = ctx.block_label(miss);
    branch_guard(ctx, number, &miss_l);
    let ok = ctx.current_block;
    ctx.current_block = miss;
    crate::verify_facts::number_checked(id);
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!("number input local {id}"),
        crate::verify_facts::Fact::NumberInput,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        crate::types::I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, value)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = ok;
}

/// A facts-verification build: a claim of the facts that the region relies
/// on without a test of its own holds (`ok`), or the witness reports the
/// site. The region keeps its code; the miss never enters the original loop.
fn verify_claim(
    ctx: &mut FnCtx<'_>,
    ok: &str,
    fact: crate::verify_facts::Fact,
    what: &str,
    value: &str,
    operands: serde_json::Value,
) {
    crate::verify_facts::covered(fact, || operands);
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("indexed.owner.verify_miss");
    let miss_l = ctx.block_label(miss);
    let next = ctx.new_block("indexed.owner.verified");
    let next_l = ctx.block_label(next);
    ctx.block().cond_br(ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(ctx, what, fact, &[]);
    let _ = crate::verify_facts::check(
        ctx,
        crate::types::I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, value)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

fn branch_guard(ctx: &mut FnCtx<'_>, pass: &str, slow: &str) {
    let next = ctx.new_block("indexed.owner.admitted");
    let next_l = ctx.block_label(next);
    ctx.block().cond_br(pass, &next_l, slow);
    ctx.current_block = next;
}

fn integer_extent(ctx: &mut FnCtx<'_>, n: &str, slow: &str) -> String {
    // Freeze before the round trip: invalid conversion must not poison the
    // guard itself. An extent is an exact integer in 0..=INT32_MAX.
    let converted = ctx.block().fptosi(DOUBLE, n, I32);
    let int = ctx.block().freeze(I32, &converted);
    let back = ctx.block().sitofp(I32, &int, DOUBLE);
    let exact = ctx.block().fcmp("oeq", n, &back);
    let nonnegative = ctx.block().icmp_sge(I32, &int, "0");
    let ok = ctx.block().and(I1, &exact, &nonnegative);
    branch_guard(ctx, &ok, slow);
    int
}

/// [`integer_extent`] of `n`, the value of binding `id`.
fn extent_of(ctx: &mut FnCtx<'_>, id: u32, n: &str, slow: &str) -> String {
    crate::expr::int_twin::extent(ctx, id, n, |ctx| integer_extent(ctx, n, slow))
}

fn invariant_value(ctx: &mut FnCtx<'_>, e: &Expr, values: &BTreeMap<u32, Number>) -> String {
    match e {
        Expr::Integer(n) => crate::nanbox::double_literal(*n as f64),
        Expr::Number(n) => crate::nanbox::double_literal(*n),
        Expr::LocalGet(id) => values[id].f64(ctx),
        Expr::Binary {
            op, left, right, ..
        } => {
            let l = invariant_value(ctx, left, values);
            let r = invariant_value(ctx, right, values);
            match op {
                BinaryOp::Add => ctx.block().fadd(&l, &r),
                BinaryOp::Sub => ctx.block().fsub(&l, &r),
                BinaryOp::Mul => ctx.block().fmul(&l, &r),
                _ => unreachable!(),
            }
        }
        Expr::MathMin(args) | Expr::MathMax(args) => {
            let vals: Vec<_> = args
                .iter()
                .map(|a| invariant_value(ctx, a, values))
                .collect();
            min_max(ctx, matches!(e, Expr::MathMin(_)), &vals)
        }
        _ => unreachable!(),
    }
}

/// `Math.min/max` of Numbers, folded left: `llvm.minimum/maximum.f64`
/// propagate NaN and order -0 < +0 as ECMA-262 21.3.2.24/25 do.
fn min_max(ctx: &mut FnCtx<'_>, min: bool, vals: &[String]) -> String {
    let intrinsic = if min {
        "llvm.minimum.f64"
    } else {
        "llvm.maximum.f64"
    };
    let mut acc = vals[0].clone();
    for v in &vals[1..] {
        acc = ctx
            .block()
            .call(DOUBLE, intrinsic, &[(DOUBLE, &acc), (DOUBLE, v)]);
    }
    acc
}

/// A validated numeric comparison as an `i1`.
fn compare(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    condition: &Expr,
    values: &mut BTreeMap<u32, Number>,
    storage: &BTreeMap<u32, Storage>,
) -> String {
    match condition {
        Expr::Bool(b) => b.to_string(),
        Expr::Compare {
            op, left, right, ..
        } => {
            let l = numeric(ctx, p, left, values, storage);
            let l = number::known_integer(ctx, left, l);
            let r = numeric(ctx, p, right, values, storage);
            let r = number::known_integer(ctx, right, r);
            if p.invariant(right) {
                if let Some(bit) = Number::compare_invariant(ctx, *op, &l, &r) {
                    return bit;
                }
            } else if p.invariant(left) {
                if let Some(bit) = Number::compare_invariant(ctx, number::flip(*op), &r, &l) {
                    return bit;
                }
            }
            Number::compare(ctx, *op, &l, &r)
        }
        _ => unreachable!("validated numeric comparison"),
    }
}

fn index_value(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    e: &Expr,
    values: &mut BTreeMap<u32, Number>,
    storage: &BTreeMap<u32, Storage>,
) -> String {
    match e {
        Expr::LocalGet(id) => wide_index(ctx, values[id].clone()),
        Expr::Integer(n) => n.to_string(),
        Expr::Number(n) => (*n as i64).to_string(),
        _ if window::has_scaled(e) => window::linear_value(ctx, p, e, values, storage),
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub,
            left,
            right,
            ..
        } => {
            let l = index_value(ctx, p, left, values, storage);
            let r = index_value(ctx, p, right, values, storage);
            if matches!(
                e,
                Expr::Binary {
                    op: BinaryOp::Add,
                    ..
                }
            ) {
                ctx.block().add(I64, &l, &r)
            } else {
                ctx.block().sub(I64, &l, &r)
            }
        }
        _ => {
            let value = numeric(ctx, p, e, values, storage);
            wide_index(ctx, value)
        }
    }
}

/// The value of an admitted index, or of a term of one (an exact integer),
/// as i64. An int32 term may be negative: `(x >> 3) + 100000000`.
fn wide_index(ctx: &mut FnCtx<'_>, value: Number) -> String {
    match value {
        Number::U(v) => ctx.block().zext(I32, &v, I64),
        Number::I(v) => ctx.block().sext(I32, &v, I64),
        Number::Index { wide, .. } | Number::Wide { wide, .. } => wide,
        Number::F(v) | Number::Ranged { value: v, .. } => ctx.block().fptosi(DOUBLE, &v, I64),
        n @ (Number::Select { .. } | Number::Exact { .. }) => n.wide(ctx),
    }
}
/// The address of element `idx` of `storage`. Every index of the region, a
/// string's and one in a conditional arm included, is in `[0, length)` before
/// its first turn: the entry window tested it, or the facts prove it. And
/// `storage.data` is where element 0 is. So the offset stays inside the
/// storage and the address does not wrap (R-REGION-ADDRESS).
fn address(ctx: &mut FnCtx<'_>, storage: &Storage, idx: &str) -> String {
    if !window::address_enabled(ctx) {
        let base = ctx.block().inttoptr(I64, &storage.data);
        return advance(ctx, storage, &base, idx);
    }
    window::witness(ctx, storage, idx);
    let base = ctx.block().inttoptr(I64, &storage.data);
    let off = byte_offset(ctx, storage, idx);
    ctx.block().gep_inbounds(I8, &base, &[(I64, &off)])
}

/// An element of `storage` has `1 << shift` bytes.
fn shift(storage: &Storage) -> u32 {
    match storage.kind {
        0 | 1 | 8 | STRING_KIND | DATA_VIEW_KIND => 0,
        2 | 3 | 11 => 1,
        4..=6 => 2,
        _ => 3,
    }
}

/// `idx` elements of `storage` in bytes.
fn byte_offset(ctx: &mut FnCtx<'_>, storage: &Storage, idx: &str) -> String {
    ctx.block().shl(I64, idx, &shift(storage).to_string())
}

/// `ptr` moved by `idx` elements of `storage`.
fn advance(ctx: &mut FnCtx<'_>, storage: &Storage, ptr: &str, idx: &str) -> String {
    let off = byte_offset(ctx, storage, idx);
    ctx.block().gep(I8, ptr, &[(I64, &off)])
}
/// The address of the element the admitted `index` names.
fn element_address(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    storage: &Storage,
    index: &Expr,
    values: &mut BTreeMap<u32, Number>,
    receivers: &BTreeMap<u32, Storage>,
) -> String {
    if window::has_scaled(index) {
        return window::linear_address(ctx, p, storage, index, values, receivers);
    }
    let index = index_value(ctx, p, index, values, receivers);
    address(ctx, storage, &index)
}
// Follow only the integer affine spine. A mask proves its own result, not
// that each of its scalar operands is integral (NaN & 255 is still zero).
fn index_locals(e: &Expr, ids: &mut BTreeSet<u32>) {
    match e {
        Expr::LocalGet(id) => {
            ids.insert(*id);
        }
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub,
            left,
            right,
            ..
        } => {
            index_locals(left, ids);
            index_locals(right, ids);
        }
        _ if scaled(e).is_some() => index_locals(scaled(e).expect("tested").0, ids),
        _ => {}
    }
}

fn numeric(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    e: &Expr,
    values: &mut BTreeMap<u32, Number>,
    storage: &BTreeMap<u32, Storage>,
) -> Number {
    if let Some((id, index)) = sarray::read(e) {
        let s = &storage[&id];
        let index = index_value(ctx, p, index, values, storage);
        return Number::U(sarray::element_length(ctx, s, &index));
    }
    if let Some((id, index)) = string::read(e) {
        let s = &storage[&id];
        let index = index_value(ctx, p, index, values, storage);
        let ptr = address(ctx, s, &index);
        let byte = lane_load(ctx, I8, &ptr, s);
        return Number::U(ctx.block().zext(I8, &byte, I32));
    }
    let read = match e {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            Some((object.as_ref(), index.as_ref()))
        }
        Expr::Uint8ArrayGet { array, index, .. } => Some((array.as_ref(), index.as_ref())),
        Expr::BufferIndexGet { buffer, index, .. } => Some((buffer.as_ref(), index.as_ref())),
        _ => crate::lower_call::atomics_inline::region_load(ctx, e),
    };
    // R-ATOMICS-REGION: `Atomics.load` reads its lane with one `seq_cst` load.
    let atomic = crate::lower_call::atomics_inline::region_load(ctx, e).is_some();
    if let Some((Expr::LocalGet(id), index)) = read {
        let root = p.aliases.get(id).unwrap_or(id);
        let s = &storage[root];
        // The byte offset of `address` is the form whose masked index LLVM
        // vectorizes; an atomic lane is never vectorized, so its address is
        // built from the element index and its mask is computed once.
        let (index, ptr) = if atomic {
            let index = index_value(ctx, p, index, values, storage);
            (index, String::new())
        } else {
            (
                String::new(),
                element_address(ctx, p, s, index, values, storage),
            )
        };
        return match s.kind {
            0 | 1 | 2 | 3 | 4 | 5 | 8 => {
                let ty = match s.kind {
                    0 | 1 | 8 => I8,
                    2 | 3 => I16,
                    _ => I32,
                };
                let lane = if atomic {
                    let base = ctx.block().inttoptr(I64, &s.data);
                    let ptr = ctx.block().gep(ty, &base, &[(I64, &index)]);
                    atomic_lane_load(ctx, ty, &ptr, &s.metadata)
                } else {
                    lane_load(ctx, ty, &ptr, s)
                };
                let signed = matches!(s.kind, 0 | 2 | 4);
                let lane = if ty == I32 {
                    lane
                } else if signed {
                    ctx.block().sext(ty, &lane, I32)
                } else {
                    ctx.block().zext(ty, &lane, I32)
                };
                if signed {
                    Number::I(lane)
                } else {
                    Number::U(lane)
                }
            }
            // This region has only Number consumers: raw floating NaNs
            // never enter a NaN-box discriminator. Canonicalize when a
            // scalar leaves the region, not at every numeric lane read.
            7 => Number::F(lane_load(ctx, DOUBLE, &ptr, s)),
            6 => {
                let lane = lane_load(ctx, F32, &ptr, s);
                Number::F(ctx.block().fpext(F32, &lane, DOUBLE))
            }
            _ => Number::F(crate::expr::ta_element_read::emit_element(
                ctx.block(),
                s.mem,
                &ptr,
                s.kind,
            )),
        };
    }
    if let Some(a) = p.view_read(e) {
        let s = &storage[&a.receiver];
        let ptr = element_address(ctx, p, s, a.offset, values, storage);
        return data_view::load(ctx, &a, &ptr, s);
    }
    match e {
        Expr::MathImul(l, r) => {
            let l = numeric(ctx, p, l, values, storage).i32(ctx);
            let r = numeric(ctx, p, r, values, storage).i32(ctx);
            Number::I(ctx.block().mul(I32, &l, &r))
        }
        Expr::MathSqrt(v) => {
            let v = numeric(ctx, p, v, values, storage).f64(ctx);
            Number::F(ctx.block().call(DOUBLE, "llvm.sqrt.f64", &[(DOUBLE, &v)]))
        }
        Expr::MathMin(args) | Expr::MathMax(args) => {
            let vals: Vec<_> = args
                .iter()
                .map(|a| numeric(ctx, p, a, values, storage).f64(ctx))
                .collect();
            Number::F(min_max(ctx, matches!(e, Expr::MathMin(_)), &vals))
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            // Condition first, then both effect-free arms (source order of
            // reads is unobservable: nothing in the region writes between
            // them), then a select of the same representation.
            let c = compare(ctx, p, condition, values, storage);
            let a = numeric(ctx, p, then_expr, values, storage);
            let b = numeric(ctx, p, else_expr, values, storage);
            match (&a, &b) {
                (Number::I(x), Number::I(y)) => Number::I(ctx.block().select(I1, &c, I32, x, y)),
                (Number::U(x), Number::U(y)) => Number::U(ctx.block().select(I1, &c, I32, x, y)),
                _ => Number::Select {
                    cond: c,
                    a: Box::new(a),
                    b: Box::new(b),
                },
            }
        }
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            let f = numeric_function(ctx, callee)
                .expect("proved pure numeric leaf")
                .clone();
            // Evaluate each actual once, left to right, before binding any
            // formal. Repeated formal uses cannot repeat an indexed read.
            let actual: Vec<_> = args
                .iter()
                .map(|e| numeric(ctx, p, e, values, storage))
                .collect();
            let saved: Vec<_> = f
                .params
                .iter()
                .zip(actual)
                .map(|(id, v)| (*id, values.insert(*id, v)))
                .collect();
            let result = numeric(ctx, p, &f.expression.to_hir(), values, storage);
            for (id, old) in saved {
                if let Some(v) = old {
                    values.insert(id, v);
                } else {
                    values.remove(&id);
                }
            }
            result
        }
        Expr::Integer(n) if i32::try_from(*n).is_ok() => Number::I(n.to_string()),
        Expr::Integer(n) => Number::bounded(
            crate::nanbox::double_literal(*n as f64),
            Some((*n as f64, *n as f64)),
        ),
        Expr::Number(n) => Number::bounded(crate::nanbox::double_literal(*n), Some((*n, *n))),
        Expr::LocalGet(id) => values[id].clone(),
        Expr::Binary {
            op, left, right, ..
        } => {
            let l = numeric(ctx, p, left, values, storage);
            let r = numeric(ctx, p, right, values, storage);
            if matches!(
                op,
                BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Shl
                    | BinaryOp::Shr
                    | BinaryOp::UShr
            ) {
                let l = l.i32(ctx);
                let mut r = r.i32(ctx);
                if matches!(op, BinaryOp::Shl | BinaryOp::Shr | BinaryOp::UShr) {
                    r = ctx.block().and(I32, &r, "31");
                }
                let v = match op {
                    BinaryOp::BitAnd => ctx.block().and(I32, &l, &r),
                    BinaryOp::BitOr => ctx.block().or(I32, &l, &r),
                    BinaryOp::BitXor => ctx.block().xor(I32, &l, &r),
                    BinaryOp::Shl => ctx.block().shl(I32, &l, &r),
                    BinaryOp::Shr => ctx.block().ashr(I32, &l, &r),
                    BinaryOp::UShr => ctx.block().lshr(I32, &l, &r),
                    _ => unreachable!(),
                };
                return if matches!(op, BinaryOp::UShr) {
                    Number::U(v)
                } else {
                    Number::I(v)
                };
            }
            let range = l.range().zip(r.range()).and_then(|((a, b), (c, d))| {
                Some(match op {
                    BinaryOp::Add => (a + c, b + d),
                    BinaryOp::Sub => (a - d, b - c),
                    BinaryOp::Mul => {
                        let v = [a * c, a * d, b * c, b * d];
                        if v.iter().any(|v| !v.is_finite()) {
                            return None;
                        }
                        (
                            v.iter().copied().fold(f64::INFINITY, f64::min),
                            v.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                        )
                    }
                    _ => return None,
                })
            });
            if let Some(n) = Number::exact(ctx, *op, &l, &r, range) {
                return n;
            }
            let l = l.f64(ctx);
            let r = r.f64(ctx);
            let value = match op {
                BinaryOp::Add => ctx.block().fadd(&l, &r),
                BinaryOp::Sub => ctx.block().fsub(&l, &r),
                BinaryOp::Mul => ctx.block().fmul(&l, &r),
                BinaryOp::Div => ctx.block().fdiv(&l, &r),
                BinaryOp::Mod => ctx.block().frem(&l, &r),
                _ => unreachable!(),
            };
            Number::bounded(value, range)
        }
        Expr::Unary { op, operand } => {
            let v = numeric(ctx, p, operand, values, storage);
            match op {
                UnaryOp::BitNot => {
                    let v = v.i32(ctx);
                    Number::I(ctx.block().xor(I32, &v, "-1"))
                }
                UnaryOp::Pos => Number::F(v.f64(ctx)),
                UnaryOp::Neg => {
                    let v = v.f64(ctx);
                    Number::F(ctx.block().fneg(&v))
                }
                _ => unreachable!(),
            }
        }
        _ => unreachable!("validated numeric expression"),
    }
}

fn expression(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    e: &Expr,
    values: &mut BTreeMap<u32, Number>,
    storage: &BTreeMap<u32, Storage>,
) -> Number {
    match e {
        Expr::Update { id, op, prefix } => {
            let old = values[id].clone();
            let new = expression(
                ctx,
                p,
                &Expr::LocalSet(
                    *id,
                    Box::new(Expr::Binary {
                        byte_offset: 0, /*HPOS*/
                        op: if matches!(op, UpdateOp::Increment) {
                            BinaryOp::Add
                        } else {
                            BinaryOp::Sub
                        },
                        left: Box::new(Expr::LocalGet(*id)),
                        right: Box::new(Expr::Integer(1)),
                    }),
                ),
                values,
                storage,
            );
            if *prefix { new } else { old }
        }
        Expr::LocalSet(id, value) => {
            let v = match sum::add(ctx, p, *id, value, values, storage) {
                Some(v) => v,
                None => numeric(ctx, p, value, values, storage),
            };
            values.insert(*id, v.clone());
            v
        }
        Expr::PutValueSet {
            target, key, value, ..
        } => expression(
            ctx,
            p,
            &Expr::IndexSet {
                object: target.clone(),
                index: key.clone(),
                value: value.clone(),
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            },
            values,
            storage,
        ),
        Expr::Uint8ArraySet {
            array,
            index,
            value,
            ..
        } => expression(
            ctx,
            p,
            &Expr::IndexSet {
                object: array.clone(),
                index: index.clone(),
                value: value.clone(),
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            },
            values,
            storage,
        ),
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => {
            let Expr::LocalGet(id) = object.as_ref() else {
                unreachable!()
            };
            let s = &storage[p.aliases.get(id).unwrap_or(id)];
            let ptr = element_address(ctx, p, s, index, values, storage);
            let v = numeric(ctx, p, value, values, storage);
            match s.kind {
                6 => {
                    let v = v.f64(ctx);
                    let f = ctx.block().fptrunc(DOUBLE, &v, F32);
                    lane_store(ctx, F32, &f, &ptr, s);
                }
                7 => {
                    let v = v.f64(ctx);
                    lane_store(ctx, DOUBLE, &v, &ptr, s);
                }
                _ => {
                    let ty = match s.kind {
                        0 | 1 => I8,
                        2 | 3 => I16,
                        _ => I32,
                    };
                    let i = v.i32(ctx);
                    let i = if ty == I32 {
                        i
                    } else {
                        ctx.block().trunc(I32, &i, ty)
                    };
                    // GC_STORE_AUDIT(POINTER_FREE): admitted numeric owner lane.
                    lane_store(ctx, ty, &i, &ptr, s);
                }
            }
            v
        }
        Expr::Sequence(es) => {
            let mut v = Number::I("0".into());
            for e in es {
                v = expression(ctx, p, e, values, storage);
            }
            v
        }
        _ => {
            let Some((a, value)) = p.view_write(e) else {
                return numeric(ctx, p, e, values, storage);
            };
            let s = &storage[&a.receiver];
            let ptr = element_address(ctx, p, s, a.offset, values, storage);
            let v = numeric(ctx, p, value, values, storage);
            data_view::store(ctx, &a, &v, &ptr, s);
            v
        }
    }
}

fn emit_body(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    body: &[Stmt],
    values: &mut BTreeMap<u32, Number>,
    storage: &BTreeMap<u32, Storage>,
    slots: &BTreeMap<u32, (String, Lane)>,
    native_indices: &BTreeSet<u32>,
) {
    for stmt in body {
        match stmt {
            Stmt::Let {
                id, init: Some(e), ..
            } if !p.aliases.contains_key(id) => {
                let boxed = numeric(ctx, p, e, values, storage);
                let value = if native_indices.contains(id) {
                    // One evaluation of an element read is one read: another
                    // agent may write between two, so the index of a value
                    // read from an element comes from that value.
                    let wide = if reads_lane(ctx, e) {
                        wide_index(ctx, boxed.clone())
                    } else {
                        index_value(ctx, p, e, values, storage)
                    };
                    Number::Index {
                        wide,
                        boxed: Box::new(boxed),
                    }
                } else {
                    boxed
                };
                values.insert(*id, value);
                if let Some((slot, lane)) = slots.get(id) {
                    lane.store(ctx, &values[id], slot);
                }
            }
            Stmt::Let { .. } => {}
            Stmt::Expr(e) => {
                expression(ctx, p, e, values, storage);
                if let Expr::LocalSet(id, _) | Expr::Update { id, .. } = e {
                    if let Some((slot, lane)) = slots.get(id) {
                        lane.store(ctx, &values[id], slot);
                    }
                }
            }
            Stmt::If {
                condition: Expr::Bool(true),
                then_branch,
                else_branch: None,
            } => {
                emit_body(ctx, p, then_branch, values, storage, slots, native_indices);
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let condition = compare(ctx, p, condition, values, storage);
                let yes = ctx.new_block("indexed.owner.if");
                let no = ctx.new_block("indexed.owner.else");
                let merge = ctx.new_block("indexed.owner.if.end");
                let yes_l = ctx.block_label(yes);
                let no_l = ctx.block_label(no);
                let merge_l = ctx.block_label(merge);
                ctx.block().cond_br(&condition, &yes_l, &no_l);
                let before = values.clone();
                ctx.current_block = yes;
                emit_body(
                    ctx,
                    p,
                    then_branch,
                    &mut before.clone(),
                    storage,
                    slots,
                    native_indices,
                );
                ctx.block().br(&merge_l);
                ctx.current_block = no;
                if let Some(body) = else_branch {
                    emit_body(
                        ctx,
                        p,
                        body,
                        &mut before.clone(),
                        storage,
                        slots,
                        native_indices,
                    );
                }
                ctx.block().br(&merge_l);
                ctx.current_block = merge;
                // Only scalar writes use shared native slots. Branch-local
                // SSA values never escape their block, and promotion forms phis.
                for (id, (slot, lane)) in slots {
                    if before.contains_key(id) {
                        values.insert(*id, lane.load(ctx, slot));
                    }
                }
            }
            Stmt::For {
                init: Some(init),
                body,
                ..
            } => {
                let Stmt::Let { id, .. } = init.as_ref() else {
                    unreachable!()
                };
                let bound = p.nested[id];
                let ctr_slot = ctx.func.alloca_entry(I32);
                ctx.block().store(I32, "0", &ctr_slot);
                let head = ctx.new_block("indexed.owner.nested");
                let head_l = ctx.block_label(head);
                let exit = ctx.new_block("indexed.owner.nested.exit");
                let exit_l = ctx.block_label(exit);
                ctx.block().br(if bound == 0 { &exit_l } else { &head_l });
                let before = values.clone();
                ctx.current_block = head;
                let ctr = ctx.block().load(I32, &ctr_slot);
                let mut inner = before.clone();
                inner.insert(*id, Number::I(ctr.clone()));
                for (key, (slot, lane)) in slots {
                    if inner.contains_key(key) {
                        inner.insert(*key, lane.load(ctx, slot));
                    }
                }
                emit_body(ctx, p, body, &mut inner, storage, slots, native_indices);
                let next = ctx.block().add(I32, &ctr, "1");
                ctx.block().store(I32, &next, &ctr_slot);
                let more = ctx.block().icmp_slt(I32, &next, &bound.to_string());
                ctx.block().cond_br(&more, &head_l, &exit_l);
                ctx.current_block = exit;
                for (key, (slot, lane)) in slots {
                    if before.contains_key(key) {
                        values.insert(*key, lane.load(ctx, slot));
                    }
                }
            }
            _ => unreachable!("validated nested numeric region"),
        }
    }
}

/// Negative control `PERRY_FACTS_SABOTAGE=regionstart`: a local some iteration
/// may leave unwritten enters its integer slot untested.
fn sabotaged_start() -> bool {
    std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("regionstart")
}

/// The region's scalar inputs, each a Number or the original loop.
/// `integers`: the inputs an index, a bound or a start is made of. Only such a
/// one is read from its pair: a region that needs no more than a Number also
/// runs for NaN.
fn admit_inputs(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    integers: &BTreeSet<u32>,
    slow: &str,
) -> BTreeMap<u32, Number> {
    let mut values = BTreeMap::new();
    for id in &p.inputs {
        let held = integer_binding(ctx, *id).or_else(|| {
            let integer = integers.contains(id);
            integer.then(|| pair_binding(ctx, *id, slow)).flatten()
        });
        if let Some(held) = held {
            values.insert(*id, held);
            continue;
        }
        let v = boxed_binding(ctx, *id);
        let bits = ctx.block().bitcast_double_to_i64(&v);
        let number = crate::codegen::emit_plain_number_bits_test(ctx.block(), &bits);
        let native_number = matches!(
            ctx.local_slot_reps.get(id),
            Some(crate::expr::SlotRep::I32 | crate::expr::SlotRep::U32)
        ) || ctx.numeric_accumulator_f64_slots.contains_key(id);
        if !native_number && (ctx.wpfacts_off || !ctx.wpfacts.number_inputs.contains(id)) {
            branch_guard(ctx, &number, slow);
        } else if !native_number {
            crate::verify_facts::consumed(
                crate::verify_facts::Fact::NumberInput,
                || serde_json::json!({"local":id}),
            );
            crate::facts_consumed::used();
            if crate::verify_facts::enabled() {
                verify_number_input(ctx, &number, &v, *id);
            }
        }
        values.insert(*id, Number::F(v));
    }
    values
}

/// `PERRY_REGION_IMUL=0` admits no `Math.imul` to a region.
fn imul_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("PERRY_REGION_IMUL"))
}

/// R-REGION-ASSIGN: true when every entry check `lower` would emit folds at
/// compile time, so the region has no reachable original copy: the number
/// inputs, owner kinds, separation, metadata, start, extent and index windows
/// are all proven. `lower` re-checks the emitted entry block by block. The
/// live-length test of a proven owner (`admit_owner`) is the one entry check
/// that stays: no fact proves an owner never detached.
fn proof_only(
    ctx: &FnCtx<'_>,
    p: &Plan,
    length_receiver: Option<u32>,
    bound_expr: &Expr,
    inclusive: bool,
    start_expr: &Expr,
    indices: &[(u32, Expr, u32)],
) -> bool {
    use crate::expr::SlotRep;
    if ctx.wpfacts_off || !p.strings.is_empty() || !p.sarrays.is_empty() || !p.data_views.is_empty()
    {
        return false;
    }
    let inputs_proven = p.inputs.iter().all(|id| {
        matches!(
            ctx.local_slot_reps.get(id),
            Some(SlotRep::I32 | SlotRep::U32)
        ) || ctx.numeric_accumulator_f64_slots.contains_key(id)
            || ctx.wpfacts.number_inputs.contains(id)
    });
    let fact = |id: u32| p.arrays.get(&id).and_then(|k| owner_fact(ctx, id, *k));
    if !inputs_proven || p.arrays.keys().any(|id| fact(*id).is_none()) {
        return false;
    }
    if !p.stores.is_empty() {
        let ids: Vec<u32> = p.arrays.keys().copied().collect();
        for (i, a) in ids.iter().enumerate() {
            for b in &ids[..i] {
                let (x, y) = (fact(*a).unwrap(), fact(*b).unwrap());
                if x.allocations.is_empty()
                    || y.allocations.is_empty()
                    || x.allocations.iter().any(|s| y.allocations.contains(s))
                {
                    return false;
                }
            }
        }
    }
    if length_receiver.is_some() && !ctx.wpfacts.indexed_metadata_pristine.get() {
        return false;
    }
    let extent = match length_receiver {
        Some(id) => fact(id).and_then(|o| o.exact_len).map(i64::from),
        None => static_interval(ctx, p, bound_expr, 0)
            .filter(|(a, b)| a == b)
            .map(|r| r.0 + i64::from(inclusive))
            .filter(|n| *n >= 0 && *n <= i32::MAX as i64),
    };
    let Some(n) = extent else {
        return false;
    };
    let start_static = static_start(ctx, p, start_expr).is_some();
    let windows_static = indices.iter().all(|(id, index, _)| {
        static_interval(ctx, p, index, n)
            .is_some_and(|(lo, hi)| lo >= 0 && fact(*id).is_some_and(|o| hi < i64::from(o.min_len)))
    });
    start_static
        && windows_static
        && p.writes
            .iter()
            .all(|id| p.int_writes.get(id).is_none_or(|lane| lane.holds(ctx, *id)))
}

/// Numeric bodies and fixed-bound nested loops, numeric typed-array widths,
/// unit-stride counters, affine or mask-bounded indices. Unsupported effects
/// and index expressions keep the original lowering.
pub(super) fn lower(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
) -> Result<bool> {
    if ctx.is_async_fn || ctx.disable_buffer_fast_path || !ctx.pending_labels.is_empty() {
        return Ok(false);
    }
    // R-REGION-ASSIGN: `for (x = a; ...)` runs `x = a` once, then the test,
    // body and update (ECMA-262 14.7.4.2), as `for (let x = a; ...)` does.
    // The init was lowered before this call, so `x` already holds `a` and the
    // region re-reads the invariant `a` (never `x` itself) as its start. The
    // exit writes the extent into `x`; an empty loop leaves `a`. A sloppy
    // mapped parameter (`arguments[k]` aliases it, ECMA-262 10.4.4.7) and any
    // binding a direct eval can reach live in cells or closure captures, which
    // `plain_binding` refuses; a module binding is refused here.
    let (counter, start_expr, assigned) = match (init, update) {
        (
            Some(Stmt::Let {
                id, init: Some(e), ..
            }),
            _,
        ) => (*id, Some(e), false),
        (Some(Stmt::Expr(Expr::LocalSet(id, e))), _) => (*id, Some(e.as_ref()), true),
        // R-REGION-VAR: the head's `var j = a` ran before the loop.
        (None, Some(Expr::Update { id, .. })) if nested_vars() && ctx.var_heads.contains(id) => {
            (*id, None, false)
        }
        _ => return Ok(false),
    };
    // R-REGION-DOWN: `for (let j = a; j > b; j--)` counts down from the value
    // its init left in `j`.
    let down = matches!(
        update,
        Some(Expr::Update {
            op: UpdateOp::Decrement,
            ..
        })
    );
    if !plain_binding(ctx, counter)
        || (!ctx.locals.contains_key(&counter) && !ctx.local_slot_reps.contains_key(&counter))
        || !matches!(update, Some(Expr::Update { id, .. }) if *id == counter)
        || (down && (assigned || !switch_on("PERRY_REGION_DOWN")))
        || (assigned && (ctx.module_globals.contains_key(&counter) || ctx.block().is_terminated()))
    {
        return Ok(false);
    }
    // R-REGION-SHAPE: `counter <= b` runs the extent `b + 1`, admitted only
    // when that is an exact integer in 0..=INT32_MAX (guarded at entry).
    let (bound_expr, inclusive) = match condition {
        Some(Expr::Compare {
            op: op @ (CompareOp::Gt | CompareOp::Ge),
            left,
            right,
            ..
        }) if down && matches!(left.as_ref(), Expr::LocalGet(id) if *id == counter) => {
            (right.as_ref(), matches!(op, CompareOp::Ge))
        }
        Some(Expr::Compare {
            op: op @ (CompareOp::Lt | CompareOp::Le),
            left,
            right,
            ..
        }) if !down && matches!(left.as_ref(), Expr::LocalGet(id) if *id == counter) => {
            (right.as_ref(), matches!(op, CompareOp::Le))
        }
        _ => return Ok(false),
    };
    let (ordinary, folded) = (body, nested_vars().then(|| with_var_heads(body)).flatten());
    let body = folded.as_deref().unwrap_or(body);
    let mut p = Plan {
        counter,
        body_bindings: declared(body),
        fixed: if nested_vars() {
            fixed(body)
        } else {
            BTreeSet::new()
        },
        vars: super::loops::nopoll_clone::per_iteration_bindings(condition, body)
            .into_iter()
            .filter(|id| {
                body.iter()
                    .any(|s| matches!(s, Stmt::Let { id: l, .. } if l == id))
            })
            .collect(),
        ..Default::default()
    };
    if !p.body(ctx, body) || p.indices.is_empty() {
        return Ok(false);
    }
    // A loop counting down, without an init, or resumed mid-loop, starts at
    // the value the counter holds. (An assign-init loop that writes anything
    // is not split: `nopoll_clone::admit`.)
    let from_counter = Expr::LocalGet(counter);
    let headless = start_expr.is_none();
    // Counting down from a local held as an integer, that local spares the
    // counter's double.
    let start_expr = start_expr
        .filter(|e| {
            let held = matches!(e, Expr::LocalGet(id) if integer_source(ctx, *id));
            !down || (!assigned && held && p.numeric(ctx, e) && p.invariant(e))
        })
        .unwrap_or(&from_counter);
    if !(down || headless) && (!p.numeric(ctx, start_expr) || !p.invariant(start_expr)) {
        return Ok(false);
    }
    let resumed = !assigned && super::loops::resumes_mid_loop(ctx, init);
    let start_expr = if resumed { &from_counter } else { start_expr };
    let from_slot = down || headless || resumed;
    let length_receiver = match bound_expr {
        // `i <= a.length` reaches one past the last element: no region.
        _ if inclusive || down => None,
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => {
            if let Expr::LocalGet(id) = object.as_ref() {
                if p.strings.contains(id) || p.sarrays.contains(id) {
                    Some(*id)
                } else if p.sarray_binding(ctx, *id) {
                    p.sarrays.insert(*id);
                    Some(*id)
                } else {
                    p.receiver(ctx, object, 0)
                }
            } else {
                None
            }
        }
        Expr::Uint8ArrayLength(array) => p.receiver(ctx, array, 0),
        _ => None,
    };
    if length_receiver.is_none() && (!p.numeric(ctx, bound_expr) || !p.invariant(bound_expr)) {
        return Ok(false);
    }
    let indices: Vec<_> = p
        .indices
        .iter()
        .map(|(root, e, reach)| (*root, p.expand(e), *reach))
        .collect();
    if indices.iter().any(|(_, e, _)| p.window(e).is_none()) {
        return Ok(false);
    }
    // R-REGION-SHAPE: any invariant numeric start. The preheader admits it
    // only as an exact integer in 0..=INT32_MAX (`integer_extent` below);
    // a negative, fractional or NaN start runs the original loop.
    // A mutable local cannot be used as a let-expansion proof.
    for stmt in body {
        if let Stmt::Expr(Expr::LocalSet(id, _)) = stmt {
            p.defs.remove(id);
        }
    }
    // Writes to scalar inputs are kept in private slots, never to globals or
    // captured cells. The raw binding and any i32 shadow are flushed on exit.
    if p.strings
        .iter()
        .chain(p.sarrays.iter())
        .chain(p.data_views.iter())
        .any(|id| p.inputs.contains(id) || p.writes.contains(id))
    {
        return Ok(false);
    }
    // R-REGION-INT-REP: a scalar the function holds in an integer slot is
    // carried as that integer, where its writes name no lane it enters
    // without a test.
    for id in p.writes.iter().filter(|id| !p.vars.contains(id)) {
        let named = p.int_writes.get(id).copied().unwrap_or(Lane::F64);
        if named != Lane::F64 && named.holds(ctx, *id) {
            continue;
        }
        if let Some(lane) = Lane::of_slot(ctx, *id) {
            p.int_writes.insert(*id, lane);
        }
    }
    // A uint32 lane whose entry value needs a test is not worth losing the
    // proof-only region of an assign-init loop: it stays a double there.
    if assigned {
        for (id, lane) in &mut p.int_writes {
            if *lane == Lane::U32 && !lane.holds(ctx, *id) {
                *lane = Lane::F64;
            }
        }
    }
    let undeclared = undeclared_reads(ctx, body, [bound_expr, start_expr]);
    if !undeclared.iter().all(|id| declared_is_testable(ctx, *id)) {
        return Ok(false);
    }
    // Owner rule (proof only, no guarded copies): an assign-init loop is
    // admitted only when its region needs no entry check at all.
    if assigned
        && (!undeclared.is_empty()
            || !proof_only(
                ctx,
                &p,
                length_receiver,
                bound_expr,
                inclusive,
                start_expr,
                &indices,
            ))
    {
        return Ok(false);
    }
    if !p.strings.is_empty() || !p.sarrays.is_empty() {
        // The original condition/body can drain work deferred by a preceding
        // allocation even though this admitted region cannot allocate. Keep
        // that entry safepoint before loading any owner or raw string bytes;
        // removing it can retain the previous allocation cohort through the
        // next allocating operation. The ordinary effect/arming checks still
        // decide whether the poll exists and whether it calls the collector.
        let controls: Vec<_> = condition.into_iter().chain(update).collect();
        super::loops::emit_gc_loop_safepoint(ctx, body, &controls);
    }
    p.sums = sum::sums(&p, body);
    let slow_idx = ctx.new_cold_block("indexed.owner.slow");
    let slow_l = ctx.block_label(slow_idx);
    let done_idx = ctx.new_block("indexed.owner.done");
    let done_l = ctx.block_label(done_idx);
    let entry_blocks_start = ctx.func.num_blocks();
    let entry_block = ctx.current_block;
    // An assign-init loop's entry has no test (`proof_only`).
    let mut integers = BTreeSet::new();
    if !assigned {
        let own = indices.iter().map(|(_, e, _)| e);
        for e in own.chain([bound_expr, start_expr]) {
            index_locals(e, &mut integers);
        }
    }
    for id in undeclared {
        let declared = emit_is_declared(ctx, id);
        branch_guard(ctx, &declared, &slow_l);
    }
    let mut values = admit_inputs(ctx, &p, &integers, &slow_l);
    if !p.strings.is_empty() {
        string::prove_pristine(ctx, &slow_l);
    }
    let mut storage = BTreeMap::new();
    for (id, kind) in &p.arrays {
        storage.insert(*id, admit_owner(ctx, *id, *kind, &slow_l));
    }
    for id in &p.strings {
        storage.insert(*id, string::admit(ctx, *id, &slow_l));
    }
    for id in &p.sarrays {
        storage.insert(*id, sarray::admit(ctx, *id, &slow_l));
    }
    for id in &p.data_views {
        storage.insert(*id, data_view::admit(ctx, *id, &slow_l));
    }
    // Read-only regions require no alias separation. For writes, allocation
    // identities can prove separation before falling back to live spans.
    if !p.stores.is_empty() {
        disjoint_storage(ctx, &mut storage, &slow_l);
    }
    if ctx.wpfacts.indexed_metadata_pristine.get() {
        crate::verify_facts::consumed(
            crate::verify_facts::Fact::IndexedMetadata,
            || serde_json::json!({"local":length_receiver}),
        );
    }
    let claimed = |ctx: &FnCtx<'_>, id: u32| {
        ctx.wpfacts.indexed_metadata_pristine.get()
            && owner_proof(ctx, id, storage[&id].kind).is_some()
    };
    if let Some(id) = length_receiver.filter(|id| {
        storage[id].kind != STRING_KIND
            && storage[id].kind != SARRAY_KIND
            && (!claimed(ctx, *id) || crate::verify_facts::enabled())
    }) {
        let claimed = claimed(ctx, id);
        // Reuse the ordinary typed metadata-accessor contract. An owner
        // brand alone does not prove an observable `.length` property read:
        // its bag may shadow it or install a custom prototype, and a builtin
        // prototype mutation withdraws the existing intrinsic contract.
        let (raw, owner) = (&storage[&id].raw, &storage[&id].owner);
        let link_addr = ctx
            .block()
            .add(I64, raw, &crate::runtime_abi::BYTES_LINK.to_string());
        let link_ptr = ctx.block().inttoptr(I64, &link_addr);
        let link = ctx.block().load(I64, &link_ptr);
        // An owner without a bag links nothing; a view without one links
        // its owner (an owner never links itself).
        let unlinked = ctx.block().icmp_eq(I64, &link, "0");
        let owner_link = ctx.block().icmp_eq(I64, &link, owner);
        let no_bag = ctx.block().or(I1, &unlinked, &owner_link);
        let builtin = if claimed {
            // The check of the claim reads the runtime's word itself, never
            // a constant another claim folds it to.
            let word =
                ctx.block()
                    .load_atomic_acquire(I8, "@PERRY_TYPED_NAMED_PROPS_INVALIDATED", 1);
            ctx.block().icmp_eq(I8, &word, "0")
        } else {
            crate::expr::property_get::typed_named::emit_named_props_pristine(ctx)
        };
        let metadata_ok = ctx.block().and(I1, &no_bag, &builtin);
        if claimed {
            verify_claim(
                ctx,
                &metadata_ok,
                crate::verify_facts::Fact::IndexedMetadata,
                &format!("indexed owner local {id}: `length` is not the intrinsic"),
                "0.0",
                serde_json::json!({"local":length_receiver}),
            );
        } else {
            branch_guard(ctx, &metadata_ok, &slow_l);
        }
    }
    if from_slot {
        let start = match integer_binding(ctx, counter) {
            Some(held) => held,
            None => Number::F(boxed_binding(ctx, counter)),
        };
        values.insert(counter, start);
    }
    let static_bound = length_receiver
        .and_then(|id| {
            owner_proof(ctx, id, storage[&id].kind)?
                .exact_len
                .map(i64::from)
        })
        .or_else(|| {
            static_interval(ctx, &p, bound_expr, 0)
                .filter(|(a, b)| a == b)
                .map(|r| r.0 + i64::from(inclusive && !down))
                .filter(|n| *n >= 0 && *n <= i32::MAX as i64)
        });
    // R-REGION-INT-REP: a bound held as an integer is compared as one.
    let held_bound = if static_bound.is_some() || length_receiver.is_some() {
        None
    } else {
        integer_invariant(ctx, bound_expr, &values).and_then(|b| {
            if !inclusive || down {
                return Some(b);
            }
            let (min, max) = b.integer_range()?;
            let one = Number::I("1".into());
            Number::exact(ctx, BinaryOp::Add, &b, &one, Some((min + 1.0, max + 1.0)))
        })
    };
    let bound_int = if let Some(n) = static_bound {
        n.to_string()
    } else if let Some(held) = &held_bound {
        // `j > -1`, `j >= 0`: the counter ends at -2 at the least.
        held_extent(ctx, held, if down { -1 } else { 0 }, &slow_l)
    } else {
        let bound = if let Some(id) = length_receiver {
            ctx.block().uitofp(I32, &storage[&id].len, DOUBLE)
        } else {
            let b = invariant_value(ctx, bound_expr, &values);
            if inclusive && !down {
                ctx.block().fadd(&b, "1.0")
            } else {
                b
            }
        };
        if down {
            // `j > -1`, `j >= 0`: the counter ends at -2 at the least.
            let int = exact_i32(ctx, &bound, &slow_l);
            let ok = ctx.block().icmp_sge(I32, &int, "-1");
            branch_guard(ctx, &ok, &slow_l);
            int
        } else {
            match bound_expr {
                Expr::LocalGet(id) if !inclusive => extent_of(ctx, *id, &bound, &slow_l),
                _ => integer_extent(ctx, &bound, &slow_l),
            }
        }
    };
    let start_int = if let Some(n) = static_start(ctx, &p, start_expr) {
        n.to_string()
    } else if let Some(held) = integer_invariant(ctx, start_expr, &values) {
        // An integer slot holds no -0.
        held_extent(ctx, &held, 0, &slow_l)
    } else {
        let start = invariant_value(ctx, start_expr, &values);
        // The region counts in integers, which have no -0.
        let bits = ctx.block().bitcast_double_to_i64(&start);
        let whole = ctx.block().icmp_ne(I64, &bits, &i64::MIN.to_string());
        branch_guard(ctx, &whole, &slow_l);
        match start_expr {
            Expr::LocalGet(id) => extent_of(ctx, *id, &start, &slow_l),
            _ => integer_extent(ctx, &start, &slow_l),
        }
    };
    // Empty loops still evaluate the original condition once. The admitted
    // length/numeric condition is effect-free, so they may exit immediately.
    let nonempty_idx = ctx.new_block("indexed.owner.nonempty");
    let nonempty_l = ctx.block_label(nonempty_idx);
    let nonempty = match (down, inclusive) {
        (false, _) => ctx.block().icmp_slt(I32, &start_int, &bound_int),
        (true, false) => ctx.block().icmp_sgt(I32, &start_int, &bound_int),
        (true, true) => ctx.block().icmp_sge(I32, &start_int, &bound_int),
    };
    ctx.block().cond_br(&nonempty, &nonempty_l, &done_l);
    ctx.current_block = nonempty_idx;
    // The least and the greatest counter value of an iteration.
    let first = ctx.block().sext(I32, &start_int, I64);
    let last = ctx.block().sext(I32, &bound_int, I64);
    let counter_window = match (down, inclusive) {
        (false, _) => (first, ctx.block().sub(I64, &last, "1")),
        (true, false) => (ctx.block().add(I64, &last, "1"), first),
        (true, true) => (last, first),
    };
    let mut windows = Windows {
        values: &values,
        counter: counter_window,
        leaves: BTreeMap::new(),
        slow: &slow_l,
    };
    let mut static_windows = 0;
    for (id, index, reach) in &indices {
        let proved = static_bound
            .filter(|_| !down)
            .and_then(|n| static_interval(ctx, &p, index, n))
            .is_some_and(|(lo, hi)| {
                lo >= 0
                    && owner_proof(ctx, *id, storage[id].kind)
                        .is_some_and(|o| hi < i64::from(o.min_len))
            });
        if proved {
            static_windows += 1;
            continue;
        }
        windows.guard(ctx, &p, index, *reach, &storage[id].len);
    }
    let fast_idx = ctx.new_block("indexed.owner.fast");
    let fast_l = ctx.block_label(fast_idx);
    let exit_idx = ctx.new_block("indexed.owner.exit");
    let exit_l = ctx.block_label(exit_idx);
    // Give each loop-carried scalar one native slot; SSA promotion removes
    // it. Preserve integer bitwise results as i32 across iterations.
    let mut slots = BTreeMap::new();
    for id in &p.writes {
        let lane = if p.vars.contains(id) {
            Lane::of_sum(&p, *id)
        } else {
            p.int_writes.get(id).copied().unwrap_or(Lane::F64)
        };
        if lane == Lane::U32 {
            // The bits an integer slot holds, not a round trip through the
            // double the entry read of it made.
            if let Some(bits) =
                crate::expr::int64_local::load_low32(ctx, *id).filter(|_| lane.holds(ctx, *id))
            {
                values.insert(*id, Number::U(bits));
            }
        }
        let slot = ctx.func.alloca_entry(lane.ty());
        // A `var` the body declares has no entry value that is ever read.
        if let Some(value) = values.get(id) {
            lane.store(ctx, value, &slot);
        }
        slots.insert(*id, (slot, lane));
    }
    for id in &p.carried {
        if !slots.contains_key(id) {
            let lane = match Lane::of_sum(&p, *id) {
                Lane::F64 => Lane::of_let(&p, *id, &slots),
                sum => sum,
            };
            slots.insert(*id, (ctx.func.alloca_entry(lane.ty()), lane));
        }
    }
    // Integer slots require that the INITIAL value is in the lane too:
    // ToInt32 on entry alone would change an addition/read before first write.
    for (id, (_, lane)) in &slots {
        // A local the body declares has no value here (`Lane::of_let`). Any
        // other one does, also one some iteration may leave unwritten.
        if !values.contains_key(id) || (sabotaged_start() && p.carried.contains(id)) {
            continue;
        }
        if !lane.holds(ctx, *id) {
            let f = values[id].f64(ctx);
            let i = values[id].i32(ctx);
            let back = if *lane == Lane::U32 {
                ctx.block().uitofp(I32, &i, DOUBLE)
            } else {
                ctx.block().sitofp(I32, &i, DOUBLE)
            };
            let f_bits = ctx.block().bitcast_double_to_i64(&f);
            let back_bits = ctx.block().bitcast_double_to_i64(&back);
            let exact = ctx.block().icmp_eq(I64, &f_bits, &back_bits);
            branch_guard(ctx, &exact, &slow_l);
        }
    }
    // A loop counting down holds its counter as i64: the element addresses it
    // steps through are then plain recurrences, which LLVM vectorizes.
    let ctr_ty = if down { I64 } else { I32 };
    let ctr_slot = ctx.func.alloca_entry(ctr_ty);
    if down {
        let wide = ctx.block().sext(I32, &start_int, I64);
        ctx.block().store(I64, &wide, &ctr_slot);
    } else {
        ctx.block().store(I32, &start_int, &ctr_slot);
    }
    let down_bound = ctx.block().sext(I32, &bound_int, I64);
    let admission_idx = ctx.current_block;
    let dynamic_entry_guards = ctx.func.blocks()[entry_blocks_start..]
        .iter()
        .filter(|b| {
            b.label.starts_with("indexed.owner.admitted")
                || b.label.starts_with("indexed.owner.attached")
        })
        .count();
    let scan_start = ctx.func.num_blocks();
    // R-REGION-ASSIGN: the emitted entry must have no branch to the original
    // copy (`proof_only` predicted that); otherwise only the original runs.
    // The one exception is the live-length test of a proven owner
    // (`admit_owner`, #17162: the facts do not see every detach route); no
    // fact proves an owner never detached, so a proof-only region keeps it.
    let entry_checked = std::iter::once(entry_block)
        .chain(entry_blocks_start..scan_start)
        .filter(|i| {
            !ctx.func.blocks()[*i]
                .label
                .starts_with("indexed.owner.detached")
        })
        .any(|i| ctx.func.blocks()[i].branches_to(&slow_l));
    debug_assert!(!(assigned && entry_checked), "proof_only mispredicted");
    let mut native_indices = BTreeSet::new();
    for (_, e, _) in &p.indices {
        index_locals(e, &mut native_indices);
    }
    // R-SAB-VIEW: when a receiver with a non-`Atomics` access may turn out to
    // be a SharedArrayBuffer view, the loop is emitted twice: with plain
    // lanes for storage only this agent writes, which LLVM may vectorize, and
    // with `unordered` lanes for shared storage. Everything loop-carried
    // lives in slots, so the copies share the preheader and the exit.
    // `Atomics.load` lanes are `seq_cst` in either copy.
    let shared: Vec<String> = p
        .plain_lanes
        .iter()
        .filter_map(|id| storage.get(id)?.shared.clone())
        .collect();
    let mut copies = vec![(fast_idx, fast_l.clone(), LaneMem::Plain)];
    if !shared.is_empty() {
        let idx = ctx.new_block("indexed.owner.shared");
        copies.push((idx, ctx.block_label(idx), LaneMem::Unordered));
    }
    for (copy_idx, copy_l, mem) in &copies {
        for s in storage.values_mut() {
            s.mem = if s.shared.is_some() {
                *mem
            } else {
                LaneMem::Plain
            };
        }
        let mut values = values.clone();
        ctx.current_block = *copy_idx;
        let ctr = ctx.block().load(ctr_ty, &ctr_slot);
        let ctr_value = if down {
            let low = ctx.block().trunc(I64, &ctr, I32);
            Number::Index {
                wide: ctr.clone(),
                boxed: Box::new(Number::I(low)),
            }
        } else {
            Number::I(ctr.clone())
        };
        values.insert(counter, ctr_value);
        for (id, (slot, lane)) in &slots {
            if p.writes.contains(id) && !p.vars.contains(id) {
                values.insert(*id, lane.load(ctx, slot));
            }
        }
        emit_body(
            ctx,
            &p,
            body,
            &mut values,
            &storage,
            &slots,
            &native_indices,
        );
        for (id, (slot, lane)) in &slots {
            if let Some(value) = values.get(id) {
                lane.store(ctx, value, slot);
            }
        }
        let next = if down {
            // At least -2: no wrap.
            let next = ctx.block().fresh_reg();
            ctx.block()
                .emit_raw(format!("{next} = add nsw i64 {ctr}, -1"));
            next
        } else {
            ctx.block().add(I32, &ctr, "1")
        };
        ctx.block().store(ctr_ty, &next, &ctr_slot);
        let more = match (down, inclusive) {
            (false, _) => ctx.block().icmp_slt(I32, &next, &bound_int),
            (true, false) => ctx.block().icmp_sgt(I64, &next, &down_bound),
            (true, true) => ctx.block().icmp_sge(I64, &next, &down_bound),
        };
        ctx.block().cond_br(&more, copy_l, &exit_l);
    }
    ctx.current_block = exit_idx;
    for id in p.writes.iter().chain(std::iter::once(&counter)) {
        let v = if *id == counter {
            let end = if down && inclusive {
                ctx.block().sub(I32, &bound_int, "1")
            } else {
                bound_int.clone()
            };
            ctx.block().sitofp(I32, &end, DOUBLE)
        } else {
            let (slot, lane) = &slots[id];
            let value = lane.load(ctx, slot);
            // A local with an integer pair has no integer slot of its own;
            // `write_back` stores the pair (R-INT-OR-MISS).
            if crate::expr::int_or_miss::has_pair(ctx, *id) {
                let v = value.f64(ctx);
                write_back(ctx, *id, &v);
                continue;
            }
            if let Number::U(bits) = &value {
                if crate::expr::int64_local::store_u32(ctx, *id, bits) {
                    continue;
                }
            }
            if write_back_integer(ctx, *id, *lane, &value) {
                continue;
            }
            value.f64(ctx)
        };
        write_back(ctx, *id, &v);
    }
    for (id, bound) in &p.var_counters {
        let v = crate::nanbox::double_literal(*bound as f64);
        write_back(ctx, *id, &v);
    }
    ctx.block().br(&done_l);
    let scan_end = ctx.func.num_blocks();
    // Verify the emitted revocation proof as well as the source grammar.
    // A future emitter that adds a call cannot silently retain raw pointers.
    let safe = !(assigned && entry_checked)
        && copies
            .iter()
            .all(|(i, ..)| !ctx.func.blocks()[*i].contains_gc_unsafe_call())
        && !ctx.func.blocks()[exit_idx].contains_gc_unsafe_call()
        && (scan_start..scan_end).all(|i| !ctx.func.blocks()[i].contains_gc_unsafe_call());
    ctx.current_block = admission_idx;
    match (&shared[..], copies.get(1)) {
        _ if !safe => ctx.block().br(&slow_l),
        ([first, rest @ ..], Some((_, shared_l, _))) => {
            let any = rest
                .iter()
                .fold(first.clone(), |any, s| ctx.block().or(I1, &any, s));
            ctx.block().cond_br(&any, shared_l, &fast_l);
        }
        _ => ctx.block().br(&fast_l),
    }
    if safe {
        ctx.func.has_indexed_owner_region = true;
        let marker = crate::native_value::LoweredValue::js_value("0.0");
        ctx.record_lowered_value(
            "IndexedOwnerLoop",
            Some(counter),
            "IndexedOwnerLoop.hoisted_numeric_region",
            &marker,
            None,
            None,
            None,
            false,
            false,
            vec![
                format!(
                    "owners={:?};ascii_strings={:?};string_arrays={:?};data_views={:?}",
                    p.arrays, p.strings, p.sarrays, p.data_views
                ),
                format!("index_windows={}", indices.len()),
                format!(
                    "dynamic_entry_guards={dynamic_entry_guards};nested_loops={}",
                    p.nested.len()
                ),
                format!(
                    "static_index_windows={static_windows};static_owners={}",
                    p.arrays
                        .iter()
                        .filter(|(id, k)| owner_proof(ctx, **id, **k).is_some())
                        .count()
                ),
                "proof=live_owner_header+exact_integer_intervals+number_inputs".into(),
                "effects=emitted_call_free;aliases=disjoint_live_byte_spans;exit=original_loop"
                    .into(),
            ],
        );
    }

    ctx.current_block = slow_idx;
    crate::expr::ta_hold::sink_entry(ctx);
    let made = ctx.func.num_blocks();
    super::loops::lower_for_after_init(
        ctx,
        init,
        condition,
        update,
        ordinary,
        "for.indexed_owner_slow",
    )?;
    let made = made..ctx.func.num_blocks();
    ctx.func.region_miss_paths.push((slow_idx, made));
    if !ctx.block().is_terminated() {
        ctx.block().br(&done_l);
    }
    ctx.current_block = done_idx;
    Ok(true)
}

#[cfg(test)]
#[path = "indexed_owner_column_tests.rs"]
mod column_tests;
#[cfg(test)]
#[path = "indexed_owner_data_view_tests.rs"]
mod data_view_tests;
#[cfg(test)]
#[path = "indexed_owner_int_rep_tests.rs"]
mod int_rep_tests;
#[cfg(test)]
#[path = "indexed_owner_loop_tests.rs"]
mod tests;
