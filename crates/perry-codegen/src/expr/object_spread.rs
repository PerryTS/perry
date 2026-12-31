//! `{ k: v, ...source, m: w }`: an object literal with spreads.
//!
//! A spread and the static keys around it are one copy: the result is born on
//! the layout that has all of them (`perry_runtime::object::spread`). The
//! first spread takes the keys before it with it, and every spread the keys
//! that follow it up to the next spread, a computed key, a repeated key or a
//! key that names an index; those are defined by name. The copy happens before
//! the keys after it are evaluated, and their slots hold `undefined` until
//! then, which nothing but the collector sees: the literal is not reachable
//! yet.
//!
//! The site holds no state. The agent has one table of the copies it made
//! lately (`object::spread::Spreads`). The emitted code looks there for the
//! source's layout and the literal's keys: where the spread is for the common
//! source ([`emit_known`]), in [`COPY`] for the others. Neither calls nor
//! collects: they decline where the runtime has to allocate or to look.
use crate::expr::write_barrier::TestedSlot;
use anyhow::Result;
use perry_hir::{Expr, ObjectPart};

use super::{FnCtx, inline_cache_global_name, lower_expr, nanbox_pointer_inline, receiver_range};
use crate::function::LlFunction;
use crate::nanbox::{TAG_UNDEFINED, TAG_UNDEFINED_I64, double_literal};
use crate::rooting::{self, Arg, Repr, RootedAcc};
use crate::runtime_abi::{GC_HEADER_SIZE, OBJECT_SHAPE_OFFSET, spread_table};
use crate::target_layout::{
    HeaderForm, inline_arena_layout, object_meta_slot_offset_bytes, object_slot_base_bytes,
};
use crate::types::{DOUBLE, I1, I8, I32, I64, PTR};

/// The emitted copy, one definition per program.
pub(crate) const COPY: &str = "perry_object_spread_copy";
/// The most keys a spread takes from either side: the bytes of an `i64`.
const MAX_KEYS: usize = 8;
/// The most bytes of names a copy takes, their terminators included: the
/// literal's counts have 16 bits for them.
const MAX_NAME_BYTES: usize = u16::MAX as usize;

/// The most bytes of names a copy takes in this image. The runtime knows the
/// keys of a copy by the address of their constant, which another image can
/// take over once this one is unloaded: there every key is defined by name.
fn max_name_bytes(ctx: &FnCtx<'_>) -> usize {
    if ctx.strings.image_literals() {
        MAX_NAME_BYTES
    } else {
        0
    }
}

/// A source is an object of the ordinary kind without a mark that its layout
/// does not show: its header word under this mask is the kind alone.
const KIND_MASK: u64 = 0xff
    | ((perry_abi::OBJ_FLAG_STABLE_TOMBSTONES | perry_abi::OBJ_FLAG_HAS_DESCRIPTORS) as u64) << 16;

/// The static keys a spread takes with it.
struct Around<'a> {
    before: Vec<(&'a str, &'a Expr)>,
    after: Vec<(&'a str, &'a Expr)>,
    /// The keys the literal defines after those.
    room: usize,
}

/// The bytes of the names of `keys` as [`emit_copy`] packs them.
fn name_bytes(keys: &[(&str, &Expr)]) -> usize {
    keys.iter().map(|(key, _)| key.len() + 1).sum()
}

/// The keys at the head of `parts` that a copy can be born with, their names
/// in at most `bytes`.
fn leading_keys(parts: &[ObjectPart], bytes: usize) -> Vec<(&str, &Expr)> {
    let mut keys: Vec<(&str, &Expr)> = Vec::new();
    for part in parts {
        match part {
            ObjectPart::Define(key, value)
                if keys.len() < MAX_KEYS
                    && name_bytes(&keys) + key.len() < bytes
                    && key != "__proto__"
                    && !key.contains('\0')
                    && !key.starts_with(|c: char| c.is_ascii_digit())
                    && keys.iter().all(|(other, _)| other != key) =>
            {
                keys.push((key, value));
            }
            _ => break,
        }
    }
    keys
}

