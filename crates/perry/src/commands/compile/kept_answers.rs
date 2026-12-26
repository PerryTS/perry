//! Answers of a question that asks itself, each computed once.
//!
//! ResolveExport (ECMA-262 16.2.1.7.2.2) is a function of the module graph,
//! the module and the name, but a request already in progress resolves to
//! nothing. An answer that such a cut went into holds for this request only,
//! so it is kept no longer than the request that was cut is open.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::hash::Hash;

/// The answers of one graph.
pub(super) struct KeptAnswers<K, V> {
    kept: HashMap<K, V>,
    /// Position in `trail` of the outermost request in progress that each
    /// request on the trail was cut at; its own position until it is.
    open: HashMap<K, usize>,
    /// The requests in progress, and the finished ones that one of those cut.
    trail: Vec<K>,
}

pub(super) enum Asked<V> {
    Known(V),
    /// In progress, or finished with an answer that one in progress cut.
    Circular,
    /// The caller computes the answer and hands it to [`KeptAnswers::finish`].
    New(Request),
}

/// A request in progress.
pub(super) struct Request {
    position: usize,
    cut_at: usize,
}

impl<K, V> Default for KeptAnswers<K, V> {
    fn default() -> Self {
        Self {
            kept: HashMap::new(),
            open: HashMap::new(),
            trail: Vec::new(),
        }
    }
}

impl<K: Copy + Eq + Hash, V: Clone> KeptAnswers<K, V> {
    /// Ask for `key` while `asking`, if any, is being computed.
    pub(super) fn ask(&mut self, key: K, asking: Option<&mut Request>) -> Asked<V> {
        if let Some(answer) = self.kept.get(&key) {
            return Asked::Known(answer.clone());
        }
        let position = self.trail.len();
        match self.open.entry(key) {
            Entry::Occupied(open) => {
                if let Some(asking) = asking {
                    asking.cut_at = asking.cut_at.min(*open.get());
                }
                Asked::Circular
            }
            Entry::Vacant(open) => {
                open.insert(position);
                self.trail.push(key);
                Asked::New(Request {
                    position,
                    cut_at: position,
                })
            }
        }
    }

    /// `answer` is what `request`, made for `key` by `asking`, came to.
    pub(super) fn finish(
        &mut self,
        key: K,
        request: Request,
        answer: &V,
        asking: Option<&mut Request>,
    ) {
        let Request { position, cut_at } = request;
        if cut_at < position {
            self.open.insert(key, cut_at);
            if let Some(asking) = asking {
                asking.cut_at = asking.cut_at.min(cut_at);
            }
            return;
        }
        // Nothing outside this request cut it. What it cut can be asked anew.
        for cut in self.trail.drain(position..) {
            self.open.remove(&cut);
        }
        self.kept.insert(key, answer.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The leaves `node` reaches: every node's own number, over `edges`.
    fn reach(
        edges: &[Vec<usize>],
        answers: &mut KeptAnswers<usize, BTreeSet<usize>>,
        node: usize,
        asking: Option<&mut Request>,
        computed: &mut usize,
    ) -> BTreeSet<usize> {
        let mut asking = asking;
        let mut request = match answers.ask(node, asking.as_deref_mut()) {
            Asked::Known(answer) => return answer,
            Asked::Circular => return BTreeSet::new(),
            Asked::New(request) => request,
        };
        *computed += 1;
        let mut found = BTreeSet::from([node]);
        for &next in &edges[node] {
            found.extend(reach(edges, answers, next, Some(&mut request), computed));
        }
        answers.finish(node, request, &found, asking);
        found
    }

    fn walk(edges: &[Vec<usize>], node: usize, seen: &mut BTreeSet<usize>) {
        if seen.insert(node) {
            for &next in &edges[node] {
                walk(edges, next, seen);
            }
        }
    }

    /// Every graph of four nodes, asked in every rotation: a kept answer is
    /// the one a walk that starts at the node finds, whatever was asked first.
    #[test]
    fn a_kept_answer_is_the_answer_of_a_fresh_walk() {
        for bits in 0u32..1 << 16 {
            let edges: Vec<Vec<usize>> = (0..4)
                .map(|from| {
                    (0..4)
                        .filter(|to| bits >> (from * 4 + to) & 1 == 1)
                        .collect()
                })
                .collect();
            for first in 0..4 {
                let mut answers = KeptAnswers::default();
                for node in (0..4).map(|n| (n + first) % 4) {
                    let mut fresh = BTreeSet::new();
                    walk(&edges, node, &mut fresh);
                    let found = reach(&edges, &mut answers, node, None, &mut 0);
                    assert_eq!(found, fresh, "{edges:?}: {node} after {first}");
                    assert!(answers.open.is_empty() && answers.trail.is_empty());
                }
            }
        }
    }

    /// Without a cycle a node is computed once, by however many routes and
    /// however often it is asked.
    #[test]
    fn a_node_without_a_cycle_is_computed_once() {
        let edges = vec![vec![1, 2, 3], vec![3], vec![3, 1], vec![]];
        let mut answers = KeptAnswers::default();
        let mut computed = 0;
        for node in [0, 1, 0, 2, 3, 0] {
            reach(&edges, &mut answers, node, None, &mut computed);
        }
        assert_eq!(computed, 4);
    }
}
