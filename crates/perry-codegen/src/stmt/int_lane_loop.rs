//! A loop that only computes integers from the characters of a string, cloned
//! with every local in an `i64`.
//!
//! ```ts
//! for (let i = 0; i < s.length; i++) h = (h * 33 + s.charCodeAt(i)) & 0xffffff;
//! ```
//!
//! The loop itself has to bound what it writes: `& 0xffffff` does here. A sum
//! that only grows (`h += s.charCodeAt(i)`) has no such interval, and no copy.
//!
//! Two copies can run beside the ordinary loop. One is for a string that is not
//! ASCII. The other is for an ASCII string, and only made where the ordinary
//! loop is not integer code ([`Plan::ascii`]). It is in the loop above, so an
//! ASCII string goes there.
//!
//! No whole-program fact is used. [`ranges::plan`] reads this one loop and
//! finds, for each local it writes, an interval that one iteration maps into
//! itself. That is a proof on two conditions, both tested once before the loop:
//!
//! * each written local holds an integer of its interval (not `-0`), each
//!   local the loop only reads holds an int32;
//! * each receiver of `charCodeAt` or `length` is a heap string with a
//!   validated payload, `String.prototype` is unmodified, and the bound of the
//!   loop (`c < b`) is at most the length of every receiver.
//!
//! When a test fails, the loop runs in its ordinary lowering. Inside the clone
//! every value is an integer below 2^53, so 64-bit integer arithmetic gives
//! the exact Number, and the low 32 bits are its `ToInt32`. The clone makes no
//! allocation, and its one call, for the rare reads that [`unit_read`] does
//! not do inline, makes none in the JavaScript heap: nothing can move a
//! receiver or replace a method.

mod ranges;
mod unit_read;

use std::cell::RefCell;
use std::collections::BTreeMap;

use anyhow::Result;
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, LogicalOp, Stmt, UnaryOp, UpdateOp};

use crate::expr::{FnCtx, SlotRep, int64_local, lower_expr, with_non_escaping_read};
use crate::lower_string_method::STRING_HEADER_SIZE;
use crate::nanbox::{POINTER_MASK_I64, double_literal};
use crate::types::{DOUBLE, I1, I8, I32, I64};
use ranges::{Bound, Node, Plan, Span};
use unit_read::Place;

/// The value of `id` at the loop's entry. Only its bits are tested, so the
/// read does not mark a string held: `s += x` in front of the next such loop
/// still appends in place.
fn read(ctx: &mut FnCtx<'_>, id: u32) -> Result<String> {
    with_non_escaping_read(ctx, id, |ctx| lower_expr(ctx, &Expr::LocalGet(id)))
}

/// Whether the clone can read `id` once before the loop.
fn readable(ctx: &FnCtx<'_>, id: u32) -> bool {
    (ctx.locals.contains_key(&id)
        || crate::expr::local_rep_is_canonical_i32(ctx, id)
        || int64_local::range(ctx, id).is_some())
        && !ctx.boxed_vars.contains(&id)
        && !ctx.closure_captures.contains_key(&id)
        && !ctx.repsel_closure_ref_locals.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.numeric_accumulator_f64_slots.contains_key(&id)
        && !ctx.elided_arguments.contains_key(&id)
}

/// Whether [`store_back`] can write every value of `span` to `id`.
fn writable(ctx: &FnCtx<'_>, id: u32, span: Span) -> bool {
    readable(ctx, id)
        && match ctx.local_slot_reps.get(&id) {
            Some(SlotRep::I32) => span.fits_i32(),
            Some(SlotRep::U32) => span.lo >= 0 && span.hi <= i64::from(u32::MAX),
            // The facts give the slot every value the program stores.
            Some(SlotRep::I64) => int64_local::range(ctx, id).is_some(),
            Some(_) => false,
            None => !ctx.i32_counter_slots.contains_key(&id) || span.fits_i32(),
        }
}

/// Run `lower`, which lowers a copy of a loop that rarely runs, without
/// integer clones of the loops inside. An outer loop with an int32 counter is
/// lowered twice, so a loop three deep would get four of them. The other loops
/// that are lowered twice do not call this.
pub(super) fn in_rare_copy<T>(ctx: &mut FnCtx<'_>, lower: impl FnOnce(&mut FnCtx<'_>) -> T) -> T {
    let before = std::mem::replace(&mut ctx.in_rare_loop_copy, true);
    let lowered = lower(ctx);
    ctx.in_rare_loop_copy = before;
    lowered
}

