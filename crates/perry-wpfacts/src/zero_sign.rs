//! −0 tolerance (`internals/representation.md` §3, PR D; owner decision
//! 2026-11-10).
//!
//! A Number node may be I32 when every value it holds is an integer in the
//! int32 range or `-0`, and no use of the node can observe the sign of a
//! zero. The interval rules (`range::eval_with`) give the operations that
//! may make `-0` (`0 * negative`, `-x`, `%` of a negative dividend) their
//! integer hull with the `-0` bit (`Iv::nz`) instead of ⊤. This module
//! decides, after the solve, whether that bit matters:
//!
//! - **Zero-sign demand** (`Node::zsign`) flows backwards, like int demand
//!   (`demand`), but fail-closed: it is seeded at every use that observes the
//!   sign of a zero and at every use nothing classifies, and it crosses every
//!   edge that delivers a value unchanged (copies, filters, guards, argument
//!   bindings, a run's result) and every integer rule whose result may itself
//!   be `-0`: an interval with the bit, or ⊤.
//! - **Seeds**: a use the generator did not classify (`Node::zs_use`, see
//!   `gen/zero_sign.rs`: a division, `**`, `+x`, a template literal, `throw`,
//!   a native's operand); an argument of a call whose callee is a native, an
//!   unknown or a bound function (`Model::with_native`, `zs_call_args`); a
//!   node whose uses the generator does not see (`Node::zs_known` clear: a
//!   builtin's temporary, a protocol read), when it holds Numbers; the
//!   operand of `%` (its dividend: the result has its sign), `Math.sign`,
//!   `Math.min`/`max`, a ToNumeric operand without an integer rule (`/`,
//!   `**`); every `Cons` not classified below; a field or element slot of an
//!   object that escapes, is hard, foreign, ⊤ or a marker (unknown code reads
//!   it); the elements of a spread argument array of an observing callee.
//! - **Absorbing uses** (no seed, no flow): `===`, `==`, relational compares,
//!   truthiness, index keys, bitwise operands, `Math.abs`, `Math.imul`,
//!   ToPrimitive, ToString / ToIntegerOrInfinity operands of the string
//!   methods (`string_methods`), a discarded value.
//!
//! Then every node whose interval has the bit either keeps the interval
//! without it (no zero-sign demand: `-0` and `0` are the same to every use)
//! or becomes ⊤ (some use may observe it). No exported interval carries the
//! bit, so every consumer of an interval keeps its meaning: an integer in
//! `[lo, hi]`, never an observable `-0`.
//!
//! `PERRY_FACTS_ZERO_SIGN=0`: the strict rules; nothing here runs.

use crate::model::{prim, Cons, Model, NodeId, Protocol, RangeOp, TokKind, NO_NODE, TOP};

/// Check mode (`Model::zs_record`), after the demand solve and before the
/// settle: the absorb claims (`Model::zs_absorbs`). A node with the `-0` bit
/// and no demand becomes tolerated; each of its pass-through integer rules
/// that `classify` let absorb its zero sign claims that the rule's result is
/// never `-0`, for every value of the operands, this node's `-0` included.
/// That claim is the one the tolerance rests on beyond JS semantics (the
/// other absorbing uses, compares, bitwise operators, `Math.abs`, observe
/// nothing by definition), and the one `zerosign-top` breaks; the check
/// build tests it where the operation runs (`zero_absorbs`, codegen
/// `verify_facts::zero_sign::absorb`).
fn record_absorbs(m: &mut Model) {
    let mut absorbs = std::collections::HashSet::new();
    let mut kinds = [0u32; 3];
    for (src, node) in m.nodes.iter().enumerate() {
        if !node.range.nz || node.zsign() {
            continue;
        }
        for c in node.cons.iter() {
            let Cons::Range { op, dst, right, .. } = *c else {
                continue;
            };
            let kind = match op {
                RangeOp::Clip(_) | RangeOp::Gate if right => continue,
                RangeOp::Add | RangeOp::Sub | RangeOp::Mul => 0,
                RangeOp::Step(_) => 1,
                RangeOp::Neg
                | RangeOp::Clip(_)
                | RangeOp::Gate
                | RangeOp::Integral
                | RangeOp::ToNumber => 2,
                _ => continue,
            };
            if matches!(
                classify(m, src as NodeId, c, &mut Ruled::default()),
                Use::Absorb
            ) && absorbs.insert((src as NodeId, dst))
            {
                kinds[kind] += 1;
            }
        }
    }
    m.zs_absorbs = absorbs;
    m.zs_absorb_kinds = kinds;
}

