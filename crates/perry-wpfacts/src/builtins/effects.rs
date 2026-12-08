//! A built-in that declares its effects where the runtime defines it
//! (`#[realm(Path, effects = { ... })]`, read through
//! `crate::native_effects::realm`) runs here: one interpreter of the
//! declaration, the same for every declared native. The solver keeps no
//! model per name for such a native; its declaration is the authority.
//!
//! A family's method dispatcher (`array_method`) asks `declared` for the
//! method its call resolved to, after the hand-written arms that are still
//! there: a declared native with no hand arm runs `run_native`. An
//! undeclared native, one declared `open`, or one whose declaration uses a
//! form this interpreter does not run keeps today's path.
//!
//! What each verb does to the graph (a slot is a set of value nodes):
//! - `reads(slot)`: [[Get]] of what the slot names. A slot under a field
//!   step (`field(this, length)`) is a load of that key: the getter under
//!   it, own or on the chain, runs with the slot's object as `this`. A bare
//!   slot or its elements: the solver's ordinary chain reach of the
//!   receiver, as the hand models had it.
//! - `coerce(slot, P)`: `Cons::Implicit { proto: P, region: self.thrown }` on the slot's node.
//! - `calls(callee, this, args)`: `cb_call` with the operands; its result
//!   node is `returned(N)` for the N-th declared call. A callee argument the
//!   call does not pass is no function: no call, nothing returned.
//! - `stores(src -> dst)`: the source values flow into the destination node
//!   (an edge; a spread argument's values are its elements, an
//!   argument's `elems` a load of any key on it).
//! - `stores(fresh)`: nothing beyond the fresh result.
//! - `returns(v)`: a primitive, the receiver token, a slot's values, a
//!   fresh object born at the call site (`site_tmpl`): an array holding its
//!   `elems`, or a built-in object of another prototype (its family is
//!   opaque: undescribed members and own values stay unknown), or the bound
//!   function `bound` makes (`bound_into_result`), or the array
//!   `species(this, args, elems)` makes: ArraySpeciesCreate on the
//!   receiver, a fresh array holding `elems` whose program species
//!   constructor is constructed with `args` and takes them too
//!   (`collections::species_from`, `Cons::NewProgram`).
//! - `field(slot, k)`: as a value, the [[Get]] of `k` on the slot (a
//!   `Cons::Load`, which runs the program's getters) wherever the slot is
//!   used; as a store destination, a store under `k` into the slot's
//!   objects.
//!
//! A constructor declared this way (`new Name(...)`, `declared_ctor`) runs
//! its declaration with no receiver: `result` is the object it returns.
//!
//! `callee` is the function value the call runs (`run_member`): a closure
//! native's captures are internal slots of that value. A closure native
//! whose declaration names `callee` is one value per object that holds it
//! (`Native::Member::holder`): a fresh object's own field of it gets its own
//! token, whose `islot(callee, self)` is that object, as the runtime
//! makes one closure per object capturing it (`fs.watch`'s `on`). Such a
//! declaration runs only on a call of the value (never by name, never as a
//! construct), and such a native is a value only as a fresh object's field.

use super::collections::cb_call_spread_in;
use super::*;
use crate::pts::FxHashMap;
use perry_hir::realm_manifest::{
    RealmCloneOf, RealmEffect, RealmEntry, RealmField, RealmFreshField, RealmFormatArgs, RealmKind, RealmOperand, RealmOwnValue, RealmPrim,
    RealmProtocol, RealmSlot, RealmSlotRoot, RealmSlotStep,
};
use std::borrow::Cow;
use std::sync::OnceLock;

/// The intrinsic prototype a family's methods are declared on, by its
/// realm path.
fn realm_proto(fam: Family) -> Option<&'static str> {
    match fam {
        Family::Array => Some("Array.prototype"),
        _ => None,
    }
}

type ByProto = FxHashMap<&'static str, FxHashMap<&'static str, &'static RealmEntry>>;
type ByName = FxHashMap<&'static str, &'static RealmEntry>;

/// The realm's declared natives by (owner path, key), its declared global
/// constructors by name, its `provider = bound_method` members whose
/// effects are declared at the function their dispatch arm calls
/// (`effects_body`), by name, and its declared global functions (`fetch`)
/// by name; once per process: the realm table is a static, this only
/// indexes it.
fn index() -> &'static (ByProto, ByName, ByName, ByName) {
    static INDEX: OnceLock<(ByProto, ByName, ByName, ByName)> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut by: ByProto = FxHashMap::default();
        let mut ctors = FxHashMap::default();
        let mut members = FxHashMap::default();
        let mut functions = FxHashMap::default();
        for e in crate::native_effects::realm() {
            if e.effects.is_empty() {
                continue;
            }
            if e.facts.contains("\"effects_body\"") {
                members.insert(e.name, e);
                continue;
            }
            match e.name.rsplit_once('.') {
                Some((owner, key)) => {
                    by.entry(owner).or_default().insert(key, e);
                }
                None if e.kind == RealmKind::Constructor => {
                    ctors.insert(e.name, e);
                }
                // A host function value no object holds (`%FsStatsPredicate%`,
                // the closure a body makes): a `native(..)` operand names it.
                // Never a global binding, whatever its kind: before the global functions.
                None if e.name.starts_with('%') && e.name.ends_with('%') => {
                    members.insert(e.name, e);
                }
                None if e.kind == RealmKind::Function => {
                    functions.insert(e.name, e);
                }
                None => {}
            }
        }
        (by, ctors, members, functions)
    })
}

/// The declaration of the bound_method member `name` (`node:fs.existsSync`)
/// whose effects the runtime declares at its body, in forms `run_native`
/// runs and without a receiver (a module member is called on its module
/// object, which no declaration of this form names).
pub(crate) fn declared_member(name: &str) -> Option<&'static RealmEntry> {
    let e = *index().2.get(name)?;
    (interpretable(e.effects) && !names_this(e.effects)).then_some(e)
}

/// The host function value a `native(path)` operand names: the realm's
/// function, method or constructor of that path (`node:fs.FileReadStream`,
/// the constructor `fs.ReadStream` and `fs.FileReadStream` hold), whether or
/// not the runtime declares what a call of it does. The operand
/// is the value, never a call: a call of it runs its declaration when it
/// has one (`declared_member`) and takes the undeclared native's path
/// otherwise, as every other reference to it does (`hostval_member`).
pub(crate) fn native_value(path: &str) -> Option<&'static RealmEntry> {
    use perry_hir::realm_manifest::RealmKind as K;
    // Looking up a function value does not execute its body. Its declaration
    // can itself read this value (a constructor reading its own statics).
    index().2.get(path).copied().or_else(|| {
        super::members::realm_entry(path)
            .filter(|e| matches!(e.kind, K::Function | K::Method | K::Constructor))
    })
}

/// The declaration of the bound_method constructor `name`
/// (`node:inspector.Session`) whose effects the runtime declares at its
/// body (`declared_member`): what `new` of it does, in forms `run_construct`
/// runs.
/// A constructor a host object holds (`Intl.Collator`, declared at its own
/// definition) is found by owner and key, as `declared_static`.
pub(crate) fn declared_construct(name: &str) -> Option<&'static RealmEntry> {
    declared_member(name)
        .or_else(|| {
            let (owner, key) = name.rsplit_once('.')?;
            declared_at(owner, key).filter(|e| !names_this(e.effects))
        })
        .filter(|e| e.kind == RealmKind::Constructor && !names_callee(e.effects))
}

/// The declaration `super(...)` into realm constructor `identity` runs
/// (`run_super_construct`): a module or host constructor's
/// (`declared_construct`), else the global constructor's (`declared_ctor`).
pub(crate) fn declared_super_construct(identity: &str) -> Option<&'static RealmEntry> {
    declared_construct(identity).or_else(|| declared_ctor(identity))
}

/// What `super(...)` into realm constructor `identity` defines on the
/// instance, by its declaration (`declared_super_construct`).
pub(crate) struct ConstructLayout {
    /// The own keys of its `returns(fresh(..))` results, in order.
    pub keys: Vec<&'static str>,
    /// Keys any declared result defines as accessors.
    pub accessors: Vec<&'static str>,
    /// Those every result defines (none when a result is not `fresh`).
    pub definite: Vec<&'static str>,
    /// The declaration hands the instance (`result`) to other code.
    pub leaks: bool,
}

pub(crate) fn construct_layout(identity: &str) -> Option<ConstructLayout> {
    let e = declared_super_construct(identity)?;
    let mut keys: Vec<&'static str> = Vec::new();
    let mut accessors = Vec::new();
    let mut definite: Option<Vec<&'static str>> = None;
    for fx in e.effects.iter() {
        let RealmEffect::Returns(o) = fx else {
            continue;
        };
        let (own, sure): (Vec<&'static str>, Vec<&'static str>) = match o {
            RealmOperand::Fresh {
                fields, optional, ..
            } => {
                for f in fields.iter() {
                    if matches!(f, RealmFreshField::Accessor { .. }) && !accessors.contains(&f.key()) {
                        accessors.push(f.key());
                    }
                }
                let own: Vec<_> = fields.iter().map(RealmFreshField::key).collect();
                let sure = own.iter().copied().filter(|k| !optional.iter().any(|o| o == k)).collect();
                (own, sure)
            }
            _ => (Vec::new(), Vec::new()),
        };
        for k in &own {
            if !keys.contains(k) {
                keys.push(k);
            }
        }
        definite = Some(match definite {
            None => sure,
            Some(d) => d.into_iter().filter(|k| sure.contains(k)).collect(),
        });
    }
    Some(ConstructLayout {
        keys,
        accessors,
        definite: definite.unwrap_or_default(),
        leaks: names_root(e.effects, RealmSlotRoot::Result),
    })
}

fn by_proto() -> &'static ByProto {
    &index().0
}

/// The declaration of the global constructor `name`, when the runtime
/// declares what `new name(...)` does, not `open`, in forms `run_construct`
/// runs (no receiver: a construct has none).
pub(crate) fn declared_ctor(name: &str) -> Option<&'static RealmEntry> {
    let e = *index().1.get(name)?;
    (interpretable(e.effects) && !names_this(e.effects) && !names_callee(e.effects)).then_some(e)
}

fn names_this(effects: &[RealmEffect]) -> bool {
    names_root(effects, RealmSlotRoot::This)
}

/// The one internal slot of a closure native's value (`islot(callee, self)`):
/// the object whose declaration installed it (`Native::Member::holder`).
const CALLEE_SELF: &str = "self";

/// Whether the declaration reads the function value it runs as (`callee`):
/// it runs only on a call of that value (`run_member`).
pub(crate) fn names_callee(effects: &[RealmEffect]) -> bool {
    names_root(effects, RealmSlotRoot::Callee)
}

/// Rule SINKBIRTH: the call operands a declaration's result object takes
/// its contents from: bit 0 the receiver (`this`), bit 1 + i argument i;
/// `u32::MAX` when they come from anything else (a callback's result, a
/// rest list, the callee), when another effect names the result (a
/// callback is handed it, a store writes it or into it), or for a
/// constructor (`super(...)`'s object is the caller's).
fn result_need(effects: &[RealmEffect], ctor: bool) -> u32 {
    const ALL: u32 = u32::MAX;
    if ctor || names_root(effects, RealmSlotRoot::Result) {
        return ALL;
    }
    fn slot(s: &RealmSlot) -> u32 {
        let base = match s.root {
            RealmSlotRoot::This => 1,
            RealmSlotRoot::Arg(i) if i < 31 => 1 << (1 + i),
            _ => ALL,
        };
        // The key argument selects the value even when the holder is constant.
        s.steps.iter().fold(base, |mask, step| match step {
            RealmSlotStep::FieldArg(i) if *i < 31 => mask | (1 << (1 + i)),
            RealmSlotStep::FieldArg(_) => ALL,
            _ => mask,
        })
    }
    fn operand(o: &RealmOperand) -> u32 {
        match o {
            RealmOperand::Integer(_)
            | RealmOperand::Prim(_)
            | RealmOperand::Str(_)
            | RealmOperand::Native(_)
            | RealmOperand::Namespace(_)
            | RealmOperand::Never => 0,
            RealmOperand::Slot(s) => slot(s),
            RealmOperand::Fresh {
                elems,
                fields,
                slots,
                ..
            } => elems
                .iter()
                .map(operand)
                .chain(fields.iter().filter_map(RealmFreshField::data).chain(slots.iter()).map(|f| operand(&f.value)))
                .fold(0, |a, b| a | b),
            RealmOperand::Promise { value, reject } => value
                .iter()
                .chain(reject.iter())
                .map(|v| operand(v))
                .fold(0, |a, b| a | b),
            RealmOperand::Species { of, args, elems, .. } => {
                slot(of)
                    | args
                        .iter()
                        .map(operand)
                        .chain(elems.iter().map(slot))
                        .fold(0, |a, b| a | b)
            }
            RealmOperand::Array { items: us, .. } | RealmOperand::Union(us) | RealmOperand::Or(us) => us.iter().map(operand).fold(0, |a, b| a | b),
            _ => ALL,
        }
    }
    effects
        .iter()
        .map(|e| match e {
            RealmEffect::Returns(o) => operand(o),
            _ => 0,
        })
        .fold(0, |a, b| a | b)
}

/// Rule R-LAZY-DST: whether a declaration's run can reach its call's result
/// node: a `returns` effect writes it, an operand naming `result` reads it.
/// Neither: the run leaves the result empty (`collections::member_call`).
fn declares_result(effects: &[RealmEffect]) -> bool {
    effects.iter().any(|e| matches!(e, RealmEffect::Returns(_)))
        || names_root(effects, RealmSlotRoot::Result)
}

fn names_root(effects: &[RealmEffect], root: RealmSlotRoot) -> bool {
    let slot = |s: &RealmSlot| {
        s.root == root || s.steps.iter().any(|st| {
            matches!(st, RealmSlotStep::FieldArg(i) if root == RealmSlotRoot::Arg(*i))
        })
    };
    effects
        .iter()
        .any(|e| effect_names(e, &slot, root == RealmSlotRoot::This))
}

