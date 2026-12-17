//! Rule R-SITE-ARR-NULLISH: the `Arr` representation of an element read's
//! receiver at the site (`ModuleBindings::site_arr_reps`).
//!
//! A binding's rep (`bindings::arr_rep`) is the join over every value the
//! binding holds, so one `undefined` anywhere in it (a missing table, an
//! element read past the end) refuses the rep for every read of it. At one
//! read `x[k]` the receiver node is the value of that read: the read's def-use
//! web (rule WEB) under the narrowings that hold there. When that node, at
//! every live copy of the site (summary instances included; a copy holding
//! nothing never runs, `Model::dead_copies_dropped`), holds plain program
//! Arrays (`arr_rep_beside`, with `undefined` and `null` left out of
//! account) and nothing else but `undefined`/`null`, the site gets that
//! rep, with `nullish` when some copy may hold `undefined` or `null`.
//!
//! Codegen (`expr::index_get::proven_array::site_rep_read`) reads such a
//! site through the rep tier when the binding has no `Arr` rep of its own:
//! one compare of the word against `undefined` and `null` in front, whose
//! miss is the generic read. `undefined[k]` / `null[k]` throw the TypeError
//! of ECMA-262 13.3.2.1 (EvaluatePropertyAccessWithExpressionKey) through
//! 7.1.18 ToObject, so the cold arm is the spec's own result, not a second
//! copy of the code. Reads only (`ElementOp::Read`).
//!
//! `PERRY_FACTS_SITE_ARR_REPS=0` exports none. The negative control
//! `PERRY_FACTS_SABOTAGE=sitearr` drops the nullish bit (the compare is not
//! emitted, so an `undefined` receiver reaches the load; the check-mode
//! witness must catch it). The dump prints one `# site_arr_rep` line per
//! site that gets the rep.

use crate::bindings::{arr_rep_beside, ArrRep, ModuleBindings};
use crate::derive::ElementOp;
use crate::model::{prim, NodeId};
use crate::r#gen::Gen;
use std::collections::BTreeMap;

/// `PERRY_FACTS_SITE_ARR_REPS=0` turns the fact off.
pub fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_SITE_ARR_REPS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// Fill `ModuleBindings::site_arr_reps` (module docs).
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
    let mut copies: std::collections::HashMap<NodeId, Vec<NodeId>> = Default::default();
    for inst in 0..m.sum.insts.len() as u32 {
        m.inst_copies(inst, |orig, copy| {
            copies.entry(orig).or_default().push(copy)
        });
    }
    // (module, offset) -> every receiver copy of the site; a site any copy
    // of which is no read is left out.
    let mut recvs: BTreeMap<(u32, u32), Option<Vec<NodeId>>> = BTreeMap::new();
    for e in g.element_sites.iter().filter(|e| e.byte_offset != 0) {
        let slot = recvs
            .entry((e.module, e.byte_offset))
            .or_insert_with(|| Some(Vec::new()));
        match (slot.as_mut(), e.op) {
            (Some(v), ElementOp::Read) => {
                v.push(e.recv);
                v.extend(copies.get(&e.recv).into_iter().flatten().copied());
            }
            _ => *slot = None,
        }
    }
    for ((mi, offset), recv) in recvs {
        let Some(recv) = recv else { continue };
        let live = m.dead_copies_dropped(recv);
        if live.iter().all(|&n| m.holds_nothing(n)) {
            continue;
        }
        let Some(rep) = arr_rep_beside(m, &live, prim::UNDEF | prim::NULL) else {
            continue;
        };
        let nullish = !sabotage
            && live
                .iter()
                .any(|&n| m.nodes[n as usize].prim & (prim::UNDEF | prim::NULL) != 0);
        if let Some(p) = probe.as_deref_mut() {
            p.push(format!(
                "# site_arr_rep module={mi} offset={offset} rep={}{}",
                site_rep_label(&rep),
                if nullish { " nullish" } else { "" }
            ));
        }
        if let Some(mb) = bindings.get_mut(mi as usize) {
            mb.site_arr_reps.push((offset, rep, nullish));
        }
    }
}

fn site_rep_label(r: &ArrRep) -> String {
    crate::bindings::Rep::Arr(*r).name()
}
