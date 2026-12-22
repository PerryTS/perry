//! #10511: a loop whose bitwise operators read locals the compiler cannot
//! prove are Numbers, versioned on ONE entry test per local.
//!
//! The shape is noble's SHA-2 round and every hash like it:
//!
//! ```ts
//! let { A, B, C, D } = this;            // or `let A: number = st.A`
//! for (let i = 0; i < n; i++) {
//!   const t = (rotr(A, 7) ^ ((B & C) ^ (~B & D))) + i | 0;
//!   D = C; C = B; B = A; A = t;
//! }
//! ```
//!
//! Nothing proves `A..D` are Numbers at the function scope: their first write
//! is a property read, and a declared `number` is a hint, not a proof. So
//! every bitwise operand pays the inline guard (`|v| < 2^63`, a cold helper
//! arm), every copy pays the boxed-write protocol, and the values round-trip
//! through doubles between operators.
//!
//! The rule (charter step 5L — Number is a dataflow fact, not a per-site
//! admission): a local is Number at every read inside the loop when
//!
//! 1. it holds a Number when the loop is entered — tested once, here; and
//! 2. every write to it that can execute inside the loop — in the body, the
//!    update clause AND the condition, at any nesting depth — produces a
//!    Number whenever the candidates read by that write are Numbers
//!    (a greatest fixed point, so `D = C; C = B; B = A; A = t` proves all
//!    four together); and
//! 3. nothing else can write it: it is not captured by any closure, not a
//!    boxed / mapped-`arguments` cell, not a module global, and no closure,
//!    `await` or `yield` appears in the loop.
//!
//! (1) is the induction base, (2) the step, (3) closes the set of writes. The
//! condition and update clauses are walked exactly like the body: a write in
//! `for (…; …; i++, s = "a")` withdraws `s`. When the entry test passes, the
//! loop runs in a clone whose 5L Number scope
//! (`ReceiverDescriptorTable::materialize_number_locals`) holds the admitted
//! locals; `local_is_number` answers from it, so their bitwise operators lower
//! natively and their writes carry no pointer protocol. They use raw Number
//! storage: normally F64, or the existing canonical i32 slot when a stable
//! bound and integral entry prove the entire increment budget cannot wrap.
//! Each is written back to its ordinary slot on
//! every exit that can observe it. When the test fails, the ordinary loop
//! runs. A Number's representation is its raw double, so neither clone ever
//! puts a non-Number bit pattern where the other expects a JS value.
//!
//! STR-RECV (NXETAG4): string receivers tested once. A loop whose only
//! call is `r.charCodeAt(i)` on locals `r` it never writes (and reads no
//! other way) is versioned on the same entry test when the loop is INERT:
//! besides those reads it holds only local reads/writes, literals and
//! operators, and every operator operand, `++`/`--` target and index is a
//! Number in the clone (the admitted locals, the input Numbers below, a
//! function-scope Number, or such a `charCodeAt`). So the clone runs no
//! program code: no prototype is written and no string changes while it
//! runs. The entry test adds, once, what the receiver arms of the inline
//! `charCodeAt` test at every read: a heap string handle with a validated
//! ASCII payload, and `Pristine(String)`; read-only locals the operators
//! read (`c < b` with `b = a.length` before the loop) are input Numbers
//! tested once. In the clone each `r.charCodeAt(i)` is the index test, the
//! length bound and the byte load (`lower_char_code_at_proven`).
//!
//! Scope of the tier: bitwise loops and typed byte-scanning loops. Byte reads
//! keep the existing checked element lowering and B4 owner proof; this tier
//! proves the loop-carried Number; byte-result numeric facts additionally require
//! B4 receiver admission.
//! Other receiver accesses belong to the region tier that follows.

mod bounded_counter;
pub(crate) mod numeric_callbacks;

use std::collections::{BTreeSet, HashSet};

use anyhow::Result;
use perry_hir::{BinaryOp, Expr, Stmt, UnaryOp};

use super::loops::{emit_js_value_is_number, lower_for_after_init};
use crate::expr::{lower_expr, FnCtx};
use crate::types::I1;

/// Expression nodes beyond which the clone's code size is not worth it.
const MAX_LOOP_NODES: usize = 4000;

/// `PERRY_NUMBER_LOCAL_LOOP=0` keeps every loop on the ordinary lowering.
fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_NUMBER_LOCAL_LOOP").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