/// Whether effect `e` names a slot `slot` takes; `this_tok`: whether
/// `bound` and `species(...)` (both made from the receiver token itself:
/// BoundFunctionCreate's target, ArraySpeciesCreate's constructor lookup)
/// count as naming one.
fn effect_names(e: &RealmEffect, slot: &dyn Fn(&RealmSlot) -> bool, this_tok: bool) -> bool {
    fn operand(o: &RealmOperand, slot: &dyn Fn(&RealmSlot) -> bool, this_tok: bool) -> bool {
        match o {
            RealmOperand::Integer(_) | RealmOperand::Prim(_) | RealmOperand::Str(_) => false,
            RealmOperand::Slot(s) => slot(s),
            RealmOperand::Fresh {
                elems,
                fields,
                slots,
                ..
            } => {
                elems.iter().any(|e| operand(e, slot, this_tok))
                    || fields
                        .iter().filter_map(RealmFreshField::data)
                        .chain(slots.iter())
                        .any(|f| operand(&f.value, slot, this_tok))
            }
            RealmOperand::Promise { value, reject } => value
                .iter()
                .chain(reject.iter())
                .any(|v| operand(v, slot, this_tok)),
            RealmOperand::Native(_) | RealmOperand::Namespace(_) => false,
            // A species slot names `this` (`interpretable`).
            RealmOperand::Species { of, args, elems, .. } => {
                this_tok
                    || slot(of)
                    || args.iter().any(|a| operand(a, slot, this_tok))
                    || elems.iter().any(slot)
            }
            RealmOperand::Array { items: us, .. } | RealmOperand::Union(us) | RealmOperand::Or(us) => us.iter().any(|u| operand(u, slot, this_tok)),
            // BoundFunctionCreate binds the receiver.
            RealmOperand::Bound => this_tok,
            RealmOperand::Json
            | RealmOperand::RuntimeError
            | RealmOperand::Unknown
            | RealmOperand::Never
            | RealmOperand::Clone(RealmCloneOf::Any(_)) => false,
            RealmOperand::Is { slot: s, .. }
            | RealmOperand::Spread(s)
            | RealmOperand::Clone(RealmCloneOf::Slot(s)) => {
                slot(s)
            }
            // The tag argument `arg` (HOSTSURF §1.4.4).
            RealmOperand::FreshByTag { arg, .. } => slot(&RealmSlot {
                root: RealmSlotRoot::Arg(*arg),
                steps: Cow::Borrowed(&[]),
            }),
            RealmOperand::Global => false,
            // The key argument.
            RealmOperand::Interned { .. } => slot(&RealmSlot {
                root: RealmSlotRoot::Arg(0),
                steps: Cow::Borrowed(&[]),
            }),
        }
    }
    let operand = |o: &RealmOperand| operand(o, slot, this_tok);
    match e {
        RealmEffect::Choose(block) => block.iter().any(|e| effect_names(e, slot, this_tok)),
        RealmEffect::Bind(o) | RealmEffect::Yield(o) => operand(o),
        RealmEffect::SameObject { left, right } | RealmEffect::StrictEqual { left, right } | RealmEffect::GreaterThan { left, right } => slot(left) || slot(right),
        RealmEffect::IsInteger { slot: s, .. } | RealmEffect::NumericStep { slot: s, .. } => slot(s),
        RealmEffect::When { effects, .. } => effects.iter().any(|e| effect_names(e, slot, this_tok)),
        RealmEffect::GetOnce(s) => slot(s),
        RealmEffect::Reads(ss) => ss.iter().any(slot),
        RealmEffect::UtilFormat(RealmFormatArgs::Rest(rest)) => slot(&RealmSlot {
            root: RealmSlotRoot::Rest(*rest),
            steps: Cow::Borrowed(&[]),
        }),
        RealmEffect::Coerce { slot: s, .. } => slot(s),
        RealmEffect::Calls { callee, this, args, .. } => {
            slot(callee) || operand(this) || args.iter().any(operand)
        }
        RealmEffect::Stores { src, dst, .. } => operand(src) || slot(dst),
        RealmEffect::SetsProto { obj, proto } => slot(obj) || slot(proto),
        RealmEffect::Escapes(s)
        | RealmEffect::AsyncResource(s)
        | RealmEffect::Identity(s)
        | RealmEffect::StoresBytes(s) => slot(s),
        RealmEffect::Returns(o) | RealmEffect::Throws(o) => operand(o),
        RealmEffect::StoresFresh | RealmEffect::Open => false,
    }
}

/// Set.prototype bodies read [[SetData]] directly. The collection model
/// keeps those entries in the Set token's element node, including additions
/// made by a reentrant callback.
fn set_data(s: &RealmSlot) -> bool {
    s.root == RealmSlotRoot::This
        && matches!(&*s.steps, [RealmSlotStep::Internal(k)] if k == "SetData")
}

/// F4: whether effect `e` depends on the receiver token itself, not only
/// on the values a receiver node holds: the receiver's elements
/// (`elems(this)`, rule W10-IDX: `Model::array_like_elems` /
/// `array_like_put` of the token), a store into the receiver that is no
/// keyed [[Set]] (it writes the Array: `arr_written`, `len_event`),
/// `returns(this)` (the call returns the token, `ret_tok`), and `bound` /
/// `species(this, ...)` (made from the token).
fn token_dependent(e: &RealmEffect) -> bool {
    let elems = |s: &RealmSlot| {
        set_data(s) || (s.root == RealmSlotRoot::This && matches!(s.steps.first(), Some(RealmSlotStep::Elems)))
    };
    fn returns_this(o: &RealmOperand) -> bool {
        match o {
            RealmOperand::Slot(s) => s.root == RealmSlotRoot::This && s.steps.is_empty(),
            RealmOperand::Union(us) | RealmOperand::Or(us) => us.iter().any(returns_this),
            _ => false,
        }
    }
    match e {
        RealmEffect::Choose(block) => block.iter().any(token_dependent),
        RealmEffect::When { effects, .. } => effects.iter().any(token_dependent),
        RealmEffect::Returns(o) if returns_this(o) => true,
        RealmEffect::Stores { dst, .. }
            if dst.root == RealmSlotRoot::This
                && !matches!(
                    dst.steps.last(),
                    Some(
                        RealmSlotStep::Field(_) | RealmSlotStep::FieldSymbol(_)
                            | RealmSlotStep::FieldArg(_)
                            | RealmSlotStep::Internal(_)
                            | RealmSlotStep::StrKey
                    )
                ) =>
        {
            true
        }
        e => effect_names(e, &elems, true),
    }
}

/// The declaration of the global function `name` (`fetch`), when the
/// runtime declares what a call of it does in forms `run_function` runs
/// (no receiver: a global function ignores `this`).
pub(crate) fn declared_function(name: &str) -> Option<&'static RealmEntry> {
    let e = *index().3.get(name)?;
    (interpretable(e.effects) && !names_this(e.effects) && !names_callee(e.effects)).then_some(e)
}

/// The declaration of the constructor static `identity`
/// (`AbortSignal.any`), when the runtime declares what a call of it does
/// without naming `this`, in forms `run_function` runs.
pub(crate) fn declared_static(identity: &str) -> Option<&'static RealmEntry> {
    let (owner, key) = identity.rsplit_once('.')?;
    if owner.ends_with(".prototype") || key.starts_with('<') {
        return None;
    }
    declared_at(owner, key).filter(|e| !names_this(e.effects) && !names_callee(e.effects))
}

/// The declaration of prototype method `identity`
/// (`Performance.prototype.now`) when the runtime declares what a call
/// does without naming `this`: what the call does to its arguments and
/// result, whatever the receiver (a receiver of another brand throws
/// before any of it: the declaration is a superset).
pub(crate) fn declared_proto_method(identity: &str) -> Option<&'static RealmEntry> {
    if let Some(e) = accessor_effects(identity) {
        return (!names_this(e.effects)).then_some(e);
    }
    let (owner, key) = identity.rsplit_once('.')?;
    if !owner.ends_with(".prototype") || key.starts_with('<') {
        return None;
    }
    declared_at(owner, key).filter(|e| !names_this(e.effects))
}

/// The declaration of prototype method `identity`
/// (`EventTarget.prototype.addEventListener`) when the runtime declares
/// what a call does to its receiver as well (`this`): it runs per receiver
/// token (`Model::declared_proto_call`). A receiver of another brand
/// throws before any of it (the declaration is a superset).
pub(crate) fn declared_receiver_method(identity: &str) -> Option<&'static RealmEntry> {
    if let Some(e) = accessor_effects(identity) {
        return names_this(e.effects).then_some(e);
    }
    if let Some(&entry) = index().2.get(identity) {
        return (interpretable(entry.effects) && names_this(entry.effects) && !names_callee(entry.effects)).then_some(entry);
    }
    let (owner, key) = identity.rsplit_once('.')?;
    if key.starts_with('<') {
        return None;
    }
    declared_at(owner, key).filter(|e| names_this(e.effects))
}

/// A bound module member whose declaration uses the actual call receiver.
pub(crate) fn declared_member_receiver(identity: &str) -> bool {
    index().2.contains_key(identity) && declared_receiver_method(identity).is_some()
}

/// A function of a module or constructor (not of a prototype) whose
/// declaration names `this` (`node:events.init`, node's
/// `EventEmitter.init`, which gives its receiver its own `_events`): its
/// body uses the call's receiver, so it runs per receiver token
/// (`Model::declared_proto_call`), as a bound module member's does
/// (`declared_member_receiver`), never as a namespace member that ignores it.
pub(crate) fn declared_static_receiver(identity: &str) -> bool {
    identity
        .rsplit_once('.')
        .is_some_and(|(owner, key)| !owner.ends_with(".prototype") && !key.starts_with('<'))
        && declared_receiver_method(identity).is_some()
}

/// A normal constructor body that initializes the receiver allocated by new.
pub(crate) fn declared_initializer(identity: &str) -> Option<&'static RealmEntry> {
    let entry = declared_receiver_method(identity)?;
    if entry.kind != RealmKind::Constructor {
        return None;
    }
    // Manifest validation confines returns to the outer block. Require the
    // declaration to specify what ordinary construction discards.
    let mut returns = entry.effects.iter().filter_map(|effect| match effect {
        RealmEffect::Returns(value) => Some(value),
        _ => None,
    });
    let Some(RealmOperand::Prim(kinds)) = returns.next() else {
        return None;
    };
    (kinds.as_ref() == [RealmPrim::Undefined] && returns.next().is_none()).then_some(entry)
}

pub(crate) fn run_initializer(m: &mut Model, entry: &'static RealmEntry, call: CallId, inst: Tok) {
    run_some(m, entry, Some(inst), None, None, call, None, &|e| !matches!(e, RealmEffect::Returns(_)));
}

/// The declaration of getter `key` of `proto` (`AbortController.prototype`,
/// `signal`), when the runtime declares what a call of it does in forms
/// `run_native` runs: a load of the key reads the getter's declared result
/// (`getter_load`), never the getter function.
pub(super) fn declared_getter(proto: &str, key: &str) -> Option<&'static RealmEntry> {
    declared_at(&format!("{proto}.{key}"), "<get>")
}

/// Extracted accessors retain their realm identity, including symbol keys
/// whose declaration uses bracket notation.
fn accessor_effects(identity: &str) -> Option<&'static RealmEntry> {
    let (owner, key) = identity.rsplit_once('.')?;
    if !matches!(key, "<get>" | "<set>") {
        return None;
    }
    declared_at(owner, key).filter(|e| matches!(e.kind, RealmKind::Getter | RealmKind::Setter))
}

pub(crate) fn declared_proto_getter(identity: &str) -> Option<&'static RealmEntry> {
    accessor_effects(identity).filter(|e| e.kind == RealmKind::Getter && !names_this(e.effects))
}

/// `PERRY_FACTS_DECLARED_GETTER_RESULTS=0`: a load of an accessor whose
/// getter the runtime declares, on a builtin object whose realm holder
/// locks it (a RegExp's `flags`), reads an unknown value as before
/// (`loads::bobj_declared_getter`); a declared object's own prototype
/// (`AbortController.prototype`) keeps its declared results.
pub(super) fn declared_getter_results() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_DECLARED_GETTER_RESULTS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// `dst` ⊇ what getter `e` (`declared_getter`) of key `a` returns on
/// receiver `t`: its declaration runs as a member call's does (`run_native`,
/// one evaluator of declared results), in the one getter call on `t`
/// (`collections::accessor_call`); a `fresh` result is born at that call.
///
/// An `open` getter (HOSTSURF §2.5) is unknown code, never interpreted:
/// the load reads the ⊤ seed that names it (`host::effects::unknown`),
/// whether or not `PERRY_FACTS_STOP_ON_TOP` stops there. The realm chain
/// finds it as a getter (a load of its key runs it), so every load path
/// meets it here.
pub(crate) fn getter_load(m: &mut Model, e: &'static RealmEntry, t: Tok, a: Atom, dst: NodeId) {
    if declares_open(e.effects) {
        return crate::host::effects::unknown(m, dst, e.name);
    }
    let (call, made) = super::collections::accessor_call(m, t, a, e, 0, declares_result(e.effects));
    if made {
        run_native(m, e, t, call);
    }
    let ret = m.calls[call as usize].ret;
    m.edge(ret, dst);
}

/// The declaration is `open`: unknown code does what a call of it does.
pub(crate) fn declares_open(effects: &[RealmEffect]) -> bool {
    effects.iter().any(|e| matches!(e, RealmEffect::Open))
}

/// `src` stored through declared setter `e` of key `a` on receiver `t`
/// (ECMA-262 10.1.9.2 step 7: Call(setter, Receiver, « V »)).
pub(crate) fn setter_run(m: &mut Model, e: &'static RealmEntry, t: Tok, a: Atom, src: NodeId) {
    let (call, made) = super::collections::accessor_call(m, t, a, e, 1, declares_result(e.effects));
    if made {
        run_native(m, e, t, call);
    }
    let arg = m.calls[call as usize].args[0];
    m.edge(src, arg);
}

