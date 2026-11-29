//! `Stmt::For`, `Stmt::While`, `Stmt::DoWhile` lowering and supporting helpers.

mod accumulator_scope;
pub(crate) mod bounded_poll;
mod bulk_idioms;
mod counter_bound;
mod for_loop;
mod i32_counter;
mod iterator_record;
mod length_hoist;
mod local_mutation;
mod named_len;
mod object_array_write;
mod overflow_exit;
mod packed_numeric;
mod packed_range;
mod rest_counter;
mod safepoint;
mod walk_bound;
mod while_loop;
pub(crate) use accumulator_scope::flush_packed_accumulator_locals;
use accumulator_scope::{emit_packed_numeric_accumulator_admission, PackedAccumulatorScope};
use bulk_idioms::{
    lower_numeric_bulk_fill_loop, lower_numeric_range_add_loop, lower_strided_tagged_fill_loop,
    match_numeric_bulk_fill_loop, match_numeric_range_add_loop, match_strided_tagged_fill_loop,
};
use counter_bound::dynamic_bound_private_counter_is_safe;
pub(crate) use counter_bound::emit_js_value_is_number;
pub(super) use counter_bound::{
    emit_guarded_i32_bound, emit_guarded_i32_bound_with_start, for_init_literal_counter,
    loop_counter_bounds_are_safe, loop_counter_entry_i32_range_is_safe, DynamicI32Bound,
};
pub(crate) use for_loop::{create_poll_refreshed_receiver_cache, lower_for};
use for_loop::{lower_counter_versions, lower_for_after_init_impl};
pub(super) use for_loop::{lower_for_after_init, lower_for_after_init_with_i32_bound};
use length_hoist::{
    classify_for_length_hoist_impl, classify_for_length_hoist_rejection,
    expr_may_resolve_to_guarded_array_alias, local_may_alias_guarded_array,
    record_loop_array_length_effect, LengthHoist, LoopArrayLengthEffect,
};
pub(crate) use length_hoist::{classify_for_local_bound, classify_for_local_bound_dynamic};
pub(super) use length_hoist::{local_bound_is_loop_invariant, local_has_readable_slot};
pub(super) use local_mutation::{expr_mutates_local, stmts_mutate_local};
use object_array_write::lower_object_array_write_versioned_for;
pub(super) use overflow_exit::OverflowExitLoop;
use overflow_exit::{
    collect_counter_indexed_views, collect_stmt_exprs, counter_entry_check,
    emit_overflow_exit_step, lower_overflow_exit_for, overflow_exit_step_operand,
    CounterEntryCheck,
};
use packed_numeric::{
    local_allows_packed_f64_loop_store, local_array_element_type, local_is_guardable_untyped_array,
    lower_packed_f64_versioned_for, lower_packed_f64_versioned_for_with_protocol,
    match_indexed_store_shape, packed_loop_reject, record_packed_f64_loop_guard_artifacts,
    written_untyped_binding_is_guardable,
};
pub(super) use packed_numeric::{
    local_is_number_array, local_is_untyped_candidate, packed_loop_array_binding_is_eligible,
    packed_loop_array_binding_storage_is_addressable,
};
use packed_range::lower_packed_f64_range_versioned_for;
pub(crate) use packed_range::this_field_fast_off;
pub(super) use packed_range::{
    affine_leaf_admissible, masked_window_expression_is_non_collecting,
    packed_f64_range_loop_pure_expr_collect, record_packed_f64_range_static_access,
    PackedF64RangeArrayAccess,
};
#[cfg(test)]
pub(super) use packed_range::{
    packed_f64_range_loop_body_collect, packed_f64_range_loop_compound_alias_fold,
    packed_f64_range_loop_compound_alias_fold_all,
};
pub(crate) use safepoint::{
    clear_loop_body_shadow_slots, emit_gc_loop_body_end_safepoint, emit_gc_loop_safepoint,
};
pub(crate) use while_loop::{lower_do_while, lower_while};

use super::*;

use crate::expr::{
    array_kind_fact, effect_fact, emit_typed_feedback_register_site,
    expr_has_numeric_pointer_free_array_layout, nanbox_pointer_inline, raw_f64_layout_fact,
    PackedF64LoopFact, PackedNumericLoopKind, TypedFeedbackContract, TypedFeedbackKind,
};
use crate::loop_purity::body_needs_asm_barrier;
use crate::lower_conditional::lower_test;
use crate::native_value::{
    BoundedBufferIndex, BoundsProof, BoundsState, BufferAccessMode, LengthSource, LoweredValue,
    MaterializationReason,
};
use crate::types::{DOUBLE, I1, I32, I64, I8};

/// Element-shape field access restrictions: property names with dedicated branches in the property-get/set
/// lowering dispatch ahead of the class-field diamond (`length` header loads,
/// `errors` runtime call, accessor-ish names, …). A tracked field must not
/// collide or the fast clone's access would lower through a different —
/// possibly calling — path, breaking the call-free guarantee.
pub(super) const ELEMENT_SHAPE_PROP_DENYLIST: &[&str] = &[
    "length",
    "errors",
    "size",
    "prototype",
    "constructor",
    "__proto__",
    "caller",
    "arguments",
    "name",
    "message",
    "stack",
    "toString",
    "valueOf",
];

/// Element-shape field access restrictions: class names with dedicated (builtin-flavored) branches in the
/// property lowering dispatch; a user class sharing one of these names could
/// be intercepted before the class-field diamond.
pub(super) const ELEMENT_SHAPE_CLASS_DENYLIST: &[&str] = &[
    "Headers",
    "URLPattern",
    "ClientRequest",
    "Agent",
    "Socket",
    "Server",
    "BlockList",
    "ReadableStream",
    "ReadableStreamDefaultReader",
    "WritableStream",
    "WritableStreamDefaultWriter",
    "URL",
    "URLSearchParams",
    "Function",
];
