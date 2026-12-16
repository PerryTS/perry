//! Lookups filed on one token, for the event that runs them again.

use std::hash::Hash;

/// Distinct entries in filing order. A busy receiver files thousands, so the
/// duplicate check is a set beside the list, not a scan of it.
#[derive(Clone)]
pub struct Filed<T> {
    list: Vec<T>,
    seen: crate::pts::FxHashSet<T>,
}

impl<T> Default for Filed<T> {
    fn default() -> Self {
        Filed {
            list: Vec::new(),
            seen: Default::default(),
        }
    }
}

impl<T: Copy + Eq + Hash> Filed<T> {
    pub fn push(&mut self, e: T) {
        if self.seen.insert(e) {
            self.list.push(e);
        }
    }

    pub fn list(&self) -> &[T] {
        &self.list
    }

    pub fn into_list(self) -> Vec<T> {
        self.list
    }
}

impl<T: Copy + Eq + Hash> FromIterator<T> for Filed<T> {
    fn from_iter<I: IntoIterator<Item = T>>(entries: I) -> Self {
        let mut filed = Filed::default();
        entries.into_iter().for_each(|e| filed.push(e));
        filed
    }
}
