//! Per-site verdicts: the site records (`facts`), the pass over the
//! program's sites (`build`), the verdict of one read or call (`judge`), the
//! accessor arm of a lookup (`accessor`), the `length` reads (`lengths`),
//! the Map arm of a mixed call (`map_arm`) and the one body of a method on a
//! prototype (`proto_call`).

use super::*;

mod accessor;
mod build;
mod facts;
pub(super) mod judge;
mod lengths;
mod map_arm;
mod proto_call;
pub(super) use accessor::{AccOne, accessor_one, accessor_verdict, may_own_data_key};
pub(super) use build::{nullish_arms, site_facts, typeerror_arms};
pub use facts::{Access, DispatchObligation, SiteFacts, Verdict};
use judge::judge;
use lengths::args_own_length;
pub(crate) use lengths::{exact_array, why_indexed};
pub(super) use lengths::{indexed_length, own_length};