/// `Model::bind_done`'s tag of a completed argument binding (`bind_args`).
const BOUND: u32 = u32::MAX - 1;

/// PR D, demand half: int demand also flows through value filters, guards
/// and a summarized run's result (`demand::solve`). On with the tolerance;
/// `PERRY_FACTS_FILTER_DEMAND=0` measures the tolerance without it.
pub(crate) fn filter_demand() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_FILTER_DEMAND").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// What a constraint on node `n` does with the sign of a zero `n` holds.
enum Use {
    /// The sign cannot change what the constraint does.
    Absorb,
    /// The constraint observes it (or is not classified).
    Observe,
    /// The values reach `dst` unchanged: demand on `dst` is demand on `n`.
    To(NodeId),
    /// `n` is only the test of another node's value (a guard): `solve` takes
    /// the edge from the operand.
    Test,
}

/// The results an integer rule of one node makes (`Cons::Range`), read once
/// per node: a flags word of a large program has thousands of ToNumeric uses,
/// each asking for its own rule.
#[derive(Default)]
struct Ruled(Option<crate::pts::FxHashSet<NodeId>>);

impl Ruled {
    fn has(&mut self, m: &Model, n: NodeId, dst: NodeId) -> bool {
        let results = || {
            let cons = m.nodes[n as usize].cons.iter();
            cons.filter_map(|c| match c {
                Cons::Range { dst, .. } => Some(*dst),
                _ => None,
            })
            .collect()
        };
        self.0.get_or_insert_with(results).contains(&dst)
    }
}

