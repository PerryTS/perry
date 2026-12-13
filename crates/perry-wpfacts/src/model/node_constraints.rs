//! A node owns its attached constraints. A delayed declaration additionally
//! owns the invocation needed to install its body on the first matching value.
//!
//! The rules attached to a node are a set (`find`, `insert`): the node owns
//! that set, as it owns its successors (`Node::succ_set`). A short list is
//! its own set; a long one also carries the positions of its members,
//! open-addressed by the rule's hash. The list keeps attach order, and the
//! solver visits the rules in that order.
use super::Cons;
use crate::builtins::DeclaredArm;
use crate::pts::FxHasher;
use std::hash::{Hash, Hasher};
use std::ops::{Index, IndexMut};

#[derive(Clone, Debug)]
enum Entry {
    /// A member of the node's rule set.
    Rule(Cons),
    Pending(Box<(Cons, DeclaredArm)>),
    /// A rule an inert body attached to a node it does not own (D2,
    /// `Model::foreign_rule`): set aside, it is no member of the set. Only
    /// such a rule is rewritten in place (detached, then restored). Boxed,
    /// as the arms are: `Rule` is then the one variant that holds a `Cons`
    /// by value, and an entry is no larger than its rule.
    Aside(Box<Cons>),
    AsidePending(Box<(Cons, DeclaredArm)>),
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<Entry>() == std::mem::size_of::<Cons>());

impl Entry {
    fn rule(&self) -> &Cons {
        match self {
            Self::Rule(c) => c,
            Self::Aside(c) => c,
            Self::Pending(frame) | Self::AsidePending(frame) => &frame.0,
        }
    }

    fn rule_mut(&mut self) -> &mut Cons {
        match self {
            Self::Rule(c) => c,
            Self::Aside(c) => c,
            Self::Pending(frame) | Self::AsidePending(frame) => &mut frame.0,
        }
    }

    fn member(&self) -> Option<&Cons> {
        match self {
            Self::Rule(c) => Some(c),
            Self::Pending(frame) => Some(&frame.0),
            Self::Aside(_) | Self::AsidePending(_) => None,
        }
    }
}

/// A list this long or shorter is searched in place.
const SCAN: usize = 16;
const EMPTY: u32 = u32::MAX;

#[derive(Default, Clone, Debug)]
pub struct NodeConstraints {
    list: Vec<Entry>,
    /// Past `SCAN` entries: the positions of the members in `list`, at
    /// least twice as many slots as entries (a power of two).
    index: Option<Box<Vec<u32>>>,
}

fn slot(rule: &Cons, slots: usize) -> usize {
    let mut h = FxHasher::default();
    rule.hash(&mut h);
    (h.finish() >> (64 - slots.trailing_zeros())) as usize
}

fn place(index: &mut [u32], rule: &Cons, at: u32) {
    let mask = index.len() - 1;
    let mut s = slot(rule, index.len());
    while index[s] != EMPTY {
        s = (s + 1) & mask;
    }
    index[s] = at;
}

impl NodeConstraints {
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Cons> + ExactSizeIterator {
        self.list.iter().map(Entry::rule)
    }

    /// The position of `rule` when it is a member of the node's set.
    pub(crate) fn find(&self, rule: &Cons) -> Option<u32> {
        let Some(index) = &self.index else {
            return self
                .list
                .iter()
                .position(|e| e.member() == Some(rule))
                .map(|i| i as u32);
        };
        let mask = index.len() - 1;
        let mut s = slot(rule, index.len());
        loop {
            let at = index[s];
            if at == EMPTY {
                return None;
            }
            if self.list[at as usize].member() == Some(rule) {
                return Some(at);
            }
            s = (s + 1) & mask;
        }
    }

    /// Adds `rule`, no member yet (`find`), to the set, at the end of the list.
    pub(crate) fn insert(&mut self, rule: Cons, arm: Option<Box<(Cons, DeclaredArm)>>) {
        self.push(match arm {
            Some(frame) => Entry::Pending(frame),
            None => Entry::Rule(rule),
        });
    }

    /// Appends the set-aside `rule` (`Entry::Aside`): no member of the set.
    pub(crate) fn set_aside(&mut self, rule: Cons, arm: Option<Box<(Cons, DeclaredArm)>>) {
        self.push(match arm {
            Some(frame) => Entry::AsidePending(frame),
            None => Entry::Aside(Box::new(rule)),
        });
    }

    fn push(&mut self, entry: Entry) {
        let at = self.list.len() as u32;
        // Most nodes hold one or two rules: grow a short list 1, 2, 4 (a
        // `Vec` starts at four entries), then double as `push` does.
        if self.list.len() == self.list.capacity() && self.list.len() < 4 {
            self.list.reserve_exact(self.list.len().max(1));
        }
        self.list.push(entry);
        let len = self.list.len();
        let grow = match &self.index {
            Some(index) => len * 2 > index.len(),
            None => len > SCAN,
        };
        if grow {
            let mut index = vec![EMPTY; (len * 2).next_power_of_two()];
            for (i, e) in self.list.iter().enumerate() {
                if let Some(rule) = e.member() {
                    place(&mut index, rule, i as u32);
                }
            }
            self.index = Some(Box::new(index));
        } else if let (Some(index), Some(rule)) = (&mut self.index, self.list[at as usize].member())
        {
            place(index, rule, at);
        }
    }

    pub(crate) fn take_arm(&mut self, index: u32) -> Option<DeclaredArm> {
        let entry = &mut self.list[index as usize];
        let rule = *entry.rule();
        let plain = match entry {
            Entry::Rule(_) | Entry::Pending(_) => Entry::Rule(rule),
            Entry::Aside(_) | Entry::AsidePending(_) => Entry::Aside(Box::new(rule)),
        };
        match std::mem::replace(entry, plain) {
            Entry::Pending(frame) | Entry::AsidePending(frame) => Some(frame.1),
            Entry::Rule(_) | Entry::Aside(_) => None,
        }
    }
}

impl Index<usize> for NodeConstraints {
    type Output = Cons;

    fn index(&self, index: usize) -> &Cons {
        self.list[index].rule()
    }
}

impl IndexMut<usize> for NodeConstraints {
    /// Only a set-aside rule is rewritten: a member's position in the
    /// index is keyed by its rule.
    fn index_mut(&mut self, index: usize) -> &mut Cons {
        let entry = &mut self.list[index];
        debug_assert!(entry.member().is_none(), "a member rule is never rewritten");
        entry.rule_mut()
    }
}
