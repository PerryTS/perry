//! Typed-array element sites (`ModuleBindings::ta_elements`, rule
//! R-TA-SITE).
//!
//! An element site (`IndexGet`, `IndexSet`, `IndexUpdate`, `PutValueSet`, by
//! its `element_offset`) has kind `K` when, at every copy of the site and
//! every summary instance's copy of it, the receiver node holds no
//! primitive (no `null`, no `undefined`), no ⊤, no marker, and only births
//! of typed-array OWNERS of kind `K`: tokens `Obj(tm, _)` of a template a
//! program `new K(n)` made (`gen/indexed_owner.rs`, `begin_indexed_owner`)
//! whose constructor argument holds primitives and no object
//! (`Model::ta_birth_input`, R-TA-BIRTH-PRIM: `primitive_birth`). Such a construction allocates its own
//! fixed-length, non-shared buffer (23.2.5.1.1 AllocateTypedArray with a
//! length): the object is an owner cell, never a view, never over a
//! resizable, shared or WebAssembly memory buffer. Every token of one birth,
//! whatever its context (the template's own token, a fresh-root or run-image
//! copy: `TokKind::Obj(tm, ctx)`), carries the template `tm`, and the
//! contract is keyed on `tm`, so all of them qualify alike.
//!
//! R-TA-SITE-NULLISH: the receiver may also hold `null` and/or `undefined`
//! (a hole or an out-of-bounds read of an array of owners adds `undefined`).
//! Element get, set and update on either is a TypeError (7.1.18 ToObject,
//! in GetValue / PutValue), so the site keeps kind `K` with the bit
//! [`NULLISH`]: codegen tests the receiver for a heap pointer (any pointer
//! is such an owner) and sends `null` and `undefined` to the site's runtime
//! exit, which throws. No other primitive is admitted.
//! This is a property of the union of the site's copies: a copy (an inlined
//! call, a summary instance) whose receiver is `null` / `undefined` alone
//! only sets the bit. A site all of whose copies are so stays refused.
//!
//! R-TA-SITE-NULLISH-VIEW: the two rules compose. A site whose receiver
//! values, at every copy, are owners of kind `K` or R-TA-VIEW views of them
//! (the view conditions unchanged) and also `null` and/or `undefined` (no
//! other primitive) has kind `K` with the [`NULLISH`] bit and is listed in
//! `ta_view_elements`. Codegen's one receiver test decides: a heap pointer
//! is such an owner or view (the element base selected by representation),
//! and `null` / `undefined` take the site's runtime exit, whose `[[Get]]` /
//! `[[Set]]` throws (7.1.18).
//!
//! What the fact does not cover stays with codegen's run-time tests: the key
//! (an integral Number below the cell's live length; a detached owner has
//! length 0) and the stored value (a Number; anything else goes to the
//! runtime path, which converts it before the index check). The BigInt kinds
//! are not published.
//!
//! R-TA-VIEW: a receiver token may also be a `subarray` view
//! (`Model::ta_views`, 23.2.3.29 with the default species: a typed array of
//! the receiver's kind over the receiver's buffer) of an owner of kind `K`
//! or of such a view; the site then has kind `K` and is listed in
//! `ta_view_elements` (codegen's owner-or-view address arm: the view's own
//! fixed length, its owner's storage plus its fixed byte offset). A
//! view's ROOTS are the templates whose buffer its tokens may share: an
//! owner is its own root, a view has the roots of every token it was made
//! from (a source that is no object, or a chain deeper than 8, has unknown
//! roots). A root is EXPOSED when a token of a template with that root is
//! observed by a read that may name its `buffer` or Node's `parent`
//! (`Model::ta_buffer_seen`; a `buffer` read that only feeds a read-only
//! DataView is not one, R-DV-READONLY `dv_watch`) or reached unknown code (escaped), or
//! when the root is no typed-array owner (an ArrayBuffer the program
//! holds). The fact holds only for a view none of whose roots is exposed
//! (and with known roots), and only while no exposed template has unknown
//! roots: without its ArrayBuffer nothing can transfer or detach the
//! owner's buffer, wrap it in a DataView or another view, or resize it (an
//! owner's buffer is fixed-length and not shared, so no view of it tracks
//! a length). Two owners a view site may wrap stay apart: exposing one
//! opens that view template, not the other owner's views. A view's elements are the owner's bytes: the model gives
//! every typed-array token's elements the Numbers alone (`typed_result`),
//! so a write through either reaches a cell of the same kind.
//!
//! `PERRY_FACTS_TA_ELEMENTS=0` exports nothing. The negative control
//! `PERRY_FACTS_SABOTAGE=taelement` publishes every refused site (with the
//! first typed-array kind its receiver holds, else Float64). The dump
//! (`PERRY_FACTS_DUMP`) prints one line per site:
//! `# ta_element module= offset= kind=` (then ` nullish` for a
//! R-TA-SITE-NULLISH site) or `refused=<why>`.

