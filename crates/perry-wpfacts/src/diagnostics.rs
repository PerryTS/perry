//! Observational dump data. Never add constraints, nodes, tokens or proof inputs here.
use crate::model::*;
use std::collections::{BTreeMap, BTreeSet};

mod capture;
mod collect;
pub(crate) use capture::{recorded, Capture};
mod keyread;
pub(crate) use collect::{collect, why_json};
mod keysnap;
mod trace;
pub(crate) use keyread::keyread;
pub(crate) use keysnap::keysnap_plan;
pub use keysnap::KeySnap;
pub(crate) use trace::Trace;

/// Diagnostic data only; never consulted by ordinary facts.
#[derive(Default)]
pub(crate) struct BirthCensus {
    pub injections: BTreeSet<(
        NodeId,
        String,
        u32,
        String,
        NodeId,
        u32,
        Tok,
        u32,
        Option<(Tok, Atom)>,
    )>,
    pub top_edges: BTreeSet<(NodeId, NodeId)>,
    pub escapes: BTreeSet<(Tok, NodeId, u32, Tok, u32, Option<(Tok, Atom)>)>,
    pub sinks: BTreeSet<(NodeId, NodeId, u32, Tok, u32, Option<(Tok, Atom)>)>,
    /// (token, key, source node, call, parent, proto): `proto` is the prototype value node
    /// a `settle_native_given` write is made for (`NO_NODE` for every other write).
    pub writes: BTreeSet<(Tok, u32, NodeId, u32, Tok, NodeId)>,
    /// The operation that gave `t` the prototype `src` (`Model::given_prototype`): its cause node and call.
    pub given: BTreeMap<(Tok, NodeId), (NodeId, u32)>,
    /// The prototype whose delayed give `settle_native_given` is writing (census only).
    pub settling_proto: Option<NodeId>,
    pub reads: BTreeSet<(Tok, Atom, bool, u32)>,
    /// The receiver a missed intrinsic method call was looked up on, by call.
    pub read_origins: BTreeMap<u32, Tok>,
    pub pending_gate: Option<(Tok, Atom, bool, u32)>,
    pub active_gate: Option<(Tok, Atom)>,
    pub injecting: bool,
    pub suppress: Option<String>,
    pub suppressed: usize,
    /// The first write that opened each native-write gate (holder, key or
    /// `u32::MAX` for every key), in the order the solver opened them.
    pub openers: BTreeMap<(Tok, u32), Opener>,
    /// One clock for every census event that may cause a later one: gate
    /// openers, first ⊤ arrivals, first escapes. A cause chain follows
    /// strictly smaller numbers, so it ends at a seed, never in a loop.
    pub seq: u32,
    /// Each node's first ⊤ arrival (`birth-arrival`).
    pub arrivals: BTreeMap<NodeId, Arrival>,
    /// The node an injection (`add_top`/`add_tok`) is seeding, with the
    /// gate it replays: its arrival names no copy source.
    pub inject_at: Option<(NodeId, Option<(Tok, Atom)>)>,
    /// The store (site, receiver node) whose rule is running.
    pub store_ctx: Option<(u32, Option<NodeId>)>,
}

/// A node's first ⊤ (`birth-arrival`): the copy source it came from, or the
/// rule context of the injection that seeded it.
pub(crate) struct Arrival {
    pub seq: u32,
    pub src: NodeId,
    pub cause: NodeId,
    pub call: u32,
    pub parent: Tok,
    pub injected: bool,
    pub gate: Option<(Tok, Atom)>,
}

/// The write that first opened a gate (`birth-opener`).
pub(crate) struct Opener {
    pub seq: u32,
    pub what: String,
    pub site: u32,
    pub recv: NodeId,
    pub cause: NodeId,
    pub call: u32,
    pub parent: Tok,
    pub func: FnIdx,
}

impl BirthCensus {
    pub fn tick(&mut self) -> u32 {
        self.seq += 1;
        self.seq
    }
    pub fn node_gate(&mut self, n: NodeId) -> Option<(Tok, Atom)> {
        self.active_gate.or_else(|| {
            let (t, a, call, id) = self.pending_gate?;
            if !call && id == n {
                self.pending_gate = None;
                Some((t, a))
            } else {
                None
            }
        })
    }
}