pub(crate) fn lower_object_spread(ctx: &mut FnCtx<'_>, parts: &[ObjectPart]) -> Result<String> {
    let defined = |parts: &[ObjectPart]| parts.iter().filter(|part| part.defines_key()).count();
    let bytes = max_name_bytes(ctx);
    let before = leading_keys(parts, bytes);
    let (initial, slots, around, done) = match parts.get(before.len()) {
        Some(ObjectPart::Spread(source)) => {
            let done = before.len() + 1;
            let around = around(before, &parts[done..], bytes, defined);
            let mut operands: Vec<&Expr> = around.before.iter().map(|(_, value)| *value).collect();
            operands.push(source);
            let (object, slots) = rooting::with_operands_rooted(ctx, &operands, |ctx, values| {
                let (source, before) = values.split_last().expect("the source is an operand");
                Ok(emit_copy(ctx, None, before, source, &around))
            })?;
            (object, Some(slots), Some(around), done)
        }
        _ => {
            let count = defined(parts).to_string();
            let object = ctx
                .block()
                .call(I64, "js_object_alloc_plain", &[(I32, &count)]);
            (nanbox_pointer_inline(ctx.block(), &object), None, None, 0)
        }
    };
    rooting::with_rooted_accumulator(
        ctx,
        Repr::Boxed,
        &initial,
        true,
        |ctx, object| {
            let mut at = done;
            if let (Some(slots), Some(around)) = (slots, &around) {
                store_after(ctx, object, &slots, &around.after)?;
                at += around.after.len();
            }
            while let Some(part) = parts.get(at) {
                at += 1;
                match part {
                    ObjectPart::Define(key, value) => {
                        let value = lower_expr(ctx, value)?;
                        let key = key_value(ctx, key);
                        define(ctx, object, Arg::Plain(DOUBLE, &key), &value);
                    }
                    ObjectPart::Computed { key, value } => {
                        define_computed(ctx, object, key, value)?
                    }
                    ObjectPart::Spread(source) => {
                        let around = self::around(Vec::new(), &parts[at..], bytes, defined);
                        let source = lower_expr(ctx, source)?;
                        let prefix = object.read(ctx);
                        let (next, slots) = emit_copy(ctx, Some(&prefix), &[], &source, &around);
                        object.store(ctx, next);
                        store_after(ctx, object, &slots, &around.after)?;
                        at += around.after.len();
                    }
                }
            }
            Ok(())
        },
        |_ctx, value| Ok(value.to_string()),
    )
}

fn around<'a>(
    before: Vec<(&'a str, &'a Expr)>,
    rest: &'a [ObjectPart],
    bytes: usize,
    defined: impl Fn(&[ObjectPart]) -> usize,
) -> Around<'a> {
    let after = leading_keys(rest, bytes - name_bytes(&before));
    let room = defined(&rest[after.len()..]);
    Around {
        before,
        after,
        room,
    }
}

/// `[key]: value`: the key, its one ToPropertyKey (a `toString` or
/// `Symbol.toPrimitive` of the program runs here, before the value), the
/// value, then the definition. The property key, a string or a symbol, is
/// rooted across the value.
fn define_computed(
    ctx: &mut FnCtx<'_>,
    object: &RootedAcc,
    key: &Expr,
    value: &Expr,
) -> Result<()> {
    let key = lower_expr(ctx, key)?;
    let key = ctx.block().call(
        DOUBLE,
        "js_object_literal_to_property_key",
        &[(DOUBLE, &key)],
    );
    rooting::with_rooted_accumulator(
        ctx,
        Repr::Boxed,
        &key,
        true,
        |ctx, key| {
            let value = lower_expr(ctx, value)?;
            define(ctx, object, key.as_arg(), &value);
            Ok(())
        },
        |_ctx, _| Ok(()),
    )
}

fn define(ctx: &mut FnCtx<'_>, object: &RootedAcc, key: Arg<'_>, value: &str) {
    object.call(
        ctx,
        DOUBLE,
        "js_object_literal_define",
        &[key, Arg::Plain(DOUBLE, value)],
    );
}

fn key_value(ctx: &mut FnCtx<'_>, key: &str) -> String {
    let index = ctx.strings.intern(key);
    let global = format!("@{}", ctx.strings.entry(index).handle_global);
    ctx.block().load(DOUBLE, &global)
}

/// The slots of a copy's keys after the spread, and whether the emitted code
/// made it.
struct Slots {
    word: String,
    copied: String,
}

/// Evaluate the keys after a spread and store each value in the slot the copy
/// has for it.
fn store_after(
    ctx: &mut FnCtx<'_>,
    object: &RootedAcc,
    slots: &Slots,
    after: &[(&str, &Expr)],
) -> Result<()> {
    // A copy the emitted code made is young while nothing collects: its slots
    // owe no barrier until then (see [`publish_copy`]).
    let mut young = true;
    for (at, (key, value)) in after.iter().enumerate() {
        young &= !rooting::operand_may_collect(ctx, value);
        let value = lower_expr(ctx, value)?;
        let slot = ctx.block().lshr(I64, &slots.word, &(8 * at).to_string());
        let slot = ctx.block().and(I64, &slot, "255");
        let has_slot = if young {
            slots.copied.clone()
        } else {
            ctx.block()
                .icmp_ne(I64, &slot, &spread_table::NO_SLOT.to_string())
        };
        let (direct, direct_label) = block(ctx, "spread.store");
        let call = ctx.new_cold_block("spread.store_call");
        let call_label = ctx.block_label(call);
        let (stored, stored_label) = block(ctx, "spread.stored");
        ctx.block().cond_br(&has_slot, &direct_label, &call_label);
        ctx.current_block = direct;
        let unfinished = object.read(ctx);
        let bits = ctx.block().bitcast_double_to_i64(&unfinished);
        let handle = ctx.block().and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
        let fields = fields_of(ctx, &unfinished);
        let address = ctx.block().gep(I64, &fields, &[(I64, &slot)]);
        if young {
            // GC_STORE_AUDIT(INIT): a slot of an unfinished nursery birth, with
            // no collection point since.
            ctx.block().store(DOUBLE, &value, &address);
        } else {
            let word = ctx.block().ptrtoint(&address, I64);
            super::emit_jsvalue_slot_store_pointer_tested(
                ctx,
                &address,
                &value,
                TestedSlot {
                    layout_parent_bits: &handle,
                    barrier_parent_bits: &handle,
                    slot_addr: &word,
                    write_barrier_needed: true,
                },
                "spread.after",
            );
        }
        ctx.block().br(&stored_label);
        ctx.current_block = call;
        let key = key_value(ctx, key);
        let slot = ctx.block().trunc(I64, &slot, I32);
        object.call_void(
            ctx,
            "js_object_literal_store",
            &[
                Arg::Plain(DOUBLE, &key),
                Arg::Plain(DOUBLE, &value),
                Arg::Plain(I32, &slot),
            ],
        );
        ctx.block().br(&stored_label);
        ctx.current_block = stored;
    }
    Ok(())
}

