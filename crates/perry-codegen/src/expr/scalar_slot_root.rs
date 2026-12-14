//! GC rooting for scalar-replaced object fields and array elements (#6968).
//!
//! # The hole this closes
//!
//! Scalar replacement turns `const o = { a: fresh(), b: n }` into one
//! entry-block alloca per field and deletes the object. Those allocas belong
//! to no HIR local, so `collect_pointer_typed_locals` — which assigns shadow
//! slots by walking `Stmt::Let` — never sees them, and nothing ever calls
//! `js_shadow_slot_bind` for them:
//!
//! ```llvm
//!   %r13 = call double @perry_fn_m__fresh(double 0.0)
//!   store double %r13, ptr %r10          ; o.a — a bare, unrooted alloca
//!   %r16 = call double @perry_fn_m__churn(double %r15)  ; collects; %r10 swept
//! ```
//!
//! The object *local* does get a slot reserved (it is pointer-typed), but
//! lowering only ever clears it — there is no object handle to bind, which is
//! why #6951/#6972's object-literal rooting does not reach this shape.
//!
//! Until #6977 this was invisible: `gc_check_trigger` forces a conservative
//! native-stack scan, which finds the alloca. With precise roots only
//! (`PERRY_CONSERVATIVE_STACK_SCAN=off`) the value is swept out from under
//! the alloca and the program reads freed memory.
//!
//! # What is emitted
//!
//! At each store into such an alloca whose value may be a heap reference:
//! reserve one shadow-frame slot for that alloca (once) and bind it, exactly
//! as `expr::emit_shadow_slot_update_for_expr` does for an ordinary
//! pointer-typed local. `js_shadow_slot_bind` records `slot_ptrs[slot] =
//! alloca`, so both a mark-sweep root walk and an evacuating minor's
//! rewrite pass reach the real alloca rather than a stale mirror.
//!
//! The bind runs **once, in the function-entry setup** — not at each store.
//! It records `slot_ptrs[idx] = alloca`, making the alloca an active mutable
//! root. For an entry-hoisted alloca this is loop-invariant: the address never
//! changes, and every reader
//! of a bound slot (`visit_shadow_stack_root_slots`, `js_shadow_slot_get`)
//! dereferences `slot_ptrs[idx]` in preference to the `stack[idx]` mirror, so
//! the mirror is dead storage. FinalRootRemark rescans the alloca, so there is
//! no per-store root barrier work.
//!
//! This is the same treatment `enable_persistent_shadow_slot_for_array_alias`
//! already gives a `const item = arr[i]` alias, for the same reason.
//!
//! The hoist does **not** move when the rooted value is read. The collector
//! reads the alloca at collection time, exactly as it did when the bind sat at
//! the store; nothing is snapshotted into a register and re-read later. What
//! disappears is a redundant copy, not an observation point.
//!
//! # Why the slot must be initialized before the bind
//!
//! Binding at entry makes the slot `active` from function entry, so the
//! collector starts dereferencing the alloca *before* any store reaches it. An
//! uninitialized alloca would hand the root-word decoder stack garbage that
//! can pass `is_plausible_heap_addr`. Every path that hoists a bind therefore
//! initializes its alloca to `undefined` in `entry_allocas`, ahead of the
//! `entry_post_init_setup` region the bind lands in.
//!
//! # The gate
//!
//! Emission is skipped when the stored value cannot be a heap reference.
//! That decision is made from the **lowering**, never the declared type
//! (#6997): the predicate is `expr_is_known_non_pointer_shadow_value`, the
//! very one that decides whether an ordinary pointer local's slot is bound
//! or cleared. A field whose values are all numbers therefore costs nothing
//! — no slot, no call, no growth of the frame.

use super::*;

use perry_hir::Expr;

use crate::types::{DOUBLE, I32, PTR};

/// Root the scalar-replacement alloca `slot` against the value expression
/// that was just stored into it.
///
/// Callers that store a canonicalized raw `f64` (the `numeric_store` arm of
/// `expr::property_set`) must not call this at all: those bits are a plain
/// double by construction, and reserving a slot for them would be pure waste.
pub(crate) fn root_scalar_replaced_slot(ctx: &mut FnCtx<'_>, slot: &str, value: &Expr) {
    if expr_is_known_non_pointer_shadow_value(ctx, value) {
        return;
    }
    root_entry_alloca(ctx, slot);
}

/// Root a scalar-replacement alloca whose stored value has no HIR expression
/// to gate on because codegen synthesized it.
///
/// Used by the scalar-replaced `String.prototype.split` arm, whose element
/// slots receive `js_string_split_part_value` results — heap strings with
/// nothing else referring to them.
pub(crate) fn root_scalar_replaced_slot_unconditional(ctx: &mut FnCtx<'_>, slot: &str) {
    root_entry_alloca(ctx, slot);
}