fn trace(what: &str) {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_PACKED_LOOP_TRACE").as_deref() == Ok("1")) {
        eprintln!("[number-local-loop] {what}");
    }
}

/// Everything the matcher learned about one loop's statements and clauses.
#[derive(Default)]
struct LoopFacts<'a> {
    /// Every write that can execute inside the loop, by local:
    /// `Some(rhs)` for an assignment, `None` for `++`/`--`.
    writes: std::collections::BTreeMap<u32, Vec<Option<&'a Expr>>>,
    /// Locals declared inside the loop (including the `for` init's): their
    /// value at entry is not the value the clone reads, so they are never
    /// entry-tested candidates.
    declared: HashSet<u32>,
    /// Immutable body reads whose storage can be scoped to the fast clone.
    byte_results: Vec<(u32, &'a Expr)>,
    /// Locals used directly by bitwise operations or as typed-byte indices.
    numeric_consumers: HashSet<u32>,
    byte_receivers: BTreeSet<u32>,
    nodes: usize,
    callbacks: std::collections::BTreeMap<u32, numeric_callbacks::Plan>,
    callback_sites: Vec<(u32, &'a [Expr])>,
    reads: HashSet<u32>,
    /// STR-RECV: receivers of `r.charCodeAt(i)` (`r` a local).
    string_calls: BTreeSet<u32>,
    /// STR-RECV: some node other than a local read/write, a literal, an
    /// operator or a receiver's `charCodeAt` (the loop is not inert).
    effects: bool,
    /// STR-RECV: what must be a Number in an inert clone: each operand of an
    /// operator that coerces, and each `charCodeAt` index.
    number_operands: Vec<&'a Expr>,
    /// STR-RECV: `++`/`--` targets (ToNumeric of a Number runs no code).
    updated: BTreeSet<u32>,
}

impl<'a> LoopFacts<'a> {
    /// `false` when the loop contains a construct this tier does not reason
    /// about; the caller then declines the whole loop.
    fn walk_stmts(&mut self, ctx: &FnCtx<'_>, stmts: &'a [Stmt]) -> bool {
        stmts.iter().all(|stmt| self.walk_stmt(ctx, stmt))
    }

    fn walk_stmt(&mut self, ctx: &FnCtx<'_>, stmt: &'a Stmt) -> bool {
        match stmt {
            Stmt::Let {
                id, init, mutable, ..
            } => {
                if !mutable {
                    if let Some(
                        init @ (Expr::IndexGet { .. }
                        | Expr::RegionOut { .. }
                        | Expr::Uint8ArrayGet { .. }
                        | Expr::BufferIndexGet { .. }),
                    ) = init
                    {
                        self.byte_results.push((*id, init));
                    }
                }
                self.declared.insert(*id);
                init.as_ref().is_none_or(|init| self.walk_expr(ctx, init))
            }
            Stmt::Expr(expr) | Stmt::Throw(expr) => self.walk_expr(ctx, expr),
            Stmt::Return(value, _) => value
                .as_ref()
                .is_none_or(|value| self.walk_expr(ctx, value)),
            Stmt::Break | Stmt::Continue => true,
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.walk_expr(ctx, condition)
                    && self.walk_stmts(ctx, then_branch)
                    && else_branch
                        .as_deref()
                        .is_none_or(|branch| self.walk_stmts(ctx, branch))
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.walk_expr(ctx, condition) && self.walk_stmts(ctx, body)
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                init.as_deref().is_none_or(|init| self.walk_stmt(ctx, init))
                    && condition.as_ref().is_none_or(|c| self.walk_expr(ctx, c))
                    && update.as_ref().is_none_or(|u| self.walk_expr(ctx, u))
                    && self.walk_stmts(ctx, body)
            }
            // try/switch/labels and the box-management statements carry
            // control flow or storage protocols this tier does not model.
            _ => false,
        }
    }

    fn walk_expr(&mut self, ctx: &FnCtx<'_>, expr: &'a Expr) -> bool {
        self.nodes += 1;
        if self.nodes > MAX_LOOP_NODES {
            return false;
        }
        // STR-RECV: `r.charCodeAt(i)` names `r` only as its receiver.
        if let Some((receiver, index)) = string_receiver_call(expr) {
            self.string_calls.insert(receiver);
            self.number_operands.push(index);
            return self.walk_expr(ctx, index);
        }
        match expr {
            Expr::LocalGet(_)
            | Expr::LocalSet(..)
            | Expr::Integer(_)
            | Expr::Number(_)
            | Expr::Bool(_)
            | Expr::Logical { .. }
            | Expr::Conditional { .. }
            | Expr::Sequence(_) => {}
            Expr::Update { id, .. } => {
                self.updated.insert(*id);
            }
            Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
                self.number_operands.push(left);
                self.number_operands.push(right);
            }
            Expr::Unary { op, operand } => {
                if *op != UnaryOp::Not {
                    self.number_operands.push(operand);
                }
            }
            _ => self.effects = true,
        }
        match expr {
            Expr::LocalGet(id) => {
                self.reads.insert(*id);
            }
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
                if let Expr::LocalGet(id) = callee.as_ref() {
                    self.callback_sites.push((*id, args));
                }
                if let Some(plan) = numeric_callbacks::candidate(ctx, callee, args.len()) {
                    self.callbacks.insert(plan.local, plan);
                    for arg in args {
                        crate::collectors::collect_ref_ids_in_expr(
                            arg,
                            &mut self.numeric_consumers,
                        );
                    }
                }
            }
            // A closure could capture, an `await`/`yield` suspends with the
            // frame's storage protocol, and other receiver accesses belong to the
            // region tier that runs after this one.
            Expr::Closure { .. }
            | Expr::Await(_, _)
            | Expr::Yield { .. }
            | Expr::PropertySet { .. }
            | Expr::IndexSet { .. }
            | Expr::PutValueSet { .. } => return false,
            Expr::PropertyGet {
                object, property, ..
            } => {
                // Admission is only for the local index. Keep full property
                // semantics for live length, including overrides/getters.
                if property != "length"
                    || crate::expr::ta_element_read::receiver_kind(ctx, object) != Some(1)
                {
                    return false;
                }
            }
            Expr::IndexGet { object, index, .. }
            | Expr::RegionOut { object, index, .. }
            | Expr::Uint8ArrayGet {
                array: object,
                index,
                ..
            }
            | Expr::BufferIndexGet {
                buffer: object,
                index,
                ..
            } => {
                if matches!(expr, Expr::IndexGet { .. } | Expr::RegionOut { .. })
                    && crate::expr::ta_element_read::receiver_kind(ctx, object) != Some(1)
                {
                    return false;
                }
                let Expr::LocalGet(id) = object.as_ref() else {
                    return false;
                };
                let externally_mutable = (ctx.module_globals.contains_key(id)
                    || ctx.closure_captures.contains_key(id)
                    || ctx.repsel_closure_ref_locals.contains(id))
                    && !crate::expr::ta_element_read::byte_receiver_is_proven(ctx, object);
                if ctx.reassigned_locals.contains(id)
                    || ctx.boxed_vars.contains(id)
                    || externally_mutable
                {
                    // Preserve the general read's existing Number-counter
                    // admission without publishing a byte-result proof.
                    if !matches!(expr, Expr::IndexGet { .. } | Expr::RegionOut { .. }) {
                        return false;
                    }
                } else {
                    self.byte_receivers.insert(*id);
                }
                if let Expr::LocalGet(id) = index.as_ref() {
                    self.numeric_consumers.insert(*id);
                }
            }
            Expr::LocalSet(id, value) => {
                self.writes.entry(*id).or_default().push(Some(value));
            }
            Expr::Update { id, .. } => {
                self.writes.entry(*id).or_default().push(None);
            }
            Expr::Binary {
                op, left, right, ..
            } if is_bitwise(*op) => {
                for operand in [left.as_ref(), right.as_ref()] {
                    if let Expr::LocalGet(id) = operand {
                        self.numeric_consumers.insert(*id);
                    }
                }
            }
            Expr::Unary {
                op: UnaryOp::BitNot,
                operand,
            } => {
                if let Expr::LocalGet(id) = operand.as_ref() {
                    self.numeric_consumers.insert(*id);
                }
            }
            _ => {}
        }
        let mut ok = true;
        perry_hir::walker::walk_expr_children(expr, &mut |child| {
            ok = ok && self.walk_expr(ctx, child);
        });
        ok
    }
}

