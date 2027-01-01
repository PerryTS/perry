//! [`HeldValues`]: a list of JS values that owns its roots.
//!
//! A `Vec<f64>` lies on the Rust heap, which the stack scan does not read: a
//! value whose only name is its element there is lost at the next collection.
//! `HeldValues` is that list with its buffer named to the collector, so it can
//! be returned, filled across allocating calls and passed on as a slice.

use super::*;

/// What the elements are stored in. The native handle is the value itself. On
/// wasm a handle belongs to a scope, which a list outlives: its store is a
/// list of its own that the collector walks.
#[cfg(not(target_arch = "wasm32"))]
type Store = RootedSlice<'static>;
#[cfg(target_arch = "wasm32")]
type Store = super::held_list::HeldList;

#[cfg(not(target_arch = "wasm32"))]
#[inline(always)]
fn element(value: f64) -> RuntimeHandle<'static> {
    RuntimeHandle::of_word(value.to_bits())
}
#[cfg(target_arch = "wasm32")]
#[inline(always)]
fn element(value: f64) -> u64 {
    value.to_bits()
}

/// A growable list of values, rooted until it is dropped.
#[must_use = "the values are rooted until the list is dropped"]
#[derive(Default)]
pub struct HeldValues(Store);

impl HeldValues {
    #[inline]
    pub fn new() -> Self {
        Self(Store::new())
    }

    #[inline]
    pub fn with_capacity(capacity: usize) -> Self {
        Self(Store::with_capacity(capacity))
    }

    #[inline]
    pub fn push(&mut self, value: f64) {
        self.0.push(element(value));
    }

    /// The last value; the list no longer roots it.
    #[inline]
    pub fn pop(&mut self) -> Option<f64> {
        let last = self.last().copied();
        let _ = self.0.pop();
        last
    }

    #[inline]
    pub fn truncate(&mut self, len: usize) {
        self.0.truncate(len);
    }
}

impl std::ops::Deref for HeldValues {
    type Target = [f64];

    #[inline(always)]
    fn deref(&self) -> &[f64] {
        let stored = &self.0[..];
        // SAFETY: an element is one transparent 64-bit word.
        unsafe { std::slice::from_raw_parts(stored.as_ptr().cast(), stored.len()) }
    }
}

impl Extend<f64> for HeldValues {
    fn extend<I: IntoIterator<Item = f64>>(&mut self, values: I) {
        // Every element is stored before the iterator runs again.
        for value in values {
            self.push(value);
        }
    }
}

impl FromIterator<f64> for HeldValues {
    fn from_iter<I: IntoIterator<Item = f64>>(values: I) -> Self {
        let values = values.into_iter();
        let mut held = Self::with_capacity(values.size_hint().0);
        held.extend(values);
        held
    }
}

impl From<&[f64]> for HeldValues {
    fn from(values: &[f64]) -> Self {
        values.iter().copied().collect()
    }
}

/// Yields the values; those not yet yielded, and those already yielded, stay
/// rooted until the iterator is dropped.
pub struct HeldValuesIter {
    values: HeldValues,
    next: usize,
}

impl Iterator for HeldValuesIter {
    type Item = f64;

    #[inline]
    fn next(&mut self) -> Option<f64> {
        let value = self.values.get(self.next).copied()?;
        self.next += 1;
        Some(value)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let left = self.values.len() - self.next;
        (left, Some(left))
    }
}

impl ExactSizeIterator for HeldValuesIter {}

impl IntoIterator for HeldValues {
    type Item = f64;
    type IntoIter = HeldValuesIter;

    #[inline]
    fn into_iter(self) -> HeldValuesIter {
        HeldValuesIter {
            values: self,
            next: 0,
        }
    }
}

impl<'a> IntoIterator for &'a HeldValues {
    type Item = &'a f64;
    type IntoIter = std::slice::Iter<'a, f64>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
impl std::fmt::Debug for HeldValues {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

#[cfg(test)]
impl PartialEq<Vec<f64>> for HeldValues {
    fn eq(&self, other: &Vec<f64>) -> bool {
        **self == **other
    }
}
