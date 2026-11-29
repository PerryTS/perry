//! Loop-invariant `for` bounds: when `i < a.length` or `i < n` is read once before the loop.

mod aliases;
mod classify;
mod effect;
mod local_bound;
mod preserves;

use aliases::guarded_array_aliases_for_loop;
pub(super) use aliases::{expr_may_resolve_to_guarded_array_alias, local_may_alias_guarded_array};
pub(super) use classify::{
    classify_for_length_hoist_impl, classify_for_length_hoist_rejection, LengthHoist,
};
use effect::{expr_array_length_effect, stmts_array_length_effect};
pub(super) use effect::{record_loop_array_length_effect, LoopArrayLengthEffect};
pub(crate) use local_bound::{classify_for_local_bound, classify_for_local_bound_dynamic};
pub(in crate::stmt) use local_bound::{local_bound_is_loop_invariant, local_has_readable_slot};
use preserves::{
    expr_preserves_array_length, is_buffer_numeric_read_method, is_static_buffer_receiver,
    stmt_preserves_array_length,
};

use super::*;