/// `r.charCodeAt(i)` with `r` a local: `(r, i)`.
fn string_receiver_call(expr: &Expr) -> Option<(u32, &Expr)> {
    let Expr::Call { callee, args, .. } = expr else {
        return None;
    };
    let Expr::PropertyGet {
        object, property, ..
    } = callee.as_ref()
    else {
        return None;
    };
    match (object.as_ref(), args.as_slice()) {
        (Expr::LocalGet(receiver), [index]) if property == "charCodeAt" => Some((*receiver, index)),
        _ => None,
    }
}

/// STR-RECV: the receivers a loop may test once, or `None` when it has a
/// `charCodeAt` read this rule does not admit (the loop then keeps the
/// ordinary lowering, as before the rule). `numbers` are the clone's
/// Number locals; `inputs` grows by the read-only operand locals the entry
/// test must prove Numbers.
fn admit_string_receivers(
    ctx: &FnCtx<'_>,
    facts: &LoopFacts<'_>,
    numbers: &BTreeSet<u32>,
    inputs: &mut BTreeSet<u32>,
) -> Option<Vec<u32>> {
    if facts.string_calls.is_empty() {
        return Some(Vec::new());
    }
    if facts.effects || !facts.callbacks.is_empty() || !facts.byte_receivers.is_empty() {
        return None;
    }
    let plain = |id: &u32| {
        ctx.locals.contains_key(id)
            && !facts.writes.contains_key(id)
            && !facts.declared.contains(id)
            && !ctx.boxed_vars.contains(id)
            && !ctx.closure_captures.contains_key(id)
            && !ctx.repsel_closure_ref_locals.contains(id)
            && !ctx.module_globals.contains_key(id)
            && !ctx.local_slot_reps.contains_key(id)
    };
    let receivers: Vec<u32> = facts.string_calls.iter().copied().collect();
    if !receivers
        .iter()
        .all(|r| plain(r) && !facts.reads.contains(r))
    {
        return None;
    }
    let is_receiver_read =
        |e: &Expr| string_receiver_call(e).is_some_and(|(r, _)| receivers.contains(&r));
    // Read-only operand locals the function scope does not prove Numbers.
    for operand in &facts.number_operands {
        if let Expr::LocalGet(id) = operand {
            if !numbers.contains(id)
                && plain(id)
                && numeric_callbacks::plain_local(ctx, *id)
                && !crate::type_analysis::is_numeric_expr(ctx, operand)
            {
                inputs.insert(*id);
            }
        }
    }
    let assumed: BTreeSet<u32> = numbers.union(inputs).copied().collect();
    let inert = facts
        .number_operands
        .iter()
        .all(|e| is_receiver_read(e) || produces_number(ctx, e, &assumed))
        && facts.updated.iter().all(|id| {
            assumed.contains(id) || crate::type_analysis::is_numeric_expr(ctx, &Expr::LocalGet(*id))
        });
    inert.then_some(receivers)
}