fn block(ctx: &mut FnCtx<'_>, name: &str) -> (usize, String) {
    let index = ctx.new_block(name);
    (index, ctx.block_label(index))
}

/// `body(at)` for every `at` in `from..to`.
fn for_each(ctx: &mut FnCtx<'_>, from: &str, to: &str, body: impl FnOnce(&mut FnCtx<'_>, &str)) {
    let before = ctx.block().label.clone();
    let (next_slot, next_label) = block(ctx, "spread.slot");
    let (done, done_label) = block(ctx, "spread.slots_done");
    let any = ctx.block().icmp_ult(I64, from, to);
    ctx.block().cond_br(&any, &next_label, &done_label);
    ctx.current_block = next_slot;
    let next = ctx.block().next_reg();
    let at = ctx
        .block()
        .phi(I64, &[(from, &before), (&next, &next_label)]);
    body(ctx, &at);
    ctx.block().emit_raw(format!("{next} = add i64 {at}, 1"));
    let more = ctx.block().icmp_ult(I64, &next, to);
    ctx.block().cond_br(&more, &next_label, &done_label);
    ctx.current_block = done;
}

/// The first field of the object `value` names.
fn fields_of(ctx: &mut FnCtx<'_>, value: &str) -> String {
    let form = crate::target_layout::HeaderForm::Meta;
    let header = crate::target_layout::object_slot_base_bytes(ctx.target_triple, form);
    let bits = ctx.block().bitcast_double_to_i64(value);
    let address = ctx.block().and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
    let object = ctx.block().inttoptr(I64, &address);
    ctx.block().gep(I8, &object, &[(I64, &header.to_string())])
}

