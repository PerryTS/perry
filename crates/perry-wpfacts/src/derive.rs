//! Derived facts F1–F6 read off the solved graph (design section 2), and
//! the per-site verdicts the precision report uses.

mod closed_methods;
pub(crate) mod dispatch;
mod element;
mod member_ops;
pub(crate) mod native_calls;
mod native_member;
use closed_methods::closed_methods;
pub(crate) use element::element_facts;
pub(crate) use element::receiver_set;
pub use element::{ElementFacts, ElementKey, ElementOp, ReceiverValue};
pub(crate) use member_ops::member_op_facts;
pub use native_calls::IntrinsicCallee;
use native_member::host_member;
pub(crate) use native_member::native_member;

use crate::gen::Gen;
use crate::model::*;
use crate::pts::{FxHashMap, FxHashSet};
mod lookup;
pub(crate) use lookup::lookup;
use lookup::{lookup_holders, present_from_start, window_own};
mod callee;
pub(crate) use callee::namespace_callee;
use callee::{
    body_name, callee_set, intrinsic_callee, intrinsic_replaceable, ns_call_binding, ns_export,
};
mod absence;
pub(crate) use absence::chain_absent;
use absence::{
    absent_key, array_absent, beside_prims, builtin_protos_unwritten, class_absent,
    instance_absent, json_chain_array, json_own_or_absent, json_relink_closed, key_unwritten,
    native_arm, native_own_free, not_unit_why, object_proto_unwritten, own_data_or_absent,
    own_data_or_absent_tok, prim_absent,
};
mod site;
use site::{accessor_one, accessor_verdict, may_own_data_key, AccOne};
pub(crate) use site::{exact_array, why_indexed};
use site::{indexed_length, own_length};
use site::{nullish_arms, site_facts};
pub use site::{Access, DispatchObligation, SiteFacts, Verdict};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KindFact {
    pub prims: u16,
    /// Object templates the field can hold (display names), sorted.
    pub objs: Vec<String>,
    pub funcs: usize,
    pub builtin_objs: usize,
    pub top: bool,
}

impl KindFact {
    /// A single representation the consumer can rely on: one primitive
    /// kind, or objects (optionally nullable), never ⊤.
    pub fn fixed(&self) -> bool {
        if self.top {
            return false;
        }
        let has_obj = !self.objs.is_empty() || self.funcs > 0 || self.builtin_objs > 0;
        let p = self.prims;
        if !has_obj {
            return matches!(
                p,
                prim::NUM | prim::STR | prim::BOOL | prim::BIGINT | prim::SYMBOL
            );
        }
        p & !(prim::NULL | prim::UNDEF) == 0
    }

    pub fn desc(&self) -> String {
        if self.top {
            return "top".into();
        }
        let mut parts = Vec::new();
        if self.prims != 0 {
            parts.push(prim::name(self.prims));
        }
        if !self.objs.is_empty() {
            parts.push(format!("obj{{{}}}", self.objs.join(",")));
        }
        if self.funcs > 0 {
            parts.push(format!("fn*{}", self.funcs));
        }
        if self.builtin_objs > 0 {
            parts.push(format!("builtin*{}", self.builtin_objs));
        }
        if parts.is_empty() {
            "none".into()
        } else {
            parts.join("|")
        }
    }

