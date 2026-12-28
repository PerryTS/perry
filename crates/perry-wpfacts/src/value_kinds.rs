//! Value kinds: what the solve says each located read or call evaluates to,
//! for the check-mode witness (`perry-codegen` `verify_facts::value_kinds`).
//!
//! Every fact about the result of an operation (a range, a primitive value,
//! a proven receiver, a dead branch behind a `typeof`) is drawn from the
//! node its value flows into. A builtin's result is described by hand, by
//! the realm's declarations or by an arm of the model, so a description that
//! leaves a value out makes all of those facts false at once, silently. The
//! claim checked here is the node itself: at each [[Get]] and [[Call]] with a
//! source position (`perry_hir::Expr::value_site`) the value is one of the
//! language types (ECMA-262 6.1) the node holds, and an object is a function
//! (IsCallable, 7.2.3), an Array (IsArray, 7.2.2), an ArrayBufferView or
//! another object as its tokens say. A node that holds nothing says that the
//! operation does not complete normally.
//!
//! One claim per site: the union over every HIR copy that shares the source
//! position and every summary instance's copy. No claim where the union is
//! everything: a node that holds ⊤ or that left a value out (`dropped`), or
//! where the value of one of the site's expressions is in no node.
//!
//! Exported in check mode only (`FactsConfig::verify_facts`): nothing else
//! reads it, so a normal build neither records the sites nor changes.
//! `PERRY_FACTS_SABOTAGE=valuekinds` is the negative control: it claims that
//! no site evaluates to an object.

use crate::bindings::ModuleBindings;
use crate::builtins::members::{Family, bobj_family};
use crate::r#gen::Gen;
use crate::model::{Model, NodeId, TOP, TmplKind, Tok, TokKind, prim};
use perry_hir::ValueKinds as K;
use std::collections::BTreeMap;

/// A located read or call: (module, position, key, its value node; `None`:
/// no node holds the value, so the site has no claim).
pub(crate) type ValueSite = (u32, u32, String, Option<NodeId>);

/// The object kinds token `t` may be.
fn object_kinds(m: &Model, t: Tok) -> u16 {
    match &m.toks[t as usize] {
        // A generator object is its step closure in the model
        // (`FuncInfo::gen_step`); in the program it is an ordinary object
        // (27.5.1), and no value is the closure.
        TokKind::Func(f, _) if m.funcs[*f as usize].gen_step() => K::OTHER,
        TokKind::Func(..) | TokKind::Bound(_) | TokKind::ClassObj(_) | TokKind::BuiltinFn(_) => {
            K::FUNCTION
        }
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            TmplKind::Arr { .. } => K::ARRAY,
            TmplKind::Lit { .. } | TmplKind::ObjCreate { .. } | TmplKind::Args { .. } => K::OTHER,
            // `class C extends Array`, a constructor that returns another
            // object: the instance may be exotic.
            TmplKind::Class { .. } | TmplKind::FnInst { .. } => K::OBJECTS,
            TmplKind::BObj { what, .. } => match (*what, bobj_family(what)) {
                ("keys" | "arraybox", _) => K::ARRAY,
                ("primbox", _) => K::OBJECTS,
                ("TypedArray" | "Buffer", _) => K::VIEW,
                ("DataView" | "ArrayBuffer" | "SharedArrayBuffer" | "Date" | "RegExp", _) => {
                    K::OTHER
                }
                (
                    _,
                    Family::Collection
                    | Family::Iterator
                    | Family::Promise
                    | Family::Error
                    | Family::Wrapper
                    | Family::Box,
                ) => K::OTHER,
                _ => K::OBJECTS,
            },
        },
        _ => K::OBJECTS,
    }
}

/// What node `n` may hold, `K::ALL` for anything.
pub(crate) fn node_kinds(m: &Model, n: NodeId) -> u16 {
    let node = &m.nodes[n as usize];
    if node.dropped() || node.pts.contains_tok(TOP) || node.prim & prim::DECLINED != 0 {
        return K::ALL;
    }
    let mut out = 0;
    for (from, to) in [
        (prim::NUM, K::NUMBER),
        (prim::STR, K::STRING),
        (prim::TRUE, K::TRUE),
        (prim::FALSE, K::FALSE),
        (prim::NULL, K::NULL),
        (prim::UNDEF, K::UNDEFINED),
        (prim::BIGINT, K::BIGINT),
        (prim::SYMBOL, K::SYMBOL),
    ] {
        if node.prim & from != 0 {
            out |= to;
        }
    }
    for t in node.pts.to_sorted() {
        out |= object_kinds(m, t);
    }
    out
}

/// Fill `ModuleBindings::value_kinds` (module docs).
pub(crate) fn collect(g: &Gen<'_>, bindings: &mut [ModuleBindings], sabotage: bool) {
    let m = &g.m;
    if m.aborted {
        return;
    }
    let mut sites: BTreeMap<(u32, u32, &str), u16> = BTreeMap::new();
    for (mi, offset, key, n) in &g.value_sites {
        let kinds = sites.entry((*mi, *offset, key)).or_insert(0);
        let Some(n) = *n else {
            *kinds = K::ALL;
            continue;
        };
        for n in std::iter::once(n).chain(g.copies.of(n).iter().copied()) {
            *kinds |= node_kinds(m, n);
            #[cfg(test)]
            if crate::provenance::env("PERRY_FACTS_WHY_VALUE").as_deref() == Some(key.as_str()) {
                m.why_values(n);
            }
        }
    }
    for ((mi, offset, key), kinds) in sites {
        let kinds = if sabotage { kinds & !K::OBJECTS } else { kinds };
        if kinds == K::ALL {
            continue;
        }
        if let Some(mb) = bindings.get_mut(mi as usize) {
            mb.value_kinds.push((offset, key.to_string(), kinds));
        }
    }
}
