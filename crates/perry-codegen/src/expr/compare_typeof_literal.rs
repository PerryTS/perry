//! `typeof value === <literal>` lowered to an `i1` (split from `compare.rs`
//! to keep that file under the 2000-line cap; bodies moved verbatim).

use super::*;

/// perry-runtime `string/mod.rs` `KEY_OBJECT_KIND_MASK`: non-zero for an
/// asymmetric `KeyObject`, which is stored as a heap string.
const STRING_FLAG_KEY_OBJECT_KIND: &str = "96";

/// Top 16 bits of a NaN-box tag, as an `i64` literal.
fn top16(tag: u64) -> String {
    (tag >> 48).to_string()
}

/// The raw-word window the classifier checks last: top 16 bits zero and at
/// least `0x10000`, where an untagged typed-array pointer may sit (#654). Only
/// a registry lookup tells such a word from a Number.
fn raw_pointer_window(blk: &mut crate::block::LlBlock, bits: &str, top: &str) -> String {
    let top_zero = blk.icmp_eq(I64, top, "0");
    let above_floor = blk.icmp_uge(I64, bits, "65536");
    blk.and(I1, &top_zero, &above_floor)
}

/// `typeof v === "number"` (or `!==`), decided inline for every value
/// except the raw-pointer window.
///
/// The classifier (`classify_value_typeof`) answers from the tag alone for
/// every other word: `undefined` and the hole, `null`, the booleans, both
/// string tags, the V8 handle tag (object or function), `HANDLE_TAG` (object),
/// `POINTER_TAG` (object, function or symbol) and the BigInt tag are not
/// Numbers. Every other word reaches its final fallthrough, which answers
/// Number unless the word is in the raw-pointer window: plain doubles, the
/// INT32 tag, the other `0x7FFC` words and the other negative NaN prefixes.
/// So only that window keeps the call, and the two routes never disagree. No
/// double VALUE is ever special: Web Streams handles are `HANDLE_TAG` ids, so
/// 1048576 is a Number like any other.
fn lower_typeof_number_inline(ctx: &mut FnCtx<'_>, value: &str, negate: bool) -> String {
    let fast_idx = ctx.new_block("typeof.num.fast");
    let slow_idx = ctx.new_cold_block("typeof.num.slow");
    let merge_idx = ctx.new_block("typeof.num.merge");
    let fast_label = ctx.block_label(fast_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    let (bits, top) = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(value);
        let top = blk.lshr(I64, &bits, "48");
        let raw = raw_pointer_window(blk, &bits, &top);
        blk.cond_br(&raw, &slow_label, &fast_label);
        (bits, top)
    };
    ctx.current_block = fast_idx;
    let (fast_bit, fast_end) = {
        use crate::nanbox::*;
        let blk = ctx.block();
        // The tags 0x7FF9..=0x7FFF, one bit each from 0x7FF9: set for
        // short string, BigInt, V8 handle, pointer and string. 0x7FFC is
        // decided by value below; INT32 (0x7FFE) is a Number.
        let not_number_mask: u64 = [
            SHORT_STRING_TAG,
            BIGINT_TAG,
            JS_HANDLE_TAG,
            POINTER_TAG,
            STRING_TAG,
        ]
        .iter()
        .map(|t| 1u64 << ((t >> 48) - (SHORT_STRING_TAG >> 48)))
        .sum();
        let idx = blk.sub(I64, &top, &top16(SHORT_STRING_TAG));
        let in_band = blk.icmp_ult(I64, &idx, "7");
        let shift = blk.and(I64, &idx, "7");
        let shifted = blk.lshr(I64, &not_number_mask.to_string(), &shift);
        let bit = blk.and(I64, &shifted, "1");
        let band_bit = blk.icmp_ne(I64, &bit, "0");
        let band_not = blk.and(I1, &in_band, &band_bit);
        // undefined, null, false, true: TAG_UNDEFINED..=TAG_TRUE.
        let from_undefined = blk.sub(I64, &bits, TAG_UNDEFINED_I64);
        let immediate = blk.icmp_ult(
            I64,
            &from_undefined,
            &(TAG_TRUE - TAG_UNDEFINED + 1).to_string(),
        );
        let hole = blk.icmp_eq(I64, &bits, TAG_HOLE_I64);
        let handle = blk.icmp_eq(I64, &top, &top16(HANDLE_TAG));
        let a = blk.or(I1, &band_not, &immediate);
        let b = blk.or(I1, &hole, &handle);
        let not_number = blk.or(I1, &a, &b);
        let answer = if negate {
            not_number
        } else {
            blk.xor(I1, &not_number, "true")
        };
        let label = blk.label.clone();
        blk.br(&merge_label);
        (answer, label)
    };
    ctx.current_block = slow_idx;
    let (slow_bit, slow_end) = {
        let tag = ctx
            .block()
            .call(I32, "js_value_typeof_tag", &[(crate::types::DOUBLE, value)]);
        let bit = if negate {
            ctx.block().icmp_ne(I32, &tag, "3")
        } else {
            ctx.block().icmp_eq(I32, &tag, "3")
        };
        let blk = ctx.block();
        let label = blk.label.clone();
        blk.br(&merge_label);
        (bit, label)
    };
    ctx.current_block = merge_idx;
    ctx.block()
        .phi(I1, &[(&fast_bit, &fast_end), (&slow_bit, &slow_end)])
}

