//! Comparison operators.
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.

#[path = "compare_typeof_object.rs"]
mod typeof_object;
use super::nanbox_inline::{
    GROWING_STRING_BIT, emit_is_growing_string, emit_is_inline_string, may_equal_growing_string,
};
use typeof_object::lower_typeof_object_inline;

#[path = "compare_chain.rs"]
mod chain;
pub(crate) use chain::try_lower as try_lower_chain;

#[path = "compare_short_string.rs"]
mod short_string;

#[path = "compare_typeof_literal.rs"]
mod typeof_literal;
#[path = "compare_typeof_set.rs"]
mod typeof_set;

#[path = "compare_null_test.rs"]
mod null_test;
use typeof_literal::lower_typeof_literal_inline;

#[cfg(all(test, feature = "llvm-inprocess"))]
#[path = "emitted_operation_tests.rs"]
mod emitted_operation_tests;

use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::{CompareOp, Expr};

use crate::nanbox::POINTER_MASK_I64;
use crate::rooting::with_operands_rooted;
use crate::type_analysis::{
    expr_may_return_boxed_value_from_raw_f64_fallback, is_bigint_expr, is_bool_expr,
    is_declared_string_expr, is_numeric_expr, is_string_claim, is_string_expr,
};
use crate::types::{DOUBLE, I1, I8, I32, I64};

use super::{FnCtx, lend_str_handle, lower_expr, lower_expr_value};
use crate::native_value::{LoweredValue, MaterializationReason, NativeRep, materialize_js_value};

/// Runtime ABI values returned by `js_value_typeof_tag`. The classifier owns
/// Perry's representation exceptions; this table merely maps the eight
/// ECMAScript result strings to that stable integer ABI.
pub(crate) fn typeof_literal_tag(literal: &str) -> Option<u32> {
    match literal {
        "undefined" => Some(0),
        "object" => Some(1),
        "boolean" => Some(2),
        "number" => Some(3),
        "string" => Some(4),
        "function" => Some(5),
        "bigint" => Some(6),
        "symbol" => Some(7),
        _ => None,
    }
}

/// Recognize literal `typeof` comparisons that can use the integer classifier.
///
/// `Expr::TypeOf` folds some operand shapes to a compile-time answer (see
/// `literals_vars::typeof_compile_time_answer`) because their runtime
/// representation collides with another tag; those keep the string route.
/// Every other operand is lowered exactly as `typeof` lowers it and then
/// classified at runtime, so replacing the returned string with the same
/// classifier's integer tag changes no semantic route.
fn typeof_literal_pair<'a>(
    ctx: &FnCtx<'_>,
    left: &'a Expr,
    right: &'a Expr,
) -> Option<(&'a Expr, u32)> {
    match (left, right) {
        (Expr::TypeOf(operand), Expr::String(literal))
        | (Expr::String(literal), Expr::TypeOf(operand))
            if super::literals_vars::typeof_compile_time_answer(ctx, operand).is_none() =>
        {
            typeof_literal_tag(literal).map(|tag| (operand.as_ref(), tag))
        }
        _ => None,
    }
}

/// True only when compiler-owned initializer provenance establishes that this
/// expression currently contains a Symbol identity.
///
/// This deliberately does not consult an erased TypeScript `symbol`
/// annotation: `const s: symbol = value as any` is legal source and may hold a
/// moving object at runtime. Fresh `Symbol()` values use system `gc_malloc`
/// storage (reclaimable but non-moving), while `Symbol.for()` values are
/// process-lifetime `Box` allocations. Therefore a proven Symbol can equal
/// another JS value iff their NaN-boxed pointer bits are identical.
/// A declared class named as a value (`Expr::ClassRef`): its pinned function
/// object (`js_class_value`).
fn is_class_value_expr(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    matches!(expr, Expr::ClassRef(name) if ctx.class_ids.contains_key(name))
}

pub(crate) fn is_proven_symbol_expr(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::SymbolNew(_) | Expr::SymbolFor(_) | Expr::WellKnownSymbol(_) => true,
        Expr::LocalGet(id) => {
            matches!(ctx.stable_local_type_proof(id), Some(HirType::Symbol))
                || (!ctx.reassigned_locals.contains(id)
                    && matches!(
                        ctx.module_global_proven_types.get(id),
                        Some(HirType::Symbol)
                    ))
        }
        _ => false,
    }
}

/// Repsel Phase 3a shared dispatch for the canonical-Str compare arms:
/// lower both operands' bits, branch on "both heap `STRING_TAG`", call
/// `heap_fn(handle, handle)` on the hot arm and `boxed_fn(box, box)` on the
/// mixed/SSO/lie arm, and phi the i32 result. The caller applies its own
/// predicate tail (`!= 0` select for equality, signed compare for
/// relational).
fn canonical_str_cmp_dispatch(
    ctx: &mut FnCtx<'_>,
    l: &str,
    r: &str,
    heap_fn: &str,
    boxed_fn: &str,
    prefix: &str,
) -> String {
    let l_bits = ctx.block().bitcast_double_to_i64(l);
    let r_bits = ctx.block().bitcast_double_to_i64(r);
    let l_tag = ctx.block().lshr(I64, &l_bits, "48");
    let r_tag = ctx.block().lshr(I64, &r_bits, "48");
    // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
    let l_heap = ctx
        .block()
        .icmp_eq(I64, &l_tag, crate::nanbox::STRING_TAG_TOP16_I64);
    let r_heap = ctx
        .block()
        .icmp_eq(I64, &r_tag, crate::nanbox::STRING_TAG_TOP16_I64);
    let both_heap = ctx.block().and(crate::types::I1, &l_heap, &r_heap);

    let heap_idx = ctx.new_block(&format!("{prefix}.heap"));
    let boxed_idx = ctx.new_block(&format!("{prefix}.boxed"));
    let merge_idx = ctx.new_block(&format!("{prefix}.merge"));
    let heap_label = ctx.block_label(heap_idx);
    let boxed_label = ctx.block_label(boxed_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&both_heap, &heap_label, &boxed_label);

    ctx.current_block = heap_idx;
    let l_handle = ctx.block().and(I64, &l_bits, POINTER_MASK_I64);
    let r_handle = ctx.block().and(I64, &r_bits, POINTER_MASK_I64);
    let res_heap = ctx
        .block()
        .call(I32, heap_fn, &[(I64, &l_handle), (I64, &r_handle)]);
    let heap_pred = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = boxed_idx;
    let res_boxed = ctx.block().call(I32, boxed_fn, &[(DOUBLE, l), (DOUBLE, r)]);
    let boxed_pred = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    ctx.block()
        .phi(I32, &[(&res_heap, &heap_pred), (&res_boxed, &boxed_pred)])
}

/// `StringHeader` field offsets, duplicated from
/// `perry-runtime::string::STRING_HEADER_ABI_MATCHES_CODEGEN` (which asserts
/// them at the definition, so a layout change fails the runtime build rather
/// than silently miscompiling these loads). The same three numbers
/// `lower_string_method/char_code_at.rs` pins.
const STRING_HEADER_BYTE_LEN_OFFSET: &str = "4";
const STRING_HEADER_SIZE: usize = 20;
/// `StringHeader.flags` (perry-runtime `string/mod.rs`: after `utf16_len`,
/// `byte_len`, `capacity`, `refcount`).
const STRING_HEADER_FLAGS_OFFSET: &str = "16";
/// perry-runtime `string/intern.rs` `PROPERTY_ATOM`: the one atom of its text
/// in this agent.
const STRING_FLAG_PROPERTY_ATOM: &str = "8";
/// perry-runtime `string/intern.rs` `INTERN_MAX_BYTE_LEN`.
const STRING_INTERN_MAX_BYTE_LEN: usize = 64;

/// The SSO (`SHORT_STRING_TAG`) immediate for `bytes`, or `None` when the
/// literal is too long to have one. The encoding is canonical — length in bits
/// 40..=47, bytes little-endian in bits 0..=39, everything else zero — which is
/// what `JSValue::try_short_string` builds and what `js_jsvalue_equals`'s "both
/// SSO ⇒ the bits decide" fast path already relies on.
pub(super) fn sso_immediate(bytes: &[u8]) -> Option<u64> {
    if bytes.len() > 5 {
        return None;
    }
    let mut payload = 0u64;
    for (i, &b) in bytes.iter().enumerate() {
        payload |= (b as u64) << (i * 8);
    }
    Some(crate::nanbox::SHORT_STRING_TAG | ((bytes.len() as u64) << 40) | payload)
}

/// LLVM `i8` literals are signed, so a byte >= 0x80 must be written in its
/// two's-complement form.
pub(super) fn i8_literal(b: u8) -> String {
    (b as i8).to_string()
}