fn match_loop(
    ctx: &FnCtx<'_>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
) -> Option<Plan> {
    if ctx.in_rare_loop_copy
        || !ctx.pending_labels.is_empty()
        || ctx.try_depth != 0
        || ctx.is_async_fn
        || ctx.nopoll_stride.is_some()
        || ctx.nopoll_private.is_some()
        || !crate::expr::static_string_lowering_enabled()
    {
        return None;
    }
    let plan = ranges::plan(condition?, update, body)?;
    let ok = plan
        .written
        .iter()
        .all(|(id, span)| writable(ctx, *id, *span))
        && plan.inputs.iter().all(|id| readable(ctx, *id))
        && plan.receivers.iter().all(|id| {
            // `list.length` alone names no string: no entry test would pass.
            readable(ctx, *id)
                && (plan.indexed.contains(id)
                    || matches!(ctx.local_type_hint(id), Some(Type::String)))
        });
    ok.then_some(plan)
}

/// Lower the loop as the integer clone beside `rest`, its ordinary lowering.
/// `false`, with nothing emitted, for a loop that is not such a loop. The
/// loop's init has already run.
pub(super) fn lower(
    ctx: &mut FnCtx<'_>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
    rest: &mut dyn FnMut(&mut FnCtx<'_>) -> Result<()>,
) -> Result<bool> {
    let Some(plan) = match_loop(ctx, condition, update, body) else {
        return Ok(false);
    };
    let slow_idx = ctx.new_block("for.int_lane.slow");
    let fast_idx = ctx.new_block("for.int_lane.preheader");
    let exit_idx = ctx.new_block("for.int_lane.exit");
    let merge_idx = ctx.new_block("for.int_lane.merge");
    let slow_label = ctx.block_label(slow_idx);
    let fast_label = ctx.block_label(fast_idx);
    let exit_label = ctx.block_label(exit_idx);
    let merge_label = ctx.block_label(merge_idx);

    let mut lane = Lane::default();
    let mut ok = "true".to_string();
    let mut entry: Vec<(u32, String)> = Vec::with_capacity(plan.written.len());
    // The strings come first, and among them the one that bounds the loop: a
    // short one is no heap string, and leaves before the other tests.
    if let Bound::Length(owner) = plan.bound {
        emit_receiver(ctx, owner, &mut lane, &mut ok, &slow_label)?;
    }
    for id in &plan.receivers {
        if !lane.strings.contains_key(id) {
            emit_receiver(ctx, *id, &mut lane, &mut ok, &slow_label)?;
        }
    }
    let mut ascii = "true".to_string();
    for id in &plan.indexed {
        ascii = ctx.block().and(I1, &ascii, &lane.strings[id].ascii);
    }
    if !plan.ascii {
        let units_idx = ctx.new_block("for.int_lane.not_ascii");
        let units_label = ctx.block_label(units_idx);
        ctx.block().cond_br(&ascii, &slow_label, &units_label);
        ctx.current_block = units_idx;
    }
    for (id, span) in &plan.written {
        let value = emit_entry_integer(ctx, *id, *span, &mut ok)?;
        entry.push((*id, value));
    }
    for id in &plan.inputs {
        let value = emit_entry_integer(ctx, *id, Span::I32, &mut ok)?;
        lane.inputs.insert(*id, value);
    }
    let patched =
        crate::builtin_proto::emit_patched_test(ctx, crate::builtin_proto::BuiltinProto::String);
    let pristine = ctx.block().xor(I1, &patched, "true");
    ok = ctx.block().and(I1, &ok, &pristine);
    // `c < bound` then puts every index inside every receiver.
    let bound = match plan.bound {
        Bound::Length(owner) => lane.strings[&owner].length.clone(),
        Bound::Local(local) => lane.inputs[&local].clone(),
        Bound::Literal(n) => n.to_string(),
    };
    for id in &plan.indexed {
        if matches!(plan.bound, Bound::Length(owner) if owner == *id) {
            continue;
        }
        let length = lane.strings[id].length.clone();
        let inside = ctx.block().icmp_sle(I64, &bound, &length);
        ok = ctx.block().and(I1, &ok, &inside);
    }
    ctx.block().cond_br(&ok, &fast_label, &slow_label);

    ctx.current_block = fast_idx;
    for (id, value) in &entry {
        let slot = ctx.func.alloca_entry(I64);
        ctx.block().store(I64, value, &slot);
        lane.slots.insert(*id, slot);
    }
    let parts = (condition.expect("matched"), update, body);
    if plan.ascii {
        // The runtime's call in the loop of an ASCII string, even one that
        // never runs, keeps that loop out of its tightest form.
        let ascii_idx = ctx.new_block("for.int_lane.ascii");
        let units_idx = ctx.new_block("for.int_lane.units");
        let ascii_label = ctx.block_label(ascii_idx);
        let units_label = ctx.block_label(units_idx);
        ctx.block().cond_br(&ascii, &ascii_label, &units_label);
        ctx.current_block = ascii_idx;
        lane.run(ctx, "for.int_lane", parts, &exit_label);
        ctx.current_block = units_idx;
    }
    let start = ctx.block().load(I64, &lane.slots[&plan.counter]);
    for id in &plan.indexed {
        let place = unit_read::place_of_start(ctx, &lane.strings[id], &start, &bound);
        lane.places.insert(*id, (place, RefCell::default()));
    }
    // Each read of a unit keeps its own place in the string. The reads are
    // known when the loop is lowered, so the block in front of it that fills
    // the places is completed last.
    let start_idx = ctx.current_block;
    let loop_idx = ctx.new_block("for.int_lane.unit.start");
    let loop_label = ctx.block_label(loop_idx);
    ctx.current_block = loop_idx;
    lane.run(ctx, "for.int_lane.unit", parts, &exit_label);
    ctx.current_block = start_idx;
    for (start, reads) in lane.places.values() {
        for slots in reads.borrow().iter() {
            ctx.block().store(I64, &start.unit, &slots.unit);
            ctx.block().store(I64, &start.byte, &slots.byte);
        }
    }
    ctx.block().br(&loop_label);

    ctx.current_block = exit_idx;
    for (id, _) in &plan.written {
        let value = ctx.block().load(I64, &lane.slots[id]);
        store_back(ctx, *id, &value);
    }
    ctx.block().br(&merge_label);

    ctx.current_block = slow_idx;
    rest(ctx)?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }
    ctx.current_block = merge_idx;
    Ok(true)
}

