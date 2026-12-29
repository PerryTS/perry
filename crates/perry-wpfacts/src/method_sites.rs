//! Method sites: what the solve knows about the receiver of a by-name
//! method call `recv.m(..)` (`ModuleBindings::method_sites`).
//!
//! `perry-codegen` lowers a method call to a built-in's body when it names
//! one (`a.fill(0)`, `a.at(i)`, a folded `Expr::ArrayIndexOf`). The static
//! type of the receiver expression is an annotation: the value behind
//! `a: Float64Array` may be an ordinary object with its own `fill`, a class
//! instance, a subclass instance, `null`. Which built-in a site may run is a
//! fact about the VALUES the receiver holds, answered here per site:
//!
//! - **a typed-array receiver** ([`TYPED_ARRAY`]): at every copy of the
//!   site, and every summary instance's copy of it, the receiver node holds
//!   typed arrays the realm bore (`new Float64Array(n)`, a built-in's typed
//!   array result) and nothing else: no primitive (so no `null` and no
//!   `undefined`), no ⊤, no object of another birth, no instance
//!   of a program class (a subclass of a typed-array constructor is one).
//!   It says nothing about the MEMBER: an own property or a prototype write
//!   may still shadow the method.
//!
//! - **a typed-array member** ([`TYPED_ARRAY_MEMBER_OR_NULLISH`]): the
//!   `NativeMember` verdict over the typed-array family, `null` and
//!   `undefined` left out: the call runs the method
//!   `%TypedArray%.prototype` owns, whatever the receiver's kind.
//!
//! - **an Array member** ([`ARRAY_MEMBER`]): at every copy of the site,
//!   and every summary instance's copy of it, the solver's `NativeMember`
//!   verdict over the Array family holds (`derive::native_member`, the one
//!   predicate; here over the site's receiver nodes): every receiver value
//!   is an Array exotic object (no primitive, no ⊤, no other
//!   object), `Array.prototype` describes the member as a function, no
//!   receiver holds the key as an own property or had its prototype
//!   relinked, and no builtin prototype is written under the key. The call
//!   then runs the realm's `Array.prototype` built-in and no other code.
//!
//! - **a collection receiver** ([`MAP`], [`SET`]): at every copy of the
//!   site, and every summary instance's copy of it, the receiver node holds
//!   Maps (resp. Sets) the realm bore (`new Map(..)`, `new Set(..)`) and
//!   nothing else: no primitive, no ⊤, no object of another birth
//!   (a subclass instance is a program class instance). Like the typed-array
//!   fact it says nothing about the member; codegen's own-override guard
//!   still answers for a shadowed method.
//!
//! A site is keyed as codegen keys it (`perry_hir::folded_call::Site`): an
//! unfolded call by its callee read's offset, a folded node by its
//! receiver, each with the method name. Two sites under one key (a chain
//! `x.m().m()`, a body walked twice) hold a fact only when both do.
//!
//! No fact for a site means its receiver may be anything, and the site is
//! the ordinary method call (a real `Get` and `Call`). There is no fact at
//! all in an aborted solve. Interpreted code is no gate (owner
//! rule 2026-11-29).
//!
//! `PERRY_FACTS_TYPED_ARRAY_SITES=0` exports no typed-array fact (codegen
//! then trusts the annotation); `PERRY_FACTS_ARRAY_METHOD_SITES=0`
//! exports no Array-member and no String-member fact (codegen then guards
//! every site at run time); `PERRY_FACTS_COLLECTION_SITES=0` exports no collection
//! fact (codegen then tests the receiver's brand at every Map / Set site).
//! `PERRY_FACTS_SABOTAGE=collsite` claims every site a Map and a Set
//! receiver. The negative controls `PERRY_FACTS_SABOTAGE=tasite` and
//! `=arraysite` claim every site a typed-array receiver / an Array member,
//! `=strsite` a String member, `=tamember` a typed-array member;
//! `=tamember:<condition>` leaves one condition of that proof out.
//! The dump (`PERRY_FACTS_DUMP`) prints one `# method_site` line per site:
//! `module= site=callee:N|recv:N|local:N key= typed_array=1|0(<why>)
//! array_member=1|0(<why>)` (a fact that is switched off prints `-`).