/// Inline ECMAScript `===` against a compile-time string literal.
///
/// The motivating shape is a tree-walking interpreter's tag dispatch —
/// `n.kind === "num"`, `n.op === "+"` — where the operand is `any`-typed, so
/// every comparison became a `js_eq` -> `js_jsvalue_equals` call pair (~21% of
/// `gc-handoff/apps/interp.ts`). The literal side makes the dispatch decidable
/// inline, because *both* of a string's runtime representations are known at
/// compile time:
///
/// * the pooled heap `StringHeader` — one per literal per module, see
///   `crate::strings` — so **pointer identity** settles the true case in one
///   `icmp`. Every `{ kind: "num" }` object literal stores that same pooled
///   pointer, and GC evacuation rewrites the pool root and the object slot
///   together, so identity survives collection;
/// * the SSO immediate, a compile-time constant for literals of <= 5 bytes.
///   `charAt` and `JSON.parse` hand back SSO values, and `"+" === "+"` across
///   those two representations has to be true.
///
/// Everything else is decided by type: a value whose tag is not `STRING_TAG`
/// can never be `===` a string (a boxed `new String("x")` is `POINTER_TAG`, and
/// correctly unequal), and a heap string whose `byte_len` or whose first / last
/// byte differs from the literal's is unequal without reading a byte the length
/// check has not already proved the header owns. A three-byte literal is
/// settled by its one remaining middle byte, and a 4..=16-byte literal by two
/// overlapping word compares against compile-time constants; only a
/// same-length heap string of a longer literal reaches `js_string_equals`.
///
/// Returns an `i1` that is true iff the two operands are `===`.
/// The string-literal members of `e`'s declared type when that type is a
/// union of string literals (empty otherwise, and with
/// `PERRY_UNBOXED_CLASS_FIELDS=0`).
fn literal_union_members(ctx: &FnCtx<'_>, e: &Expr) -> Vec<String> {
    if crate::stmt::this_field_fast_off() {
        return Vec::new();
    }
    match crate::type_analysis::static_type_of(ctx, e) {
        Some(perry_hir::types::Type::Union(members)) => {
            let lits: Vec<String> = members
                .iter()
                .filter_map(|m| match m {
                    perry_hir::types::Type::StringLiteral(s) => Some(s.clone()),
                    _ => None,
                })
                .collect();
            if lits.len() == members.len() {
                lits
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
}

pub(crate) fn lower_string_literal_strict_eq(
    ctx: &mut FnCtx<'_>,
    val: &str,
    lit_box: &str,
    lit: &str,
) -> String {
    lower_string_literal_strict_eq_with_others(ctx, val, lit_box, lit, &[])
}

/// [`lower_string_literal_strict_eq`], plus `others`: boxed pool handles of
/// literals with different bytes. A value identical to one of them is
/// unequal, decided right after the identity test.
pub(crate) fn lower_string_literal_strict_eq_with_others(
    ctx: &mut FnCtx<'_>,
    val: &str,
    lit_box: &str,
    lit: &str,
    others: &[String],
) -> String {
    let bytes = lit.as_bytes().to_vec();
    let n = bytes.len();

    let bits = ctx.block().bitcast_double_to_i64(val);
    // The identity and atom tests below are against the pooled heap string
    // (the property atom of this spelling). A short ASCII literal's value is
    // its inline string, which the SSO arm tests, so take the pool handle.
    let lit_box = if sso_immediate(&bytes).is_some() && lit.is_ascii() {
        let idx = ctx.strings.intern(lit);
        let handle_global = format!("@{}", ctx.strings.entry(idx).handle_global);
        ctx.block().load(crate::types::DOUBLE, &handle_global)
    } else {
        lit_box.to_string()
    };
    let lit_bits = ctx.block().bitcast_double_to_i64(&lit_box);

    // Blocks, in the order control flows through them. Only the ones this
    // literal's length needs are created — an empty block would have no
    // terminator and fail the LLVM verifier.
    // Literals of 4..=16 bytes are compared as two overlapping little-endian
    // words that together cover every byte the length check proved present.
    let words = (4..=16).contains(&n);
    let sso_idx = sso_immediate(&bytes).map(|_| ctx.new_block("streqlit.sso"));
    let tag_idx = ctx.new_block("streqlit.tag");
    let len_idx = ctx.new_block("streqlit.len");
    let words_idx = words.then(|| ctx.new_block("streqlit.words"));
    let b0_idx = (n >= 1 && !words).then(|| ctx.new_block("streqlit.b0"));
    let bl_idx = (n >= 2 && !words).then(|| ctx.new_block("streqlit.bl"));
    let bm_idx = (n == 3).then(|| ctx.new_block("streqlit.bm"));
    let slow_idx = (n > 16).then(|| ctx.new_cold_block("streqlit.slow"));
    let growing_idx =
        may_equal_growing_string(n).then(|| ctx.new_cold_block("streqlit.growing.test"));
    let true_idx = ctx.new_block("streqlit.true");
    let false_idx = ctx.new_block("streqlit.false");
    let merge_idx = ctx.new_block("streqlit.merge");

    let tag_l = ctx.block_label(tag_idx);
    let len_l = ctx.block_label(len_idx);
    let true_l = ctx.block_label(true_idx);
    let false_l = ctx.block_label(false_idx);
    let merge_l = ctx.block_label(merge_idx);
    let sso_l = sso_idx.map(|i| ctx.block_label(i));
    let b0_l = b0_idx.map(|i| ctx.block_label(i));
    let bl_l = bl_idx.map(|i| ctx.block_label(i));
    let bm_l = bm_idx.map(|i| ctx.block_label(i));
    let slow_l = slow_idx.map(|i| ctx.block_label(i));

    // Entry: pooled-pointer identity. This is the hot true case — the value
    // under test and the literal are the same pool entry.
    let ident = ctx.block().icmp_eq(I64, &bits, &lit_bits);
    let after_ident = sso_l.clone().unwrap_or_else(|| tag_l.clone());
    if others.is_empty() {
        ctx.block().cond_br(&ident, &true_l, &after_ident);
    } else {
        let other_idx = ctx.new_block("streqlit.others");
        let other_l = ctx.block_label(other_idx);
        ctx.block().cond_br(&ident, &true_l, &other_l);
        ctx.current_block = other_idx;
        let mut any: Option<String> = None;
        for other in others {
            let other_bits = ctx.block().bitcast_double_to_i64(other);
            let hit = ctx.block().icmp_eq(I64, &bits, &other_bits);
            any = Some(match any {
                Some(prev) => ctx.block().or(I1, &prev, &hit),
                None => hit,
            });
        }
        let any = any.expect("non-empty others");
        ctx.block().cond_br(&any, &false_l, &after_ident);
    }

    // SSO immediate: equal => true. SSO but a *different* immediate => the
    // encoding is canonical, so the contents differ; the tag block below
    // reports that as false, since SSO is not `STRING_TAG`.
    if let Some(idx) = sso_idx {
        let imm = crate::nanbox::i64_literal(sso_immediate(&bytes).unwrap());
        ctx.current_block = idx;
        let sso_eq = ctx.block().icmp_eq(I64, &bits, &imm);
        ctx.block().cond_br(&sso_eq, &true_l, &tag_l);
    }

    // Neither the pooled pointer nor the SSO form: only a *heap* string can
    // still be equal. Every other tag — number, int32, pointer (including a
    // boxed String wrapper), bigint, null/undefined/bool, SSO with different
    // bytes — is a different ECMAScript value.
    ctx.current_block = tag_idx;
    let tag = ctx.block().lshr(I64, &bits, "48");
    let is_heap = ctx
        .block()
        .icmp_eq(I64, &tag, crate::nanbox::STRING_TAG_TOP16_I64);
    let hp = ctx.block().and(I64, &bits, POINTER_MASK_I64);
    // The floor `safe_load_i32_from_ptr` uses: a `STRING_TAG` value with a null
    // or tiny payload is not a dereferenceable header.
    let hp_ok = ctx.block().icmp_ugt(I64, &hp, "4095");
    let heap_ok = ctx.block().and(I1, &is_heap, &hp_ok);
    let not_heap_l = growing_idx.map_or_else(|| false_l.clone(), |i| ctx.block_label(i));
    // A literal the pool atomises (non-empty UTF-8 of at most
    // `INTERN_MAX_BYTE_LEN` bytes, `js_string_pool_atom`) IS the one property
    // atom of its spelling in this agent. A heap string that is also a
    // property atom but failed the identity test above therefore has
    // different bytes: unequal on one flags load, before the length and byte
    // compares.
    let atom_lit = !crate::stmt::this_field_fast_off()
        && (1..=STRING_INTERN_MAX_BYTE_LEN).contains(&n)
        && std::str::from_utf8(&bytes).is_ok();
    if atom_lit {
        let atom_idx = ctx.new_block("streqlit.atom");
        let atom_l = ctx.block_label(atom_idx);
        ctx.block().cond_br(&heap_ok, &atom_l, &not_heap_l);
        ctx.current_block = atom_idx;
        let hdr = ctx.block().inttoptr(I64, &hp);
        let flags_ptr = ctx
            .block()
            .gep_inbounds(I8, &hdr, &[(I64, STRING_HEADER_FLAGS_OFFSET)]);
        let flags = ctx.block().load(I32, &flags_ptr);
        let atom_bit = ctx.block().and(I32, &flags, STRING_FLAG_PROPERTY_ATOM);
        let is_atom = ctx.block().icmp_ne(I32, &atom_bit, "0");
        ctx.block().cond_br(&is_atom, &false_l, &len_l);
    } else {
        ctx.block().cond_br(&heap_ok, &len_l, &not_heap_l);
    }

    // `byte_len` is the pool's `value.len()`, hence a compile-time constant.
    ctx.current_block = len_idx;
    let hdr_ptr = ctx.block().inttoptr(I64, &hp);
    let blen_ptr = ctx
        .block()
        .gep_inbounds(I8, &hdr_ptr, &[(I64, STRING_HEADER_BYTE_LEN_OFFSET)]);
    let blen = ctx.block().load(I32, &blen_ptr);
    let len_ok = ctx.block().icmp_eq(I32, &blen, &n.to_string());
    let words_l = words_idx.map(|i| ctx.block_label(i));
    let after_len = words_l
        .clone()
        .or_else(|| b0_l.clone())
        .unwrap_or_else(|| true_l.clone());
    ctx.block().cond_br(&len_ok, &after_len, &false_l);

    // 4..=16 bytes: the first and last word (4 or 8 bytes each, overlapping
    // when `n` is not a multiple) are compile-time constants. Equal words
    // cover every byte, so this decides the comparison without
    // `js_string_equals`.
    if let Some(idx) = words_idx {
        ctx.current_block = idx;
        let (ty, width) = if n >= 8 { (I64, 8) } else { (I32, 4) };
        let word = |at: usize| -> String {
            let mut buf = [0u8; 8];
            buf[..width].copy_from_slice(&bytes[at..at + width]);
            if width == 8 {
                (u64::from_le_bytes(buf) as i64).to_string()
            } else {
                (u32::from_le_bytes(buf[..4].try_into().unwrap()) as i32).to_string()
            }
        };
        let head_p =
            ctx.block()
                .gep_inbounds(I8, &hdr_ptr, &[(I64, &STRING_HEADER_SIZE.to_string())]);
        let head = ctx.block().load_aligned(ty, &head_p, 1);
        let head_ok = ctx.block().icmp_eq(ty, &head, &word(0));
        let tail_off = (STRING_HEADER_SIZE + n - width).to_string();
        let tail_p = ctx.block().gep_inbounds(I8, &hdr_ptr, &[(I64, &tail_off)]);
        let tail = ctx.block().load_aligned(ty, &tail_p, 1);
        let tail_ok = ctx.block().icmp_eq(ty, &tail, &word(n - width));
        let ok = ctx.block().and(I1, &head_ok, &tail_ok);
        ctx.block().cond_br(&ok, &true_l, &false_l);
    }

    // First and last byte. Both sit inside the `n` bytes the length check just
    // proved this header owns, so the loads need no further guard. For n <= 2
    // they settle the answer outright.
    if let Some(idx) = b0_idx {
        ctx.current_block = idx;
        let off = STRING_HEADER_SIZE.to_string();
        let p = ctx.block().gep_inbounds(I8, &hdr_ptr, &[(I64, &off)]);
        let b = ctx.block().load(I8, &p);
        let ok = ctx.block().icmp_eq(I8, &b, &i8_literal(bytes[0]));
        let next = bl_l.clone().unwrap_or_else(|| true_l.clone());
        ctx.block().cond_br(&ok, &next, &false_l);
    }
    if let Some(idx) = bl_idx {
        ctx.current_block = idx;
        let off = (STRING_HEADER_SIZE + n - 1).to_string();
        let p = ctx.block().gep_inbounds(I8, &hdr_ptr, &[(I64, &off)]);
        let b = ctx.block().load(I8, &p);
        let ok = ctx.block().icmp_eq(I8, &b, &i8_literal(bytes[n - 1]));
        let next = bm_l
            .clone()
            .or_else(|| slow_l.clone())
            .unwrap_or_else(|| true_l.clone());
        ctx.block().cond_br(&ok, &next, &false_l);
    }

    // A three-byte string has exactly one byte left after the endpoint
    // checks. Comparing it here completely decides the hot discriminant
    // shape (`cmd.type === "set"`) without entering `js_string_equals` and
    // its general-length `memcmp` path. The prior length check proves this
    // byte is present in the payload.
    if let Some(idx) = bm_idx {
        ctx.current_block = idx;
        let off = (STRING_HEADER_SIZE + 1).to_string();
        let p = ctx.block().gep_inbounds(I8, &hdr_ptr, &[(I64, &off)]);
        let b = ctx.block().load(I8, &p);
        let ok = ctx.block().icmp_eq(I8, &b, &i8_literal(bytes[1]));
        ctx.block().cond_br(&ok, &true_l, &false_l);
    }

    // Same length, same endpoints, different pointer: literals of four or
    // more bytes still need a real content compare.
    // Both operands are proven heap `StringHeader*` here, so this is the narrow
    // two-pointer helper, not the generic value-equality tower.
    let slow_arm = slow_idx.map(|idx| {
        ctx.current_block = idx;
        let rp = ctx.block().and(I64, &lit_bits, POINTER_MASK_I64);
        let res = ctx
            .block()
            .call(I32, "js_string_equals", &[(I64, &hp), (I64, &rp)]);
        let bit = ctx.block().icmp_ne(I32, &res, "0");
        let pred = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        (bit, pred)
    });
    let growing_arm = growing_idx.map(|idx| {
        ctx.current_block = idx;
        let growing = emit_is_growing_string(ctx.block(), &bits);
        let call_idx = ctx.new_cold_block("streqlit.growing");
        let call_l = ctx.block_label(call_idx);
        ctx.block().cond_br(&growing, &call_l, &false_l);
        ctx.current_block = call_idx;
        let res = ctx.block().call(
            I32,
            "js_string_equals_value",
            &[(DOUBLE, val), (DOUBLE, &lit_box)],
        );
        let bit = ctx.block().icmp_ne(I32, &res, "0");
        let pred = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        (bit, pred)
    });

    ctx.current_block = true_idx;
    let true_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = false_idx;
    let false_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = merge_idx;
    let mut incoming: Vec<(&str, &str)> = vec![("true", &true_pred), ("false", &false_pred)];
    for (bit, pred) in slow_arm.iter().chain(&growing_arm) {
        incoming.push((bit, pred));
    }
    ctx.block().phi(I1, &incoming)
}

/// Inline strict equality (`===`/`!==`) for operands whose kinds are not
/// both statically known. It is an exact restatement of `js_jsvalue_equals`
/// over the NaN-boxed bits, not an approximation, and only the pairs whose
/// answer depends on more than the bits reach `js_eq`:
///
/// * **identical bits** ⇒ equal, unless the word is a numeric NaN
///   (`NaN !== NaN`). Tagged words (immediates, pointers, SSO strings,
///   HANDLE_TAG ids) stay equal to themselves although they are NaN doubles.
/// * **two plain numbers, different bits** ⇒ `fcmp oeq` (`+0 === -0`).
/// * **different bits, otherwise** ⇒ unequal, except for the pairs listed in
///   [`emit_strict_eq_needs_helper`]: two BigInts (value), a heap string
///   against any string (content), and two `POINTER_TAG` words (forwarding
///   identity). Not every pointer-tag payload is a GC allocation (registered
///   symbols are process-lifetime `Box` allocations without a `GcHeader`), so
///   generated code cannot read a header to settle a pointer pair itself.
///
/// So `x !== null`, `x === undefined`, `x === true`, `obj === sym`,
/// `obj === 1`, `"ab" === obj` and every other mixed-type pair are decided
/// with tag compares and no call. `ordinary_identity` (one operand is a
/// compiler-proven ordinary object allocation, never a forwarding stub)
/// additionally settles a pointer pair as unequal.
///
/// Returns an i64 holding `TAG_TRUE`/`TAG_FALSE` (or `js_eq`'s own tagged
/// boolean), i.e. the same value the bare call produced.
/// All unboxed IEEE doubles, including NaNs. Boxed values occupy the
/// sign-closed tag band (the positive tags and `HANDLE_TAG`'s negative
/// mirror), so the shared plain-number test rejects them. The ordered fcmp
/// predicates below already make NaN unequal and unordered, so a NaN does
/// not need the coercing helper.
fn emit_is_unboxed_number(ctx: &mut FnCtx<'_>, bits: &str) -> String {
    crate::codegen::emit_plain_number_bits_test(ctx.block(), bits)
}

/// Dynamic-operand comparison with an inline plain-number fast path.
///
/// When both NaN-boxed operands are ordinary doubles the result is
/// `select(fcmp <pred> l, r, TAG_TRUE, TAG_FALSE)`. Relational comparisons
/// also handle two heap strings directly, using checked short ASCII words
/// or the UTF-16 helper. Mixed values and objects with coercion hooks retain
/// `helper`, which owns the full ECMAScript semantics.
/// `helper_takes_bits` selects the `(i64, i64) -> i64` helper ABI
/// (`js_eq`, `js_loose_eq`) over the `(double, double) -> double` one
/// (`js_rel_*`). Returns the NaN-boxed boolean as i64 bits.
fn lower_dynamic_compare_bits(
    ctx: &mut FnCtx<'_>,
    l: &str,
    r: &str,
    pred: &str,
    helper: &str,
    helper_takes_bits: bool,
) -> (String, Option<String>) {
    // R-COND-I1: a relational compare a branch tests (`lower_test`) also
    // answers its truthiness as the `i1` each arm already has, so the branch
    // does not re-test the merged boxed Boolean.
    let want_bit = !helper_takes_bits && ctx.truthy_call_result_requested;
    let l_bits = ctx.block().bitcast_double_to_i64(l);
    let r_bits = ctx.block().bitcast_double_to_i64(r);
    let l_plain = emit_is_unboxed_number(ctx, &l_bits);
    let r_plain = emit_is_unboxed_number(ctx, &r_bits);
    let both_plain = ctx.block().and(I1, &l_plain, &r_plain);

    let fast_idx = ctx.new_block("dyncmp.num");
    let slow_idx = ctx.new_cold_block("dyncmp.slow");
    let merge_idx = ctx.new_block("dyncmp.merge");
    let fast_l = ctx.block_label(fast_idx);
    let slow_l = ctx.block_label(slow_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(&both_plain, &fast_l, &slow_l);

    ctx.current_block = fast_idx;
    let bit = ctx.block().fcmp(pred, l, r);
    let fast_bit = bit.clone();
    let fast_res = ctx.block().select(
        I1,
        &bit,
        I64,
        crate::nanbox::TAG_TRUE_I64,
        crate::nanbox::TAG_FALSE_I64,
    );
    let fast_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = slow_idx;
    let mut string_incoming = None;
    if !helper_takes_bits {
        // Relational comparisons of two heap strings cannot run coercion
        // hooks. Guard their representation here and call the shared UTF-16
        // comparator directly; mixed values and inline strings retain the
        // complete relational helper below.
        let l_tag = ctx.block().lshr(I64, &l_bits, "48");
        let r_tag = ctx.block().lshr(I64, &r_bits, "48");
        let l_string = ctx
            .block()
            .icmp_eq(I64, &l_tag, crate::nanbox::STRING_TAG_TOP16_I64);
        let r_string = ctx
            .block()
            .icmp_eq(I64, &r_tag, crate::nanbox::STRING_TAG_TOP16_I64);
        let tags_match = ctx.block().and(I1, &l_string, &r_string);
        let a = ctx.block().and(I64, &l_bits, POINTER_MASK_I64);
        let b = ctx.block().and(I64, &r_bits, POINTER_MASK_I64);
        // Keep the boxed helper's legacy null-string view semantics.
        let a_present = ctx.block().icmp_ne(I64, &a, "0");
        let b_present = ctx.block().icmp_ne(I64, &b, "0");
        let both_present = ctx.block().and(I1, &a_present, &b_present);
        let both_strings = ctx.block().and(I1, &tags_match, &both_present);
        let string_idx = ctx.new_block("dyncmp.string");
        let coerce_idx = ctx.new_cold_block("dyncmp.coerce");
        let string_label = ctx.block_label(string_idx);
        let coerce_label = ctx.block_label(coerce_idx);
        ctx.block()
            .cond_br(&both_strings, &string_label, &coerce_label);

        ctx.current_block = string_idx;
        let order = short_string::heap_string_order(ctx, &a, &b);
        let bit = match pred {
            "olt" => ctx.block().icmp_slt(I32, &order, "0"),
            "ole" => ctx.block().icmp_sle(I32, &order, "0"),
            "ogt" => ctx.block().icmp_sgt(I32, &order, "0"),
            "oge" => ctx.block().icmp_sge(I32, &order, "0"),
            _ => unreachable!("non-relational helper uses the boxed-bits ABI"),
        };
        let result = ctx.block().select(
            I1,
            &bit,
            I64,
            crate::nanbox::TAG_TRUE_I64,
            crate::nanbox::TAG_FALSE_I64,
        );
        let predecessor = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        string_incoming = Some((result, bit, predecessor));
        ctx.current_block = coerce_idx;
    }
    let slow_res = if helper_takes_bits {
        ctx.block()
            .call(I64, helper, &[(I64, &l_bits), (I64, &r_bits)])
    } else {
        let boxed = ctx
            .block()
            .call(DOUBLE, helper, &[(DOUBLE, l), (DOUBLE, r)]);
        ctx.block().bitcast_double_to_i64(&boxed)
    };
    let slow_bit = want_bit.then(|| {
        ctx.block()
            .icmp_eq(I64, &slow_res, crate::nanbox::TAG_TRUE_I64)
    });
    let slow_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = merge_idx;
    let mut incoming = vec![
        (&fast_res[..], &fast_pred[..]),
        (&slow_res[..], &slow_pred[..]),
    ];
    if let Some((result, _, predecessor)) = &string_incoming {
        incoming.push((&result[..], &predecessor[..]));
    }
    let bits = ctx.block().phi(I64, &incoming);
    let branch_bit = slow_bit.map(|slow_bit| {
        let mut incoming = vec![
            (&fast_bit[..], &fast_pred[..]),
            (&slow_bit[..], &slow_pred[..]),
        ];
        if let Some((_, bit, predecessor)) = &string_incoming {
            incoming.push((&bit[..], &predecessor[..]));
        }
        ctx.block().phi(I1, &incoming)
    });
    (bits, branch_bit)
}

/// Hand a relational compare's `i1` to the branch that requested it
/// (`truthy_call_result_requested`, `lower_expr_with_truthy`), keyed by the
/// boxed result's SSA name.
/// `l <op> r` on two evaluated JS values, as a boxed Boolean: two plain
/// Numbers compare inline, everything else through the operator's runtime
/// helper (the generic semantics: ToPrimitive, strings, BigInts).
pub(super) fn lower_js_values(ctx: &mut FnCtx<'_>, op: CompareOp, l: &str, r: &str) -> String {
    let (pred, helper, takes_bits) = match op {
        CompareOp::Lt => ("olt", "js_rel_lt", false),
        CompareOp::Le => ("ole", "js_rel_le", false),
        CompareOp::Gt => ("ogt", "js_rel_gt", false),
        CompareOp::Ge => ("oge", "js_rel_ge", false),
        CompareOp::Eq | CompareOp::Ne => ("oeq", "js_eq", true),
        CompareOp::LooseEq | CompareOp::LooseNe => ("oeq", "js_loose_eq", true),
    };
    let (bits, bit) = lower_dynamic_compare_bits(ctx, l, r, pred, helper, takes_bits);
    if !matches!(op, CompareOp::Ne | CompareOp::LooseNe) {
        let boxed = ctx.block().bitcast_i64_to_double(&bits);
        publish_branch_bit(ctx, &boxed, bit);
        return boxed;
    }
    let blk = ctx.block();
    let is_true = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
    let inverted = blk.xor(I1, &is_true, "true");
    let tagged = blk.select(
        I1,
        &inverted,
        I64,
        crate::nanbox::TAG_TRUE_I64,
        crate::nanbox::TAG_FALSE_I64,
    );
    blk.bitcast_i64_to_double(&tagged)
}

fn publish_branch_bit(ctx: &mut FnCtx<'_>, boxed: &str, bit: Option<String>) {
    if let Some(bit) = bit {
        ctx.pending_truthy_call_result = Some((boxed.to_string(), bit));
    }
}

/// A structural allocation proof, never an erased object annotation. Ordinary
/// objects do not change their user address when their property storage grows.
pub(crate) fn ordinary_object_allocation(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::Object(_) | Expr::ObjectSpread { .. } => true,
        Expr::New { class_name, .. } => ctx
            .classes
            .get(class_name)
            .is_some_and(|class| class.is_literal_shape()),
        _ => false,
    }
}

fn ordinary_object_identity(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::LocalGet(id) => {
            ctx.object_literal_locals.contains(id) && !ctx.reassigned_locals.contains(id)
        }
        _ => ordinary_object_allocation(ctx, expr),
    }
}

/// The different-bits pairs `js_jsvalue_equals` may still answer `true` for,
/// by the operands' top-16 tags: the same tag and that tag is `POINTER_TAG`,
/// `BIGINT_TAG` or `STRING_TAG`, or one SSO string and one heap string. (Two
/// SSO strings with different bits are different text: the encoding is
/// canonical.) The caller decides two plain numbers before this test and two
/// growing strings after it.
fn emit_strict_eq_needs_helper(ctx: &mut FnCtx<'_>, l_tag: &str, r_tag: &str) -> String {
    let blk = ctx.block();
    let same_tag = blk.icmp_eq(I64, l_tag, r_tag);
    let l_pointer = blk.icmp_eq(I64, l_tag, crate::nanbox::POINTER_TAG_TOP16_I64);
    let l_bigint = blk.icmp_eq(I64, l_tag, crate::nanbox::BIGINT_TAG_TOP16_I64);
    let l_string = blk.icmp_eq(I64, l_tag, crate::nanbox::STRING_TAG_TOP16_I64);
    let r_string = blk.icmp_eq(I64, r_tag, crate::nanbox::STRING_TAG_TOP16_I64);
    let l_sso = blk.icmp_eq(I64, l_tag, crate::nanbox::SHORT_STRING_TAG_TOP16_I64);
    let r_sso = blk.icmp_eq(I64, r_tag, crate::nanbox::SHORT_STRING_TAG_TOP16_I64);
    let referenced = blk.or(I1, &l_pointer, &l_bigint);
    let heap_tag = blk.or(I1, &referenced, &l_string);
    let same_heap = blk.and(I1, &same_tag, &heap_tag);
    let sso_heap = blk.and(I1, &l_sso, &r_string);
    let heap_sso = blk.and(I1, &l_string, &r_sso);
    let mixed_strings = blk.or(I1, &sso_heap, &heap_sso);
    blk.or(I1, &same_heap, &mixed_strings)
}

/// `l op r` of two operands the program calls BigInts. `js_bigint_cmp` reads
/// both payloads as cells, so it runs only where both tags say BigInt; any
/// other value takes the general comparison of `op`.
fn lower_declared_bigint_compare(ctx: &mut FnCtx<'_>, op: CompareOp, l: &str, r: &str) -> String {
    let (cmp_pred, general, negate) = match op {
        CompareOp::Lt => ("slt", "js_rel_lt", false),
        CompareOp::Le => ("sle", "js_rel_le", false),
        CompareOp::Gt => ("sgt", "js_rel_gt", false),
        CompareOp::Ge => ("sge", "js_rel_ge", false),
        CompareOp::Eq => ("eq", "js_eq", false),
        CompareOp::Ne => ("ne", "js_eq", true),
        CompareOp::LooseEq => ("eq", "js_loose_eq", false),
        CompareOp::LooseNe => ("ne", "js_loose_eq", true),
    };
    let big_idx = ctx.new_block("bigcmp.cells");
    let general_idx = ctx.new_cold_block("bigcmp.general");
    let merge_idx = ctx.new_block("bigcmp.merge");
    let big_l = ctx.block_label(big_idx);
    let general_l = ctx.block_label(general_idx);
    let merge_l = ctx.block_label(merge_idx);
    let blk = ctx.block();
    let l_bits = blk.bitcast_double_to_i64(l);
    let r_bits = blk.bitcast_double_to_i64(r);
    let l_top = blk.lshr(I64, &l_bits, "48");
    let r_top = blk.lshr(I64, &r_bits, "48");
    let l_big = blk.icmp_eq(I64, &l_top, crate::nanbox::BIGINT_TAG_TOP16_I64);
    let r_big = blk.icmp_eq(I64, &r_top, crate::nanbox::BIGINT_TAG_TOP16_I64);
    let both = blk.and(I1, &l_big, &r_big);
    blk.cond_br(&both, &big_l, &general_l);

    ctx.current_block = big_idx;
    let blk = ctx.block();
    let l_cell = blk.and(I64, &l_bits, POINTER_MASK_I64);
    let r_cell = blk.and(I64, &r_bits, POINTER_MASK_I64);
    let order = blk.call(I32, "js_bigint_cmp", &[(I64, &l_cell), (I64, &r_cell)]);
    let big_bit = match cmp_pred {
        "slt" => blk.icmp_slt(I32, &order, "0"),
        "sle" => blk.icmp_sle(I32, &order, "0"),
        "sgt" => blk.icmp_sgt(I32, &order, "0"),
        "sge" => blk.icmp_sge(I32, &order, "0"),
        "eq" => blk.icmp_eq(I32, &order, "0"),
        _ => blk.icmp_ne(I32, &order, "0"),
    };
    blk.br(&merge_l);

    ctx.current_block = general_idx;
    let blk = ctx.block();
    let answer = if general.starts_with("js_rel_") {
        let answer = blk.call(DOUBLE, general, &[(DOUBLE, l), (DOUBLE, r)]);
        blk.bitcast_double_to_i64(&answer)
    } else {
        blk.call(I64, general, &[(I64, &l_bits), (I64, &r_bits)])
    };
    let general_bit = if negate {
        blk.icmp_ne(I64, &answer, crate::nanbox::TAG_TRUE_I64)
    } else {
        blk.icmp_eq(I64, &answer, crate::nanbox::TAG_TRUE_I64)
    };
    blk.br(&merge_l);

    ctx.current_block = merge_idx;
    let blk = ctx.block();
    let bit = blk.phi(I1, &[(&big_bit, &big_l), (&general_bit, &general_l)]);
    let tagged = blk.select(
        I1,
        &bit,
        I64,
        crate::nanbox::TAG_TRUE_I64,
        crate::nanbox::TAG_FALSE_I64,
    );
    blk.bitcast_i64_to_double(&tagged)
}

/// Inline loose equality (`==`/`!=`) prefix for operands whose kinds are not
/// both statically known; a restatement of `js_loose_eq` for the pairs its
/// answer follows from bits and tags alone:
///
/// * two plain numbers ⇒ `fcmp oeq` (its first rule);
/// * identical bits ⇒ equal (its second rule; numeric NaN took the first);
/// * either operand null or undefined ⇒ equal exactly when both are
///   (`null == undefined`; perry has no `[[IsHTMLDDA]]` objects).
///
/// Everything else (number/string, boolean coercion, ToPrimitive on an
/// object, BigInt mixes) calls `js_loose_eq`. Returns the NaN-boxed boolean as
/// i64 bits.
fn lower_loose_eq_inline_any(ctx: &mut FnCtx<'_>, l: &str, r: &str) -> String {
    let l_bits = ctx.block().bitcast_double_to_i64(l);
    let r_bits = ctx.block().bitcast_double_to_i64(r);
    let num_idx = ctx.new_block("looseeq.num");
    let other_idx = ctx.new_block("looseeq.other");
    let nullish_idx = ctx.new_block("looseeq.nullish");
    let slow_idx = ctx.new_cold_block("looseeq.slow");
    let true_idx = ctx.new_block("looseeq.true");
    let false_idx = ctx.new_block("looseeq.false");
    let merge_idx = ctx.new_block("looseeq.merge");
    let num_l = ctx.block_label(num_idx);
    let other_l = ctx.block_label(other_idx);
    let nullish_l = ctx.block_label(nullish_idx);
    let slow_l = ctx.block_label(slow_idx);
    let true_l = ctx.block_label(true_idx);
    let false_l = ctx.block_label(false_idx);
    let merge_l = ctx.block_label(merge_idx);

    let l_plain = emit_is_unboxed_number(ctx, &l_bits);
    let r_plain = emit_is_unboxed_number(ctx, &r_bits);
    let both_plain = ctx.block().and(I1, &l_plain, &r_plain);
    ctx.block().cond_br(&both_plain, &num_l, &other_l);

    ctx.current_block = num_idx;
    let num_eq = ctx.block().fcmp("oeq", l, r);
    ctx.block().cond_br(&num_eq, &true_l, &false_l);

    ctx.current_block = other_idx;
    let same = ctx.block().icmp_eq(I64, &l_bits, &r_bits);
    ctx.block().cond_br(&same, &true_l, &nullish_l);

    // TAG_UNDEFINED and TAG_NULL are adjacent words: one subtract and one
    // unsigned compare tests "null or undefined".
    ctx.current_block = nullish_idx;
    let l_off = ctx
        .block()
        .sub(I64, &l_bits, crate::nanbox::TAG_UNDEFINED_I64);
    let l_nullish = ctx.block().icmp_ult(I64, &l_off, "2");
    let r_off = ctx
        .block()
        .sub(I64, &r_bits, crate::nanbox::TAG_UNDEFINED_I64);
    let r_nullish = ctx.block().icmp_ult(I64, &r_off, "2");
    let either = ctx.block().or(I1, &l_nullish, &r_nullish);
    let decide_idx = ctx.new_block("looseeq.decide");
    let decide_l = ctx.block_label(decide_idx);
    ctx.block().cond_br(&either, &decide_l, &slow_l);

    ctx.current_block = decide_idx;
    let both = ctx.block().and(I1, &l_nullish, &r_nullish);
    ctx.block().cond_br(&both, &true_l, &false_l);

    ctx.current_block = slow_idx;
    let slow_res = ctx
        .block()
        .call(I64, "js_loose_eq", &[(I64, &l_bits), (I64, &r_bits)]);
    let slow_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = true_idx;
    let true_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = false_idx;
    let false_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = merge_idx;
    ctx.block().phi(
        I64,
        &[
            (crate::nanbox::TAG_TRUE_I64, &true_pred),
            (crate::nanbox::TAG_FALSE_I64, &false_pred),
            (&slow_res, &slow_pred),
        ],
    )
}

fn lower_strict_eq_inline_any(
    ctx: &mut FnCtx<'_>,
    l: &str,
    r: &str,
    ordinary_identity: bool,
) -> String {
    let l_bits = ctx.block().bitcast_double_to_i64(l);
    let r_bits = ctx.block().bitcast_double_to_i64(r);

    let same_idx = ctx.new_block("anyeq.same");
    let diff_idx = ctx.new_block("anyeq.diff");
    let slow_idx = ctx.new_cold_block("anyeq.slow");
    let true_idx = ctx.new_block("anyeq.true");
    let false_idx = ctx.new_block("anyeq.false");
    let merge_idx = ctx.new_block("anyeq.merge");
    let same_l = ctx.block_label(same_idx);
    let diff_l = ctx.block_label(diff_idx);
    let slow_l = ctx.block_label(slow_idx);
    let true_l = ctx.block_label(true_idx);
    let false_l = ctx.block_label(false_idx);
    let merge_l = ctx.block_label(merge_idx);

    let same = ctx.block().icmp_eq(I64, &l_bits, &r_bits);
    ctx.block().cond_br(&same, &same_l, &diff_l);

    // Identical bits: `js_jsvalue_equals` answers `!is_number_nan(bits)`.
    // A Number is every word outside the sign-closed tag band (the runtime's
    // `JSValue::is_number`: `bits & !SIGN < SHORT_STRING_TAG`), so a tagged
    // immediate, a pointer or a HANDLE_TAG word stays equal to itself even
    // though it is a NaN double, and only a numeric NaN is unequal.
    ctx.current_block = same_idx;
    let is_number = emit_is_unboxed_number(ctx, &l_bits);
    let is_nan = ctx.block().fcmp("uno", l, l);
    let numeric_nan = ctx.block().and(I1, &is_number, &is_nan);
    ctx.block().cond_br(&numeric_nan, &false_l, &true_l);

    // Different bits. `js_jsvalue_equals` can still answer `true` for exactly
    // four pairs: two plain numbers (`+0`/`-0`; decided here by `fcmp`), two
    // BigInts (by value), two strings of which at least one is a heap string
    // (by content), and two `POINTER_TAG` words (array-grow / evacuation
    // forwarding, which needs the runtime's allocation registries before a
    // payload may be read as a GC header). Every other pair is unequal: an
    // operand that is null, undefined, a boolean, an INT32-tagged word, a
    // HANDLE_TAG word, or an SSO string facing a non-string, or any two
    // values of different types. Those are decided `false` with no call.
    ctx.current_block = diff_idx;
    let num_idx = ctx.new_block("anyeq.num");
    let tag_idx = ctx.new_block("anyeq.tag");
    let num_l = ctx.block_label(num_idx);
    let tag_l = ctx.block_label(tag_idx);
    let l_plain = emit_is_unboxed_number(ctx, &l_bits);
    let r_plain = emit_is_unboxed_number(ctx, &r_bits);
    let both_plain = ctx.block().and(I1, &l_plain, &r_plain);
    ctx.block().cond_br(&both_plain, &num_l, &tag_l);

    ctx.current_block = num_idx;
    let num_eq = ctx.block().fcmp("oeq", l, r);
    ctx.block().cond_br(&num_eq, &true_l, &false_l);

    ctx.current_block = tag_idx;
    let l_tag = ctx.block().lshr(I64, &l_bits, "48");
    let r_tag = ctx.block().lshr(I64, &r_bits, "48");
    // At least one operand is a compiler-proven ordinary object allocation.
    // It cannot be an array-growth forwarding stub. A distinct pointer cannot
    // alias it, including an array alias, Symbol or native registry handle.
    // Both operands were rooted across evaluation, so moving GC has already
    // rewritten them. Do not read an unproven operand's GC header.
    if ordinary_identity {
        let l_pointer = ctx.block().icmp_eq(I64, &l_tag, "32765");
        let r_pointer = ctx.block().icmp_eq(I64, &r_tag, "32765");
        let pointers = ctx.block().and(I1, &l_pointer, &r_pointer);
        let rest_idx = ctx.new_block("anyeq.nonobject");
        let rest_label = ctx.block_label(rest_idx);
        ctx.block().cond_br(&pointers, &false_l, &rest_label);
        ctx.current_block = rest_idx;
    }
    let may_equal = emit_strict_eq_needs_helper(ctx, &l_tag, &r_tag);
    // Two growing strings. Bit 47 first: it is clear in inline strings, in the
    // words of heap addresses and in small integers, so most pairs end there.
    let bit_idx = ctx.new_block("anyeq.bit47");
    let growing_idx = ctx.new_cold_block("anyeq.growing");
    let bit_l = ctx.block_label(bit_idx);
    let growing_l = ctx.block_label(growing_idx);
    ctx.block().cond_br(&may_equal, &slow_l, &bit_l);
    ctx.current_block = bit_idx;
    let bit = ctx
        .block()
        .and(I64, &l_bits, &GROWING_STRING_BIT.to_string());
    let clear = ctx.block().icmp_eq(I64, &bit, "0");
    ctx.block().cond_br(&clear, &false_l, &growing_l);
    ctx.current_block = growing_idx;
    let growing = emit_is_growing_string(ctx.block(), &l_bits);
    ctx.block().cond_br(&growing, &slow_l, &false_l);

    ctx.current_block = slow_idx;
    let slow_res = ctx
        .block()
        .call(I64, "js_eq", &[(I64, &l_bits), (I64, &r_bits)]);
    let slow_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = true_idx;
    let true_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = false_idx;
    let false_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = merge_idx;
    ctx.block().phi(
        I64,
        &[
            (crate::nanbox::TAG_TRUE_I64, &true_pred),
            (crate::nanbox::TAG_FALSE_I64, &false_pred),
            (&slow_res, &slow_pred),
        ],
    )
}

/// Checked numeric bytes use raw doubles or the undefined tag, never the
/// compact-integer tag. The same scoped scalar-union proof applies to their
/// immutable result locals. Keep Number-or-undefined distinct from Number:
/// two undefined operands still need ordinary identity equality.
fn is_plain_number_or_undefined(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::LocalGet(id) => {
            !ctx.shadow_slot_map.contains_key(id)
                && !ctx.boxed_vars.contains(id)
                && ctx.stable_local_type_proof(id).is_some_and(|ty| {
                    matches!(ty, HirType::Union(types) if !types.is_empty()
                        && types.iter().all(|ty| matches!(ty, HirType::Number | HirType::Void)))
                })
        }
        _ => super::ta_element_read::byte_read_is_numeric(ctx, expr),
    }
}

/// Strict equality where exactly one operand is a proven Number.
///
/// A Number has one encoding, the plain double, and every other JS value is a
/// NaN bit pattern. So an arbitrary value against a proven Number is one
/// numeric comparison: a non-number compares unequal. An i32-proven operand
/// takes the `fcmp`. General Numbers keep the comparison on the bits, which
/// leaves the varying operand out of the floating-point domain and so
/// preserves fractional byte-dependent recurrences.
fn lower_strict_eq_against_number(
    ctx: &mut FnCtx<'_>,
    dynamic_expr: &Expr,
    op: CompareOp,
    l: &str,
    r: &str,
    dynamic_is_left: bool,
    integer_operand: bool,
) -> String {
    // Raw checked bytes keep the bits comparison below.
    let integer_operand = integer_operand && !is_plain_number_or_undefined(ctx, dynamic_expr);
    let (dynamic, number) = if dynamic_is_left { (l, r) } else { (r, l) };
    if integer_operand {
        let predicate = if matches!(op, CompareOp::Ne) {
            "une"
        } else {
            "oeq"
        };
        let bit = ctx.block().fcmp(predicate, dynamic, number);
        let tagged = ctx.block().select(
            I1,
            &bit,
            I64,
            crate::nanbox::TAG_TRUE_I64,
            crate::nanbox::TAG_FALSE_I64,
        );
        return ctx.block().bitcast_i64_to_double(&tagged);
    }
    let bits = ctx.block().bitcast_double_to_i64(dynamic);
    // Raw doubles compare by bits, except that both signed zeros are equal and
    // NaN is unequal to itself. Keeping the NaN check on the proven operand
    // avoids a floating-point round trip through the varying value as well.
    let number_bits = ctx.block().bitcast_double_to_i64(number);
    let same_bits = ctx.block().icmp_eq(I64, &bits, &number_bits);
    let dynamic_magnitude = ctx.block().shl(I64, &bits, "1");
    let number_magnitude = ctx.block().shl(I64, &number_bits, "1");
    let dynamic_zero = ctx.block().icmp_eq(I64, &dynamic_magnitude, "0");
    let number_zero = ctx.block().icmp_eq(I64, &number_magnitude, "0");
    let both_zero = ctx.block().and(I1, &dynamic_zero, &number_zero);
    let raw = ctx.block().or(I1, &same_bits, &both_zero);
    let ordered = ctx.block().fcmp("oeq", number, number);
    let equal = ctx.block().and(I1, &raw, &ordered);
    let bit = if matches!(op, CompareOp::Ne) {
        ctx.block().xor(I1, &equal, "true")
    } else {
        equal
    };
    let tagged = ctx.block().select(
        I1,
        &bit,
        I64,
        crate::nanbox::TAG_TRUE_I64,
        crate::nanbox::TAG_FALSE_I64,
    );
    ctx.block().bitcast_i64_to_double(&tagged)
}

/// Inline the primitive-number arm of Abstract Relational Comparison when one
/// operand is already proven numeric.
///
/// Ordinary Numbers, `undefined`, `null`, and booleans
/// have a side-effect-free `ToPrimitive`/`ToNumber` result. Strings, BigInts,
/// Symbols, and objects retain the complete runtime helper because their
/// coercion either follows different rules or may execute user code.
fn lower_relational_against_number(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    l: &str,
    r: &str,
    dynamic_is_left: bool,
    fallback_fn: &str,
) -> String {
    let dynamic = if dynamic_is_left { l } else { r };
    let bits = ctx.block().bitcast_double_to_i64(dynamic);
    // Use the same raw-Number admission as the fully dynamic comparison.
    // Negative IEEE values and canonical NaNs precede the positive tag band.
    let is_plain_number = emit_is_unboxed_number(ctx, &bits);
    // undefined/null/false/true are four consecutive immediate values.
    // A range decides admission without separately classifying each value.
    debug_assert_eq!(crate::nanbox::TAG_UNDEFINED + 3, crate::nanbox::TAG_TRUE);
    let singleton_offset = ctx
        .block()
        .sub(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let is_singleton = ctx.block().icmp_ult(I64, &singleton_offset, "4");
    let zero_offset = ctx.block().sub(I64, &bits, crate::nanbox::TAG_NULL_I64);
    let is_zero = ctx.block().icmp_ult(I64, &zero_offset, "2");
    let is_true = ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
    let primitive = ctx.block().or(I1, &is_plain_number, &is_singleton);

    let fast_idx = ctx.new_block("relnum.fast");
    let slow_idx = ctx.new_cold_block("relnum.slow");
    let merge_idx = ctx.new_block("relnum.merge");
    let fast_l = ctx.block_label(fast_idx);
    let slow_l = ctx.block_label(slow_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(&primitive, &fast_l, &slow_l);

    ctx.current_block = fast_idx;
    let dynamic_number = ctx.block().select(I1, &is_zero, DOUBLE, "0.0", dynamic);
    let dynamic_number = ctx
        .block()
        .select(I1, &is_true, DOUBLE, "1.0", &dynamic_number);
    // `undefined` deliberately retains its tagged NaN. Ordered fcmp then
    // returns false for all four relational operators, exactly as ToNumber.
    let proven_number = if dynamic_is_left { r } else { l };
    let (left_number, right_number) = if dynamic_is_left {
        (dynamic_number.as_str(), proven_number)
    } else {
        (proven_number, dynamic_number.as_str())
    };
    let pred = match op {
        CompareOp::Lt => "olt",
        CompareOp::Le => "ole",
        CompareOp::Gt => "ogt",
        CompareOp::Ge => "oge",
        _ => unreachable!("relational-number helper received equality op"),
    };
    let want_bit = ctx.truthy_call_result_requested;
    let fast_bit = ctx.block().fcmp(pred, left_number, right_number);
    let fast_bits = ctx.block().select(
        I1,
        &fast_bit,
        I64,
        crate::nanbox::TAG_TRUE_I64,
        crate::nanbox::TAG_FALSE_I64,
    );
    let fast_result = ctx.block().bitcast_i64_to_double(&fast_bits);
    let fast_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = slow_idx;
    let slow_result = ctx
        .block()
        .call(DOUBLE, fallback_fn, &[(DOUBLE, l), (DOUBLE, r)]);
    let slow_bit = want_bit.then(|| {
        let bits = ctx.block().bitcast_double_to_i64(&slow_result);
        ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64)
    });
    let slow_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = merge_idx;
    let boxed = ctx.block().phi(
        DOUBLE,
        &[(&fast_result, &fast_pred), (&slow_result, &slow_pred)],
    );
    let bit = slow_bit.map(|slow_bit| {
        ctx.block()
            .phi(I1, &[(&fast_bit, &fast_pred), (&slow_bit, &slow_pred)])
    });
    publish_branch_bit(ctx, &boxed, bit);
    boxed
}

/// Resolve equal-length heap strings of up to three bytes inline, and reject
/// longer pairs on a length or endpoint mismatch before using the full helper.
/// The caller has already proven both values carry `STRING_TAG`.
fn lower_short_heap_string_eq(
    ctx: &mut FnCtx<'_>,
    lh: &str,
    rh: &str,
    true_l: &str,
    false_l: &str,
    merge_l: &str,
) -> (String, String) {
    let heap_valid_idx = ctx.new_block("streq.heap.valid");
    let heap_len_idx = ctx.new_block("streq.heap.len");
    let heap_first_idx = ctx.new_block("streq.heap.first");
    let heap_one_idx = ctx.new_block("streq.heap.one");
    let heap_last_idx = ctx.new_block("streq.heap.last");
    let heap_two_idx = ctx.new_block("streq.heap.two");
    let heap_middle_idx = ctx.new_block("streq.heap.middle");
    let heap_middle_byte_idx = ctx.new_block("streq.heap.middle.byte");
    let heap_slow_idx = ctx.new_cold_block("streq.heap.slow");
    let heap_valid_l = ctx.block_label(heap_valid_idx);
    let heap_len_l = ctx.block_label(heap_len_idx);
    let heap_first_l = ctx.block_label(heap_first_idx);
    let heap_one_l = ctx.block_label(heap_one_idx);
    let heap_last_l = ctx.block_label(heap_last_idx);
    let heap_two_l = ctx.block_label(heap_two_idx);
    let heap_middle_l = ctx.block_label(heap_middle_idx);
    let heap_middle_byte_l = ctx.block_label(heap_middle_byte_idx);
    let heap_slow_l = ctx.block_label(heap_slow_idx);

    // Preserve `js_string_equals`' handling of deliberately forged low
    // `STRING_TAG` payloads: only dereference real heap addresses here.
    let lh_valid = ctx.block().icmp_ugt(I64, lh, "4095");
    let rh_valid = ctx.block().icmp_ugt(I64, rh, "4095");
    let both_valid = ctx.block().and(I1, &lh_valid, &rh_valid);
    ctx.block()
        .cond_br(&both_valid, &heap_valid_l, &heap_slow_l);

    ctx.current_block = heap_valid_idx;
    let lp = ctx.block().inttoptr(I64, lh);
    let rp = ctx.block().inttoptr(I64, rh);
    let llenp = ctx
        .block()
        .gep_inbounds(I8, &lp, &[(I64, STRING_HEADER_BYTE_LEN_OFFSET)]);
    let rlenp = ctx
        .block()
        .gep_inbounds(I8, &rp, &[(I64, STRING_HEADER_BYTE_LEN_OFFSET)]);
    let llen = ctx.block().load(I32, &llenp);
    let rlen = ctx.block().load(I32, &rlenp);
    let same_len = ctx.block().icmp_eq(I32, &llen, &rlen);
    ctx.block().cond_br(&same_len, &heap_len_l, false_l);

    ctx.current_block = heap_len_idx;
    let empty = ctx.block().icmp_eq(I32, &llen, "0");
    ctx.block().cond_br(&empty, true_l, &heap_first_l);

    // A non-empty, same-length pair can be rejected on its first byte. For a
    // one-byte pair that byte also settles equality.
    ctx.current_block = heap_first_idx;
    let data_off = STRING_HEADER_SIZE.to_string();
    let lfirstp = ctx.block().gep_inbounds(I8, &lp, &[(I64, &data_off)]);
    let rfirstp = ctx.block().gep_inbounds(I8, &rp, &[(I64, &data_off)]);
    let lfirst = ctx.block().load(I8, &lfirstp);
    let rfirst = ctx.block().load(I8, &rfirstp);
    let same_first = ctx.block().icmp_eq(I8, &lfirst, &rfirst);
    ctx.block().cond_br(&same_first, &heap_one_l, false_l);

    ctx.current_block = heap_one_idx;
    let one_byte = ctx.block().icmp_eq(I32, &llen, "1");
    ctx.block().cond_br(&one_byte, true_l, &heap_last_l);

    // The length checks above prove that this dynamic last-byte offset is in
    // both payloads. Together with the first byte it settles two-byte strings.
    ctx.current_block = heap_last_idx;
    let llen64 = ctx.block().zext(I32, &llen, I64);
    let last_off = ctx
        .block()
        .add(I64, &llen64, &(STRING_HEADER_SIZE - 1).to_string());
    let llastp = ctx.block().gep_inbounds(I8, &lp, &[(I64, &last_off)]);
    let rlastp = ctx.block().gep_inbounds(I8, &rp, &[(I64, &last_off)]);
    let llast = ctx.block().load(I8, &llastp);
    let rlast = ctx.block().load(I8, &rlastp);
    let same_last = ctx.block().icmp_eq(I8, &llast, &rlast);
    ctx.block().cond_br(&same_last, &heap_two_l, false_l);

    ctx.current_block = heap_two_idx;
    let two_bytes = ctx.block().icmp_eq(I32, &llen, "2");
    ctx.block().cond_br(&two_bytes, true_l, &heap_middle_l);

    // For three-byte strings the middle byte is the only byte not checked yet.
    // Longer strings retain the full runtime content comparison.
    ctx.current_block = heap_middle_idx;
    let three_bytes = ctx.block().icmp_eq(I32, &llen, "3");
    ctx.block()
        .cond_br(&three_bytes, &heap_middle_byte_l, &heap_slow_l);

    ctx.current_block = heap_middle_byte_idx;
    let lmiddlep = ctx.block().gep_inbounds(I8, &lp, &[(I64, "21")]);
    let rmiddlep = ctx.block().gep_inbounds(I8, &rp, &[(I64, "21")]);
    let lmiddle = ctx.block().load(I8, &lmiddlep);
    let rmiddle = ctx.block().load(I8, &rmiddlep);
    let same_middle = ctx.block().icmp_eq(I8, &lmiddle, &rmiddle);
    ctx.block().cond_br(&same_middle, true_l, false_l);

    ctx.current_block = heap_slow_idx;
    let heap_res = ctx
        .block()
        .call(I32, "js_string_equals", &[(I64, lh), (I64, rh)]);
    let heap_pred = ctx.block().label.clone();
    ctx.block().br(merge_l);
    (heap_res, heap_pred)
}

/// Inline prefix for the `===`/`!==` string arms that have **no** literal
/// operand — `names[i] === name` in an environment lookup, say.
///
/// Two cases are settled without leaving the function, and both were paying a
/// runtime call before:
///
/// * identical bits. True for a pooled literal against itself and, more
///   importantly, for SSO vs SSO: `charAt` and `JSON.parse` hand back inline
///   values whose encoding is canonical, so equal content *is* equal bits;
/// * both operands SSO with different bits => different content, again by
///   canonicality.
///
/// When both operands are statically proven strings, heap values first compare
/// their lengths and up to three payload bytes inline. Besides rejecting every
/// different-length pair, that completely settles the short identifiers that
/// dominate environment lookup in tree-walking interpreters (`n`, `go`,
/// `fib`, ...). Longer same-length pairs still use the old helper. Generic-key
/// comparisons skip this larger prefix because their strings may be longer.
///
/// The remaining representation arms are exactly what each caller emitted
/// before, so this is behaviour-preserving. That matters most for
/// `legacy_unified`, whose shared boxed helper retains the unified pointer
/// composition for non-string operands, including its number coercion when
/// a string annotation lies. Actual strings compare borrowed bytes without
/// materializing inline operands into weakly interned heap headers.
///
/// `may_be_nan` is for operands that are only declared strings: a NaN has
/// identical bits and is not equal to itself.
///
/// Returns an `i32` that is 1 iff the operands are `===`.
fn lower_string_strict_eq_inline(
    ctx: &mut FnCtx<'_>,
    l: &str,
    r: &str,
    legacy_unified: bool,
    inline_short_heap: bool,
    may_be_nan: bool,
) -> String {
    let l_bits = ctx.block().bitcast_double_to_i64(l);
    let r_bits = ctx.block().bitcast_double_to_i64(r);

    let tag_idx = ctx.new_block("streq.tag");
    let heap_idx = ctx.new_block("streq.heap");
    let sso_idx = ctx.new_block("streq.ssochk");
    let boxed_idx = ctx.new_block("streq.boxed");
    let true_idx = ctx.new_block("streq.true");
    let false_idx = ctx.new_block("streq.false");
    let merge_idx = ctx.new_block("streq.merge");
    let tag_l = ctx.block_label(tag_idx);
    let heap_l = ctx.block_label(heap_idx);
    let sso_l = ctx.block_label(sso_idx);
    let boxed_l = ctx.block_label(boxed_idx);
    let true_l = ctx.block_label(true_idx);
    let false_l = ctx.block_label(false_idx);
    let merge_l = ctx.block_label(merge_idx);

    let ident = ctx.block().icmp_eq(I64, &l_bits, &r_bits);
    if may_be_nan {
        let same_idx = ctx.new_block("streq.same");
        let same_l = ctx.block_label(same_idx);
        ctx.block().cond_br(&ident, &same_l, &tag_l);
        ctx.current_block = same_idx;
        let top = ctx.block().lshr(I64, &l_bits, "48");
        let unsigned = ctx.block().and(I64, &top, "32767");
        let nan = ctx.block().icmp_eq(I64, &unsigned, "32760"); // 0x7FF8
        ctx.block().cond_br(&nan, &false_l, &true_l);
    } else {
        ctx.block().cond_br(&ident, &true_l, &tag_l);
    }

    ctx.current_block = tag_idx;
    let l_tag = ctx.block().lshr(I64, &l_bits, "48");
    let r_tag = ctx.block().lshr(I64, &r_bits, "48");
    let l_heap = ctx
        .block()
        .icmp_eq(I64, &l_tag, crate::nanbox::STRING_TAG_TOP16_I64);
    let r_heap = ctx
        .block()
        .icmp_eq(I64, &r_tag, crate::nanbox::STRING_TAG_TOP16_I64);
    let both_heap = ctx.block().and(I1, &l_heap, &r_heap);
    ctx.block().cond_br(&both_heap, &heap_l, &sso_l);

    ctx.current_block = heap_idx;
    let lh = ctx.block().and(I64, &l_bits, POINTER_MASK_I64);
    let rh = ctx.block().and(I64, &r_bits, POINTER_MASK_I64);
    let (heap_res, heap_pred) = if inline_short_heap {
        lower_short_heap_string_eq(ctx, &lh, &rh, &true_l, &false_l, &merge_l)
    } else {
        let heap_res = ctx
            .block()
            .call(I32, "js_string_equals", &[(I64, &lh), (I64, &rh)]);
        let heap_pred = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        (heap_res, heap_pred)
    };

    ctx.current_block = sso_idx;
    // A growing string is neither, so every pair with one takes the boxed arm.
    let l_sso = emit_is_inline_string(ctx.block(), &l_bits);
    let r_sso = emit_is_inline_string(ctx.block(), &r_bits);
    let both_sso = ctx.block().and(I1, &l_sso, &r_sso);
    let mixed_idx = ctx.new_block("streq.mixed");
    let mixed_len_idx = ctx.new_block("streq.mixed.len");
    let mixed_l = ctx.block_label(mixed_idx);
    let mixed_len_l = ctx.block_label(mixed_len_idx);
    ctx.block().cond_br(&both_sso, &false_l, &mixed_l);

    // An inline string against a heap string: an inline string holds at most
    // five bytes, so a longer heap string is a different string. Shorter heap
    // strings (and every non-string) keep the content call.
    ctx.current_block = mixed_idx;
    let sso_heap = ctx.block().and(I1, &l_sso, &r_heap);
    let heap_sso = ctx.block().and(I1, &l_heap, &r_sso);
    let mixed = ctx.block().or(I1, &sso_heap, &heap_sso);
    let heap_bits = ctx.block().select(I1, &l_heap, I64, &l_bits, &r_bits);
    let heap_ptr = ctx.block().and(I64, &heap_bits, POINTER_MASK_I64);
    let heap_valid = ctx.block().icmp_ugt(I64, &heap_ptr, "4095");
    let mixed_valid = ctx.block().and(I1, &mixed, &heap_valid);
    ctx.block().cond_br(&mixed_valid, &mixed_len_l, &boxed_l);

    ctx.current_block = mixed_len_idx;
    let hp = ctx.block().inttoptr(I64, &heap_ptr);
    let hlenp = ctx
        .block()
        .gep_inbounds(I8, &hp, &[(I64, STRING_HEADER_BYTE_LEN_OFFSET)]);
    let hlen = ctx.block().load(I32, &hlenp);
    let longer = ctx.block().icmp_ugt(I32, &hlen, "5");
    ctx.block().cond_br(&longer, &false_l, &boxed_l);

    ctx.current_block = boxed_idx;
    let boxed_res = if legacy_unified {
        ctx.block()
            .call(I32, "js_string_equals_value", &[(DOUBLE, l), (DOUBLE, r)])
    } else {
        ctx.block()
            .call(I32, "js_jsvalue_equals", &[(DOUBLE, l), (DOUBLE, r)])
    };
    let boxed_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = true_idx;
    let true_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = false_idx;
    let false_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = merge_idx;
    ctx.block().phi(
        I32,
        &[
            ("1", &true_pred),
            ("0", &false_pred),
            (&heap_res, &heap_pred),
            (&boxed_res, &boxed_pred),
        ],
    )
}

/// A compare operand that is statically a number (not a BigInt, not a value
/// that may come back boxed from a raw-f64 fallback): two of them take the
/// bare `fcmp`.
/// P3 B1, C1: a compare whose operands are both
/// proven plain Numbers, or Number-or-undefined, at least one of them by the
/// facts (`facts_canonical`). There is no INT32 prefix and no runtime helper:
///
/// - relational: the ordered `fcmp` (`undefined` is a NaN pattern, so every
///   comparison with it is false, as in JS);
/// - `===` with at least one plain Number: `fcmp oeq` (`une` for `!==`);
/// - `===` of two Number-or-undefined: `fcmp oeq || (bits equal and
///   undefined)`, and `!==` is its exact negation (REVIEW-p3 D1).
///
/// Check mode tests each fact-trusted operand (`facts_canonical::witness`).
fn lower_facts_number_compare(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
    l: &str,
    r: &str,
) -> Result<Option<String>> {
    use super::facts_canonical::{self, Num};
    // Between Numbers and `undefined` loose equality is strict equality
    // (7.2.14 IsLooselyEqual: the same type compares strictly; `undefined`
    // equals only `null` and `undefined`, never a Number).
    let op = match op {
        CompareOp::LooseEq => CompareOp::Eq,
        CompareOp::LooseNe => CompareOp::Ne,
        op => op,
    };
    let fl = facts_canonical::of(ctx, left);
    let fr = facts_canonical::of(ctx, right);
    if fl.is_none() && fr.is_none() {
        return Ok(None);
    }
    let side = |ctx: &FnCtx<'_>, e: &Expr, f: Option<Num>| {
        f.or_else(|| compare_operand_is_numeric(ctx, e).then_some(Num::Number))
    };
    let (Some(kl), Some(kr)) = (side(ctx, left, fl), side(ctx, right, fr)) else {
        return Ok(None);
    };
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::CanonicalNumber,
        || serde_json::json!({ "compare": format!("{op:?}") }),
    );
    crate::facts_consumed::used();
    if let Some(f) = fl {
        facts_canonical::witness(ctx, l, f, "compare operand")?;
    }
    if let Some(f) = fr {
        facts_canonical::witness(ctx, r, f, "compare operand")?;
    }
    let blk = ctx.block();
    let bit = match op {
        CompareOp::Lt => blk.fcmp("olt", l, r),
        CompareOp::Le => blk.fcmp("ole", l, r),
        CompareOp::Gt => blk.fcmp("ogt", l, r),
        CompareOp::Ge => blk.fcmp("oge", l, r),
        CompareOp::Eq | CompareOp::Ne
            if kl == Num::NumberOrUndefined && kr == Num::NumberOrUndefined =>
        {
            let oeq = blk.fcmp("oeq", l, r);
            let lb = blk.bitcast_double_to_i64(l);
            let rb = blk.bitcast_double_to_i64(r);
            let same = blk.icmp_eq(I64, &lb, &rb);
            let undef = blk.icmp_eq(I64, &lb, crate::nanbox::TAG_UNDEFINED_I64);
            let both_undef = blk.and(I1, &same, &undef);
            let eq = blk.or(I1, &oeq, &both_undef);
            if matches!(op, CompareOp::Ne) {
                blk.xor(I1, &eq, "true")
            } else {
                eq
            }
        }
        CompareOp::Eq => blk.fcmp("oeq", l, r),
        CompareOp::Ne => blk.fcmp("une", l, r),
        CompareOp::LooseEq | CompareOp::LooseNe => unreachable!(),
    };
    let tagged = blk.select(
        I1,
        &bit,
        I64,
        crate::nanbox::TAG_TRUE_I64,
        crate::nanbox::TAG_FALSE_I64,
    );
    Ok(Some(blk.bitcast_i64_to_double(&tagged)))
}

