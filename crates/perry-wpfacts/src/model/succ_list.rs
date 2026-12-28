//! A node's successors in insertion order. Most nodes have at most three:
//! those are held in place, so the common node allocates nothing for its
//! successors; a longer list is a `Vec`. Either way the list reads as one
//! slice in insertion order.
use super::NodeId;
use super::id_set::NodeSet;
use std::ops::Deref;

const INLINE: usize = 3;

#[derive(Clone, Debug)]
pub enum SuccList {
    Inline(u8, [NodeId; INLINE]),
    Heap(Vec<NodeId>),
    /// A long list with the set of its successors: exact edge dedup for
    /// hubs (a function's return node can be offered the same edge millions
    /// of times).
    Hub(Box<Hub>),
}

#[derive(Clone, Debug)]
pub struct Hub {
    list: Vec<NodeId>,
    set: NodeSet,
}

/// A list this long gets its set with its next successor.
const SCAN: usize = 16;

#[cfg(target_pointer_width = "64")]
const _: () = assert!(std::mem::size_of::<SuccList>() == std::mem::size_of::<Vec<NodeId>>());

impl Default for SuccList {
    fn default() -> Self {
        SuccList::Inline(0, [0; INLINE])
    }
}

impl Deref for SuccList {
    type Target = [NodeId];

    fn deref(&self) -> &[NodeId] {
        match self {
            SuccList::Inline(len, items) => &items[..*len as usize],
            SuccList::Heap(v) => v,
            SuccList::Hub(h) => &h.list,
        }
    }
}

/// Appends `b` to a list on the heap, which grows by a quarter: doubling
/// left a quarter of the storage unused.
fn push(v: &mut Vec<NodeId>, b: NodeId) {
    if v.len() == v.capacity() {
        v.reserve_exact(v.len() / 4 + 2);
    }
    v.push(b);
}

impl SuccList {
    pub(crate) fn release_index(&mut self) {
        if let Self::Hub(hub) = self {
            *self = Self::Heap(std::mem::take(&mut hub.list));
        }
    }

    pub fn linked(&self, b: NodeId) -> bool {
        match self {
            SuccList::Hub(h) => h.set.contains(b),
            _ => self.contains(&b),
        }
    }

    /// Appends `b`; false when it is there already.
    pub fn insert(&mut self, b: NodeId) -> bool {
        if let SuccList::Hub(h) = self {
            let new = h.set.insert(b);
            if new {
                push(&mut h.list, b);
            }
            return new;
        }
        if self.contains(&b) {
            return false;
        }
        self.push(b);
        if self.len() > SCAN {
            if let SuccList::Heap(v) = self {
                let list = std::mem::take(v);
                let set = NodeSet::of(&list);
                *self = SuccList::Hub(Box::new(Hub { list, set }));
            }
        }
        true
    }

    /// Appends `b` at the end of a list without a set.
    fn push(&mut self, b: NodeId) {
        match self {
            SuccList::Inline(len, items) if (*len as usize) < INLINE => {
                items[*len as usize] = b;
                *len += 1;
            }
            SuccList::Inline(_, items) => {
                let mut v = Vec::with_capacity(2 * INLINE);
                v.extend_from_slice(&items[..]);
                v.push(b);
                *self = SuccList::Heap(v);
            }
            SuccList::Heap(v) => push(v, b),
            SuccList::Hub(_) => unreachable!("a hub takes successors by `insert`"),
        }
    }

    /// Keeps the successors `keep` accepts, in order (`Vec::retain`).
    pub fn retain(&mut self, mut keep: impl FnMut(&NodeId) -> bool) {
        match self {
            SuccList::Inline(len, items) => {
                let mut kept = 0;
                for i in 0..*len as usize {
                    let b = items[i];
                    if keep(&b) {
                        items[kept] = b;
                        kept += 1;
                    }
                }
                *len = kept as u8;
            }
            SuccList::Heap(v) => v.retain(keep),
            SuccList::Hub(h) => {
                let Hub { list, set } = &mut **h;
                let len = list.len();
                list.retain(keep);
                if list.len() != len {
                    *set = NodeSet::of(list);
                }
            }
        }
    }

    /// Room for successors without growing (statistics).
    pub fn capacity(&self) -> usize {
        match self {
            SuccList::Inline(..) => INLINE,
            SuccList::Heap(v) => v.capacity(),
            SuccList::Hub(h) => h.list.capacity(),
        }
    }
}

impl<'a> IntoIterator for &'a SuccList {
    type Item = &'a NodeId;
    type IntoIter = std::slice::Iter<'a, NodeId>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
