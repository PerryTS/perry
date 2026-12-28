//! Inline entry, step, and end of a fused for-of record over a `Map` or a `Set`
//! itself. A loop over what `entries()`, `keys()` or `values()` returned steps
//! in [`crate::view_record`].
//!
//! The record holds the collection; the loop's own counter is the raw cursor.
//! What the record walks and the compaction epoch it counts from live in plain
//! `i32` slots ([`Slots`]). A step whose cursor names a live entry reads it
//! inline, and a cursor past `used` ends the loop inline; holes and compactions
//! fall back to the record's runtime dispatcher.
//!
//! For a loop over the entries of a `Map` whose head only destructures the pair
//! (`for (const [k, v] of m)`), no pair Array is allocated: the step stores key
//! and value into the record's rooted `value` and `index` words, and
//! `array_pattern` reads them directly.

use anyhow::Result;
use perry_abi::ObjectMeta;
use perry_hir::{Expr, Stmt};

use crate::array_record_stack::Record;
use crate::expr::FnCtx;
use crate::nanbox::{POINTER_MASK_I64, POINTER_TAG_TOP16_I64, TAG_FALSE_I64, TAG_HOLE_I64};
use crate::types::{DOUBLE, I1, I8, I32, I64};
use crate::view_record::{View, ViewSlots};

/// LP64 header offsets read by inline steps (`epoch` is always `used + 4`).
pub(crate) struct Layout {
    stem: &'static str,
    used: &'static str,
    metadata: &'static str,
    entry_shift: &'static str,
    /// Where an entry holds its value, when that is not its key.
    pub(crate) value_offset: Option<&'static str>,
}

const BUFFER_OFFSET: &str = "8";
const GC_TYPE_MAP: &str = "8";
const GC_TYPE_SET: &str = "12";
/// Clears the single bit distinguishing `GC_TYPE_MAP` (8) and `GC_TYPE_SET` (12).
const SAME_TYPE_BITS: &str = "-5";

pub(crate) const MAP: Layout = Layout {
    stem: "map",
    used: "32",
    metadata: "24",
    entry_shift: "4",
    value_offset: Some("8"),
};
pub(crate) const SET: Layout = Layout {
    stem: "set",
    used: "24",
    metadata: "16",
    entry_shift: "3",
    value_offset: None,
};

/// Plain `i32` stack slots for a fused record that may walk a collection.
#[derive(Clone)]
pub(crate) struct Slots {
    pub(crate) kind: String,
    epoch: String,
    /// The head of the loop takes entries apart, so the record's words keep the
    /// last key and value until the loop releases its source.
    pub(crate) holds_entry: bool,
    /// `Some`: the loop's source is a call of `entries()`, `keys()` or
    /// `values()`, and `kind` tells only an array from the protocol.
    view: Option<ViewSlots>,
}

pub(crate) const KIND_ARRAY: &str = "0";
const KIND_MAP: &str = "1";
const KIND_SET: &str = "2";
pub(crate) const KIND_ITERATOR: &str = "3";

impl Slots {
    /// `None` on ILP32 targets (header offsets above are LP64).
    pub(crate) fn new(ctx: &mut FnCtx<'_>, view: Option<View>) -> Option<Self> {
        if crate::codegen::helpers::ilp32_target() {
            return None;
        }
        let mut slot = || {
            let slot = ctx.func.alloca_entry(I32);
            ctx.func.entry_allocas_push_store(I32, "0", &slot);
            slot
        };
        Some(Slots {
            kind: slot(),
            epoch: slot(),
            holds_entry: false,
            view: view.map(|view| ViewSlots {
                view,
                is_builtin: slot(),
                has_pair: slot(),
            }),
        })
    }

    pub(crate) fn of_view(&self) -> bool {
        self.view.is_some()
    }

    pub(crate) fn walks_an_iterator(&self, ctx: &mut FnCtx<'_>) -> String {
        let kind = ctx.block().load(I32, &self.kind);
        ctx.block().icmp_eq(I32, &kind, KIND_ITERATOR)
    }
}

/// Active collection loop state tracked while lowering a fused `for` loop.
pub(crate) struct CollectionLoop {
    mode: u32,
    /// `i1`: the loop steps inline in protocol mode.
    walks: String,
    has_pair: PairTest,
    head: Option<PairHead>,
}