use crate::bindings::ModuleBindings;
use crate::model::{prim, Model, NodeId, TmplKind, TokKind, TOP};
use crate::r#gen::Gen;
use std::collections::BTreeMap;

/// `PERRY_FACTS_TA_ELEMENTS=0` turns the fact off.
pub fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_TA_ELEMENTS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// The bit of a published kind whose site's receiver may also be `null` or
/// `undefined` (R-TA-SITE-NULLISH).
pub const NULLISH: u8 = 0x80;

const KIND_FLOAT64: u8 = 7;
const KIND_BIGINT64: u8 = 9;
const KIND_BIGUINT64: u8 = 10;

/// R-TA-BIRTH-PRIM: the primitive part of a birth's argument node admits an
/// owner, whatever language primitives it holds. 23.2.5.1
/// TypedArray(...args): a first argument that is not an Object is a length,
/// `ToIndex(firstArgument)` (7.1.22), for AllocateTypedArray: a fresh,
/// fixed-length, non-shared buffer. `undefined` and `null` give 0, a Boolean
/// and a String their ToNumber; a BigInt, a Symbol and an invalid length
/// throw, so no object is born. What objects stand beside them is the
/// caller's question. It says nothing about the length: the node's Number
/// interval covers its Numbers alone, so no length fact may be read from it
/// (`Gen::owner_extent` of the argument expression is the source of one).
pub(crate) fn primitive_birth(input: u16) -> bool {
    input & !prim::ALL == 0
}

/// The owner kind of template `tm`: a program birth that allocates its own
/// fixed-length buffer.
///
/// - `new K(n)` whose length argument holds primitives alone
///   (`primitive_birth`) and `Buffer.alloc(n)` likewise (lib/buffer.js
///   `alloc` is `new FastBuffer(size)` over its own ArrayBuffer, never the
///   pool; a `size` that is no Number throws).
/// - R-TA-OWNER-COPY: `new K(src)` whose argument holds primitives and/or a
///   typed array, a Buffer or an Array of the program (23.2.5.1
///   TypedArray(...args): InitializeTypedArrayFromTypedArray and
///   InitializeTypedArrayFromList / FromArrayLike allocate a fresh buffer
///   of the source's length). Only an ArrayBuffer or SharedArrayBuffer
///   argument makes a view; ⊤, a marker whose values are not beside it and
///   any other object are refused.
fn owner_kind(m: &Model, tm: u32) -> Option<u8> {
    let kind = *m.ta_elem.get(&tm)?;
    let input = &m.nodes[*m.ta_birth_input.get(&tm)? as usize];
    let copies = matches!(
        m.tmpls[tm as usize].kind,
        TmplKind::BObj {
            what: "TypedArray",
            ..
        }
    );
    let source = |v: u32| {
        copies
            && !m.is_marker(v)
            && match m.toks[v as usize] {
                TokKind::Obj(src, _) => {
                    m.is_arr(v)
                        || matches!(
                            m.tmpls[src as usize].kind,
                            TmplKind::BObj {
                                what: "TypedArray" | "Buffer",
                                ..
                            }
                        )
                }
                _ => false,
            }
    };
    let prims =
        primitive_birth(input.prim) && (input.prim != 0 || (copies && !input.pts.is_empty()));
    let admitted = prims
        && input
            .pts
            .to_sorted()
            .into_iter()
            .all(|v| v != TOP && (m.beside_values(v) || source(v)));
    (admitted && !m.foreign.contains_key(&tm)).then_some(kind)
}

