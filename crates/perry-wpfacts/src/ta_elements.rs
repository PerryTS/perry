//! Typed-array element sites (`ModuleBindings::ta_elements`, rule
//! R-TA-SITE).
//!
//! An element site (`IndexGet`, `IndexSet`, `IndexUpdate`, `PutValueSet`, by
//! its `element_offset`) has kind `K` when, at every copy of the site and
//! every summary instance's copy of it, the receiver node holds no
//! primitive (no `null`, no `undefined`), no ⊤, no marker, and only births
//! of typed-array OWNERS of kind `K`: tokens `Obj(tm, _)` of a template a
//! program `new K(n)` made (`gen/indexed_owner.rs`, `begin_indexed_owner`)
//! whose constructor argument holds Numbers and nothing else
//! (`Model::ta_birth_input`). Such a construction allocates its own
//! fixed-length, non-shared buffer (23.2.5.1.1 AllocateTypedArray with a
//! length): the object is an owner cell, never a view, never over a
//! resizable, shared or WebAssembly memory buffer. Every token of one birth,
//! whatever its context (the template's own token, a fresh-root or run-image
//! copy: `TokKind::Obj(tm, ctx)`), carries the template `tm`, and the
//! contract is keyed on `tm`, so all of them qualify alike.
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
//! observed by a read that may name its `buffer`, `byteOffset`, `parent` or
//! `offset` (`Model::ta_buffer_seen`) or reached unknown code (escaped), or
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
//! `# ta_element module= offset= kind=` or `refused=<why>`.

use crate::bindings::ModuleBindings;
use crate::model::{Model, NodeId, TokKind, TOP};
use crate::r#gen::Gen;
use std::collections::BTreeMap;

/// `PERRY_FACTS_TA_ELEMENTS=0` turns the fact off.
pub fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_TA_ELEMENTS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

const KIND_FLOAT64: u8 = 7;
const KIND_BIGINT64: u8 = 9;
const KIND_BIGUINT64: u8 = 10;

/// The owner kind of template `tm`: a program `new K(n)` whose argument
/// holds Numbers alone.
fn owner_kind(m: &Model, tm: u32) -> Option<u8> {
    let kind = *m.ta_elem.get(&tm)?;
    let input = &m.nodes[*m.ta_birth_input.get(&tm)? as usize];
    let numeric = input.prim == crate::model::prim::NUM
        && input
            .pts
            .to_sorted()
            .into_iter()
            .all(|v| v != TOP && m.beside_values(v));
    (numeric && !m.foreign.contains_key(&tm)).then_some(kind)
}

/// R-TA-VIEW: what the views of the program give the element sites.
#[derive(Default)]
struct Views {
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
    fn new(m: &Model) -> Views {
        let mut v = Views::default();
        let mut seen: std::collections::HashSet<u32> = m.ta_buffer_seen.iter().copied().collect();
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
                .any(|r| self.exposed.contains(r) || owner_kind(m, *r).is_none())
    }

    /// The kind of view template `tm`, or `None`. `depth` bounds the
    /// recursion through views of views (a cycle is refused).
    fn kind(&self, m: &Model, tm: u32, depth: u32) -> Option<u8> {
        let (keeps, srcs) = m.ta_views.get(&tm)?;
        if !keeps || depth > 8 || srcs.is_empty() {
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
            let k = owner_kind(m, stm).or_else(|| self.kind(m, stm, depth + 1))?;
            match kind {
                None => kind = Some(k),
                Some(j) if j == k => {}
                Some(_) => return None,
            }
        }
        kind
    }
}

/// The kind every value of node `n` has and whether a view is among them,
/// or why not.
fn node_kind(m: &Model, views: &Views, n: NodeId) -> Result<(u8, bool), &'static str> {
    let node = &m.nodes[n as usize];
    if node.prim != 0 {
        return Err("receiver:primitive");
    }
    if node.pts.is_empty() {
        return Err("receiver:empty");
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
        let k = match owner_kind(m, tm) {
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
    kind.map(|k| (k, view)).ok_or("receiver:empty")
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
    // A summarized body's node has one copy per instance (`Inst::fresh`):
    // the fact must hold for each of them too.
    let mut copies: std::collections::HashMap<NodeId, Vec<NodeId>> = Default::default();
    for inst in 0..m.sum.insts.len() as u32 {
        m.inst_copies(inst, |orig, copy| {
            copies.entry(orig).or_default().push(copy)
        });
    }
    let with_copies =
        |n: NodeId| std::iter::once(n).chain(copies.get(&n).into_iter().flatten().copied());
    let views = Views::new(m);
    // (module, offset) -> the kind and whether a view reaches the site, or
    // the first reason a copy refuses it.
    let mut sites: BTreeMap<(u32, u32), Result<(u8, bool), &'static str>> = BTreeMap::new();
    let mut seen: BTreeMap<(u32, u32), u8> = BTreeMap::new();
    for e in g.element_sites.iter().filter(|e| e.byte_offset != 0) {
        let key = (e.module, e.byte_offset);
        for n in with_copies(e.recv) {
            let here = node_kind(m, &views, n);
            if sabotage {
                if let Some(k) = any_kind(m, n) {
                    seen.entry(key).or_insert(k);
                }
            }
            let slot = sites.entry(key).or_insert(here);
            *slot = match (*slot, here) {
                (Err(why), _) | (Ok(_), Err(why)) => Err(why),
                (Ok((a, va)), Ok((b, vb))) if a == b => Ok((a, va || vb)),
                (Ok(_), Ok(_)) => Err("receiver:mixed-kinds"),
            };
        }
    }
    for ((mi, offset), verdict) in sites {
        let verdict = match verdict {
            Err(_) if sabotage => Ok((
                seen.get(&(mi, offset)).copied().unwrap_or(KIND_FLOAT64),
                false,
            )),
            v => v,
        };
        if let Some(p) = probe.as_deref_mut() {
            p.push(match verdict {
                Ok((k, false)) => format!("# ta_element module={mi} offset={offset} kind={k}"),
                Ok((k, true)) => format!("# ta_element module={mi} offset={offset} kind={k} view"),
                Err(why) => format!("# ta_element module={mi} offset={offset} refused={why}"),
            });
        }
        if let (Ok((k, view)), Some(mb)) = (verdict, bindings.get_mut(mi as usize)) {
            mb.ta_elements.push((offset, k));
            if view {
                mb.ta_view_elements.push(offset);
            }
        }
    }
}
