//! MAPMIXED R-KIND-ARM: the Map arm of a call site whose receiver mixes
//! realm-born Maps with ordinary objects (`SiteFacts::map_arm`).
//!
//! A method site that names a builtin method tells the receiver kinds apart
//! by two words it reads anyway: the value's tag (a heap object or not) and,
//! for a heap object, its cell kind (an ordinary object or not). The Map arm
//! is proven when every heap object whose cell kind is not an ordinary object
//! is a realm-born Map on which the member is the intrinsic one: every object
//! token is such a Map or a program object the runtime allocates as an
//! ordinary cell and never re-kinds, and the Maps alone are `NativeMember`
//! (the MAPRW proof restricted to that kind). Primitives may sit beside: the
//! tag keeps them off the heap edge.

use super::*;

/// Is the Map arm of call site `s` proven over the receiver tokens `toks`
/// (a set no source left a value out of)?
#[allow(clippy::too_many_arguments)]
pub(super) fn map_arm(
    m: &Model,
    by_id: &FxHashMap<TmplId, &TemplateFacts>,
    runtime: &FxHashSet<FnIdx>,
    s: &crate::r#gen::ReadSite,
    key: &str,
    toks: &[Tok],
    top_recv: NodeId,
) -> bool {
    let mut maps: Vec<Tok> = Vec::new();
    for &t in toks {
        // A closed parameter marker records uses; its callers' values are
        // the stand-ins beside it (decision 13).
        if m.closed_marker(t) {
            continue;
        }
        if m.is_marker(t) {
            return false;
        }
        let TokKind::Obj(tm, _) = m.toks[t as usize] else {
            return false;
        };
        match &m.tmpls[tm as usize].kind {
            TmplKind::BObj { what: "Map", .. } => maps.push(t),
            TmplKind::Lit { .. } | TmplKind::ObjCreate { .. } => {}
            TmplKind::Class { .. } if ordinary_class(m, tm) => {}
            _ => return false,
        }
    }
    !maps.is_empty()
        && judge(m, by_id, runtime, s, key, &maps, 0, top_recv).2 == Verdict::NativeMember
}

/// Are the instances of class template `tm` ordinary cells: no class on its
/// `extends` chain has a builtin parent (whose constructor would allocate
/// the builtin's cell) or a parent value the solve did not settle to a
/// program class?
fn ordinary_class(m: &Model, tm: TmplId) -> bool {
    let mut cur = Some(tm);
    while let Some(c) = cur {
        let t = &m.tmpls[c as usize];
        if t.native_parent.is_some() || (t.parent_value.is_some() && t.parent.is_none()) {
            return false;
        }
        cur = t.parent;
    }
    true
}
