//! A widget registry whose handles carry a generation, so a released slot can
//! be reused without a stale handle reaching the new occupant.
//!
//! A handle is `generation << 32 | (index + 1)`: nonzero, and below 2^48 so it
//! survives the NaN-box pointer payload. Generation 0 handles equal the plain
//! 1-based positions, so a registry that never releases hands out the same
//! numbers as a `Vec`. The generation is 16 bits: a handle held across 65536
//! reuses of its slot aliases the newest occupant.

/// Slot vector with a free list, addressed by generation-tagged handles.
pub struct Slots<T> {
    entries: Vec<Entry<T>>,
    free: Vec<u32>,
}

struct Entry<T> {
    generation: u16,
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
            free: Vec::new(),
        }
    }

    pub fn insert(&mut self, value: T) -> i64 {
        let index = match self.free.pop() {
            Some(index) => index as usize,
            None => {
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
        entry.generation = entry.generation.wrapping_add(1);
        self.free.push(index as u32);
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

fn handle(index: usize, generation: u16) -> i64 {
    (i64::from(generation) << 32) | (index as i64 + 1)
}

fn split(handle: i64) -> Option<(usize, u16)> {
    if !(1..1 << 48).contains(&handle) {
        return None;
    }
    let index = (handle as u32).checked_sub(1)? as usize;
    Some((index, (handle >> 32) as u16))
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
        assert_eq!(new & 0xffff_ffff, old);
        assert_eq!(slots.get(old), None);
        assert_eq!(slots.remove(old), None);
        assert_eq!(slots.get(new), Some(&"new"));
        assert_eq!(slots.len(), 1);
    }

    #[test]
    fn handles_fit_the_pointer_payload_after_the_generation_wraps() {
        let mut slots = Slots::new();
        let mut h = slots.insert(0);
        for _ in 0..=u16::MAX as u32 {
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
}