/// What constraint `c` of node `n` does with the sign of a zero; `ruled`
/// belongs to `n`.
fn classify(m: &Model, n: NodeId, c: &Cons, ruled: &mut Ruled) -> Use {
    match *c {
        Cons::Range { op, dst, right, .. } => match op {
            // A loop test's bound: the clip passes the left operand's values.
            RangeOp::Clip(_) | RangeOp::Gate if right => Use::Absorb,
            // The result carries the operand's value; it differs for `-0`
            // only where the result may be `-0` itself. Only an integer
            // interval without the bit proves that it is not: the tolerant
            // rules (`range::eval_with`) set the bit from the operands'.
            // A ⊤ result is any Number, `-0` included (`x * 0.5`,
            // `x + 0.5`, a widened sum): its own uses decide.
            RangeOp::Add
            | RangeOp::Sub
            | RangeOp::Mul
            | RangeOp::Neg
            | RangeOp::Step(_)
            | RangeOp::Clip(_)
            | RangeOp::Gate
            | RangeOp::Integral
            | RangeOp::ToNumber => {
                let r = m.nodes[dst as usize].range;
                if r.nz || (r.is_top() && !m.zero_sign_top_sabotage) {
                    Use::To(dst)
                } else {
                    Use::Absorb
                }
            }
            // The dividend's sign is the result's; a zero divisor is NaN
            // either way.
            RangeOp::Mod if right => Use::Absorb,
            RangeOp::Min | RangeOp::Max if m.zero_sign_sabotage => Use::Absorb,
            RangeOp::Mod | RangeOp::Sign | RangeOp::Min | RangeOp::Max => Use::Observe,
            RangeOp::Abs
            | RangeOp::BitAnd
            | RangeOp::BitOr
            | RangeOp::BitXor
            | RangeOp::Shl
            | RangeOp::Shr
            | RangeOp::UShr
            | RangeOp::BitNot
            | RangeOp::Clz32
            | RangeOp::Imul
            | RangeOp::ULen
            | RangeOp::SClip(_) => Use::Absorb,
        },
        // A ToNumeric operand: its integer rule decides (above); without
        // one (`/`, `**`) the result depends on the sign.
        Cons::Arith { dst, .. } => {
            if m.zero_sign_sabotage || ruled.has(m, n, dst) {
                Use::Absorb
            } else {
                Use::Observe
            }
        }
        // `+`: a String operand concatenates (`"" + -0` is "0"); the
        // numeric part is a copy into the sum's Number half.
        Cons::Plus { num, .. } => Use::To(num),
        Cons::Guard { .. } => Use::Test,
        Cons::GreaterThan { .. } | Cons::IntegerEqual { .. } | Cons::PrimEqual { .. } | Cons::PrimNoneOf { .. } | Cons::TypeofValue { .. } | Cons::SameObject { .. } | Cons::ProxyArmTarget { .. } => Use::Absorb,
        Cons::DeclaredArm { dst, .. }
        | Cons::Defined { dst }
        | Cons::NotNullish { dst }
        | Cons::FieldTruthy { dst, .. }
        | Cons::Fulfil { dst }
        | Cons::IterSelf { dst }
        | Cons::Falsy { dst }
        | Cons::NotBuffer { dst, .. }
        | Cons::CallableValues { dst }
        | Cons::StackOverride { dst }
        | Cons::NotObjectProto { dst }
        | Cons::NotInstance { dst, .. }
        | Cons::MemberOf { dst, .. }
        | Cons::NotRegExp { dst }
        | Cons::ProtoObjects { dst }
        | Cons::NotNull { dst }
 | Cons::RecordEntry { dst, .. }
 | Cons::ArrayRecordEntry { dst }
 | Cons::SpreadOther { dst }
 | Cons::SpreadPosSrc { dst }
 | Cons::EventsPart { dst, .. }
 | Cons::SpreadForeign { dst, .. }
        | Cons::TypeIs { dst, .. }
        | Cons::Objects { dst }
        | Cons::TypeofObject { dst, .. }
        | Cons::Brand { dst, .. }
        | Cons::NotUndefined { dst } => Use::To(dst),
        Cons::RetInto { call, .. } | Cons::ArgInto { call, .. } => {
            let ret = m.calls[call as usize].ret;
            if ret == NO_NODE {
                Use::Absorb
            } else {
                Use::To(ret)
            }
        }
        Cons::Implicit { proto, .. } => match proto {
            // ToPrimitive of a Number is the Number; what it feeds is its
            // own use.
            Protocol::ToPrimitive => Use::Absorb,
            _ => Use::Observe,
        },
        // Keys (ToPropertyKey(-0) is "0"), lengths, tests, throw regions,
        // identity of objects: the sign of a Number changes none of them.
        Cons::IdxKey { .. }
        | Cons::IdxOwnKey { .. }
        | Cons::IdxKeyCall { .. }
        | Cons::AccessorKeyed { .. }
        | Cons::DefineAnyKey { .. }
        | Cons::StoreKeyed { .. }
        | Cons::StoreIndexed { .. }
        | Cons::DefineKeyed { .. }
        | Cons::DeleteKeyed { .. }
        | Cons::ElemUndef { .. }
        | Cons::LenIndex { .. }
        | Cons::RestLen { .. }
        | Cons::LenPermuted { .. }
        | Cons::CopyLen { .. }
        | Cons::ArrayLenArg { .. }
        | Cons::CaseMap { .. }
        | Cons::TextOp { .. }
        | Cons::ConsoleFormat { .. }
        | Cons::Raise { .. } | Cons::HandRaise { .. }
        | Cons::Identity { .. }
        | Cons::MapKeyed { .. }
        | Cons::Detached
        | Cons::WalkLive
        | Cons::HasProp { .. }
        | Cons::OwnProp { .. }
        | Cons::DeleteIdx { .. }
        | Cons::Meta { .. }
        | Cons::Hard { .. }
        | Cons::DeleteEnum { .. }
        | Cons::DeleteSym { .. }
        | Cons::TopIfTop { .. }
        | Cons::OwnTest { .. }
        | Cons::OwnGate { .. }
        // JSON-RT: `-0` serializes as `0` (25.5.2.2 step 9, Number::toString).
        | Cons::JsonCopy { .. } => Use::Absorb,
        // Constraints of objects: a store's value reaches its slot by an
        // edge (`Store`, `BirthField`, spreads, iteration, `Array.from`);
        // calling, constructing or defining on a Number throws or does
        // nothing with it.
        Cons::Store { .. }
        | Cons::RestSpread { .. }
        | Cons::BirthField { .. }
        | Cons::Spread { .. }
        | Cons::SpreadFrom { .. }
        | Cons::OwnComputedKey { .. }
        | Cons::OwnProtoKey { .. }
        | Cons::IterNext { .. }
        | Cons::FromArrayLike { .. }
        | Cons::IndexHole
        | Cons::IndexHoleIn { .. }
        | Cons::IndexKept
        | Cons::AddsKeys
        | Cons::Call { .. }
        | Cons::New { .. }
        | Cons::NewProgram { .. }
        | Cons::ReflectNew { .. }
        | Cons::ReflectNewTarget { .. }
        | Cons::NewNamed { .. }
        | Cons::CallArgs { .. }
        | Cons::BuiltinCallee
        | Cons::ProxyCallee { .. }
        | Cons::ThisTo { .. }
        | Cons::DeleteKey { .. }
        | Cons::DefineKey { .. }
        | Cons::DefineAll { .. }
        | Cons::DefineDesc { .. }
        | Cons::CreateProto { .. }
        | Cons::ChainUnion { .. }
        | Cons::ProtoGiven { .. }
        | Cons::ParentGiven { .. }
        | Cons::ProtoClosure { .. }
        | Cons::ProtoMethods { .. }
        | Cons::AnyAccessors { .. }
        | Cons::UnnamedSet { .. }
        | Cons::StoreTopProto { .. }
        | Cons::ChainSet { .. }
        | Cons::ChainRecv { .. }
        | Cons::FwdLoad { .. }
        | Cons::FwdStore { .. }
        | Cons::DefineOwn { .. }
        | Cons::SuperCtor { .. }
        | Cons::SuperCtorParent { .. }
        | Cons::Accessor { .. }
        | Cons::AccessorInstall { .. }
        | Cons::CaptureStack { .. }
        | Cons::AnnexBDefine { .. }
        | Cons::ProtoFrom { .. }
        | Cons::ProtoOf { .. }
        | Cons::ProtoValues { .. }
        | Cons::PlainKey { .. }
        | Cons::NewTargetHard { .. }
        | Cons::NativeParent { .. }
        | Cons::ShareBuffer { .. }
        | Cons::ConvBufferWatch { .. }
        | Cons::Captures { .. }
        | Cons::ObjTagProbe { .. }
        | Cons::StrReplace { .. }
        | Cons::StrSplit { .. }
        | Cons::StrIndex { .. }
        | Cons::StrSubstring { .. }
        | Cons::StrAt { .. }
        | Cons::ClassReplace { .. }
        | Cons::RegExpPattern { .. }
        | Cons::ViewedBuffer { .. }
        | Cons::HolderStep { .. }
        | Cons::VisitHolders { .. }
        | Cons::VisitStop { .. }
        | Cons::ForInBody { .. }
        | Cons::ForInKeys { .. }
        | Cons::EnumKeyStore { .. }
        | Cons::EnumKeyAny { .. }
        | Cons::DeleteEnumWhen { .. }
        // A key list reads no Number (rule EK).
        | Cons::OwnKeys { .. }
        | Cons::OwnNames { .. }
        | Cons::ClassBindingGet { .. }
        | Cons::ClassBindingSet { .. }
        | Cons::CjsPublish { .. } => Use::Absorb,
        // A property read or a method call on a Number runs its prototype's
        // code with the Number as `this` (`(-0).toLocaleString()` is "-0");
        // escapes, runtime stores, other units' contracts and a ⊤ result's
        // trigger hand the value to code the solve does not see.
        Cons::Load { .. } | Cons::ExportsLoad { .. }
        | Cons::ProtoKey { .. }
        | Cons::OwnValues { .. }
        | Cons::JsonOwn { .. }
        | Cons::MapEntryAt { .. }
        | Cons::OwnDescriptor { .. }
        | Cons::OwnDescs { .. }
        | Cons::Chain { .. }
        | Cons::EnumChain { .. }
        | Cons::EnumLoad { .. }
        | Cons::ForInAcc { .. }
        | Cons::DescriptorKey { .. }
        | Cons::ForInMeet { .. }
        | Cons::IdxLoad { .. }
        | Cons::IdxOwnLoad { .. }
        | Cons::MCall { .. }
        | Cons::IdxMCall { .. }
        | Cons::CallThis { .. }
        | Cons::NativeThis { .. }
        | Cons::ThisInst { .. }
        | Cons::ThisFrom { .. }
        | Cons::Super { .. }
        | Cons::SuperFrom { .. }
        | Cons::ReflectRecv { .. }
        | Cons::AnnexBLookup { .. }
        | Cons::HasInstance { .. }
        | Cons::BoundCall { .. }
        | Cons::Miss { .. }
        | Cons::TopSink { .. }
        | Cons::InterpRuns { .. }
        | Cons::RuntimeStore { .. }
        | Cons::HandOver { .. }
        | Cons::StoreOut { .. }
        | Cons::OwnOnly { .. }
        | Cons::CallerValue { .. }
        | Cons::ContractThis { .. }
        | Cons::OverrideThis { .. }
        | Cons::TopIfAny { .. }
        | Cons::RequireSpec { .. }
        | Cons::ImportSpec { .. } => Use::Observe,
    }
}

