//! Which for-of loops over a source annotated `Map` or `Set` walk that
//! collection by index (`ModuleBindings::collection_walks`).
//!
//! `GetIterator(v)` (ECMA-262 7.4.3) reads `v[@@iterator]`, and the loop then
//! calls the `next` of what it returns (14.7.5.6). perry-hir
//! `collection_walk` asks the value at the loop's entry whether both are the
//! builtin ones. The answer is yes for the whole run when every value of the
//! source, in every copy of the loop, is a token the builtin constructor bore
//! that keeps the iteration it was born with (`Model::record_entry_holds`): no own
//! `@@iterator`, the prototype it was born with, not in unknown code.
//! The runtime refuses every write that would change the `@@iterator` of
//! `%Map.prototype%` or `%Set.prototype%`, or `next` / `return` of the two
//! iterator prototypes, so the inherited ones are the builtin ones.
//!
//! The judgement is made once the solve has ended: a token that qualified
//! may stop to. `perry_hir::collection_walk::take_index_walks` then leaves
//! the question and the iterator's arm out. Check mode asks the value again
//! at the entry of each such loop. The negative control
//! `PERRY_FACTS_SABOTAGE=collection-walk` claims every loop.
use crate::bindings::ModuleBindings;
use crate::r#gen::Gen;
use std::collections::BTreeMap;

pub(crate) fn collect(g: &Gen<'_>, bindings: &mut [ModuleBindings], sabotage: bool) {
    let m = &g.m;
    if m.aborted || m.unit_mode {
        return;
    }
    // A marker stands for values that are not in the node that holds it; it
    // is no object token, so it refuses the loop.
    let mut loops: BTreeMap<(u32, u32), bool> = BTreeMap::new();
    let mut filled: BTreeMap<(u32, u32), bool> = BTreeMap::new();
    for &(module, at, source, of) in &m.collection_walks {
        let own = std::iter::once(source).chain(g.copies.of(source).iter().copied());
        for n in own {
            let node = &m.nodes[n as usize];
            let toks = node.pts.to_sorted();
            let holds = node.prim == 0
                && !node.dropped()
                && toks.iter().all(|&t| m.record_entry_holds(t, of));
            *loops.entry((module, at)).or_insert(true) &= holds;
            *filled.entry((module, at)).or_default() |= !toks.is_empty();
        }
    }
    for ((module, at), holds) in loops {
        // Offset 0 names no place in the source.
        let proven = at != 0 && (sabotage || (holds && filled[&(module, at)]));
        let of = &mut bindings[module as usize];
        if proven {
            of.collection_walks.push(at);
        } else {
            of.collection_walks_open.push(at);
        }
    }
}
