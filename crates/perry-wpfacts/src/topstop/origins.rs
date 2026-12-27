//! What a stop report says about where a node, a rule and a copy edge were
//! made (`StopTop`). The solve makes tens of millions of each and a report
//! reads a few, so a program position, a solver line and a rule kind are
//! kept once and named by a small number here:
//! - a node has one 12-byte record, by its id;
//! - the rules of a node have one number each, in a block of the pool of
//!   their count's power of two (`RulePositions`);
//! - the copy edges are a byte log in the order they were made
//!   (`EdgeLog`): only a report asks for them, and it reads the whole log.

use super::NOPOS;
use crate::model::{NodeId, NodeVec, NO_NODE};
use crate::pts::FxHashMap;
use std::panic::Location;

/// Values named by the order they came in, from 1; 0 is none.
struct Names<K, V> {
    list: Vec<V>,
    of: FxHashMap<K, u32>,
    /// The last one asked for: most requests repeat it.
    last: Option<(K, u32)>,
}

impl<K, V> Default for Names<K, V> {
    fn default() -> Self {
        Names {
            list: Vec::new(),
            of: Default::default(),
            last: None,
        }
    }
}

impl<K: Copy + Eq + std::hash::Hash, V: Copy> Names<K, V> {
    fn name(&mut self, k: K, v: V) -> u32 {
        if let Some((_, id)) = self.last.filter(|l| l.0 == k) {
            return id;
        }
        let next = self.list.len() as u32 + 1;
        let id = *self.of.entry(k).or_insert(next);
        if id == next {
            self.list.push(v);
        }
        self.last = Some((k, id));
        id
    }

    fn get(&self, id: u32) -> Option<V> {
        self.list.get((id as usize).checked_sub(1)?).copied()
    }
}

/// A static string or location is named by its address: an equal one at
/// another address only takes a second number.
type StaticNames<T> = Names<usize, &'static T>;

fn short(id: u32) -> u16 {
    u16::try_from(id).expect("solver lines and rule kinds")
}

/// Where a node was made: numbers of `Origins`' lists, 0 for none.
#[derive(Clone, Copy)]
struct NodeOrigin {
    pos: u32,
    /// The node whose rule (or escape, or delivery) made it.
    from: NodeId,
    /// The kind of that rule.
    kind: u16,
    /// The solver line that made it, outside a program expression.
    line: u16,
}

const NO_ORIGIN: NodeOrigin = NodeOrigin {
    pos: 0,
    from: NO_NODE,
    kind: 0,
    line: 0,
};

/// The positions of the rules of each node, by index in its `cons`. A list
/// of `n` numbers is a block of the pool of `n`'s next power of two; one
/// number is held in place.
#[derive(Default)]
struct RulePositions {
    /// Per node: (the block in its pool, or the one number; the count).
    of: NodeVec<(u32, u32)>,
    pools: Vec<NodeVec<u32>>,
    /// Blocks a grown list left, per pool.
    free: Vec<Vec<u32>>,
}

fn pool_of(len: u32) -> usize {
    len.next_power_of_two().trailing_zeros() as usize
}

impl RulePositions {
    fn get(&self, n: NodeId, ci: u32) -> u32 {
        match self.of.get(n as usize) {
            Some(&(at, len)) if ci < len => match pool_of(len) {
                0 => at,
                p => self.pools[p][((at as usize) << p) + ci as usize],
            },
            _ => 0,
        }
    }

    fn block(&mut self, p: usize) -> u32 {
        while self.pools.len() <= p {
            self.pools.push(NodeVec::new());
            self.free.push(Vec::new());
        }
        if let Some(b) = self.free[p].pop() {
            return b;
        }
        let pool = &mut self.pools[p];
        let b = (pool.len() >> p) as u32;
        for _ in 0..1usize << p {
            pool.push(0);
        }
        b
    }

    fn push(&mut self, n: NodeId, pos: u32) {
        let (at, len) = self.of[n as usize];
        let (p, q) = (pool_of(len.max(1)), pool_of(len + 1));
        let to = if q == 0 {
            pos
        } else if len != 0 && p == q {
            self.pools[p][((at as usize) << p) + len as usize] = pos;
            at
        } else {
            let to = self.block(q);
            let start = (to as usize) << q;
            for i in 0..len as usize {
                self.pools[q][start + i] = match p {
                    0 => at,
                    _ => self.pools[p][((at as usize) << p) + i],
                };
            }
            if p != 0 {
                self.free[p].push(at);
            }
            self.pools[q][start + len as usize] = pos;
            to
        };
        self.of[n as usize] = (to, len + 1);
    }

