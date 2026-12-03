//! Per-site verdicts: the site records (`facts`), the pass over the
//! program's sites (`build`), the verdict of one read or call (`judge`), the
//! accessor arm of a lookup (`accessor`) and the `length` reads (`lengths`).

use super::*;

mod accessor;
mod build;
mod facts;
mod judge;
mod lengths;
pub(super) use accessor::{accessor_one, accessor_verdict, may_own_data_key, AccOne};
pub(super) use build::{nullish_arms, site_facts};
pub use facts::{Access, DispatchObligation, SiteFacts, Verdict};
use judge::judge;
use lengths::args_own_length;
pub(crate) use lengths::{exact_array, why_indexed};
pub(super) use lengths::{indexed_length, own_length};