/// Whether the current step left an entry in the record's words.
#[derive(Clone)]
enum PairTest {
    /// `i1`: every step does, or none.
    PerLoop(String),
    /// The `i32` slot that each step sets.
    PerStep(String),
}

struct PairHead {
    source: u32,
    record: Record,
    lowered: bool,
}

/// The entry an array pattern may bind in place of its source's elements.
pub(crate) struct Entry {
    pub is_pair: String,
    pub key_word: String,
    pub value_word: String,
    record: Record,
}

/// The local that the array pattern at the head of `body` destructures, when
/// that pattern is the only reader of the step's value.
fn pair_source(ctx: &FnCtx<'_>, output: u32, body: &[Stmt]) -> Option<u32> {
    let mut names = Vec::new();
    let mut source = output;
    let pattern = body.iter().skip(2).position(|stmt| match stmt {
        Stmt::Let {
            id,
            init: Some(Expr::LocalGet(from)),
            mutable: false,
            ..
        } if *from == source => {
            names.push(*id);
            source = *id;
            false
        }
        _ => true,
    })?;
    if !crate::stmt::binds_elements_directly(ctx, &body[pattern + 2..], source) {
        return None;
    }
    names.pop();
    let mut reads = Vec::new();
    let mut visited = Default::default();
    for stmt in body {
        perry_hir::collect_local_refs_stmt(stmt, &mut reads, &mut visited);
    }
    let read_once = |name: &u32| reads.iter().filter(|read| *read == name).count() == 1;
    names
        .iter()
        .all(|name| read_once(name) && crate::stmt::is_private(ctx, *name))
        .then_some(source)
}

/// Inspect the record of `condition` before lowering its `for` loop.
pub(crate) fn begin(
    ctx: &mut FnCtx<'_>,
    condition: Option<&Expr>,
    body: &[Stmt],
) -> Result<Option<CollectionLoop>> {
    let r = crate::array_record_stack::fused_record(ctx, condition);
    let Some((r, slots)) = r.and_then(|r| r.collection.clone().map(|slots| (r, slots))) else {
        return Ok(ctx.collection_loop.take());
    };
    let blk = ctx.block();
    let (walks, has_pair) = match &slots.view {
        Some(view) => {
            let is_builtin = blk.load(I32, &view.is_builtin);
            let walks = blk.icmp_ne(I32, &is_builtin, "0");
            (walks, PairTest::PerStep(view.has_pair.clone()))
        }
        None => {
            let kind = blk.load(I32, &slots.kind);
            let walks = blk.icmp_ne(I32, &kind, KIND_ITERATOR);
            let is_map = blk.icmp_eq(I32, &kind, KIND_MAP);
            (walks, PairTest::PerLoop(is_map))
        }
    };
    let yields_pairs = slots
        .view
        .as_ref()
        .is_none_or(|of| of.view == View::Entries);
    let head = yields_pairs
        .then(|| pair_source(ctx, r.value, body))
        .flatten()
        .map(|source| PairHead {
            source,
            record: r.clone(),
            lowered: false,
        });
    crate::array_record_stack::mark_entry_holder(ctx, &r, head.is_some());
    Ok(ctx.collection_loop.replace(CollectionLoop {
        mode: r.mode,
        walks,
        has_pair,
        head,
    }))
}

