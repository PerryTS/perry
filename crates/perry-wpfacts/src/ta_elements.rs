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
//! R-TA-SITE-NULLISH: the receiver may also hold `null` and/or `undefined`
//! (a hole or an out-of-bounds read of an array of owners adds `undefined`).
//! Element get, set and update on either is a TypeError (7.1.18 ToObject,
//! in GetValue / PutValue), so the site keeps kind `K` with the bit
//! [`NULLISH`]: codegen tests the receiver for a heap pointer (any pointer
//! is such an owner) and sends `null` and `undefined` to the site's runtime
//! exit, which throws. No other primitive is admitted.
//!
//! What the fact does not cover stays with codegen's run-time tests: the key
//! (an integral Number below the cell's live length; a detached owner has
//! length 0) and the stored value (a Number; anything else goes to the
//! runtime path, which converts it before the index check). The BigInt kinds
//! are not published.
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

/// The owner kind of template `tm`: a program birth that allocates its own
/// fixed-length buffer.
///
/// - `new K(n)` and `Buffer.alloc(n)` whose length argument holds Numbers
///   alone (AllocateTypedArray with a length; lib/buffer.js `alloc` is
///   `new FastBuffer(size)` over its own ArrayBuffer, never the pool).
/// - R-TA-OWNER-COPY: `new K(src)` whose argument holds Numbers and/or a
///   typed array, a Buffer or an Array of the program (23.2.5.1
///   TypedArray(...args): InitializeTypedArrayFromTypedArray and
///   InitializeTypedArrayFromList / FromArrayLike allocate a fresh buffer
///   of the source's length). Only an ArrayBuffer or SharedArrayBuffer
///   argument makes a view; ⊤, a marker whose values are not beside it,
///   any other object and any other primitive are refused.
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
    let prims = if copies {
        input.prim & !prim::NUM == 0 && (input.prim != 0 || !input.pts.is_empty())
    } else {
        input.prim == prim::NUM
    };
    let admitted = prims
        && input
            .pts
            .to_sorted()
            .into_iter()
            .all(|v| v != TOP && (m.beside_values(v) || source(v)));
    (admitted && !m.foreign.contains_key(&tm)).then_some(kind)
}

/// The kind every object value of node `n` has and whether the node also
/// holds `null` or `undefined` (and no other primitive), or why not.
fn node_kind(m: &Model, n: NodeId) -> Result<(u8, bool), &'static str> {
    let node = &m.nodes[n as usize];
    if node.prim & !(prim::NULL | prim::UNDEF) != 0 {
        return Err("receiver:primitive");
    }
    let nullish = node.prim != 0;
    if node.pts.is_empty() {
        // `null` / `undefined` alone: every access throws.
        return Err(if nullish {
            "receiver:primitive"
        } else {
            "receiver:empty"
        });
    }
    if node.pts.contains_tok(TOP) {
        return Err("receiver:top");
    }
    let mut kind = None;
    for t in node.pts.to_sorted() {
        let TokKind::Obj(tm, _) = m.toks[t as usize] else {
            return Err("receiver:not-typed-array");
        };
        if m.is_marker(t) {
            return Err("receiver:marker");
        }
        let Some(k) = owner_kind(m, tm) else {
            return Err(if m.ta_elem.contains_key(&tm) {
                "receiver:not-owner"
            } else {
                "receiver:not-typed-array"
            });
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
    kind.map(|k| (k, nullish)).ok_or("receiver:empty")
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
    let mut sites: BTreeMap<(u32, u32), Result<(u8, bool), &'static str>> = BTreeMap::new();
    let mut seen: BTreeMap<(u32, u32), u8> = BTreeMap::new();
    for (key, copies) in recvs {
        for n in m.dead_copies_dropped(copies) {
            let here = node_kind(m, n);
            if sabotage {
                if let Some(k) = any_kind(m, n) {
                    seen.entry(key).or_insert(k);
                }
            }
            let slot = sites.entry(key).or_insert(here);
            *slot = match (*slot, here) {
                (Err(why), _) | (Ok(_), Err(why)) => Err(why),
                (Ok((a, x)), Ok((b, y))) if a == b => Ok((a, x || y)),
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
                Ok((k, true)) => {
                    format!("# ta_element module={mi} offset={offset} kind={k} nullish")
                }
                Err(why) => format!("# ta_element module={mi} offset={offset} refused={why}"),
            });
        }
        if let (Ok((k, nullish)), Some(mb)) = (verdict, bindings.get_mut(mi as usize)) {
            mb.ta_elements
                .push((offset, if nullish { k | NULLISH } else { k }));
        }
    }
}
