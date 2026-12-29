//! What a named read of key `a` cannot find: proofs that no prototype on a
//! receiver's chain holds the key (`chain`), that a value family lacks it
//! (`family`), that a `JSON.parse` object owns only data (`json`), and the
//! own-data-or-absent verdict built on them (`own_data`).

use super::*;

mod chain;
mod family;
mod json;
mod own_data;
mod ta_key;
pub(crate) use chain::chain_absent;
pub(crate) use chain::unmade_literal_proto;
pub(super) use chain::{
    absent_key, builtin_protos_unwritten, builtin_protos_unwritten_for, class_absent,
    instance_absent, key_unwritten, object_proto_member, object_proto_unwritten,
};
pub(super) use family::{array_absent, native_own_free, prim_absent};
use family::{family_absent, family_absent_why};
pub(super) use json::{json_chain_array, json_own_or_absent, json_relink_closed};
pub(super) use own_data::{
    beside_prims, native_arm, not_unit_why, own_data_or_absent, own_data_or_absent_tok,
};
pub(crate) use ta_key::ta_key_miss;
pub(super) use ta_key::typed_chain_kept;