/// The copy of `source` after `prefix`, or after the values `before`.
fn emit_copy(
    ctx: &mut FnCtx<'_>,
    prefix: Option<&str>,
    before: &[String],
    source: &str,
    around: &Around<'_>,
) -> (String, Slots) {
    let mut packed = String::new();
    for (key, _) in around.before.iter().chain(&around.after) {
        packed.push_str(key);
        packed.push('\0');
    }
    let own = [around.room, around.before.len(), around.after.len()];
    let (literal, counts) = names_global(ctx, &packed, own);
    let literal_row = spread_table::literal_row(counts).to_string();
    let values = if before.is_empty() {
        "null".to_string()
    } else {
        ctx.func.alloca_entry_array(DOUBLE, before.len())
    };
    let slots = ctx.func.alloca_entry(I64);
    let undefined = double_literal(f64::from_bits(TAG_UNDEFINED));
    let in_place = in_place(ctx.target_triple);
    let runtime = |ctx: &mut FnCtx<'_>| {
        ctx.block().call(
            DOUBLE,
            "js_object_spread_keys",
            &[
                (DOUBLE, prefix.unwrap_or(&undefined)),
                (DOUBLE, source),
                (PTR, &literal),
                (PTR, &values),
                (PTR, &slots),
            ],
        )
    };
    if !in_place {
        store_values(ctx, before, &values);
        let object = runtime(ctx);
        let word = ctx.block().load(I64, &slots);
        return (
            object,
            Slots {
                word,
                copied: "false".to_string(),
            },
        );
    }
    publish_copy(ctx);
    let states = crate::expr::pheap_states(ctx);
    let table = crate::expr::agent_ptr::emit_agent_ptr_or(
        ctx,
        crate::runtime_abi::AGENT_PTR_SPREADS,
        "null",
    );
    let bits = ctx.block().bitcast_double_to_i64(source);
    let (ready, ready_label) = block(ctx, "spread.ready");
    let miss = ctx.new_cold_block("spread.runtime");
    let miss_label = ctx.block_label(miss);
    // (the handle, the slots, the block it comes from) of each way here.
    let mut made: Vec<(String, String, String)> = Vec::new();
    let (first, layout) = match prefix {
        Some(prefix) => {
            let fields = fields_of(ctx, prefix);
            let slots_at = object_slot_base_bytes(ctx.target_triple, HeaderForm::Meta);
            let at = OBJECT_SHAPE_OFFSET as i64 - slots_at as i64;
            let word = ctx.block().gep(I8, &fields, &[(I64, &at.to_string())]);
            (fields, ctx.block().load(I32, &word))
        }
        None => {
            // [`COPY`] declines a source that is no such object too.
            let foreign = ctx.new_cold_block("spread.foreign");
            let foreign_label = ctx.block_label(foreign);
            made.push(emit_known(
                ctx,
                &bits,
                before,
                (&table, &literal, &literal_row),
                &states,
                (&ready_label, &foreign_label),
            ));
            let other = std::mem::replace(&mut ctx.current_block, foreign);
            store_values(ctx, before, &values);
            ctx.block().br(&miss_label);
            ctx.current_block = other;
            (values.clone(), "0".to_string())
        }
    };
    store_values(ctx, before, &values);
    let copy = ctx.block().call_gc_leaf(
        I64,
        COPY,
        &[
            (I64, &bits),
            (I32, &layout),
            (PTR, &first),
            (PTR, &table),
            (PTR, &states),
            (PTR, &slots),
            (PTR, &literal),
            (I64, &literal_row),
        ],
    );
    let copied = ctx.block().icmp_ne(I64, &copy, "0");
    let (known, known_label) = block(ctx, "spread.copied");
    ctx.block().cond_br(&copied, &known_label, &miss_label);
    ctx.current_block = known;
    let word = ctx.block().load(I64, &slots);
    ctx.block().br(&ready_label);
    made.push((copy, word, known_label));
    ctx.current_block = miss;
    let slow = runtime(ctx);
    let slow_word = ctx.block().load(I64, &slots);
    let slow_bits = ctx.block().bitcast_double_to_i64(&slow);
    let slow_handle = ctx
        .block()
        .and(I64, &slow_bits, crate::nanbox::POINTER_MASK_I64);
    let slow_label = ctx.block().label.clone();
    ctx.block().br(&ready_label);
    ctx.current_block = ready;
    let from = |pick: fn(&(String, String, String)) -> &str, last: &str| -> Vec<(String, String)> {
        made.iter()
            .map(|way| (pick(way).to_string(), way.2.clone()))
            .chain([(last.to_string(), slow_label.clone())])
            .collect()
    };
    let phi = |ctx: &mut FnCtx<'_>, ty, from: Vec<(String, String)>| {
        let from: Vec<(&str, &str)> = from.iter().map(|(v, l)| (&**v, &**l)).collect();
        ctx.block().phi(ty, &from)
    };
    let handle = phi(ctx, I64, from(|way| &way.0, &slow_handle));
    let word = phi(ctx, I64, from(|way| &way.1, &slow_word));
    let copied = phi(ctx, I1, from(|_| "true", "false"));
    let object = nanbox_pointer_inline(ctx.block(), &handle);
    (object, Slots { word, copied })
}

fn store_values(ctx: &mut FnCtx<'_>, values: &[String], to: &str) {
    for (at, value) in values.iter().enumerate() {
        let slot = ctx.block().gep(DOUBLE, to, &[(I64, &at.to_string())]);
        ctx.block().store(DOUBLE, value, &slot);
    }
}

