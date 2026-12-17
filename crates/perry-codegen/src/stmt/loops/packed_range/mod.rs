//! The packed f64 range tier: a read-mostly `for` loop over a static index window of packed f64 Arrays, guarded once at entry.

mod access;
mod alias_fold;
mod body;
mod guards;
mod lower;
mod masked_window;
mod masked_window_tier;
mod matcher;
mod pure_expr;

pub(in crate::stmt) use access::{affine_leaf_admissible, record_packed_f64_range_static_access};
use access::{
    packed_f64_range_loop_index_is_affine_with, packed_f64_range_loop_index_offset,
    record_packed_f64_range_access, record_packed_f64_range_affine_access,
    record_packed_f64_range_static_store,
};
use alias_fold::expr_mentions_local;
pub(in crate::stmt) use alias_fold::{
    packed_f64_range_loop_compound_alias_fold, packed_f64_range_loop_compound_alias_fold_all,
};
pub(in crate::stmt) use body::packed_f64_range_loop_body_collect;
use body::{
    packed_f64_range_loop_dense_body_collect, packed_f64_range_loop_invariant_global_reads,
};
use guards::{emit_packed_f64_range_guards, push_packed_f64_range_facts};
pub(super) use lower::lower_packed_f64_range_versioned_for;
pub(in crate::stmt) use masked_window::masked_window_expression_is_non_collecting;
pub(crate) use masked_window::this_field_fast_off;
pub(super) use masked_window::this_raw_f64_field;
use masked_window::{body_this_reads_are_raw_f64, masked_window_expression_proof};
use masked_window_tier::{emit_masked_window_ta_probes, lower_masked_window_ta_tier};
pub(in crate::stmt) use matcher::PackedF64RangeArrayAccess;
use matcher::{
    match_packed_f64_range_loop, range_loop_reject, PackedF64RangeLoop, PackedF64RangeLoopBound,
    PACKED_F64_RANGE_LOOP_MAX_OFFSET,
};
pub(in crate::stmt) use pure_expr::packed_f64_range_loop_pure_expr_collect;

use super::*;
