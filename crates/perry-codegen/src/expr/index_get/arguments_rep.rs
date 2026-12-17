//! Rule R-ARGS-REP: the read arm of a binding that holds only `arguments`
//! objects (wpfacts `BindingFacts::args_only` → `ElisionFacts::arguments_locals`).
//!
//! The facts pick the lowering; the object's shape guards it. At `x.length`
//! and `x[i]` the arm tests the receiver for an arguments object on its birth
//! layout (pointer tag, heap band, ordinary-object type, not forwarded, and
//! the raw header word equal to the `ARGUMENTS` or `ARGUMENTS_STRICT` birth
//! word) and then loads named slot 0 or the element word. The raw word is the
//! whole proof of the birth layout (the runtime's `birth_word_strict`: an
//! added key sets the shadow bit, a delete, redefinition or prototype edit
//! restamps the word). A wrong fact costs the miss, never a wrong answer.
//!
//! Every miss is the site's existing lowering, unchanged: a mapped element
//! (a parameter cell pointer) and a hole leave too. The hit makes no call.

use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I1, I32, I64, I8};

/// The facts picked the arm for this receiver: a local whose every value is
/// an arguments object.
pub(crate) fn picked(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    matches!(object, Expr::LocalGet(id)
        if !ctx.wpfacts_off && ctx.wpfacts.arguments_locals.contains(id))
}

/// An open arm: the hit's value, the block it leaves from, and the merge.
/// While it is open the current block is the miss, where the caller lowers
/// its existing site; [`finish`] joins the two.
pub(crate) struct Arm {
    hit: String,
    hit_end: String,
    merge: usize,
}

/// `x.length` on the birth word: named slot 0.
pub(crate) fn begin_length(ctx: &mut FnCtx<'_>, obj_box: &str) -> Arm {
    let (raw, miss) = born_guard(ctx, obj_box, None);
    let blk = ctx.block();
    let off = perry_abi::ARGUMENTS_LENGTH_OFFSET.to_string();
    let addr = blk.add(I64, &raw, &off);
    let ptr = blk.inttoptr(I64, &addr);
    let hit = blk.load(DOUBLE, &ptr);
    open(ctx, hit, None, miss)
}

/// `x[i]` on the birth word: the element word, when `i` is an element of the
/// object (below the count its GC size gives) and the word is a plain value
/// (neither the hole nor a pointer, which may be a parameter cell). An
/// integer literal index is used as is; any other index must be a Number that
/// is an integer in `[0, 2^32 - 1)` (the guard tests the range before the
/// conversion, so the conversion never sees an out-of-range value).
/// `number`: the site wants a Number (a Number context that coerces only its
/// miss), so the hit is a plain Number word and every other word misses.
pub(crate) fn begin_index(
    ctx: &mut FnCtx<'_>,
    obj_box: &str,
    idx_d: &str,
    index: &Expr,
    number: bool,
) -> Arm {
    let constant = const_index(index);
    let idx_in_range = constant.is_none().then(|| {
        let blk = ctx.block();
        let ge0 = blk.fcmp("oge", idx_d, "0.0");
        let lt = blk.fcmp("olt", idx_d, "4294967295.0");
        blk.and(I1, &ge0, &lt)
    });
    let (raw, miss) = born_guard(ctx, obj_box, idx_in_range.as_deref());
    let elem_idx = ctx.new_block("argsrep.elem");
    let elem_l = ctx.block_label(elem_idx);
    let miss_l = ctx.block_label(miss);
    let blk = ctx.block();
    let (idx, is_int) = match constant {
        Some(n) => (n.to_string(), None),
        None => {
            let i = blk.fptosi(DOUBLE, idx_d, I64);
            let back = blk.sitofp(I64, &i, DOUBLE);
            (i, Some(blk.fcmp("oeq", &back, idx_d)))
        }
    };
    // Element `i` exists iff `i < (gc_size - GC_HEADER - ELEMENTS_OFFSET) / 8`,
    // that is `8 * i + ELEMENTS_OFFSET + 16 <= gc_size` (the runtime's
    // `arguments_element_count`; `gc_size` counts the 8-byte GC header).
    let size_addr = blk.sub(I64, &raw, "4");
    let size_ptr = blk.inttoptr(I64, &size_addr);
    let size = blk.load(I32, &size_ptr);
    let size = blk.zext(I32, &size, I64);
    let elems = perry_abi::ARGUMENTS_ELEMENTS_OFFSET as u64;
    let (elem_off, need) = match constant {
        Some(n) => (
            (elems + 8 * n).to_string(),
            (elems + 8 * n + 16).to_string(),
        ),
        None => {
            let scaled = blk.shl(I64, &idx, "3");
            let off = blk.add(I64, &scaled, &elems.to_string());
            let need = blk.add(I64, &off, "16");
            (off, need)
        }
    };
    let in_bounds = blk.icmp_ule(I64, &need, &size);
    let ok = match is_int {
        Some(is_int) => blk.and(I1, &is_int, &in_bounds),
        None => in_bounds,
    };
    blk.cond_br(&ok, &elem_l, &miss_l);
    ctx.current_block = elem_idx;
    let blk = ctx.block();
    let addr = blk.add(I64, &raw, &elem_off);
    let ptr = blk.inttoptr(I64, &addr);
    let word = blk.load(I64, &ptr);
    let plain = if number {
        crate::codegen::emit_plain_number_bits_test(blk, &word)
    } else {
        let not_hole = blk.icmp_ne(I64, &word, crate::nanbox::TAG_HOLE_I64);
        let tag = blk.lshr(I64, &word, "48");
        let not_ptr = blk.icmp_ne(I64, &tag, "32765");
        blk.and(I1, &not_hole, &not_ptr)
    };
    let blk = ctx.block();
    let hit = blk.bitcast_i64_to_double(&word);
    open(ctx, hit, Some(&plain), miss)
}