/// Test that the local `id` is a heap string with a validated payload, and
/// keep what the clone reads of it. Continues in a new block that a heap
/// string alone reaches, and only if `ok` held.
fn emit_receiver(
    ctx: &mut FnCtx<'_>,
    id: u32,
    lane: &mut Lane,
    ok: &mut String,
    slow_label: &str,
) -> Result<()> {
    let value = read(ctx, id)?;
    let (ascii, validated) =
        crate::lower_string_method::emit_heap_string_entry_test(ctx, ok, &value, slow_label);
    let blk = ctx.block();
    *ok = validated;
    let bits = blk.bitcast_double_to_i64(&value);
    let handle = blk.and(I64, &bits, POINTER_MASK_I64);
    let header = blk.inttoptr(I64, &handle);
    let units = blk.load(I32, &header);
    let length = blk.zext(I32, &units, I64);
    let bytes = blk.gep_inbounds(I8, &header, &[(I64, STRING_HEADER_SIZE)]);
    let text = Text {
        handle,
        bytes,
        length,
        ascii,
    };
    lane.strings.insert(id, text);
    Ok(())
}

/// The value of `id` as an `i64`. `ok` is false unless the local holds an
/// integer of `span`; `-0`, a fraction, NaN and every other JavaScript value
/// (a NaN pattern) are not.
fn emit_entry_integer(ctx: &mut FnCtx<'_>, id: u32, span: Span, ok: &mut String) -> Result<String> {
    let value = read(ctx, id)?;
    let blk = ctx.block();
    let above = blk.fcmp("oge", &value, &double_literal(span.lo as f64));
    let below = blk.fcmp("ole", &value, &double_literal(span.hi as f64));
    let inside = blk.and(I1, &above, &below);
    // The conversion of a value outside i64 is poison.
    let safe = blk.select(I1, &inside, DOUBLE, &value, "0.0");
    let integer = blk.fptosi(DOUBLE, &safe, I64);
    let back = blk.sitofp(I64, &integer, DOUBLE);
    let bits = blk.bitcast_double_to_i64(&value);
    let back_bits = blk.bitcast_double_to_i64(&back);
    let exact = blk.icmp_eq(I64, &bits, &back_bits);
    let good = blk.and(I1, &inside, &exact);
    *ok = blk.and(I1, ok, &good);
    Ok(integer)
}