fn compare_operand_is_numeric(ctx: &FnCtx<'_>, operand: &Expr) -> bool {
    is_numeric_expr(ctx, operand)
        && !expr_may_return_boxed_value_from_raw_f64_fallback(ctx, operand)
        && !is_bigint_expr(ctx, operand)
}

/// The f64 constant of a finite numeric literal operand (`3840`, `2.5`), or
/// `None` for any other operand. Non-finite literals keep the ordinary path.
fn finite_numeric_literal(ctx: &mut FnCtx<'_>, operand: &Expr) -> Result<Option<LoweredValue>> {
    let finite = match operand {
        Expr::Integer(_) => true,
        Expr::Number(value) => value.is_finite(),
        _ => false,
    };
    if !finite {
        return Ok(None);
    }
    Ok(lower_expr_value(ctx, operand)?.filter(|lowered| matches!(lowered.rep, NativeRep::F64)))
}

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    // R-TA-INT-CMP: integer element reads compare as integers.
    if let Expr::Compare {
        op, left, right, ..
    } = expr
    {
        // BIGINT64: two BigInts of one 64-bit carrier.
        if let Some(bit) = super::bigint64::try_lower_compare(ctx, *op, left, right)? {
            return Ok(super::bigint64::boolean(ctx, &bit));
        }
        if let Some(bit) =
            super::typed_element::try_lower_int_compare(ctx, *op, left, right, |ctx| {
                lower_unfused(ctx, expr)
            })?
        {
            let tagged = ctx.block().select(
                I1,
                &bit,
                I64,
                crate::nanbox::TAG_TRUE_I64,
                crate::nanbox::TAG_FALSE_I64,
            );
            return Ok(ctx.block().bitcast_i64_to_double(&tagged));
        }
    }
    lower_unfused(ctx, expr)
}