use crate::bindings::ModuleBindings;
use crate::r#gen::Gen;
use crate::model::{Model, NodeId, TOP, TmplKind, TokKind};
use perry_hir::folded_call::Site;
use std::collections::BTreeMap;

/// The site's receiver holds only typed arrays the realm bore.
pub const TYPED_ARRAY: u16 = perry_hir::folded_call::SITE_TYPED_ARRAY;

/// The site's member is the realm's `Array.prototype` built-in on every
/// receiver value (the `NativeMember` verdict over the Array family).
pub const ARRAY_MEMBER: u16 = perry_hir::folded_call::SITE_ARRAY_MEMBER;

/// [`ARRAY_MEMBER`] over the receiver values but `null` and `undefined`
/// (whose member read throws before the arguments are evaluated).
pub const ARRAY_MEMBER_OR_NULLISH: u16 = perry_hir::folded_call::SITE_ARRAY_MEMBER_OR_NULLISH;

/// The site's member is the method `%TypedArray%.prototype` owns on every
/// receiver value but `null` and `undefined`, each a realm-born typed array.
pub const TYPED_ARRAY_MEMBER_OR_NULLISH: u16 =
    perry_hir::folded_call::SITE_TYPED_ARRAY_MEMBER_OR_NULLISH;

/// The site's receiver holds only Maps the realm bore.
pub const MAP: u16 = perry_hir::folded_call::SITE_MAP;

/// The site's member is the realm's `Map.prototype` built-in on every
/// receiver value but `null` and `undefined`, each a realm-born Map.
pub const MAP_MEMBER_OR_NULLISH: u16 = perry_hir::folded_call::SITE_MAP_MEMBER_OR_NULLISH;

/// [`MAP_MEMBER_OR_NULLISH`] for Sets.
pub const SET_MEMBER_OR_NULLISH: u16 = perry_hir::folded_call::SITE_SET_MEMBER_OR_NULLISH;

/// The site's receiver holds only Sets the realm bore.
pub const SET: u16 = perry_hir::folded_call::SITE_SET;

/// `PERRY_FACTS_COLLECTION_SITES=0` turns the Map / Set receiver facts off.
pub fn collection_enabled() -> bool {
    perry_hir::fact_flags::switch_on("PERRY_FACTS_COLLECTION_SITES")
}

/// `PERRY_FACTS_ARRAY_METHOD_SITES=0` turns the Array-member fact off.
pub use perry_hir::fact_flags::array_method_sites as array_member_enabled;

/// `PERRY_FACTS_TYPED_ARRAY_SITES=0` turns the typed-array receiver fact
/// off.
pub use perry_hir::fact_flags::typed_array_sites as typed_array_enabled;

/// Why node `n` may hold something that is no realm-born typed array
/// (`None`: it holds such typed arrays and nothing else).
fn not_typed_arrays(m: &Model, n: NodeId) -> Option<&'static str> {
    not_bobjs(m, n, "TypedArray")
}

/// Why node `n` may hold something that is no realm-born built-in object of
/// kind `what` (`"TypedArray"`, `"Map"`, `"Set"`; `None`: it holds such
/// objects and nothing else).
fn not_bobjs(m: &Model, n: NodeId, what: &str) -> Option<&'static str> {
    let node = &m.nodes[n as usize];
    if node.dropped() {
        return Some("receiver:dropped");
    }
    if node.prim != 0 {
        return Some("receiver:primitive");
    }
    if node.pts.is_empty() {
        return Some("receiver:empty");
    }
    if node.pts.contains_tok(TOP) {
        return Some("receiver:top");
    }
    for t in node.pts.to_sorted() {
        let TokKind::Obj(tm, _) = m.toks[t as usize] else {
            return Some("receiver:not-typed-array");
        };
        if !matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { what: w, .. } if w == what) {
            return Some(if what == "TypedArray" {
                "receiver:not-typed-array"
            } else {
                "receiver:other-kind"
            });
        }
    }
    None
}