/// The copy of a source whose layout the table knows, after the values
/// `before`, in the nursery. A source that is no object of the ordinary kind
/// goes to `foreign`, any other on in the block this leaves current; the copy
/// goes to `ready`.
fn emit_known(
    ctx: &mut FnCtx<'_>,
    source: &str,
    before: &[String],
    (table, literal, literal_row): (&str, &str, &str),
    states: &str,
    (ready, foreign): (&str, &str),
) -> (String, String, String) {
    let other = ctx.new_block("spread.other");
    let other_label = ctx.block_label(other);
    let check = |ctx: &mut FnCtx<'_>, holds: &str, name: &str, otherwise: &str| {
        let (next, next_label) = block(ctx, name);
        ctx.block().cond_br(holds, &next_label, otherwise);
        ctx.current_block = next;
    };
    let field = |ctx: &mut FnCtx<'_>, base: &str, offset: i64| {
        ctx.block().gep(I8, base, &[(I64, &offset.to_string())])
    };
    let slots_at = object_slot_base_bytes(ctx.target_triple, HeaderForm::Meta) as i64;
    let meta_at = object_meta_slot_offset_bytes(ctx.target_triple, HeaderForm::Meta) as i64;
    let cell = GC_HEADER_SIZE as i64;
    let receiver = receiver_range::emit_fused_receiver_test(ctx.block(), source);
    let some = ctx.block().icmp_ne(PTR, table, "null");
    let both = ctx.block().and(I1, &receiver.is_object_pointer, &some);
    check(ctx, &both, "spread.cell", foreign);
    let address = receiver_range::emit_handle(ctx.block(), &receiver.biased);
    let object = ctx.block().inttoptr(I64, &address);
    let header = field(ctx, &object, -cell);
    let header = ctx.block().load(I32, &header);
    let kind = ctx.block().and(I32, &header, &KIND_MASK.to_string());
    let object_type = crate::runtime_abi::GC_TYPE_OBJECT.to_string();
    let ordinary = ctx.block().icmp_eq(I32, &kind, &object_type);
    check(ctx, &ordinary, "spread.layout", foreign);
    let layout = field(ctx, &object, OBJECT_SHAPE_OFFSET as i64);
    let layout = ctx.block().load(I32, &layout);
    let layout = ctx.block().zext(I32, &layout, I64);
    let at = ctx.block().add(I64, &layout, literal_row);
    let mask = (spread_table::ROWS - 1).to_string();
    let at = ctx.block().and(I64, &at, &mask);
    let at = ctx
        .block()
        .shl(I64, &at, &spread_table::ROW_BYTES.ilog2().to_string());
    let row = ctx.block().gep(I8, table, &[(I64, &at)]);
    let row = &row;
    let key = ctx.block().load(I64, row);
    let same = ctx.block().icmp_eq(I64, &key, &layout);
    let row_literal = field(ctx, row, spread_table::LITERAL as i64);
    let row_literal = ctx.block().load(PTR, &row_literal);
    let same_literal = ctx.block().icmp_eq(PTR, &row_literal, literal);
    let same = ctx.block().and(I1, &same, &same_literal);
    check(ctx, &same, "spread.known", &other_label);
    let packed = field(ctx, row, spread_table::HEADER as i64);
    let packed = ctx.block().load(I64, &packed);
    let birth = field(ctx, row, spread_table::BIRTH as i64);
    let birth = ctx.block().load(I64, &birth);
    let state = ctx.block().and(I64, &birth, &u32::MAX.to_string());
    let state = &ctx.block().gep(I8, states, &[(I64, &state)]);
    let cell_bytes = ctx.block().lshr(I64, &birth, "32");
    let arena = inline_arena_layout(ctx.target_triple);
    let (cursor_at, cursor) =
        super::inline_birth::arena_load(ctx.block(), &arena, state, arena.offset);
    let next = ctx.block().add(I64, &cursor, &cell_bytes);
    let (_, limit) = super::inline_birth::arena_load(ctx.block(), &arena, state, arena.limit);
    let fits = ctx.block().icmp_ule(I64, &next, &limit);
    check(ctx, &fits, "spread.birth", &other_label);
    super::inline_birth::arena_store(ctx.block(), &arena, &next, &cursor_at);
    let nursery = ctx.block().load(PTR, state);
    let raw = ctx.block().gep(I8, &nursery, &[(I64, &cursor)]);
    // GC_STORE_AUDIT(INIT): the header, class 0 and the layout word, and no
    // meta record.
    ctx.block().store(I64, &packed, &raw);
    let born = field(ctx, &raw, cell);
    let target = field(ctx, row, spread_table::LAYOUT as i64);
    let target = ctx.block().load(I64, &target);
    ctx.block().store(I64, &target, &born);
    let meta = field(ctx, &born, meta_at);
    ctx.block().store(PTR, "null", &meta);
    let fields = field(ctx, &born, slots_at);
    for (at, value) in before.iter().enumerate() {
        let slot = ctx.block().gep(DOUBLE, &fields, &[(I64, &at.to_string())]);
        // GC_STORE_AUDIT(INIT): an unpublished nursery birth.
        ctx.block().store(DOUBLE, value, &slot);
    }
    let facts = field(ctx, row, spread_table::FACTS as i64);
    let facts = ctx.block().load(I32, &facts);
    let facts = ctx.block().zext(I32, &facts, I64);
    let byte = |ctx: &mut FnCtx<'_>, shift: u32| {
        let shifted = ctx.block().lshr(I64, &facts, &shift.to_string());
        ctx.block().and(I64, &shifted, "255")
    };
    let (count, base) = (byte(ctx, 0), byte(ctx, spread_table::BASE));
    let from = field(ctx, &object, slots_at);
    let to = ctx.block().gep(I64, &fields, &[(I64, &base)]);
    for_each(ctx, "0", &count, |ctx, at| {
        let from = ctx.block().gep(I64, &from, &[(I64, at)]);
        let bits = ctx.block().load(I64, &from);
        let to = ctx.block().gep(I64, &to, &[(I64, at)]);
        // GC_STORE_AUDIT(INIT): as above.
        ctx.block().store(I64, &bits, &to);
    });
    let (width, filled) = (
        byte(ctx, spread_table::WIDTH),
        byte(ctx, spread_table::FILLED),
    );
    for_each(ctx, &filled, &width, |ctx, at| {
        let slot = ctx.block().gep(I64, &fields, &[(I64, at)]);
        // GC_STORE_AUDIT(INIT): a slot whose key is not evaluated yet, or no
        // key's.
        ctx.block().store(I64, TAG_UNDEFINED_I64, &slot);
    });
    let after = field(ctx, row, spread_table::AFTER as i64);
    let after = ctx.block().load(I64, &after);
    let handle = ctx.block().ptrtoint(&born, I64);
    let end = ctx.block().label.clone();
    ctx.block().br(ready);
    ctx.current_block = other;
    (handle, after, end)
}

