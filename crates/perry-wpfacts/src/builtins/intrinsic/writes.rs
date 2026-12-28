//! Writes to intrinsics: whether a program or unknown store reached an
//! intrinsic member, and the replay of a miss.

use super::typed_chain;
use crate::builtins::*;

/// May key `a` have been written onto a builtin prototype (`Object.prototype`
/// stands for every one of them here): a store, an accessor, a delete or a
/// reach into unmodeled code on it, another unit's such write, or a store
/// into ⊤ (a ⊤ value may be any builtin prototype: `native_written`)?
/// Until then the intrinsic's description (`members`) decides what a
/// builtin object or primitive reads under `a`.
pub fn intrinsic_written(m: &mut Model, a: Atom) -> bool {
    let op = m.tok(TokKind::ObjectProto);
    native_written(m, op, a)
}

/// Key `a` is absent on the intrinsic chain of a builtin object or
/// primitive: recorded, so that the lookup runs as an opaque member if the
/// key turns out written onto a builtin prototype later in the solve
/// (`replay_native_missing`). `false`: it may be written already, the
/// caller gives the opaque answer now.
pub(in crate::builtins) fn intrinsic_miss(m: &mut Model, a: Atom, miss: NativeMiss) -> bool {
    if m.diagnostic.as_ref().is_some_and(|d| d.census.is_some()) {
        let op = m.tok(TokKind::ObjectProto);
        m.census_native_read(op, a, miss);
    }
    let op = m.tok(TokKind::ObjectProto);
    let written = match miss {
        NativeMiss::Lookup(_, _) => native_accessor_written(m, op, a),
        _ => native_written(m, op, a),
    };
    if written {
        return native_protocol::answer_stored(m, op, a, miss);
    }
    if let NativeMiss::Lookup(dst, setter) = miss {
        native_accessor_known(m, op, a, dst, setter);
    }
    m.native_missing.push((op, a, miss));
    true
}

/// [`intrinsic_miss`] for a lookup on the chain of a value of family `fam`
/// (a collection of kind `what`): a final read (`members::locked_read`,
/// DEC 250) is never written and needs no replay.
pub(in crate::builtins) fn intrinsic_unwritten(
    m: &mut Model,
    fam: Family,
    what: Option<&str>,
    a: Atom,
    miss: NativeMiss,
) -> bool {
    intrinsic_unwritten_for(m, None, fam, what, a, miss)
}

/// [`intrinsic_unwritten`] for receiver `t` (`intrinsic_miss_for`).
pub(in crate::builtins) fn intrinsic_unwritten_for(
    m: &mut Model,
    t: Option<Tok>,
    fam: Family,
    what: Option<&str>,
    a: Atom,
    miss: NativeMiss,
) -> bool {
    let holder = if fam == Family::Array
        || (fam == Family::Box && what.map(members::box_chain) == Some(members::BoxChain::Array))
    {
        Some(NativeFamily::Array.chain_holder())
    } else {
        what.or((fam == Family::Error).then_some("Error"))
    };
    members::locked_read(fam, what, &m.atoms[a as usize])
        || intrinsic_miss_for(m, t, holder, a, miss)
}

/// [`intrinsic_miss`] for a lookup that passes the own prototype of builtin
/// kind `holder` (`TmplKind::BObj::what`, `Array` for an array) before
/// `Object.prototype`: that prototype and every native prototype past it
/// ([`native_chain`]) are asked under their own identity
/// (`TokKind::NativeProto`), so a write onto any of them, or unknown code
/// holding the realm where the lock admits the store (`realm_replaced`),
/// reaches this lookup, and `Object.prototype` stays under its lock.
pub(crate) fn intrinsic_miss_on(
    m: &mut Model,
    holder: Option<&str>,
    a: Atom,
    miss: NativeMiss,
) -> bool {
    intrinsic_miss_for(m, None, holder, a, miss)
}

/// [`intrinsic_miss_on`] for receiver `t`: a typed array asks the concrete
/// prototypes of its own kind (`typed_chain::holders`).
pub(crate) fn intrinsic_miss_for(
    m: &mut Model,
    t: Option<Tok>,
    holder: Option<&str>,
    a: Atom,
    miss: NativeMiss,
) -> bool {
    if let Some(what) = holder {
        let names = typed_chain::holders(m, t, what);
        if !miss_on_holders(m, &names, a, &miss) {
            return false;
        }
    }
    intrinsic_miss(m, a, miss)
}

/// Ask each native prototype of `names` about key `a`; `false`: one holds a
/// value no record names. The prototypes are asked, not held
/// (`Model::tok_asked`).
pub(super) fn miss_on_holders(m: &mut Model, names: &[String], a: Atom, miss: &NativeMiss) -> bool {
    for name in names {
        let np = m.tok_asked(TokKind::native_proto(name));
        let written = match miss {
            NativeMiss::Lookup(_, _) => native_accessor_written(m, np, a),
            _ => native_written(m, np, a),
        };
        if written {
            if !native_protocol::answer_stored(m, np, a, *miss) {
                return false;
            }
        } else {
            m.native_missing.push((np, a, *miss));
        }
    }
    true
}
