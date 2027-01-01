//! The read of one code unit in the copy of a loop for strings that are not all
//! ASCII.

use std::cell::RefCell;

use super::Text;
use crate::expr::FnCtx;
use crate::types::{I1, I8, I64};

/// A unit index and a byte, in front of the loop as values and in it as slots.
pub(super) type Place = (String, String);

/// The code unit at `index`, which is inside the string.
///
/// Each read keeps the place it will most likely ask for next: a unit index and
/// the byte where the character of that unit starts. The payload is canonical
/// WTF-8 (the loop's entry test), so the first byte says how long the character
/// is, and all its bytes are there. The runtime answers for any other index and
/// for a character of two units (`js_string_utf16_unit_from_place`).
///
/// `places` gets the two slots; the caller fills them in front of the loop from
/// [`place_of_start`].
pub(super) fn unit_at_place(
    ctx: &mut FnCtx<'_>,
    text: &Text,
    index: &str,
    places: &RefCell<Vec<Place>>,
) -> String {
    let place_unit = ctx.func.alloca_entry(I64);
    let place_byte = ctx.func.alloca_entry(I64);
    let [lead, wide, short, one, two, three, call, done] = [
        "lead", "wide", "short", "one", "two", "three", "call", "done",
    ]
    .map(|name| {
        let idx = ctx.new_block(&format!("for.int_lane.unit.{name}"));
        (idx, ctx.block_label(idx))
    });
    let unit = ctx.block().load(I64, &place_unit);
    let byte = ctx.block().load(I64, &place_byte);
    let expected = ctx.block().icmp_eq(I64, index, &unit);
    ctx.block().cond_br(&expected, &lead.1, &call.1);

    let load = |ctx: &mut FnCtx<'_>, offset: &str| {
        let blk = ctx.block();
        let at = blk.add(I64, &byte, offset);
        let at = blk.gep_inbounds(I8, &text.bytes, &[(I64, &at)]);
        let value = blk.load(I8, &at);
        blk.zext(I8, &value, I64)
    };
    // `high << 6 | low`, with `low` a byte that continues a character.
    let join = |ctx: &mut FnCtx<'_>, high: &str, low: &str| {
        let blk = ctx.block();
        let high = blk.shl(I64, high, "6");
        let low = blk.and(I64, low, "63");
        blk.or(I64, &high, &low)
    };

    ctx.current_block = lead.0;
    let first = load(ctx, "0");
    let ascii = ctx.block().icmp_ult(I64, &first, "128");
    ctx.block().cond_br(&ascii, &one.1, &wide.1);

    ctx.current_block = wide.0;
    let kind = ctx.block().and(I64, &first, "240");
    let is_three = ctx.block().icmp_eq(I64, &kind, "224");
    ctx.block().cond_br(&is_three, &three.1, &short.1);

    // Neither: four bytes, or the place is the second half of such a pair.
    ctx.current_block = short.0;
    let kind = ctx.block().and(I64, &first, "224");
    let is_two = ctx.block().icmp_eq(I64, &kind, "192");
    ctx.block().cond_br(&is_two, &two.1, &call.1);

    ctx.current_block = one.0;
    let after_one = ctx.block().add(I64, &byte, "1");
    ctx.block().br(&done.1);

    ctx.current_block = two.0;
    let high = ctx.block().and(I64, &first, "31");
    let low = load(ctx, "1");
    let value_two = join(ctx, &high, &low);
    let after_two = ctx.block().add(I64, &byte, "2");
    ctx.block().br(&done.1);

    ctx.current_block = three.0;
    let high = ctx.block().and(I64, &first, "15");
    let middle = load(ctx, "1");
    let low = load(ctx, "2");
    let high = join(ctx, &high, &middle);
    let value_three = join(ctx, &high, &low);
    let after_three = ctx.block().add(I64, &byte, "3");
    ctx.block().br(&done.1);

    ctx.current_block = call.0;
    let args = [&text.handle, index, &unit, &byte].map(|value: &str| (I64, value));
    let blk = ctx.block();
    let both = blk.call(I64, "js_string_utf16_unit_from_place", &args);
    let value_call = blk.and(I64, &both, "65535");
    let after_call = blk.lshr(I64, &both, "16");
    blk.br(&done.1);

    ctx.current_block = done.0;
    let blk = ctx.block();
    let value = blk.phi(
        I64,
        &[
            (&first, &one.1),
            (&value_two, &two.1),
            (&value_three, &three.1),
            (&value_call, &call.1),
        ],
    );
    let after = blk.phi(
        I64,
        &[
            (&after_one, &one.1),
            (&after_two, &two.1),
            (&after_three, &three.1),
            (&after_call, &call.1),
        ],
    );
    let following = blk.add(I64, index, "1");
    blk.store(I64, &following, &place_unit);
    blk.store(I64, &after, &place_byte);
    places.borrow_mut().push((place_unit, place_byte));
    value
}

/// The place of the unit `start`, where the loop begins: found once in front of
/// the loop, or each of its reads would walk there. The beginning of the string
/// when `start` is not inside it.
pub(super) fn place_of_start(ctx: &mut FnCtx<'_>, text: &Text, start: &str) -> Place {
    let walk_idx = ctx.new_block("for.int_lane.start.walk");
    let done_idx = ctx.new_block("for.int_lane.start.done");
    let walk_label = ctx.block_label(walk_idx);
    let done_label = ctx.block_label(done_idx);
    let from_label = ctx.block().label.clone();
    let blk = ctx.block();
    let after_first = blk.icmp_sgt(I64, start, "0");
    let before_end = blk.icmp_slt(I64, start, &text.length);
    let inside = blk.and(I1, &after_first, &before_end);
    blk.cond_br(&inside, &walk_label, &done_label);

    ctx.current_block = walk_idx;
    let blk = ctx.block();
    let before = blk.sub(I64, start, "1");
    let args = [&text.handle, &before, "0", "0"].map(|value: &str| (I64, value));
    let both = blk.call(I64, "js_string_utf16_unit_from_place", &args);
    let found = blk.lshr(I64, &both, "16");
    blk.br(&done_label);

    ctx.current_block = done_idx;
    let blk = ctx.block();
    let unit = blk.phi(I64, &[("0", &from_label), (start, &walk_label)]);
    let byte = blk.phi(I64, &[("0", &from_label), (&found, &walk_label)]);
    (unit, byte)
}
