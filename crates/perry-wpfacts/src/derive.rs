//! Derived facts F1–F6 read off the solved graph (design section 2), and
//! the per-site verdicts the precision report uses.
//!
//! `derive` runs the two passes: `template` (the facts of each birth
//! template) and `site` (the verdict of each read, call and `length` site),
//! whose store sites are `store`'s. Both read `lookup` (what a named read
//! finds), `absence` (what it cannot find) and `callee` (what a call runs).

mod absence;
pub(crate) mod callee;
mod closed_methods;
pub(crate) mod dispatch;
mod element;
mod known_read;
mod lookup;
mod member_ops;
pub(crate) mod native_calls;
mod native_member;
mod proto_filled;
mod pure_read;
mod site;
mod store;
mod template;
pub(crate) use absence::chain_absent;
pub(crate) use absence::ta_key_miss;
use absence::typed_chain_kept;
use absence::{
    absent_key, array_absent, beside_prims, builtin_protos_unwritten, builtin_protos_unwritten_for,
    class_absent, instance_absent, json_chain_array, json_own_or_absent, json_relink_closed,
    key_unwritten, native_arm, native_own_free, not_unit_why, object_proto_member,
    object_proto_unwritten, own_data_or_absent, own_data_or_absent_tok, prim_absent,
};
pub(crate) use callee::namespace_callee;
pub(crate) use callee::ns_binding;
use callee::{body_name, callee_set, intrinsic_callee, ns_call_binding, ns_export};
pub use closed_methods::ClassTarget;
use closed_methods::closed_methods;
pub(crate) use element::element_facts;
pub(crate) use element::receiver_set;
pub use element::{ElementFacts, ElementKey, ElementOp, ReceiverValue};
use known_read::known_read;
pub use known_read::{KnownRead, known_reads_of};
pub(crate) use lookup::lookup;
use lookup::{lookup_holders, present_from_start, store_creates, window_own};
pub(crate) use member_ops::member_op_facts;
pub use native_calls::IntrinsicCallee;
use native_member::host_member;
pub(crate) use native_member::native_member;
use proto_filled::settle_windows;
use pure_read::pure_read;
use site::{
    AccOne, accessor_one, accessor_verdict, indexed_length, may_own_data_key, nullish_arms,
    own_length, site_facts, typeerror_arms,
};
pub use site::{Access, DispatchObligation, SiteFacts, Verdict};
pub(crate) use site::{exact_array, why_indexed};
use store::judge_store;
pub(crate) use template::late_candidates;
pub use template::{FieldFacts, KindFact, TemplateFacts};
use template::{accessor_exit, only_proto_first_writers, private_own_slot, template_facts};

use crate::r#gen::Gen;
use crate::model::*;
use crate::pts::{FxHashMap, FxHashSet};

pub(crate) fn derive(
    g: &mut Gen,
    laps: &mut crate::laps::Laps,
) -> (Vec<TemplateFacts>, Vec<SiteFacts>) {
    let m = &mut g.m;
    settle_windows(m);
    // A program-wide kill only for what the compiled program itself does:
    // an accessor it installs on `Object.prototype` (E23, any key). Dynamic
    // code is not a kill (decision 150): its data flow is ⊤, and what it can
    // it writes no prototype member (owner rule 2026-11-29).
    let global = m
        .objproto_accessor
        .then(|| "E23 accessor installed on Object.prototype".to_string());
    let objproto = m.tok(TokKind::ObjectProto);
    let objproto_hard = m
        .hard
        .get(&objproto)
        .map(|(k, r)| format!("{} {}", k.code(), m.reasons[*r as usize]));
    let star = m.atom(crate::STAR_KEY);
    // Every fact unit has its own token (`template_facts` reads its layout off
    // it), made before the model is only read.
    for tm in 0..m.tmpls.len() as TmplId {
        if m.tmpls[tm as usize].kind.is_fact_unit() {
            m.tok(TokKind::Obj(tm, NO_CTX));
        }
    }
    let m = &g.m;
    let writes = crate::owner_writes::OwnerWrites::new(m);
    let mut out = Vec::new();
    for tm in 0..m.tmpls.len() as TmplId {
        if !m.tmpls[tm as usize].kind.is_fact_unit() {
            continue;
        }
        if m.derive_over() {
            return (Vec::new(), Vec::new());
        }
        let tf = template_facts(&writes, tm, &global, &objproto_hard, star);
        out.push(tf);
    }
    laps.lap("templates");
    let sites = site_facts(g, &out);
    laps.lap("sites");
    (out, sites)
}

/// HOSTSURF §2.3: no builtin prototype is written under `a` or under any
/// key, and nothing is stored into ⊤ (`builtin_protos_unwritten`).
pub(crate) fn protos_unwritten(m: &crate::model::Model, a: crate::model::Atom) -> bool {
    builtin_protos_unwritten(m, None, a).is_ok()
}