/// The constant with the keys that `{ a, b, ...rest }` leaves out of `rest`, for
/// `js_object_rest_keys`. `None` for keys a constant does not take: those go to
/// the runtime as an array.
pub(super) fn rest_names(ctx: &mut FnCtx<'_>, keys: &[String]) -> Option<String> {
    let mut packed = String::new();
    for key in keys {
        packed.push_str(key);
        packed.push('\0');
    }
    if max_name_bytes(ctx) == 0
        || keys.len() > usize::from(u8::MAX)
        || packed.len() > MAX_NAME_BYTES
        || keys.iter().any(|key| key.contains('\0'))
    {
        return None;
    }
    Some(names_global(ctx, &packed, [0, 0, keys.len()]).0)
}

/// The constant of the names in `packed`, each ended by a zero byte, and its
/// counts: `own` has how many keys come later, stand before the spread and
/// after it.
fn names_global(ctx: &mut FnCtx<'_>, packed: &str, own: [usize; 3]) -> (String, u64) {
    let [room, before, after] = own;
    let names = if packed.is_empty() {
        "null".to_string()
    } else {
        let index = ctx.strings.intern(packed);
        format!("@{}", ctx.strings.entry(index).bytes_global)
    };
    let counts = room.min(usize::from(u16::MAX)) as u64
        | (before as u64) << 16
        | (after as u64) << 24
        | (packed.len() as u64) << 32
        | (packed
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
            })
            >> 48)
            << 48;
    (literal_global(ctx, &names, counts), counts)
}

/// The constant that names one spread (`SpreadNames`).
fn literal_global(ctx: &mut FnCtx<'_>, names: &str, counts: u64) -> String {
    let site = ctx.next_site();
    let name = format!("@{}_spread", inline_cache_global_name(ctx, site));
    ctx.typed_parse_rodata.push(format!(
        "{name} = private constant {{ ptr, i64 }} {{ ptr {names}, i64 {} }}, align 8",
        counts as i64
    ));
    name
}

/// Can [`COPY`] run? It writes the 64-bit header words that a literal's
/// emitted birth writes.
fn in_place(target: &str) -> bool {
    super::inline_birth::eligible(target, 0) && !crate::target_layout::target_is_ilp32(target)
}