/// The compare lowering without R-TA-INT-CMP (its own slow path).
pub(crate) fn lower_unfused(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    match expr {
        Expr::Compare {
            op, left, right, ..
        } => {
            // R-DEAD-NULLTEST: a proven Number against `null`/`undefined`.
            if let Some(value) = null_test::try_lower(ctx, *op, left, right)? {
                return Ok(value);
            }
            // An integer product, sum or difference the intervals bound is
            // compared as integers (`int_product`).
            if let Some(bit) = crate::try_lower!(
                ctx,
                super::int_product::try_lower_compare(ctx, *op, left, right)
            )? {
                let tagged = ctx.block().select(
                    I1,
                    &bit,
                    I64,
                    crate::nanbox::TAG_TRUE_I64,
                    crate::nanbox::TAG_FALSE_I64,
                );
                return Ok(ctx.block().bitcast_i64_to_double(&tagged));
            }
            // `typeof` always yields a string, so loose and strict equality
            // against a string literal are the same comparison.
            if matches!(
                op,
                CompareOp::Eq | CompareOp::Ne | CompareOp::LooseEq | CompareOp::LooseNe
            ) && let Some((operand, expected_tag)) =
                typeof_literal_pair(ctx, left.as_ref(), right.as_ref())
            {
                // The literal has no evaluation side effects. Lower the
                // operand exactly once, then compare the shared
                // classifier's integer result instead of materializing a
                // heap string and entering string equality.
                let negate = matches!(op, CompareOp::Ne | CompareOp::LooseNe);
                let value = match super::literals_vars::lower_typeof_global_operand(ctx, operand)? {
                    Some(value) => value,
                    None => lower_expr(ctx, operand)?,
                };
                // R-TYPEOF-SET: a local of plain objects is a tag test.
                let bit = match typeof_set::try_lower(ctx, operand, &value, expected_tag, negate) {
                    Some(bit) => bit,
                    None => lower_typeof_literal_inline(ctx, &value, expected_tag, negate),
                };
                let tagged = ctx.block().select(
                    I1,
                    &bit,
                    I64,
                    crate::nanbox::TAG_TRUE_I64,
                    crate::nanbox::TAG_FALSE_I64,
                );
                return Ok(ctx.block().bitcast_i64_to_double(&tagged));
            }
            if matches!(op, CompareOp::Eq | CompareOp::Ne)
                && let Some(equal) = crate::try_lower!(
                    ctx,
                    crate::lower_string_method::try_lower_part_strict_eq(ctx, left, right)
                )?
            {
                let bit = if matches!(op, CompareOp::Ne) {
                    ctx.block().xor(I1, &equal, "true")
                } else {
                    equal
                };
                let tagged = ctx.block().select(
                    I1,
                    &bit,
                    I64,
                    crate::nanbox::TAG_TRUE_I64,
                    crate::nanbox::TAG_FALSE_I64,
                );
                return Ok(ctx.block().bitcast_i64_to_double(&tagged));
            }
            // #7979: every arm below used to lower `left`, then lower `right`,
            // then consume the original left SSA value. A call-result string
            // therefore named retired from-space whenever the right call
            // collected. Keep the root around the consuming dispatch too:
            // several arms unbox/dereference the values before returning.
            //
            // A finite numeric literal operand has no evaluation effects and
            // needs no root: it is lowered up front to its f64 constant (the
            // JS number's own bits). Whether boxing it is a runtime boundary
            // depends on where the compare sends it, decided below.
            let left_literal = finite_numeric_literal(ctx, left)?;
            let right_literal = finite_numeric_literal(ctx, right)?;
            let rooted: Vec<&Expr> = [
                (left.as_ref(), &left_literal),
                (right.as_ref(), &right_literal),
            ]
            .into_iter()
            .filter(|(_, literal)| literal.is_none())
            .map(|(operand, _)| operand)
            .collect();
            with_operands_rooted(ctx, &rooted, |ctx, operands| {
                // Two statically numeric operands of a strict or relational
                // compare reach only the bare `fcmp` at the end of this arm:
                // a literal there is consumed as its constant and never leaves
                // its representation, so it records no JS-value
                // materialization. Every other route can hand it to a runtime
                // helper (`js_rel_*`, `js_eq`, `js_loose_eq`, ...), which is
                // the runtime boundary its materialization records.
                let fcmp_only = matches!(
                    op,
                    CompareOp::Eq
                        | CompareOp::Ne
                        | CompareOp::Lt
                        | CompareOp::Le
                        | CompareOp::Gt
                        | CompareOp::Ge
                ) && compare_operand_is_numeric(ctx, left)
                    && compare_operand_is_numeric(ctx, right);
                let mut rooted_values = operands.iter();
                let mut operand_value =
                    |ctx: &mut FnCtx<'_>, literal: &Option<LoweredValue>| match literal {
                        Some(constant) if fcmp_only => constant.value.clone(),
                        Some(constant) => materialize_js_value(
                            ctx,
                            constant.clone(),
                            MaterializationReason::RuntimeApi,
                        ),
                        None => rooted_values
                            .next()
                            .expect("every non-literal compare operand is rooted")
                            .clone(),
                    };
                let l = operand_value(ctx, &left_literal);
                let r = operand_value(ctx, &right_literal);
                // SNAPK2b census (instrumented compiles only): the hook reads
                // the two values this compare reads, here, where they are
                // live. A numeric-literal operand is never a string, so that
                // compare keeps no row and emits none.
                if left_literal.is_none() && right_literal.is_none() {
                    super::snap_compare_site::emit(ctx, *op, left, right, &l, &r);
                }
                // Value records' check mode (L4).
                crate::expr::record_witness::compare(ctx, op, left, right, &l, &r);
                // BigInt comparison fast path: NaN-tagged BIGINT_TAG values
                // are unordered under fcmp (NaN), so `a > b` on two bigints
                // always returns false. Route through js_bigint_cmp which
                // returns -1/0/1 for the three bigint ordering outcomes.
                //
                // For RELATIONAL ops (`<`, `<=`, `>`, `>=`) this direct cmp is only
                // valid when BOTH operands are statically BigInt — `js_bigint_cmp`
                // dereferences both as BigInt pointers. A *mixed* relational like
                // `1n < Infinity` or `0n < "1"` needs the full abstract relational
                // comparison (BigInt-vs-Number / BigInt-vs-String coercion), so it
                // falls through to `js_rel_*` below. Equality (`===`/`==`) keeps the
                // either-side gate (its own cross-type handling is unchanged).
                let is_relational_op = matches!(
                    op,
                    CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge
                );
                // The `js_bigint_cmp` fast path is valid ONLY when BOTH operands are
                // statically BigInt. The previous equality variant fired when *either*
                // side was BigInt and fed `js_bigint_cmp` a non-BigInt operand
                // (`0n != undefined`, `0n == ""`), dereferencing an undefined/string
                // NaN-box as a BigIntHeader → garbage. Mixed-type BigInt equality now
                // falls through to `js_loose_eq` (loose, with full BigInt coercion) /
                // `fcmp` (strict, where a type mismatch is correctly never-equal).
                // Relational mixed-type already fell through to `js_rel_*`.
                // A declared type is no proof, so both tags are tested.
                let bigint_fast_path = is_bigint_expr(ctx, left) && is_bigint_expr(ctx, right);
                if bigint_fast_path {
                    return Ok(lower_declared_bigint_compare(ctx, *op, &l, &r));
                }
                // Symbol identity is raw pointer identity when at least one
                // operand is proven from a Symbol constructor. Unlike arrays,
                // Symbols never relocate through grow forwarding, and unlike
                // GC-arena objects their system allocation is never evacuated.
                // Thus different bits are decisively unequal without entering
                // `js_eq`'s tracked-GC forwarding classifier. This is the hot
                // sentinel shape `value === MISSING_COMPONENT` in codehz/ecs.
                // STRICT only: loose equality still has coercion/throw rules.
                let either_proven_symbol =
                    is_proven_symbol_expr(ctx, left) || is_proven_symbol_expr(ctx, right);
                // A class value is its class's pinned function object — one
                // per class, never moved or forwarded — so strict identity
                // against one is bit identity too.
                let either_class_value =
                    is_class_value_expr(ctx, left) || is_class_value_expr(ctx, right);
                if (either_proven_symbol || either_class_value)
                    && matches!(op, CompareOp::Eq | CompareOp::Ne)
                {
                    let blk = ctx.block();
                    let l_bits = blk.bitcast_double_to_i64(&l);
                    let r_bits = blk.bitcast_double_to_i64(&r);
                    let bit = if matches!(op, CompareOp::Ne) {
                        blk.icmp_ne(I64, &l_bits, &r_bits)
                    } else {
                        blk.icmp_eq(I64, &l_bits, &r_bits)
                    };
                    let tagged = blk.select(
                        I1,
                        &bit,
                        I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged));
                }
                // Boolean equality fast path: NaN-tagged TAG_TRUE/FALSE
                // bits don't compare correctly with fcmp. For
                // ===/!== where EITHER side is statically boolean, compare
                // the raw i64 bits via icmp. icmp on bits also works for
                // any other NaN-tagged value (string ptr, object ptr) when
                // the bool literal is on one side — TAG_TRUE bits never
                // match a string/pointer, so the result is correctly false.
                // STRICT only: for LooseEq/LooseNe, booleans need coercion
                // (false == "" → true) which the later js_loose_eq handles.
                let either_bool = is_bool_expr(ctx, left) || is_bool_expr(ctx, right);
                if either_bool && matches!(op, CompareOp::Eq | CompareOp::Ne) {
                    let blk = ctx.block();
                    let l_bits = blk.bitcast_double_to_i64(&l);
                    let r_bits = blk.bitcast_double_to_i64(&r);
                    let bit = if matches!(op, CompareOp::Ne | CompareOp::LooseNe) {
                        blk.icmp_ne(I64, &l_bits, &r_bits)
                    } else {
                        blk.icmp_eq(I64, &l_bits, &r_bits)
                    };
                    let tagged = blk.select(
                        crate::types::I1,
                        &bit,
                        I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged));
                }
                // Null/Undefined literal fast path: `x === null` / `x === undefined` /
                // `x !== null` etc. Both TAG_NULL and TAG_UNDEFINED are NaN-tagged
                // doubles, so fcmp is unordered (always false) and the string/js_eq
                // fallbacks misclassify these tags as "invalid string → both equal".
                // Compare raw i64 bits directly.
                //
                // For LooseEq/LooseNe (== / !=), null and undefined are loosely
                // equal to each other but not to anything else. Handle that by
                // routing `x == null` to `(bits == TAG_NULL) | (bits == TAG_UNDEF)`.
                let left_is_null = matches!(left.as_ref(), Expr::Null);
                let left_is_undef = matches!(left.as_ref(), Expr::Undefined);
                let right_is_null = matches!(right.as_ref(), Expr::Null);
                let right_is_undef = matches!(right.as_ref(), Expr::Undefined);
                let either_nullish_lit =
                    left_is_null || left_is_undef || right_is_null || right_is_undef;
                if either_nullish_lit
                    && matches!(
                        op,
                        CompareOp::Eq | CompareOp::Ne | CompareOp::LooseEq | CompareOp::LooseNe
                    )
                {
                    let blk = ctx.block();
                    let l_bits = blk.bitcast_double_to_i64(&l);
                    let r_bits = blk.bitcast_double_to_i64(&r);
                    let is_loose = matches!(op, CompareOp::LooseEq | CompareOp::LooseNe);
                    let bit = if is_loose {
                        // Loose equality: x == null → (x === null) || (x === undefined)
                        let eq_l_r = blk.icmp_eq(I64, &l_bits, &r_bits);
                        let cmp_l_null = blk.icmp_eq(I64, &l_bits, crate::nanbox::TAG_NULL_I64);
                        let cmp_l_undef =
                            blk.icmp_eq(I64, &l_bits, crate::nanbox::TAG_UNDEFINED_I64);
                        let cmp_r_null = blk.icmp_eq(I64, &r_bits, crate::nanbox::TAG_NULL_I64);
                        let cmp_r_undef =
                            blk.icmp_eq(I64, &r_bits, crate::nanbox::TAG_UNDEFINED_I64);
                        let l_nullish = blk.or(crate::types::I1, &cmp_l_null, &cmp_l_undef);
                        let r_nullish = blk.or(crate::types::I1, &cmp_r_null, &cmp_r_undef);
                        let both_nullish = blk.and(crate::types::I1, &l_nullish, &r_nullish);
                        blk.or(crate::types::I1, &eq_l_r, &both_nullish)
                    } else {
                        // Strict equality: bit-exact compare
                        blk.icmp_eq(I64, &l_bits, &r_bits)
                    };
                    let bit_final = if matches!(op, CompareOp::Ne | CompareOp::LooseNe) {
                        blk.xor(crate::types::I1, &bit, "true")
                    } else {
                        bit
                    };
                    let tagged = blk.select(
                        crate::types::I1,
                        &bit_final,
                        I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged));
                }
                // Strict equality against a string LITERAL. Decidable inline for
                // every runtime shape (see `lower_string_literal_strict_eq`), so it
                // pre-empts all the arms below — including the `js_eq` tail that an
                // `any`-typed operand like `n.kind` would otherwise take, one call
                // pair per comparison. Strict only: loose `==` coerces (`"5" == 5`)
                // and stays on `js_loose_eq`. `Expr::WtfString` is excluded — its
                // pool bytes are the WTF-8 encoding, not `str::as_bytes`.
                let lit_on_right = matches!(right.as_ref(), Expr::String(_));
                let lit_on_left = !lit_on_right && matches!(left.as_ref(), Expr::String(_));
                if (lit_on_right || lit_on_left) && matches!(op, CompareOp::Eq | CompareOp::Ne) {
                    // Source order: the non-literal operand may have side effects.
                    let (val, lit_box, lit) = if lit_on_right {
                        let Expr::String(s) = right.as_ref() else {
                            unreachable!("lit_on_right implies Expr::String")
                        };
                        (l, r, s.clone())
                    } else {
                        let Expr::String(s) = left.as_ref() else {
                            unreachable!("lit_on_left implies Expr::String")
                        };
                        (r, l, s.clone())
                    };
                    // The operand's declared literal union (`c: "white" |
                    // "black"`) names the values it usually holds: the other
                    // members' pool handles settle the false case by identity
                    // alone. Only a speed hint — a value matching none of them
                    // takes the full test, so a lying annotation costs nothing.
                    let operand = if lit_on_right {
                        left.as_ref()
                    } else {
                        right.as_ref()
                    };
                    let others: Vec<String> = literal_union_members(ctx, operand)
                        .into_iter()
                        .filter(|m| *m != lit)
                        .take(4)
                        .collect();
                    let other_boxes: Vec<String> = others
                        .iter()
                        .map(|m| super::lower_expr(ctx, &Expr::String(m.clone())))
                        .collect::<Result<_>>()?;
                    let bit = lower_string_literal_strict_eq_with_others(
                        ctx,
                        &val,
                        &lit_box,
                        &lit,
                        &other_boxes,
                    );
                    let blk = ctx.block();
                    let bit_final = if matches!(op, CompareOp::Ne) {
                        blk.xor(I1, &bit, "true")
                    } else {
                        bit
                    };
                    let tagged = blk.select(
                        I1,
                        &bit_final,
                        I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged));
                }
                let left_element = is_string_claim(ctx, left);
                let right_element = is_string_claim(ctx, right);
                if matches!(op, CompareOp::Eq | CompareOp::Ne)
                    && (left_element || right_element)
                    && (left_element || is_declared_string_expr(ctx, left))
                    && (right_element || is_declared_string_expr(ctx, right))
                {
                    // Any pair that is not two strings is compared by
                    // `js_jsvalue_equals`.
                    let equal = lower_string_strict_eq_inline(ctx, &l, &r, false, true, true);
                    let blk = ctx.block();
                    let equal = blk.icmp_ne(I32, &equal, "0");
                    let result = if matches!(op, CompareOp::Ne) {
                        blk.xor(I1, &equal, "true")
                    } else {
                        equal
                    };
                    let tagged = blk.select(
                        I1,
                        &result,
                        I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged));
                }
                // "One side is statically string, other is unknown"
                // fallback: `c === Color.Red` where Color is a const
                // object. Neither js_eq (bit-compare, wrong for string
                // content) nor fcmp (NaN-tagged, always false) works.
                //
                // Dispatch through js_string_equals after extracting
                // both string pointers via js_get_string_pointer_unified.
                // That helper returns null for non-string NaN-tagged
                // values, which js_string_equals treats as "not equal"
                // — the correct answer when the unknown side isn't a
                // string at runtime.
                let both_strings_check = is_string_expr(ctx, left) && is_string_expr(ctx, right);
                // The non-statically-string operand collides through this
                // fast path when, at runtime, it is ALSO a non-string. Both
                // operands then funnel through `js_get_string_pointer_unified`,
                // which returns 0 for any non-string NaN-boxed value (numbers,
                // class refs / InjectionTokens, plain objects, …). The
                // subsequent `js_string_equals(0, 0)` returns 1 (its
                // pointer-identity / both-null branches both report "equal"),
                // so two *distinct* non-string values wrongly compare `===`.
                //
                // This is exactly the NestJS DI `token === name` bug:
                // `name` is statically `string` (the destructured
                // `dependencyContext.name`) but at runtime holds a class ref
                // (e.g. `AppService`), and `token` is `any` holding a
                // *different* class ref (`AppController`) — both coerce to 0
                // and the inline `===` reports `true`, throwing
                // `UnknownDependencies` and aborting the app.
                //
                // The static `string` type is therefore a lie here (like the
                // #3576 number-vs-object case). When the OTHER operand is
                // statically `Any` (its runtime value is unconstrained and may
                // be a non-string), this fast path is unsound: route through
                // `js_eq`, which content-compares real strings (SSO + heap) AND
                // correctly distinguishes class refs / objects by identity.
                let other_side_is_any = |other: &Expr| -> bool {
                    matches!(
                        crate::type_analysis::static_type_of(ctx, other),
                        Some(HirType::Any) | None
                    )
                };
                let one_side_string = !both_strings_check
                    && ((is_string_expr(ctx, left)
                        && !is_numeric_expr(ctx, right)
                        && !is_bool_expr(ctx, right)
                        && !other_side_is_any(right))
                        || (is_string_expr(ctx, right)
                            && !is_numeric_expr(ctx, left)
                            && !is_bool_expr(ctx, left)
                            && !other_side_is_any(left)));
                // Only STRICT eq/ne use this string-pointer fast path. Loose `==`/`!=`
                // must fall through to `js_loose_eq` below: when one side is a boxed
                // String/primitive *wrapper* (a POINTER_TAG object, not a STRING_TAG
                // value), `js_get_string_pointer_unified` returns the raw ObjectHeader
                // pointer and `js_string_equals` reads it as a bogus string → wrong
                // result (`new String("x") == "x"` was `false`). `js_loose_eq` unboxes
                // the wrapper first. Strict `=== "lit"` is unaffected (both sides are
                // real strings at runtime). #boxed-loose-eq.
                if one_side_string && matches!(op, CompareOp::Eq | CompareOp::Ne) {
                    // Reuse the no-literal string prefix instead of sending
                    // every comparison through two unified-unbox calls. This
                    // is the hot shape of a specialized generic container:
                    // `this.keys[i]` has a concrete string type while `k`
                    // retains its `K` spelling. Identical pooled strings now
                    // leave after one bit compare; distinct heap strings call
                    // only `js_string_equals`. The boxed arm is byte-for-byte
                    // the old helper composition, so a lying annotation keeps
                    // its existing behaviour.
                    let i32_eq = lower_string_strict_eq_inline(ctx, &l, &r, true, false, false);
                    let blk = ctx.block();
                    let bit = blk.icmp_ne(I32, &i32_eq, "0");
                    let bit_final = if matches!(op, CompareOp::Ne | CompareOp::LooseNe) {
                        blk.xor(crate::types::I1, &bit, "true")
                    } else {
                        bit
                    };
                    let tagged = blk.select(
                        crate::types::I1,
                        &bit_final,
                        I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged));
                }
                // Generic equality fallback: when neither operand is
                // statically numeric, dispatch through js_eq which
                // handles strings, booleans, objects, null, undefined
                // via NaN-tag inspection. Used by `eq` helpers in tests
                // that take `any` and pass NaN-tagged values.
                let either_non_numeric =
                    !is_numeric_expr(ctx, left) && !is_numeric_expr(ctx, right);
                let only_eq = matches!(
                    op,
                    CompareOp::Eq | CompareOp::LooseEq | CompareOp::Ne | CompareOp::LooseNe
                );
                // We still let the more specific paths below win for
                // statically-typed string/bool operands; this fallback
                // only handles the truly-Any case.
                let unknown_l = !is_numeric_expr(ctx, left)
                    && !is_string_expr(ctx, left)
                    && !is_bool_expr(ctx, left);
                let unknown_r = !is_numeric_expr(ctx, right)
                    && !is_string_expr(ctx, right)
                    && !is_bool_expr(ctx, right);
                if either_non_numeric && only_eq && unknown_l && unknown_r {
                    // Use js_loose_eq for == / != (handles null==undefined,
                    // cross-type coercion). STRICT `===`/`!==` gets the inline
                    // prefix instead: the operands that reach here are
                    // unconstrained, and a generic-container key scan
                    // (`this.keys[i] === k`) spends its whole cost on this one
                    // call. Loose `==`'s cross-type coercions are not
                    // bit-decidable, so it keeps the bare call.
                    let result_bits = if matches!(op, CompareOp::LooseEq | CompareOp::LooseNe) {
                        lower_loose_eq_inline_any(ctx, &l, &r)
                    } else {
                        let ordinary_identity = ordinary_object_identity(ctx, left)
                            || ordinary_object_identity(ctx, right);
                        lower_strict_eq_inline_any(ctx, &l, &r, ordinary_identity)
                    };
                    let blk = ctx.block();
                    let result = blk.bitcast_i64_to_double(&result_bits);
                    if matches!(op, CompareOp::Ne | CompareOp::LooseNe) {
                        let cmp = blk.icmp_eq(I64, &result_bits, crate::nanbox::TAG_TRUE_I64);
                        let inv = blk.xor(crate::types::I1, &cmp, "true");
                        let tagged = blk.select(
                            crate::types::I1,
                            &inv,
                            I64,
                            crate::nanbox::TAG_TRUE_I64,
                            crate::nanbox::TAG_FALSE_I64,
                        );
                        return Ok(blk.bitcast_i64_to_double(&tagged));
                    }
                    return Ok(result);
                }

                // String equality fast path: fcmp doesn't work on
                // NaN-tagged string pointers (NaN comparisons are
                // unordered → always false). When both operands are
                // statically strings, dispatch through js_string_equals.
                let both_strings = is_string_expr(ctx, left) && is_string_expr(ctx, right);
                // Representation-selection Phase 3a: when a canonical-Str local
                // is an operand, tag-dispatch inline instead of paying the two
                // opaque (SSO-heap-materializing) unified unbox calls: both
                // proven heap → direct `js_string_equals(h, h)` on the raw
                // handles; any other mix → one `js_jsvalue_equals` call, which
                // content-compares heap × SSO without materializing and never
                // number-coerces (a lying annotation gets exact `===`
                // semantics, strictly closer to spec than the legacy path).
                let canonical_str_involved = matches!(
                    left.as_ref(), Expr::LocalGet(id) if crate::expr::local_is_canonical_str(ctx, *id)
                ) || matches!(
                    right.as_ref(), Expr::LocalGet(id) if crate::expr::local_is_canonical_str(ctx, *id)
                );
                if both_strings
                    && canonical_str_involved
                    && matches!(
                        op,
                        CompareOp::Eq | CompareOp::LooseEq | CompareOp::Ne | CompareOp::LooseNe
                    )
                {
                    let i32_eq = lower_string_strict_eq_inline(ctx, &l, &r, false, true, false);
                    let blk = ctx.block();
                    let bit = blk.icmp_ne(I32, &i32_eq, "0");
                    let bit_final = if matches!(op, CompareOp::Ne | CompareOp::LooseNe) {
                        blk.xor(crate::types::I1, &bit, "true")
                    } else {
                        bit
                    };
                    let tagged_i64 = blk.select(
                        crate::types::I1,
                        &bit_final,
                        crate::types::I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged_i64));
                }
                if both_strings
                    && matches!(
                        op,
                        CompareOp::Eq | CompareOp::LooseEq | CompareOp::Ne | CompareOp::LooseNe
                    )
                {
                    // Issue #214: SSO-safe unbox — the inline mask returns
                    // garbage for SHORT_STRING_TAG values (e.g. SSO results
                    // from `JSON.parse('["hello"]')[0]`), causing
                    // `js_string_equals` to deref the inline payload bytes.
                    // That unbox is now the *fallback* arm: identical bits and
                    // SSO x SSO are answered inline, which is what keeps a pair of
                    // short runtime strings (`charAt`, `substring`) from
                    // materializing two throwaway heap copies per comparison.
                    let i32_eq = lower_string_strict_eq_inline(ctx, &l, &r, true, true, false);
                    let blk = ctx.block();
                    let bit = blk.icmp_ne(I32, &i32_eq, "0");
                    let bit_final = if matches!(op, CompareOp::Ne | CompareOp::LooseNe) {
                        blk.xor(crate::types::I1, &bit, "true")
                    } else {
                        bit
                    };
                    let tagged_i64 = blk.select(
                        crate::types::I1,
                        &bit_final,
                        crate::types::I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged_i64));
                }
                // String relational fast path: `s1 < s2`, `s1 > s2`, etc.
                // fcmp on NaN-tagged pointers is unordered (always false),
                // so dispatch through js_string_compare which returns
                // -1/0/1 like memcmp. Then test the result against 0 with
                // the right icmp predicate.
                // Representation-selection Phase 3a: relational counterpart of
                // the canonical-Str equality arm above — both proven heap →
                // direct `js_string_compare(h, h)`; any other mix → one
                // `js_string_compare_value` call (SSO-aware, no heap
                // materialization, numbers coerced via their decimal string
                // form exactly like the legacy unified path).
                if both_strings
                    && canonical_str_involved
                    && matches!(
                        op,
                        CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge
                    )
                {
                    let cmp_i32 = canonical_str_cmp_dispatch(
                        ctx,
                        &l,
                        &r,
                        "js_string_compare",
                        "js_string_compare_value",
                        "strcmp",
                    );
                    let blk = ctx.block();
                    let bit = match op {
                        CompareOp::Lt => blk.icmp_slt(I32, &cmp_i32, "0"),
                        CompareOp::Le => blk.icmp_sle(I32, &cmp_i32, "0"),
                        CompareOp::Gt => blk.icmp_sgt(I32, &cmp_i32, "0"),
                        CompareOp::Ge => blk.icmp_sge(I32, &cmp_i32, "0"),
                        _ => unreachable!(),
                    };
                    let tagged_i64 = blk.select(
                        crate::types::I1,
                        &bit,
                        crate::types::I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged_i64));
                }
                // Two operands of which one is a string only by its declared
                // type compare by `js_rel_*` below.
                if both_strings
                    && crate::type_analysis::string_value_is_runtime_guaranteed(ctx, left)
                    && crate::type_analysis::string_value_is_runtime_guaranteed(ctx, right)
                    && matches!(
                        op,
                        CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge
                    )
                {
                    let blk = ctx.block();
                    // Issue #214: SSO-safe unbox.
                    let l_handle = lend_str_handle(blk, &l);
                    let r_handle = lend_str_handle(blk, &r);
                    let cmp_i32 = blk.call(
                        I32,
                        "js_string_compare",
                        &[(I64, &l_handle), (I64, &r_handle)],
                    );
                    let bit = match op {
                        CompareOp::Lt => blk.icmp_slt(I32, &cmp_i32, "0"),
                        CompareOp::Le => blk.icmp_sle(I32, &cmp_i32, "0"),
                        CompareOp::Gt => blk.icmp_sgt(I32, &cmp_i32, "0"),
                        CompareOp::Ge => blk.icmp_sge(I32, &cmp_i32, "0"),
                        _ => unreachable!(),
                    };
                    let tagged_i64 = blk.select(
                        crate::types::I1,
                        &bit,
                        crate::types::I64,
                        crate::nanbox::TAG_TRUE_I64,
                        crate::nanbox::TAG_FALSE_I64,
                    );
                    return Ok(blk.bitcast_i64_to_double(&tagged_i64));
                }

                // Loose equality (==, !=): dispatch through js_loose_eq
                // which handles cross-type coercion (null==undefined,
                // "1"==1, false==0, etc.). Strict === already handled
                // above by the typed fast paths.
                // Between Numbers and `undefined` the facts' compare is exact
                // for `==` too (`lower_facts_number_compare`).
                if matches!(op, CompareOp::LooseEq | CompareOp::LooseNe)
                    && let Some(v) = lower_facts_number_compare(ctx, *op, left, right, &l, &r)?
                {
                    return Ok(v);
                }
                if matches!(op, CompareOp::LooseEq | CompareOp::LooseNe) {
                    let result_bits = lower_loose_eq_inline_any(ctx, &l, &r);
                    let blk = ctx.block();
                    if matches!(op, CompareOp::LooseNe) {
                        let cmp = blk.icmp_eq(I64, &result_bits, crate::nanbox::TAG_TRUE_I64);
                        let inv = blk.xor(crate::types::I1, &cmp, "true");
                        let tagged = blk.select(
                            crate::types::I1,
                            &inv,
                            I64,
                            crate::nanbox::TAG_TRUE_I64,
                            crate::nanbox::TAG_FALSE_I64,
                        );
                        return Ok(blk.bitcast_i64_to_double(&tagged));
                    }
                    return Ok(blk.bitcast_i64_to_double(&result_bits));
                }

                // P3 B1, C1 (`facts_canonical`): both operands proven plain
                // Numbers (or Number-or-undefined), at least one by the facts.
                if let Some(v) = lower_facts_number_compare(ctx, *op, left, right, &l, &r)? {
                    return Ok(v);
                }

                // An ordered relational compare (`<`, `<=`, `>`, `>=`) whose
                // operands aren't BOTH statically numeric needs the full ECMAScript
                // Abstract Relational Comparison: ToPrimitive (`{valueOf}`/`Date`),
                // lexicographic string compare, BigInt-vs-Number/String coercion,
                // and null/boolean/string ToNumber. A bare `fcmp` mishandles all of
                // these (NaN-boxed operands are unordered → always `false`). Route
                // through the runtime `js_rel_*` helpers, which return a NaN-boxed
                // boolean. The statically-numeric case keeps the bare `fcmp` fast
                // path below (and Dates are subsumed — they aren't numeric_expr).
                let left_numeric = compare_operand_is_numeric(ctx, left);
                let right_numeric = compare_operand_is_numeric(ctx, right);
                let both_numeric = left_numeric && right_numeric;
                let exactly_one_numeric = left_numeric ^ right_numeric;
                if matches!(op, CompareOp::Eq | CompareOp::Ne) && exactly_one_numeric {
                    return Ok(lower_strict_eq_against_number(
                        ctx,
                        if left_numeric { right } else { left },
                        *op,
                        &l,
                        &r,
                        !left_numeric,
                        matches!(if left_numeric { left.as_ref() } else { right.as_ref() },
                            Expr::Integer(n) if i32::try_from(*n).is_ok())
                            || matches!(if left_numeric { left.as_ref() } else { right.as_ref() },
                                Expr::Number(n) if n.is_finite() && n.fract() == 0.0
                                    && *n >= i32::MIN as f64 && *n <= i32::MAX as f64)
                            || super::i32_fast_path::is_known_i32_range(
                                ctx,
                                if left_numeric { left } else { right },
                            ),
                    ));
                }
                if is_relational_op && !both_numeric {
                    let (pred, fname) = match op {
                        CompareOp::Lt => ("olt", "js_rel_lt"),
                        CompareOp::Le => ("ole", "js_rel_le"),
                        CompareOp::Gt => ("ogt", "js_rel_gt"),
                        CompareOp::Ge => ("oge", "js_rel_ge"),
                        _ => unreachable!(),
                    };
                    // #8876: one operand statically proven numeric takes the
                    // specialized inline form first.
                    if exactly_one_numeric {
                        return Ok(lower_relational_against_number(
                            ctx,
                            *op,
                            &l,
                            &r,
                            !left_numeric,
                            fname,
                        ));
                    }
                    // #8885: neither is statically proven, but two plain numbers
                    // are the overwhelmingly common dynamic shape (erased ids,
                    // PIC-loaded fields); they take the raw `fcmp` inline and
                    // everything else keeps the helper.
                    let (bits, bit) = lower_dynamic_compare_bits(ctx, &l, &r, pred, fname, false);
                    let boxed = ctx.block().bitcast_i64_to_double(&bits);
                    publish_branch_bit(ctx, &boxed, bit);
                    return Ok(boxed);
                }
                // Strict ===/!== where the operands are NOT both certainly
                // numeric must NOT fall to the bare fcmp tail: a declared
                // `Number` local can carry an object at runtime (`var a = 2;
                // f(){ a = o; } f(); a === o` — the static type lies, and fcmp
                // on NaN-boxed pointers is unordered → permanently false).
                // js_eq answers correctly for every runtime shape, including
                // the honest number-vs-object case (#3576 probe family).
                if matches!(op, CompareOp::Eq | CompareOp::Ne) && !both_numeric {
                    let ordinary_identity =
                        ordinary_object_identity(ctx, left) || ordinary_object_identity(ctx, right);
                    let result_bits = lower_strict_eq_inline_any(ctx, &l, &r, ordinary_identity);
                    let blk = ctx.block();
                    if matches!(op, CompareOp::Ne) {
                        let cmp = blk.icmp_eq(I64, &result_bits, crate::nanbox::TAG_TRUE_I64);
                        let inv = blk.xor(crate::types::I1, &cmp, "true");
                        let tagged = blk.select(
                            crate::types::I1,
                            &inv,
                            I64,
                            crate::nanbox::TAG_TRUE_I64,
                            crate::nanbox::TAG_FALSE_I64,
                        );
                        return Ok(blk.bitcast_i64_to_double(&tagged));
                    }
                    return Ok(blk.bitcast_i64_to_double(&result_bits));
                }
                let pred = match op {
                    CompareOp::Eq => "oeq",
                    // !== uses `une` (unordered or not equal), NOT `one`.
                    // `one` is "ordered and not equal" which returns false
                    // when either operand is NaN. JS !== on NaN must return
                    // true: NaN !== NaN → !(NaN === NaN) → !false → true.
                    CompareOp::Ne => "une",
                    CompareOp::Lt => "olt",
                    CompareOp::Le => "ole",
                    CompareOp::Gt => "ogt",
                    CompareOp::Ge => "oge",
                    // LooseEq/Ne handled above
                    CompareOp::LooseEq | CompareOp::LooseNe => unreachable!(),
                };
                let blk = ctx.block();
                let bit = blk.fcmp(pred, &l, &r);
                let tag_true_i64 = crate::nanbox::TAG_TRUE_I64;
                let tag_false_i64 = crate::nanbox::TAG_FALSE_I64;
                let tagged_i64 = blk.select(
                    crate::types::I1,
                    &bit,
                    crate::types::I64,
                    tag_true_i64,
                    tag_false_i64,
                );
                Ok(blk.bitcast_i64_to_double(&tagged_i64))
            })
        }

        // -------- Objects (Phase B.4) --------
        // `{ k1: v1, k2: v2, … }` literal: allocate, set each field by
        // name (key string sourced from the StringPool), NaN-box the
        // pointer via js_nanbox_pointer.
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

#[cfg(test)]
#[path = "scopebox_identity_tests.rs"]
mod scopebox_identity_tests;
