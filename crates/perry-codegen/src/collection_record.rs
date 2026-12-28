//! Inline entry, step, and end of a fused for-of record over a `Map` or a
//! `Set`, or over a view of one or of an Array ([`crate::view_record`]).
//!
//! The record holds the collection; the loop's own counter is the raw cursor.
//! What the record walks and the compaction epoch it counts from live in plain
//! `i32` slots ([`Slots`]). A step whose cursor names a live entry reads it
//! inline, and a cursor past `used` ends the loop inline; holes and compactions
//! fall back to the record's runtime dispatcher.
//!
//! For a loop over entries whose head only destructures the pair
//! (`for (const [k, v] of m)`), no pair Array is allocated: the step stores key
//! and value into the record's rooted `value` and `index` words, and
//! `array_pattern` reads them directly. The same holds for a loop whose body
//! only reads `e[0]`, `e[1]` and `e.length` ([`lower_read`]).

use anyhow::Result;
use perry_abi::{ObjectMeta, RECORD_ITERATOR_KIND_SHIFT};
use perry_hir::collection_items::ItemPart;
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
};
pub(crate) const SET: Layout = Layout {
    stem: "set",
    used: "24",
    metadata: "16",
    entry_shift: "3",
};

/// What a fused record that may walk a collection knows of its loop.
#[derive(Clone)]
pub(crate) struct Slots {
    /// The `i32` slot of one of the `KIND_*`.
    pub(crate) kind: String,
    /// The `i32` slot of the compaction epoch that the cursor counts from.
    epoch: String,
    /// `Some`: the loop's source is a call of `entries()`, `keys()` or
    /// `values()`.
    view: Option<ViewSlots>,
    /// The local that takes the entry apart, when a step may leave it the
    /// entry's key and value instead of the pair.
    head: Option<Head>,
    /// The source is declared as a `Map`. Only a hint, for where the pair of an
    /// entry is made.
    pub(crate) declared_map: bool,
}

#[derive(Clone, Copy)]
enum Head {
    /// The array pattern at the head of the loop destructures the local.
    Pattern(u32),
    /// The body only reads elements of the local ([`lower_read`]).
    Reads(u32),
}

const KIND_ARRAY: &str = "0";
const KIND_MAP: &str = "1";
const KIND_SET: &str = "2";
pub(crate) const KIND_ITERATOR: &str = "3";
/// An Array whose view the loop steps by index, in protocol mode.
pub(crate) const KIND_VIEWED_ARRAY: &str = "4";

impl Slots {
    /// `None` on ILP32 targets (header offsets above are LP64). `value` is the
    /// local that each step of the loop with `body` writes.
    pub(crate) fn new(
        ctx: &mut FnCtx<'_>,
        view: Option<View>,
        value: u32,
        body: &[Stmt],
    ) -> Option<Self> {
        if crate::codegen::helpers::ilp32_target() {
            return None;
        }
        let head = view
            .is_none_or(|view| view == View::Entries)
            .then(|| entry_taker(ctx, value, body))
            .flatten();
        let mut slot = || {
            let slot = ctx.func.alloca_entry(I32);
            ctx.func.entry_allocas_push_store(I32, "0", &slot);
            slot
        };
        Some(Slots {
            kind: slot(),
            epoch: slot(),
            view: view.map(|view| ViewSlots {
                view,
                is_builtin: slot(),
                has_pair: slot(),
            }),
            head,
            declared_map: false,
        })
    }

    /// Whether the head of the loop takes entries apart, so that the record's
    /// words keep the last key and value until the loop releases its source.
    pub(crate) fn holds_entry(&self) -> bool {
        self.head.is_some()
    }

    pub(crate) fn of_view(&self) -> bool {
        self.view.is_some()
    }

    pub(crate) fn walks_an_iterator(&self, ctx: &mut FnCtx<'_>) -> String {
        let kind = ctx.block().load(I32, &self.kind);
        ctx.block().icmp_eq(I32, &kind, KIND_ITERATOR)
    }
}

/// Active collection loop state tracked while lowering a fused `for` loop. The
/// tests are `i1` values that hold for the whole loop.
pub(crate) struct CollectionLoop {
    /// The collection loop around this one.
    outer: Option<Box<CollectionLoop>>,
    mode: u32,
    /// The loop steps inline in protocol mode.
    walks: String,
    is_map: String,
    is_viewed_array: Option<String>,
    /// The loop steps a built-in iterator in place.
    is_builtin: Option<String>,
    has_pair: PairTest,
    head: Option<PairHead>,
}