fn is_bitwise(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::UShr
    )
}

/// Does evaluating `expr` produce a Number (or throw) whenever every local in
/// `numbers` holds a Number? The rule's step, per operator:
///
/// * `+` needs both operands Number (otherwise it may concatenate);
/// * the other arithmetic and bitwise operators need ONE: a Number operand
///   paired with a BigInt throws, so the result is a Number or nothing;
/// * `>>>`, unary `+` and `Number(x)` produce a Number or throw for any input;
/// * `-x`, `~x` and `x++` keep a BigInt a BigInt, so they need `x` Number.
///
/// Anything else defers to the function-scope proof (`is_numeric_expr`).
fn produces_number(ctx: &FnCtx<'_>, expr: &Expr, numbers: &BTreeSet<u32>) -> bool {
    match expr {
        Expr::Integer(_) | Expr::Number(_) => true,
        Expr::Uint8ArrayGet { .. } | Expr::BufferIndexGet { .. } => false,
        Expr::LocalGet(id) => {
            numbers.contains(id) || crate::type_analysis::is_numeric_expr(ctx, expr)
        }
        Expr::LocalSet(_, value) => produces_number(ctx, value, numbers),
        Expr::Update { id, .. } => {
            numbers.contains(id) || crate::type_analysis::is_numeric_expr(ctx, &Expr::LocalGet(*id))
        }
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinaryOp::Add => {
                produces_number(ctx, left, numbers) && produces_number(ctx, right, numbers)
            }
            BinaryOp::UShr => true,
            _ => produces_number(ctx, left, numbers) || produces_number(ctx, right, numbers),
        },
        Expr::Unary { op, operand } => match op {
            UnaryOp::Pos => true,
            UnaryOp::Neg | UnaryOp::BitNot => produces_number(ctx, operand, numbers),
            UnaryOp::Not => false,
        },
        Expr::NumberCoerce(_) => true,
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
            if numeric_callbacks::candidate(ctx, callee, args.len()).is_some() =>
        {
            args.iter().all(|arg| produces_number(ctx, arg, numbers))
        }
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => produces_number(ctx, then_expr, numbers) && produces_number(ctx, else_expr, numbers),
        _ => crate::type_analysis::is_numeric_expr(ctx, expr),
    }
}

