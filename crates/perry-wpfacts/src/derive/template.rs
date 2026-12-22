//! Per-template facts F1–F6: the records (`facts`), their assembly
//! (`build`), each field's value kind (`fields`), the class's constant
//! statics and prototype members (`statics`), its prototype chain (`chain`)
//! and the evaluation order of its writers (`order`).

use super::*;

mod build;
mod chain;
mod facts;
mod fields;
mod order;
mod statics;
pub(crate) use build::late_candidates;
pub(super) use build::{accessor_exit, layout_exit, template_facts};
use chain::{chain_tokens, native_root, plain_chain, rule_m_problem};
pub use facts::{FieldFacts, KindFact, TemplateFacts};
pub(super) use fields::private_own_slot;
use fields::{field_kind, own_slot_chain, ta_one_kind, ta_only_sealed};
use order::ordered_declared_adds;
pub(super) use statics::only_proto_first_writers;
use statics::{constant_proto_members, constant_statics};
