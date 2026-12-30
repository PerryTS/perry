//! `Stmt::For` lowering: the tier cascade and the generic counted loop.

pub(crate) mod generic;
mod ordinary_descriptor;
mod tiers;

pub(super) use generic::lower_for_after_init_impl;
pub(crate) use ordinary_descriptor::create_poll_refreshed_receiver_cache;
use ordinary_descriptor::materialize_ordinary_counted_array_descriptor;
pub(super) use tiers::lower_counter_versions;
pub(crate) use tiers::lower_for;
pub(in crate::stmt) use tiers::{lower_for_after_init, lower_for_after_init_with_i32_bound};

use super::*;
