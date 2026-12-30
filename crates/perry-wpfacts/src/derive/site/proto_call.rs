//! R-PROTO-CALL: the one body a named method call runs when its method sits on
//! a prototype object.

use super::*;
use crate::bindings::{BodyRef, bodies_of_fns};

/// The body of the call `o.k(..)` of a `T0Mono` / `T0Set` site over the
/// receivers `toks`: every receiver is a program object that finds `k` as a
/// data property of an object on its prototype chain, never as its own
/// (`lookup_holders`: OrdinaryGet, ECMA-262 10.1.8.1; the key is there at
/// every read, `present_from_start`), and every holder's `k` holds function
/// objects of this one function expression and nothing else. The [[Get]] then
/// runs no code and its value is known, so the call (13.3.6.2, 10.2.1) is a
/// call of that body with the receiver as `this`. The body is plain: no rest
/// parameter and no `arguments`. `None` when any of it is not proven.
///
/// A store of another function to `k`, wherever it runs (an argument of the
/// call included), is in the holder's node: two bodies, `None`.
pub(super) fn proto_body(
    m: &Model,
    by_id: &FxHashMap<TmplId, &TemplateFacts>,
    key: &str,
    atom: Atom,
    toks: &[Tok],
) -> Option<BodyRef> {
    let mut fns: FxHashSet<FnIdx> = FxHashSet::default();
    for &t in toks {
        let TokKind::Obj(tm, _) = m.toks[t as usize] else {
            return None;
        };
        for (h, n) in lookup_holders(m, by_id.get(&tm)?, t, key, atom).ok()? {
            let node = &m.nodes[n as usize];
            if h == t || node.prim != 0 || node.dropped() {
                return None;
            }
            for v in node.pts.to_sorted() {
                let TokKind::Func(f, _) = m.toks[v as usize] else {
                    return None;
                };
                fns.insert(f);
            }
        }
    }
    match bodies_of_fns(m, fns.into_iter()).as_slice() {
        [b] if b.closure && b.plain => Some(b.clone()),
        _ => None,
    }
}
