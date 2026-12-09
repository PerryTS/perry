//! HASOWN7 PURE-READ: a named read whose evaluation runs no code and
//! completes normally.
use super::{builtin_protos_unwritten, object_proto_unwritten};
use crate::model::{Atom, Model, Tok, TokKind, TOP};

/// Is a named read of key `a` over the receiver tokens `toks` (every copy
/// of the site united), primitives `prim` and `dropped` (a source left a
/// value out) pure: its [[Get]] (10.1.8.1 OrdinaryGet) finds an own data
/// property of the receiver, so no getter, Proxy trap or ToObject runs and
/// nothing throws?
///
/// Whole program only (no unit mode, no unseen module, whose writes the
/// solve does not replay). The receiver holds no primitive (`undefined`
/// throws, a primitive's family member is another proof), no ⊤ and no
/// Proxy, left nothing out, and every token that is not a closed marker
/// (at least one) is
/// - G: the global object, the key a realm-declared own data property of
///   %Global% no store reaches (`builtins::global_declared_unwritten`);
/// - B: a builtin namespace, the key its own static function or a
///   constructor's `prototype`, unwritten (`builtins::ns_pure_member`);
/// - P: %Object.prototype%, the key one of its builtin methods
///   (`members::object_proto_method`), unwritten: no program field
///   (`object_proto_unwritten`), and no store, redefinition or accessor on
///   a builtin prototype, by the program or through ⊤, unless the DEC 250
///   lock makes the read final (`builtin_protos_unwritten`).
pub(crate) fn pure_read(m: &Model, a: Atom, toks: &[Tok], prim: u16, dropped: bool) -> bool {
    if m.unit_mode || m.unseen_module_runs || m.aborted || m.is_private_atom(a) {
        return false;
    }
    if prim != 0 || dropped || toks.contains(&TOP) {
        return false;
    }
    let mut any = false;
    for &t in toks {
        if m.closed_marker(t) {
            continue;
        }
        any = true;
        let pure = match m.toks[t as usize] {
            TokKind::Builtin(_) if crate::builtins::global_object(m, t) => {
                crate::builtins::global_declared_unwritten(m, t, a)
            }
            TokKind::Builtin(ns) => crate::builtins::ns_pure_member(m, t, ns, a),
            TokKind::ObjectProto => {
                crate::builtins::members::object_proto_method(&m.atoms[a as usize])
                    && object_proto_unwritten(m, a)
                    && builtin_protos_unwritten(m, None, a).is_ok()
            }
            _ => false,
        };
        if !pure {
            return false;
        }
    }
    any
}