/// Store the integer `value` in every slot the local has ([`writable`]).
fn store_back(ctx: &mut FnCtx<'_>, id: u32, value: &str) {
    if int64_local::store_int(ctx, id, I64, value) {
        return;
    }
    if let Some(slot) = ctx.i32_counter_slots.get(&id).cloned() {
        let low = ctx.block().trunc(I64, value, I32);
        ctx.block().store(I32, &low, &slot);
    }
    if !ctx.local_slot_reps.contains_key(&id) {
        let slot = ctx.locals[&id].clone();
        let number = ctx.block().sitofp(I64, value, DOUBLE);
        // GC_STORE_AUDIT(STACK): a Number has no heap edge.
        crate::expr::int_or_miss::store_number(ctx, id, &number, &slot);
    }
}

/// A receiver of the clone.
struct Text {
    handle: String,
    /// The address of the payload.
    bytes: String,
    /// The length in UTF-16 code units.
    length: String,
    /// Whether the payload is ASCII, an `i1`: byte `i` is then unit `i`.
    ascii: String,
}

/// Where the clone keeps its values.
#[derive(Default)]
struct Lane {
    /// Written locals: an `i64` alloca each.
    slots: BTreeMap<u32, String>,
    /// Locals the loop only reads: their value.
    inputs: BTreeMap<u32, String>,
    strings: BTreeMap<u32, Text>,
    /// In the loop for strings that are not all ASCII, for each receiver of
    /// `charCodeAt`: the place where the loop begins, and the slots of the places
    /// of the reads lowered so far ([`unit_read`]). Empty in the other loop.
    places: BTreeMap<u32, (Place, RefCell<Vec<Place>>)>,
}

impl Lane {
    /// The loop itself, from the current block to `exit`.
    fn run(
        &self,
        ctx: &mut FnCtx<'_>,
        name: &str,
        (condition, update, body): (&Expr, Option<&Expr>, &[Stmt]),
        exit: &str,
    ) {
        let cond_idx = ctx.new_block(&format!("{name}.cond"));
        let body_idx = ctx.new_block(&format!("{name}.body"));
        let cond_label = ctx.block_label(cond_idx);
        let body_label = ctx.block_label(body_idx);
        ctx.block().br(&cond_label);
        ctx.current_block = cond_idx;
        let more = self.test(ctx, condition);
        ctx.block().cond_br(&more, &body_label, exit);
        ctx.current_block = body_idx;
        self.stmts(ctx, body);
        if let Some(update) = update {
            self.value(ctx, update);
        }
        ctx.block().br(&cond_label);
    }

    fn local(&self, ctx: &mut FnCtx<'_>, id: u32) -> String {
        match self.slots.get(&id) {
            Some(slot) => ctx.block().load(I64, slot),
            None => self.inputs[&id].clone(),
        }
    }

    fn stmts(&self, ctx: &mut FnCtx<'_>, stmts: &[Stmt]) {
        for stmt in stmts {
            match stmt {
                Stmt::Expr(e) => {
                    self.value(ctx, e);
                }
                Stmt::If {
                    condition,
                    then_branch,
                    else_branch,
                } => {
                    let test = self.test(ctx, condition);
                    let then_idx = ctx.new_block("for.int_lane.then");
                    let else_idx = ctx.new_block("for.int_lane.else");
                    let done_idx = ctx.new_block("for.int_lane.endif");
                    let then_label = ctx.block_label(then_idx);
                    let else_label = ctx.block_label(else_idx);
                    let done_label = ctx.block_label(done_idx);
                    ctx.block().cond_br(&test, &then_label, &else_label);
                    ctx.current_block = then_idx;
                    self.stmts(ctx, then_branch);
                    ctx.block().br(&done_label);
                    ctx.current_block = else_idx;
                    self.stmts(ctx, else_branch.as_deref().unwrap_or(&[]));
                    ctx.block().br(&done_label);
                    ctx.current_block = done_idx;
                }
                _ => unreachable!("ranges::plan admits no other statement"),
            }
        }
    }