/// `typeof v === "symbol"` (or `!==`): only a `POINTER_TAG` word can be a
/// symbol (a `GC_TYPE_SYMBOL` cell, or a legacy string-kind cell that the
/// symbol registry knows), so every other word answers inline and a pointer
/// keeps the classifier.
fn lower_typeof_symbol_inline(ctx: &mut FnCtx<'_>, value: &str, negate: bool) -> String {
    let slow_idx = ctx.new_cold_block("typeof.sym.slow");
    let merge_idx = ctx.new_block("typeof.sym.merge");
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    let entry_end = {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(value);
        let top = blk.lshr(I64, &bits, "48");
        let pointer = blk.icmp_eq(I64, &top, &top16(crate::nanbox::POINTER_TAG));
        let label = blk.label.clone();
        blk.cond_br(&pointer, &slow_label, &merge_label);
        label
    };
    ctx.current_block = slow_idx;
    let (slow_bit, slow_end) = {
        let tag = ctx
            .block()
            .call(I32, "js_value_typeof_tag", &[(crate::types::DOUBLE, value)]);
        let bit = if negate {
            ctx.block().icmp_ne(I32, &tag, "7")
        } else {
            ctx.block().icmp_eq(I32, &tag, "7")
        };
        let blk = ctx.block();
        let label = blk.label.clone();
        blk.br(&merge_label);
        (bit, label)
    };
    ctx.current_block = merge_idx;
    let other = if negate { "true" } else { "false" };
    ctx.block()
        .phi(I1, &[(other, &entry_end), (&slow_bit, &slow_end)])
}

