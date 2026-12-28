//! DECISIONS 217 (owner 2026-12-13, lane OPT2): the computed-key `__proto__`
//! guard of a [[Set]].
//!
//! Without `--allow-computed-proto-writes` the whole-program facts assume
//! that a property write whose key is not the literal `__proto__`
//! (`perry_hir::proto_key`, the one definition: the compile-time constant)
//! never has the key `"__proto__"` (`perry-wpfacts` `solve/store.rs`,
//! `StoreSite::proto_literal`). Every such write is checked here: the key
//! expression of an `IndexSet`, a computed `PutValueSet`, an `IndexUpdate` or
//! an `ObjectSuperPropertySet` is marked while its node lowers, and
//! `lower_expr` calls `js_proto_key_guard(key)` right after that expression
//! evaluates, whichever sub-path lowers the store. A key the compiler knows
//! (a literal, a Number, a well-known Symbol, a numeric-typed expression)
//! gets no call. `main` arms the runtime's own [[Set]] funnels
//! (`Object.assign`, `Reflect.set`, an object key after ToPropertyKey).

use super::FnCtx;
use crate::types::DOUBLE;
use perry_hir::Expr;
use std::cell::RefCell;

pub(crate) use crate::proto_guard_flag::allowed;

thread_local! {
    /// The key expressions whose evaluated value is checked (by address).
    static KEYS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

/// The checked key of a [[Set]] node lowered here: the one definition
/// (`perry_hir::proto_key::checked_set_key`, which the facts use too).
/// `Reflect.set` checks its key in the runtime (`js_reflect_set`; a literal
/// key lowers to `js_reflect_set_literal_key`, `proxy_reflect.rs`).
fn computed_key(expr: &Expr) -> Option<&Expr> {
    match expr {
        Expr::ReflectSet { .. } => None,
        _ => perry_hir::proto_key::checked_set_key(expr),
    }
}

/// May the (non-literal) key of a [[Set]] be `"__proto__"` at run time? A
/// key whose value the compiler knows to be another string, a number or a
/// well-known Symbol cannot be.
fn needs_guard(ctx: &FnCtx<'_>, key: &Expr) -> bool {
    !matches!(
        key,
        Expr::String(_) | Expr::Number(_) | Expr::Integer(_) | Expr::WellKnownSymbol(_)
    ) && !crate::type_analysis::is_numeric_expr(ctx, key)
        && !never_string(key)
        && !allowed()
}

/// The operator alone fixes the value's type to a non-string: an update
/// (`x++`, `o.k--`, `a[i]++`) yields ToNumeric of the old value (a Number or
/// a BigInt), a unary operator a Number, a BigInt or a Boolean, a comparison
/// a Boolean, a binary operator other than `+` a Number or a BigInt. None is
/// ever the string `"__proto__"`, whatever the operands hold.
fn never_string(key: &Expr) -> bool {
    match key {
        Expr::Update { .. }
        | Expr::PropertyUpdate { .. }
        | Expr::IndexUpdate { .. }
        | Expr::Unary { .. }
        | Expr::Compare { .. } => true,
        Expr::Binary { op, .. } => !matches!(op, perry_hir::BinaryOp::Add),
        _ => false,
    }
}

/// Lower the store `expr` with its computed key marked for the guard.
pub(crate) fn guarded<R>(
    ctx: &mut FnCtx<'_>,
    expr: &Expr,
    f: impl FnOnce(&mut FnCtx<'_>) -> R,
) -> R {
    let Some(key) = computed_key(expr).filter(|k| needs_guard(ctx, k)) else {
        return f(ctx);
    };
    let at = key as *const Expr as usize;
    KEYS.with(|k| k.borrow_mut().push(at));
    let r = f(ctx);
    KEYS.with(|k| {
        let mut k = k.borrow_mut();
        if let Some(i) = k.iter().rposition(|&x| x == at) {
            k.remove(i);
        }
    });
    r
}

/// `lower_expr`'s hook: `expr` evaluated to `value`; a marked key is checked.
pub(crate) fn after_lower(ctx: &mut FnCtx<'_>, expr: &Expr, value: &str) {
    let at = expr as *const Expr as usize;
    if KEYS.with(|k| {
        let k = k.borrow();
        !k.is_empty() && k.contains(&at)
    }) {
        emit_check(ctx, value);
    }
}

/// The check, inline up to the runtime call: only a heap string (a short
/// string holds at most 5 bytes) of UTF-16 length 9 can spell
/// `"__proto__"`; that one calls `js_proto_key_guard`, which compares the
/// bytes and stops the program on a match. Every other key costs a shift,
/// a compare and (for a heap string) one header load.
fn emit_check(ctx: &mut FnCtx<'_>, value: &str) {
    use crate::nanbox::{POINTER_MASK_I64, STRING_TAG_TOP16_I64};
    use crate::types::{I1, I32, I64};
    let bits = ctx.block().bitcast_double_to_i64(value);
    let tag = ctx.block().lshr(I64, &bits, "48");
    // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
    let is_heap = ctx.block().icmp_eq(I64, &tag, STRING_TAG_TOP16_I64);
    let handle = ctx.block().and(I64, &bits, POINTER_MASK_I64);
    let handle_ok = ctx.block().icmp_uge(I64, &handle, "4096");
    let heap = ctx.block().and(I1, &is_heap, &handle_ok);
    let entry_idx = ctx.current_block;
    let len_idx = ctx.new_block("protokey.len");
    let call_idx = ctx.new_block("protokey.call");
    let done_idx = ctx.new_block("protokey.done");
    let (len_l, call_l, done_l) = (
        ctx.block_label(len_idx),
        ctx.block_label(call_idx),
        ctx.block_label(done_idx),
    );
    let not_heap_l = if super::nanbox_inline::may_equal_growing_string("__proto__".len()) {
        let growing_idx = ctx.new_block("protokey.growing");
        let growing_l = ctx.block_label(growing_idx);
        ctx.current_block = growing_idx;
        let growing = super::nanbox_inline::emit_is_growing_string(ctx.block(), &bits);
        ctx.block().cond_br(&growing, &call_l, &done_l);
        growing_l
    } else {
        done_l.clone()
    };
    ctx.current_block = entry_idx;
    ctx.block().cond_br(&heap, &len_l, &not_heap_l);
    ctx.current_block = len_idx;
    let hdr = ctx.block().inttoptr(I64, &handle);
    // `StringHeader::utf16_len` is at offset 0 (runtime ABI pin).
    let len = ctx.block().load(I32, &hdr);
    let nine = ctx.block().icmp_eq(I32, &len, "9");
    ctx.block().cond_br(&nine, &call_l, &done_l);
    ctx.current_block = call_idx;
    ctx.block()
        .call_void("js_proto_key_guard", &[(DOUBLE, value)]);
    ctx.block().br(&done_l);
    ctx.current_block = done_idx;
}

/// A `const` local's string is a static write key unless it spells
/// `"__proto__"` under the assumption: only the literal is the setter.
pub(crate) fn const_key_admitted(property: &str) -> bool {
    property != "__proto__" || allowed()
}