/// The owner kind of template `tm`: a program birth (`owner_kind`) or a
/// `slice` / `with` result (R-TA-SLICE-OWNER, `slices`).
fn owner(m: &Model, slices: &HashMap<u32, u8>, tm: u32) -> Option<u8> {
    owner_kind(m, tm).or_else(|| slices.get(&tm).copied())
}

/// The kind of view template `tm`, or `None`. `depth` bounds the
/// recursion through views of views (a cycle is refused).
fn view_kind(
    m: &Model,
    slices: &HashMap<u32, u8>,
    kept: &HashSet<u32>,
    tm: u32,
    depth: u32,
) -> Option<u8> {
    let (_, srcs) = m.ta_views.get(&tm)?;
    if !kept.contains(&tm) || depth > 8 || srcs.is_empty() {
        return None;
    }
    let mut kind = None;
    for &t in srcs {
        let TokKind::Obj(stm, _) = m.toks[t as usize] else {
            return None;
        };
        if t == TOP || m.is_marker(t) {
            return None;
        }
        let k = owner(m, slices, stm).or_else(|| view_kind(m, slices, kept, stm, depth + 1))?;
        match kind {
            None => kind = Some(k),
            Some(j) if j == k => {}
            Some(_) => return None,
        }
    }
    kind
}

use std::collections::{HashMap, HashSet};

/// R-TA-SLICE-OWNER: the element kind of a `slice` / `with` receiver
/// template, owner or not: a program `new K(..)` birth (`ta_elem`, or
/// `ta_site_kind` whatever its argument), an intrinsic construct of one
/// kind (`ta_site_kind`), a slice owner, or a `subarray` view of such
/// (its sources' kind). Only the kind matters: the result is a copy.
fn elem_kind(
    m: &Model,
    slices: &HashMap<u32, u8>,
    kept: &HashSet<u32>,
    tm: u32,
    depth: u32,
) -> Option<u8> {
    if let Some(&k) = m.ta_elem.get(&tm) {
        return Some(k);
    }
    if let Some(&k) = m.ta_site_kind.get(&tm) {
        if k != crate::ta_slice::TA_SITE_KIND_MIXED {
            return Some(k);
        }
    }
    if let Some(&k) = slices.get(&tm) {
        return Some(k);
    }
    let (_, srcs) = m.ta_views.get(&tm)?;
    if !kept.contains(&tm) || depth > 8 || srcs.is_empty() {
        return None;
    }
    let mut kind = None;
    for &t in srcs {
        let TokKind::Obj(stm, _) = m.toks[t as usize] else {
            return None;
        };
        if t == TOP || m.is_marker(t) {
            return None;
        }
        let k = elem_kind(m, slices, kept, stm, depth + 1)?;
        match kind {
            None => kind = Some(k),
            Some(j) if j == k => {}
            Some(_) => return None,
        }
    }
    kind
}

/// R-TA-VIEW: what the views of the program give the element sites.
#[derive(Default)]
struct Views {
    /// R-TA-SLICE-OWNER: the slice / with result templates that are owners.
    slices: HashMap<u32, u8>,
    /// The view templates whose species is the receiver's own kind
    /// (`ta_slice::kept_views`).
    kept: HashSet<u32>,
    /// The roots whose buffer may be observed.
    exposed: std::collections::HashSet<u32>,
    /// An exposed template has unknown roots: every view is open.
    all_open: bool,
}

/// Add the roots of template `tm` to `out`; false when they are unknown.
fn roots(m: &Model, tm: u32, depth: u32, out: &mut std::collections::HashSet<u32>) -> bool {
    let Some((_, srcs)) = m.ta_views.get(&tm) else {
        out.insert(tm);
        return true;
    };
    if depth > 8 || srcs.is_empty() {
        return false;
    }
    srcs.iter().all(|&t| match m.toks[t as usize] {
        TokKind::Obj(stm, _) if t != TOP && !m.is_marker(t) => roots(m, stm, depth + 1, out),
        _ => false,
    })
}