/// A slot of token `t` some code the solve does not see may read.
fn unseen_slot(m: &Model, t: crate::model::Tok) -> bool {
    if t == TOP || m.is_marker(t) || m.bare_marker(t) || m.is_escaped(t) || m.hard.contains_key(&t)
    {
        return true;
    }
    match m.toks[t as usize] {
        TokKind::Obj(tm, _) => m.foreign.contains_key(&tm),
        _ => false,
    }
}

/// The views of one Array's element storage (`Model::field_any`, what index
/// stores write; `num_fields`, what index reads read; `all_fields`, the
/// aggregate the element facts read, `bindings::tok_arr_rep`; the numeric
/// field): `f(a, b)` for each pair that must share zero-sign demand (and,
/// `demand::solve`, int demand). The views hold the same slots, so a reader
/// of one is a reader of the slot every other one describes; each pair is
/// given both ways.
pub(crate) fn slot_views(m: &Model, f: &mut dyn FnMut(NodeId, NodeId)) {
    let num_key = m
        .atoms
        .iter()
        .position(|a| a.as_str() == crate::model::NUM_KEY);
    for (&t, &all) in &m.all_fields {
        // An object's aggregate joins every named field; no fact reads it
        // as one slot (a field's facts read its own node).
        if !m.is_elem_array(t) {
            continue;
        }
        let mut views: Vec<NodeId> = Vec::new();
        views.extend(m.field_any.get(&t).copied());
        views.extend(m.num_fields.get(&t).copied());
        if let Some(a) = num_key {
            views.extend(m.fields.get(&(t, a as crate::model::Atom)).copied());
        }
        for v in views {
            f(all, v);
            f(v, all);
        }
    }
}