/// The declaration of setter `key` of `proto` (`AbortSignal.prototype`,
/// `onabort`), when it only keeps its argument in a slot of its receiver
/// (an event handler's internal slot): a store through it writes that slot
/// directly (`setter_store`), no call runs.
pub(super) fn declared_setter(proto: &str, key: &str) -> Option<&'static RealmEntry> {
    let e = declared_at(&format!("{proto}.{key}"), "<set>")?;
    e.effects
        .iter()
        .all(|f| match f {
            RealmEffect::Stores { src: RealmOperand::Slot(src), dst, .. } => {
                src.root == RealmSlotRoot::Arg(0)
                    && src.steps.is_empty()
                    && dst.root == RealmSlotRoot::This
                    && !dst.steps.is_empty()
                    && dst.steps.iter().all(|st| {
                        matches!(st, RealmSlotStep::Field(_) | RealmSlotStep::FieldSymbol(_) | RealmSlotStep::Internal(_))
                    })
            }
            RealmEffect::Returns(RealmOperand::Prim(_)) => true,
            _ => false,
        })
        .then_some(e)
}

/// What setter `e` (`declared_setter`) keeps of `src` on receiver `t`.
pub(super) fn setter_store(m: &mut Model, e: &'static RealmEntry, t: Tok, src: NodeId) {
    for f in e.effects.iter() {
        let RealmEffect::Stores { dst, interface, .. } = f else {
            continue;
        };
        let [inner @ .., last] = &*dst.steps else {
            unreachable!("declared_setter() takes receiver slots only")
        };
        // An interface-typed value keeps its platform objects only.
        let src = match interface {
            Some(i) => crate::host::effects::is(m, src, i),
            None => src,
        };
        let mut at = m.node_l("native-set-this");
        m.add_tok(at, t);
        for st in inner {
            let key = step_key(m, st);
            let next = m.node_l("native-set");
            m.cons(at, Cons::Load { key, dst: next, region: m.thrown });
            at = next;
        }
        let key = step_key(m, last);
        let site = m.anon_store_site();
        m.cons(
            at,
            Cons::Store {
                key,
                src,
                site,
                region: m.thrown,
            },
        );
    }
}

/// The declaration of `fam`'s prototype method `name`, when the runtime
/// declares its effects, not `open`, in forms `run_native` runs.
pub(super) fn declared(fam: Family, name: &str) -> Option<&'static RealmEntry> {
    declared_at(realm_proto(fam)?, name)
}

/// The declaration of the native `owner.name` (`Function.prototype.bind`),
/// when the runtime declares its effects in forms `run_native` runs.
pub(super) fn declared_at(owner: &str, name: &str) -> Option<&'static RealmEntry> {
    let e = match by_proto().get(owner).and_then(|o| o.get(name)) {
        Some(e) => *e,
        // A provider's member (HOSTSURF §2.1): its entry `owner.name`.
        None => crate::host::current()?.entry(&format!("{owner}.{name}"))?,
    };
    (interpretable(e.effects) && !names_callee(e.effects)).then_some(e)
}

/// Every effect is one `run_native` runs: not `open`, fresh objects only
/// `Array.prototype` arrays (or another prototype's object with no
/// elements), `bound` and species construction (of the receiver) only as
/// the result, slots: `elems` and `field` steps over the receiver or one
/// argument (`field(field(arg(0), pathname), length)`), or `field` /
/// `islot` steps over the result (`field(islot(result, listeners), handleEvent)`).
pub(crate) fn interpretable(effects: &[RealmEffect]) -> bool {
    fn slot(s: &RealmSlot) -> bool {
        // A provider pool (HOSTSURF §1.4.1): the pool's node, under the
        // compile's host table.
        // Or the runtime realm's own pool (`node:<module>:<what>`).
        if let RealmSlotRoot::Native(p) = s.root {
            return native_value(p.0).is_some();
        }
        if let RealmSlotRoot::Pool(p) = s.root {
            return s.steps.is_empty()
                && (crate::host::current().is_some()
                    || perry_hir::realm_manifest::runtime_pool(p.0));
        }
        matches!(
            (s.root, &s.steps[..]),
            (_, [])
                | (
                    RealmSlotRoot::This | RealmSlotRoot::Arg(_) | RealmSlotRoot::Callee | RealmSlotRoot::Returned(_) | RealmSlotRoot::Local(_),
                    [_, ..]
                )
        ) || (s.root == RealmSlotRoot::Result
            && s.steps
                .iter()
                .all(|st| matches!(st, RealmSlotStep::Field(_) | RealmSlotStep::FieldSymbol(_) | RealmSlotStep::FieldArg(_) | RealmSlotStep::Internal(_))))
    }
    fn operand(o: &RealmOperand) -> bool {
        operand_in(o, false)
    }
    // `field`: the value of a fresh object's own data field, where a
    // closure native that reads its captures (`callee`) is installed.
    fn operand_in(o: &RealmOperand, field: bool) -> bool {
        match o {
            RealmOperand::Integer(_) | RealmOperand::Prim(_) | RealmOperand::Str(_) => true,
            RealmOperand::Slot(s) => slot(s),
            // An array of its elements, an ordinary object of its own data
            // fields, or another prototype's object with neither.
            // Any of them may carry internal slots.
            RealmOperand::Fresh {
                proto,
                elems,
                fields,
                slots,
                ..
            } => {
                (match (&proto[..], elems.is_empty(), fields.is_empty()) {
                    (_, true, true) => true,
                    ("Array.prototype" | "perry-realm:Array.prototype" | "Set.prototype" | "perry-realm:Set.prototype", _, true) => elems.iter().all(operand),
                    ("Array.prototype" | "perry-realm:Array.prototype", _, false) => false,
                    // An ordinary object, or another prototype's object
                    // with own data fields (a PerformanceMark's `name`,
                    // `entryType`, `startTime`, `duration`).
                    (_, true, false) => fields.iter().all(|f| match f {
                        RealmFreshField::Data(f) => operand_in(&f.value, true),
                        RealmFreshField::Accessor { accessor, .. } => accessor.get.iter().chain(&accessor.set)
                            .all(|p| native_value(p).is_some()),
                    }),
                    _ => false,
                }) && slots.iter().all(|f| operand(&f.value))
            }
            RealmOperand::Promise { value, reject } => {
                value.iter().chain(reject.iter()).all(operand)
            }
            // A host function value whose own declaration runs.
            RealmOperand::Native(path) => {
                native_value(path).is_some_and(|e| field || !names_callee(e.effects))
                    || crate::host::effects::is_birth(path)
            }
            // The realm's one namespace object of that path.
            RealmOperand::Namespace(path) => super::members::realm_entry(path)
                .is_some_and(|d| d.kind == perry_hir::realm_manifest::RealmKind::Namespace),
            RealmOperand::Species { .. } | RealmOperand::Bound => false,
            // The object kept for the key: its fields as a fresh object's.
            RealmOperand::Interned { fields, .. } => {
                fields.iter().all(|f| operand_in(&f.value, true))
            }
            RealmOperand::Array { items, .. } => items.iter().all(operand),
            RealmOperand::Union(us) | RealmOperand::Or(us) => us.iter().all(|u| operand_in(u, field)),
            RealmOperand::Json | RealmOperand::Unknown | RealmOperand::Clone(RealmCloneOf::Any(_)) => true,
            // The one runtime Error token: an object of its own template.
            RealmOperand::RuntimeError => true,
            // No value at all: a whole result only (the manifest's check).
            RealmOperand::Never => true,
            // Host-surface forms (HOSTSURF §1.4, `host::effects`); a spread
            // is a calls argument only (the manifest's check).
            RealmOperand::Is { slot: s, .. } | RealmOperand::Spread(s) => slot(s),
            // A message clone: fresh copies of the slot's values.
            RealmOperand::Clone(RealmCloneOf::Slot(s)) => slot(s),
            RealmOperand::FreshByTag { .. } | RealmOperand::Global => true,
        }
    }
    !effects.is_empty()
        && effects.iter().all(|e| match e {
            RealmEffect::Choose(block) => interpretable(block),
            RealmEffect::Bind(o) | RealmEffect::Yield(o) => operand(o),
            RealmEffect::SameObject { left, right } | RealmEffect::StrictEqual { left, right } | RealmEffect::GreaterThan { left, right } => slot(left) && slot(right),
            RealmEffect::IsInteger { slot: s, .. } | RealmEffect::NumericStep { slot: s, .. } => slot(s),
            RealmEffect::When { effects, .. } => interpretable(effects),
            RealmEffect::GetOnce(s) => slot(s),
            RealmEffect::Reads(ss) => ss.iter().all(slot),
            RealmEffect::Coerce { slot: s, .. } => slot(s),
            RealmEffect::Calls { callee, this, args, .. } => {
                slot(callee) && operand(this) && args.iter().all(operand)
            }
            RealmEffect::Stores { src, dst, .. } => operand(src) && slot(dst),
            RealmEffect::SetsProto { obj, proto } => slot(obj) && slot(proto),
            RealmEffect::UtilFormat(_) | RealmEffect::StoresFresh => true,
            // Bytes into a byte view's backing store: no value flows.
            RealmEffect::StoresBytes(s) => slot(s),
            // An observation of the slot's values: no flow to model.
            RealmEffect::Identity(_) => true,
            RealmEffect::Escapes(s) => slot(s),
            RealmEffect::AsyncResource(s) => slot(s),
            RealmEffect::Returns(RealmOperand::Bound) => true,
            RealmEffect::Returns(RealmOperand::Species { of, args, elems, .. }) => {
                of.root == RealmSlotRoot::This
                    && of.steps.is_empty()
                    && args.iter().all(operand)
                    && elems.iter().all(slot)
            }
            RealmEffect::Returns(o) | RealmEffect::Throws(o) => operand(o),
            RealmEffect::Open => false,
        })
}

fn prim_bits(ps: &[RealmPrim]) -> u16 {
    ps.iter().fold(0, |b, p| {
        b | match p {
            RealmPrim::Undefined => prim::UNDEF,
            RealmPrim::Null => prim::NULL,
            RealmPrim::Bool => prim::BOOL,
            RealmPrim::True => prim::TRUE,
            RealmPrim::False => prim::FALSE,
            RealmPrim::Num => prim::NUM,
            RealmPrim::Str => prim::STR,
            RealmPrim::Bigint => prim::BIGINT,
            RealmPrim::Symbol => prim::SYMBOL,
        }
    })
}

fn protocol(p: RealmProtocol) -> Protocol {
    match p {
        RealmProtocol::ToPrimitive => Protocol::ToPrimitive,
        RealmProtocol::Iterate => Protocol::Iterate,
        RealmProtocol::IterNext => Protocol::IterNext,
        RealmProtocol::IterResult => Protocol::IterResult,
        RealmProtocol::AsyncIterate => Protocol::AsyncIterate,
        RealmProtocol::Json => Protocol::Json,
        RealmProtocol::HasInstance => Protocol::HasInstance,
        RealmProtocol::OwnKeys => Protocol::OwnKeys,
        RealmProtocol::ShallowInspect => Protocol::ShallowInspect,
        RealmProtocol::Clone => Protocol::Clone,
    }
}

/// Where a slot's values are: value nodes, and nodes whose elements are
/// the values (an argument under `elems`: a load of any key reads them).
#[derive(Default)]
struct Vals {
    nodes: Vec<NodeId>,
    spread: Vec<NodeId>,
}

/// One run of a declaration: native `entry` called with receiver token `t`
/// (`None`: a construct, which has no receiver).
#[derive(Clone, Debug)]
struct Run {
    /// The entry whose declaration runs.
    name: &'static str,
    t: Option<Tok>,
    /// The function value called (`callee`): set by `run_member` only.
    callee: Option<Tok>,
    call: CallId,
    c: CallSite,
    recv: Option<NodeId>,
    returned: Vec<NodeId>,
    locals: Vec<NodeId>,
    yield_to: Option<NodeId>,
    /// Rule SINKBIRTH: the call operands the declared result's contents
    /// come from (`result_need`).
    need: u32,
    /// `super(...)` into this constructor (ECMA-262 13.3.7.1): the instance
    /// under construction, the object OrdinaryCreateFromConstructor makes
    /// with NewTarget's prototype (10.1.13). The declared result's `fresh`
    /// is this object, and `result` names it.
    new_target: Option<Tok>,
    /// Birth order: the keys of `this` the declaration stores that this
    /// path has not stored yet, on a receiver run (`run_receiver`) only.
    /// Each is still the absent hole the layout reserves at birth
    /// (perry-runtime `new_event_emitter`): a read of it here sees
    /// `undefined` (ECMA-262 10.1.8.1 OrdinaryGet step 3), whatever a
    /// definite key reads once construction is over.
    unborn: Vec<&'static str>,
}