/// Cache a GC-pointer global in a function-entry slot and make that cached
/// copy a mutable root.
///
/// Registering the global itself keeps the object live and rewrites the
/// global, but an old-page move must also rewrite every function-local copy
/// loaded before the move. The bind is emitted in the same post-init setup
/// region, immediately after `entry_init_load_global` stores the initialized
/// value, so the collector never observes an uninitialized slot. There is no
/// per-store incremental barrier: the registered global already owns
/// liveness, and this immutable duplicate exists only to receive rewrites.
pub(crate) fn entry_init_load_rooted_global(
    ctx: &mut FnCtx<'_>,
    global_name: &str,
    ty: crate::types::LlvmType,
) -> String {
    let slot = ctx.func.entry_init_load_global(global_name, ty);
    let Some(idx) = ctx.func.reserve_shadow_slot() else {
        return slot;
    };
    ctx.scalar_slot_shadow_slots.insert(slot.clone(), idx);
    ctx.func.entry_setup_call_void(
        "js_shadow_slot_bind",
        &[(I32, &idx.to_string()), (PTR, &slot)],
    );
    slot
}

/// Make an arbitrary entry-block alloca a **rewritten** GC root (#7202).
///
/// Scalar replacement is not the only producer of storage that holds a heap
/// value and has no HIR local: the inline-constructor `this` slot
/// (`lower_call/new.rs`), a closure's captured `this` / `new.target` slots
/// (`codegen/closure.rs`) and a `catch (e)` parameter slot (`stmt/try_stmt.rs`)
/// are all bare `alloca_entry`s that live across arbitrary user code. A bare
/// alloca is neither a shadow slot nor a temp root, so an evacuating minor
/// neither marks nor rewrites it and every load below the collection point
/// names from-space.
///
/// # Contract for callers
///
/// 1. **Seed the alloca to `undefined` in `entry_allocas` first.** The bind is
///    hoisted to entry setup, which makes the slot `active` from function entry
///    — the collector dereferences it before any store reaches it, and
///    uninitialized stack garbage can pass `is_plausible_heap_addr`.
/// 2. Call this on every path that can first make the alloca pointer-capable,
///    so the entry bind is emitted independent of control-flow order.
///
/// Binding (rather than temp-rooting) is what makes this a one-line fix at
/// ~30 read sites: every reader already does `load DOUBLE, ptr <slot>`, and
/// `js_shadow_slot_bind` records `slot_ptrs[idx] = alloca`, so evacuation
/// rewrites the alloca in place and those loads become correct without being
/// touched.
pub(crate) fn root_entry_alloca(ctx: &mut FnCtx<'_>, slot: &str) {
    if !ctx.scalar_slot_shadow_slots.contains_key(slot) {
        // `None` means shadow-stack emission is off for this build; the
        // caller must not emit slot traffic either.
        let Some(idx) = ctx.func.reserve_shadow_slot() else {
            return;
        };
        ctx.scalar_slot_shadow_slots.insert(slot.to_string(), idx);
        // One bind for the whole frame. `reserve_shadow_slot` runs first so a
        // lazily-created `js_shadow_frame_push` is already in
        // `entry_post_init_setup` when this call is appended after it — a bind
        // that ran before the push would land in the caller's frame.
        ctx.func.entry_setup_call_void(
            "js_shadow_slot_bind",
            &[(I32, &idx.to_string()), (PTR, slot)],
        );
    }
}

/// A function-lifetime entry alloca seeded to `undefined` and bound as a
/// root, per the contract of [`root_entry_alloca`].
pub(crate) fn rooted_entry_slot(ctx: &mut FnCtx<'_>) -> String {
    let slot = ctx.func.alloca_entry(DOUBLE);
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    ctx.func.entry_allocas_push_store(DOUBLE, &undefined, &slot);
    root_entry_alloca(ctx, &slot);
    slot
}

/// `js_numeric_step` of an already-coerced `++`/`--` operand. A postfix
/// result is that operand, a BigInt pointer for a BigInt operand, and it stays
/// live across the step: `js_numeric_step` allocates the stepped BigInt and
/// roots only its own copy of the operand (`perry-runtime`
/// `value/dynamic_arith.rs`), so a collection there moves the BigInt the
/// caller's register still names (#15566). With `keep_old` the operand is held
/// in a function-lifetime root across the call and reloaded; a temporary root
/// could be reused before the reloaded value escapes the lowering. The slot
/// keeps the last old value alive until the frame returns. Returns
/// `(old, new)`, `old` being the value to use after the step.
pub(crate) fn numeric_step_keeping_old(
    ctx: &mut FnCtx<'_>,
    old_num: &str,
    step: &str,
    keep_old: bool,
) -> (String, String) {
    let root = keep_old.then(|| {
        let root = rooted_entry_slot(ctx);
        // GC_STORE_AUDIT(STACK): a function-lifetime root alloca.
        ctx.block().store(DOUBLE, old_num, &root);
        root
    });
    let new = ctx
        .block()
        .call(DOUBLE, "js_numeric_step", &[(DOUBLE, old_num), (I32, step)]);
    let old = match &root {
        Some(root) => ctx.block().load(DOUBLE, root),
        None => old_num.to_string(),
    };
    (old, new)
}