/// Every slot node of token `t` is sign-observed.
fn seed_slots(m: &Model, seed: &mut [bool], t: crate::model::Tok) {
    if let Some(&x) = m.all_fields.get(&t) {
        seed[x as usize] = true;
    }
    if let Some(&x) = m.num_fields.get(&t) {
        seed[x as usize] = true;
    }
    for a in m.field_keys.get(&t).into_iter().flatten() {
        if let Some(&x) = m.fields.get(&(t, *a)) {
            seed[x as usize] = true;
        }
    }
}

/// The probe `PERRY_FACTS_ZERO_SIGN_WHY=<text>`: for each element or field
/// slot of a template whose display contains `text` and has zero-sign
/// demand, the path from the slot to the use that observes the sign (each
/// node with its name, a `PERRY_FACTS_RELATIONS` name when the dump names
/// nodes) and why that use is a seed.
fn why_probe(
    m: &Model,
    text: &str,
    seed: &[bool],
    from: &[NodeId],
    copies: &crate::copies::Copies,
) {
    let name = |x: NodeId| {
        let nd = &m.nodes[x as usize];
        let own = format!(
            "{}[{}{}]",
            m.node_names.get(x as usize).map_or("?", |s| s.as_str()),
            if nd.zs_use() { "u" } else { "" },
            if nd.zs_known() { "k" } else { "" }
        );
        match copies.orig(x) {
            Some(o) => format!(
                "{own}={o}:{}",
                m.node_names.get(o as usize).map_or("?", |s| s.as_str())
            ),
            None => own.to_string(),
        }
    };
    let reason = |x: NodeId| {
        let nd = &m.nodes[x as usize];
        if nd.zs_use() {
            "a use the generator did not classify, or a native's argument"
        } else if !nd.zs_known() {
            "a node whose uses the generator does not see"
        } else {
            "a sign-observing constraint, or an unseen slot"
        }
    };
    let slots = m
        .all_fields
        .iter()
        .map(|(&t, &x)| (t, x))
        .chain(m.fields.iter().map(|(&(t, _), &x)| (t, x)));
    for (t, x) in slots {
        let TokKind::Obj(tm, _) = m.toks[t as usize] else {
            continue;
        };
        if !m.tmpls[tm as usize].display.contains(text) || !m.nodes[x as usize].zsign() {
            continue;
        }
        let mut path = vec![x];
        let mut cur = x;
        while !seed[cur as usize] && from[cur as usize] != NO_NODE && path.len() < 64 {
            cur = from[cur as usize];
            path.push(cur);
        }
        let steps: Vec<String> = path.iter().map(|&p| format!("{p}:{}", name(p))).collect();
        eprintln!(
            "# zero-sign why {}: {} <- {}",
            m.tmpls[tm as usize].display,
            steps.join(" <- "),
            reason(cur)
        );
    }
}