/// The keys `effects` store as an own field of `this` (`stores(.. ->
/// field(this, k))`), at any depth.
fn this_field_stores(effects: &'static [RealmEffect], out: &mut Vec<&'static str>) {
    for e in effects {
        match e {
            RealmEffect::Choose(block) => this_field_stores(block, out),
            RealmEffect::When { effects, .. } => this_field_stores(effects, out),
            RealmEffect::Stores { dst, .. } if dst.root == RealmSlotRoot::This => {
                if let [RealmSlotStep::Field(k)] = &dst.steps[..] {
                    let k: &'static str = k;
                    if !out.contains(&k) {
                        out.push(k);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Run {
    fn recv(&mut self, m: &mut Model) -> NodeId {
        *self.recv.get_or_insert_with(|| {
            let n = m.node_l("arr-recv");
            // No receiver (`this` undefined, `declared_proto_call`): the
            // slot holds no value.
            if let Some(t) = self.t {
                m.add_tok(n, t);
            }
            n
        })
    }

    /// What a declared call returns when its callee operand is no
    /// function (no call runs): nothing. Rule R-LAZY-DST: its node is
    /// made when an operand names `returned(N)` (`root`), not here; a run
    /// that never names it makes none. `lazydst_off`: made now.
    #[track_caller]
    fn unpassed_returned(&mut self, m: &mut Model) -> NodeId {
        match m.lazydst_off {
            true => m.node_l("cb-ret"),
            false => NO_NODE,
        }
    }

    fn root(&mut self, m: &mut Model, r: RealmSlotRoot) -> Vals {
        let mut v = Vals::default();
        match r {
            RealmSlotRoot::This => v.nodes.push(self.recv(m)),
            RealmSlotRoot::LastArg if self.c.spread.is_empty() => v.nodes.extend(self.c.args.last()),
            RealmSlotRoot::LastArg => {
                let raw = m.spread_view_source.get(&self.call).copied().unwrap_or(self.call);
                v.nodes.push(m.project_argument(raw, crate::model::ArgumentPosition::Last));
            }
            // Spread positions are not kept: with a spread argument,
            // argument `i` is a direct argument at index `i` or before, or
            // an element a spread argument supplies. A spread argument's
            // values are its elements, and so are the Rest values.
            RealmSlotRoot::Arg(i) if !self.c.spread.is_empty() => {
                v.nodes.extend(self.c.args.iter().take(i as usize + 1));
                for s in self.c.spread.clone() {
                    v.nodes.push(spread_elems(m, s));
                }
            }
            RealmSlotRoot::Arg(i) => v.nodes.extend(self.c.arg(i as usize)),
            RealmSlotRoot::Rest(i) => {
                v.nodes.extend(self.c.args_from(i as usize).iter());
                for s in self.c.spread.clone() {
                    v.nodes.push(spread_elems(m, s));
                }
            }
            RealmSlotRoot::Result => match self.new_target {
                Some(t) => {
                    let n = m.node_l("super-construct-result");
                    m.add_tok(n, t);
                    v.nodes.push(n);
                }
                None => v.nodes.push(self.c.ret),
            },
            RealmSlotRoot::Local(i) => v.nodes.push(self.locals[usize::from(i)]),
            RealmSlotRoot::Returned(n) => {
                // R-LAZY-DST: an unpassed callee's `returned(N)` is made
                // when an operand first names it.
                if self.returned.get(n as usize) == Some(&NO_NODE) {
                    self.returned[n as usize] = m.node_l("cb-ret");
                }
                v.nodes.extend(self.returned.get(n as usize))
            }
            // What a declared call threw: throws are program-wide (a
            // callback's throws stay in `m.thrown`, `Calls`), so every
            // thrown value stands for it.
            RealmSlotRoot::Thrown(_) => v.nodes.push(m.caught),
            RealmSlotRoot::Callee => {
                let f = self
                    .callee
                    .expect("a declaration naming `callee` runs on a call of its value");
                let n = m.node_l("native-callee");
                m.add_tok(n, f);
                v.nodes.push(n);
            }
            RealmSlotRoot::Native(p) => {
                let native = RealmOperand::Native(Cow::Borrowed(p.0));
                v.nodes.push(self.operand(m, &native));
            }
            RealmSlotRoot::Pool(p) => v.nodes.push(crate::host::effects::pool(m, p.0)),
        }
        v
    }

    fn slot(&mut self, m: &mut Model, s: &RealmSlot) -> Vals {
        if set_data(s) {
            return Vals {
                nodes: self.t.map(|t| m.field_any(t)).into_iter().collect(),
                spread: vec![],
            };
        }
        match (s.root, &s.steps[..]) {
            // An internal slot of the called value: its holder (`self`), or
            // what the declaration stored there (one known token: its field
            // node itself, no [[Get]]).
            (RealmSlotRoot::Callee, [RealmSlotStep::Internal(k), rest @ ..]) => {
                let n = if k == CALLEE_SELF {
                    self.callee_self(m)
                } else {
                    self.callee_slot(m, k)
                };
                self.walk(m, n, rest)
            }
            (r, []) => self.root(m, r),
            // The values iterating a slot yields, or its own enumerable
            // properties' values: taken from the slot the step is in.
            (r, [inner @ .., st @ (RealmSlotStep::Iterated | RealmSlotStep::OwnValues)]) => {
                let of = RealmSlot {
                    root: r,
                    steps: Cow::Owned(inner.to_vec()),
                };
                let Some(n) = self.node(m, &of) else {
                    return Vals::default();
                };
                Vals {
                    nodes: vec![self.value_step(m, n, st)],
                    spread: vec![],
                }
            }
            // The receiver's elements: its element node, on a receiver
            // that keeps no elements in its any-key field what a read at an
            // index finds (rule W10-IDX, `Model::array_like_elems`).
            (RealmSlotRoot::This, [RealmSlotStep::Elems]) => Vals {
                nodes: self.t.map(|t| m.array_like_elems(t)).into_iter().collect(),
                spread: vec![],
            },
            // An argument's elements: the values a load of any key reads.
            (r, [RealmSlotStep::Elems]) => Vals {
                nodes: vec![],
                spread: self.root(m, r).nodes,
            },
            // A field: [[Get]] of the key on each value (a spread list's
            // elements included), which runs its getter with the value as
            // `this`.
            (r, [st @ (RealmSlotStep::Field(_) | RealmSlotStep::FieldSymbol(_) | RealmSlotStep::Internal(_) | RealmSlotStep::StrKey)]) => {
                let key = step_key(m, st);
                let dst = m.node_l("native-get");
                for n in self.root(m, r).nodes {
                    m.cons(n, Cons::Load { key, dst, region: m.thrown });
                }
                Vals {
                    nodes: vec![dst],
                    spread: vec![],
                }
            }
            (r, [inner @ .., RealmSlotStep::FieldArg(i)]) => {
                let base = RealmSlot {
                    root: r,
                    steps: Cow::Owned(inner.to_vec()),
                };
                let Some(n) = self.node(m, &base) else {
                    return Vals::default();
                };
                self.load_argument_key(m, n, *i)
            }
            // The prototype of the values of the slot the step is taken in.
            (r, [inner @ .., RealmSlotStep::Proto]) => {
                let of = RealmSlot {
                    root: r,
                    steps: Cow::Owned(inner.to_vec()),
                };
                let Some(n) = self.node(m, &of) else {
                    return Vals::default();
                };
                Vals {
                    nodes: vec![self.proto_of(m, n)],
                    spread: vec![],
                }
            }
            // A step over a slot more than one deep: the same step on the
            // values of the slot it is taken in.
            (r, [inner @ .., last]) if !inner.is_empty() => {
                let of = RealmSlot {
                    root: r,
                    steps: Cow::Owned(inner.to_vec()),
                };
                let Some(n) = self.node(m, &of) else {
                    return Vals::default();
                };
                match last {
                    RealmSlotStep::Elems => Vals {
                        nodes: vec![],
                        spread: vec![n],
                    },
                    RealmSlotStep::FieldArg(_) | RealmSlotStep::Iterated | RealmSlotStep::OwnValues | RealmSlotStep::Proto => {
                        unreachable!("a value step is taken above")
                    }
                    st @ (RealmSlotStep::Field(_) | RealmSlotStep::FieldSymbol(_)
                    | RealmSlotStep::Internal(_)
                    | RealmSlotStep::StrKey) => {
                        let key = step_key(m, st);
                        let dst = m.node_l("native-get");
                        m.cons(n, Cons::Load { key, dst, region: m.thrown });
                        Vals {
                            nodes: vec![dst],
                            spread: vec![],
                        }
                    }
                }
            }
            _ => unreachable!("interpretable() refused this slot"),
        }
    }

    /// `islot(callee, self)`: the object the called closure native was
    /// made for (its token's holder). A value of the native with no holder
    /// (none is made: `interpretable` takes such a native as a fresh
    /// object's field only) would be any object: ⊤.
    fn callee_self(&mut self, m: &mut Model) -> NodeId {
        let f = self
            .callee
            .expect("a declaration naming `callee` runs on a call of its value");
        let n = m.node_l("native-callee-self");
        match m.toks[f as usize] {
            TokKind::BuiltinFn(crate::model::Native::Member {
                holder: Some(h), ..
            }) => m.add_tok(n, h),
            _ => m.add_top(n, |_| "a closure native's captures without a holder".into()),
        }
        n
    }

    /// Internal slot `k` of the called value: the field the declaration
    /// stores into (`stores(result -> islot(callee, watchers))`) and reads.
    /// Rule CHAN: internal slot `s` (`islot(x, k)`, `x` not the callee)
    /// handed to a callback the declaration calls. Such a slot is the
    /// channel of the operation that runs the callback: the runtime calls
    /// it only from that operation, after its store (a ReadableStream's
    /// source `cancel` gets the reason `cancel(reason)` stored, perry-stdlib
    /// streams/readable.rs `js_readable_stream_cancel_inner`; a
    /// FinalizationRegistry's cleanup the held value `register` stored; a
    /// stream's `size` the queue its birth made). So the callback gets what
    /// the declarations store there, never an absent slot's `undefined`.
    /// `None`: no internal slot of that form.
    fn channel(&mut self, m: &mut Model, s: &RealmSlot) -> Option<NodeId> {
        let [inner @ .., RealmSlotStep::Internal(k)] = &*s.steps else {
            return None;
        };
        if (s.root == RealmSlotRoot::Callee && inner.is_empty()) || set_data(s) {
            return None;
        }
        let of = RealmSlot {
            root: s.root,
            steps: Cow::Owned(inner.to_vec()),
        };
        let base = self.node(m, &of)?;
        let key = Key::Named(internal_atom(m, k));
        let dst = m.node_l("native-channel");
        if m.chan_sabotage {
            m.ordinary_channel_reads.insert(dst);
        }
        m.cons(base, Cons::Load { key, dst, region: m.thrown });
        Some(dst)
    }

    fn callee_slot(&mut self, m: &mut Model, k: &str) -> NodeId {
        let f = self
            .callee
            .expect("a declaration naming `callee` runs on a call of its value");
        let key = internal_atom(m, k);
        m.field(f, key)
    }

    /// The steps `steps` taken from the values of node `n`, outermost last.
    fn walk(&mut self, m: &mut Model, n: NodeId, steps: &[RealmSlotStep]) -> Vals {
        let mut cur = Vals {
            nodes: vec![n],
            spread: vec![],
        };
        for st in steps {
            let base = match (&cur.nodes[..], &cur.spread[..]) {
                (&[b], []) => b,
                _ => {
                    let out = m.node_l("native-slot");
                    flow(m, &cur, out);
                    out
                }
            };
            cur = match st {
                RealmSlotStep::FieldArg(i) => self.load_argument_key(m, base, *i),
                RealmSlotStep::Elems => Vals {
                    nodes: vec![],
                    spread: vec![base],
                },
                RealmSlotStep::Iterated | RealmSlotStep::OwnValues => Vals {
                    nodes: vec![self.value_step(m, base, st)],
                    spread: vec![],
                },
                RealmSlotStep::Proto => Vals {
                    nodes: vec![self.proto_of(m, base)],
                    spread: vec![],
                },
                st @ (RealmSlotStep::Field(_) | RealmSlotStep::FieldSymbol(_)
                | RealmSlotStep::Internal(_)
                | RealmSlotStep::StrKey) => {
                    let key = step_key(m, st);
                    let dst = m.node_l("native-get");
                    m.cons(base, Cons::Load { key, dst, region: m.thrown });
                    Vals {
                        nodes: vec![dst],
                        spread: vec![],
                    }
                }
            };
        }
        cur
    }

    fn argument_key(&mut self, m: &mut Model, i: u8) -> NodeId {
        let arg = RealmSlot { root: RealmSlotRoot::Arg(i), steps: Cow::Borrowed(&[]) };
        let idx = self.operand(m, &RealmOperand::Slot(arg));
        super::reflect_statics::to_property_key(m, idx);
        idx
    }

    fn load_argument_key(&mut self, m: &mut Model, base: NodeId, i: u8) -> Vals {
        let idx = self.argument_key(m, i);
        let dst = m.node_l("native-get");
        m.cons(base, Cons::IdxLoad { idx, dst, shape: 0, enumerable: false, kept: false, region: m.thrown });
        Vals { nodes: vec![dst], spread: vec![] }
    }

    /// `proto(n)`: ToObject of `n`'s values (ECMA-262 7.1.18: a primitive's
    /// wrapper, born at this call; `null` and `undefined` throw), then
    /// [[GetPrototypeOf]] of each (`Cons::ProtoOf`, as
    /// `Object.getPrototypeOf` reads it): an object or `null`.
    fn proto_of(&mut self, m: &mut Model, n: NodeId) -> NodeId {
        let o = super::to_object(m, n, self.call);
        let dst = m.node_l("native-proto");
        m.cons(o, Cons::ProtoOf { dst });
        dst
    }

    /// The values step `st` takes from node `n`: what iterating it yields
    /// (`collections::iterate`: the array-like elements and the protocol's
    /// `next().value`), or the values of its own enumerable properties
    /// (`Cons::OwnValues`: no inherited member).
    fn value_step(&mut self, m: &mut Model, n: NodeId, st: &RealmSlotStep) -> NodeId {
        match st {
            RealmSlotStep::Iterated => super::collections::iterate(m, self.call, n),
            RealmSlotStep::OwnValues => {
                let dst = m.node_l("native-own-values");
                m.cons(n, Cons::OwnValues { dst, region: m.thrown });
                dst
            }
            _ => unreachable!("value_step takes a value step"),
        }
    }

    /// The slot's values as one node (`None`: the slot holds nothing, an
    /// argument the call does not pass).
    fn node(&mut self, m: &mut Model, s: &RealmSlot) -> Option<NodeId> {
        let v = self.slot(m, s);
        match (&v.nodes[..], &v.spread[..]) {
            ([], []) => None,
            (&[n], []) => Some(n),
            _ => {
                let out = m.node_l("native-slot");
                flow(m, &v, out);
                Some(out)
            }
        }
    }

    fn operand(&mut self, m: &mut Model, o: &RealmOperand) -> NodeId {
        match o {
            RealmOperand::Integer(value) => {
                let n = m.node_l("native-integer");
                m.nodes[n as usize].ruled = true;
                m.nodes[n as usize].range = Iv::literal(f64::from(*value));
                m.add_prim(n, prim::NUM);
                n
            }
            // The program-wide source of the literal (`STRLIT`, the node a
            // program literal `"request"` is): it never holds another
            // value, so a callee may decide by it (`emit`'s event name).
            RealmOperand::Str(s) => {
                // Schema validation admits only representable literal keys.
                let atom = m.atom(s);
                if let Some(&n) = m.str_literals.get(&atom) {
                    return n;
                }
                // A program-wide source: no summary packet owns it.
                #[cfg(test)]
                let scope = m.packet_scope.take();
                let n = m.node_named("STRLIT", || format!("STRLIT {s:?}"));
                let strings = m.str_set(&[atom]);
                m.add_s(n, &[], prim::STR, strings);
                #[cfg(test)]
                {
                    m.packet_scope = scope;
                }
                m.str_literals.insert(atom, n);
                n
            }
            // R-CONST-SRC: a constant operand is its value's one source node.
            RealmOperand::Prim(ps) => m.prim_src(prim_bits(ps), "num"),
            RealmOperand::Slot(s) => match self.node(m, s) {
                Some(n) => n,
                None => {
                    let n = m.node_l("native-absent");
                    m.add_prim(n, prim::UNDEF);
                    n
                }
            },
            RealmOperand::Fresh {
                proto,
                elems,
                fields,
                slots,
                optional,
            } => {
                let out = self.fresh(m, proto, elems, fields, optional, false);
                self.slots(m, out, slots);
                m.tok_src(out, "native-fresh")
            }
            RealmOperand::Promise { value, reject } => {
                let p = self.promise(m, value, reject);
                m.tok_src(p, "native-promise")
            }
            // The namespace object the realm declares there: the token every
            // other reference to it is (`Builtin(Module(name))`).
            RealmOperand::Namespace(path) => {
                let name = super::members::realm_entry(path)
                    .expect("interpretable() takes a declared namespace only")
                    .name;
                let t = super::builtin_module_tok(m, name)
                    .unwrap_or_else(|| m.tok(TokKind::Builtin(BuiltinNs::Module(name))));
                m.tok_src(t, "native-namespace")
            }
            RealmOperand::Native(path) if crate::host::effects::is_birth(path) => {
                crate::host::effects::birth_node(m, path)
            }
            RealmOperand::Native(path) => {
                let identity = native_value(path)
                    .expect("interpretable() takes a realm native only")
                    .name;
                let f = m.tok(TokKind::BuiltinFn(crate::model::Native::Member {
                    identity,
                    holder: None,
                }));
                m.tok_src(f, "native-fn")
            }
            RealmOperand::Array { site, items } => {
                let t = super::call_effects::site_births::declared_array(m, self.call, self.name, *site, items.len());
                for (i, item) in items.iter().enumerate() {
                    let v = self.operand(m, item);
                    let dst = m.index_slot(t, i as u32);
                    m.edge(v, dst);
                }
                let n = m.node_l("declared-array");
                m.add_tok(n, t);
                n
            }
            RealmOperand::Union(us) => {
                let out = m.node_l("native-union");
                for u in us.iter() {
                    let n = self.operand(m, u);
                    m.edge(n, out);
                }
                out
            }
            // `or(a, b)`, ECMAScript `a || b` (13.13.1): `a` when it is
            // truthy (every object is; a falsy primitive kind keeps its
            // truthy values), `b` when `a` may be falsy. An absent slot is
            // `undefined` (`RealmOperand::Slot`), which selects `b`.
            RealmOperand::Or(us) => {
                let out = m.node_l("native-or");
                let a = self.operand(m, &us[0]);
                m.cons(a, Cons::NotNullish { dst: out });
                // `or(a, never)`: no value where `a` is falsy.
                if !matches!(us[1], RealmOperand::Never) {
                    let b = self.operand(m, &us[1]);
                    m.cons(
                        a,
                        Cons::Guard {
                            test: crate::model::guard::FALSY,
                            from: b,
                            dst: out,
                        },
                    );
                }
                out
            }
            RealmOperand::Species { .. } => {
                unreachable!("interpretable() takes species as a result only")
            }
            RealmOperand::Bound => unreachable!("interpretable() takes bound as a result only"),
            // The manifest admits `never` as a whole result only.
            RealmOperand::Never => unreachable!("never is a whole result only"),
            RealmOperand::Is { slot, interface } => match self.node(m, slot) {
                Some(n) => crate::host::effects::is(m, n, interface),
                None => m.node_l("native-absent"),
            },
            RealmOperand::FreshByTag { arg, relation } => {
                let out = m.node_l("native-fresh");
                for p in crate::host::effects::tag_protos(m, self.call, *arg, relation) {
                    let t = self.fresh(m, &Cow::Borrowed(p), &[], &[], &[], false);
                    m.add_tok(out, t);
                }
                out
            }
            RealmOperand::Global => crate::host::effects::global_node(m),
            RealmOperand::Interned {
                family,
                prefix,
                suffix,
                fields,
            } => self.interned(m, family, prefix, suffix, fields),
            RealmOperand::Spread(_) => unreachable!("a spread is a calls argument only"),
            // A posted message's clone (`Model::clone_value`).
            // A message a sender outside the program posted
            // (`Model::clone_any`), with the manifest's serializable
            // platform objects born at this call.
            RealmOperand::Clone(RealmCloneOf::Any(protos)) => {
                let platform: Vec<Tok> = protos
                    .iter()
                    .map(|p| self.fresh(m, p, &[], &[], &[], false))
                    .collect();
                m.clone_any(self.call, &platform)
            }
            RealmOperand::Clone(RealmCloneOf::Slot(s)) => match self.node(m, s) {
                Some(n) => m.clone_value(self.call, n),
                None => {
                    let n = m.node_l("native-absent");
                    m.add_prim(n, prim::UNDEF);
                    n
                }
            },
            // The Error a failed runtime operation makes (an fs error: errno,
            // code, syscall, path, dest are own primitives): the model's one
            // runtime Error token.
            RealmOperand::RuntimeError => {
                let n = m.node_l("native-rterr");
                let t = m.runtime_error();
                m.add_tok(n, t);
                n
            }
            // What JSON.parse makes (`builtins::json_value`).
            RealmOperand::Json => {
                let n = m.node_l("native-json");
                let positions = m.json_positions;
                let (j, ja) = crate::builtins::json_value(m, self.call, positions, false);
                m.add_tok(n, j);
                m.add_tok(n, ja);
                // JSON text holds no other primitive (ECMA-262 25.5.1);
                // the operand takes no reviver.
                m.add_prim(n, prim::JSON);
                n
            }
            // What unknown code hands back: the declaration escaped the
            // value that makes it.
            RealmOperand::Unknown => {
                let n = m.node_l("native-unknown");
                let name = self.name;
                m.add_top(n, |_| format!("{name}: a value of unknown code"));
                m.add_prim(n, prim::ALL);
                n
            }
        }
    }

    /// A new object born at this call site: an array holding `elems`'
    /// values, an ordinary object (`hostrecord`: own data fields, then
    /// `Object.prototype`) holding `fields`, or a built-in object of
    /// prototype `proto` (neither).
    fn fresh(
        &mut self,
        m: &mut Model,
        proto: &Cow<'static, str>,
        elems: &[RealmOperand],
        fields: &[RealmFreshField],
        optional: &[Cow<'static, str>],
        result: bool,
    ) -> Tok {
        // `own`: an object of the realm prototype itself (no hand model
        // makes one), whose declared fields are its definite birth keys.
        let mut own = false;
        let what = match proto {
            // An ordinary object, with or without own fields
            // (`navigator.locks`).
            Cow::Borrowed("Object.prototype") => "hostrecord",
            // OrdinaryObjectCreate(null) (`fresh(null)`): an ordinary object
            // whose chain ends at itself (node's `_events`).
            Cow::Borrowed("null") => "nullrecord",
            Cow::Owned(p) if p == "Object.prototype" => "hostrecord",
            Cow::Borrowed("Array.prototype") => "Array",
            Cow::Borrowed("Set.prototype") => "Set",
            Cow::Owned(p) if p == "Set.prototype" || p == "perry-realm:Set.prototype" => "Set",
            // The Date object `new Date(t)` makes (constructors.rs).
            Cow::Borrowed("Date.prototype") => "Date",
            // An object of prototype %ArrayBuffer.prototype% the realm makes
            // (`Body.arrayBuffer()`) is the one AllocateArrayBuffer makes
            // (25.1.3.1): the ArrayBuffer of `new ArrayBuffer(n)`
            // (constructors.rs), with its modelled members (`slice`,
            // 25.1.6.7). Likewise a shared one (25.2.2.1).
            Cow::Borrowed("ArrayBuffer.prototype") => "ArrayBuffer",
            Cow::Borrowed("SharedArrayBuffer.prototype") => "SharedArrayBuffer",
            // The URLSearchParams object a URL's `searchParams` getter returns
            // is the one `new URLSearchParams()` makes (constructors.rs),
            // with its modelled members (WHATWG URL 6.2).
            Cow::Borrowed("URLSearchParams.prototype") => "URLSearchParams",
            // A URL object the realm makes (`url.pathToFileURL`:
            // url/node_compat.rs `href::new_url_object`) is the one
            // `new URL(href)` makes (constructors.rs), with its modelled
            // members (WHATWG URL 6.1). `PERRY_FACTS_URLFRESH=0`: off.
            Cow::Borrowed("URL.prototype") if url_fresh_on() => "URL",
            // The WeakRef `new WeakRef(t)` makes by name (gen_rest
            // builtin_objects.rs `WeakRefNew`) is the one the realm's
            // constructor declares (`fresh(WeakRef.prototype, slots =
            // {target: arg(0)})`, ECMA-262 26.1.1.1): one kind, its target in
            // `[[target]]`, which `WeakRef.prototype.deref` reads.
            Cow::Borrowed("WeakRef.prototype") => "WeakRef",
            Cow::Borrowed(p) => {
                own = true;
                p
            }
            Cow::Owned(p) if p == "Array.prototype" || p == "perry-realm:Array.prototype" => "Array",
            Cow::Owned(p) if p == "perry-realm:Object.prototype" => "hostrecord",
            // A provider's prototype (HOSTSURF §2.2): its own entry's name.
            Cow::Owned(p) if crate::host::current().is_some_and(|h| h.entry(p).is_some()) => {
                own = true;
                crate::host::effects::host_proto(p)
            }
            Cow::Owned(_) => "builtin",
        };
        // The call's result (`returns`) is born in the result's context
        // (rule SINKBIRTH, `site_tmpl_result`).
        let out = match result {
            true => site_tmpl_result(m, self.call, what, self.need),
            false => site_tmpl(m, self.call, what),
        };
        if !elems.is_empty() {
            let ofa = m.field_any(out);
            for e in elems {
                let v = self.operand(m, e);
                m.edge(v, ofa);
            }
        }
        self.own_fields(m, out, fields);
        // The birth defines its fields as own data properties
        // (CreateDataProperty, as a literal's), before any program code
        // sees the object: definite birth keys of the template, kept only
        // where every declared birth of the template defines them. An
        // optional key (`born(..)`: a layout key the birth leaves a hole) is
        // a birth key, never definite.
        if let (true, Some(tm)) = (own, m.tmpl_of(out)) {
            let keys: Vec<Atom> = fields.iter().map(|f| fresh_field_atom(m, f)).collect();
            let sure: Vec<Atom> = fields
                .iter()
                .filter(|f| !optional.iter().any(|o| o.as_ref() == f.key()))
                .map(|f| fresh_field_atom(m, f))
                .collect();
            let first = m.realm_born.insert(tm);
            let tp = &mut m.tmpls[tm as usize];
            if first {
                tp.definite = sure;
            } else {
                tp.definite.retain(|a| sure.contains(a));
            }
            for a in keys {
                if !tp.birth_keys.contains(&a) {
                    tp.birth_keys.push(a);
                }
            }
        }
        out
    }

    fn own_fields(&mut self, m: &mut Model, out: Tok, fields: &[RealmFreshField]) {
        for field in fields {
            let key = fresh_field_atom(m, field);
            match field {
                RealmFreshField::Data(f) if m.atoms[key as usize] == "_events" => {
                    let at = m.field(out, key);
                    self.events_field(m, out, at, &f.value);
                }
                RealmFreshField::Data(f) => {
                    let at = m.field(out, key);
                    let v = self.held(m, &f.value, out);
                    m.edge(v, at);
                }
                RealmFreshField::Accessor { accessor, enumerable, .. } => {
                    m.add_accessor_atom(key);
                    for (setter, half) in [(false, &accessor.get), (true, &accessor.set)] {
                        if let Some(path) = half {
                            let entry = native_value(path).expect("interpretable accessor");
                            let f = m.tok(TokKind::BuiltinFn(crate::model::Native::Member {
                                identity: entry.name,
                                holder: names_callee(entry.effects).then_some(out),
                            }));
                            m.install_birth_accessor(out, key, f, setter, *enumerable);
                        }
                    }
                }
            }
        }
    }

    /// The `_events` field of fresh emitter `out` (a native emitter's
    /// layout, `node:http.Server`): each map its `fresh(P)` makes is the
    /// emitter's own runtime map (rule EE-STORE,
    /// `native_protocol::ee_events_birth`); any other value as `held`.
    fn events_field(&mut self, m: &mut Model, out: Tok, at: NodeId, o: &RealmOperand) {
        match o {
            RealmOperand::Union(us) => {
                for u in us.iter() {
                    self.events_field(m, out, at, u);
                }
            }
            RealmOperand::Fresh { proto, elems, fields, slots, optional } => {
                let map = self.fresh(m, proto, elems, fields, optional, false);
                self.slots(m, map, slots);
                native_protocol::ee_events_birth(m, self.call, out, map);
                m.add_tok(at, map);
            }
            _ => {
                let v = self.held(m, o, out);
                m.edge(v, at);
            }
        }
    }

    /// The value of an own field of fresh object `holder`: a closure native
    /// whose declaration reads its captures (`names_callee`) is the value
    /// made for this holder, with `islot(callee, self)` = `holder`; any
    /// other value as `operand` makes it.
    fn held(&mut self, m: &mut Model, o: &RealmOperand, holder: Tok) -> NodeId {
        match o {
            RealmOperand::Native(path) => {
                let e = native_value(path).expect("interpretable() takes a realm native only");
                if !names_callee(e.effects) {
                    return self.operand(m, o);
                }
                let f = m.tok(TokKind::BuiltinFn(crate::model::Native::Member {
                    identity: e.name,
                    holder: Some(holder),
                }));
                m.tok_src(f, "native-fn")
            }
            RealmOperand::Union(us) => {
                let out = m.node_l("native-union");
                for u in us.iter() {
                    let n = self.held(m, u, holder);
                    m.edge(n, out);
                }
                out
            }
            _ => self.operand(m, o),
        }
    }

    /// `interned(family, prefix, suffix, fields)` at this call: the one
    /// object of the key `prefix + arg(0) + suffix` when the call's first
    /// argument is a constant (`call_lit`), else the family's node: every
    /// object of the family, the shared one of the keys no constant names
    /// among them.
    fn interned(
        &mut self,
        m: &mut Model,
        family: &str,
        prefix: &str,
        suffix: &str,
        fields: &[RealmField],
    ) -> NodeId {
        let all = match m.interned_all.get(family) {
            Some(&n) => n,
            None => {
                let n = m.node_l("interned-family");
                m.interned_all.insert(family.to_owned(), n);
                n
            }
        };
        let key = m.call_lit.get(&self.call).copied().map(|a| {
            let k = format!("{prefix}{}{suffix}", m.atoms[a as usize]);
            m.atom(&k)
        });
        let t = self.interned_tok(m, family, key, fields, all);
        if key.is_none() {
            return all;
        }
        let n = m.node_l("native-interned");
        m.add_tok(n, t);
        n
    }

    /// The object `interned` keeps for `key` in `family`, made on first use
    /// with its declared fields, and held by the family's node `all`.
    fn interned_tok(
        &mut self,
        m: &mut Model,
        family: &str,
        key: Option<Atom>,
        fields: &[RealmField],
        all: NodeId,
    ) -> Tok {
        if let Some(&t) = m.interned.get(&(family.to_owned(), key)) {
            return t;
        }
        let t = anon_tmpl(m, "hostrecord");
        m.interned.insert((family.to_owned(), key), t);
        for f in fields {
            let a = m.atom(&f.key);
            let at = m.field(t, a);
            let v = self.held(m, &f.value, t);
            m.edge(v, at);
        }
        m.add_tok(all, t);
        t
    }

    /// The internal slots of fresh object `out`: one field each, under a
    /// key no program property names (`internal_key`).
    fn slots(&mut self, m: &mut Model, out: Tok, slots: &[RealmField]) {
        for f in slots {
            let key = internal_atom(m, &f.key);
            let at = m.field(out, key);
            let v = self.operand(m, &f.value);
            m.edge(v, at);
        }
    }

    /// A promise born at this call site: it fulfills with `value` (a
    /// thenable is adopted, as resolve does) or rejects with `reject`
    /// (what a rejection handler reads: `thrown`).
    fn promise(&mut self, m: &mut Model, value: &[RealmOperand], reject: &[RealmOperand]) -> Tok {
        let p = site_tmpl(m, self.call, "Promise");
        let v = promise_value(m, p);
        for o in value {
            let n = self.operand(m, o);
            adopt(m, self.call, n, v);
        }
        for o in reject {
            let n = self.operand(m, o);
            let thrown = m.thrown;
            m.edge(n, thrown);
        }
        p
    }

    /// The callee's arguments from a call's last bare `rest(N)` or
    /// `spread(slot)` (HOSTSURF decision c): `rest(N)` is this call's
    /// arguments from N on, each at its own position, a spread still a
    /// spread (`Model::args_from`); another slot's values are arrays whose
    /// elements land in the callee's parameters from there on.
    fn spread_into(
        &mut self,
        m: &mut Model,
        s: &RealmSlot,
        args: &mut Vec<NodeId>,
        spread: &mut Vec<NodeId>,
    ) {
        match (s.root, &s.steps[..]) {
            (RealmSlotRoot::Rest(i), []) => {
                args.extend(self.c.args_from(i as usize).iter().copied());
                spread.extend(self.c.spread.iter().copied());
            }
            _ => {
                let v = self.slot(m, s);
                spread.extend(v.nodes);
                for n in v.spread {
                    let e = spread_elems(m, n);
                    spread.push(e);
                }
            }
        }
    }

    fn this_arg(&mut self, m: &mut Model, o: &RealmOperand) -> ThisArg {
        match o {
            RealmOperand::Prim(ps) if prim_bits(ps) == prim::UNDEF => ThisArg::Undef,
            RealmOperand::Slot(s) => match self.node(m, s) {
                Some(n) => ThisArg::Node(n),
                None => ThisArg::Undef,
            },
            o => ThisArg::Node(self.operand(m, o)),
        }
    }

    fn returns(&mut self, m: &mut Model, o: &RealmOperand) {
        match o {
            RealmOperand::Prim(ps) => ret_prim(m, self.call, prim_bits(ps)),
            RealmOperand::Slot(s) if s.root == RealmSlotRoot::This && s.steps.is_empty() => {
                // A detached receiver method may throw before it can return.
                if let Some(t) = self.t {
                    ret_tok(m, self.call, t);
                }
            }
            RealmOperand::Slot(s) => {
                let v = self.slot(m, s);
                flow(m, &v, self.c.ret);
            }
            // `super(...)`: the object made is the instance under
            // construction; the declared fields and slots are its own.
            RealmOperand::Fresh {
                elems,
                fields,
                slots,
                ..
            } if self.new_target.is_some() => {
                let out = self.new_target.expect("guarded");
                if !elems.is_empty() {
                    let ofa = m.field_any(out);
                    for e in elems.iter() {
                        let v = self.operand(m, e);
                        m.edge(v, ofa);
                    }
                }
                self.own_fields(m, out, fields);
                self.slots(m, out, slots);
                ret_tok(m, self.call, out);
            }
            RealmOperand::Fresh {
                proto,
                elems,
                fields,
                slots,
                optional,
            } => {
                let out = self.fresh(m, proto, elems, fields, optional, true);
                self.slots(m, out, slots);
                ret_tok(m, self.call, out);
            }
            RealmOperand::Promise { value, reject } => {
                let p = self.promise(m, value, reject);
                ret_tok(m, self.call, p);
            }
            RealmOperand::Str(_)
            | RealmOperand::Native(_)
            | RealmOperand::Namespace(_)
            | RealmOperand::Interned { .. }
            | RealmOperand::Json
            | RealmOperand::RuntimeError
            | RealmOperand::Clone(_)
            | RealmOperand::Or(_)
            | RealmOperand::Unknown => {
                let n = self.operand(m, o);
                m.edge(n, self.c.ret);
            }
            RealmOperand::Union(us) => {
                for u in us.iter() {
                    self.returns(m, u);
                }
            }
            // The call returns no value on any path: it throws (a realm
            // TypeError, THROWN-REALM's), so nothing reaches the result.
            RealmOperand::Never => {}
            RealmOperand::Integer(_) | RealmOperand::Array { .. } | RealmOperand::Is { .. } | RealmOperand::Global => {
                let n = self.operand(m, o);
                m.edge(n, self.c.ret);
            }
            RealmOperand::FreshByTag { arg, relation } => {
                for p in crate::host::effects::tag_protos(m, self.call, *arg, relation) {
                    let t = self.fresh(m, &Cow::Borrowed(p), &[], &[], &[], true);
                    ret_tok(m, self.call, t);
                }
            }
            RealmOperand::Spread(_) => unreachable!("a spread is a calls argument only"),
            // A constructor declaration never binds (`names_this`): a bound
            // function always has its receiver as the target.
            RealmOperand::Bound => {
                if let Some(t) = self.t {
                    super::collections::bound_into_result(m, t, self.call)
                }
            }
            // ArraySpeciesCreate on the receiver (`interpretable`): the
            // builtin's array holds `elems`; a program species constructor
            // is constructed with `args` and takes them as well. A species
            // slot names `this`, so a constructor declaration has no t.
            RealmOperand::Species {
                args,
                elems,
                indices,
                ..
            } => {
                let elems: Vec<RealmOperand> =
                    elems.iter().cloned().map(RealmOperand::Slot).collect();
                // `indices` (`map`, 23.1.3.21) on an Array: the default
                // result is ArrayCreate(len) with an element at each index
                // the receiver has, so it is born dense with the receiver's
                // holes and length (rule COPY-LEN).
                let out = match self.t.filter(|&t| *indices && m.is_arr(t)) {
                    Some(t) => {
                        let out = site_dense_arr_result(m, self.call, self.need);
                        let ofa = m.field_any(out);
                        for e in &elems {
                            let v = self.operand(m, e);
                            m.edge(v, ofa);
                        }
                        if !m.copy_holes_sabotage {
                            let src_holes = m.hole(t);
                            let out_holes = m.hole(out);
                            m.edge(src_holes, out_holes);
                        }
                        m.arr_copy_len(out, t);
                        out
                    }
                    None => self.fresh(m, &Cow::Borrowed("Array.prototype"), &elems, &[], &[], true),
                };
                if let Some(t) = self.t {
                    let args = args.iter().map(|a| self.operand(m, a)).collect();
                    super::collections::species_from(m, out, t, self.call, Some(args));
                }
                ret_tok(m, self.call, out);
            }
        }
    }
}

/// The arguments spread argument `s` supplies: its elements (an element
/// read, as a program callee's parameters read it), never a member a
/// computed key could name (an array's `indexOf`, its `@@iterator`).
fn spread_elems(m: &mut Model, s: NodeId) -> NodeId {
    m.spread_elems_of(s)
}

/// The key of internal slot `name`: `[[name]]`, as the promise's settled
/// value is `[[PromiseResult]]` (`promise_value`); a family's chain has no member
/// under it (`loads::family_load`).
pub(crate) fn internal_atom(m: &mut Model, name: &str) -> Atom {
    m.internal_atom(&format!("[[{name}]]"))
}

fn fresh_field_atom(m: &mut Model, f: &RealmFreshField) -> Atom {
    match f.data().and_then(|d| d.unique_symbol) {
        Some(i) => m.runtime_symbol_atom(i),
        None => m.atom(f.key()),
    }
}

fn step_key(m: &mut Model, st: &RealmSlotStep) -> Key {
    match st {
        RealmSlotStep::Field(k) => Key::Named(m.atom(k)),
        RealmSlotStep::FieldSymbol(i) => Key::Named(m.runtime_symbol_atom(*i)),
        RealmSlotStep::Internal(k) => Key::Named(internal_atom(m, k)),
        // Read back: any String key (the exclusion is the store's).
        RealmSlotStep::StrKey => Key::any(),
        RealmSlotStep::FieldArg(_)
        | RealmSlotStep::Elems
        | RealmSlotStep::Iterated
        | RealmSlotStep::OwnValues
        | RealmSlotStep::Proto => {
            unreachable!("an elements or value step has no key")
        }
    }
}

/// `v`'s values flow into `dst`.
fn flow(m: &mut Model, v: &Vals, dst: NodeId) {
    for &n in &v.nodes {
        if n != dst {
            m.edge(n, dst);
        }
    }
    for &s in &v.spread {
        m.cons(
            s,
            Cons::Load {
                key: Key::any(),
                dst,
                region: m.thrown,
            },
        );
    }
}

/// `call` into declared native `entry` with receiver token `t`: each
/// declared effect, in declaration order.
///
/// F4: the split `bind_via` makes for a program function: the effects
/// that use the receiver only through the values its node holds ([[Get]]
/// of a field, which runs each receiver's getter with that receiver; a
/// coercion; a callback handed it) run once per
/// (call, entry) on one receiver node (`Model::native_recv`) to which each
/// receiver token is added; the effects that depend on the token itself
/// (`token_dependent`) still run per token. An entry whose callback
/// results (`returned(n)`) both halves could name runs whole per token.
pub(crate) fn run_native(m: &mut Model, entry: &'static RealmEntry, t: Tok, call: CallId) {
    let dependent = entry.effects.iter().any(token_dependent);
    let calls = entry
        .effects
        .iter()
        .any(|e| matches!(e, RealmEffect::Calls { .. } | RealmEffect::GetOnce(_) | RealmEffect::Choose(_) | RealmEffect::Bind(_) | RealmEffect::SameObject { .. } | RealmEffect::StrictEqual { .. } | RealmEffect::GreaterThan { .. } | RealmEffect::IsInteger { .. } | RealmEffect::NumericStep { .. }));
    if dependent && calls {
        return run(m, entry, Some(t), None, call, None);
    }
    // Keyed by the entry, labelled as a per-token run's receiver
    // (`arr-recv`: a relay, not a heap holder, for `held_lengths` and the
    // value records).
    let (recv, made) = match m.native_recvs.get(&(call, entry.name)) {
        Some(&n) => (n, false),
        None => {
            let n = m.node_l("arr-recv");
            m.native_recvs.insert((call, entry.name), n);
            (n, true)
        }
    };
    m.add_tok(recv, t);
    if made {
        run_some(m, entry, None, Some(recv), None, call, None, &|e| !token_dependent(e));
    }
    if dependent {
        run_some(m, entry, Some(t), None, None, call, None, &token_dependent);
    }
}

/// `call` of declared native function value `f` (`declared_member`):
/// each declared effect, with `f` as the receiver token and as `callee`.
pub(crate) fn run_member(m: &mut Model, entry: &'static RealmEntry, f: Tok, call: CallId) {
    run(m, entry, Some(f), Some(f), call, None)
}

/// `new Name(...)` at `call` of a declared global constructor
/// (`declared_ctor`): each declared effect, with no receiver.
pub(crate) fn run_construct(m: &mut Model, entry: &'static RealmEntry, call: CallId) {
    run(m, entry, None, None, call, None)
}

/// `call` of a declared function whose declaration names `this`
/// (`declared_static_receiver`) on receiver `t`: each declared effect, with
/// `t` the receiver token, so what the body stores on `this` (node's
/// `EventEmitter.init`: `this._events = { __proto__: null }`) is `t`'s.
pub(crate) fn run_receiver(m: &mut Model, entry: &'static RealmEntry, t: Tok, call: CallId) {
    let mut unborn = Vec::new();
    this_field_stores(&entry.effects, &mut unborn);
    run_in(m, entry, Some(t), None, None, call, None, &|_| true, unborn)
}

/// `call` of a declared global function (`declared_function`): each
/// declared effect, with no receiver.
pub(crate) fn run_function(m: &mut Model, entry: &'static RealmEntry, call: CallId) {
    run(m, entry, None, None, call, None)
}

/// `super(...)` at `call` into declared constructor `entry`
/// (`declared_construct`): each declared effect, with no receiver, the
/// object it makes being `inst`, the instance under construction.
pub(crate) fn run_super_construct(
    m: &mut Model,
    entry: &'static RealmEntry,
    call: CallId,
    inst: Tok,
) {
    run(m, entry, None, None, call, Some(inst))
}

/// HOSTCTOR: `new I(..)` or `super(..)` at `call` into the [[Construct]]
/// of interface object `I` (`host::construct`): each declared effect, with
/// `this` and `result` the object made, `inst` (a fresh platform object of
/// `I.prototype` at `call`, or the instance under construction), which is
/// the call's result.
pub(crate) fn run_host_construct(m: &mut Model, entry: &'static RealmEntry, call: CallId, inst: Tok) {
    run(m, entry, Some(inst), None, call, Some(inst));
    ret_tok(m, call, inst);
}

/// HOSTCTOR: the platform object `new I(..)` makes at `call`, of host
/// prototype `proto` (`I.prototype`), as a `fresh(I.prototype)` result.
pub(crate) fn host_construct_birth(m: &mut Model, call: CallId, proto: &'static str) -> Tok {
    site_tmpl(m, call, proto)
}

fn run(
    m: &mut Model,
    entry: &'static RealmEntry,
    t: Option<Tok>,
    callee: Option<Tok>,
    call: CallId,
    new_target: Option<Tok>,
) {
    run_some(m, entry, t, None, callee, call, new_target, &|_| true)
}

/// `run` of the effects `pick` takes, the receiver node `recv` when given
/// (F4's shared node, its tokens the receivers), else a node holding `t`.
#[allow(clippy::too_many_arguments)]
fn run_some(
    m: &mut Model,
    entry: &'static RealmEntry,
    t: Option<Tok>,
    recv: Option<NodeId>,
    callee: Option<Tok>,
    call: CallId,
    new_target: Option<Tok>,
    pick: &dyn Fn(&RealmEffect) -> bool,
) {
    run_in(m, entry, t, recv, callee, call, new_target, pick, Vec::new())
}

#[allow(clippy::too_many_arguments)]
fn run_in(
    m: &mut Model,
    entry: &'static RealmEntry,
    t: Option<Tok>,
    recv: Option<NodeId>,
    callee: Option<Tok>,
    call: CallId,
    new_target: Option<Tok>,
    pick: &dyn Fn(&RealmEffect) -> bool,
    unborn: Vec<&'static str>,
) {
    crate::family_reach::run(m, entry.name);
    if let Some(p) = m.prof.as_mut() {
        let site = m.calls[call as usize].site;
        let (runs, sites) = p.natives.entry(entry.name).or_default();
        *runs += 1;
        sites.insert(site);
    }
    let mut run = Run {
        name: entry.name,
        t,
        callee,
        call,
        c: m.calls[call as usize].clone(),
        recv,
        returned: Vec::new(),
        locals: Vec::new(),
        yield_to: None,
        need: result_need(&entry.effects, new_target.is_some()),
        new_target,
        unborn,
    };
    run_block(m, &mut run, entry.effects.iter().filter(|e| pick(e)));
}

/// The constraint entry owns the invocation until the bound node admits the arm.
#[derive(Clone, Debug)]
pub(crate) struct DeclaredArm {
    run: Run,
    native: Option<Tok>,
    effects: &'static [RealmEffect],
}

impl DeclaredArm {
    pub(crate) fn install(mut self, m: &mut Model) {
        let call = self.run.call;
        let receiver = self.run.t;
        m.native_frame(call, self.native, receiver, |m| {
            m.per_token_nodes(|m| m.with_b(|m| run_block(m, &mut self.run, self.effects.iter())));
        });
    }
}

fn run_block(m: &mut Model, run: &mut Run, effects: impl Iterator<Item = &'static RealmEffect>) {
    let call = run.call;
    for e in effects {
        // Birth order: past the declaration's own store of `this.k` on this
        // path, `k` is no hole any more (`Run::unborn`).
        if let RealmEffect::Stores { dst, .. } = e
            && dst.root == RealmSlotRoot::This
            && let [RealmSlotStep::Field(k)] = &dst.steps[..]
        {
            run.unborn.retain(|u| *u != &**k);
        }
        match e {
            RealmEffect::Choose(block) => {
                let output = m.node_l("native-choice");
                let mut scope = run.clone();
                scope.yield_to = Some(output);
                run_block(m, &mut scope, block.iter());
                run.locals.push(output);
            }
            RealmEffect::Yield(o) => {
                let input = run.operand(m, o);
                m.edge(input, run.yield_to.expect("validated choice body"));
            }
            RealmEffect::Bind(o) => {
                let value = run.operand(m, o);
                run.locals.push(value);
            }
            RealmEffect::SameObject { left, right } | RealmEffect::StrictEqual { left, right } => {
                let a = run.operand(m, &RealmOperand::Slot(left.clone()));
                let b = run.operand(m, &RealmOperand::Slot(right.clone()));
                m.identity(a, IdentityRoute::StrictEq);
                m.identity(b, IdentityRoute::StrictEq);
                let dst = m.node_l("native-same-object");
                let same_binding = left == right && left.steps.is_empty()
                    && matches!(left.root, RealmSlotRoot::Local(_) | RealmSlotRoot::Arg(_) | RealmSlotRoot::This | RealmSlotRoot::Callee);
                let primitives = matches!(e, RealmEffect::StrictEqual { .. });
                let rule = Cons::SameObject { left: a, right: b, dst, same_binding, primitives };
                m.cons(a, rule);
                if a != b { m.cons(b, rule); }
                run.locals.push(dst);
            }
            RealmEffect::GreaterThan { left, right } => {
                let left = run.operand(m, &RealmOperand::Slot(left.clone()));
                let right = run.operand(m, &RealmOperand::Slot(right.clone()));
                let dst = m.node_l("native-greater-than");
                let reason = m.reason("ToPrimitive compare");
                let rule = Cons::GreaterThan { left, right, dst };
                for operand in [left, right] {
                    m.cons(operand, Cons::Implicit { reason, proto: Protocol::ToPrimitive, region: m.thrown });
                    m.cons(operand, rule);
                }
                run.locals.push(dst);
            }
            RealmEffect::IsInteger { slot, value } => {
                let src = run.operand(m, &RealmOperand::Slot(slot.clone()));
                let dst = m.node_l("native-is-integer");
                m.cons(src, Cons::IntegerEqual { value: *value, dst });
                run.locals.push(dst);
            }
            RealmEffect::NumericStep { slot, increment } => {
                let value = run.operand(m, &RealmOperand::Slot(slot.clone()));
                let reason = m.reason("ToNumeric");
                m.cons(value, Cons::Implicit { reason, proto: Protocol::ToPrimitive, region: m.thrown });
                let dst = m.node_l("native-numeric-step");
                m.cons(value, Cons::Arith { dst, other: NO_NODE });
                m.cons(value, Cons::Range {
                    op: RangeOp::Step(if *increment { 1 } else { -1 }),
                    other: NO_NODE, dst, right: false,
                });
                run.locals.push(dst);
            }
            RealmEffect::When { local, kind, effects } => {
                let bound = run.locals[usize::from(*local)];
                let narrowed = m.node_l("native-arm-value");
                let mut frame = run.clone();
                frame.locals[usize::from(*local)] = narrowed;
                let native = m.native_callees.last().and_then(|&(c, function, _)| (c == call).then_some(function));
                m.declared_arm(bound, *kind, narrowed, DeclaredArm { run: frame, native, effects });
            }
            RealmEffect::GetOnce(s) => {
                let value = run.node(m, s).unwrap_or_else(|| m.node_l("native-get"));
                // Birth order (`Run::unborn`): before the declaration's own
                // store, the receiver's key is the birth hole.
                if s.root == RealmSlotRoot::This
                    && matches!(&s.steps[..], [RealmSlotStep::Field(k)] if run.unborn.contains(&&**k))
                {
                    m.add_prim(value, prim::UNDEF);
                }
                run.locals.push(value);
            }
            RealmEffect::Reads(ss) => {
                for s in ss.iter() {
                    match &s.steps[..] {
                        // A field read at any depth: its load runs the getter.
                        [.., RealmSlotStep::Field(_) | RealmSlotStep::FieldArg(_)] => {
                            run.slot(m, s);
                        }
                        // The elements of a value read off a slot
                        // (`elems(field(arg(0), pathname))`): a load of any
                        // key on those values, which runs their getters.
                        [_, .., RealmSlotStep::Elems] => {
                            let v = run.slot(m, s);
                            let ek = m.elem_key();
                            let dst = m.node_l("native-elems-read");
                            for n in v.spread {
                                m.cons(n, Cons::Load { key: ek, dst, region: m.thrown });
                            }
                        }
                        // A bare slot or its elements: the ordinary chain
                        // reach of the receiver.
                        _ => {}
                    }
                }
            }
            RealmEffect::UtilFormat(RealmFormatArgs::Rest(rest)) => {
                crate::host::format::util_format(m, call, run.name, *rest);
            }
            RealmEffect::StoresFresh => {}
            // E6: the values of `proto` become the [[Prototype]] of the
            // objects of `obj` (`util.inherits`: Object.setPrototypeOf(
            // ctor.prototype, superCtor.prototype)).
            RealmEffect::SetsProto { obj, proto } => {
                if let (Some(o), Some(p)) = (run.node(m, obj), run.node(m, proto)) {
                    let reason = m.reason(&format!("E6 {} sets a prototype", run.name));
                    super::object_statics::set_prototype_of(m, o, p, reason);
                }
            }
            // A byte copy into the slot's byte views: an element read of a
            // typed array already carries its element type
            // (`typed_array_elem_prim`, ECMA-262 10.4.5.15) and no [[Set]]
            // runs, so nothing flows; the slot's values are not kept.
            RealmEffect::StoresBytes(_) => {}
            // The body compares the slot's values by identity:
            // recorded for the value-record derive only.
            RealmEffect::Identity(s) if m.value_records => {
                let v = run.slot(m, s);
                for n in v.nodes {
                    m.identity(n, IdentityRoute::Native);
                }
                if !v.spread.is_empty() {
                    let n = m.node_l("native-identity");
                    flow(
                        m,
                        &Vals {
                            nodes: vec![],
                            spread: v.spread,
                        },
                        n,
                    );
                    m.identity(n, IdentityRoute::Native);
                }
            }
            RealmEffect::Identity(_) => {}
            RealmEffect::AsyncResource(s) => {
                if let Some(n) = run.node(m, s) {
                    super::async_resource(m, n, run.name);
                }
            }
            RealmEffect::Escapes(s) => {
                if let Some(n) = run.node(m, s) {
                    let reason = m.reason(&format!(
                        "{} hands its {} to unknown code",
                        run.name,
                        slot_text(s)
                    ));
                    m.sink_node(n, reason);
                }
            }
            RealmEffect::Coerce { slot, protocol: p } => {
                // THROW-EXTENT: the native coerces during its call.
                let ext = m.extent_region(m.calls[call as usize].region);
                let v = run.slot(m, slot);
                let reason = m.reason(&format!("{} coerces its {}", run.name, slot_text(slot)));
                let proto = protocol(*p);
                for n in v.nodes {
                    m.cons(
                        n,
                        Cons::Implicit {
                            reason,
                            proto,
                            region: ext,
                        },
                    );
                }
                if !v.spread.is_empty() {
                    let n = m.node_l("native-elems");
                    flow(
                        m,
                        &Vals {
                            nodes: vec![],
                            spread: v.spread,
                        },
                        n,
                    );
                    m.cons(
                        n,
                        Cons::Implicit {
                            reason,
                            proto,
                            region: ext,
                        },
                    );
                }
            }
            // `constructs(slot, args)`: [[Construct]] of the slot's values
            // (`new server[kIncomingMessage](socket)`); the object is
            // `returned(N)`, one per run, so a later operand naming it
            // names the same object.
            RealmEffect::Calls { callee, args, host, construct: true, .. } => {
                let ret = match run.node(m, callee) {
                    Some(ctor) => {
                        let args: Vec<NodeId> = args
                            .iter()
                            .map(|a| match a {
                                RealmOperand::Slot(s) => run
                                    .channel(m, s)
                                    .unwrap_or_else(|| run.operand(m, a)),
                                _ => run.operand(m, a),
                            })
                            .collect();
                        let thrown = match host {
                            true => m.host_report,
                            false => m.extent_region(m.calls[call as usize].region),
                        };
                        super::collections::cb_construct_in(m, call, ctor, args, thrown)
                    }
                    None => run.unpassed_returned(m),
                };
                run.returned.push(ret);
            }
            RealmEffect::Calls { callee, this, args, host, if_callable, construct: false } => {
                let checked = if_callable.map(|i| {
                    let n = run.operand(m, &args[usize::from(i)]);
                    let dst = m.node_l("native-callable");
                    m.cons(n, Cons::CallableValues { dst });
                    (usize::from(i), dst)
                });
                let target = if let Some((_, callback)) = checked {
                    // Validation requires field(this, key) or field(result, key). Even
                    // reading the method can run a getter, so gate the receiver before
                    // the property lookup.
                    let from = match callee.root {
                        RealmSlotRoot::This => run.recv(m),
                        root => {
                            let v = run.root(m, root);
                            let n = m.node_l("native-registration-holder");
                            flow(m, &v, n);
                            n
                        }
                    };
                    let dst = m.node_l("native-registration-receiver");
                    m.cons(callback, Cons::Guard { test: crate::model::guard::TRUTHY, from, dst });
                    let key = step_key(m, &callee.steps[0]);
                    let method = m.node_l("native-registration-method");
                    m.cons(dst, Cons::Load { key, dst: method, region: m.thrown });
                    Some(method)
                } else {
                    run.node(m, callee)
                };
                let ret = match target {
                    Some(cb) => {
                        let this = run.this_arg(m, this);
                        // A last bare `rest(N)` (`Function.prototype.call`'s
                        // forwarding) or `spread(slot)` (HOSTSURF decision c):
                        // the callee's parameters from there read the call's
                        // arguments from N on, or the slot's elements.
                        let (args, last) = match args.split_last() {
                            Some((RealmOperand::Slot(s), init))
                                if s.steps.is_empty() && matches!(s.root, RealmSlotRoot::Rest(_)) =>
                            {
                                (init, Some(s))
                            }
                            Some((RealmOperand::Spread(s), init)) => (init, Some(s)),
                            _ => (&args[..], None),
                        };
                        let first_literal = match args.first() {
                            Some(RealmOperand::Str(value)) => Some(m.atom(value)),
                            _ => None,
                        };
                        let mut args: Vec<NodeId> = args
                            .iter()
                            .enumerate()
                            .map(|(i, a)| match a {
                                _ if checked.is_some_and(|(pos, _)| pos == i) => checked.unwrap().1,
                                RealmOperand::Slot(s) => run
                                    .channel(m, s)
                                    .unwrap_or_else(|| run.operand(m, a)),
                                _ => run.operand(m, a),
                            })
                            .collect();
                        let mut spread = Vec::new();
                        if let Some(s) = last {
                            run.spread_into(m, s, &mut args, &mut spread);
                        }
                        {
                            // A declared effect says nothing of when the
                            // callback runs: its throws stay program-wide,
                            // but for `throws = host` (a later task, or a
                            // listener whose throw the host reports).
                            let thrown = match host {
                                true => m.host_report,
                                false => m.extent_region(m.calls[call as usize].region),
                            };
                            cb_call_spread_in(m, call, cb, this, args, spread, thrown, first_literal)
                        }
                    }
                    None => run.unpassed_returned(m),
                };
                run.returned.push(ret);
            }
            // A store under a key: into the objects of the slot the last
            // step is taken in (`islot(islot(this, signal), reason)`: the
            // receiver's signal).
            RealmEffect::Stores { src, dst, interface }
                if matches!(
                    dst.steps.last(),
                    Some(
                        RealmSlotStep::Field(_) | RealmSlotStep::FieldSymbol(_)
                            | RealmSlotStep::FieldArg(_)
                            | RealmSlotStep::Internal(_)
                            | RealmSlotStep::StrKey
                    )
                ) =>
            {
                let [inner @ .., st] = &*dst.steps else {
                    unreachable!("the guard matched a key step")
                };
                // A built-in given fewer arguments than it reads behaves as
                // if each missing one were `undefined` (ECMA-262 18,
                // ECMAScript Standard Built-in Objects): `s.cancel()` stores
                // `undefined` as the cancel reason.
                let value = match src {
                    RealmOperand::Slot(s) => match run.node(m, s) {
                        Some(v) => v,
                        None if s.steps.is_empty() && matches!(s.root, RealmSlotRoot::Arg(_)) => {
                            run.operand(m, src)
                        }
                        None => continue,
                    },
                    // Rule EE-STORE: a map a declaration makes as the
                    // receiver's own `_events` (node's `EventEmitter.init`:
                    // `this._events = { __proto__: null }`) is that emitter's
                    // map, paired with it as a native emitter's layout map is
                    // (`events_field`, `native_protocol::ee_events_birth`).
                    o @ RealmOperand::Fresh { .. }
                        if dst.root == RealmSlotRoot::This
                            && inner.is_empty()
                            && matches!(st, RealmSlotStep::Field(k) if *k == "_events")
                            && run.t.is_some() =>
                    {
                        let owner = run.t.expect("guarded");
                        let at = m.node_l("native-events");
                        run.events_field(m, owner, at, o);
                        at
                    }
                    other => run.operand(m, other),
                };
                // `interface`: only the platform objects of that interface
                // type are kept (`host::effects::is`).
                let value = match interface {
                    Some(i) => crate::host::effects::is(m, value, i),
                    None => value,
                };
                if let (RealmSlotRoot::Callee, [], RealmSlotStep::Internal(k)) =
                    (dst.root, inner, st)
                {
                    if k != CALLEE_SELF {
                        let at = run.callee_slot(m, k);
                        m.edge(value, at);
                        continue;
                    }
                }
                let base = if inner.is_empty() {
                    run.root(m, dst.root).nodes
                } else {
                    let of = RealmSlot {
                        root: dst.root,
                        steps: Cow::Owned(inner.to_vec()),
                    };
                    run.node(m, &of).into_iter().collect()
                };
                if let RealmSlotStep::FieldArg(i) = st {
                    let idx = run.argument_key(m, *i);
                    for o in base {
                        let site = m.anon_post_site("declared computed store");
                        m.stores[site as usize].key_value = Some(idx);
                        m.cons(idx, Cons::StoreIndexed { o, src: value, site, shape: 0, region: m.thrown });
                    }
                    continue;
                }
                // `strkey(this)` (a Web Storage item, perry-runtime
                // web_storage.rs `sync_named_property`): the String
                // ToString(value) makes, under any String key but an own
                // member name of the declaring method's prototype (the
                // runtime's reserved names: Storage.prototype's members and
                // its `length`); never the value itself.
                let (key, value) = match st {
                    RealmSlotStep::StrKey => {
                        let holder = run.name.rsplit_once('.').map_or("", |(h, _)| h);
                        let names: Vec<String> = super::members::realm_entry(holder)
                            .map(|e| {
                                e.own
                                    .iter()
                                    .filter(|p| !p.symbol)
                                    .map(|p| p.key.to_string())
                                    .collect()
                            })
                            .unwrap_or_default();
                        let s = m.node_l("native-strkey");
                        m.add_prim(s, crate::model::prim::STR);
                        (Key::Any(m.except_shape(names)), s)
                    }
                    _ => (step_key(m, st), value),
                };
                // The runtime's own [[Set]] (no program store site: rule
                // EE-STORE escapes a map only a program stores as an
                // `_events`, `native_protocol::ee_store`).
                for n in base {
                    let site = m.anon_birth_site("declared store");
                    m.cons(
                        n,
                        Cons::Store {
                            key,
                            src: value,
                            site,
                            region: m.thrown,
                        },
                    );
                }
            }
            RealmEffect::Stores { src, dst, interface } => {
                // A store into the receiver's elements writes the Array.
                if let (RealmSlotRoot::This, Some(t)) = (dst.root, run.t) {
                    m.arr_written(t);
                    m.len_event(t, run.call, true);
                }
                let v = match (src, interface) {
                    // Slot sources keep their spread when no conversion is requested.
                    (RealmOperand::Slot(s), None) => run.slot(m, s),
                    (_, interface) => {
                        let value = run.operand(m, src);
                        let kept = match interface {
                            Some(i) => crate::host::effects::is(m, value, i),
                            None => value,
                        };
                        Vals { nodes: vec![kept], spread: Vec::new() }
                    }
                };
                // Rule W10-IDX: a store into the receiver's elements is a
                // [[Set]] under an index key (`Model::array_like_put`),
                // never one under any String key of a receiver that keeps
                // no elements in its any-key field.
                let d = match (dst.root, &*dst.steps, run.t) {
                    (RealmSlotRoot::This, [RealmSlotStep::Elems], Some(t)) => {
                        Some(m.array_like_put(t))
                    }
                    _ => run.node(m, dst),
                };
                if let Some(d) = d {
                    flow(m, &v, d);
                }
            }
            RealmEffect::Throws(o) => {
                let error = run.operand(m, o);
                m.edge(error, run.c.region);
            }
            RealmEffect::Returns(o) => {
                let o = native_exact_result(m, run.name, &run.c, o);
                run.returns(m, o)
            }
            RealmEffect::Open => unreachable!("interpretable() refused open"),
        }
    }
}

/// The one member of the declared result union `o` a call `c` of realm
/// function `name` returns, when its arguments fix it: node's fs
/// readFileSync, readlinkSync and mkdtempSync return a string for an
/// encoding and a Buffer for none or `"buffer"` (getOptions; `buffer` is
/// the Buffer encoding). A string literal second argument (a `STRLIT`
/// source, which never holds another value) other than `"buffer"` picks
/// the string; no second argument, or `"buffer"`, picks the Buffer. Any
/// other argument keeps the whole union. node's crypto.randomBytes returns
/// its Buffer for one argument and `undefined` for two or more (the callback
/// form, perry-stdlib random.rs: the dispatcher picks the form by the
/// argument count), so a call without a spread argument picks by its count.
fn native_exact_result<'o>(
    m: &Model,
    name: &str,
    c: &CallSite,
    o: &'o RealmOperand,
) -> &'o RealmOperand {
    const ENCODED: [&str; 3] = [
        "node:fs.readFileSync",
        "node:fs.readlinkSync",
        "node:fs.mkdtempSync",
    ];
    let RealmOperand::Union(us) = o else {
        return o;
    };
    if !c.spread.is_empty() {
        return o;
    }
    if name == "node:crypto.randomBytes" {
        let undefined = c.args.len() >= 2;
        return us
            .iter()
            .find(|u| matches!(u, RealmOperand::Prim(_)) == undefined)
            .unwrap_or(o);
    }
    if !ENCODED.contains(&name) {
        return o;
    }
    let string = match c.args.get(1) {
        None => false,
        Some(&n) if m.labels[n as usize] == "STRLIT" => {
            let Some(a) = m.str_literals.iter().find(|(_, v)| **v == n).map(|(a, _)| *a) else {
                return o;
            };
            m.atoms[a as usize] != "buffer"
        }
        Some(_) => return o,
    };
    us.iter()
        .find(|u| matches!(u, RealmOperand::Prim(_)) == string)
        .unwrap_or(o)
}

/// A program [[Set]] of key `key` on `t`, a declared fresh object
/// (`builtins::declared_box`) whose prototype P declares a method storing
/// into `strkey(this)` (`Storage.prototype.setItem`): WebIDL 3.9.2's named
/// property setter, as perry-runtime runs it (web_storage.rs: a String key
/// set on a Storage object is setItem): that method's coercion of the
/// stored argument (ToString: program `toString` / `valueOf` may run) and
/// a String under the key unless it is one of P's own names (the runtime
/// keeps the item off the object then). `None`: no such method; else the
/// key and value the store writes, `None` inside when it writes nothing.
pub(crate) fn strkey_set(
    m: &mut Model,
    t: Tok,
    key: Key,
    src: NodeId,
) -> Option<Option<(Key, NodeId)>> {
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return None;
    };
    let TmplKind::BObj { what, .. } = m.tmpls[tm as usize].kind else {
        return None;
    };
    let holder = super::members::realm_entry(what)?;
    let (entry, arg) = holder.own.iter().find_map(|o| {
        let RealmOwnValue::Reference(r) = o.value else {
            return None;
        };
        let (owner, name) = r.rsplit_once('.')?;
        let e = declared_at(owner, name)?;
        e.effects.iter().find_map(|f| match f {
            RealmEffect::Stores { src: RealmOperand::Slot(src), dst, .. }
                if dst.root == RealmSlotRoot::This
                    && matches!(&*dst.steps, [RealmSlotStep::StrKey]) =>
            {
                Some((e, src.root))
            }
            _ => None,
        })
    })?;
    for f in entry.effects.iter() {
        if let RealmEffect::Coerce { slot, protocol: p } = f {
            if slot.root == arg && slot.steps.is_empty() {
                let reason = m.reason(&format!("{} coerces its {}", entry.name, slot_text(slot)));
                let proto = protocol(*p);
                m.cons(
                    src,
                    Cons::Implicit {
                        reason,
                        proto,
                        region: m.thrown,
                    },
                );
            }
        }
    }
    let names: Vec<String> = holder
        .own
        .iter()
        .filter(|o| !o.symbol)
        .map(|o| o.key.to_string())
        .collect();
    let key = match key {
        Key::Named(a) if names.iter().any(|n| *n == m.atoms[a as usize]) => return Some(None),
        Key::Named(a) => Key::Named(a),
        Key::Any(_) => Key::Any(m.except_shape(names)),
    };
    let s = m.node_l("native-strkey");
    m.add_prim(s, crate::model::prim::STR);
    Some(Some((key, s)))
}

fn slot_text(s: &RealmSlot) -> String {
    let mut out = match s.root {
        RealmSlotRoot::LastArg => "last_arg".to_string(),
        RealmSlotRoot::This => "this".to_string(),
        RealmSlotRoot::Arg(i) => format!("arg({i})"),
        RealmSlotRoot::Rest(i) => format!("rest({i})"),
        RealmSlotRoot::Result => "result".to_string(),
        RealmSlotRoot::Local(i) => format!("local({i})"),
        RealmSlotRoot::Returned(i) => format!("returned({i})"),
        RealmSlotRoot::Thrown(i) => format!("thrown({i})"),
        RealmSlotRoot::Callee => "callee".to_string(),
        RealmSlotRoot::Native(p) => format!("native({})", p.0),
        RealmSlotRoot::Pool(p) => format!("pool({})", p.0),
    };
    for st in s.steps.iter() {
        out = match st {
            RealmSlotStep::Elems => format!("elems({out})"),
            RealmSlotStep::Iterated => format!("iterated({out})"),
            RealmSlotStep::OwnValues => format!("values({out})"),
            RealmSlotStep::StrKey => format!("strkey({out})"),
            RealmSlotStep::Proto => format!("proto({out})"),
            RealmSlotStep::Field(k) => format!("field({out}, {k})"),
            RealmSlotStep::FieldSymbol(i) => format!("field({out}, symbol({i}))"),
            RealmSlotStep::FieldArg(i) => format!("field({out}, arg({i}))"),
            RealmSlotStep::Internal(k) => format!("islot({out}, {k})"),
        };
    }
    out
}

/// Switch of the URL mapping in `fresh`: `PERRY_FACTS_URLFRESH=0` off.
fn url_fresh_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_URLFRESH").as_deref() != Ok("0"))
}