/// Inline entry for a `Map` or `Set` with no own key or custom prototype.
/// Falls back to `enter` for arrays, subclasses, objects with own keys, and
/// arbitrary iterables.
pub(crate) fn lower_entry(
    ctx: &mut FnCtx<'_>,
    r: &Record,
    slots: &Slots,
    value: &str,
    enter: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> (String, String) {
    if let Some(view) = &slots.view {
        return crate::view_record::lower_entry(ctx, slots, view, enter);
    }
    let cell_idx = ctx.new_block("collection.entry.cell");
    let meta_idx = ctx.new_block("collection.entry.meta");
    let owned_idx = ctx.new_block("collection.entry.owned");
    let plain_idx = ctx.new_block("collection.entry.plain");
    let call_idx = ctx.new_block("collection.entry.call");
    let word_idx = ctx.new_block("collection.entry.word");
    let backing_idx = ctx.new_block("collection.entry.backing");
    let done_idx = ctx.new_block("collection.entry.done");
    let (cell_label, meta_label, owned_label, plain_label) = (
        ctx.block_label(cell_idx),
        ctx.block_label(meta_idx),
        ctx.block_label(owned_idx),
        ctx.block_label(plain_idx),
    );
    let (call_label, word_label, backing_label, done_label) = (
        ctx.block_label(call_idx),
        ctx.block_label(word_idx),
        ctx.block_label(backing_idx),
        ctx.block_label(done_idx),
    );

    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(value);
    let handle = blk.and(I64, &bits, POINTER_MASK_I64);
    let top16 = blk.lshr(I64, &bits, "48");
    let is_pointer = blk.icmp_eq(I64, &top16, POINTER_TAG_TOP16_I64);
    let above_band = blk.icmp_ugt(
        I64,
        &handle,
        crate::expr::receiver_range::HANDLE_BAND_TOP_LITERAL,
    );
    let has_header = blk.and(I1, &is_pointer, &above_band);
    blk.cond_br(&has_header, &cell_label, &call_label);

    ctx.current_block = cell_idx;
    let obj_type = cell_type(ctx, &handle);
    let blk = ctx.block();
    let same_bits = blk.and(I8, &obj_type, SAME_TYPE_BITS);
    let is_collection = blk.icmp_eq(I8, &same_bits, GC_TYPE_MAP);
    blk.cond_br(&is_collection, &meta_label, &call_label);

    ctx.current_block = meta_idx;
    let blk = ctx.block();
    let is_map = blk.icmp_eq(I8, &obj_type, GC_TYPE_MAP);
    let kind = blk.select(I1, &is_map, I32, KIND_MAP, KIND_SET);
    let offset = blk.select(I1, &is_map, I64, MAP.metadata, SET.metadata);
    let meta_addr = blk.add(I64, &handle, &offset);
    let meta_ptr = blk.inttoptr(I64, &meta_addr);
    let meta = blk.load(I64, &meta_ptr);
    let has_none = blk.icmp_eq(I64, &meta, "0");
    blk.cond_br(&has_none, &plain_label, &owned_label);

    ctx.current_block = owned_idx;
    let blk = ctx.block();
    let mut word = |offset: usize| {
        let addr = blk.add(I64, &meta, &offset.to_string());
        let ptr = blk.inttoptr(I64, &addr);
        blk.load(I64, &ptr)
    };
    let prototype = word(std::mem::offset_of!(ObjectMeta, prototype));
    let expando = word(std::mem::offset_of!(ObjectMeta, expando));
    let owned = blk.or(I64, &prototype, &expando);
    let is_plain = blk.icmp_eq(I64, &owned, "0");
    blk.cond_br(&is_plain, &plain_label, &call_label);

    ctx.current_block = plain_idx;
    ctx.block().store_volatile(DOUBLE, "0.0", &r.fields[1]);
    ctx.block().store_volatile(DOUBLE, "0.0", &r.fields[3]);
    ctx.block().br(&done_label);

    ctx.current_block = call_idx;
    let called = enter(ctx);
    let blk = ctx.block();
    let bit = blk.and(I32, &called, "1");
    let protocol = blk.icmp_ne(I32, &bit, "0");
    let called_kind = blk.select(I1, &protocol, I32, KIND_ITERATOR, KIND_ARRAY);
    let call_pred = blk.label.clone();
    blk.cond_br(&protocol, &word_label, &done_label);

    ctx.current_block = word_idx;
    let next = ctx.block().load_volatile(DOUBLE, &r.fields[1]);
    let is_cursor = ctx.block().fcmp("oeq", &next, "0.0");
    ctx.block().cond_br(&is_cursor, &backing_label, &done_label);

    ctx.current_block = backing_idx;
    let backing = payload(ctx, r);
    let obj_type = cell_type(ctx, &backing);
    let blk = ctx.block();
    let is_map = blk.icmp_eq(I8, &obj_type, GC_TYPE_MAP);
    let is_set = blk.icmp_eq(I8, &obj_type, GC_TYPE_SET);
    let other = blk.select(I1, &is_set, I32, KIND_SET, KIND_ITERATOR);
    let backing_kind = blk.select(I1, &is_map, I32, KIND_MAP, &other);
    blk.br(&done_label);

    ctx.current_block = done_idx;
    let blk = ctx.block();
    let verdict = blk.phi(
        I32,
        &[
            ("1", &plain_label),
            (&called, &call_pred),
            (&called, &word_label),
            (&called, &backing_label),
        ],
    );
    let kind = blk.phi(
        I32,
        &[
            (&kind, &plain_label),
            (&called_kind, &call_pred),
            (KIND_ITERATOR, &word_label),
            (&backing_kind, &backing_label),
        ],
    );
    blk.store(I32, &kind, &slots.kind);
    blk.store(I32, "0", &slots.epoch);
    (verdict, kind)
}

fn cell_type(ctx: &mut FnCtx<'_>, handle: &str) -> String {
    let blk = ctx.block();
    let type_addr = blk.sub(I64, handle, "8");
    let type_ptr = blk.inttoptr(I64, &type_addr);
    blk.load(I8, &type_ptr)
}

/// Restore the enclosing loop state after lowering a `for` loop.
pub(crate) fn end(ctx: &mut FnCtx<'_>, outer: Option<CollectionLoop>) -> Result<()> {
    let ended = std::mem::replace(&mut ctx.collection_loop, outer);
    let Some(head) = ended.and_then(|l| l.head) else {
        return Ok(());
    };
    if !head.lowered {
        anyhow::bail!("the head of a for-of over collection entries was not lowered as a pattern");
    }
    Ok(())
}

/// Claim the unpaired entry for an array pattern destructuring `source`.
pub(crate) fn take_entry(ctx: &mut FnCtx<'_>, source: u32) -> Option<Entry> {
    let of = ctx.collection_loop.as_mut()?;
    let head = of.head.as_mut().filter(|head| head.source == source)?;
    head.lowered = true;
    let record = head.record.clone();
    let is_pair = match of.has_pair.clone() {
        PairTest::PerLoop(is_pair) => is_pair,
        PairTest::PerStep(slot) => {
            let has_pair = ctx.block().load(I32, &slot);
            ctx.block().icmp_ne(I32, &has_pair, "0")
        }
    };
    Some(Entry {
        is_pair,
        key_word: record.fields[5].clone(),
        value_word: record.fields[2].clone(),
        record,
    })
}

/// Materialize `[key, value]` for a pattern that fell back to statement-by-statement lowering.
pub(crate) fn pair_entry(ctx: &mut FnCtx<'_>, source: u32) -> Result<()> {
    let Some(entry) = take_entry(ctx, source) else {
        return Ok(());
    };
    let pair_idx = ctx.new_block("collection.pair");
    let paired_idx = ctx.new_block("collection.paired");
    let pair_label = ctx.block_label(pair_idx);
    let paired_label = ctx.block_label(paired_idx);
    ctx.block()
        .cond_br(&entry.is_pair, &pair_label, &paired_label);
    ctx.current_block = pair_idx;
    let pair = crate::array_record_stack::dispatch(ctx, &entry.record, perry_abi::RECORD_OP_PAIR);
    crate::expr::invalidate_local_write_facts(ctx, source);
    crate::expr::bind_lowered_value_to_local(ctx, source, &pair, &Expr::LocalGet(source))?;
    ctx.block().br(&paired_label);
    ctx.current_block = paired_idx;
    Ok(())
}

pub(crate) fn payload(ctx: &mut FnCtx<'_>, r: &Record) -> String {
    let blk = ctx.block();
    let payload = blk.load_volatile(DOUBLE, &r.fields[0]);
    let bits = blk.bitcast_double_to_i64(&payload);
    blk.and(I64, &bits, POINTER_MASK_I64)
}

pub(crate) struct StepEdge {
    pub value: String,
    pub ready: &'static str,
    pub pred: String,
}

/// Inline step for a record in protocol mode. Branches to `cold` for generic
/// iterators and `merge` for collection entries or exhaustion.
pub(crate) fn lower_step(
    ctx: &mut FnCtx<'_>,
    r: &Record,
    (counter, index): (u32, &str),
    cold: &str,
    merge: &str,
) -> Result<Vec<StepEdge>> {
    let of = ctx.collection_loop.as_ref().filter(|of| of.mode == r.mode);
    let (Some(of), Some(slots)) = (of, &r.collection) else {
        ctx.block().br(cold);
        return Ok(Vec::new());
    };
    let (walks, has_pair, unpaired) = (of.walks.clone(), of.has_pair.clone(), of.head.is_some());
    if let Some(view) = &slots.view {
        let edges = crate::view_record::lower_step(ctx, r, view, &walks, unpaired, cold, merge);
        return Ok(edges);
    }
    let PairTest::PerLoop(is_map) = has_pair else {
        anyhow::bail!("a loop over a collection itself has one kind of entry");
    };
    let step_idx = ctx.new_block("collection.step");
    let slow_idx = ctx.new_cold_block("collection.slow");
    let resumed_idx = ctx.new_cold_block("collection.resumed");
    let end_idx = ctx.new_block("collection.end");
    let (step_label, slow_label, resumed_label, end_label) = (
        ctx.block_label(step_idx),
        ctx.block_label(slow_idx),
        ctx.block_label(resumed_idx),
        ctx.block_label(end_idx),
    );
    // The pair of an entry is made by the dispatcher.
    let map_idx = unpaired.then(|| ctx.new_block("collection.map"));
    let set_idx = ctx.new_block("collection.set");
    let map_label = map_idx.map_or_else(|| slow_label.clone(), |idx| ctx.block_label(idx));
    let set_label = ctx.block_label(set_idx);
    ctx.block().cond_br(&walks, &step_label, cold);

    ctx.current_block = step_idx;
    let handle = payload(ctx, r);
    let blk = ctx.block();
    let cursor = blk.fptoui(DOUBLE, index, I32);
    let epoch = blk.load(I32, &slots.epoch);
    blk.cond_br(&is_map, &map_label, &set_label);
    let at = Position {
        handle: &handle,
        cursor: &cursor,
        epoch: &epoch,
        end: &end_label,
        slow: &slow_label,
    };

    let mut steps = Vec::new();
    ctx.current_block = set_idx;
    let (element, _) = live_entry(ctx, &SET, &at);
    steps.push(StepEdge {
        value: element,
        ready: "true",
        pred: ctx.block().label.clone(),
    });
    ctx.block().br(merge);

    if let Some(map_idx) = map_idx {
        ctx.current_block = map_idx;
        let (key, address) = live_entry(ctx, &MAP, &at);
        let value = load_at(ctx, &address, "8");
        let blk = ctx.block();
        blk.store_volatile(DOUBLE, &key, &r.fields[5]);
        blk.store_volatile(DOUBLE, &value, &r.fields[2]);
        steps.push(StepEdge {
            value: undefined(),
            ready: "true",
            pred: ctx.block().label.clone(),
        });
        ctx.block().br(merge);
    }

    ctx.current_block = slow_idx;
    let blk = ctx.block();
    let epoch_f64 = blk.uitofp(I32, &epoch, DOUBLE);
    blk.store_volatile(DOUBLE, index, &r.fields[1]);
    blk.store_volatile(DOUBLE, &epoch_f64, &r.fields[3]);
    let op = if unpaired {
        perry_abi::RECORD_OP_NEXT_UNPAIRED
    } else {
        perry_abi::RECORD_OP_NEXT
    };
    let done = crate::array_record_stack::dispatch(ctx, r, op);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(&done);
    let ready = blk.icmp_eq(I64, &bits, TAG_FALSE_I64);
    blk.cond_br(&ready, &resumed_label, &end_label);

    ctx.current_block = resumed_idx;
    let blk = ctx.block();
    let word = blk.load_volatile(DOUBLE, &r.fields[3]);
    let new_epoch = blk.fptoui(DOUBLE, &word, I32);
    blk.store(I32, &new_epoch, &slots.epoch);
    let word = blk.load_volatile(DOUBLE, &r.fields[1]);
    let next_cursor = blk.fptoui(DOUBLE, &word, I32);
    let at_idx = blk.sub(I32, &next_cursor, "1");
    let new_index = blk.uitofp(I32, &at_idx, DOUBLE);
    crate::expr::invalidate_local_write_facts(ctx, counter);
    crate::expr::bind_lowered_value_to_local(ctx, counter, &new_index, &Expr::LocalGet(counter))?;
    let blk = ctx.block();
    let mut value = blk.load_volatile(DOUBLE, &r.fields[5]);
    let absent = undefined();
    let mut kept = absent.clone();
    if unpaired {
        kept = blk.select(I1, &is_map, DOUBLE, &value, &absent);
        value = blk.select(I1, &is_map, DOUBLE, &absent, &value);
    }
    blk.store_volatile(DOUBLE, &kept, &r.fields[5]);
    steps.push(StepEdge {
        value,
        ready: "true",
        pred: blk.label.clone(),
    });
    blk.br(merge);

    ctx.current_block = end_idx;
    steps.push(StepEdge {
        value: undefined(),
        ready: "false",
        pred: end_label,
    });
    ctx.block().br(merge);
    Ok(steps)
}

pub(crate) fn load_at(ctx: &mut FnCtx<'_>, base: &str, offset: &str) -> String {
    let blk = ctx.block();
    let addr = blk.add(I64, base, offset);
    let ptr = blk.inttoptr(I64, &addr);
    blk.load(DOUBLE, &ptr)
}

pub(crate) fn undefined() -> String {
    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
}

pub(crate) struct Position<'a> {
    pub handle: &'a str,
    pub cursor: &'a str,
    pub epoch: &'a str,
    pub end: &'a str,
    pub slow: &'a str,
}