/// The site's receiver holds only primitive strings and its member is the
/// realm's `String.prototype` built-in.
pub const STRING_MEMBER: u16 = perry_hir::folded_call::SITE_STRING_MEMBER;

/// [`STRING_MEMBER`] over the receiver values but `null` and `undefined`.
pub const STRING_MEMBER_OR_NULLISH: u16 = perry_hir::folded_call::SITE_STRING_MEMBER_OR_NULLISH;

/// The receiver family a member fact is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Array,
    String,
    Map,
    Set,
    TypedArray,
}

/// Why the method call `recv.key(..)` over the receiver nodes `recvs` is no
/// member of `family` (`None`: it is one): `derive::native_member`, the
/// solver's `NativeMember` verdict as a call site at those nodes is judged,
/// restricted to one family (every value an Array exotic object, a
/// realm-born Map, a realm-born Set or a primitive string: no other
/// primitive, no ⊤, no other object).
/// `nullish`: the receiver primitives `null` and `undefined` are left out
/// of the question (they throw at the member read).
fn not_member(
    m: &Model,
    family: Family,
    key: crate::model::Atom,
    recvs: &[NodeId],
    nullish: u16,
) -> Option<String> {
    let why = |s: &str| Some(s.to_string());
    if recvs.iter().any(|&r| m.nodes[r as usize].dropped()) {
        return why("receiver:dropped");
    }
    let set = crate::derive::receiver_set(m, recvs);
    let prims = set.prims & !nullish;
    if family == Family::String {
        if prims != crate::model::prim::STR {
            return why("receiver:not-string");
        }
        if !set.toks.is_empty() {
            return why("receiver:object");
        }
    } else {
        if prims != 0 {
            return why("receiver:primitive");
        }
        if set.toks.is_empty() {
            return why("receiver:empty");
        }
    }
    if set.toks.contains(&TOP) {
        return why("receiver:top");
    }
    let of_family = |t: crate::model::Tok| match family {
        Family::Array => crate::derive::exact_array(m, t),
        Family::String => false,
        Family::Map | Family::Set | Family::TypedArray => {
            let kind = match family {
                Family::Map => "Map",
                Family::Set => "Set",
                _ => "TypedArray",
            };
            matches!(m.toks[t as usize], TokKind::Obj(tm, _)
                if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { what, .. } if what == kind))
        }
    };
    if !set.toks.iter().all(|&t| of_family(t)) {
        return why(match family {
            Family::Array => "receiver:not-array",
            _ => "receiver:other-kind",
        });
    }
    let site = crate::r#gen::ReadSite {
        global_get: false,
        access: crate::derive::Access::Read,
        module: 0,
        byte_offset: 0,
        key,
        recv: recvs[0],
        is_call: true,
        value_call: false,
        func: 0,
    };
    match crate::derive::native_member(m, &site, &set.toks, prims) {
        Ok(_) => None,
        Err(reason) => Some(reason.unwrap_or_else(|| "member:own-or-undescribed".to_string())),
    }
}

const NULLISH: u16 = crate::model::prim::NULL | crate::model::prim::UNDEF;

fn site_text(site: Site) -> String {
    match site {
        Site::Callee(o) => format!("callee:{o}"),
        Site::Recv(o) => format!("recv:{o}"),
        Site::Local(id) => format!("local:{id}"),
    }
}