    /// Kind bits for the contract section: prims plus bit 7 = object.
    pub fn mask(&self) -> u16 {
        if self.top {
            return 0xffff;
        }
        // The section has one Boolean bit, the `true` one's.
        let mut m = self.prims & !prim::FALSE;
        if self.prims & prim::BOOL != 0 {
            m |= prim::TRUE;
        }
        if !self.objs.is_empty() || self.funcs > 0 || self.builtin_objs > 0 {
            m |= 1 << 7;
        }
        m
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct FieldFacts {
    pub key: String,
    /// `key` is a class private field's storage key (`Model::private_atom`):
    /// a key apart from the public key of its spelling. A row is named by
    /// both (`FieldFacts::is`).
    pub private: bool,
    pub slot: Option<u32>,
    pub definite: bool,
    /// A declared key (`Template::declared`): `slot` is known, presence is
    /// not, so a read is the load plus the hole compare.
    pub declared: bool,
    /// A constructor-store reservation that is not `definite`
    /// (`Template::reserved`): `slot` is known, presence is not (the slot
    /// holds the hole until the constructor stores the key), so a read is
    /// the load plus the hole compare, and a store adds the key.
    pub reserved: bool,
    pub data_field: bool,
    pub readonly: bool,
    pub writers_ctor: usize,
    pub writers_post: usize,
    pub kind: KindFact,
    /// F6: readonly, holds only typed arrays nobody can expose, detach,
    /// transfer or resize (B1–B4).
    pub ta_stable: bool,
    /// The one element kind (`perry_hir::TYPED_ARRAY_KIND_*`) of every
    /// typed array the field can hold, when all are `TypedArrayNew` owners
    /// of that kind.
    pub ta_kind: Option<u8>,
    /// A definite data field holding only these compiled bodies
    /// (`bindings::bodies_of` over every token of the layout); empty when
    /// it may hold anything else.
    pub fns: Vec<crate::bindings::BodyRef>,
    /// The field's representation (DESIGN-p4l1 §3.1, finding 8): `Arr` of
    /// what the field holds over every token of the template
    /// (`bindings::arr_rep`) when it is definite, a data field, and the
    /// template is neither escaped nor hard (a `delete` or a
    /// `setPrototypeOf` on an instance can make the read `undefined`
    /// without the field node holding it); Boxed otherwise, and with
    /// `PERRY_FACTS_ARRAY_FIELDS=0`. A read of the field is a value of this
    /// representation (PR-C3: codegen's `FieldProof::array`).
    pub rep: crate::bindings::Rep,
    /// −0 tolerance (PR D): one of the field's nodes keeps its int32 interval
    /// although it may hold `-0`, which no use observes (`Node::zs_tol`).
    pub zero_tol: bool,
    /// I32 at rest, PR C (`rest_fields::admit`): the field is an I32 lane of
    /// its class, stored as an I32 word in every instance for its life.
    pub rest: bool,
    /// RAYBOX15: the key is absent from every token of the template and
    /// from its whole prototype chain for the program's life: no birth key,
    /// no store names it (no `any` store may name it either), no accessor,
    /// no `[[Prototype]]` write, and the `absent_key` walk ends at
    /// `%Object.prototype%` without a holder, on a template with a fixed
    /// layout. OrdinaryGet (ECMA-262 10.1.8.1) of the key on an instance
    /// gives `undefined`: the outcome the read arm's `slots.push(None)`
    /// proves for a site, as a fact of the class.
    pub absent: bool,
    /// The field may hold a String, and every String any store of any unit
    /// puts there is the value of a program string literal
    /// (`literal_strings`, over every token of the template): never with an
    /// escaped template or a ⊤ kind.
    pub literal_strings: bool,
    /// Every value any store of any unit puts in the field is `true` or
    /// `false` (`booleans`, over every token of the template): never with
    /// an escaped template, a ⊤ kind or an accessor.
    pub booleans: bool,
    /// Every value any store puts in the field is `true`, `false`,
    /// `undefined` or `null` (`booleans::holds_or_nullish`), under the
    /// conditions of `booleans`.
    pub nullish_booleans: bool,
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct TemplateFacts {
    pub id: TmplId,
    pub display: String,
    pub kind: &'static str,
    pub module: Option<u32>,
    pub class_id: Option<u32>,
    pub escape: Option<String>,
    pub hard: Option<String>,
    pub chain: Option<String>,
    pub prefix_stable: bool,
    pub fixed_layout: bool,
    pub adds_keys: u32,
    pub birth_keys: Vec<String>,
    pub fields: Vec<FieldFacts>,
    /// A class's own statics that hold their definition for the program's
    /// life (FVA 3.4, `constant_statics`), sorted.
    pub statics: Vec<String>,
    /// The class prototype's own members that are one data property for
    /// the program's life (ECMA-262 15.7.14, `constant_proto_members`),
    /// sorted.
    pub proto_consts: Vec<String>,
    pub sabotaged: bool,
    /// Class ids of the parent chain (leaf's parent first).
    pub ancestors: Vec<u32>,
    /// Value records (`records`): the template's instances
    /// are their fields by value, or the reason they are heap objects.
    /// `Off` unless `PERRY_FACTS_VALUE_RECORDS=1`.
    pub record: Result<crate::records::RecordLayout, crate::records::Rejected>,
    /// The Arr templates born as record arrays of this template (§1.4, R6):
    /// every holder of their tokens holds them as `Arr{Record}`. The
    /// design's `record_elems` per Arr template, kept on the element
    /// template because an Arr template has no `TemplateFacts`.
    pub record_elems: Vec<TmplId>,
}

/// `Some` (a reason a claim fails) absorbs `None`; of two reasons the
/// smaller is kept, so the join is commutative and only descends among
/// the finitely many reasons.
fn join_reason(a: &mut Option<String>, b: &Option<String>) {
    match (a.as_mut(), b) {
        (_, None) => {}
        (None, Some(y)) => *a = Some(y.clone()),
        (Some(x), Some(y)) => {
            if y < x {
                *x = y.clone();
            }
        }
    }
}

/// The common prefix of two lists.
fn common_prefix<T: PartialEq>(a: &mut Vec<T>, b: &[T]) {
    let n = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    a.truncate(n);
}

impl KindFact {
    /// The join: what a field may hold, in either.
    pub(crate) fn join(&mut self, o: &KindFact) {
        self.prims |= o.prims;
        for x in &o.objs {
            if !self.objs.contains(x) {
                self.objs.push(x.clone());
            }
        }
        self.objs.sort();
        self.funcs = self.funcs.max(o.funcs);
        self.builtin_objs = self.builtin_objs.max(o.builtin_objs);
        self.top |= o.top;
    }
}

impl FieldFacts {
    /// This row describes key `key`, private (`Model::private_atom`) or
    /// not: a public key spelled like a private storage key is another key.
    pub fn is(&self, key: &str, private: bool) -> bool {
        self.key == key && self.private == private
    }

    /// The join of two descriptions of one field (by `key`): a claim holds
    /// only if both make it; a slot or element kind they disagree on is
    /// none; the writers and the kind grow.
    pub(crate) fn join(&mut self, o: &FieldFacts) {
        if self.slot != o.slot {
            self.slot = None;
        }
        self.definite &= o.definite;
        self.declared &= o.declared;
        // A known slot whose presence one of them does not know.
        self.reserved = (self.definite || self.reserved)
            && (o.definite || o.reserved)
            && !(self.definite && o.definite);
        self.definite &= o.definite;
        self.data_field &= o.data_field;
        self.readonly &= o.readonly;
        self.writers_ctor = self.writers_ctor.max(o.writers_ctor);
        self.writers_post = self.writers_post.max(o.writers_post);
        self.kind.join(&o.kind);
        self.literal_strings &= o.literal_strings;
        self.booleans &= o.booleans;
        self.nullish_booleans &= o.nullish_booleans;
        self.ta_stable &= o.ta_stable;
        // The join, not the meet: the row must hold for either class.
        self.rep = crate::bindings::Rep::join(self.rep, o.rep);
        if self.ta_kind != o.ta_kind {
            self.ta_kind = None;
        }
        // Each says the field holds only its bodies: both, their union.
        if self.fns.is_empty() || o.fns.is_empty() {
            self.fns.clear();
        } else {
            self.fns.extend(o.fns.iter().cloned());
            self.fns.sort();
            self.fns.dedup();
        }
    }
}

impl TemplateFacts {
    /// The join of two descriptions of one template (by `display`; its id,
    /// kind, module and class id are its identity): a claim holds only if
    /// both make it. Escape, HARD and chain problems absorb; stability and
    /// a fixed layout need both; birth keys and ancestors keep their common
    /// prefix; a field only one has is not definite in the join.
    pub(crate) fn join(&mut self, o: &TemplateFacts) {
        join_reason(&mut self.escape, &o.escape);
        join_reason(&mut self.hard, &o.hard);
        join_reason(&mut self.chain, &o.chain);
        self.prefix_stable &= o.prefix_stable;
        self.fixed_layout &= o.fixed_layout;
        self.adds_keys = self.adds_keys.max(o.adds_keys);
        common_prefix(&mut self.birth_keys, &o.birth_keys);
        common_prefix(&mut self.ancestors, &o.ancestors);
        self.statics.retain(|k| o.statics.contains(k));
        self.proto_consts.retain(|k| o.proto_consts.contains(k));
        self.sabotaged |= o.sabotaged;
        for f in self.fields.iter_mut() {
            match o.fields.iter().find(|g| g.is(&f.key, f.private)) {
                Some(g) => f.join(g),
                None => {
                    f.definite = false;
                    f.reserved = false;
                }
            }
        }
        for g in &o.fields {
            if !self.fields.iter().any(|f| f.is(&g.key, g.private)) {
                let mut g = g.clone();
                g.definite = false;
                g.reserved = false;
                self.fields.push(g);
            }
        }
    }
}

pub fn derive(g: &mut Gen) -> (Vec<TemplateFacts>, Vec<SiteFacts>) {
    let m = &mut g.m;
    // A program-wide kill only for what the compiled program itself does:
    // an accessor it installs on `Object.prototype` (E23, any key). Dynamic
    // code is not a kill (decision 150): its data flow is ⊤, and what it can
    // do to the intrinsic prototypes is the runtime's guard word
    // (`ProgramFacts::interp_guard`).
    let global = m
        .objproto_accessor
        .then(|| "E23 accessor installed on Object.prototype".to_string());
    let objproto = m.tok(TokKind::ObjectProto);
    let objproto_hard = m
        .hard
        .get(&objproto)
        .map(|(k, r)| format!("{} {}", k.code(), m.reasons[*r as usize]));
    let mut out = Vec::new();
    for tm in 0..m.tmpls.len() as TmplId {
        if !m.tmpls[tm as usize].kind.is_fact_unit() {
            continue;
        }
        // Another unit's class: the facts its defining unit published; what
        // this unit does beyond the contract is its census report (§11.3).
        if let Some(f) = m.foreign.get(&tm) {
            out.push(crate::TemplateFacts {
                id: tm,
                ..f.clone()
            });
            continue;
        }
        let tf = template_facts(m, tm, &global, &objproto_hard);
        out.push(tf);
    }
    let sites = site_facts(g, &out);
    let foreign = &g.m.foreign;
    out.retain(|t| !foreign.contains_key(&t.id));
    (out, sites)
}

/// FVA 3.4: the class object's own statics whose read is the one load of
/// the property the class's evaluation created. The class object reaches no
/// unknown code (which could write or delete them), carries no HARD
/// operation (defineProperty, delete), has no computed static member, and
/// the key is no accessor. A static method (or `prototype`) is its
/// declaration for the program's life: no store of the key on the class
/// object exists (`Model::class_writers`: an instance field of that name is
/// another object's property), so a call of it is the declaration's body. A declared static field is
/// one load whatever stores it later: they widen its value set, which every
/// reader already takes (the HIR stores the definition where the class is
/// evaluated, once or more for a nested class).
fn constant_statics(m: &Model, tm: TmplId) -> Vec<String> {
    // Rule C (DECISIONS 251): each evaluation is its own class object; the
    // template's statics are no one evaluation's.
    if m.tmpls[tm as usize].per_evaluation {
        return Vec::new();
    }
    let Some(&cobj) = m.tok_index.get(&TokKind::ClassObj(tm)) else {
        return Vec::new();
    };
    let holds = |n: NodeId| {
        let nd = &m.nodes[n as usize];
        !nd.pts.is_empty() || nd.prim != 0
    };
    if m.is_escaped(cobj)
        || m.hard.contains_key(&cobj)
        || m.field_any.get(&cobj).is_some_and(|&n| holds(n))
    {
        return Vec::new();
    }
    let accessors = m.accessor_keys.get(&cobj);
    let mut out: Vec<String> = Vec::new();
    for &a in m.field_keys.get(&cobj).into_iter().flatten() {
        if accessors.is_some_and(|ks| ks.contains(&a)) {
            continue;
        }
        if !m.fields.get(&(cobj, a)).is_some_and(|&n| holds(n)) {
            continue;
        }
        let stored = m
            .class_writers
            .get(&(tm, a))
            .is_some_and(|w| !w.ctor.is_empty() || !w.post.is_empty());
        // R9BIRTH7: a settled top-level `X.k = v` defines the own data
        // property before any code can read `X` (`gen::settled`), as a
        // class-body static field does.
        let settled = m
            .settled_static
            .get(&(tm, a))
            .is_some_and(|w| window_own(m, w));
        if m.static_fields.contains(&(tm, a)) || !stored || settled {
            out.push(m.atoms[a as usize].clone());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// ECMA-262 15.7.14 ClassDefinitionEvaluation: the prototype object of a
/// class is created with each method of the class body (15.4.4
/// DefineMethodProperty) and `constructor` (MakeConstructor) as own,
/// writable, non-enumerable data properties, before any code can reach the
/// object. The prototype's own members whose read is one own data lookup
/// for the program's life: the prototype reaches no unknown code (which
/// could redefine or delete them), carries no HARD operation
/// (defineProperty, delete), takes no computed-key store and has no
/// computed member (either may name the key), and the key is no accessor.
/// A program store of the key is an ordinary [[Set]] on an own writable
/// data property (10.1.9.2 OrdinarySetWithOwnDescriptor): the key stays a
/// data property and the store's value joins the field node the read takes.
/// An object literal's layout is no class (decision 17); each evaluation of
/// a per-evaluation class is its own prototype (Rule C).
fn constant_proto_members(m: &Model, tm: TmplId) -> Vec<String> {
    let tpl = &m.tmpls[tm as usize];
    if tpl.per_evaluation
        || tpl.has_computed_members
        || !matches!(
            tpl.kind,
            TmplKind::Class {
                literal_shape: false,
                ..
            }
        )
    {
        return Vec::new();
    }
    let Some(&proto) = m.tok_index.get(&TokKind::Proto(tm)) else {
        return Vec::new();
    };
    let holds = |n: NodeId| {
        let nd = &m.nodes[n as usize];
        !nd.pts.is_empty() || nd.prim != 0
    };
    if m.is_escaped(proto)
        || m.hard.contains_key(&proto)
        || m.field_any.get(&proto).is_some_and(|&n| holds(n))
    {
        return Vec::new();
    }
    let accessors = m.accessor_keys.get(&proto);
    let mut out: Vec<String> = Vec::new();
    for &a in &tpl.proto_members {
        if tpl.accessor_keys.contains(&a) || accessors.is_some_and(|ks| ks.contains(&a)) {
            continue;
        }
        if m.fields.get(&(proto, a)).is_some_and(|&n| holds(n)) {
            out.push(m.atoms[a as usize].clone());
        }
    }
    // Rule 3 (`gen::proto_first`, RAYBOX3): a key that a static block opening
    // the class body stores on the prototype (`C.prototype.K = lit`). The
    // static elements run in ClassDefinitionEvaluation (15.7.14) before the
    // outer binding is initialized; the inner one is reachable only from code
    // of the class body, and none of it runs before the store (the scan
    // admits only earlier such stores and literal static fields). So the key
    // is an own data property of the prototype before any instance or any
    // other code can reach the prototype. It stays one while every writer of
    // the key on the prototype is such a store (`proto_writers`), no builtin
    // prototype is reshaped under the key, and the prototype checks above
    // hold (no escape, no HARD operation such as delete or defineProperty, no
    // computed-key store, no accessor): the solver's `proto_first_holds` at
    // its own link.
    if !m.reshaped_any {
        let mut firsts: Vec<Atom> = m
            .proto_first_keys
            .iter()
            .filter(|&&(c, _)| c == tm)
            .map(|&(_, a)| a)
            .collect();
        firsts.sort_unstable();
        for a in firsts {
            if m.reshaped_keys.contains(&a)
                || m.is_private_atom(a)
                || tpl.accessor_keys.contains(&a)
                || accessors.is_some_and(|ks| ks.contains(&a))
            {
                continue;
            }
            if only_proto_first_writers(m, tm, a)
                && m.fields.get(&(proto, a)).is_some_and(|&n| holds(n))
            {
                out.push(m.atoms[a as usize].clone());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Rule 3: every writer of `a` on the prototype of `tm` is a static-block
/// store opening the class body (`gen::proto_first`).
fn only_proto_first_writers(m: &Model, tm: TmplId, a: Atom) -> bool {
    m.proto_writers.get(&(tm, a)).is_none_or(|w| {
        w.ctor.is_empty()
            && w.post
                .iter()
                .all(|&s| m.stores[s as usize].proto_first == Some(tm))
    })
}

/// The static prototype chain tokens of a template (plus every prototype
/// object a `new f()` / literal `__proto__` can name).
/// R9BIRTH3 rule M, against the solved program: for each method `k` a
/// constructor on `tm`'s chain (class `Q`) follows (`Model::rule_m`), every
/// instance of `tm` has `tm`'s prototype as its [[Prototype]] (no
/// `Reflect.construct` with another new target, 10.2.2 / 10.1.13), no
/// prototype of a class from `tm` up to below `Q` holds a value or accessor
/// under `k` or an unknown key, and `Q`'s prototype holds exactly one value
/// under `k` (its method: nothing stored another there) and no accessor.
/// Else the followed call may run other code: the chain is not stable.
fn rule_m_problem(m: &Model, tm: TmplId, ts: &[Tok]) -> Option<String> {
    let proto = |q: TmplId| m.tok_index.get(&TokKind::Proto(q)).copied();
    let pts_len = |n: Option<&NodeId>| n.map_or(0, |&n| m.nodes[n as usize].pts.to_sorted().len());
    let mut below: Vec<TmplId> = Vec::new();
    let mut cur = Some(tm);
    let mut checked_instances = false;
    while let Some(q) = cur {
        // R9STORE3 rule S: every instance of `tm` has `tm`'s prototype, and
        // from it up to the class `D` that declares the followed setter of
        // `a` no prototype holds a value, an accessor or an unknown key under
        // `a`; `D`'s prototype holds exactly one setter there and no value:
        // the [[Set]] of every instance calls that setter (10.1.9.2).
        if let Some(ss) = m.rule_s.get(&q) {
            let own = proto(tm);
            for t in ts {
                if let Some(&pn) = m.proto_node.get(t) {
                    let ps = m.nodes[pn as usize].pts.to_sorted();
                    if own.is_none() || ps.iter().any(|&p| Some(p) != own) {
                        return Some("rule S: an instance's prototype is not its class's".into());
                    }
                }
            }
            for &(a, d) in ss {
                let Some(d) = d else {
                    return Some("rule S: setter owner not resolved".into());
                };
                let mut x = Some(tm);
                loop {
                    let Some(xq) = x else {
                        return Some("rule S: setter owner not on the chain".into());
                    };
                    let Some(p) = proto(xq) else {
                        return Some("rule S: no prototype token".into());
                    };
                    let value =
                        pts_len(m.fields.get(&(p, a))) != 0 || pts_len(m.field_any.get(&p)) != 0;
                    if xq == d {
                        if value || m.accessors.get(&(p, a)).is_none_or(|(_, s)| s.len() != 1) {
                            return Some(format!(
                                "rule S: prototype member {} not the setter alone",
                                m.atoms[a as usize]
                            ));
                        }
                        break;
                    }
                    if value || m.accessors.contains_key(&(p, a)) {
                        return Some(format!(
                            "rule S: a prototype below holds {}",
                            m.atoms[a as usize]
                        ));
                    }
                    x = m.tmpls[xq as usize].parent;
                }
            }
        }
        if let Some(names) = m.rule_m.get(&q) {
            if !checked_instances {
                checked_instances = true;
                let own = proto(tm);
                for t in ts {
                    if let Some(&pn) = m.proto_node.get(t) {
                        let ps = m.nodes[pn as usize].pts.to_sorted();
                        if own.is_none() || ps.iter().any(|&p| Some(p) != own) {
                            return Some(
                                "rule M: an instance's prototype is not its class's".into(),
                            );
                        }
                    }
                }
            }
            // RULEM2: an instance of a class below `Q` whose chain up to
            // `Q` overrides a followed method may run the override at the
            // call (10.1.8 [[Get]] from its prototype, a subclass's first).
            // Nothing its layout claims depends on that callee when `Q`'s
            // birth is the one with every followed call a leak
            // (`rule_m_free`) and every class from `tm` up to below `Q` took
            // its own keys with the parent leaking (`birth_parent_leaks`):
            // `Q`'s followed names put no obligation on `tm`'s prototypes.
            let moot = !below.is_empty()
                && m.rule_m_free.contains(&q)
                && below.iter().all(|x| m.birth_parent_leaks.contains(x));
            for &a in names.iter().filter(|_| !moot) {
                for &d in &below {
                    if let Some(p) = proto(d) {
                        if pts_len(m.fields.get(&(p, a))) != 0
                            || m.accessors.contains_key(&(p, a))
                            || pts_len(m.field_any.get(&p)) != 0
                        {
                            return Some(format!(
                                "rule M: a prototype below holds {}",
                                m.atoms[a as usize]
                            ));
                        }
                    }
                }
                let Some(p) = proto(q) else {
                    return Some("rule M: no prototype token".into());
                };
                if pts_len(m.fields.get(&(p, a))) != 1
                    || m.accessors.contains_key(&(p, a))
                    || pts_len(m.field_any.get(&p)) != 0
                {
                    return Some(format!(
                        "rule M: prototype member {} not the method alone",
                        m.atoms[a as usize]
                    ));
                }
            }
        }
        below.push(q);
        cur = m.tmpls[q as usize].parent;
    }
    None
}

fn chain_tokens(m: &Model, tm: TmplId) -> Vec<Tok> {
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut stack = Vec::new();
    stack.extend(m.tmpl_toks(tm));
    let mut out = Vec::new();
    while let Some(t) = stack.pop() {
        let Some(&pn) = m.proto_node.get(&t) else {
            continue;
        };
        for p in m.nodes[pn as usize].pts.to_sorted() {
            if seen.insert(p) {
                out.push(p);
                stack.push(p);
            }
        }
    }
    out
}

/// DEC 250 (Q2): every object of template `tm` has a chain on which the
/// collapsed `ObjectProto` token is `%Object.prototype%` and nothing else:
/// a class (a literal shape or a declared class) whose prototypes are
/// program class prototypes with no native parent and no `extends`
/// expression, ending at the static seed. A literal (`__proto__` member),
/// `Object.create(p)`, `new f()` (`f.prototype`) or a [[Prototype]] write
/// (`super_relink`) can give the token any builtin prototype, add-open ones
/// (`Map.prototype`, `Array.prototype` under a name) included.
fn plain_chain(m: &Model, tm: TmplId) -> bool {
    if !matches!(m.tmpls[tm as usize].kind, TmplKind::Class { .. }) {
        return false;
    }
    if m.tmpl_toks(tm).iter().any(|t| m.super_relink.contains(t)) {
        return false;
    }
    chain_tokens(m, tm)
        .iter()
        .all(|&p| match &m.toks[p as usize] {
            TokKind::ObjectProto => true,
            TokKind::Proto(c) => {
                let c = &m.tmpls[*c as usize];
                c.native_parent.is_none() && c.parent_value.is_none()
            }
            _ => false,
        })
}

/// RPG1b: per key of template `tm` (`keys`, birth keys first): is it a
/// declared key every add of which runs before any later key can be
/// present? A declared key is born absent (its birth store writes the hole)
/// and added by its post writers only. It is then in enumeration order (the
/// runtime fills its slot in place, `later_late_key_present`) when every
/// post writer of it runs before every writer of every later key
/// ([`ordered_writer`], [`evaluated_before`]). A later key that construction
/// defines or that an unordered writer adds is present at no order this
/// knows. A private field is a birth key at its declaration (#8969) that
/// construction defines (its definition is a birth store of a key that is
/// not declared), so it is such a key: never in order by this rule, and it
/// ends the pass for every earlier key. The caller has checked that no
/// computed key is written.
///
/// One pass from the last key: the later keys' writers are summarized as
/// the once bodies that hold them (the first site of each) and their
/// modules.
fn ordered_declared_adds(m: &mut Model, tm: TmplId, keys: &[Atom]) -> Vec<bool> {
    let mut out = vec![false; keys.len()];
    let tpl = &m.tmpls[tm as usize];
    let birth_len = tpl.birth_keys.len();
    let declared: crate::pts::FxHashSet<Atom> = tpl.declared.iter().copied().collect();
    let cache_stable = cjs_cache_stable(m);
    let empty = FieldWriters::default();
    // The later keys' writers: per once body, its module and first site;
    // the modules holding them, with how many bodies each.
    let mut later_fns: FxHashMap<FnIdx, (u32, SiteId)> = FxHashMap::default();
    let mut later_mods: FxHashMap<u32, u32> = FxHashMap::default();
    let mut firsts: Vec<(FnIdx, u32, SiteId)> = Vec::new();
    for i in (0..keys.len()).rev() {
        let a = keys[i];
        let w = m.writers.get(&(tm, a)).unwrap_or(&empty).clone();
        firsts.clear();
        let mut own_ordered = true;
        for &s in &w.post {
            match ordered_writer(m, s, cache_stable) {
                Some((f, md, false)) => firsts.push((f, md, s)),
                _ => own_ordered = false,
            }
        }
        if i < birth_len && declared.contains(&a) && own_ordered {
            out[i] = firsts.iter().all(|&(f1, m1, s1)| {
                let own_body = match later_fns.get(&f1) {
                    Some(&(_, min)) => min > s1 && later_mods.get(&m1) == Some(&1),
                    None => !later_mods.contains_key(&m1),
                };
                own_body
                    && later_mods
                        .keys()
                        .filter(|&&md| md != m1)
                        .all(|&md| evaluated_before(m, m1, md))
            });
        }
        // Key `i` joins the later keys: unless construction defines it (a
        // non-hole birth store, a private field among them), or a
        // constructor body adds it.
        let hole_births = w
            .ctor
            .iter()
            .all(|&s| m.stores[s as usize].birth && declared.contains(&a));
        if !hole_births {
            break;
        }
        for &s in &w.post {
            let Some((f, md, _)) = ordered_writer(m, s, cache_stable) else {
                return out;
            };
            match later_fns.get_mut(&f) {
                Some((_, min)) => *min = (*min).min(s),
                None => {
                    later_fns.insert(f, (md, s));
                    *later_mods.entry(md).or_default() += 1;
                }
            }
        }
    }
    out
}

/// Where an ordered writer runs: its function, which runs at most once per
/// evaluation of a module and only while it evaluates (`Model::once_fns`),
/// that module, and whether it is inside a loop of the function
/// (`StoreSite::in_loop`). A body the runtime's path registry may run again
/// is once only while the program's `require.cache` has no deletion: the
/// registry evaluates a module again only after its entry was deleted.
fn ordered_writer(m: &Model, s: SiteId, cache_stable: bool) -> Option<(FnIdx, u32, bool)> {
    let st = m.stores.get(s as usize)?;
    let in_loop = st.in_loop?;
    let &(module, reload) = m.once_fns.get(&st.func)?;
    (!reload || cache_stable).then_some((st.func, module, in_loop))
}

/// Module `a`'s evaluation completes before module `b`'s starts: `b`
/// reaches `a` through static evaluation dependencies (`Model::eval_deps`)
/// and `a` does not reach `b` (in a cycle the order is the walk's). Each
/// module's reach is computed once, when first asked (`Model::eval_reach`).
fn evaluated_before(m: &mut Model, a: u32, b: u32) -> bool {
    a != b && module_reaches(m, b, a) && !module_reaches(m, a, b)
}

fn module_reaches(m: &mut Model, from: u32, to: u32) -> bool {
    if !m.eval_reach.contains_key(&from) {
        let n = m.eval_deps.len();
        let mut bits = vec![0u64; n.div_ceil(64)];
        let mut work = vec![from];
        while let Some(x) = work.pop() {
            for &d in m
                .eval_deps
                .get(x as usize)
                .map_or(&[][..], |v| v.as_slice())
            {
                let (w, b) = (d as usize / 64, 1u64 << (d % 64));
                if bits[w] & b == 0 {
                    bits[w] |= b;
                    work.push(d);
                }
            }
        }
        m.eval_reach.insert(from, bits);
    }
    m.eval_reach[&from]
        .get(to as usize / 64)
        .is_some_and(|w| w & (1u64 << (to % 64)) != 0)
}

/// The program's `require.cache` has no deletion and no unknown holder: no
/// token of it is ⊤, HARD (a `delete` marks it) or escaped.
fn cjs_cache_stable(m: &Model) -> bool {
    m.nodes[m.cjs_cache as usize]
        .pts
        .to_sorted()
        .into_iter()
        .all(|t| {
            t != TOP
                && m.tmpl_of(t).is_none_or(|tm| {
                    m.tmpl_toks(tm)
                        .iter()
                        .chain(std::iter::once(&t))
                        .all(|x| !m.hard.contains_key(x) && !m.escaped.contains_key(x))
                })
        })
}

/// The native root of `tm` (DEC 251 flip regression A): the first class
/// along its linked chain (`tm`, then `tmpls[].parent`) whose instance a
/// native constructor births: a native parent without a summary, or an
/// ancestor whose evaluated `extends` is not one class (E11, e.g. `class Own
/// extends RegExp`). Every instance of the chain is then that native exotic
/// object, never a class layout, so no template below the root is
/// fixed-layout or prefix-stable.
fn native_root(m: &Model, tm: TmplId) -> Option<String> {
    let name = |c: TmplId| {
        m.tok_index
            .get(&TokKind::Obj(c, NO_CTX))
            .map_or_else(|| format!("#{c}"), |&t| m.tok_name(t))
    };
    let mut cur = Some(tm);
    for _ in 0..=m.tmpls.len() {
        let c = cur?;
        let tpl = &m.tmpls[c as usize];
        if let Some((_, n)) = &tpl.native_parent {
            if !crate::builtins::native_parent_summarized(n) {
                return Some(if c == tm {
                    "E21 native parent without a summary".into()
                } else {
                    format!(
                        "E21 native parent without a summary on ancestor {}",
                        name(c)
                    )
                });
            }
        }
        if c != tm
            && m.tmpl_toks(c)
                .iter()
                .filter_map(|t| m.hard.get(t))
                .any(|(k, _)| matches!(k, Hard::E11ReflectConstruct))
        {
            return Some(format!(
                "E21 native parent: ancestor {} is born by a native constructor (E11)",
                name(c)
            ));
        }
        cur = tpl.parent;
    }
    Some("E21 native parent: cyclic parent chain".into())
}

fn template_facts(
    m: &mut Model,
    tm: TmplId,
    global: &Option<String>,
    objproto_hard: &Option<String>,
) -> TemplateFacts {
    // The template's own token and every birth-site token: one layout.
    m.tok(TokKind::Obj(tm, NO_CTX));
    let ts = m.tmpl_toks(tm);
    let tpl = m.tmpls[tm as usize].clone();
    // Only code that may write a token beyond a builtin contract changes
    // its layout; a contract writes only what it states (Phase B).
    let escape = ts.iter().find_map(|&t| m.writer_escape_why(t));
    let hard = ts
        .iter()
        .find_map(|t| m.hard.get(t))
        .map(|(k, r)| format!("{} {}", k.code(), m.reasons[*r as usize]))
        .or_else(|| {
            ts.iter().find_map(|&t| layout_exit(m, tm, t)).map(|a| {
                format!(
                    "accessor defined on the layout key {} (layout exit)",
                    m.atoms[a as usize]
                )
            })
        });
    // The prototype chain must be stable: no HARD op or escape on any
    // prototype object, no accessor named after a birth key, no computed
    // accessor anywhere.
    let chain = chain_tokens(m, tm);
    let mut chain_problem: Option<String> = None;
    // DECISIONS 242(2,3): an accessor under any key on `Object.prototype`
    // reaches an object only through a key it does not own definitely
    // (`Template::chain_miss`), or through keys made by [[Set]] (a
    // constructor's `this.k =`). A literal's birth keys are defined
    // (CreateDataProperty): no prototype accessor runs for them.
    let star = m.atom(crate::STAR_KEY);
    let set_born = match &tpl.kind {
        TmplKind::Lit { .. }
        | TmplKind::Class {
            literal_shape: true,
            ..
        } => false,
        _ => !tpl.birth_keys.is_empty(),
    };
    // DEC 250 (Q2): where the chain's collapsed prototype token is
    // `Object.prototype` only, an accessor under any key there stands under
    // `constructor` (the one key a program may define on it): only an open
    // miss, or a [[Set]]-born `constructor`, reaches it.
    let chain_miss = if plain_chain(m, tm) {
        tpl.chain_miss_open
            || set_born
                && tpl
                    .birth_keys
                    .iter()
                    .any(|&k| !crate::builtins::object_final_read(&m.atoms[k as usize]))
    } else {
        tpl.chain_miss || set_born
    };
    let objproto_tok = m.tok_index.get(&TokKind::ObjectProto).copied();
    let mut accessor_keys: Vec<Atom> = tpl.accessor_keys.clone();
    for t in &ts {
        if let Some(ks) = m.accessor_keys.get(t) {
            accessor_keys.extend(ks.iter().copied());
        }
    }
    for &p in &chain {
        if p == TOP {
            chain_problem.get_or_insert_with(|| "prototype from unmodeled code".into());
            continue;
        }
        if let Some((k, r)) = m.hard.get(&p) {
            chain_problem.get_or_insert_with(|| {
                format!(
                    "prototype {} {} {}",
                    m.tok_name(p),
                    k.code(),
                    m.reasons[*r as usize]
                )
            });
        }
        if p != m.tok_index[&TokKind::ObjectProto] {
            if let Some(r) = m.writer_escape_why(p) {
                chain_problem
                    .get_or_insert_with(|| format!("prototype {} escapes: {r}", m.tok_name(p)));
            }
        }
        if let Some(ks) = m.accessor_keys.get(&p) {
            let unreached = Some(p) == objproto_tok && !chain_miss;
            accessor_keys.extend(ks.iter().copied().filter(|&k| !(unreached && k == star)));
        }
    }
    if let Some(r) = objproto_hard {
        chain_problem.get_or_insert_with(|| format!("Object.prototype {r}"));
    }
    if let Some(r) = global {
        chain_problem.get_or_insert_with(|| r.clone());
    }
    // This obligation affects every receiver sharing the chain, even when
    // a site's own token has not escaped (DEC220).
    if accessor_keys.contains(&star) {
        chain_problem.get_or_insert_with(|| "accessor under a computed key on the chain".into());
    }
    let escape = if accessor_keys.contains(&star) && escape.is_none() {
        // A computed-key accessor on the chain runs as unknown code with
        // the receiver: treat the template as escaped (kills readonly and
        // kinds, not just the layout facts).
        Some("accessor under a computed key on the chain".to_string())
    } else {
        escape
    };
    if tpl.has_computed_members
        && tpl.birth_keys.is_empty()
        && !matches!(tpl.kind, TmplKind::FnInst { .. })
    {
        chain_problem.get_or_insert_with(|| "computed accessor/layout on the chain".into());
    }
    if let Some(r) = native_root(m, tm) {
        chain_problem.get_or_insert(r);
    }
    let escape = global.clone().or(escape);
    if chain_problem.is_none() {
        chain_problem = rule_m_problem(m, tm, &ts);
    }
    let prefix_stable = escape.is_none() && hard.is_none() && chain_problem.is_none();
    // A named store the solve counted as a key add while the class had only
    // its own birth keys is no add when the settled layout (the parent unit's
    // class as its prefix) holds the key from birth.
    let settled_stores: u32 = m
        .adds_named
        .iter()
        .filter(|((t, a), _)| *t == tm && tpl.birth_keys.contains(a))
        .map(|(_, n)| *n)
        .sum();
    let adds = m
        .adds_keys
        .get(&tm)
        .copied()
        .unwrap_or(0)
        .saturating_sub(settled_stores);
    // Slots: birth order, valid up to the first non-definite / accessor key.
    let mut fields = Vec::new();
    let mut slot_ok = true;
    // A private field's entry is a birth key at its declaration
    // (`compute_birth_keys`, #8969): present wherever a read finds a value (a
    // read before the claim throws the brand check).
    let mut keys: Vec<Atom> = tpl.birth_keys.clone();
    // Fields written later (non-birth) are reported too.
    for t in &ts {
        if let Some(fk) = m.field_keys.get(t) {
            for &a in fk {
                if !keys.contains(&a) {
                    keys.push(a);
                }
            }
        }
    }
    let mut fixed_layout = prefix_stable && adds == 0;
    // Who can make each key present: a writer that runs after construction
    // (or one of a computed key, which can be any key), and any writer at
    // all.
    let any = m.any_writers.get(&tm).cloned().unwrap_or_default();
    let any_key_written = !any.ctor.is_empty() || !any.post.is_empty();
    let written: Vec<(bool, bool)> = keys
        .iter()
        .map(|&a| {
            let w = m.writers.get(&(tm, a));
            let post = w.is_some_and(|w| !w.post.is_empty());
            let ever = post || w.is_some_and(|w| !w.ctor.is_empty());
            (post, ever)
        })
        .collect();
    // RPG1b: a declared key whose every add runs before any later key can be
    // present (`ordered_declared_adds`): the h4 rule below cannot see write
    // order.
    let ordered = if any_key_written || tpl.declared.is_empty() {
        vec![false; keys.len()]
    } else {
        ordered_declared_adds(m, tm, &keys)
    };
    // A key a birth store defines (a field definition): it is added at its
    // place in the chain's definition order, and a constructor body's
    // stores run after its class's definitions.
    let defined = |a: Atom| {
        m.writers
            .get(&(tm, a))
            .is_some_and(|w| w.ctor.iter().any(|&s| m.stores[s as usize].birth))
    };
    for (i, &a) in keys.iter().enumerate() {
        let birth = i < tpl.birth_keys.len();
        let is_accessor = accessor_keys.contains(&a);
        // A class evaluated more than once (`Expr::ClassExprFresh`) is
        // constructed through its class object: the runtime allocates the
        // declared width empty and appends each key when it is stored, so
        // its birth keys are reserved, never owned at birth. A key the
        // construction always adds keeps the template's order; a later key
        // keeps its slot only while every earlier one is such a key.
        // R9STORE3: a key rule I keeps present from birth on (`inert_sure`:
        // the construction phase stores it before `this` is observed, its
        // chain reads run no code) is definite like a `CtorPhase::definite` key.
        let def_a = tpl.definite.contains(&a) || m.inert_sure(tm, a);
        let added = birth && def_a && !is_accessor;
        let owned = birth && !tpl.per_evaluation && !is_accessor;
        let definite = owned && def_a;
        let declared = owned && tpl.declared.contains(&a);
        let reserved =
            birth && (tpl.per_evaluation || tpl.reserved.contains(&a)) && !definite && !is_accessor;
        if birth && !definite && !declared && !reserved {
            slot_ok = false;
            fixed_layout = false;
        }
        // A reserved key keeps its slot, but an instance can be observed
        // while the slot still holds the hole: its presence is not the
        // complete birth layout's, so code compiled for that layout (the
        // `$pshape` clones) keeps its keys recheck.
        if reserved {
            fixed_layout = false;
        }
        // A key that may be absent while the instance is observable keeps
        // its birth slot only when no later key can be present by the time
        // it is added: the runtime then appends it after them, in
        // enumeration order (`later_late_key_present`), and its birth slot
        // stays the hole for life. A defined key comes after every later
        // key that only construction writes; any other such key can be
        // added at any time, after any later key that is ever written.
        let in_order = added || ordered[i] || {
            let def = defined(a);
            !any_key_written
                && written[i + 1..]
                    .iter()
                    .all(|&(post, ever)| if def { !post } else { !ever })
        };
        if !in_order {
            fixed_layout = false;
        }
        let slot = (birth && (definite || declared || reserved) && slot_ok && in_order)
            .then_some(i as u32);
        if tpl.per_evaluation && birth && !added {
            slot_ok = false;
        }
        let w = m.writers.get(&(tm, a)).cloned().unwrap_or_default();
        // R9BIRTH1 rule A: a computed-key store after birth writes key `a`
        // only when its key may be `a` (ToPropertyKey of a value of the
        // key's shape, ECMA-262 13.15.2 / 10.1.9.2: OrdinarySet creates or
        // changes only property P); a key of unknown content (shape 0) may
        // be any key.
        let any_post = any
            .post
            .iter()
            .filter(|&&(w, k)| m.any_store_may_name(tm, w, k, a))
            .count();
        let readonly = escape.is_none()
            && hard.is_none()
            && w.post.is_empty()
            && any_post == 0
            && !is_accessor;
        let mut kind = field_kind(m, &ts, a, definite);
        if escape.is_some() {
            kind.top = true;
        }
        let ta_stable = readonly && definite && ta_only_sealed(m, &ts, a);
        let ta_kind = if ta_stable {
            ta_one_kind(m, &ts, a)
        } else {
            None
        };
        let fns = if slot.is_some() && !is_accessor && escape.is_none() {
            field_bodies(m, &ts, a)
        } else {
            Vec::new()
        };
        let whole_life =
            m.array_fields && definite && !is_accessor && escape.is_none() && hard.is_none();
        let rep = if whole_life {
            // The field nodes of the tokens that have one, as `field_kind`
            // reads them.
            let nodes: Vec<NodeId> = ts
                .iter()
                .filter_map(|t| m.fields.get(&(*t, a)).copied())
                .collect();
            let ignored = if m.arr_field_sabotage {
                prim::NULL | prim::UNDEF
            } else {
                0
            };
            crate::bindings::arr_rep_beside(m, &nodes, ignored)
                .map_or(crate::bindings::Rep::Boxed, crate::bindings::Rep::Arr)
        } else {
            crate::bindings::Rep::Boxed
        };
        // I32 at rest (`internals/representation.md` §7, PR A): a whole-life field that holds only
        // Numbers has the Number representation of its joined nodes.
        let mut zero_tol = false;
        let rep = if rep == crate::bindings::Rep::Boxed
            && definite
            && !is_accessor
            && escape.is_none()
            && hard.is_none()
            && crate::demand::at_rest_demand()
        {
            let nodes: Vec<NodeId> = ts
                .iter()
                .filter_map(|t| m.fields.get(&(*t, a)).copied())
                .collect();
            zero_tol = nodes.iter().any(|&n| m.nodes[n as usize].zs_tol);
            crate::bindings::number_rep_of_nodes(m, &nodes)
        } else {
            rep
        };
        let field_nodes = || -> Vec<NodeId> {
            ts.iter()
                .filter_map(|t| m.fields.get(&(*t, a)).copied())
                .collect()
        };
        let literal_strings =
            !kind.top && !is_accessor && crate::literal_strings::holds(m, &field_nodes());
        let booleans = !kind.top
            && definite
            && !is_accessor
            && escape.is_none()
            && hard.is_none()
            && crate::booleans::holds(m, &field_nodes());
        let nullish_booleans = !kind.top
            && definite
            && !is_accessor
            && escape.is_none()
            && hard.is_none()
            && crate::booleans::holds_or_nullish(m, &field_nodes());
        let absent = !birth
            && !is_accessor
            && escape.is_none()
            && hard.is_none()
            && w.ctor.is_empty()
            && w.post.is_empty()
            && any_post == 0
            && !ts.is_empty()
            && class_absent(m, &tpl.kind, &ts, a);
        fields.push(FieldFacts {
            rep,
            zero_tol,
            rest: false,
            absent,
            literal_strings,
            booleans,
            nullish_booleans,
            fns,
            ta_stable,
            ta_kind,
            key: m.atoms[a as usize].clone(),
            private: m.is_private_atom(a),
            slot,
            definite,
            declared,
            reserved,
            data_field: !is_accessor,
            readonly,
            writers_ctor: w.ctor.len(),
            writers_post: w.post.len() + any_post,
            kind,
        });
    }
    // RAYBOX15: an absent row needs the whole layout fixed for life.
    if !fixed_layout {
        for f in &mut fields {
            f.absent = false;
        }
    }
    let (kind, module, class_id) = match &tpl.kind {
        TmplKind::Class {
            module,
            class_id,
            literal_shape,
            ..
        } => (
            if *literal_shape { "litclass" } else { "class" },
            Some(*module),
            Some(*class_id),
        ),
        TmplKind::Lit { module, .. } => ("lit", Some(*module), None),
        TmplKind::FnInst { func } => ("fninst", Some(m.funcs[*func as usize].module), None),
        _ => ("other", None, None),
    };
    TemplateFacts {
        id: tm,
        display: tpl.display.clone(),
        kind,
        module,
        class_id,
        escape,
        hard,
        chain: chain_problem,
        prefix_stable,
        fixed_layout,
        adds_keys: adds,
        birth_keys: tpl
            .birth_keys
            .iter()
            .map(|a| m.atoms[*a as usize].clone())
            .collect(),
        fields,
        statics: constant_statics(m, tm),
        proto_consts: constant_proto_members(m, tm),
        sabotaged: false,
        record: Err(crate::records::Rejected::off()),
        record_elems: Vec::new(),
        ancestors: {
            let mut v = Vec::new();
            let mut cur = tpl.parent;
            while let Some(p) = cur {
                if let TmplKind::Class { class_id, .. } = m.tmpls[p as usize].kind {
                    v.push(class_id);
                }
                cur = m.tmpls[p as usize].parent;
            }
            v
        },
    }
}

/// An accessor defined on a key the object's layout holds leaves the layout.
/// A literal's layout holds its birth keys and every key a program store
/// writes (an optional slot, the hole until the store runs); the runtime
/// gives an object that is defined an accessor under such a key its
/// overflow, and it leaves its layout for good (class id 0:
/// `layout_desc::prepare_hole_define`, `object_ops::define_property`), so no
/// layout claim of the template survives it. (An accessor on a birth key is
/// E5 HARD at the definition already: `Cons::DefineKey`.)
fn layout_exit(m: &Model, tm: TmplId, t: Tok) -> Option<Atom> {
    m.accessor_keys.get(&t)?.iter().copied().find(|&a| {
        m.writers
            .get(&(tm, a))
            .is_some_and(|w| !w.ctor.is_empty() || !w.post.is_empty())
    })
}

fn field_bodies(m: &Model, ts: &[Tok], a: Atom) -> Vec<crate::bindings::BodyRef> {
    let mut out = Vec::new();
    for &t in ts {
        let Some(&n) = m.fields.get(&(t, a)) else {
            continue;
        };
        let nd = &m.nodes[n as usize];
        if nd.pts.is_empty() && nd.prim == 0 {
            continue;
        }
        let b = crate::bindings::bodies_of(m, n);
        if b.is_empty() {
            return Vec::new();
        }
        out.extend(b);
    }
    out.sort();
    out.dedup();
    out
}

fn ta_only_sealed(m: &Model, ts: &[Tok], a: Atom) -> bool {
    let ns: Vec<NodeId> = ts
        .iter()
        .filter_map(|&t| m.fields.get(&(t, a)).copied())
        .collect();
    !ns.is_empty()
        && ns.iter().all(|&n| {
            let node = &m.nodes[n as usize];
            node.prim & !prim::UNDEF == 0 && {
                let toks = node.pts.to_sorted();
                !toks.is_empty() && toks.iter().all(|&x| ta_sealed_tok(m, x))
            }
        })
}

fn ta_sealed_tok(m: &Model, x: Tok) -> bool {
    matches!(m.toks[x as usize], TokKind::Obj(tm, _)
        if m.tmpls[tm as usize].kind.typed_storage())
        && !m.hard.contains_key(&x)
        && !m.escaped.contains_key(&x)
}

/// The single recorded element kind of the typed arrays in field `a` of `t`.
fn ta_one_kind(m: &Model, ts: &[Tok], a: Atom) -> Option<u8> {
    let mut kind = None;
    for &t in ts {
        let Some(&n) = m.fields.get(&(t, a)) else {
            continue;
        };
        for x in m.nodes[n as usize].pts.to_sorted() {
            let TokKind::Obj(tm, _) = m.toks[x as usize] else {
                return None;
            };
            let k = *m.ta_elem.get(&tm)?;
            if kind.is_some_and(|c| c != k) {
                return None;
            }
            kind = Some(k);
        }
    }
    kind
}

fn field_kind(m: &Model, ts: &[Tok], a: Atom, definite: bool) -> KindFact {
    let mut k = KindFact {
        prims: if definite { 0 } else { prim::UNDEF },
        objs: Vec::new(),
        funcs: 0,
        builtin_objs: 0,
        top: ts.iter().any(|t| m.escaped.contains_key(t)),
    };
    let mut objs = Vec::new();
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    for &t in ts {
        let Some(&n) = m.fields.get(&(t, a)) else {
            continue;
        };
        let node = &m.nodes[n as usize];
        k.prims |= node.prim;
        for x in node.pts.to_sorted() {
            if !seen.insert(x) {
                continue;
            }
            match &m.toks[x as usize] {
                TokKind::Top => k.top = true,
                // A closed function's parameter marker (decision 13): what
                // its callers pass is beside it; the marker only records
                // the uses for its contract (as for a receiver, `site_facts`).
                TokKind::Obj(..) if m.closed_marker(x) => {}
                // Any other marker stands for another unit's values with
                // nothing beside it (DECISIONS 119): it reads as ⊤.
                TokKind::Obj(..) if m.is_marker(x) => {
                    k.top = true;
                    k.prims |= prim::ALL;
                }
                TokKind::Obj(tm, _) if m.tmpls[*tm as usize].kind.is_fact_unit() => {
                    objs.push(m.tmpls[*tm as usize].display.clone())
                }
                TokKind::Func(_, _) | TokKind::Bound(_) | TokKind::BuiltinFn(_) => k.funcs += 1,
                _ => k.builtin_objs += 1,
            }
        }
    }
    objs.sort();
    objs.dedup();
    k.objs = objs;
    k
}

/// DEC220: an own-slot read depends on its receiver's objects. Another
/// birth sharing their layout may escape or be reconfigured independently.
/// Layout contracts and all chain/accessor obligations remain template-wide.
fn private_own_slot(m: &Model, tf: &TemplateFacts, t: Tok, key: &str, a: Atom) -> Option<u32> {
    if m.foreign.contains_key(&tf.id)
        || m.is_escaped(t)
        || m.hard.contains_key(&t)
        || layout_exit(m, tf.id, t).is_some()
        || m.objproto_accessor
        || tf.sabotaged
    {
        return None;
    }
    let tpl = &m.tmpls[tf.id as usize];
    if native_root(m, tf.id).is_some() {
        return None;
    }
    let star = m.atom_index.get(crate::STAR_KEY).copied();
    let computed =
        |t: Tok| star.is_some_and(|a| m.accessor_keys.get(&t).is_some_and(|ks| ks.contains(&a)));
    if star.is_some_and(|a| tpl.accessor_keys.contains(&a))
        || m.tmpl_toks(tf.id).into_iter().any(computed)
    {
        return None;
    }
    for p in chain_tokens(m, tf.id) {
        // A literal-shape prototype is a layout, not a runtime object
        // (DEC217(a)). Its fabricated constructor escape cannot let unknown
        // code change a private sibling's own slot. Its real ancestors and
        // every recorded accessor/HARD operation still have to be checked.
        let layout = matches!(m.toks[p as usize], TokKind::Proto(tm)
            if matches!(m.tmpls[tm as usize].kind,
                TmplKind::Class { literal_shape: true, .. }));
        if p == TOP
            || m.hard.contains_key(&p)
            || computed(p)
            || (!layout && !matches!(m.toks[p as usize], TokKind::ObjectProto) && m.is_escaped(p))
        {
            return None;
        }
    }
    tf.fields
        .iter()
        .find(|f| f.is(key, m.is_private_atom(a)) && f.definite && f.data_field)
        .and_then(|f| f.slot)
}

/// ACCSITE1 P1/P2: the verdict of a named store site `o.k = v` (ECMA-262
/// 13.15.2 PutValue, 10.1.9.2 OrdinarySet). Per receiver (a program class
/// instance, prefix-stable): an own definite writable data field at a slot
/// (step 2: the own data descriptor is written); else the one accessor the
/// chain ends at (`accessor_one`: the setter is called; no setter: strict
/// code throws); else a key absent from receiver and chain (`absent_key`):
/// the store adds an own key. One kind over all receivers.
#[allow(clippy::too_many_arguments)]
fn judge_store(
    m: &Model,
    by_id: &FxHashMap<TmplId, &TemplateFacts>,
    s: &crate::gen::ReadSite,
    key: &str,
    toks: &[Tok],
    prim: u16,
    strict: bool,
) -> (Vec<String>, bool, Verdict, bool, FxHashMap<FnIdx, String>) {
    let mut receivers: Vec<String> = Vec::new();
    let mut top = false;
    let mut fixed_shape = true;
    let mut why: Option<String> = None;
    let mut slots: Vec<u32> = Vec::new();
    let mut acc: Vec<Tok> = Vec::new();
    let (mut throws, mut adds) = (0usize, 0usize);
    // PROXY3: receivers that are modeled Proxy objects.
    let mut traps = 0usize;
    // R9STORE4 rule A: receivers where the store adds or overwrites an own
    // data property with no user code (`instance_sets`).
    let mut sets = 0usize;
    let private = m.is_private_atom(s.key);
    // R9BIRTH4: one known object (a class's prototype or constructor) as
    // the whole receiver set.
    if let ([t], 0) = (toks, prim) {
        if matches!(
            m.toks[*t as usize],
            TokKind::Proto(_) | TokKind::ClassObj(_)
        ) {
            let verdict = match known_object_store(m, *t, key, s.key) {
                Ok(()) => Verdict::KnownObjectStore,
                Err(w) => Verdict::No(format!("store: {w}")),
            };
            return (
                vec![m.tok_name(*t)],
                false,
                verdict,
                true,
                FxHashMap::default(),
            );
        }
    }
    for &t in toks {
        match &m.toks[t as usize] {
            TokKind::Top => {
                top = true;
                why.get_or_insert("store: receiver from unmodeled code (TOP)".into());
            }
            TokKind::Obj(..) if m.closed_marker(t) => {}
            TokKind::Obj(tm, _) if !m.is_marker(t) && by_id.contains_key(tm) => {
                let tf = by_id[tm];
                receivers.push(tf.display.clone());
                if m.tmpls[*tm as usize].per_evaluation && private {
                    why.get_or_insert("store: per class evaluation".into());
                    continue;
                }
                if !tf.prefix_stable {
                    // STORESTAB1 rule STORE-DEL: a layout that only
                    // value-free marks (deletes, named data definitions)
                    // took out of prefix stability claims no slot, but its
                    // [[Set]] of a key no definition made runs no user code
                    // (`value_free_sets`): rule A's arm, no slot.
                    if value_free_layout(m, *tm, tf)
                        && matches!(accessor_one(m, t, s.key, true), Ok(AccOne::Absent))
                        && value_free_sets(m, *tm, t, key, s.key)
                    {
                        sets += 1;
                        continue;
                    }
                    why.get_or_insert("store: receiver layout is not prefix-stable".into());
                    continue;
                }
                if !tf.fixed_layout {
                    fixed_shape = false;
                }
                let row = tf.fields.iter().find(|f| f.is(key, private));
                match row {
                    // A key a data descriptor defines (at birth, BD-A, or
                    // later, D2) may be non-writable: 10.1.9.2 step 2.a.
                    Some(f)
                        if f.data_field
                            && (m.birth_attrs.contains_key(&(*tm, s.key))
                                || m.defined_keys
                                    .get(tm)
                                    .is_some_and(|ks| ks.contains(&s.key))) =>
                    {
                        why.get_or_insert("store: a defined key (its attributes decide)".into());
                    }
                    Some(f) if f.data_field && f.definite && f.slot.is_some() => {
                        slots.push(f.slot.unwrap_or_default())
                    }
                    _ => match accessor_one(m, t, s.key, true) {
                        // R9STORE6: the setter is the FIRST holder for every
                        // instance only if none owns the key as data: a class
                        // field (DefineField, 7.3.33: a birth key), a birth
                        // descriptor or a later data definition (rule D2,
                        // `defined_keys`) makes an own property that 10.1.9.2
                        // step 1 finds first. `accessor_one`'s precondition.
                        Ok(AccOne::Fn(_)) if may_own_data_key(m, *tm, s.key) => {
                            why.get_or_insert("store: an instance may own the key".into());
                        }
                        Ok(AccOne::Fn(x)) => acc.push(x),
                        Ok(AccOne::GetterOnly) if strict => throws += 1,
                        Ok(AccOne::GetterOnly) => {
                            why.get_or_insert("store: getter-only accessor in sloppy code".into());
                        }
                        Ok(AccOne::Absent) if row.is_none() && absent_key(m, t, key, s.key) => {
                            adds += 1
                        }
                        Ok(AccOne::Absent) if instance_sets(m, t, key, s.key) => sets += 1,
                        Ok(AccOne::Absent) => {
                            why.get_or_insert("store: key not a definite birth field".into());
                        }
                        // R9STORE6 item 2: the first holder is a writable data
                        // property of a program prototype (a class method).
                        Err(_) if proto_data_sets(m, t, key, s.key) => sets += 1,
                        Err(w) => {
                            why.get_or_insert(format!("store: {w}"));
                        }
                    },
                }
            }
            // R9STORE6 item 3: `arr.length = n` onto an Array.
            _ if key == "length"
                && matches!(
                    s.access,
                    Access::Set {
                        uint_value: true,
                        ..
                    }
                )
                && array_length_sets(m, t, s.key) =>
            {
                receivers.push(m.tok_name(t));
                sets += 1;
            }
            // PROXY3: a modeled Proxy object: its `set` trap or the forward
            // (10.5.9; `Verdict::ProxyTrap`).
            TokKind::Proxy(_) => {
                receivers.push(m.tok_name(t));
                traps += 1;
            }
            // BIRTH1 rule GS: a program-owned key of the global object.
            _ if global_user_sets(m, t, key, s.key) => {
                receivers.push(m.tok_name(t));
                sets += 1;
            }
            // R9STORE5 (i): a builtin function value or an Array.
            _ if builtin_store_sets(m, t, key, s.key) => {
                receivers.push(m.tok_name(t));
                sets += 1;
            }
            _ => {
                receivers.push(m.tok_name(t));
                why.get_or_insert("store: receiver is not a program class instance".into());
            }
        }
    }
    let mut seen_r: FxHashSet<String> = FxHashSet::default();
    receivers.retain(|r| seen_r.insert(r.clone()));
    // R9STORE3 rule N: `undefined` / `null` beside object receivers. PutValue
    // (ECMA-262 6.2.5.6 step 3.a) takes ToObject of the base first: a nullish
    // base throws the TypeError (7.1.18) before any [[Set]], after the value
    // was evaluated (13.15.2); the objects store as their own verdict says.
    // So the store is the object arm's verdict plus its TypeError arm, the
    // read side's `nullish_arms` form; proven only when the object arm is a
    // proven slot store (codegen: the receiver test sends a nullish value to
    // the complete [[Set]], CLS D3). Any other primitive is not this rule.
    // R9STORE5 (ii): a Number, String, Boolean, BigInt or Symbol base in
    // strict code: [[Set]] on its wrapper with the primitive as Receiver
    // (6.2.5.6 step 3.a-c) returns false at 10.1.9.2 step 2.b (a data
    // property) or at step 3 (an accessor without a setter); PutValue throws
    // the TypeError (step 3.e). Only a setter runs code: the one builtin
    // setter on these chains is `Object.prototype.__proto__` (B.2.2.1.2),
    // refused with any program write onto a builtin prototype under the key
    // (`builtin_chain_plain`). A TypeError arm as rule N's.
    let prim_obj = prim & !(crate::model::prim::NULL | crate::model::prim::UNDEF);
    let prim_throws = prim_obj == 0 || (strict && builtin_chain_plain(m, key, s.key));
    let nullish_beside = prim != 0 && prim_throws && !toks.iter().all(|&t| m.closed_marker(t));
    // R9STORE4 rule T: only `undefined` / `null` reach the base (no object,
    // every token a closed marker): PutValue's ToObject (6.2.5.6 step 3.a,
    // 7.1.18) throws the TypeError after the value was evaluated (13.15.2),
    // on every run: `Verdict::Throws` (the caller demotes it when a source
    // left a value out). The emitted store stays the generic one.
    let only_nullish = prim != 0 && prim_throws && toks.iter().all(|&t| m.closed_marker(t));
    if prim != 0 && !nullish_beside && !only_nullish {
        why.get_or_insert("store: primitive receiver".into());
    }
    let mut targets = FxHashMap::default();
    let kinds = [
        !slots.is_empty(),
        !acc.is_empty(),
        throws > 0,
        adds > 0,
        sets > 0,
    ]
    .iter()
    .filter(|&&b| b)
    .count();
    let one_setter = {
        let mut a = acc.clone();
        a.sort_unstable();
        a.dedup();
        a.len() == 1
    };
    let verdict = match why {
        Some(w) => Verdict::No(w),
        // PROXY9 (owner 2026-11-17): beside `undefined` / `null` only, still
        // the trap verdict: PutValue's ToObject throws the TypeError there
        // (6.2.5.6 step 3.a, 7.1.18), the always-throws arm of rule T.
        None if traps > 0
            && traps == toks.len()
            && prim & !(crate::model::prim::NULL | crate::model::prim::UNDEF) == 0 =>
        {
            Verdict::ProxyTrap
        }
        None if traps > 0 => Verdict::No("store: Proxy beside other receivers".into()),
        None if only_nullish => {
            receivers.extend(prim_throw_arms(prim));
            Verdict::Throws
        }
        None if sets > 0 && acc.is_empty() && throws == 0 => Verdict::KnownObjectStore,
        None if kinds == 0 => Verdict::Dead,
        // R9STORE6 item 1 (CWN decision 2026-11-16: a per-kind store verdict
        // counts as proven): receivers whose chain ends at ONE known setter
        // (`accessor_one`: 10.1.9.2 step 3 / 7, Call(setter, Receiver, << V >>))
        // beside receivers whose store adds or sets an own data property
        // (rules A / R9STORE5, step 2.c-e). Every arm exact; no slot claim and
        // no setter claim (`targets` stays empty): codegen keeps the generic
        // store, which performs each arm's [[Set]].
        None if one_setter && throws == 0 && slots.is_empty() && (sets > 0 || adds > 0) => {
            Verdict::KnownObjectStore
        }
        None if kinds > 1 => Verdict::No("store: receivers mix store kinds".into()),
        None if !slots.is_empty() => {
            if slots.iter().all(|&x| x == slots[0]) {
                if receivers.len() == 1 {
                    Verdict::T0Mono
                } else {
                    Verdict::T0Set
                }
            } else {
                Verdict::No("store: slots differ across the receiver set".into())
            }
        }
        None if !acc.is_empty() => accessor_verdict(m, &mut acc, 0, &mut targets, true),
        None if throws > 0 => Verdict::Throws,
        None => Verdict::AddsKey,
    };
    let verdict = match verdict {
        // A slot store's receiver test sends only a nullish base to the
        // complete [[Set]] (rule N); another primitive arm composes with the
        // generic store a KnownObjectStore keeps. COVER3: a store proven to
        // call one setter takes the same receiver test (`undefined` / `null`
        // only): the nullish base goes to the complete [[Set]], whose
        // ToObject throws the TypeError after the value was evaluated
        // (6.2.5.6 step 3.a, 13.15.2); an object calls the setter.
        v @ (Verdict::T0Mono
        | Verdict::T0Set
        | Verdict::KnownObjectStore
        | Verdict::ProxyTrap
        | Verdict::AccessorSet)
            if nullish_beside && (prim_obj == 0 || matches!(v, Verdict::KnownObjectStore)) =>
        {
            receivers.extend(prim_throw_arms(prim));
            v
        }
        Verdict::No(w) => Verdict::No(w),
        _ if nullish_beside => Verdict::No("store: primitive receiver".into()),
        v => v,
    };
    // R9STORE1: a store the rules above leave undecided (an add, or a key
    // that is no definite birth field) onto ONE object literal allocation,
    // whose effect `literal_store` decides exactly. A slot store stays one.
    let verdict = match (verdict, toks, prim) {
        (Verdict::AddsKey | Verdict::No(_), [t], 0) if literal_store(m, *t, key, s.key).is_ok() => {
            Verdict::KnownObjectStore
        }
        (v, _, _) => v,
    };
    (receivers, top, verdict, fixed_shape, targets)
}

/// The TypeError arms of a store's primitive receivers, by kind.
fn prim_throw_arms(prim: u16) -> Vec<String> {
    use crate::model::prim::*;
    [
        (NUM, "number"),
        (STR, "string"),
        (TRUE | FALSE, "boolean"),
        (BIGINT, "bigint"),
        (SYMBOL, "symbol"),
        (UNDEF, "undefined"),
        (NULL, "null"),
    ]
    .iter()
    .filter(|(b, _)| prim & b != 0)
    .map(|(_, n)| format!("primitive:{n} (TypeError)"))
    .collect()
}

/// R9STORE5: no builtin prototype holds an accessor or a non-writable
/// property under `key` that the description does not list: no program
/// write or definition reaches a builtin prototype under it
/// (`builtin_protos_unwritten`, `object_proto_unwritten`), no unknown code
/// holds the realm, no interpreted code runs; not `__proto__` (the
/// `Object.prototype` accessor, B.2.2.1) and not a private name.
fn builtin_chain_plain(m: &Model, key: &str, a: Atom) -> bool {
    !m.unit_mode
        && !m.realm_held
        && !m.interp_runs
        && !m.is_private_atom(a)
        && key != "__proto__"
        && builtin_protos_unwritten(m, None, a).is_ok()
        && object_proto_unwritten(m, a)
}

/// R9STORE5 (i): a named store of `key` onto `t` adds or overwrites an own
/// data property with no user code: a builtin function value
/// (`builtins::builtin_value_sets`) or an Array (`exact_array`) under a key
/// that is no array index and not `length`: an Array's [[Set]] is
/// OrdinarySet and its [[DefineOwnProperty]] is OrdinaryDefineOwnProperty
/// for such a key (10.4.2.1 step 3; the chain `Array.prototype` /
/// `Object.prototype` has no setter for it, `builtin_chain_plain`), on an
/// array never HARD, escaped or relinked and with no own accessor.
fn builtin_store_sets(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    let array = || {
        exact_array(m, t)
            && key != "length"
            && !crate::builtins::members::is_index_name(key)
            && !m.is_escaped(t)
            && !m.hard.contains_key(&t)
            && !m.super_relink.contains(&t)
            && !m.accessors.contains_key(&(t, a))
            && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
    };
    builtin_chain_plain(m, key, a) && (crate::builtins::builtin_value_sets(m, t, a) || array())
}

/// BIRTH1 rule GS: a named store of `key` (atom `a`) onto the global
/// object `t` (`globalThis.k = v`, `g["k"] = v` with `g` the global object)
/// where `key` is a program-owned global (`global_user_key`: neither the
/// realm's `%Global%` declarations nor `Object.prototype` list it) adds or
/// overwrites an own data property and runs no user code. The global
/// object is an ordinary extensible object (ECMA-262 19, 9.1.1.4); 10.1.9.2
/// OrdinarySetWithOwnDescriptor: its own `key`, if any, is a writable data
/// property, since only program stores make it (the solver models each as
/// the global's field, `solve/store.rs`, while `native_written` is false:
/// no store into ⊤ and no unknown writer names the key; in whole-program
/// mode an escaped global records no any-key write, owner decision
/// 2026-11-18, closed world 11-14) and no accessor, definition, freeze,
/// seal or preventExtensions reaches it (`accessors`, `accessor_keys`,
/// `hard`); else the chain `%Object.prototype%` lacks the key
/// and no program write or definition reaches a builtin prototype under it
/// (`object_proto_unwritten`, `builtin_protos_unwritten`), so step 2.e
/// CreateDataProperty creates it. Not `__proto__`, not a private name, no
/// interpreted code, not unit mode (another unit's writes are unseen).
/// A key the realm declares counts when it is a writable data global the
/// runtime cannot call (`declared_data_global`, owner decision 2026-11-19).
fn global_user_sets(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    let star = m.atom_index.get(crate::STAR_KEY).copied();
    crate::builtins::global_object(m, t)
        && !m.unit_mode
        && !m.interp_runs
        && !m.is_private_atom(a)
        && key != "__proto__"
        && if crate::builtins::global_user_key(m, key) {
            !crate::builtins::native_written(m, t, a)
        } else {
            // A declared key has no R1 field (`builtin_field`): the
            // program's own [[Set]] is recorded as a plain data write onto
            // the global object, the value `global_value_written` keeps in
            // the global's field. Every other writer still counts there
            // (unknown code through ⊤ once the global object reached it, a
            // write under any key, an accessor, a given prototype, the
            // realm replaced); a definition or an integrity operation
            // makes the global object hard (below).
            crate::builtins::declared_data_global(m, t, key)
                && !crate::builtins::global_value_written(m, t, a)
        }
        && !m.hard.contains_key(&t)
        && !m.super_relink.contains(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys
            .get(&t)
            .is_none_or(|k| !k.iter().any(|&k| k == a || Some(k) == star))
        && object_proto_unwritten(m, a)
        && builtin_protos_unwritten(m, None, a).is_ok()
}

/// R9STORE6 item 3: `t.length = n`, `t` an Array exotic object
/// (`exact_array`), `n` a Number literal integer in 0 ..= 2^32 - 1
/// (`Access::Set::uint_value`). 10.1.9.2 OrdinarySet: `length` is an own
/// data property of every Array (10.4.2.2 ArrayCreate step 6), so step 2.d
/// calls the array's [[DefineOwnProperty]] (10.4.2.1 step 1) and
/// ArraySetLength (10.4.2.4): ToUint32(n) = ToNumber(n) (no RangeError, no
/// user code: a primitive); `length` stays writable and every element
/// configurable unless a definition or an integrity operation reaches the
/// array: `Object.defineProperty` / freeze / seal / preventExtensions mark
/// it HARD (E5 / E8), so step 17-19 deletes the elements >= n and sets the
/// length; nothing throws. Not escaped (unknown code could define), no own
/// accessor (none can exist on an Array's `length`).
fn array_length_sets(m: &Model, t: Tok, a: Atom) -> bool {
    exact_array(m, t)
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
}

/// R9STORE4 rule A (CWN decision 2026-11-16): a named store of `key`
/// (atom `a`) onto `t`, an instance of a prefix-stable program class (the
/// caller's row: no hard operation on any instance (E5 defineProperty, E8
/// freeze / seal / preventExtensions, E9 Proxy), no escape, no native
/// parent, no defined key) whose chain `accessor_one` found free of an
/// accessor or a data property under the key, adds or overwrites an own
/// data property of `t` and runs no user code: ECMA-262 10.1.9.2
/// OrdinarySetWithOwnDescriptor: an own `key` is a writable data property
/// (only a definition makes one otherwise, refused above) and is set in
/// place (step 2.c-d); else the chain, program prototypes only ending at
/// %Object.prototype% which lacks the key and which no program write or
/// definition reaches under it (`chain_absent`), holds no property of the
/// key, so step 2.e CreateDataProperty creates it on the extensible `t`.
/// Not relinked (`__proto__` store, B.2.2.1.2) and not a private name.
/// With a nullish receiver beside it (rule N) the generic store the
/// verdict keeps throws the TypeError of 6.2.5.6 step 3.a.
fn instance_sets(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(..))
        && !m.is_marker(t)
        && !m.is_private_atom(a)
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && !m.super_relink.contains(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
        && chain_absent(m, t, key, a, false)
}

/// STORESTAB1 rule STORE-DEL: the template `tm` is out of prefix stability
/// only through HARD marks that store no value (`Model::hard_unseeded`: a
/// delete, ECMA-262 13.5.1.2 / 10.1.10 OrdinaryDelete, removes one own key
/// or none; a named data definition, rule D1, defines its one key as data):
/// no escape, no chain problem, no accessor defined on a layout key, and
/// every HARD token of the template unseeded. Neither mark installs an
/// accessor, writes the [[Prototype]] or makes the object non-extensible.
fn value_free_layout(m: &Model, tm: TmplId, tf: &TemplateFacts) -> bool {
    let ts = m.tmpl_toks(tm);
    tf.escape.is_none()
        && tf.chain.is_none()
        && ts.iter().any(|t| m.hard.contains_key(t))
        && ts
            .iter()
            .all(|t| !m.hard.contains_key(t) || m.hard_unseeded.contains(t))
        && ts.iter().all(|&t| layout_exit(m, tm, t).is_none())
}

/// STORESTAB1 rule STORE-DEL: rule A ([`instance_sets`]) on a token of a
/// `value_free_layout` template. After any number of deletes and named data
/// definitions each key of `t` is an own data property or absent
/// (OWNABS1); one no definition made (`defined_keys`, `birth_attrs`) is
/// writable (only a definition makes it otherwise), so 10.1.9.2
/// OrdinarySetWithOwnDescriptor sets it in place (step 2.c-d) or, the chain
/// holding nothing under it (`chain_absent`), creates it on the extensible
/// `t` (step 2.e). No user code runs; no slot is claimed (a delete moves
/// later slots in the runtime's compacting lanes): codegen keeps the
/// generic store (`Verdict::KnownObjectStore`).
fn value_free_sets(m: &Model, tm: TmplId, t: Tok, key: &str, a: Atom) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(..))
        && !m.is_marker(t)
        && !m.is_private_atom(a)
        && !m.is_escaped(t)
        && m.writer_escape_why(t).is_none()
        && (!m.hard.contains_key(&t) || m.hard_unseeded.contains(&t))
        && !m.birth_attrs.contains_key(&(tm, a))
        && m.defined_keys.get(&tm).is_none_or(|ks| !ks.contains(&a))
        && !m.super_relink.contains(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
        && chain_absent(m, t, key, a, false)
}

/// R9STORE6 item 2: a named store of `key` (atom `a`) onto `t`, a program
/// class instance with the own conditions of [`instance_sets`], whose chain
/// holds the key as a DATA property of a program prototype (a class method:
/// DefineMethodProperty, ECMA-262 15.7.14 / 10.2.8, [[Writable]] true; or a
/// plain store onto the prototype). 10.1.9.2 OrdinarySetWithOwnDescriptor:
/// the walk (step 1.c, the parent's [[Set]]) stops at the first holder; its
/// descriptor is a writable data property (step 2.a passes: only a
/// definition makes one non-writable, and `Object.defineProperty` of a
/// member key marks the prototype HARD, solve/apply.rs ~915; freeze /
/// seal too), so step 2.c-e sets the Receiver's own writable data
/// property or creates it on the extensible `t`. No user code runs. Each
/// prototype on the way: a program prototype with no accessor and no
/// accessor definition under the key, no computed store, not HARD, not
/// escaped, not relinked; a branch that holds no data property reaches
/// %Object.prototype%, which lacks the key and which no program write
/// reaches under it (as `chain_absent`).
fn proto_data_sets(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    let own = matches!(m.toks[t as usize], TokKind::Obj(..))
        && !m.is_marker(t)
        && !m.is_private_atom(a)
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && !m.super_relink.contains(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a));
    let Some(&op) = m.tok_index.get(&TokKind::ObjectProto) else {
        return false;
    };
    if !own {
        return false;
    }
    let has = |n: Option<&NodeId>| {
        n.is_some_and(|&n| {
            let nd = &m.nodes[n as usize];
            nd.dropped || !nd.pts.is_empty() || nd.prim != 0
        })
    };
    let (mut held, mut ends) = (false, false);
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut todo = vec![t];
    while let Some(h) = todo.pop() {
        let Some(protos) = m.proto_node.get(&h).map(|&pn| &m.nodes[pn as usize]) else {
            return false;
        };
        if protos.prim != 0 || protos.dropped || protos.pts.is_empty() {
            return false;
        }
        for p in protos.pts.to_sorted() {
            if !seen.insert(p) {
                continue;
            }
            if p == op || m.collapsed_end(h, p) {
                ends = true;
                continue;
            }
            let plain = matches!(m.toks[p as usize], TokKind::Proto(_))
                && !m.hard.contains_key(&p)
                && !m.is_escaped(p)
                && !m.super_relink.contains(&p)
                && !m.accessors.contains_key(&(p, a))
                && m.accessor_keys.get(&p).is_none_or(|k| !k.contains(&a))
                && !has(m.field_any.get(&p));
            if !plain {
                return false;
            }
            if has(m.fields.get(&(p, a))) {
                held = true;
            } else {
                todo.push(p);
            }
        }
    }
    held && (!ends
        || (crate::builtins::object_proto_lacks(key)
            && builtin_protos_unwritten(m, None, a).is_ok()))
}

/// R9STORE1: may a named store of `key` (atom `a`) onto `t`, one object
/// literal allocation site (`TmplKind::Lit` or a literal-shape class),
/// be decided exactly as "adds or overwrites an own data property of the
/// object" (ECMA-262 13.15.2 PutValue, 10.1.9.2 OrdinarySet, 10.1.9.2
/// step 3.e CreateDataProperty / step 2.c the value of a writable own data
/// property)? The literal is born by OrdinaryObjectCreate(%Object.prototype%)
/// (13.2.5.5) with writable data properties (CreateDataPropertyOrThrow),
/// and its own accessors only from `get` / `set` entries. Own: no accessor
/// of the key and no accessor definition under it, no computed store onto
/// it (a computed `__proto__` [[Set]] relinks it, B.3.1), never HARD (no
/// freeze / seal / preventExtensions, defineProperty, delete, relink or
/// Proxy target: E5-E9), not escaped (no unknown code holds it) and no
/// marker. Chain: exactly %Object.prototype% (a `__proto__: x` entry sets
/// another), which lacks the key (`__proto__` included: refused) and which
/// no program write or definition reaches under it. Each run of the site
/// is one object; the verdict holds for every run, under any branch.
fn literal_store(m: &Model, t: Tok, key: &str, a: Atom) -> Result<(), String> {
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return Err("not an object literal".into());
    };
    let literal = match &m.tmpls[tm as usize].kind {
        TmplKind::Lit { enum_image, .. } => !enum_image,
        TmplKind::Class { literal_shape, .. } => *literal_shape,
        _ => false,
    };
    if !literal || m.is_marker(t) || m.closed_marker(t) {
        return Err("not an object literal".into());
    }
    if m.is_private_atom(a) {
        return Err("a private name".into());
    }
    if m.is_escaped(t) {
        return Err("a known object unknown code may hold".into());
    }
    if m.hard.contains_key(&t) || m.super_relink.contains(&t) {
        return Err("a known object with a hard operation".into());
    }
    if m.accessors.contains_key(&(t, a)) || m.accessor_keys.get(&t).is_some_and(|k| k.contains(&a))
    {
        return Err("an accessor of the key on the known object".into());
    }
    if m.field_any.get(&t).is_some_and(|&n| {
        let nd = &m.nodes[n as usize];
        nd.dropped || !nd.pts.is_empty() || nd.prim != 0
    }) {
        return Err("a computed store onto the object".into());
    }
    // The chain: %Object.prototype%, directly (a `Lit`) or through the
    // literal-shape class's own prototype object, the lowering's stand-in
    // for the literal's [[Prototype]] link: one the program never writes,
    // defines on, relinks or hands to unknown code.
    let Some(&op) = m.tok_index.get(&TokKind::ObjectProto) else {
        return Err("no %Object.prototype%".into());
    };
    let protos = |h: Tok| {
        m.proto_node.get(&h).and_then(|&pn| {
            let nd = &m.nodes[pn as usize];
            (nd.prim == 0 && !nd.dropped).then(|| nd.pts.to_sorted())
        })
    };
    let empty = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped && nd.pts.is_empty() && nd.prim == 0
        })
    };
    let chain_ok = match protos(t).as_deref() {
        Some([p]) if *p == op => true,
        Some([p]) => {
            m.toks[*p as usize] == TokKind::Proto(tm)
                && !m.is_marker(*p)
                && !m.is_escaped(*p)
                && !m.hard.contains_key(p)
                && !m.super_relink.contains(p)
                && empty(m.fields.get(&(*p, a)))
                && empty(m.field_any.get(p))
                && !m.accessors.contains_key(&(*p, a))
                && m.accessor_keys.get(p).is_none_or(|k| !k.contains(&a))
                && protos(*p).as_deref() == Some(&[op][..])
        }
        _ => false,
    };
    if !chain_ok {
        return Err("a prototype other than %Object.prototype%".into());
    }
    if !crate::builtins::object_proto_lacks(key) {
        return Err("the key is a builtin prototype member".into());
    }
    builtin_protos_unwritten(m, None, a)?;
    Ok(())
}

/// R9BIRTH4: may a named store of `key` (atom `a`) onto `t`, a class's
/// prototype object or class constructor, be decided exactly as "adds or
/// overwrites an own data property of `t`" (ECMA-262 10.1.9.2
/// OrdinarySetWithOwnDescriptor)? `t` is one object: its class is
/// evaluated once (`per_evaluation` classes mint one per evaluation).
/// Own: no accessor of the key (a class getter / setter, static or not);
/// an own data property of it is writable (methods and fields are created
/// writable, 10.2.8 / 7.3.6; only a definition makes one non-writable,
/// which marks the object HARD). A class constructor's own `prototype`,
/// `length` and `name` are non-writable (15.7.14, 10.2.9-10): they are
/// %Function.prototype% members by name, refused below. Chain: every
/// prototype a program class's prototype / constructor, with no accessor
/// of the key, not HARD, not escaped, not relinked, ending at
/// %Object.prototype% (a constructor: at %Function.prototype%, which
/// `ObjectProto` stands for too); the key is no member of the builtin
/// prototype the chain ends at (`__proto__`, Function's `caller` /
/// `arguments` accessors included), and no program write or definition
/// reaches a builtin prototype under it (`builtin_protos_unwritten`).
/// Extensible: `t` is never frozen, sealed or made non-extensible (E8),
/// defined on (E5, or an accessor key of a prototype), deleted from (E7),
/// relinked (E6) or a Proxy target (E9): any of those is HARD. Not
/// escaped: no unknown code holds it.
fn known_object_store(m: &Model, t: Tok, key: &str, a: Atom) -> Result<(), String> {
    let is_ctor = match m.toks[t as usize] {
        TokKind::ClassObj(tm) | TokKind::Proto(tm) => {
            if m.tmpls[tm as usize].per_evaluation {
                return Err("a class evaluated more than once".into());
            }
            matches!(m.toks[t as usize], TokKind::ClassObj(_))
        }
        _ => return Err("receiver is not a program class instance".into()),
    };
    if m.is_private_atom(a) {
        return Err("a private name".into());
    }
    let lacks = if is_ctor {
        crate::builtins::function_chain_lacks(key)
    } else {
        crate::builtins::object_proto_lacks(key)
    };
    if !lacks {
        return Err("the key is a builtin prototype member".into());
    }
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut todo = vec![t];
    let mut ends = false;
    while let Some(h) = todo.pop() {
        if !seen.insert(h) {
            continue;
        }
        if h != t && !matches!(m.toks[h as usize], TokKind::Proto(_) | TokKind::ClassObj(_)) {
            return Err("a prototype from unmodeled code".into());
        }
        if m.is_marker(h) || m.is_escaped(h) {
            return Err("a known object unknown code may hold".into());
        }
        if m.hard.contains_key(&h) || m.super_relink.contains(&h) {
            return Err("a known object with a hard operation".into());
        }
        // A definition onto a prototype under a key it holds no method of
        // is an accessor key there (`Cons::DefineKey`), as a getter is.
        if m.accessors.contains_key(&(h, a))
            || m.accessor_keys.get(&h).is_some_and(|k| k.contains(&a))
        {
            return Err("an accessor of the key on the known object or its chain".into());
        }
        let Some(&pn) = m.proto_node.get(&h) else {
            return Err("an unknown prototype chain".into());
        };
        let nd = &m.nodes[pn as usize];
        if nd.prim != 0 || nd.pts.is_empty() {
            return Err("a chain that may end at null".into());
        }
        for p in nd.pts.to_sorted() {
            if p == TOP {
                return Err("a prototype from unmodeled code".into());
            }
            if m.collapsed_end(h, p) {
                ends = true;
            } else {
                todo.push(p);
            }
        }
    }
    if !ends {
        return Err("a chain that may not end at a builtin prototype".into());
    }
    builtin_protos_unwritten(m, None, a)?;
    Ok(())
}