/// The admitted locals, or `None` when the loop is not this tier's.
fn match_number_locals(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
) -> Option<(
    Vec<u32>,
    Vec<u32>,
    Vec<numeric_callbacks::Plan>,
    Vec<u32>,
    Vec<u32>,
    Vec<u32>,
)> {
    if !ctx.pending_labels.is_empty() || ctx.try_depth != 0 || ctx.is_async_fn {
        return None;
    }
    let mut facts = LoopFacts::default();
    // The init runs once, before the entry test: its declarations are loop
    // locals, and its writes are covered by the test itself.
    if let Some(Stmt::Let { id, .. }) = init {
        facts.declared.insert(*id);
    }
    let walked = condition.is_none_or(|c| facts.walk_expr(ctx, c))
        && update.is_none_or(|u| facts.walk_expr(ctx, u))
        && facts.walk_stmts(ctx, body);
    if !walked {
        return None;
    }
    let input_numbers: BTreeSet<u32> = if facts.callbacks.is_empty() {
        BTreeSet::new()
    } else {
        facts
            .reads
            .iter()
            .copied()
            .filter(|id| {
                !facts.writes.contains_key(id)
                    && !facts.declared.contains(id)
                    && !facts.callbacks.contains_key(id)
                    && numeric_callbacks::plain_local(ctx, *id)
                    && !crate::type_analysis::is_numeric_expr(ctx, &Expr::LocalGet(*id))
            })
            .collect()
    };
    let mut numbers: BTreeSet<u32> = facts
        .writes
        .keys()
        .copied()
        .filter(|id| {
            !facts.declared.contains(id)
                && ctx.locals.contains_key(id)
                && !ctx.boxed_vars.contains(id)
                && !ctx.closure_captures.contains_key(id)
                && !ctx.repsel_closure_ref_locals.contains(id)
                && !ctx.module_globals.contains_key(id)
                && !ctx.i32_counter_slots.contains_key(id)
                && !ctx.local_slot_reps.contains_key(id)
                && !crate::type_analysis::local_is_number(ctx, *id)
                && !ctx.numeric_accumulator_f64_slots.contains_key(id)
        })
        .collect();
    loop {
        let assumed: BTreeSet<u32> = numbers.union(&input_numbers).copied().collect();
        let rejected: Vec<u32> = numbers
            .iter()
            .copied()
            .filter(|id| {
                !facts.writes[id].iter().all(|write| match write {
                    Some(rhs) => produces_number(ctx, rhs, &assumed),
                    // `x++` on a Number is a Number.
                    None => true,
                })
            })
            .collect();
        if rejected.is_empty() {
            break;
        }
        for id in rejected {
            numbers.remove(&id);
        }
    }
    let assumed: BTreeSet<u32> = numbers.union(&input_numbers).copied().collect();
    if !facts.callbacks.is_empty()
        && !numeric_callbacks::scalar_loop(ctx, init, condition, update, body, &assumed)
    {
        return None;
    }
    for (id, plan) in &facts.callbacks {
        if facts.writes.contains_key(id)
            || facts.declared.contains(id)
            || facts.callback_sites.iter().any(|(called, args)| {
                *called == *id
                    && (args.len() != plan.arity
                        || !args.iter().all(|a| produces_number(ctx, a, &assumed)))
            })
        {
            return None;
        }
    }
    let mut input_numbers = input_numbers;
    let receivers = admit_string_receivers(ctx, &facts, &numbers, &mut input_numbers)?;
    if receivers.is_empty()
        && !numbers
            .iter()
            .any(|id| facts.numeric_consumers.contains(id))
    {
        return None;
    }
    // Entry tests admit only plain IEEE Numbers. A private F64 callback
    // returns that same raw representation; every write must have this
    // producer before argument normalization may disappear from the cycle.
    let raw_callback_locals = numbers
        .iter()
        .copied()
        .filter(|id| {
            facts.writes[id].iter().all(|write| {
                matches!(write,
            Some(Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. })
                if numeric_callbacks::candidate(ctx, callee, args.len()).is_some())
            })
        })
        .collect();
    Some((
        numbers.into_iter().collect(),
        facts.byte_receivers.into_iter().collect(),
        facts.callbacks.into_values().collect(),
        raw_callback_locals,
        input_numbers.into_iter().collect(),
        receivers,
    ))
}