/// Fill the method-site list of every module (module docs).
pub(crate) fn collect(
    g: &Gen<'_>,
    bindings: &mut [ModuleBindings],
    sabotage: Option<&str>,
    mut probe: Option<&mut Vec<String>>,
) {
    let m = &g.m;
    let (typed, array) = (typed_array_enabled(), array_member_enabled());
    let collection = collection_enabled();
    let sabotage_typed_array = sabotage == Some("tasite");
    let sabotage_array_member = sabotage == Some("arraysite");
    let sabotage_string_member = sabotage == Some("strsite");
    let sabotage_collection = sabotage == Some("collsite");
    let sabotage_typed_member = sabotage == Some("tamember");
    if !(typed || array || collection) || m.aborted {
        return;
    }
    // (module, site, key) -> the receiver nodes of every record of the site.
    let mut sites: BTreeMap<(u32, Site, crate::model::Atom), Vec<NodeId>> = BTreeMap::new();
    let mut add = |module: u32, site: Site, key: crate::model::Atom, recv: NodeId| {
        let nodes = sites.entry((module, site, key)).or_default();
        nodes.push(recv);
        nodes.extend(g.copies.of(recv).iter().copied());
    };
    for s in &g.read_sites {
        if s.is_call && !s.value_call {
            add(s.module, Site::Callee(s.byte_offset), s.key, s.recv);
        }
    }
    for s in &g.folded_sites {
        add(s.module, s.site, s.key, s.recv);
    }
    let mut out: BTreeMap<(u32, Site, String), (u16, String)> = BTreeMap::new();
    for ((mi, site, key), nodes) in sites {
        // A copy whose receiver holds nothing never runs; all of them = a
        // dead site (`Model::dead_copies_dropped`).
        let nodes = m.dead_copies_dropped(nodes);
        let mut flags = 0;
        let mut text = String::new();
        let mut fact = |name: &str, on: bool, bit: u16, why: Option<String>| {
            text.push_str(&match (on, why) {
                (false, _) => format!(" {name}=-"),
                (true, None) => {
                    flags |= bit;
                    format!(" {name}=1")
                }
                (true, Some(why)) => format!(" {name}=0({why})"),
            });
        };
        for (name, bit, what) in [("map", MAP, "Map"), ("set", SET, "Set")] {
            fact(
                name,
                collection,
                bit,
                nodes
                    .iter()
                    .find_map(|&n| not_bobjs(m, n, what))
                    .filter(|_| !sabotage_collection)
                    .map(str::to_string),
            );
        }
        fact(
            "typed_array",
            typed,
            TYPED_ARRAY,
            nodes
                .iter()
                .find_map(|&n| not_typed_arrays(m, n))
                .filter(|_| !sabotage_typed_array)
                .map(str::to_string),
        );
        fact(
            "array_member",
            array,
            ARRAY_MEMBER,
            not_member(m, Family::Array, key, &nodes, 0).filter(|_| !sabotage_array_member),
        );
        fact(
            "array_member_or_nullish",
            array,
            ARRAY_MEMBER_OR_NULLISH,
            not_member(m, Family::Array, key, &nodes, NULLISH).filter(|_| !sabotage_array_member),
        );
        for (name, bit, nullish) in [
            ("string_member", STRING_MEMBER, 0),
            (
                "string_member_or_nullish",
                STRING_MEMBER_OR_NULLISH,
                NULLISH,
            ),
        ] {
            fact(
                name,
                array,
                bit,
                not_member(m, Family::String, key, &nodes, nullish)
                    .filter(|_| !sabotage_string_member),
            );
        }
        for (name, bit, family) in [
            ("map_member_or_nullish", MAP_MEMBER_OR_NULLISH, Family::Map),
            ("set_member_or_nullish", SET_MEMBER_OR_NULLISH, Family::Set),
        ] {
            fact(
                name,
                collection,
                bit,
                not_member(m, family, key, &nodes, NULLISH).filter(|_| !sabotage_collection),
            );
        }
        fact(
            "typed_array_member_or_nullish",
            typed,
            TYPED_ARRAY_MEMBER_OR_NULLISH,
            not_member(m, Family::TypedArray, key, &nodes, NULLISH)
                .filter(|_| !sabotage_typed_member),
        );
        // Two atoms of one spelling (a private name and a public key) are
        // one key here: the site holds a fact only when both do.
        let slot = out
            .entry((mi, site, m.atoms[key as usize].to_string()))
            .or_insert((u16::MAX, String::new()));
        slot.0 &= flags;
        slot.1 = text;
    }
    // The map is ordered by (module, site, key): each list comes out sorted.
    for ((mi, site, key), (flags, text)) in out {
        if let Some(p) = probe.as_deref_mut() {
            let site = site_text(site);
            p.push(format!(
                "# method_site module={mi} site={site} key={key}{text}"
            ));
        }
        if let (true, Some(mb)) = (flags != 0, bindings.get_mut(mi as usize)) {
            mb.method_sites.push((site, key, flags));
        }
    }
}
