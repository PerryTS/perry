//! Whole-program array-iteration and descriptor-write claims.
/// The program's array-iteration facts (object model step 7), from the
/// whole-program write census fixed before module codegen starts: bit 0, a
/// write may reach a `Symbol.iterator` member (or re-parent an array), so
/// iteration reads `%Array.prototype%`'s fixed slot (and an array's own
/// member); bit 1, `%ArrayIteratorPrototype%` may be named, so iteration also
/// checks its `next`. Zero: iteration is the builtin element walk, unchecked.
/// The whole-program facts (#13645) clear a bit the census sets when compiled
/// code provably never writes what it guards.
pub(crate) fn array_iteration_facts(wpfacts: &crate::codegen::ElisionFacts) -> u32 {
    if wpfacts.array_iteration_unwritten.get() {
        crate::verify_facts::consumed(crate::verify_facts::Fact::ArrayIteration, || {
            serde_json::json!({})
        });
    }
    if wpfacts.array_iterator_close_unwritten.get() {
        crate::verify_facts::consumed(crate::verify_facts::Fact::IteratorClose, || {
            serde_json::json!({})
        });
    }
    let names = crate::program_patched_proto_methods();
    let mut facts = 0;
    if !wpfacts.array_iteration_unwritten.get()
        && names
            .iter()
            .any(|n| n == perry_hir::patched_builtins::ARRAY_ITERATOR_WRITABLE)
    {
        facts |= 1;
    }
    if !wpfacts.array_iterator_close_unwritten.get()
        && names
            .iter()
            .any(|n| n == perry_hir::patched_builtins::ARRAY_ITERATOR_PROTO_REACHABLE)
    {
        facts |= 2;
    }
    facts
}

/// Immutable whole-program array facts handed to the runtime at startup.
pub(crate) fn array_program_facts(wpfacts: &crate::codegen::ElisionFacts) -> u32 {
    array_iteration_facts(wpfacts)
        | if crate::program_patched_proto_methods()
            .iter()
            .any(|name| name == perry_hir::patched_builtins::ARRAY_ELEMENT_DESCRIPTORS)
        {
            4
        } else {
            0
        }
}

/// Must a walk of `source` (`None`: not a local) ask its array? The program's
/// claim covers compiled writes; an array that unknown code may hold can still
/// have an own `@@iterator` or another prototype.
pub(crate) fn walk_asks(wpfacts: &crate::codegen::ElisionFacts, source: Option<u32>) -> bool {
    wpfacts.arrays_may_be_held.get()
        && !source.is_some_and(|id| wpfacts.unheld_array_locals.contains(&id))
}

/// [`array_iteration_facts`] for the entry of one walk: with
/// [`perry_abi::ITERATION_ARRAY_MAY_BE_HELD`] when only its array can tell.
pub(crate) fn walk_facts(wpfacts: &crate::codegen::ElisionFacts, source: Option<u32>) -> u32 {
    let facts = array_iteration_facts(wpfacts);
    if facts & 1 == 0 && walk_asks(wpfacts, source) {
        facts | perry_abi::ITERATION_ARRAY_MAY_BE_HELD
    } else {
        facts
    }
}

/// Check mode: `value`, whose walk rests on the claim, is no Array with
/// another `@@iterator` than the builtin's (`Fact::ArrayIteration`, exit 86).
pub(crate) fn check_walk(ctx: &mut super::FnCtx<'_>, value: &str, source: Option<u32>) {
    use crate::types::{DOUBLE, I32};
    if !crate::verify_facts::enabled()
        || !ctx.wpfacts.array_iteration_unwritten.get()
        || walk_facts(&ctx.wpfacts, source) & (1 | perry_abi::ITERATION_ARRAY_MAY_BE_HELD) != 0
    {
        return;
    }
    let fact = crate::verify_facts::Fact::ArrayIteration;
    crate::verify_facts::covered(fact, || serde_json::json!({}));
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("walk.verify_miss");
    let next = ctx.new_block("walk.verified");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    let born = ctx
        .block()
        .call(I32, "js_array_walk_is_born", &[(DOUBLE, value)]);
    let ok = ctx.block().icmp_ne(I32, &born, "0");
    ctx.block().cond_br(&ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(ctx, "builtin iteration of an array", fact, &[]);
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, value)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