impl Model {
    pub(crate) fn census_native_read(&mut self, t: Tok, a: Atom, miss: NativeMiss) {
        if !self.diagnostic.as_ref().is_some_and(|d| d.census.is_some()) {
            return;
        }
        let written = crate::builtins::census_native_written(self, t, a);
        let c = self.diagnostic.as_mut().unwrap().census.as_mut().unwrap();
        let (call, id) = match miss {
            NativeMiss::Load(n)
            | NativeMiss::Lookup(n, _)
            | NativeMiss::Global(n, _)
            | NativeMiss::Store(n, _) => (false, n),
            NativeMiss::Call(_, n) | NativeMiss::PrimCall(_, n) | NativeMiss::New(n) => (true, n),
        };
        if let NativeMiss::Call(origin, n) = miss {
            c.read_origins.insert(n, origin);
        }
        c.reads.insert((t, a, call, id));
        c.pending_gate = written.then_some((t, a, call, id));
    }
    /// The first write that opens gate (`t`, `k`): `note_native_write` for
    /// a builtin prototype, ⊤ or a namespace. A store names its site and
    /// receiver node; ordinary function-object fields open no global gate.
    pub(crate) fn census_opener(
        &mut self,
        t: Tok,
        k: Option<Atom>,
        what: &str,
        store: Option<(u32, Option<NodeId>)>,
    ) {
        let func = self.cur_fn;
        let Some(d) = self.diagnostic.as_mut() else {
            return;
        };
        let Some(c) = d.census.as_mut() else {
            return;
        };
        let key = (t, k.unwrap_or(u32::MAX));
        if c.openers.contains_key(&key) {
            return;
        }
        let (site, recv) = store.or(c.store_ctx).unwrap_or((u32::MAX, None));
        let seq = c.tick();
        c.openers.insert(
            key,
            Opener {
                seq,
                what: what.into(),
                site,
                recv: recv.unwrap_or(NO_NODE),
                cause: d.cause_node.unwrap_or(NO_NODE),
                call: d.cur_call.unwrap_or(u32::MAX),
                parent: d.escaping.last().copied().unwrap_or(u32::MAX),
                func,
            },
        );
    }
    /// The store rule's site while it notes a native write (census only).
    pub(crate) fn census_store_ctx(&mut self, ctx: Option<(u32, Option<NodeId>)>) {
        if let Some(c) = self.diagnostic.as_mut().and_then(|d| d.census.as_mut()) {
            c.store_ctx = ctx;
        }
    }
    pub(crate) fn census_native_write(&mut self, t: Tok, k: Option<Atom>) {
        let Some(d) = self.diagnostic.as_mut() else {
            return;
        };
        let Some(c) = d.census.as_mut() else {
            return;
        };
        c.writes.insert((
            t,
            k.unwrap_or(u32::MAX),
            d.cause_node.unwrap_or(NO_NODE),
            d.cur_call.unwrap_or(u32::MAX),
            d.escaping.last().copied().unwrap_or(u32::MAX),
            c.settling_proto.unwrap_or(NO_NODE),
        ));
    }
    /// The operation giving `t` the prototype `src`, the first time (census only).
    pub(crate) fn census_given(&mut self, t: Tok, src: NodeId) {
        let Some(d) = self.diagnostic.as_mut() else {
            return;
        };
        let Some(c) = d.census.as_mut() else {
            return;
        };
        c.given.entry((t, src)).or_insert((
            d.cause_node.unwrap_or(NO_NODE),
            d.cur_call.unwrap_or(u32::MAX),
        ));
    }
    /// What gave `t` the prototype `src`: (cause node, call), `None` when unrecorded.
    pub(crate) fn census_given_by(&self, t: Tok, src: NodeId) -> Option<(NodeId, u32)> {
        let c = self.diagnostic.as_ref()?.census.as_ref()?;
        c.given.get(&(t, src)).copied()
    }
    /// Mark the writes made next as the delayed give of `proto` (census only).
    pub(crate) fn census_settling(&mut self, proto: Option<NodeId>) {
        if let Some(c) = self.diagnostic.as_mut().and_then(|d| d.census.as_mut()) {
            c.settling_proto = proto;
        }
    }
}

pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn nums<T: std::fmt::Display>(v: impl IntoIterator<Item = T>) -> String {
    format!(
        "[{}]",
        v.into_iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",")
    )
}
fn opt(n: Option<u32>) -> String {
    n.map_or_else(|| "null".into(), |n| n.to_string())
}
fn strings(v: impl IntoIterator<Item = String>) -> String {
    format!(
        "[{}]",
        v.into_iter()
            .map(|x| quote(&x))
            .collect::<Vec<_>>()
            .join(",")
    )
}