/// Close the arm with the value the miss computed (current block).
pub(crate) fn finish(ctx: &mut FnCtx<'_>, arm: Arm, miss_value: &str) -> String {
    let merge_l = ctx.block_label(arm.merge);
    let miss_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = arm.merge;
    ctx.block()
        .phi(DOUBLE, &[(&arm.hit, &arm.hit_end), (miss_value, &miss_end)])
}

/// A non-negative integer literal index that names an element (below 2^31).
fn const_index(index: &Expr) -> Option<u64> {
    let v = match index {
        Expr::Integer(i) => *i as f64,
        Expr::Number(n) => *n,
        _ => return None,
    };
    (v.fract() == 0.0 && (0.0..2_147_483_648.0).contains(&v)).then_some(v as u64)
}

/// The birth-word guard. Leaves the current block at the header-proven hit
/// path and returns the receiver's raw address and the miss block. `extra`
/// joins the entry test (the index range of a dynamic index).
fn born_guard(ctx: &mut FnCtx<'_>, obj_box: &str, extra: Option<&str>) -> (String, usize) {
    let header_idx = ctx.new_block("argsrep.header");
    let hit_idx = ctx.new_block("argsrep.hit");
    let miss_idx = ctx.new_cold_block("argsrep.miss");
    let header_l = ctx.block_label(header_idx);
    let hit_l = ctx.block_label(hit_idx);
    let miss_l = ctx.block_label(miss_idx);
    let floor =
        crate::target_layout::heap_addr_lower_bound_inclusive(ctx.target_triple).to_string();
    let ceiling =
        crate::target_layout::heap_addr_upper_bound_exclusive(ctx.target_triple).to_string();
    let tag_mask = crate::nanbox::i64_literal(crate::nanbox::TAG_MASK);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(obj_box);
    let raw = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
    let tag = blk.and(I64, &bits, &tag_mask);
    let is_ptr = blk.icmp_eq(I64, &tag, crate::nanbox::POINTER_TAG_I64);
    let above = blk.icmp_uge(I64, &raw, &floor);
    let below = blk.icmp_ult(I64, &raw, &ceiling);
    let ok = blk.and(I1, &is_ptr, &above);
    let mut ok = blk.and(I1, &ok, &below);
    if let Some(extra) = extra {
        ok = blk.and(I1, &ok, extra);
    }
    blk.cond_br(&ok, &header_l, &miss_l);

    ctx.current_block = header_idx;
    let blk = ctx.block();
    let type_addr = blk.sub(I64, &raw, "8");
    let type_ptr = blk.inttoptr(I64, &type_addr);
    let obj_type = blk.load(I8, &type_ptr);
    let is_object = crate::target_layout::emit_gc_type_is_object(blk, I8, &obj_type);
    let flags_addr = blk.sub(I64, &raw, "7");
    let flags_ptr = blk.inttoptr(I64, &flags_addr);
    let flags = blk.load(I8, &flags_ptr);
    let forwarded = blk.and(I8, &flags, "128");
    let not_forwarded = blk.icmp_eq(I8, &forwarded, "0");
    let word_addr = blk.add(I64, &raw, "4");
    let word_ptr = blk.inttoptr(I64, &word_addr);
    let word = blk.load(I32, &word_ptr);
    let born = emit_birth_word_test(blk, &word);
    let ok = blk.and(I1, &is_object, &not_forwarded);
    let ok = blk.and(I1, &ok, &born);
    blk.cond_br(&ok, &hit_l, &miss_l);
    ctx.current_block = hit_idx;
    (raw, miss_idx)
}

/// `word` is one of the two arguments birth words: one masked compare when
/// they differ in bit 0 only, else two compares.
fn emit_birth_word_test(blk: &mut crate::block::LlBlock, word: &str) -> String {
    let sloppy = perry_abi::native_layout_word("ARGUMENTS", 0);
    let strict = perry_abi::native_layout_word("ARGUMENTS_STRICT", 0);
    if sloppy ^ strict == 1 {
        let masked = blk.and(I32, word, &(!1u32 as i32).to_string());
        blk.icmp_eq(I32, &masked, &((sloppy & !1) as i32).to_string())
    } else {
        let a = blk.icmp_eq(I32, word, &(sloppy as i32).to_string());
        let b = blk.icmp_eq(I32, word, &(strict as i32).to_string());
        blk.or(I1, &a, &b)
    }
}

/// Leave the hit (`cond` false sends it to the miss after all) and make the
/// miss the current block.
fn open(ctx: &mut FnCtx<'_>, hit: String, cond: Option<&str>, miss: usize) -> Arm {
    let merge = ctx.new_block("argsrep.merge");
    let merge_l = ctx.block_label(merge);
    let miss_l = ctx.block_label(miss);
    let hit_end = ctx.block().label.clone();
    match cond {
        Some(c) => ctx.block().cond_br(c, &merge_l, &miss_l),
        None => ctx.block().br(&merge_l),
    }
    ctx.current_block = miss;
    Arm {
        hit,
        hit_end,
        merge,
    }
}
