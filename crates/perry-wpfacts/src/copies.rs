//! Every run's copy of each shared body node, read once off the solved
//! graph.
//!
//! A summarized function's instance runs its body on copies of the body's
//! nodes (`Model::inst_copies`), so a fact about a shared node is a
//! statement about the node and all its copies. Nearly every step of the
//! derive asks for them; the instances are final by then, so one table
//! (`Gen::copies`, built when the derive starts) answers them all.

use crate::model::{FnIdx, Model, NodeId, NO_NODE};
use crate::pts::FxHashMap;

#[derive(Default)]
pub(crate) struct Copies {
    /// `nodes[start[n]..start[n + 1]]`: the copies of shared node `n`, in
    /// instance order.
    start: Vec<u32>,
    nodes: Vec<NodeId>,
    /// The copies of a summary slot that has no shared node (`NO_NODE`).
    unnamed: Vec<NodeId>,
    /// Per summarized function, the shared node of each fresh slot.
    slots: Vec<Vec<NodeId>>,
    /// (first copy, its `slots` entry) per instance with copies, ascending:
    /// an instance's copies are consecutive nodes.
    runs: Vec<(NodeId, u32)>,
    /// `runs` in instance order.
    by_inst: Vec<(NodeId, u32)>,
    built: bool,
}

impl Copies {
    pub(crate) fn new(m: &Model) -> Copies {
        let mut slots: Vec<Vec<NodeId>> = Vec::new();
        let mut of_fn: FxHashMap<FnIdx, u32> = FxHashMap::default();
        let mut runs: Vec<(NodeId, u32)> = Vec::new();
        for it in &m.sum.insts {
            if it.fresh == NO_NODE {
                continue;
            }
            let at = *of_fn.entry(it.f).or_insert_with(|| {
                slots.push(m.sum.of[&it.f].fresh_slots().collect());
                slots.len() as u32 - 1
            });
            runs.push((it.fresh, at));
        }
        // Counting sort by shared node: one pass for the sizes, one that
        // places each copy, both in instance order.
        let mut uses = vec![0u32; slots.len()];
        for &(_, at) in &runs {
            uses[at as usize] += 1;
        }
        let named = |o: &&NodeId| **o != NO_NODE;
        let top = slots.iter().flatten().filter(named).max();
        let mut start = vec![0u32; top.map_or(0, |&o| o as usize + 2)];
        for (origs, &n) in slots.iter().zip(&uses) {
            for &o in origs.iter().filter(named) {
                start[o as usize + 1] += n;
            }
        }
        for i in 1..start.len() {
            start[i] += start[i - 1];
        }
        let mut next = start.clone();
        let mut nodes = vec![NO_NODE; start.last().map_or(0, |&n| n as usize)];
        let mut unnamed = Vec::new();
        for &(fresh, at) in &runs {
            for (&o, c) in slots[at as usize].iter().zip(fresh..) {
                if o == NO_NODE {
                    unnamed.push(c);
                } else {
                    let i = &mut next[o as usize];
                    nodes[*i as usize] = c;
                    *i += 1;
                }
            }
        }
        let by_inst = runs.clone();
        runs.sort_unstable();
        Copies {
            start,
            nodes,
            unnamed,
            slots,
            by_inst,
            runs,
            built: true,
        }
    }

    /// Every (shared node, its copy), in instance order.
    pub(crate) fn each(&self, mut f: impl FnMut(NodeId, NodeId)) {
        for &(fresh, at) in &self.by_inst {
            for (&o, c) in self.slots[at as usize].iter().zip(fresh..) {
                if o != NO_NODE {
                    f(o, c);
                }
            }
        }
    }

    /// The copies of shared node `n`, in instance order.
    pub(crate) fn of(&self, n: NodeId) -> &[NodeId] {
        debug_assert!(self.built, "the copies are read before the solve ended");
        if n == NO_NODE {
            return &self.unnamed;
        }
        match (self.start.get(n as usize), self.start.get(n as usize + 1)) {
            (Some(&a), Some(&b)) => &self.nodes[a as usize..b as usize],
            _ => &[],
        }
    }

    /// The shared node `copy` is a copy of.
    pub(crate) fn orig(&self, copy: NodeId) -> Option<NodeId> {
        let i = self.runs.partition_point(|&(fresh, _)| fresh <= copy);
        let (fresh, at) = self.runs[i.checked_sub(1)?];
        self.slots[at as usize]
            .get((copy - fresh) as usize)
            .copied()
    }
}
