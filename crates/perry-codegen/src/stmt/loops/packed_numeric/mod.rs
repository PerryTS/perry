//! Versioned packed numeric `for` loops: a guarded raw clone of an `arr[i]` loop over a packed f64/i32/u32 Array.

mod bindings;
mod body_safety;
mod lower;
mod matcher;
mod store_safety;

pub(super) use bindings::{
    local_allows_packed_f64_loop_store, local_array_element_type, local_is_guardable_untyped_array,
    written_untyped_binding_is_guardable,
};
use bindings::{local_is_int32_array, local_is_u32_array};
pub(in crate::stmt) use bindings::{
    local_is_number_array, local_is_untyped_candidate, packed_loop_array_binding_is_eligible,
    packed_loop_array_binding_storage_is_addressable,
};
pub(in crate::stmt) use body_safety::is_packed_f64_loop_foreign_read_index;
use body_safety::{
    exit_reads_precede_carried_writes, is_packed_f64_loop_index, stmt_is_packed_f64_loop_safe,
};
pub(super) use lower::{
    lower_packed_f64_versioned_for, lower_packed_f64_versioned_for_with_protocol,
    record_packed_f64_loop_guard_artifacts,
};
use matcher::match_packed_f64_versioned_loop;
pub(super) use matcher::packed_loop_reject;
pub(super) use store_safety::match_indexed_store_shape;
use store_safety::supported_packed_numeric_loop_store_kind;

use super::*;