/// Define [`COPY`]: the handle of the finished copy, or 0. The source is an
/// object of the ordinary kind ([`KIND_MASK`]) on a layout the table knows
/// after this prefix layout: one comparison of the header word and one of the
/// two layout words. The copy owes no
/// barrier: it is young, a marking cycle takes what it finds above a block's
/// TAMS as live, and the values stay reachable from the source until a store
/// logs them.
fn publish_copy(ctx: &mut FnCtx<'_>) {
    if ctx.pending_helpers.iter().any(|f| f.name == COPY) {
        return;
    }
    let mut f = LlFunction::new(
        COPY,
        I64,
        vec![
            (I64, "%source".into()),
            (I32, "%prefix_layout".into()),
            (PTR, "%prefix".into()),
            (PTR, "%table".into()),
            (PTR, "%states".into()),
            (PTR, "%slots".into()),
            (PTR, "%literal".into()),
            (I64, "%literal_row".into()),
        ],
    );
    f.set_gc_effects(ctx.func.gc_effects());
    f.linkage = "linkonce_odr".into();
    f.no_inline = true;
    let arena = inline_arena_layout(ctx.target_triple);
    let entry = f.create_block("entry");
    entry.emit_raw(format!(
        r#"
  %biased = sub i64 %source, {bias}
  %tagged = icmp ult i64 %biased, {span}
  %table_some = icmp ne ptr %table, null
  %tagged_known = and i1 %tagged, %table_some
  br i1 %tagged_known, label %cell, label %miss
cell:
  %address = add i64 %biased, {floor}
  %object = inttoptr i64 %address to ptr
  %header_at = getelementptr i8, ptr %object, i64 -{cell}
  %header = load i64, ptr %header_at
  %kind = and i64 %header, {kind_mask}
  %ordinary = icmp eq i64 %kind, {object_type}
  br i1 %ordinary, label %layout, label %miss
layout:
  %layout_at = getelementptr i8, ptr %object, i64 {shape_at}
  %source_layout = load i32, ptr %layout_at
  %low = zext i32 %source_layout to i64
  %high = zext i32 %prefix_layout to i64
  %high_word = shl i64 %high, 32
  %key = or i64 %high_word, %low
  %wanted = ptrtoint ptr %literal to i64
  %spaced = shl i64 %high, {prefix_spacing}
  %own_a = add i64 %low, %literal_row
  %own = add i64 %own_a, %spaced
  br label %search
search:
  %probe = phi i64 [ 0, %layout ], [ %probe_next, %other ]
  %place = add i64 %own, %probe
  %index = and i64 %place, {row_mask}
  %offset = shl i64 %index, {row_shift}
  %way = getelementptr i8, ptr %table, i64 %offset
  %way_key = load i64, ptr %way
  %same_key = icmp eq i64 %way_key, %key
  %way_literal_at = getelementptr i8, ptr %way, i64 {literal_at}
  %way_literal_bits = load i64, ptr %way_literal_at
  %way_literal = and i64 %way_literal_bits, {plain_mask}
  %same_literal = icmp eq i64 %way_literal, %wanted
  %known = and i1 %same_key, %same_literal
  br i1 %known, label %found, label %other
other:
  %probe_next = add i64 %probe, 1
  %probes_left = icmp ult i64 %probe_next, {probes}
  ; No row is emptied: a copy is in none after the first empty row.
  %used = icmp ne i64 %way_key, 0
  %more = and i1 %probes_left, %used
  br i1 %more, label %search, label %miss
found:
  %facts_at = getelementptr i8, ptr %way, i64 {facts_at}
  %facts = load i64, ptr %facts_at
  %count = and i64 %facts, 255
  %base_bits = lshr i64 %facts, {base_shift}
  %base = and i64 %base_bits, 255
  %width_bits = lshr i64 %facts, {width_shift}
  %width = and i64 %width_bits, 255
  %filled_bits = lshr i64 %facts, {filled_shift}
  %filled = and i64 %filled_bits, 255
  %prefix_bits = lshr i64 %facts, {prefix_shift}
  %prefix_count = and i64 %prefix_bits, 255
  %from = getelementptr i8, ptr %object, i64 {slots_at}
  %shadowed = and i64 %facts, {shadowed}
  %unshadowed = icmp eq i64 %shadowed, 0
  br i1 %unshadowed, label %keys, label %overflow
overflow:
  %source_meta_at = getelementptr i8, ptr %object, i64 {meta_at}
  %source_meta = load ptr, ptr %source_meta_at
  %no_overflow = icmp eq ptr %source_meta, null
  br i1 %no_overflow, label %keys, label %miss
keys:
  %optional = and i64 %facts, {optional}
  %all_present = icmp eq i64 %optional, 0
  br i1 %all_present, label %room, label %present
present:
  %k = phi i64 [ 0, %keys ], [ %k_next, %present_next ]
  %k_from = getelementptr i64, ptr %from, i64 %k
  %k_bits = load i64, ptr %k_from
  %k_hole = icmp eq i64 %k_bits, {hole}
  br i1 %k_hole, label %miss, label %present_next
present_next:
  %k_next = add i64 %k, 1
  %k_more = icmp ult i64 %k_next, %count
  br i1 %k_more, label %present, label %room
room:
  %packed_at = getelementptr i8, ptr %way, i64 {packed_at}
  %packed = load i64, ptr %packed_at
  %birth_word_at = getelementptr i8, ptr %way, i64 {birth_at}
  %birth_word = load i64, ptr %birth_word_at
  %state_offset = and i64 %birth_word, 4294967295
  %state = getelementptr i8, ptr %states, i64 %state_offset
  %cell_bytes = lshr i64 %birth_word, 32
  %cursor_at = getelementptr i8, ptr %state, i64 {cursor_at}
  %cursor = load i64, ptr %cursor_at
  %cursor_next = add i64 %cursor, %cell_bytes
  %limit_at = getelementptr i8, ptr %state, i64 {limit_at}
  %limit = load i64, ptr %limit_at
  %fits = icmp ule i64 %cursor_next, %limit
  br i1 %fits, label %birth, label %miss
birth:
  store i64 %cursor_next, ptr %cursor_at
  %nursery = load ptr, ptr %state
  %raw = getelementptr i8, ptr %nursery, i64 %cursor
  ; GC_STORE_AUDIT(INIT): the header, class 0 and the layout word, and no meta record.
  store i64 %packed, ptr %raw
  %born = getelementptr i8, ptr %raw, i64 {cell}
  %target_word_at = getelementptr i8, ptr %way, i64 {layout_word_at}
  %target_word = load i64, ptr %target_word_at
  store i64 %target_word, ptr %born
  %meta = getelementptr i8, ptr %born, i64 {meta_at}
  store ptr null, ptr %meta
  %fields = getelementptr i8, ptr %born, i64 {slots_at}
  %after_at = getelementptr i8, ptr %way, i64 {after_at}
  %after = load i64, ptr %after_at
  store i64 %after, ptr %slots
  %has_prefix = icmp ne i64 %prefix_count, 0
  br i1 %has_prefix, label %prefix_copy, label %source_kind
prefix_copy:
  %p = phi i64 [ 0, %birth ], [ %p_next, %prefix_copy ]
  %p_from = getelementptr i64, ptr %prefix, i64 %p
  %p_bits = load i64, ptr %p_from
  %p_to = getelementptr i64, ptr %fields, i64 %p
  ; GC_STORE_AUDIT(INIT): an unpublished nursery birth.
  store i64 %p_bits, ptr %p_to
  %p_next = add i64 %p, 1
  %p_more = icmp ult i64 %p_next, %prefix_count
  br i1 %p_more, label %prefix_copy, label %source_kind
source_kind:
  %in_order = icmp ne i64 %base, {no_slot}
  br i1 %in_order, label %order_start, label %map_start
order_start:
  %to = getelementptr i64, ptr %fields, i64 %base
  %order_any = icmp ne i64 %count, 0
  br i1 %order_any, label %order_copy, label %order_end
order_copy:
  %o = phi i64 [ 0, %order_start ], [ %o_next, %order_copy ]
  %o_from = getelementptr i64, ptr %from, i64 %o
  %o_bits = load i64, ptr %o_from
  %o_to = getelementptr i64, ptr %to, i64 %o
  ; GC_STORE_AUDIT(INIT): an unpublished nursery birth.
  store i64 %o_bits, ptr %o_to
  %o_next = add i64 %o, 1
  %o_more = icmp ult i64 %o_next, %count
  br i1 %o_more, label %order_copy, label %order_end
order_end:
  %slack_any = icmp ult i64 %filled, %width
  br i1 %slack_any, label %slack, label %done
slack:
  %s = phi i64 [ %filled, %order_end ], [ %s_next, %slack ]
  %s_to = getelementptr i64, ptr %fields, i64 %s
  ; GC_STORE_AUDIT(INIT): a slot whose key is not evaluated yet, or no key's.
  store i64 {undefined}, ptr %s_to
  %s_next = add i64 %s, 1
  %s_more = icmp ult i64 %s_next, %width
  br i1 %s_more, label %slack, label %done
map_start:
  %map_at = getelementptr i8, ptr %way, i64 {map_at}
  %map = load i64, ptr %map_at
  %clear_any = icmp ult i64 %prefix_count, %width
  br i1 %clear_any, label %clear, label %map_copy
clear:
  %c = phi i64 [ %prefix_count, %map_start ], [ %c_next, %clear ]
  %c_to = getelementptr i64, ptr %fields, i64 %c
  ; GC_STORE_AUDIT(INIT): as the slack above.
  store i64 {undefined}, ptr %c_to
  %c_next = add i64 %c, 1
  %c_more = icmp ult i64 %c_next, %width
  br i1 %c_more, label %clear, label %map_copy
map_copy:
  %m = phi i64 [ 0, %map_start ], [ 0, %clear ], [ %m_next, %map_copy ]
  %m_rest = phi i64 [ %map, %map_start ], [ %map, %clear ], [ %m_rest_next, %map_copy ]
  %m_from = getelementptr i64, ptr %from, i64 %m
  %m_bits = load i64, ptr %m_from
  %m_slot = and i64 %m_rest, 255
  %m_to = getelementptr i64, ptr %fields, i64 %m_slot
  ; GC_STORE_AUDIT(INIT): an unpublished nursery birth.
  store i64 %m_bits, ptr %m_to
  %m_rest_next = lshr i64 %m_rest, 8
  %m_next = add i64 %m, 1
  %m_more = icmp ult i64 %m_next, %count
  br i1 %m_more, label %map_copy, label %done
done:
  %handle = ptrtoint ptr %born to i64
  ret i64 %handle
miss:
  ret i64 0
"#,
        kind_mask = KIND_MASK,
        bias = receiver_range::RECEIVER_BIAS as i64,
        span = receiver_range::RECEIVER_SPAN as i64,
        floor = receiver_range::HANDLE_FLOOR,
        object_type = crate::runtime_abi::GC_TYPE_OBJECT,
        cell = GC_HEADER_SIZE,
        shape_at = OBJECT_SHAPE_OFFSET,
        meta_at = object_meta_slot_offset_bytes(ctx.target_triple, HeaderForm::Meta),
        slots_at = object_slot_base_bytes(ctx.target_triple, HeaderForm::Meta),
        cursor_at = arena.offset,
        limit_at = arena.limit,
        row_mask = spread_table::ROWS - 1,
        row_shift = spread_table::ROW_BYTES.ilog2(),
        probes = spread_table::PROBES,
        prefix_spacing = spread_table::PREFIX_SPACING,
        literal_at = spread_table::LITERAL,
        plain_mask = !(spread_table::NOT_PLAIN as i64),
        packed_at = spread_table::HEADER,
        birth_at = spread_table::BIRTH,
        layout_word_at = spread_table::LAYOUT,
        facts_at = spread_table::FACTS,
        base_shift = spread_table::BASE,
        width_shift = spread_table::WIDTH,
        filled_shift = spread_table::FILLED,
        prefix_shift = spread_table::PREFIX,
        after_at = spread_table::AFTER,
        map_at = spread_table::MAP,
        no_slot = spread_table::NO_SLOT,
        optional = u64::from(spread_table::MAY_LACK_KEY) << spread_table::CHECK_BITS,
        shadowed = u64::from(spread_table::MAY_OVERFLOW) << spread_table::CHECK_BITS,
        hole = crate::nanbox::TAG_HOLE,
        undefined = TAG_UNDEFINED_I64,
    ));
    ctx.pending_helpers.push(f);
}
