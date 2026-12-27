//! Argument formatting shared by Perry's console and host-surface members.
use crate::model::{CallId, CallSite, Cons, INSPECT_DEFAULT_LIMIT, Model, NodeId};

pub(crate) fn spread_elems(m: &mut Model, c: &CallSite) -> Vec<NodeId> {
    let ek = m.elem_key();
    let mut elems = Vec::new();
    for &s in &c.spread {
        let dst = m.node_l("console-spread-elems");
        m.cons(
            s,
            Cons::Load {
                key: ek,
                dst,
                region: m.thrown,
            },
        );
        elems.push(dst);
    }
    elems
}

/// Each displayed argument takes InspectShown at the ambient depth. A
/// possible first string containing a specifier puts ConsoleFormat on
/// the arguments it can consume. Both use the original throw region.
pub(crate) fn util_format(m: &mut Model, call: CallId, name: &str, rest: u8) {
    let c = m.calls[call as usize].clone();
    let r = m.reason("console argument (formatted by the runtime)");
    let elems = spread_elems(m, &c);
    // A spread can shift every later explicit argument to the right.
    // Only the known positional prefix can be excluded from a suffix.
    let rest = usize::from(rest);
    let prefix = if c.spread.is_empty() {
        c.args.len()
    } else if let Some(pos) = c.spread_pos.filter(|_| rest > 0) {
        (pos.fixed as usize).min(c.args.len())
    } else {
        // At offset zero Perry's console uses the call's first-argument flag.
        usize::from(c.first_arg_fixed)
    };
    let start = rest.min(prefix).min(c.args.len());
    let fixed = c.spread.is_empty() || rest < prefix;
    // `PERRY_WPF_IMPLSRC=1`: a formatting call whose first argument may
    // come from a spread (the call, its site and the function holding it).
    if !fixed && crate::solve::implsrc_on() {
        let f = m.call_place.get(&c.site).map(|&(f, _)| f);
        let fname = f
            .and_then(|f| m.funcs.get(f as usize))
            .map(|fi| fi.name.clone());
        eprintln!(
            "perry: wpfacts console-unfixed: call={call} site={} name={name} args={} spread={} fn={fname:?} site_call=({}, args={}, spread={}, ret={})",
            c.site,
            c.args.len(),
            c.spread.len(),
            m.calls
                .get(c.site as usize)
                .map_or(false, |s| s.first_arg_fixed),
            m.calls.get(c.site as usize).map_or(0, |s| s.args.len()),
            m.calls.get(c.site as usize).map_or(0, |s| s.spread.len()),
            m.calls.get(c.site as usize).map_or(0, |s| s.ret),
        );
    }
    let mut firsts = Vec::new();
    let mut later = Vec::new();
    for (i, &a) in c.args.iter().enumerate().skip(start) {
        if i <= rest {
            firsts.push(a);
        }
        if i > rest || !fixed {
            later.push(a);
        }
    }
    for &d in &elems {
        if !fixed {
            firsts.push(d);
        }
        later.push(d);
    }
    for &a in c.args[start..].iter().chain(&elems) {
        m.console_inspect(a, r, true, c.region, INSPECT_DEFAULT_LIMIT, true);
    }
    if !later.is_empty() {
        let agg = m.node_l("console-consumable");
        for &a in &later {
            m.edge(a, agg);
        }
        for &f in &firsts {
            m.cons(
                f,
                Cons::ConsoleFormat {
                    reason: r,
                    agg,
                    region: c.region,
                },
            );
        }
    }
}