    fn set(&mut self, n: NodeId, ci: u32, pos: u32) {
        while self.of.len() <= n as usize {
            self.of.push((0, 0));
        }
        while self.of[n as usize].1 < ci {
            self.push(n, 0);
        }
        match self.of[n as usize] {
            (_, len) if len == ci => self.push(n, pos),
            (at, len) => match pool_of(len) {
                0 => self.of[n as usize].0 = pos,
                p => self.pools[p][((at as usize) << p) + ci as usize] = pos,
            },
        }
    }
}

/// What a copy edge made with no program position records.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NoposEdge {
    pub(crate) line: &'static Location<'static>,
    /// The rule being applied: its node and its index there.
    pub(crate) rule: Option<(NodeId, u32)>,
    pub(crate) phase: &'static str,
}

/// The copy edges in the order they were made: each a few numbers of seven
/// bits per byte, the nodes as the distance from the edge before.
#[derive(Default)]
struct EdgeLog {
    chunks: Vec<Vec<u8>>,
    last: (NodeId, NodeId, u32),
    len: u64,
}

const CHUNK: usize = 1 << 18;
/// The longest record: a tag with a node, a node, and four numbers.
const RECORD: usize = 64;

fn put(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn take(from: &mut std::slice::Iter<'_, u8>) -> Option<u64> {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let b = *from.next()?;
        v |= u64::from(b & 0x7f) << shift;
        if b < 0x80 {
            return Some(v);
        }
        shift += 7;
    }
}

/// The distance from `from` to `to`, small for a near one on either side.
fn step(from: u32, to: u32) -> u64 {
    let d = i64::from(to) - i64::from(from);
    ((d << 1) ^ (d >> 63)) as u64
}

fn stepped(from: u32, d: u64) -> u32 {
    (i64::from(from) + ((d >> 1) as i64 ^ -((d & 1) as i64))) as u32
}

impl EdgeLog {
    fn chunk(&mut self) -> &mut Vec<u8> {
        if self
            .chunks
            .last()
            .is_none_or(|c| c.capacity() - c.len() < RECORD)
        {
            self.chunks.push(Vec::with_capacity(CHUNK));
        }
        self.chunks.last_mut().unwrap()
    }

    /// Edge `a -> b` at position `Ok(pos)`, or without one at `Err((line,
    /// phase, rule))`.
    fn push(&mut self, a: NodeId, b: NodeId, at: Result<u32, (u32, u32, Option<(NodeId, u32)>)>) {
        let (a0, b0, p0) = self.last;
        let out = self.chunk();
        put(out, step(a0, a) << 1 | u64::from(at.is_err()));
        put(out, step(b0, b));
        let mut p = p0;
        match at {
            Ok(pos) => {
                put(out, step(p0, pos));
                p = pos;
            }
            Err((line, phase, rule)) => {
                put(out, u64::from(line));
                put(out, u64::from(phase) << 1 | u64::from(rule.is_some()));
                if let Some((n, ci)) = rule {
                    put(out, step(a, n));
                    put(out, u64::from(ci));
                }
            }
        }
        self.last = (a, b, p);
        self.len += 1;
    }