/// Solve zero-sign demand and settle every interval that carries the `-0`
/// bit (module doc). Returns how many Number nodes keep an interval by the
/// tolerance (dump and witness: `ProgramFacts::zero_sign_tolerated`).
///
/// Only a node whose interval has the bit asks for its demand (with `slots`,
/// the slots the representation probe and the trace print ask too), so the
/// search runs forward from those nodes over the uses their values reach,
/// and the demand comes back over the edges it met.
pub(crate) fn solve(m: &mut Model, copies: &crate::copies::Copies, slots: bool) -> u32 {
    if !m.zero_sign {
        return 0;
    }
    let n = m.nodes.len();
    // The nodes whose uses the solve sees without the generator naming them:
    // slots (their readers are loads, the views share demand), a function's parameters and result
    // (read by its body, delivered to its calls), a run's result, the
    // Number half of a `+`.
    let mut known: Vec<NodeId> = Vec::new();
    known.extend(m.fields.values().copied());
    known.extend(m.all_fields.values().copied());
    known.extend(m.num_fields.values().copied());
    known.extend(m.field_any.values().copied());
    for f in &m.funcs {
        known.extend(f.params.iter().copied());
        known.push(f.ret);
    }
    // The nodes with the bit, and the edges no node of their source lists:
    // a guard's test names the operand it delivers (`Use::Test`).
    let mut signed: Vec<NodeId> = Vec::new();
    let mut aside: Vec<(NodeId, NodeId)> = Vec::new();
    for (i, nd) in m.nodes.iter().enumerate() {
        if nd.param() || nd.result() {
            known.push(i as NodeId);
        }
        if nd.range.nz {
            signed.push(i as NodeId);
        }
        for c in nd.cons.iter() {
            match c {
                Cons::RetInto { .. } => known.push(i as NodeId),
                Cons::Plus { num, .. } => known.push(*num),
                Cons::Guard { from, dst, .. } => aside.push((*from, *dst)),
                _ => {}
            }
        }
    }
    for k in known {
        if k != NO_NODE {
            m.nodes[k as usize].set_zs_known(true);
        }
    }
    // A summarized function's instance copies the body's nodes: a copy's
    // uses are the body node's.
    copies.each(|o, c| {
        let (k, u) = (m.nodes[o as usize].zs_known(), m.nodes[o as usize].zs_use());
        let nd = &mut m.nodes[c as usize];
        nd.set_zs_known(nd.zs_known() | k);
        nd.set_zs_use(nd.zs_use() | u);
    });
    // Seeds: the slots unknown code reads here, a node's own uses as the
    // search meets it.
    let mut seed = vec![false; n];
    let trace = std::env::var("PERRY_FACTS_ZERO_SIGN_WHY").ok();
    let mut slot_toks: Vec<crate::model::Tok> = m
        .fields
        .keys()
        .map(|&(t, _)| t)
        .chain(m.all_fields.keys().copied())
        .chain(m.num_fields.keys().copied())
        .filter(|&t| unseen_slot(m, t))
        .collect();
    for &s in &m.zs_spread {
        slot_toks.extend(m.nodes[s as usize].pts.to_sorted());
    }
    slot_toks.sort_unstable();
    slot_toks.dedup();
    for t in slot_toks {
        seed_slots(m, &mut seed, t);
    }
    // A call binds its arguments to the callee's parameters.
    for &(call, t, tag) in &m.bind_done {
        if tag != BOUND {
            continue;
        }
        let TokKind::Func(func, _) = m.toks[t as usize] else {
            continue;
        };
        let params = &m.funcs[func as usize].params;
        for (&a, &p) in m.calls[call as usize].args.iter().zip(params) {
            if a != NO_NODE && p != NO_NODE {
                aside.push((a, p));
            }
        }
    }
    slot_views(m, &mut |s, d| aside.push((s, d)));
    aside.sort_unstable();
    let mut asked = signed.clone();
    if slots || trace.is_some() {
        asked.extend(m.fields.values().copied());
        asked.extend(m.all_fields.values().copied());
    }
    // Forward: the edges (use, node) the asked values take to their uses. A
    // seed decides its node; what lies behind it does not matter.
    let mut met = vec![false; n];
    let mut edges: Vec<(NodeId, NodeId)> = Vec::new();
    let mut work: Vec<NodeId> = Vec::new();
    let mut next: Vec<NodeId> = Vec::new();
    while let Some(src) = asked.pop() {
        if m.stopped() {
            return 0;
        }
        if std::mem::replace(&mut met[src as usize], true) {
            continue;
        }
        let nd = &m.nodes[src as usize];
        let mut seeded =
            seed[src as usize] || nd.zs_use() || (!nd.zs_known() && nd.prim & prim::NUM != 0);
        next.clear();
        if !seeded {
            let mut ruled = Ruled::default();
            for c in nd.cons.iter() {
                match classify(m, src, c, &mut ruled) {
                    // A guard's operand has the edge in `aside`.
                    Use::Absorb | Use::Test => {}
                    Use::Observe => {
                        seeded = true;
                        break;
                    }
                    Use::To(d) => next.push(d),
                }
            }
        }
        if seeded {
            seed[src as usize] = true;
            work.push(src);
            continue;
        }
        next.extend(&nd.succ);
        next.extend(copies.of(src));
        next.extend(copies.orig(src).filter(|&o| o != NO_NODE));
        let at = aside.partition_point(|&(s, _)| s < src);
        next.extend(aside[at..].iter().take_while(|e| e.0 == src).map(|e| e.1));
        for &d in &next {
            edges.push((d, src));
            if !met[d as usize] {
                asked.push(d);
            }
        }
    }
    // Backward from the seeds.
    edges.sort_unstable();
    for &s in &work {
        m.nodes[s as usize].set_zsign(true);
    }
    let mut from: Vec<NodeId> = if trace.is_some() {
        vec![NO_NODE; n]
    } else {
        Vec::new()
    };
    while let Some(d) = work.pop() {
        if m.stopped() {
            return 0;
        }
        let at = edges.partition_point(|&(x, _)| x < d);
        for &(_, s) in edges[at..].iter().take_while(|e| e.0 == d) {
            let node = &mut m.nodes[s as usize];
            if !node.zsign() {
                node.set_zsign(true);
                work.push(s);
                if let Some(x) = from.get_mut(s as usize) {
                    *x = d;
                }
            }
        }
    }
    if let Some(w) = trace {
        why_probe(m, &w, &seed, &from, copies);
    }
    if m.zs_record {
        record_absorbs(m);
    }
    // Settle: no interval leaves the solve with the bit.
    let mut tolerated = 0;
    for i in signed {
        let nd = &mut m.nodes[i as usize];
        if nd.zsign() {
            nd.range = crate::model::Iv::TOP;
        } else {
            nd.range = nd.range.strip();
            nd.set_zs_tol(true);
            tolerated += (nd.prim & prim::NUM != 0 && !nd.shared_relay()) as u32;
        }
    }
    tolerated
}
