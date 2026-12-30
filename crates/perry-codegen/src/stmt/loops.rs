//! `Stmt::For`, `Stmt::While`, `Stmt::DoWhile` lowering and supporting helpers.
//!
//! `for_loop` runs the `for` tier cascade: `bulk_idioms`, `packed_numeric`,
//! `packed_range` and `object_array_write` are the specialised tiers, and the
//! generic loop leans on `length_hoist`, `counter_bound` and `overflow_exit`
//! for its bound and counter. `while_loop` lowers `while`/`do-while`;
//! `safepoint` and `bounded_poll` own the back-edge GC poll.

mod accumulator_scope;
pub(crate) mod bounded_poll;
mod bulk_idioms;
mod clone_body;
pub(crate) mod counter_bound;
pub(crate) mod for_loop;
mod i32_counter;
#[cfg(test)]
mod i32_counter_tests;
mod iterator_record;
mod length_hoist;
mod local_mutation;
mod named_len;
pub(in crate::stmt) mod nopoll_clone;
pub(in crate::stmt) use nopoll_clone::note_private_clone;
pub(crate) use nopoll_clone::{NopollPrivate, successors as block_successors};
mod object_array_write;
mod overflow_exit;
mod packed_numeric;
mod packed_range;
mod rest_counter;
mod safepoint;
mod walk_bound;
mod while_loop;
pub(crate) use accumulator_scope::flush_packed_accumulator_locals;
use accumulator_scope::{PackedAccumulatorScope, emit_packed_numeric_accumulator_admission};
use bulk_idioms::{
    lower_numeric_bulk_fill_loop, lower_numeric_range_add_loop, lower_strided_tagged_fill_loop,
    match_numeric_bulk_fill_loop, match_numeric_range_add_loop, match_strided_tagged_fill_loop,
};
pub(super) use clone_body::{
    CloneScope, begin_straight_copy, enter_only_if_leaf, lower_checked_copy, statements_are_proven,
    trace_unproven_region,
};
use counter_bound::dynamic_bound_private_counter_is_safe;
pub(crate) use counter_bound::emit_js_value_is_number;
pub(super) use counter_bound::{
    DynamicI32Bound, emit_guarded_i32_bound, emit_guarded_i32_bound_with_start,
    entry_literal_counter, loop_counter_bounds_are_safe, loop_counter_entry_i32_range_is_safe,
    resumes_mid_loop,
};
pub(crate) use for_loop::{create_poll_refreshed_receiver_cache, lower_for};
use for_loop::{lower_counter_versions, lower_for_after_init_impl};
pub(super) use for_loop::{lower_for_after_init, lower_for_after_init_with_i32_bound};
use length_hoist::{
    LengthHoist, LoopArrayLengthEffect, classify_for_length_hoist_impl,
    classify_for_length_hoist_rejection, expr_may_resolve_to_guarded_array_alias,
    local_may_alias_guarded_array, record_loop_array_length_effect,
};
pub(crate) use length_hoist::{classify_for_local_bound, classify_for_local_bound_dynamic};
pub(super) use length_hoist::{local_bound_is_loop_invariant, local_has_readable_slot};
pub(super) use local_mutation::{expr_mutates_local, stmts_mutate_local};
use object_array_write::lower_object_array_write_versioned_for;
pub(super) use overflow_exit::OverflowExitLoop;
use overflow_exit::{
    CounterEntryCheck, collect_counter_indexed_views, collect_stmt_exprs, counter_entry_check,
    emit_overflow_exit_step, lower_overflow_exit_for, overflow_exit_step_operand,
};
pub(super) use packed_numeric::{
    is_packed_f64_loop_foreign_read_index, local_is_number_array, local_is_untyped_candidate,
    packed_loop_array_binding_is_eligible, packed_loop_array_binding_storage_is_addressable,
};
use packed_numeric::{
    local_allows_packed_f64_loop_store, local_array_element_type, local_is_guardable_untyped_array,
    lower_packed_f64_versioned_for, lower_packed_f64_versioned_for_with_protocol,
    match_indexed_store_shape, packed_loop_reject, record_packed_f64_loop_guard_artifacts,
    written_untyped_binding_is_guardable,
};
use packed_range::lower_packed_f64_range_versioned_for;
pub(crate) use packed_range::this_field_fast_off;
pub(super) use packed_range::{
    PackedF64RangeArrayAccess, affine_leaf_admissible, masked_window_expression_is_non_collecting,
    packed_f64_range_loop_pure_expr_collect, record_packed_f64_range_static_access,
};
#[cfg(test)]
pub(super) use packed_range::{
    packed_f64_range_loop_body_collect, packed_f64_range_loop_compound_alias_fold,
    packed_f64_range_loop_compound_alias_fold_all,
};
pub(crate) use safepoint::{clear_loop_body_shadow_slots, emit_gc_loop_safepoint};
pub(crate) use while_loop::{lower_do_while, lower_while};

use super::*;