/// `typeof v === "string"` (or `!==`): either string tag, except a heap string
/// branded as an asymmetric `KeyObject`, whose `typeof` is `"object"`.
fn lower_typeof_string_inline(ctx: &mut FnCtx<'_>, value: &str, negate: bool) -> String {
    let heap_idx = ctx.new_block("typeof.str.heap");
    let merge_idx = ctx.new_block("typeof.str.merge");
    let heap_label = ctx.block_label(heap_idx);
    let merge_label = ctx.block_label(merge_idx);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(value);
    let top16 = blk.lshr(I64, &bits, "48");
    let short = blk.icmp_eq(I64, &top16, crate::nanbox::SHORT_STRING_TAG_TOP16_I64);
    let heap = blk.icmp_eq(I64, &top16, crate::nanbox::STRING_TAG_TOP16_I64);
    let string = blk.or(I1, &heap, &short);
    let addr = blk.and(I64, &bits, POINTER_MASK_I64);
    // A `STRING_TAG` value with a null or tiny payload has no header to read.
    let has_header = blk.icmp_ugt(I64, &addr, "4095");
    let readable = blk.and(I1, &heap, &has_header);
    let entry_end = blk.label.clone();
    blk.cond_br(&readable, &heap_label, &merge_label);

    ctx.current_block = heap_idx;
    let blk = ctx.block();
    let header = blk.inttoptr(I64, &addr);
    let flags_ptr = blk.gep_inbounds(I8, &header, &[(I64, STRING_HEADER_FLAGS_OFFSET)]);
    let flags = blk.load(I32, &flags_ptr);
    let kind = blk.and(I32, &flags, STRING_FLAG_KEY_OBJECT_KIND);
    let plain = blk.icmp_eq(I32, &kind, "0");
    let heap_end = blk.label.clone();
    blk.br(&merge_label);

    ctx.current_block = merge_idx;
    let blk = ctx.block();
    let is_string = blk.phi(I1, &[(&string, &entry_end), (&plain, &heap_end)]);
    if negate {
        blk.xor(I1, &is_string, "true")
    } else {
        is_string
    }
}

/// `typeof value === <literal>` as an `i1`.
///
/// The classifier (`classify_value_typeof` in `perry-runtime/src/builtins/
/// arithmetic.rs`) decides `undefined` (including the hole sentinel), the two
/// booleans and the BigInt tag with exact bit tests, and a string with its tag
/// plus one flags load (an asymmetric `KeyObject` is a branded heap string), so
/// `"undefined"`, `"boolean"`, `"string"` and `"bigint"` never need the call.
/// `"number"` calls only for the raw-pointer window, `"symbol"` only for a
/// pointer, and `"object"` and `"function"` read heap callability inline and
/// call only for a V8 handle, a heap string, a pointer below the handle floor
/// or the raw-pointer window.
pub(super) fn lower_typeof_literal_inline(
    ctx: &mut FnCtx<'_>,
    value: &str,
    expected_tag: u32,
    negate: bool,
) -> String {
    let exact = {
        let blk = ctx.block();
        match expected_tag {
            0 => {
                let bits = blk.bitcast_double_to_i64(value);
                let undefined = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
                let hole = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_HOLE_I64);
                Some(blk.or(I1, &undefined, &hole))
            }
            2 => Some(crate::codegen::emit_typed_i1_guard(blk, value)),
            // The BigInt tag is disjoint from every other kind.
            6 => {
                let bits = blk.bitcast_double_to_i64(value);
                let top = blk.lshr(I64, &bits, "48");
                Some(blk.icmp_eq(I64, &top, &top16(crate::nanbox::BIGINT_TAG)))
            }
            _ => None,
        }
    };
    if let Some(bit) = exact {
        return if negate {
            ctx.block().xor(I1, &bit, "true")
        } else {
            bit
        };
    }
    if expected_tag == 4 {
        return lower_typeof_string_inline(ctx, value, negate);
    }
    if expected_tag == 1 || expected_tag == 5 {
        return lower_typeof_object_inline(ctx, value, expected_tag, negate);
    }
    if expected_tag == 3 {
        return lower_typeof_number_inline(ctx, value, negate);
    }
    if expected_tag == 7 {
        return lower_typeof_symbol_inline(ctx, value, negate);
    }
    let tag = ctx
        .block()
        .call(I32, "js_value_typeof_tag", &[(crate::types::DOUBLE, value)]);
    let expected = expected_tag.to_string();
    if negate {
        ctx.block().icmp_ne(I32, &tag, &expected)
    } else {
        ctx.block().icmp_eq(I32, &tag, &expected)
    }
}
