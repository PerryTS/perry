//! R-HELD (ii): every realm body that runs a dispatch helper declares the
//! call (HELDCHECK1 design 3).
//!
//! A dispatch helper is the runtime function that loops over runtime-held
//! state (a pool, or an internal slot list) and calls its members; it is
//! marked once at its definition (`realm_decl! { dispatch = { .. } }`,
//! `#[inline(never)]`; realm-v1.json `dispatch`). From the call graph the
//! GC classes come from, each realm body (declared, `open` or undeclared:
//! the solver models some undeclared bodies by hand, `console.log`) that
//! can reach a helper must declare a `calls` of one of the helper's keys.
//! An `open` body fails too: `open` hands its own arguments to unknown
//! code, it does not run the members of a held key that has not escaped.
//! With this check in force, a held key some declaration names is one whose
//! synchronous runtime callers the model sees (R-HELD (i) relies on it).
//!
//! The graph alone cannot tell a callback dispatch from a getter or a
//! coercion (every body reaches a JS entry); the marker can.
use crate::births::{body_nodes, Body, ROUTER};
use crate::effects::realm_effect::{held_calls, held_stores, parse_held_key, HeldKey, RealmEffect};
use crate::graph::Graph;
use anyhow::{bail, Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

/// One dispatch helper of the manifest.
pub struct Dispatch {
    pub keys: Vec<String>,
    pub symbol: String,
    pub at: String,
}

/// The dispatch helpers of a `realm-v1.json` manifest.
pub fn dispatch(manifest: &str) -> Result<Vec<Dispatch>> {
    let v: serde_json::Value = serde_json::from_str(manifest).context("realm manifest JSON")?;
    let mut out = Vec::new();
    for d in v["dispatch"].as_array().into_iter().flatten() {
        let at = format!("{}:{}", d["source"].as_str().unwrap_or_default(), d["line"]);
        let keys = d["keys"]
            .as_array()
            .with_context(|| format!("{at}: dispatch without keys"))?
            .iter()
            .map(|k| k.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .with_context(|| format!("{at}: a dispatch key is no string"))?;
        let symbol = d["body"]
            .as_str()
            .and_then(|s| s.strip_prefix("source:"))
            .with_context(|| format!("{at}: dispatch body has no source symbol"))?
            .to_owned();
        out.push(Dispatch { keys, symbol, at });
    }
    Ok(out)
}

/// The declared effects of every realm declaration, by name (`None`: the
/// declaration states none).
pub fn declared_effects(manifest: &str) -> Result<HashMap<String, Option<Vec<RealmEffect>>>> {
    let v: serde_json::Value = serde_json::from_str(manifest).context("realm manifest JSON")?;
    let mut out = HashMap::new();
    for d in v["declarations"]
        .as_array()
        .context("manifest has no declarations")?
    {
        let Some(name) = d["name"].as_str() else {
            continue;
        };
        let effects = match d.get("effects") {
            Some(e) => Some(
                serde_json::from_value(e.clone())
                    .with_context(|| format!("{name}: effects do not match the schema"))?,
            ),
            None => None,
        };
        out.insert(name.to_owned(), effects);
    }
    Ok(out)
}

#[derive(Default)]
pub struct Report {
    pub lines: Vec<String>,
    pub failures: usize,
}

fn backward(
    g: &Graph,
    extra_pred: &[Vec<usize>],
    seeds: &[usize],
    cut: &[bool],
) -> Vec<Option<usize>> {
    let mut next = vec![None; g.nodes.len()];
    let mut work = VecDeque::new();
    for &i in seeds {
        next[i] = Some(i);
        work.push_back(i);
    }
    while let Some(t) = work.pop_front() {
        for &c in g.pred[t].iter().chain(&extra_pred[t]) {
            if next[c].is_none() && !cut[c] {
                next[c] = Some(t);
                work.push_back(c);
            }
        }
    }
    next
}

fn path(g: &Graph, next: &[Option<usize>], mut i: usize) -> String {
    let mut steps = vec![g.label(i)];
    while let Some(n) = next[i].filter(|&n| n != i) {
        i = n;
        steps.push(g.label(i));
        if steps.len() > 12 {
            steps.push("...".into());
            break;
        }
    }
    steps
        .iter()
        .map(|s| {
            s.rsplit("::")
                .next()
                .unwrap_or(s)
                .chars()
                .take(60)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(" -> ")
}

/// The verdict of one body against the keys of a helper it reaches.
pub fn verdict(effects: Option<&[RealmEffect]>, keys: &[HeldKey<'_>]) -> Result<(), &'static str> {
    let Some(effects) = effects.filter(|e| !e.is_empty()) else {
        return Err("runs the members of held state but declares no effects");
    };
    if effects.iter().any(|e| matches!(e, RealmEffect::Open)) {
        return Err("runs the members of held state but is `open` (open does not call them)");
    }
    let mut called = false;
    held_calls(effects, &mut |k| called |= keys.contains(&k));
    if called {
        Ok(())
    } else {
        Err("runs the members of held state but declares no call of them")
    }
}

/// Checks every realm body against every dispatch helper. `cut`: the
/// functions not entered (panic, teardown: the js reach's cuts).
/// `undeclared`: declarations read as stating no effects (sabotage runs).
pub fn check(
    g: &Graph,
    extra_pred: &[Vec<usize>],
    cut: &[bool],
    manifest: &str,
    undeclared: &[String],
) -> Result<Report> {
    let helpers = dispatch(manifest)?;
    if helpers.is_empty() {
        bail!("the manifest names no dispatch helper: the check would be vacuous");
    }
    let mut effects = declared_effects(manifest)?;
    for name in undeclared {
        match effects.get_mut(name) {
            Some(e) => *e = None,
            None => bail!("--undeclare {name}: no such realm declaration"),
        }
    }
    let mut report = Report::default();
    // A dispatch key no declaration stores into is no key (a misspelling).
    let mut stored: BTreeSet<HeldKey<'_>> = BTreeSet::new();
    for e in effects.values().flatten() {
        held_stores(e, &mut |k| {
            stored.insert(k);
        });
    }
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for i in 0..g.nodes.len() {
        for s in g.spellings(i) {
            by_name.entry(s).or_default().push(i);
        }
    }
    let mut bodies: Vec<Body> = crate::births::bodies(manifest)?;
    for b in &mut bodies {
        // The router is every bound method's entry: the members' own
        // bodies are what a call of one runs past it.
        b.symbols.retain(|s| s != ROUTER);
    }
    let nodes = body_nodes(g, &bodies);
    let mut reaching = 0usize;
    let mut fails: BTreeMap<String, String> = BTreeMap::new();
    for h in &helpers {
        let keys = h
            .keys
            .iter()
            .map(|k| parse_held_key(k).with_context(|| format!("{}: dispatch key {k}", h.at)))
            .collect::<Result<Vec<_>>>()?;
        for k in &keys {
            if !stored.contains(k) {
                report.failures += 1;
                report.lines.push(format!(
                    "{}: dispatch key {k} is stored into by no declaration",
                    h.at
                ));
            }
        }
        let Some(seeds) = by_name.get(h.symbol.as_str()) else {
            report.failures += 1;
            report.lines.push(format!(
                "{}: dispatch helper {} is not in the call graph (inlined? it must be #[inline(never)])",
                h.at, h.symbol
            ));
            continue;
        };
        let next = backward(g, extra_pred, seeds, cut);
        let mut here = 0usize;
        for (b, ns) in bodies.iter().zip(&nodes) {
            let Some(ns) = ns else { continue };
            let Some(&i) = ns.iter().find(|&&i| next[i].is_some()) else {
                continue;
            };
            here += 1;
            let declared = effects.get(&b.name).and_then(|e| e.as_deref());
            if let Err(why) = verdict(declared, &keys) {
                fails
                    .entry(format!("{}: {why} ({})", b.name, h.keys.join(" | ")))
                    .or_insert_with(|| path(g, &next, i));
            }
        }
        reaching += here;
        report.lines.push(format!(
            "held-helper: {} keys={} bodies_reaching={here}",
            h.symbol.rsplit("::").next().unwrap_or(&h.symbol),
            h.keys.join(",")
        ));
    }
    for (line, p) in fails {
        report.failures += 1;
        report.lines.push(format!("FAIL {line}\n    path: {p}"));
    }
    report.lines.push(format!(
        "held-check: helpers={} bodies={} bodies_reaching={reaching} failures={}",
        helpers.len(),
        bodies.len(),
        report.failures
    ));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::verdict;
    use crate::effects::realm_effect::*;
    use std::borrow::Cow;

    fn slot(root: RealmSlotRoot, steps: Vec<RealmSlotStep>) -> RealmSlot {
        RealmSlot {
            root,
            steps: Cow::Owned(steps),
        }
    }

    fn call(callee: RealmSlot) -> RealmEffect {
        RealmEffect::Calls {
            callee,
            this: RealmOperand::Prim(Cow::Borrowed(&[RealmPrim::Undefined])),
            args: Cow::Borrowed(&[]),
            host: false,
            if_callable: None,
            construct: false,
        }
    }

    const POOL: &str = "node:diagnostics_channel:subscribers";

    #[test]
    fn a_body_reaching_a_helper_declares_a_call_of_its_key() {
        let keys = [HeldKey::Pool(POOL)];
        let pool = slot(RealmSlotRoot::Pool(PoolName(POOL)), vec![]);
        assert!(verdict(Some(&[call(pool)]), &keys).is_ok());
        // Undeclared (console.log before F1), open, or declaring something else: fails.
        assert!(verdict(None, &keys).is_err());
        assert!(verdict(Some(&[RealmEffect::Open]), &keys).is_err());
        let other = slot(RealmSlotRoot::Arg(0), vec![]);
        assert!(verdict(Some(&[call(other)]), &keys).is_err());
        // A store into the pool is no call of it.
        let store = RealmEffect::Stores {
            src: RealmOperand::Slot(slot(RealmSlotRoot::Arg(0), vec![])),
            dst: slot(RealmSlotRoot::Pool(PoolName(POOL)), vec![]),
            interface: None,
        };
        assert!(verdict(Some(&[store]), &keys).is_err());
    }

    #[test]
    fn a_multi_key_helper_needs_a_call_on_one_key() {
        let keys = [
            HeldKey::Internal("listeners"),
            HeldKey::Internal("nodelisteners"),
        ];
        let listeners = slot(
            RealmSlotRoot::This,
            vec![
                RealmSlotStep::Internal(Cow::Borrowed("listeners")),
                RealmSlotStep::Elems,
                RealmSlotStep::Field(Cow::Borrowed("handleEvent")),
            ],
        );
        assert!(verdict(Some(&[call(listeners)]), &keys).is_ok());
        let nested = RealmEffect::When {
            local: 0,
            kind: RealmArmKind::Callable,
            effects: Cow::Owned(vec![call(slot(
                RealmSlotRoot::Arg(0),
                vec![RealmSlotStep::Internal(Cow::Borrowed("nodelisteners"))],
            ))]),
        };
        assert!(verdict(Some(&[nested]), &keys).is_ok());
    }
}
