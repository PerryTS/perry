//! A node owns its attached constraints. A delayed declaration additionally
//! owns the invocation needed to install its body on the first matching value.
use super::Cons;
use crate::builtins::DeclaredArm;
use std::ops::{Index, IndexMut};

#[derive(Clone, Debug)]
enum Entry {
    Rule(Cons),
    Pending(Box<(Cons, DeclaredArm)>),
}

impl Entry {
    fn rule(&self) -> &Cons {
        match self {
            Self::Rule(c) => c,
            Self::Pending(frame) => &frame.0,
        }
    }

    fn rule_mut(&mut self) -> &mut Cons {
        match self {
            Self::Rule(c) => c,
            Self::Pending(frame) => &mut frame.0,
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct NodeConstraints(Vec<Entry>);

impl NodeConstraints {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Cons> + ExactSizeIterator {
        self.0.iter().map(Entry::rule)
    }

    pub(crate) fn push(&mut self, rule: Cons, arm: Option<Box<(Cons, DeclaredArm)>>) {
        self.0.push(match arm {
            Some(frame) => Entry::Pending(frame),
            None => Entry::Rule(rule),
        });
    }

    pub(crate) fn take_arm(&mut self, index: u32) -> Option<DeclaredArm> {
        let entry = &mut self.0[index as usize];
        let rule = *entry.rule();
        match std::mem::replace(entry, Entry::Rule(rule)) {
            Entry::Pending(frame) => Some(frame.1),
            Entry::Rule(_) => None,
        }
    }
}

impl Index<usize> for NodeConstraints {
    type Output = Cons;

    fn index(&self, index: usize) -> &Cons {
        self.0[index].rule()
    }
}

impl IndexMut<usize> for NodeConstraints {
    fn index_mut(&mut self, index: usize) -> &mut Cons {
        self.0[index].rule_mut()
    }
}