impl Views {
    fn new(m: &Model, mut probe: Option<&mut Vec<String>>) -> Views {
        let mut v = Views::default();
        let kept = crate::ta_slice::kept_views(m);
        v.slices = crate::ta_slice::kinds(
            m,
            &|slices, tm| elem_kind(m, slices, &kept, tm, 0),
            probe.as_deref_mut(),
        );
        v.kept = kept;
        let mut seen: std::collections::HashSet<u32> = m.ta_buffer_seen.iter().copied().collect();
        // R-DV-READONLY: the sources of an open watch are seen.
        seen.extend(crate::dv_watch::seen(m, probe));
        for t in 0..m.toks.len() as u32 {
            if let TokKind::Obj(tm, _) = m.toks[t as usize] {
                if m.is_escaped(t) && (m.ta_views.contains_key(&tm) || m.ta_elem.contains_key(&tm))
                {
                    seen.insert(tm);
                }
            }
        }
        for tm in seen {
            if !roots(m, tm, 0, &mut v.exposed) {
                v.all_open = true;
            }
        }
        v
    }

    /// May the buffer under view template `tm` be observed?
    fn open(&self, m: &Model, tm: u32) -> bool {
        let mut rs = std::collections::HashSet::new();
        self.all_open
            || !roots(m, tm, 0, &mut rs)
            || rs
                .iter()
                .any(|r| self.exposed.contains(r) || owner(m, &self.slices, *r).is_none())
    }

    /// The kind of view template `tm`, or `None`. `depth` bounds the
    /// recursion through views of views (a cycle is refused).
    fn kind(&self, m: &Model, tm: u32, depth: u32) -> Option<u8> {
        view_kind(m, &self.slices, &self.kept, tm, depth)
    }
}

/// `node_kind` of a copy whose receiver holds `null` / `undefined` alone.
const NULLISH_ONLY: &str = "receiver:nullish-only";

/// The kind every object value of node `n` has, whether the node also
/// holds `null` or `undefined` (and no other primitive), and whether a view
/// is among its values (R-TA-VIEW), or why not.
fn node_kind(m: &Model, views: &Views, n: NodeId) -> Result<(u8, bool, bool), &'static str> {
    let node = &m.nodes[n as usize];
    if node.prim & !(prim::NULL | prim::UNDEF) != 0 {
        return Err("receiver:primitive");
    }
    let nullish = node.prim != 0;
    if node.pts.is_empty() {
        // `null` / `undefined` alone: every access throws.
        return Err(if nullish {
            NULLISH_ONLY
        } else {
            "receiver:empty"
        });
    }
    if node.pts.contains_tok(TOP) {
        return Err("receiver:top");
    }
    let mut kind = None;
    let mut view = false;
    for t in node.pts.to_sorted() {
        let TokKind::Obj(tm, _) = m.toks[t as usize] else {
            return Err("receiver:not-typed-array");
        };
        if m.is_marker(t) {
            return Err("receiver:marker");
        }
        let k = match owner(m, &views.slices, tm) {
            Some(k) => k,
            None if m.ta_views.contains_key(&tm) && views.open(m, tm) => {
                return Err("receiver:view-open");
            }
            None => match views.kind(m, tm, 0) {
                Some(k) => {
                    view = true;
                    k
                }
                None => {
                    return Err(if m.ta_elem.contains_key(&tm) {
                        "receiver:not-owner"
                    } else if m.ta_views.contains_key(&tm) && !views.kept.contains(&tm) {
                        "receiver:view-species"
                    } else if m.ta_views.contains_key(&tm) {
                        "receiver:view-open"
                    } else {
                        "receiver:not-typed-array"
                    });
                }
            },
        };
        if matches!(k, KIND_BIGINT64 | KIND_BIGUINT64) {
            return Err("receiver:bigint");
        }
        match kind {
            None => kind = Some(k),
            Some(j) if j == k => {}
            Some(_) => return Err("receiver:mixed-kinds"),
        }
    }
    kind.map(|k| (k, nullish, view)).ok_or("receiver:empty")
}