/// Read the live entry at `at.cursor` if `epoch` matches and `cursor < used`.
/// `used` and `compaction_epoch` are adjacent `u32` fields at an 8-byte aligned
/// offset on LP64, so one `i64` load fetches both.
pub(crate) fn live_entry(
    ctx: &mut FnCtx<'_>,
    layout: &Layout,
    at: &Position<'_>,
) -> (String, String) {
    let current_idx = ctx.new_block(&format!("collection.{}.current", layout.stem));
    let probe_idx = ctx.new_block(&format!("collection.{}.probe", layout.stem));
    let live_idx = ctx.new_block(&format!("collection.{}.live", layout.stem));
    let current_label = ctx.block_label(current_idx);
    let probe_label = ctx.block_label(probe_idx);
    let live_label = ctx.block_label(live_idx);

    let blk = ctx.block();
    let pair_addr = blk.add(I64, at.handle, layout.used);
    let pair_ptr = blk.inttoptr(I64, &pair_addr);
    let used_epoch = blk.load(I64, &pair_ptr);
    let used = blk.trunc(I64, &used_epoch, I32);
    let epoch_hi = blk.lshr(I64, &used_epoch, "32");
    let epoch = blk.trunc(I64, &epoch_hi, I32);
    let same_epoch = blk.icmp_eq(I32, &epoch, at.epoch);
    blk.cond_br(&same_epoch, &current_label, at.slow);

    ctx.current_block = current_idx;
    let in_range = ctx.block().icmp_ult(I32, at.cursor, &used);
    ctx.block().cond_br(&in_range, &probe_label, at.end);

    ctx.current_block = probe_idx;
    let blk = ctx.block();
    let buffer_addr = blk.add(I64, at.handle, BUFFER_OFFSET);
    let buffer_ptr = blk.inttoptr(I64, &buffer_addr);
    let buffer = blk.load(I64, &buffer_ptr);
    let index = blk.zext(I32, at.cursor, I64);
    let offset = blk.shl(I64, &index, layout.entry_shift);
    let address = blk.add(I64, &buffer, &offset);
    let key_ptr = blk.inttoptr(I64, &address);
    let key = blk.load(DOUBLE, &key_ptr);
    let key_bits = blk.bitcast_double_to_i64(&key);
    let is_live = blk.icmp_ne(I64, &key_bits, TAG_HOLE_I64);
    blk.cond_br(&is_live, &live_label, at.slow);
    ctx.current_block = live_idx;
    (key, address)
}

#[cfg(test)]
#[path = "collection_record_tests.rs"]
mod tests;
