//! The static label of each node (`Model::labels`). There are a few hundred
//! texts and tens of millions of nodes: a node holds two bytes that name its
//! text. Reads like a list of the texts.

use super::NodeVec;
use crate::pts::FxHashMap;
use std::ops::Index;

#[derive(Default)]
pub struct Labels {
    of: NodeVec<u16>,
    texts: Vec<&'static str>,
    /// A text by its address and length: an equal text at another address
    /// takes a number of its own.
    ids: FxHashMap<(usize, usize), u16>,
    /// The label pushed last: most nodes repeat it.
    last: Option<((usize, usize), u16)>,
}

impl Labels {
    pub fn push(&mut self, label: &'static str) {
        let key = (label.as_ptr() as usize, label.len());
        let id = match self.last {
            Some((k, id)) if k == key => id,
            _ => {
                let next = self.texts.len();
                let id = *self
                    .ids
                    .entry(key)
                    .or_insert_with(|| u16::try_from(next).expect("node labels"));
                if usize::from(id) == next {
                    self.texts.push(label);
                }
                self.last = Some((key, id));
                id
            }
        };
        self.of.push(id);
    }

    pub fn len(&self) -> usize {
        self.of.len()
    }

    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    pub fn get(&self, n: usize) -> Option<&&'static str> {
        self.of.get(n).map(|&id| &self.texts[usize::from(id)])
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &&'static str> {
        self.of.iter().map(|&id| &self.texts[usize::from(id)])
    }
}

impl Index<usize> for Labels {
    type Output = &'static str;

    fn index(&self, n: usize) -> &&'static str {
        &self.texts[usize::from(self.of[n])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_read_back_in_order() {
        let texts = ["inst", "param", "inst", "inst", "", "callret", "param"];
        let mut l = Labels::default();
        for t in texts {
            l.push(t);
        }
        assert_eq!(l.len(), texts.len());
        assert!(l.iter().copied().eq(texts));
        assert_eq!(
            (l[1], l.get(5), l.get(7)),
            ("param", Some(&"callret"), None)
        );
        assert_eq!(l.texts.len(), 4);
    }
}