/// Whether the current step left an entry in the record's words, not a value.
#[derive(Clone)]
enum PairTest {
    /// `i1`: every step does, or none.
    PerLoop(String),
    /// The `i32` slot that each step sets.
    PerStep(String),
}

struct PairHead {
    head: Head,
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

/// What takes the entry apart in `body`, when nothing else reads the step's
/// value.
fn entry_taker(ctx: &FnCtx<'_>, output: u32, body: &[Stmt]) -> Option<Head> {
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
    names.pop()?;
    let head = if crate::stmt::binds_elements_directly(ctx, &body[pattern + 2..], source) {
        Head::Pattern(source)
    } else if perry_hir::collection_items::only_read(&body[pattern + 2..], source)
        && crate::stmt::is_private(ctx, source)
    {
        Head::Reads(source)
    } else {
        return None;
    };
    let mut reads = Vec::new();
    let mut visited = Default::default();
    for stmt in body {
        perry_hir::collect_local_refs_stmt(stmt, &mut reads, &mut visited);
    }
    let read_once = |name: &u32| reads.iter().filter(|read| *read == name).count() == 1;
    names
        .iter()
        .all(|name| read_once(name) && crate::stmt::is_private(ctx, *name))
        .then_some(head)
}

/// Inspect the record of `condition` before lowering its `for` loop. Returns
/// whether it is a loop that [`end`] has to leave.
pub(crate) fn begin(ctx: &mut FnCtx<'_>, condition: Option<&Expr>) -> bool {
    let r = crate::array_record_stack::fused_record(ctx, condition);
    let Some((r, slots)) = r.and_then(|r| r.collection.clone().map(|slots| (r, slots))) else {
        return false;
    };
    let blk = ctx.block();
    let kind = blk.load(I32, &slots.kind);
    let walks = blk.icmp_ne(I32, &kind, KIND_ITERATOR);
    let is_map = blk.icmp_eq(I32, &kind, KIND_MAP);
    let is_viewed_array = slots
        .of_view()
        .then(|| blk.icmp_eq(I32, &kind, KIND_VIEWED_ARRAY));
    let (is_builtin, has_pair) = match &slots.view {
        Some(view) => {
            let is_builtin = blk.load(I32, &view.is_builtin);
            let is_builtin = blk.icmp_ne(I32, &is_builtin, "0");
            (Some(is_builtin), PairTest::PerStep(view.has_pair.clone()))
        }
        None => (None, PairTest::PerLoop(is_map.clone())),
    };
    let head = slots.head.map(|head| PairHead {
        head,
        record: r.clone(),
        lowered: matches!(head, Head::Reads(_)),
    });
    let outer = ctx.collection_loop.take().map(Box::new);
    ctx.collection_loop = Some(CollectionLoop {
        outer,
        mode: r.mode,
        walks,
        is_map,
        is_viewed_array,
        is_builtin,
        has_pair,
        head,
    });
    true
}

/// A value that passed [`test_plain`].
pub(crate) struct Plain {
    /// `KIND_MAP` or `KIND_SET`.
    pub(crate) kind: String,
    /// The address of the cell. Holds in `other` as well.
    pub(crate) handle: String,
}

/// Go on in a new block when `value` is a `Map` or a `Set` with no own key and
/// no custom prototype. Leaves for `other` when it is a cell of another type,
/// and for `miss` otherwise.
pub(crate) fn test_plain(ctx: &mut FnCtx<'_>, value: &str, other: &str, miss: &str) -> Plain {
    let cell_idx = ctx.new_block("collection.entry.cell");
    let meta_idx = ctx.new_block("collection.entry.meta");
    let owned_idx = ctx.new_block("collection.entry.owned");
    let plain_idx = ctx.new_block("collection.entry.plain");
    let (cell_label, meta_label, owned_label, plain_label) = (
        ctx.block_label(cell_idx),
        ctx.block_label(meta_idx),
        ctx.block_label(owned_idx),
        ctx.block_label(plain_idx),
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
    blk.cond_br(&has_header, &cell_label, miss);

    ctx.current_block = cell_idx;
    let obj_type = cell_type(ctx, &handle);
    let blk = ctx.block();
    let same_bits = blk.and(I8, &obj_type, SAME_TYPE_BITS);
    let is_collection = blk.icmp_eq(I8, &same_bits, GC_TYPE_MAP);
    blk.cond_br(&is_collection, &meta_label, other);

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
    blk.cond_br(&is_plain, &plain_label, miss);

    ctx.current_block = plain_idx;
    Plain { kind, handle }
}

/// Start the record at the first entry of the collection that it holds.
fn start_walk(ctx: &mut FnCtx<'_>, r: &Record) {
    let blk = ctx.block();
    // A number in `next` tells the dispatcher that the record has no iterator.
    blk.store_volatile(DOUBLE, "0.0", &r.fields[1]);
    blk.store_volatile(DOUBLE, "0.0", &r.fields[3]);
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
        return lower_view_entry(ctx, r, slots, view, enter);
    }
    let call_idx = ctx.new_block("collection.entry.call");
    let word_idx = ctx.new_block("collection.entry.word");
    let backing_idx = ctx.new_block("collection.entry.backing");
    let done_idx = ctx.new_block("collection.entry.done");
    let (call_label, word_label, backing_label, done_label) = (
        ctx.block_label(call_idx),
        ctx.block_label(word_idx),
        ctx.block_label(backing_idx),
        ctx.block_label(done_idx),
    );
    let Plain { kind, .. } = test_plain(ctx, value, &call_label, &call_label);
    start_walk(ctx, r);
    let plain_label = ctx.block().label.clone();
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

/// Entry of a loop over a view. [`crate::view_record::lower_source`] left what
/// the loop steps and its kind; `enter` takes what a called method returned.
fn lower_view_entry(
    ctx: &mut FnCtx<'_>,
    r: &Record,
    slots: &Slots,
    view: &ViewSlots,
    enter: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> (String, String) {
    let held_idx = ctx.new_block("view.entry.held");
    let called_idx = ctx.new_block("view.entry.called");
    let done_idx = ctx.new_block("view.entry.done");
    let (held_label, called_label, done_label) = (
        ctx.block_label(held_idx),
        ctx.block_label(called_idx),
        ctx.block_label(done_idx),
    );
    let blk = ctx.block();
    let held_kind = blk.load(I32, &slots.kind);
    let is_called = blk.icmp_eq(I32, &held_kind, KIND_ITERATOR);
    blk.cond_br(&is_called, &called_label, &held_label);

    ctx.current_block = held_idx;
    start_walk(ctx, r);
    ctx.block().br(&done_label);

    ctx.current_block = called_idx;
    let called = enter(ctx);
    let blk = ctx.block();
    let bit = blk.and(I32, &called, "1");
    let protocol = blk.icmp_ne(I32, &bit, "0");
    let called_kind = blk.select(I1, &protocol, I32, KIND_ITERATOR, KIND_ARRAY);
    let iterates = blk.lshr(I32, &called, &RECORD_ITERATOR_KIND_SHIFT.to_string());
    let is_builtin = blk.icmp_eq(I32, &iterates, &(view.view.iterator_kind() + 1).to_string());
    let is_builtin = blk.zext(I1, &is_builtin, I32);
    let called_pred = blk.label.clone();
    blk.br(&done_label);

    ctx.current_block = done_idx;
    let blk = ctx.block();
    let verdict = blk.phi(I32, &[("1", &held_label), (&called, &called_pred)]);
    let kind = blk.phi(
        I32,
        &[(&held_kind, &held_label), (&called_kind, &called_pred)],
    );
    let is_builtin = blk.phi(I32, &[("0", &held_label), (&is_builtin, &called_pred)]);
    blk.store(I32, &is_builtin, &view.is_builtin);
    blk.store(I32, "0", &view.has_pair);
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

/// Restore the enclosing loop state after lowering a `for` loop that [`begin`]
/// said it entered.
pub(crate) fn end(ctx: &mut FnCtx<'_>, began: bool) -> Result<()> {
    if !began {
        return Ok(());
    }
    let ended = ctx.collection_loop.take().expect("the loop has begun");
    ctx.collection_loop = ended.outer.map(|outer| *outer);
    if ended.head.is_some_and(|head| !head.lowered) {
        anyhow::bail!("the head of a for-of over collection entries was not lowered as a pattern");
    }
    Ok(())
}

/// The entry that `head` takes apart, with the test of the current step.
fn entry_of(ctx: &mut FnCtx<'_>, has_pair: PairTest, record: Record) -> Entry {
    let is_pair = match has_pair {
        PairTest::PerLoop(is_pair) => is_pair,
        PairTest::PerStep(slot) => {
            let has_pair = ctx.block().load(I32, &slot);
            ctx.block().icmp_ne(I32, &has_pair, "0")
        }
    };
    Entry {
        is_pair,
        key_word: record.fields[5].clone(),
        value_word: record.fields[2].clone(),
        record,
    }
}

/// Claim the unpaired entry for an array pattern destructuring `source`.
pub(crate) fn take_entry(ctx: &mut FnCtx<'_>, source: u32) -> Option<Entry> {
    let of = ctx.collection_loop.as_mut()?;
    let has_pair = of.has_pair.clone();
    let head = of
        .head
        .as_mut()
        .filter(|head| matches!(head.head, Head::Pattern(id) if id == source))?;
    head.lowered = true;
    let record = head.record.clone();
    Some(entry_of(ctx, has_pair, record))
}

/// Lower `read`, a read of an element or of the length of a loop's item that
/// `perry_hir::collection_items::mark_reads` marked. An entry that a step left
/// in the record's words answers it; any other item is asked as usual.
pub(crate) fn lower_read(ctx: &mut FnCtx<'_>, read: &Expr) -> Result<String> {
    let (item, part) = perry_hir::collection_items::read_of(read)
        .ok_or_else(|| anyhow::anyhow!("a marked read of a loop's item has another form"))?;
    let loops = std::iter::successors(ctx.collection_loop.as_ref(), |of| of.outer.as_deref());
    let found = loops
        .filter_map(|of| Some((of.has_pair.clone(), of.head.as_ref()?)))
        .find(|(_, head)| matches!(head.head, Head::Reads(id) if id == item))
        .map(|(has_pair, head)| (has_pair, head.record.clone()));
    let Some((has_pair, record)) = found else {
        return crate::expr::lower_expr(ctx, read);
    };
    let entry = entry_of(ctx, has_pair, record);
    let entry_idx = ctx.new_block("collection.read.entry");
    let item_idx = ctx.new_block("collection.read.item");
    let done_idx = ctx.new_block("collection.read.done");
    let (entry_label, item_label, done_label) = (
        ctx.block_label(entry_idx),
        ctx.block_label(item_idx),
        ctx.block_label(done_idx),
    );
    ctx.block()
        .cond_br(&entry.is_pair, &entry_label, &item_label);
    ctx.current_block = entry_idx;
    let blk = ctx.block();
    let of_entry = match part {
        ItemPart::Key => blk.load_volatile(DOUBLE, &entry.key_word),
        ItemPart::Value => blk.load_volatile(DOUBLE, &entry.value_word),
        ItemPart::Length => "2.0".to_string(),
    };
    blk.br(&done_label);
    ctx.current_block = item_idx;
    let of_item = crate::expr::lower_expr(ctx, read)?;
    let item_pred = ctx.block().label.clone();
    ctx.block().br(&done_label);
    ctx.current_block = done_idx;
    let incoming = [
        (of_entry.as_str(), entry_label.as_str()),
        (of_item.as_str(), item_pred.as_str()),
    ];
    Ok(ctx.block().phi(DOUBLE, &incoming))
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

/// What a loop takes from an entry.
#[derive(Clone, Copy)]
pub(crate) enum Takes {
    /// The key and the value, in two words of the record.
    Both,
    /// The array `[key, value]`.
    Pair,
    Key,
    Value,
}

/// Where a step goes.
pub(crate) struct Exits<'a> {
    /// The loop is done.
    pub(crate) end: &'a str,
    /// The loop has its value.
    merge: &'a str,
    /// Makes the pair of the entry in the record's words ([`lower_pair`]).
    pair: &'a str,
    /// The slot of [`PairTest::PerStep`].
    pub(crate) has_pair: Option<&'a str>,
}

/// Leave a step with an entry. `None`: the step goes on to make the pair.
pub(crate) fn yield_entry(
    ctx: &mut FnCtx<'_>,
    r: &Record,
    takes: Takes,
    (key, value): (&str, &str),
    exits: &Exits<'_>,
) -> Option<StepEdge> {
    let blk = ctx.block();
    if matches!(takes, Takes::Both | Takes::Pair) {
        blk.store_volatile(DOUBLE, key, &r.fields[5]);
        blk.store_volatile(DOUBLE, value, &r.fields[2]);
    }
    let value = match takes {
        Takes::Pair => {
            blk.br(exits.pair);
            return None;
        }
        Takes::Both => {
            if let Some(has_pair) = exits.has_pair {
                blk.store(I32, "1", has_pair);
            }
            undefined()
        }
        Takes::Key => key.to_string(),
        Takes::Value => value.to_string(),
    };
    let pred = blk.label.clone();
    blk.br(exits.merge);
    Some(StepEdge {
        value,
        ready: "true",
        pred,
    })
}

/// Make the pair of the entry in the record's words. The words are roots while
/// the allocation may collect, and hold nothing afterwards.
fn lower_pair(ctx: &mut FnCtx<'_>, r: &Record, merge: &str) -> Result<StepEdge> {
    let words = [&r.fields[5], &r.fields[2]];
    let array = crate::expr::emit_array_from_lowered_values(
        ctx,
        words.len(),
        &[false; 2],
        &[true; 2],
        false,
        |ctx| {
            let read = |word: &&String| ctx.block().load_volatile(DOUBLE, word);
            Ok(words.iter().map(read).collect())
        },
    )?;
    let blk = ctx.block();
    for word in words {
        blk.store_volatile(DOUBLE, &undefined(), word);
    }
    let value = crate::expr::nanbox_pointer_inline(blk, &array);
    let pred = blk.label.clone();
    blk.br(merge);
    Ok(StepEdge {
        value,
        ready: "true",
        pred,
    })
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
    let (walks, is_map, is_viewed_array, is_builtin) = (
        of.walks.clone(),
        of.is_map.clone(),
        of.is_viewed_array.clone(),
        of.is_builtin.clone(),
    );
    let view = slots.view.as_ref();
    let entry = match slots.head {
        Some(_) => Takes::Both,
        None => Takes::Pair,
    };
    // What the loop takes from the entry of a Map and of a Set. `None`: the
    // dispatcher makes the pair, which keeps the code of a loop small whose
    // source is not known to be a Map.
    let (of_map, of_set) = match view.map(|of| of.view) {
        None => {
            let is_inline = slots.head.is_some() || slots.declared_map;
            (is_inline.then_some(entry), Takes::Value)
        }
        Some(View::Entries) => (Some(entry), entry),
        Some(View::Keys) => (Some(Takes::Key), Takes::Key),
        Some(View::Values) => (Some(Takes::Value), Takes::Value),
    };
    let makes_pairs = [of_map, Some(of_set)]
        .iter()
        .any(|takes| matches!(takes, Some(Takes::Pair)));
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
    let map = of_map.map(|takes| (ctx.new_block("collection.map"), takes));
    let set_idx = ctx.new_block("collection.set");
    let map_label = map.map_or_else(|| slow_label.clone(), |(idx, _)| ctx.block_label(idx));
    let set_label = ctx.block_label(set_idx);
    let pair_idx = makes_pairs.then(|| ctx.new_block("collection.make_pair"));
    let pair_label = pair_idx.map_or_else(String::new, |idx| ctx.block_label(idx));
    let exits = Exits {
        end: &end_label,
        merge,
        pair: &pair_label,
        has_pair: view.map(|of| of.has_pair.as_str()),
    };
    let mut steps = Vec::new();
    if let Some(is_builtin) = is_builtin {
        let iterator_idx = ctx.new_block("collection.iterator");
        let iterator_label = ctx.block_label(iterator_idx);
        ctx.block().cond_br(&walks, &step_label, &iterator_label);
        ctx.current_block = iterator_idx;
        steps = crate::view_record::lower_iterator_step(ctx, r, &is_builtin, of_set, cold, &exits);
    } else {
        ctx.block().cond_br(&walks, &step_label, cold);
    }

    ctx.current_block = step_idx;
    let handle = payload(ctx, r);
    // A loop takes the same from an Array as from a Set.
    if let Some(is_viewed_array) = is_viewed_array {
        let array_idx = ctx.new_block("collection.array");
        let entry_idx = ctx.new_block("collection.entry");
        let (array_label, entry_label) = (ctx.block_label(array_idx), ctx.block_label(entry_idx));
        ctx.block()
            .cond_br(&is_viewed_array, &array_label, &entry_label);
        ctx.current_block = array_idx;
        steps.extend(array_step(ctx, r, of_set, (&handle, index), &exits));
        ctx.current_block = entry_idx;
    }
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

    ctx.current_block = set_idx;
    let (element, _) = live_entry(ctx, &SET, &at);
    steps.extend(yield_entry(ctx, r, of_set, (&element, &element), &exits));
    if let Some((map_idx, takes)) = map {
        ctx.current_block = map_idx;
        let (key, address) = live_entry(ctx, &MAP, &at);
        let value = load_at(ctx, &address, "8");
        steps.extend(yield_entry(ctx, r, takes, (&key, &value), &exits));
    }

    ctx.current_block = slow_idx;
    let blk = ctx.block();
    let epoch_f64 = blk.uitofp(I32, &epoch, DOUBLE);
    blk.store_volatile(DOUBLE, index, &r.fields[1]);
    blk.store_volatile(DOUBLE, &epoch_f64, &r.fields[3]);
    let op = if of_map.is_some() {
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
    let first = blk.load_volatile(DOUBLE, &r.fields[5]);
    let absent = undefined();
    if let Some(takes) = of_map {
        // Operation 7 leaves the element of a Set in the key's word alone.
        let value = blk.load_volatile(DOUBLE, &r.fields[2]);
        let value = blk.select(I1, &is_map, DOUBLE, &value, &first);
        for word in [2, 5] {
            blk.store_volatile(DOUBLE, &absent, &r.fields[word]);
        }
        if slots.view.is_none() {
            let map_idx = ctx.new_cold_block("collection.resumed.map");
            let set_idx = ctx.new_cold_block("collection.resumed.set");
            let (map_label, set_label) = (ctx.block_label(map_idx), ctx.block_label(set_idx));
            ctx.block().cond_br(&is_map, &map_label, &set_label);
            ctx.current_block = set_idx;
            steps.extend(yield_entry(ctx, r, of_set, (&first, &first), &exits));
            ctx.current_block = map_idx;
        }
        steps.extend(yield_entry(ctx, r, takes, (&first, &value), &exits));
    } else {
        blk.store_volatile(DOUBLE, &absent, &r.fields[5]);
        steps.extend(yield_entry(ctx, r, of_set, (&first, &first), &exits));
    }

    if let Some(pair_idx) = pair_idx {
        ctx.current_block = pair_idx;
        steps.push(lower_pair(ctx, r, merge)?);
    }

    ctx.current_block = end_idx;
    steps.push(StepEdge {
        value: undefined(),
        ready: "false",
        pred: end_label,
    });
    ctx.block().br(merge);
    Ok(steps)
}

/// The step of a loop over a view of the array at `handle`.
fn array_step(
    ctx: &mut FnCtx<'_>,
    r: &Record,
    takes: Takes,
    (handle, index): (&str, &str),
    exits: &Exits<'_>,
) -> impl Iterator<Item = StepEdge> {
    let slow_idx = ctx.new_cold_block("collection.array.slow");
    let resumed_idx = ctx.new_cold_block("collection.array.resumed");
    let (slow_label, resumed_label) = (ctx.block_label(slow_idx), ctx.block_label(resumed_idx));
    let (element, op) = if matches!(takes, Takes::Key) {
        crate::expr::lower_live_index(ctx, handle, index, exits.end, &slow_label);
        (undefined(), perry_abi::RECORD_OP_NEXT_VIEWED_KEY)
    } else {
        let element = crate::expr::lower_live_element(ctx, handle, index, exits.end, &slow_label);
        (element, perry_abi::RECORD_OP_NEXT_VIEWED)
    };
    let inline = yield_entry(ctx, r, takes, (index, &element), exits);

    ctx.current_block = slow_idx;
    ctx.block().store_volatile(DOUBLE, index, &r.fields[2]);
    let done = crate::array_record_stack::dispatch(ctx, r, op);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(&done);
    let ready = blk.icmp_eq(I64, &bits, TAG_FALSE_I64);
    blk.cond_br(&ready, &resumed_label, exits.end);

    ctx.current_block = resumed_idx;
    let blk = ctx.block();
    let element = blk.load_volatile(DOUBLE, &r.fields[5]);
    blk.store_volatile(DOUBLE, &undefined(), &r.fields[5]);
    let resumed = yield_entry(ctx, r, takes, (index, &element), exits);
    [inline, resumed].into_iter().flatten()
}

pub(crate) fn load_at(ctx: &mut FnCtx<'_>, base: &str, offset: &str) -> String {
    let blk = ctx.block();
    let addr = blk.add(I64, base, offset);
    let ptr = blk.inttoptr(I64, &addr);
    blk.load(DOUBLE, &ptr)
}

fn undefined() -> String {
    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
}

pub(crate) struct Position<'a> {
    pub(crate) handle: &'a str,
    pub(crate) cursor: &'a str,
    pub(crate) epoch: &'a str,
    pub(crate) end: &'a str,
    pub(crate) slow: &'a str,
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