    #[allow(clippy::type_complexity)]
    fn each(
        &self,
        mut f: impl FnMut(NodeId, NodeId, Result<u32, (u32, u32, Option<(NodeId, u32)>)>),
    ) {
        let (mut a, mut b, mut p) = (0, 0, 0);
        for c in &self.chunks {
            let mut i = c.iter();
            while let Some(tag) = take(&mut i) {
                let mut num = || take(&mut i).expect("a whole record");
                a = stepped(a, tag >> 1);
                b = stepped(b, num());
                let at = if tag & 1 == 0 {
                    p = stepped(p, num());
                    Ok(p)
                } else {
                    let line = num() as u32;
                    let ph = num();
                    let rule = (ph & 1 != 0).then(|| (stepped(a, num()), num() as u32));
                    Err((line, (ph >> 1) as u32, rule))
                };
                f(a, b, at);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Origins {
    positions: Names<(u32, u32), (u32, u32)>,
    lines: StaticNames<Location<'static>>,
    words: StaticNames<str>,
    nodes: NodeVec<NodeOrigin>,
    rules: RulePositions,
    edges: EdgeLog,
}

impl Origins {
    fn pos_id(&mut self, p: (u32, u32)) -> u32 {
        match p {
            NOPOS => 0,
            p => self.positions.name(p, p),
        }
    }

    fn pos_at(&self, id: u32) -> (u32, u32) {
        self.positions.get(id).unwrap_or(NOPOS)
    }

    fn line_id(&mut self, l: &'static Location<'static>) -> u32 {
        self.lines.name(std::ptr::from_ref(l) as usize, l)
    }

    fn word_id(&mut self, w: &'static str) -> u32 {
        if w.is_empty() {
            return 0;
        }
        self.words.name(w.as_ptr() as usize, w)
    }

    fn node_mut(&mut self, n: NodeId) -> &mut NodeOrigin {
        while self.nodes.len() <= n as usize {
            self.nodes.push(NO_ORIGIN);
        }
        &mut self.nodes[n as usize]
    }

    /// The program position of node `n`.
    pub(crate) fn node_pos(&self, n: NodeId) -> (u32, u32) {
        self.nodes
            .get(n as usize)
            .map_or(NOPOS, |o| self.pos_at(o.pos))
    }

    pub(crate) fn set_node_pos(&mut self, n: NodeId, p: (u32, u32)) {
        let id = self.pos_id(p);
        self.node_mut(n).pos = id;
    }

    /// Node `n` was made outside a program expression, at `line`, by the
    /// rule of kind `kind` on `from` (`None`: by what `from` sent).
    pub(crate) fn set_node_maker(
        &mut self,
        n: NodeId,
        from: NodeId,
        kind: Option<&'static str>,
        line: &'static Location<'static>,
    ) {
        let kind = short(kind.map_or(0, |k| self.word_id(k)));
        let line = short(self.line_id(line));
        let o = self.node_mut(n);
        (o.from, o.kind, o.line) = (from, kind, line);
    }

    /// The node whose rule made `n` (`NO_NODE`: a program expression did),
    /// and that rule's kind.
    pub(crate) fn node_maker(&self, n: NodeId) -> (NodeId, Option<&'static str>) {
        self.nodes.get(n as usize).map_or((NO_NODE, None), |o| {
            (o.from, self.words.get(u32::from(o.kind)))
        })
    }

    /// The solver line that made `n`, outside a program expression.
    pub(crate) fn node_line(&self, n: NodeId) -> Option<&'static Location<'static>> {
        self.lines.get(u32::from(self.nodes.get(n as usize)?.line))
    }

    /// The program position of rule `ci` of node `n`.
    pub(crate) fn rule_pos(&self, n: NodeId, ci: u32) -> (u32, u32) {
        self.pos_at(self.rules.get(n, ci))
    }

    pub(crate) fn set_rule_pos(&mut self, n: NodeId, ci: u32, p: (u32, u32)) {
        let id = self.pos_id(p);
        self.rules.set(n, ci, id);
    }

    /// Copy edge `a -> b` was made at program position `p`.
    pub(crate) fn edge(&mut self, a: NodeId, b: NodeId, p: (u32, u32)) {
        let id = self.pos_id(p);
        self.edges.push(a, b, Ok(id));
    }

    /// Copy edge `a -> b` was made with no program position.
    pub(crate) fn nopos_edge(&mut self, a: NodeId, b: NodeId, e: NoposEdge) {
        let line = self.line_id(e.line);
        let phase = self.word_id(e.phase);
        self.edges.push(a, b, Err((line, phase, e.rule)));
    }

    /// Records of copy edges (one made again counts again).
    pub(crate) fn edges(&self) -> u64 {
        self.edges.len
    }

    /// The positions of the copy edges `keep` accepts, the last record of
    /// each edge.
    pub(crate) fn edge_positions(
        &self,
        keep: impl Fn(NodeId, NodeId) -> bool,
    ) -> FxHashMap<(NodeId, NodeId), (u32, u32)> {
        let mut m = FxHashMap::default();
        self.edges.each(|a, b, at| {
            if let (Ok(p), true) = (at, keep(a, b)) {
                m.insert((a, b), self.pos_at(p));
            }
        });
        m
    }

    /// The copy edges into `to` made with no program position, by source.
    pub(crate) fn nopos_edges_into(&self, to: NodeId) -> FxHashMap<NodeId, NoposEdge> {
        let mut m = FxHashMap::default();
        self.edges.each(|a, b, at| {
            if let (Err((line, phase, rule)), true) = (at, b == to) {
                let line = self.lines.get(line).expect("a recorded line");
                let phase = self.words.get(phase).unwrap_or("");
                m.insert(a, NoposEdge { line, rule, phase });
            }
        });
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_positions_read_back_across_growth() {
        let mut r = RulePositions::default();
        // Lists of several lengths, grown in turns so that blocks are left
        // and taken again.
        for ci in 0..70u32 {
            for n in 0..40u32 {
                if ci < n * 2 {
                    r.set(n, ci, 1 + n * 1000 + ci);
                }
            }
        }
        for n in 0..40u32 {
            for ci in 0..80u32 {
                let want = if ci < (n * 2).min(70) {
                    1 + n * 1000 + ci
                } else {
                    0
                };
                assert_eq!(r.get(n, ci), want, "node {n} rule {ci}");
            }
        }
        // A rule before it is 0 when it was not recorded; a second record
        // replaces the first.
        r.set(100, 2, 7);
        assert_eq!([r.get(100, 0), r.get(100, 1), r.get(100, 2)], [0, 0, 7]);
        r.set(100, 1, 9);
        r.set(100, 2, 8);
        assert_eq!([r.get(100, 0), r.get(100, 1), r.get(100, 2)], [0, 9, 8]);
        r.set(101, 0, 3);
        r.set(101, 0, 4);
        assert_eq!(r.get(101, 0), 4);
        assert_eq!(r.get(5000, 0), 0);
    }

    #[test]
    fn edges_read_back_in_order_with_their_makers() {
        let mut o = Origins::default();
        let line = Location::caller();
        let mut want = Vec::new();
        let mut x = 1u32;
        for i in 0..120_000u32 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let (a, b) = match i % 5 {
                0 => (u32::MAX - 1, 0),
                1 => (0, u32::MAX - 1),
                _ => (x >> 7, x % 977),
            };
            if i % 3 == 0 {
                let rule = (i % 2 == 0).then_some((x, i));
                let phase = ["", "bind", "attach"][i as usize % 3];
                o.nopos_edge(a, b, NoposEdge { line, rule, phase });
                want.push((a, b, None, rule));
            } else {
                let p = (i % 7, x % 5000);
                o.edge(a, b, p);
                want.push((a, b, Some(p), None));
            }
        }
        assert!(o.edges.chunks.len() > 1);
        assert_eq!(o.edges(), want.len() as u64);
        let mut got = Vec::new();
        o.edges.each(|a, b, at| {
            got.push(match at {
                Ok(p) => (a, b, Some(o.pos_at(p)), None),
                Err((l, _, r)) => {
                    assert_eq!(o.lines.get(l), Some(line));
                    (a, b, None, r)
                }
            })
        });
        assert!(got == want);
    }

    #[test]
    fn the_last_record_of_an_edge_and_the_maker_of_a_node() {
        let mut o = Origins::default();
        let line = Location::caller();
        o.edge(4, 9, (1, 10));
        o.edge(5, 9, (1, 20));
        o.edge(4, 9, (1, 30));
        let e = NoposEdge {
            line,
            rule: Some((3, 2)),
            phase: "bind",
        };
        o.nopos_edge(6, 9, e);
        let p = o.edge_positions(|_, b| b == 9);
        assert_eq!((p[&(4, 9)], p[&(5, 9)], p.len()), ((1, 30), (1, 20), 2));
        assert_eq!(o.nopos_edges_into(9).get(&6), Some(&e));
        assert!(o.nopos_edges_into(8).is_empty());

        o.set_node_pos(2, (1, 40));
        o.set_node_maker(3, 2, Some("load"), line);
        assert_eq!((o.node_pos(2), o.node_pos(3)), ((1, 40), NOPOS));
        assert_eq!(o.node_maker(3), (2, Some("load")));
        assert_eq!(o.node_maker(2), (NO_NODE, None));
        assert_eq!((o.node_line(3), o.node_line(2)), (Some(line), None));
        assert_eq!(o.node_pos(900), NOPOS);
    }
}
