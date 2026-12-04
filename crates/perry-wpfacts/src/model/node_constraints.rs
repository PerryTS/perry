//! A node owns its attached constraints. A delayed declaration additionally
//! owns the invocation needed to install its body on the first matching value.
use super::Cons;
use crate::builtins::DeclaredArm;
use std::ops::{Index, IndexMut};

#[derive(Clone, Debug)]
struct Entry {
    rule: Cons,
    pending: Option<Box<DeclaredArm>>,
}

#[derive(Default, Clone, Debug)]
pub struct NodeConstraints(Vec<Entry>);

impl NodeConstraints {
    pub fn len(&self) -> usize { self.0.len() }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Cons> + ExactSizeIterator {
        self.0.iter().map(|entry| &entry.rule)
    }

    pub(crate) fn push(&mut self, rule: Cons, pending: Option<Box<DeclaredArm>>) {
        self.0.push(Entry { rule, pending });
    }

    pub(crate) fn take_arm(&mut self, index: u32) -> Option<Box<DeclaredArm>> {
        self.0[index as usize].pending.take()
    }
}

impl Index<usize> for NodeConstraints {
    type Output = Cons;
    fn index(&self, index: usize) -> &Cons { &self.0[index].rule }
}

impl IndexMut<usize> for NodeConstraints {
    fn index_mut(&mut self, index: usize) -> &mut Cons { &mut self.0[index].rule }
}
