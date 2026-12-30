//! Once-only sets of the solve in less than one full key per member: the
//! solve files millions of members, and most of a member repeats another's.

use super::{CallId, Key, NodeId, Tok};
use crate::pts::{FxHashMap, FxHashSet};
use std::collections::hash_map::Entry;

/// (a, b, c, key): the members of one (a, b, c) differ in the key, and
/// there are several, so each triple is kept once and numbered.
#[derive(Default)]
pub struct KeysDone {
    group: FxHashMap<(u32, u32, u32), u32>,
    done: FxHashSet<(u32, Key)>,
}

impl KeysDone {
    /// Adds the member; false when it is there already.
    pub fn insert(&mut self, (a, b, c, key): (u32, u32, u32, Key)) -> bool {
        let next = self.group.len() as u32;
        let g = *self.group.entry((a, b, c)).or_insert(next);
        self.done.insert((g, key))
    }
}

/// The bindings (callee node, call, receiver) made (`Model::bind_via_bound`)
/// and the (callee node, call) pairs related to the call's relay. Nearly
/// every pair has one receiver.
#[derive(Default)]
pub struct CallThisDone {
    /// The first receiver of a pair.
    first: FxHashMap<(NodeId, CallId), Tok>,
    /// The bindings of its other receivers.
    other: FxHashSet<(NodeId, CallId, Tok)>,
    /// The pairs bound and not yet related (a binding runs others before
    /// it relates its own).
    due: FxHashSet<(NodeId, CallId)>,
}

impl CallThisDone {
    /// Adds the binding; false when it is there already.
    pub fn insert(&mut self, callee: NodeId, call: CallId, origin: Tok) -> bool {
        match self.first.entry((callee, call)) {
            Entry::Vacant(e) => {
                e.insert(origin);
                self.due.insert((callee, call));
                true
            }
            Entry::Occupied(e) => *e.get() != origin && self.other.insert((callee, call, origin)),
        }
    }

    /// The pair, which has a binding, is related now; false when it was.
    pub fn relate(&mut self, callee: NodeId, call: CallId) -> bool {
        debug_assert!(self.first.contains_key(&(callee, call)));
        self.due.remove(&(callee, call))
    }

    /// The number of bindings.
    pub fn len(&self) -> usize {
        self.first.len() + self.other.len()
    }

    pub fn is_empty(&self) -> bool {
        self.first.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Members with small ids, so that many repeat.
    fn members() -> impl Iterator<Item = (u32, u32, u32, u32)> {
        let mut x = 1u32;
        (0..20_000).map(move |_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 29, x >> 26 & 7, x >> 23 & 7, x >> 18 & 31)
        })
    }

    #[test]
    fn keys_done_answers_as_a_set_of_whole_members() {
        let (mut done, mut whole) = (KeysDone::default(), FxHashSet::default());
        for (a, b, c, d) in members() {
            let key = match d & 1 {
                0 => Key::Named(d >> 1),
                _ => Key::Any(d >> 1),
            };
            let m = (a, b, c, key);
            assert_eq!(done.insert(m), whole.insert(m), "{m:?}");
        }
        assert_eq!(done.done.len(), whole.len());
    }

    #[test]
    fn call_this_done_answers_as_two_sets() {
        let mut done = CallThisDone::default();
        let (mut bound, mut related) = (FxHashSet::default(), FxHashSet::default());
        for (a, b, c, d) in members() {
            let new = bound.insert((a, b, c));
            assert_eq!(done.insert(a, b, c), new);
            // A binding may run before the pair's first one relates it.
            if d != 0 {
                assert_eq!(done.relate(a, b), related.insert((a, b)));
            }
        }
        assert_eq!(done.len(), bound.len());
        assert!(!done.other.is_empty() && !done.is_empty());
    }
}
