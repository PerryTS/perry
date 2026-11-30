//! Counted loops that lower to one bulk runtime operation.

mod numeric_fill;
mod range_add;
mod strided_fill;

pub(super) use numeric_fill::{lower_numeric_bulk_fill_loop, match_numeric_bulk_fill_loop};
pub(super) use range_add::{lower_numeric_range_add_loop, match_numeric_range_add_loop};
pub(super) use strided_fill::{lower_strided_tagged_fill_loop, match_strided_tagged_fill_loop};

use super::*;
