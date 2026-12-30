//! What the effects of a declaration name: the receiver, the callee, a result.
use super::*;

pub(super) fn names_this(effects: &[RealmEffect]) -> bool {
    names_root(effects, RealmSlotRoot::This)
}

/// The one internal slot of a closure native's value (`islot(callee, self)`):
/// the object whose declaration installed it (`Native::Member::holder`).
pub(super) const CALLEE_SELF: &str = "self";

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
pub(super) fn result_need(effects: &[RealmEffect], ctor: bool) -> u32 {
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
                .chain(
                    fields
                        .iter()
                        .filter_map(RealmFreshField::data)
                        .chain(slots.iter())
                        .map(|f| operand(&f.value)),
                )
                .fold(0, |a, b| a | b),
            RealmOperand::Promise { value, reject } => value
                .iter()
                .chain(reject.iter())
                .map(operand)
                .fold(0, |a, b| a | b),
            RealmOperand::Species {
                of, args, elems, ..
            } => {
                slot(of)
                    | args
                        .iter()
                        .map(operand)
                        .chain(elems.iter().map(slot))
                        .fold(0, |a, b| a | b)
            }
            RealmOperand::Array { items: us, .. }
            | RealmOperand::Union(us)
            | RealmOperand::Or(us) => us.iter().map(operand).fold(0, |a, b| a | b),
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
pub(super) fn declares_result(effects: &[RealmEffect]) -> bool {
    effects.iter().any(|e| matches!(e, RealmEffect::Returns(_)))
        || names_root(effects, RealmSlotRoot::Result)
}

pub(super) fn names_root(effects: &[RealmEffect], root: RealmSlotRoot) -> bool {
    let slot = |s: &RealmSlot| {
        s.root == root
            || s.steps.iter().any(
                |st| matches!(st, RealmSlotStep::FieldArg(i) if root == RealmSlotRoot::Arg(*i)),
            )
    };
    effects
        .iter()
        .any(|e| effect_names(e, &slot, root == RealmSlotRoot::This))
}

/// Whether effect `e` names a slot `slot` takes; `this_tok`: whether
/// `bound` and `species(...)` (both made from the receiver token itself:
/// BoundFunctionCreate's target, ArraySpeciesCreate's constructor lookup)
/// count as naming one.
pub(super) fn effect_names(
    e: &RealmEffect,
    slot: &dyn Fn(&RealmSlot) -> bool,
    this_tok: bool,
) -> bool {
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
                        .iter()
                        .filter_map(RealmFreshField::data)
                        .chain(slots.iter())
                        .any(|f| operand(&f.value, slot, this_tok))
            }
            RealmOperand::Promise { value, reject } => value
                .iter()
                .chain(reject.iter())
                .any(|v| operand(v, slot, this_tok)),
            RealmOperand::Native(_) | RealmOperand::Namespace(_) => false,
            // A species slot names `this` (`interpretable`).
            RealmOperand::Species {
                of, args, elems, ..
            } => {
                this_tok
                    || slot(of)
                    || args.iter().any(|a| operand(a, slot, this_tok))
                    || elems.iter().any(slot)
            }
            RealmOperand::Array { items: us, .. }
            | RealmOperand::Union(us)
            | RealmOperand::Or(us) => us.iter().any(|u| operand(u, slot, this_tok)),
            // BoundFunctionCreate binds the receiver.
            RealmOperand::Bound => this_tok,
            RealmOperand::Json
            | RealmOperand::RuntimeError
            | RealmOperand::Unknown
            | RealmOperand::Never
            | RealmOperand::Clone(RealmCloneOf::Any(_)) => false,
            RealmOperand::Is { slot: s, .. }
            | RealmOperand::Spread(s)
            | RealmOperand::Clone(RealmCloneOf::Slot(s)) => slot(s),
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
        RealmEffect::SameObject { left, right }
        | RealmEffect::StrictEqual { left, right }
        | RealmEffect::GreaterThan { left, right } => slot(left) || slot(right),
        RealmEffect::IsInteger { slot: s, .. } | RealmEffect::NumericStep { slot: s, .. } => {
            slot(s)
        }
        RealmEffect::When { effects, .. } => {
            effects.iter().any(|e| effect_names(e, slot, this_tok))
        }
        RealmEffect::GetOnce(s) => slot(s),
        RealmEffect::Reads(ss) => ss.iter().any(slot),
        RealmEffect::UtilFormat(RealmFormatArgs::Rest(rest)) => slot(&RealmSlot {
            root: RealmSlotRoot::Rest(*rest),
            steps: Cow::Borrowed(&[]),
        }),
        RealmEffect::Coerce { slot: s, .. } => slot(s),
        RealmEffect::Calls {
            callee, this, args, ..
        } => slot(callee) || operand(this) || args.iter().any(operand),
        RealmEffect::Stores { src, dst, .. } => operand(src) || slot(dst),
        RealmEffect::SetsProto { obj, proto } => slot(obj) || slot(proto),
        RealmEffect::Escapes(s)
        | RealmEffect::AsyncResource(s)
        | RealmEffect::Identity(s)
        | RealmEffect::StoresBytes(s)
        | RealmEffect::Detaches(s)
        | RealmEffect::TransferList(s) => slot(s),
        RealmEffect::Returns(o) | RealmEffect::Throws(o) => operand(o),
        RealmEffect::StoresFresh | RealmEffect::Open => false,
    }
}

/// Set.prototype bodies read [[SetData]] directly. The collection model
/// keeps those entries in the Set token's element node, including additions
/// made by a reentrant callback.
pub(super) fn set_data(s: &RealmSlot) -> bool {
    s.root == RealmSlotRoot::This
        && matches!(&*s.steps, [RealmSlotStep::Internal(k)] if k == "SetData")
}

/// F4: whether effect `e` depends on the receiver token itself, not only
/// on the values a receiver node holds: the receiver's elements
/// (`elems(this)`, rule W10-IDX: `Model::array_like_elems` /
/// `array_like_put` of the token; `got(this)`: `Model::index_get`), a store into the receiver that is no
/// keyed [[Set]] (it writes the Array: `arr_written`, `len_event`),
/// `returns(this)` (the call returns the token, `ret_tok`), and `bound` /
/// `species(this, ...)` (made from the token).
pub(super) fn token_dependent(e: &RealmEffect) -> bool {
    let elems = |s: &RealmSlot| {
        set_data(s)
            || (s.root == RealmSlotRoot::This
                && matches!(
                    s.steps.first(),
                    Some(RealmSlotStep::Elems | RealmSlotStep::Got)
                ))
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
                        RealmSlotStep::Field(_)
                            | RealmSlotStep::FieldSymbol(_)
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
