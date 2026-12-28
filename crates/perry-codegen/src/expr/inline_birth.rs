//! Inline allocations bump the arena directly; objects born during a GC cycle
//! are live implicitly (the runtime's per-block top-at-mark-start).
use super::FnCtx;
use crate::types::{I8, I64};

mod shared;
pub(crate) use shared::{class, empty_array};
mod fixed_alloc;
pub(crate) use fixed_alloc::{
    closure, closure_frame, eligible, frame_eligible, layout, layout_with,
};
mod fixed;
pub(crate) use fixed::{compact_slots, fixed_class};

/// A codegen ABI fact, shared by definitions, split declarations and calls.
/// PreserveMost moves register saves into the shared slow/color routine
/// (and into a typed-array view hold's refresh helper, whose calls sit on
/// the cold exits of hot loops: `ta_hold::emit_refresh`).
pub(crate) fn calling_convention(name: &str) -> Option<&'static str> {
    (matches!(
        name,
        "perry_birth_class" | "perry_birth_empty_array" | shared::PUSHED | shared::SIZED
    ) || name.starts_with(crate::expr::ta_hold::VIEW_REFRESH_PREFIX))
    .then_some("preserve_mostcc")
}

/// The slots the `[]` of `let id = []` is born with beyond the plain empty
/// birth, 0 for none: what the facts reserve for the list (`wpfacts
/// list_caps`), else sixteen for a binding a later loop of its body pushes
/// into (`collectors::loop_pushed_arrays`, all main knows with the facts
/// off or silent).
pub(crate) fn list_slots(ctx: &FnCtx<'_>, id: u32) -> u64 {
    let facts = (!ctx.wpfacts_off)
        .then(|| ctx.wpfacts.list_capacities.get(&id).copied())
        .flatten();
    match facts {
        Some(slots) => u64::from(slots),
        None if ctx.loop_pushed_arrays.reserve.contains(&id) => {
            crate::target_layout::INLINE_PUSHED_ARRAY_SLOTS
        }
        None => 0,
    }
}

/// One `usize` word of the arena cell (`offset`, `size`) at `at`, as an i64:
/// the field address and the widened value.
pub(crate) fn arena_load(
    blk: &mut crate::block::LlBlock,
    arena: &crate::target_layout::InlineArenaLayout,
    state: &str,
    at: u64,
) -> (String, String) {
    let field = blk.gep(I8, state, &[(I64, &at.to_string())]);
    let value = blk.load(arena.word, &field);
    if arena.word == I64 {
        (field, value)
    } else {
        let wide = blk.zext(arena.word, &value, I64);
        (field, wide)
    }
}

/// Store the bumped i64 `value` into the arena word at `field`.
pub(crate) fn arena_store(
    blk: &mut crate::block::LlBlock,
    arena: &crate::target_layout::InlineArenaLayout,
    value: &str,
    field: &str,
) {
    if arena.word == I64 {
        // GC_STORE_AUDIT(INIT): arena bump offset is allocator metadata.
        blk.store(I64, value, field);
    } else {
        let narrow = blk.trunc(I64, value, arena.word);
        // GC_STORE_AUDIT(INIT): arena bump offset is allocator metadata.
        blk.store(arena.word, &narrow, field);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn inline_birth_cell_offset_matches_runtime() {
        let runtime = include_str!("../../../perry-runtime/src/arena/inline.rs");
        let lp64 = crate::target_layout::inline_arena_layout("x86_64-unknown-linux-gnu");
        assert_eq!((lp64.offset, lp64.limit), (8, 16));
        let ilp32 = crate::target_layout::inline_arena_layout("wasm32-wasip2");
        for (name, value) in [("OFFSET", ilp32.offset), ("SIZE", ilp32.limit)] {
            assert!(
                runtime.contains(&format!(
                    "pub const INLINE_{name}_OFFSET_ILP32: usize = {value};"
                )),
                "{name}"
            );
        }
        assert_eq!(ilp32.word, crate::types::I32);
    }
}

#[cfg(test)]
mod fixed_alloc_tests;
