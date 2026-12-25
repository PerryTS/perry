//! JSONOWN: the own properties of a host instance (a platform object,
//! WebIDL §3.8). A platform object has no own property but its
//! [LegacyUnforgeable] members (WebIDL §3.7.6, §3.7.7), which the
//! provider's manifest lists, complete, as the `I.instance` object of each
//! interface `I` (`host_surface::HostObject`), and what the program stored
//! on it (its fields). Every other member of its interface is on
//! `I.prototype`'s chain, never own: EnumerableOwnProperties (ECMA-262
//! 7.3.23: `JSON.stringify`'s SerializeJSONObject 25.5.2.5,
//! `Object.values`) reads those own values only and runs no inherited
//! getter (`Model::own_values_of`).
use crate::model::{prim, Model, Native, NodeId, TmplKind, Tok, TokKind};
use perry_hir::realm_manifest::{RealmEntry, RealmKind, RealmOwnValue as V};

/// The host prototype declaration `t` is an instance of: a `BObj` of a
/// host `I.prototype` declaration born at a site of this unit (a birth, a
/// `fresh`, `new I(..)`), not a host singleton (an interface object, a
/// namespace: `host::effects::singleton_parent`) nor a marker.
pub(super) fn instance_proto(m: &Model, t: Tok) -> Option<&'static RealmEntry> {
    let h = super::current()?;
    if m.is_marker(t) {
        return None;
    }
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return None;
    };
    let TmplKind::BObj { what, site, .. } = m.tmpls[tm as usize].kind else {
        return None;
    };
    if site == u32::MAX || !what.ends_with(".prototype") {
        return None;
    }
    if super::effects::singleton_parent(m, what).is_some() {
        return None;
    }
    h.entry(what)
}

/// `t` is a host instance whose own properties are its fields and the
/// declared `I.instance` members of its chain (`own_values`).
pub(crate) fn host_instance(m: &Model, t: Tok) -> bool {
    instance_proto(m, t).is_some()
}

/// dst ⊇ the values of the enumerable own properties the manifests declare
/// on host instance `t`: the `I.instance` members of every interface on
/// its declared chain (an inherited interface's [LegacyUnforgeable]
/// member is own on the instance too, WebIDL §3.7.6). An accessor's
/// value is its getter's result with `t` as `this` (`builtins::getter_load`;
/// an `open` getter is unknown code, the seed that names it).
pub(crate) fn own_values(m: &mut Model, t: Tok, dst: NodeId) {
    let Some(h) = super::current() else {
        return;
    };
    let mut at = instance_proto(m, t);
    while let Some(p) = at {
        let inst = p
            .name
            .strip_suffix(".prototype")
            .and_then(|i| h.entry(&format!("{i}.instance")));
        for o in inst.map_or(&[][..], |e| e.own) {
            if !o.enumerable || o.symbol {
                continue;
            }
            let a = m.atom(o.key);
            match o.value {
                V::Accessor { get: Some(g), .. } => {
                    let e = h.entry(g).expect("a declared getter has its entry");
                    if crate::builtins::interpretable(e.effects)
                        || crate::builtins::declares_open(e.effects)
                    {
                        crate::builtins::getter_load(m, e, t, a, dst);
                    } else {
                        m.add_top(dst, |_| {
                            "result of a getter the realm does not declare".into()
                        });
                        m.add_prim(dst, prim::ALL);
                    }
                }
                V::Accessor { get: None, .. } | V::Undefined => m.add_prim(dst, prim::UNDEF),
                V::Null => m.add_prim(dst, prim::NULL),
                V::Boolean => m.add_prim(dst, prim::BOOL),
                V::Number => m.add_prim(dst, prim::NUM),
                V::String => m.add_prim(dst, prim::STR),
                V::Symbol => m.add_prim(dst, prim::SYMBOL),
                V::Reference(r) => match crate::builtins::members::realm_entry(r).map(|d| d.kind) {
                    Some(RealmKind::Function | RealmKind::Method | RealmKind::Constructor) => {
                        let f = m.tok(TokKind::BuiltinFn(Native::Member {
                            identity: r,
                            holder: None,
                        }));
                        m.add_tok(dst, f);
                    }
                    _ => {
                        let f = super::effects::object_tok(m, r);
                        m.add_tok(dst, f);
                    }
                },
                V::Primitive => m.add_prim(dst, prim::ALL),
                V::Function | V::Any | V::Other => super::effects::unknown(m, dst, o.key),
            }
        }
        at = p.proto.and_then(|q| h.entry(q));
    }
    // A legacy platform object's indexed and enumerable named properties.
    super::legacy::own_values(m, t, dst);
}