    /// A test without a side effect, so `&&` and `||` need no branch.
    fn test(&self, ctx: &mut FnCtx<'_>, e: &Expr) -> String {
        match e {
            Expr::Compare {
                op, left, right, ..
            } => {
                let l = self.value(ctx, left);
                let r = self.value(ctx, right);
                let blk = ctx.block();
                match op {
                    CompareOp::Eq | CompareOp::LooseEq => blk.icmp_eq(I64, &l, &r),
                    CompareOp::Ne | CompareOp::LooseNe => blk.icmp_ne(I64, &l, &r),
                    CompareOp::Lt => blk.icmp_slt(I64, &l, &r),
                    CompareOp::Le => blk.icmp_sle(I64, &l, &r),
                    CompareOp::Gt => blk.icmp_sgt(I64, &l, &r),
                    CompareOp::Ge => blk.icmp_sge(I64, &l, &r),
                }
            }
            Expr::Logical {
                op, left, right, ..
            } => {
                let l = self.test(ctx, left);
                let r = self.test(ctx, right);
                match op {
                    LogicalOp::Or => ctx.block().or(I1, &l, &r),
                    LogicalOp::And => ctx.block().and(I1, &l, &r),
                    LogicalOp::Coalesce => unreachable!("ranges::plan admits no `??`"),
                }
            }
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
            } => {
                let v = self.test(ctx, operand);
                ctx.block().xor(I1, &v, "true")
            }
            _ => unreachable!("ranges::plan admits no other test"),
        }
    }

    /// The code unit at `index`, which is inside the string.
    fn char_code(&self, ctx: &mut FnCtx<'_>, receiver: u32, index: &str) -> String {
        let text = &self.strings[&receiver];
        match self.places.get(&receiver) {
            Some((_, places)) => unit_read::unit_at_place(ctx, text, index, places),
            None => {
                let blk = ctx.block();
                let at = blk.gep_inbounds(I8, &text.bytes, &[(I64, index)]);
                let byte = blk.load(I8, &at);
                blk.zext(I8, &byte, I64)
            }
        }
    }

    fn value(&self, ctx: &mut FnCtx<'_>, e: &Expr) -> String {
        match ranges::node(e).expect("ranges::plan admits no other expression") {
            Node::CharCode { receiver, index } => {
                let index = self.value(ctx, index);
                self.char_code(ctx, receiver, &index)
            }
            Node::Length(receiver) => self.strings[&receiver].length.clone(),
            Node::Literal(n) => n.to_string(),
            Node::Read(id) => self.local(ctx, id),
            Node::Write(id, value) => {
                let v = self.value(ctx, value);
                ctx.block().store(I64, &v, &self.slots[&id]);
                v
            }
            Node::Step { id, op, prefix } => {
                let old = self.local(ctx, id);
                let blk = ctx.block();
                let new = match op {
                    UpdateOp::Increment => blk.add(I64, &old, "1"),
                    UpdateOp::Decrement => blk.sub(I64, &old, "1"),
                };
                blk.store(I64, &new, &self.slots[&id]);
                if prefix { new } else { old }
            }
            Node::Sequence(items) => {
                let mut last = String::new();
                for item in items {
                    last = self.value(ctx, item);
                }
                last
            }
            Node::BitNot(operand) => {
                let v = self.value(ctx, operand);
                let blk = ctx.block();
                let low = blk.trunc(I64, &v, I32);
                let flipped = blk.xor(I32, &low, "-1");
                blk.sext(I32, &flipped, I64)
            }
            Node::Imul(left, right) => {
                let l = self.value(ctx, left);
                let r = self.value(ctx, right);
                let blk = ctx.block();
                let l = blk.trunc(I64, &l, I32);
                let r = blk.trunc(I64, &r, I32);
                let product = blk.mul(I32, &l, &r);
                blk.sext(I32, &product, I64)
            }
            Node::Binary(op, left, right) => {
                let l = self.value(ctx, left);
                let r = self.value(ctx, right);
                binary(ctx, op, &l, &r)
            }
        }
    }
}

fn binary(ctx: &mut FnCtx<'_>, op: BinaryOp, l: &str, r: &str) -> String {
    let blk = ctx.block();
    match op {
        BinaryOp::Add => return blk.add(I64, l, r),
        BinaryOp::Sub => return blk.sub(I64, l, r),
        BinaryOp::Mul => return blk.mul(I64, l, r),
        _ => {}
    }
    let l = blk.trunc(I64, l, I32);
    let r = blk.trunc(I64, r, I32);
    let bits = match op {
        BinaryOp::BitAnd => blk.and(I32, &l, &r),
        BinaryOp::BitOr => blk.or(I32, &l, &r),
        BinaryOp::BitXor => blk.xor(I32, &l, &r),
        _ => {
            let count = blk.and(I32, &r, "31");
            match op {
                BinaryOp::Shl => blk.shl(I32, &l, &count),
                BinaryOp::Shr => blk.ashr(I32, &l, &count),
                BinaryOp::UShr => {
                    let v = blk.lshr(I32, &l, &count);
                    return blk.zext(I32, &v, I64);
                }
                _ => unreachable!("ranges::plan admits no other operator"),
            }
        }
    };
    blk.sext(I32, &bits, I64)
}