/// Try the tier. `init` has already been lowered by the caller.
pub(super) fn lower(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
) -> Result<bool> {
    if !enabled() {
        return Ok(false);
    }
    let Some((
        numbers,
        byte_receivers,
        callbacks,
        mut raw_callback_locals,
        input_numbers,
        string_receivers,
    )) = match_number_locals(ctx, init, condition, update, body)
    else {
        return Ok(false);
    };
    trace(&format!(
        "admitted {} local(s), {} input(s), {} string receiver(s)",
        numbers.len(),
        input_numbers.len(),
        string_receivers.len()
    ));
    let int_plan = bounded_counter::match_plan(ctx, &numbers, condition, update, body);

    // The induction base: one Number test per admitted local, read through
    // the ordinary `LocalGet` lowering so every storage protocol is honoured.
    let mut all_numbers: Option<String> = None;
    let mut entry_values: Vec<(u32, String)> = Vec::with_capacity(numbers.len());
    for id in numbers.iter().chain(&input_numbers) {
        let value = lower_expr(ctx, &Expr::LocalGet(*id))?;
        entry_values.push((*id, value.clone()));
        let is_number = emit_js_value_is_number(ctx, &value);
        all_numbers = Some(match all_numbers {
            Some(prev) => ctx.block().and(I1, &prev, &is_number),
            None => is_number,
        });
    }
    // STR-RECV admits a loop with string receivers only.
    let mut all_numbers = all_numbers.unwrap_or_else(|| "true".to_string());
    let (capture_ok, callback_admissions) = numeric_callbacks::capture_guard(ctx, &callbacks)?;
    all_numbers = ctx.block().and(I1, &all_numbers, &capture_ok);
    // Reuse B4 admission before publishing numeric byte-result facts. A lying
    // receiver runs the original loop; detach/resize still invalidate storage.
    let mut receiver_proofs = Vec::new();
    for id in byte_receivers {
        if crate::expr::ta_element_read::byte_receiver_is_proven(ctx, &Expr::LocalGet(id)) {
            continue;
        }
        let boxed = lower_expr(ctx, &Expr::LocalGet(id))?;
        let Some(access) = crate::expr::u8_buffer_read::byte_view_param_for(
            ctx,
            &Expr::LocalGet(id),
            &boxed,
            &crate::expr::u8_buffer_read::U8_BRANDS,
            crate::expr::byte_cell::Owners::Unshared,
        ) else {
            return Ok(false);
        };
        all_numbers = ctx.block().and(I1, &all_numbers, &access.valid_i1);
        receiver_proofs.push((id, ctx.snapshot_guarded_proof(&id)));
    }

    let int_guard = if let Some(plan) = &int_plan {
        let guard = super::loops::emit_guarded_i32_bound(
            ctx,
            plan.counter,
            plan.bound,
            perry_hir::CompareOp::Lt,
            update,
            body,
            "for.number_locals",
            Some(plan.extra_increments),
        )
        .expect("bounded Number counter has plain storage");
        let integral = ctx.block().load(I1, &guard.flag_slot);
        all_numbers = ctx.block().and(I1, &all_numbers, &integral);
        Some(guard)
    } else {
        None
    };

    let fast_idx = ctx.new_block("for.number_locals.fast.preheader");
    let slow_idx = ctx.new_cold_block("for.number_locals.slow.preheader");
    let merge_idx = ctx.new_block("for.number_locals.merge");
    let fast_label = ctx.block_label(fast_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    // STR-RECV: `Pristine(String)` and each receiver's arms, once.
    if !string_receivers.is_empty() {
        let patched = crate::builtin_proto::emit_patched_test(
            ctx,
            crate::builtin_proto::BuiltinProto::String,
        );
        let pristine = ctx.block().xor(I1, &patched, "true");
        all_numbers = ctx.block().and(I1, &all_numbers, &pristine);
        for id in &string_receivers {
            let value = lower_expr(ctx, &Expr::LocalGet(*id))?;
            all_numbers = crate::lower_string_method::emit_string_receiver_entry_test(
                ctx,
                &all_numbers,
                &value,
                &slow_label,
            );
        }
    }
    ctx.block().cond_br(&all_numbers, &fast_label, &slow_label);

    ctx.current_block = fast_idx;
    for (id, _) in &receiver_proofs {
        ctx.proven_local_types.insert(
            *id,
            perry_hir::types::Type::Union(vec![
                perry_hir::types::Type::Named("Uint8Array".into()),
                perry_hir::types::Type::Named("Buffer".into()),
            ]),
        );
    }
    let scope_id = ctx.next_loop_proof_scope_id();
    let mut scope_numbers = numbers.clone();
    scope_numbers.extend(input_numbers.iter().copied());
    raw_callback_locals.extend(input_numbers.iter().copied());
    ctx.receiver_descriptors
        .materialize_number_locals(scope_id, &scope_numbers);
    ctx.receiver_descriptors
        .materialize_string_receivers(scope_id, &string_receivers);
    numeric_callbacks::materialize(ctx, scope_id, callback_admissions);
    ctx.receiver_descriptors
        .materialize_raw_callback_locals(scope_id, raw_callback_locals);
    // Inside the clone each admitted local lives in a plain F64 alloca — the
    // packed tiers' unboxed-accumulator redirect (`LocalGet`/`LocalSet` read
    // and write `numeric_accumulator_f64_slots`), so LLVM keeps the value in
    // a register instead of reloading it through the root slot's protocol
    // at every use. A Number carries no heap edge, so the alloca needs no
    // root. The real slot keeps the entry value (a Number) for the clone's
    // duration and is brought up to date on every way out that can observe
    // it: the loop's fall-through/`break` exit below, and every `throw`
    // site (`flush_packed_accumulator_locals`). A `return` leaves the
    // function, and no closure can read these locals (admission rule 3).
    let mut redirected: Vec<(u32, String, String)> = Vec::with_capacity(entry_values.len());
    let int_active = int_plan
        .as_ref()
        .zip(int_guard.as_ref())
        .map(|(plan, guard)| {
            bounded_counter::Active::begin(ctx, plan, guard.counter_i32_slot.clone())
        });
    for (id, value) in &entry_values {
        if int_plan.as_ref().is_some_and(|plan| plan.counter == *id) {
            continue;
        }
        let Some(real_slot) = ctx.locals.get(id).cloned() else {
            continue;
        };
        let alloca = ctx.func.alloca_entry(crate::types::DOUBLE);
        ctx.block().store(crate::types::DOUBLE, value, &alloca);
        ctx.numeric_accumulator_f64_slots
            .insert(*id, alloca.clone());
        redirected.push((*id, alloca, real_slot));
    }
    let int_bound = int_plan
        .as_ref()
        .zip(int_guard.as_ref())
        .map(|(plan, guard)| {
            let bound = ctx.block().load(crate::types::I32, &guard.bound_i32_slot);
            (plan.counter, bound)
        });
    // The slow clone can return a heap value from an erased receiver. Its
    // root alloca must not promote the fast clone's Number-or-undefined
    // result slot to a GC pointer. Keep the existing loop clone, and scope
    // only immutable, uncaptured body-local bindings to its byte proof.
    let mut body_facts = LoopFacts::default();
    body_facts.walk_stmts(ctx, body);
    let mut primitive_results = Vec::new();
    for (id, init) in body_facts.byte_results {
        if ctx.locals.contains_key(&id)
            || ctx.reassigned_locals.contains(&id)
            || ctx.boxed_vars.contains(&id)
            || ctx.closure_captures.contains_key(&id)
            || ctx.repsel_closure_ref_locals.contains(&id)
            || ctx.module_globals.contains_key(&id)
            || ctx.local_slot_reps.contains_key(&id)
            || !crate::expr::ta_element_read::byte_read_is_numeric(ctx, init)
        {
            continue;
        }
        let shadow = ctx.shadow_slot_map.remove(&id);
        // Let publishes the initializer's Number-or-undefined fact after
        // evaluation, through the normal initializer-proof producer.
        let proof = ctx.snapshot_guarded_proof(&id);
        primitive_results.push((id, shadow, proof));
    }
    let preheader = ctx.current_block;
    let clone_start = ctx.func.num_blocks();
    let fast = super::loops::lower_for_after_init_with_i32_bound(
        ctx,
        init,
        condition,
        update,
        body,
        "for.number_locals_fast",
        int_bound,
    );
    let write_back = |ctx: &mut FnCtx<'_>| {
        if let Some(active) = &int_active {
            active.sync(ctx);
        }
        for (_, alloca, real_slot) in &redirected {
            // Same argument as the packed tiers' `finish`: a Number's bits
            // are its NaN-box and carry no heap edge, so no barrier.
            let value = ctx.block().load(crate::types::DOUBLE, alloca);
            ctx.block().store(crate::types::DOUBLE, &value, real_slot);
        }
    };
    if fast.is_ok() {
        if !ctx.block().is_terminated() {
            write_back(ctx);
        }
        // Inside a call-free loop copy the clone also leaves in the middle.
        super::loops::note_private_clone(ctx, preheader, clone_start, write_back);
    }
    for (id, _, _) in &redirected {
        ctx.numeric_accumulator_f64_slots.remove(id);
    }
    if let Some(active) = int_active {
        active.finish(ctx);
    }
    for (id, shadow, proof) in primitive_results {
        // The original clone allocates its own ordinary, rooted result slot.
        ctx.locals.remove(&id);
        if let Some(slot) = shadow {
            ctx.shadow_slot_map.insert(id, slot);
        }
        if let Some(ty) = proof {
            ctx.proven_local_types.insert(id, ty);
        } else {
            ctx.proven_local_types.remove(&id);
        }
    }
    ctx.receiver_descriptors.dematerialize_scope(scope_id);
    for (id, previous) in receiver_proofs {
        if let Some(ty) = previous {
            ctx.proven_local_types.insert(id, ty);
        } else {
            ctx.proven_local_types.remove(&id);
        }
    }
    fast?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = slow_idx;
    lower_for_after_init(ctx, init, condition, update, body, "for.number_locals_slow")?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = merge_idx;
    Ok(true)
}