/// A typed-array kind node `n` holds (the sabotage control only).
fn any_kind(m: &Model, n: NodeId) -> Option<u8> {
    m.nodes[n as usize]
        .pts
        .to_sorted()
        .into_iter()
        .find_map(|t| match m.toks[t as usize] {
            TokKind::Obj(tm, _) => m.ta_elem.get(&tm).copied(),
            _ => None,
        })
}

/// Fill `ta_elements` of every module (module docs).
pub(crate) fn collect(
    g: &Gen<'_>,
    bindings: &mut [ModuleBindings],
    sabotage: bool,
    mut probe: Option<&mut Vec<String>>,
) {
    let m = &g.m;
    if !enabled() || m.aborted || m.unit_mode {
        return;
    }
    let with_copies =
        |n: NodeId| std::iter::once(n).chain(g.copies.of(n).iter().copied());
    let views = Views::new(m, probe.as_deref_mut());
    // (module, offset) -> every receiver copy of the site: each HIR copy
    // sharing the offset (an inlined call's clone beside the original
    // body) and each summary instance's copy of it.
    let mut recvs: BTreeMap<(u32, u32), Vec<NodeId>> = BTreeMap::new();
    for e in g.element_sites.iter().filter(|e| e.byte_offset != 0) {
        recvs
            .entry((e.module, e.byte_offset))
            .or_default()
            .extend(with_copies(e.recv));
    }
    // (module, offset) -> the kind, or the first reason a copy refuses it.
    // A copy whose receiver holds nothing never runs (`Model::holds_nothing`)
    // and constrains nothing; a site all of whose copies hold nothing is dead
    // and stays refused (`receiver:empty`).
    let mut sites: BTreeMap<(u32, u32), Result<(u8, bool, bool), &'static str>> = BTreeMap::new();
    let mut seen: BTreeMap<(u32, u32), u8> = BTreeMap::new();
    for (key, copies) in recvs {
        // R-TA-SITE-NULLISH holds for the union of the copies' values: a copy
        // whose receiver is `null` / `undefined` alone adds only the nullish
        // bit to what the other copies hold (each access there throws). A
        // site with no other copy has no kind.
        let mut nullish_copy = false;
        for n in m.dead_copies_dropped(copies) {
            let here = node_kind(m, &views, n);
            if sabotage {
                if let Some(k) = any_kind(m, n) {
                    seen.entry(key).or_insert(k);
                }
            }
            if here == Err(NULLISH_ONLY) {
                nullish_copy = true;
                continue;
            }
            let slot = sites.entry(key).or_insert(here);
            *slot = match (*slot, here) {
                (Err(why), _) | (Ok(_), Err(why)) => Err(why),
                (Ok((a, x, va)), Ok((b, y, vb))) if a == b => Ok((a, x || y, va || vb)),
                (Ok(_), Ok(_)) => Err("receiver:mixed-kinds"),
            };
        }
        if nullish_copy {
            match sites.entry(key).or_insert(Err(NULLISH_ONLY)) {
                Ok((_, nullish, _)) => *nullish = true,
                Err(_) => {}
            }
        }
    }
    for ((mi, offset), verdict) in sites {
        let verdict = match verdict {
            Err(_) if sabotage => Ok((
                seen.get(&(mi, offset)).copied().unwrap_or(KIND_FLOAT64),
                false,
                false,
            )),
            v => v,
        };
        if let Some(p) = probe.as_deref_mut() {
            p.push(match verdict {
                Ok((k, false, false)) => {
                    format!("# ta_element module={mi} offset={offset} kind={k}")
                }
                Ok((k, true, false)) => {
                    format!("# ta_element module={mi} offset={offset} kind={k} nullish")
                }
                Ok((k, false, true)) => {
                    format!("# ta_element module={mi} offset={offset} kind={k} view")
                }
                Ok((k, true, true)) => {
                    format!("# ta_element module={mi} offset={offset} kind={k} view nullish")
                }
                Err(why) => format!("# ta_element module={mi} offset={offset} refused={why}"),
            });
        }
        if let (Ok((k, nullish, view)), Some(mb)) = (verdict, bindings.get_mut(mi as usize)) {
            mb.ta_elements
                .push((offset, if nullish { k | NULLISH } else { k }));
            if view {
                mb.ta_view_elements.push(offset);
            }
        }
    }
}
