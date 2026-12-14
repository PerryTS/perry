//! A widget registry whose handles carry a generation, so a released slot can
//! be reused without a stale handle reaching the new occupant.
//!
//! A handle is `generation << 24 | (index + 1)`: nonzero, and below 2^48 so it
//! survives the NaN-box pointer payload. Generation 0 handles equal the plain
//! 1-based positions, so a registry that never releases hands out the same
//! numbers as a `Vec`. Freed slots are reused oldest first, and the generation
//! is 24 bits: a stale handle aliases a live one only after its slot has been
//! reused 2^24 times.

use std::collections::VecDeque;

const INDEX_BITS: u32 = 24;
const GENERATION_MASK: u32 = (1 << 24) - 1;

/// Slot vector with a free list, addressed by generation-tagged handles.
pub struct Slots<T> {
    entries: Vec<Entry<T>>,
    free: VecDeque<u32>,
}

struct Entry<T> {
    generation: u32,
    value: Option<T>,
}

impl<T> Default for Slots<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Slots<T> {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            free: VecDeque::new(),
        }
    }

    pub fn insert(&mut self, value: T) -> i64 {
        let index = match self.free.pop_front() {
            Some(index) => index as usize,
            None => {
                assert!(
                    self.entries.len() < 1 << INDEX_BITS,
                    "more than 2^24 live widgets"
                );
                self.entries.push(Entry {
                    generation: 0,
                    value: None,
                });
                self.entries.len() - 1
            }
        };
        let entry = &mut self.entries[index];
        entry.value = Some(value);
        handle(index, entry.generation)
    }

    pub fn get(&self, handle: i64) -> Option<&T> {
        let (index, generation) = split(handle)?;
        self.entries
            .get(index)
            .filter(|e| e.generation == generation)?
            .value
            .as_ref()
    }

    pub fn get_mut(&mut self, handle: i64) -> Option<&mut T> {
        let (index, generation) = split(handle)?;
        self.entries
            .get_mut(index)
            .filter(|e| e.generation == generation)?
            .value
            .as_mut()
    }

    /// Take the value out and retire `handle`; a stale handle removes nothing.
    pub fn remove(&mut self, handle: i64) -> Option<T> {
        let (index, generation) = split(handle)?;
        let entry = self
            .entries
            .get_mut(index)
            .filter(|e| e.generation == generation)?;
        let value = entry.value.take()?;
        entry.generation = (entry.generation + 1) & GENERATION_MASK;
        self.free.push_back(index as u32);
        Some(value)
    }

    /// Live entries with their current handles, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (i64, &T)> {
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, e)| e.value.as_ref().map(|v| (handle(index, e.generation), v)))
    }

    pub fn len(&self) -> usize {
        self.entries.len() - self.free.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The 0-based slot a handle names, whatever its generation.
pub fn slot_index(handle: i64) -> Option<usize> {
    split(handle).map(|(index, _)| index)
}

fn handle(index: usize, generation: u32) -> i64 {
    (i64::from(generation) << INDEX_BITS) | (index as i64 + 1)
}

fn split(handle: i64) -> Option<(usize, u32)> {
    if !(1..1 << 48).contains(&handle) {
        return None;
    }
    let index = ((handle as u32) & ((1 << INDEX_BITS) - 1)).checked_sub(1)? as usize;
    Some((index, (handle >> INDEX_BITS) as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_handles_are_dense_one_based_positions() {
        let mut slots = Slots::new();
        assert_eq!([slots.insert('a'), slots.insert('b')], [1, 2]);
        assert_eq!(slots.get(2), Some(&'b'));
        assert_eq!(slots.get(0), None);
        assert_eq!(slots.get(3), None);
    }

    #[test]
    fn a_reused_slot_is_unreachable_through_the_old_handle() {
        let mut slots = Slots::new();
        let old = slots.insert("old");
        assert_eq!(slots.remove(old), Some("old"));
        let new = slots.insert("new");
        assert_ne!(new, old);
        assert_eq!(new & 0xff_ffff, old);
        assert_eq!(slots.get(old), None);
        assert_eq!(slots.remove(old), None);
        assert_eq!(slots.get(new), Some(&"new"));
        assert_eq!(slots.len(), 1);
    }

    #[test]
    fn handles_fit_the_pointer_payload_after_the_generation_wraps() {
        let mut slots = Slots::new();
        let mut h = slots.insert(0);
        for _ in 0..=GENERATION_MASK {
            assert!((1..1 << 48).contains(&h));
            slots.remove(h);
            h = slots.insert(0);
        }
        assert_eq!(h, 1, "the generation wraps back to the plain position");
    }

    #[test]
    fn iter_reports_live_entries_with_their_current_handles() {
        let mut slots = Slots::new();
        let a = slots.insert('a');
        let b = slots.insert('b');
        slots.remove(a);
        let c = slots.insert('c');
        let live: Vec<_> = slots.iter().map(|(h, v)| (h, *v)).collect();
        assert_eq!(live, vec![(c, 'c'), (b, 'b')]);
    }

    #[test]
    fn freed_slots_are_reused_oldest_first() {
        let mut slots = Slots::new();
        let a = slots.insert('a');
        let b = slots.insert('b');
        slots.remove(a);
        slots.remove(b);
        assert_eq!(slots.insert('c') & 0xff_ffff, a);
        assert_eq!(slots.insert('d') & 0xff_ffff, b);
    }

    #[test]
    fn slot_index_ignores_the_generation() {
        let mut slots = Slots::new();
        let a = slots.insert(0);
        slots.remove(a);
        let reused = slots.insert(0);
        assert_eq!(slot_index(a), Some(0));
        assert_eq!(slot_index(reused), Some(0));
        assert_eq!(slot_index(0), None);
    }
}