/// Number admission proves the index, not the receiver. Checked byte reads
/// can still enter a collecting property fallback, so the scanner clone keeps
/// its ordinary armed poll on every back edge.
pub(super) fn has_guarded_byte_index(ctx: &FnCtx<'_>, body: &[Stmt], controls: &[&Expr]) -> bool {
    fn guarded(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
        let index = match expr {
            Expr::Uint8ArrayGet { index, .. } | Expr::BufferIndexGet { index, .. } => index,
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }
                if crate::expr::ta_element_read::receiver_kind(ctx, object) == Some(1) =>
            {
                index
            }
            _ => return false,
        };
        fn uses_guarded_local(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
            let id = match expr {
                Expr::LocalGet(id) | Expr::Update { id, .. } | Expr::LocalSet(id, _) => Some(id),
                _ => None,
            };
            let mut found = id.is_some_and(|id| {
                ctx.numeric_accumulator_f64_slots.contains_key(id)
                    || (ctx.i32_counter_slots.contains_key(id)
                        && ctx.receiver_descriptors.local_is_number_in_scope(*id))
            });
            perry_hir::walker::walk_expr_children(expr, &mut |child| {
                found |= uses_guarded_local(ctx, child);
            });
            found
        }
        uses_guarded_local(ctx, index)
    }
    let mut found = false;
    crate::collectors::for_each_expr_in_stmts(body, &mut |e| found |= guarded(ctx, e));
    fn walk(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
        let mut found = guarded(ctx, expr);
        perry_hir::walker::walk_expr_children(expr, &mut |e| found |= walk(ctx, e));
        found
    }
    found || controls.iter().any(|e| walk(ctx, e))
}

#[cfg(test)]
#[path = "byte_result_tests.rs"]
mod byte_result_tests;
