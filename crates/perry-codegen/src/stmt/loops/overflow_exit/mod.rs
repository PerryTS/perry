//! Counters that leave the loop on i32 overflow, and the entry checks that version them.

mod entry_check;
mod lower;

use entry_check::counter_guard_operand_is_invariant_i32;
pub(super) use entry_check::{
    collect_counter_indexed_views, collect_stmt_exprs, counter_entry_check, CounterEntryCheck,
};
use lower::load_overflow_exit_counter;
pub(in crate::stmt) use lower::OverflowExitLoop;
pub(super) use lower::{
    emit_overflow_exit_step, lower_overflow_exit_for, overflow_exit_step_operand,
};

use super::*;
