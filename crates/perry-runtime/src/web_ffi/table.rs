//! The id tables of `web_ffi`: values by small dense ids, starting at 1.

const FREE: u64 = crate::value::TAG_UNDEFINED;

/// Values by id in a `Vec` at `id - 1`, `undefined` in a free slot, so a root
/// visitor walks every slot as it is.
///
/// A removed id is the next one [`insert`](IdTable::insert) gives out, which keeps
/// the table as long as the most ids live at once. That is sound only because an id
/// is removed after the host forgot it: the host releases a function id once the last
/// of its functions for it was collected, and `perry_page_release` tells it of a page
/// id before the id is removed here.
#[derive(Default)]
pub(super) struct IdTable {
    slots: Vec<f64>,
    free: Vec<u32>,
    len: usize,
}

impl IdTable {
    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(super) fn get(&self, id: u32) -> Option<f64> {
        let slot = *self.slots.get((id as usize).checked_sub(1)?)?;
        (slot.to_bits() != FREE).then_some(slot)
    }

    /// The id the next [`insert`](IdTable::insert) gives out, `None` once every id up
    /// to `max` is taken.
    pub(super) fn next_id(&self, max: u32) -> Option<u32> {
        match self.free.last() {
            Some(&id) => Some(id),
            None => u32::try_from(self.slots.len() + 1)
                .ok()
                .filter(|&id| id <= max),
        }
    }

    /// The id `value` is now stored under: [`next_id`](IdTable::next_id).
    pub(super) fn insert(&mut self, value: f64, max: u32) -> Option<u32> {
        debug_assert_ne!(value.to_bits(), FREE);
        let id = self.next_id(max)?;
        if self.free.pop().is_none() {
            self.slots.push(f64::from_bits(FREE));
        }
        self.slots[id as usize - 1] = value;
        self.len += 1;
        Some(id)
    }

    pub(super) fn remove(&mut self, id: u32) -> Option<f64> {
        let value = self.get(id)?;
        self.free_slot(id);
        Some(value)
    }

    fn free_slot(&mut self, id: u32) {
        self.slots[id as usize - 1] = f64::from_bits(FREE);
        self.free.push(id);
        self.len -= 1;
    }

    /// Removes each entry `keep` refuses.
    pub(super) fn retain(&mut self, mut keep: impl FnMut(u32, f64) -> bool) {
        for index in 0..self.slots.len() {
            let (id, value) = (index as u32 + 1, self.slots[index]);
            if value.to_bits() != FREE && !keep(id, value) {
                self.free_slot(id);
            }
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u32, f64)> + '_ {
        (1..)
            .zip(self.slots.iter().copied())
            .filter(|(_, value)| value.to_bits() != FREE)
    }

    pub(super) fn slots_mut(&mut self) -> &mut [f64] {
        &mut self.slots
    }

    /// Empties the table without freeing an id: none of these is given out again.
    pub(super) fn retire_all(&mut self) {
        self.slots.fill(f64::from_bits(FREE));
        self.free.clear();
        self.len = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::IdTable;

    #[test]
    fn an_id_names_its_value_until_released_then_is_given_out_again() {
        let mut table = IdTable::default();
        assert_eq!(table.insert(10.0, 3), Some(1));
        assert_eq!(table.insert(20.0, 3), Some(2));
        assert_eq!(table.insert(30.0, 3), Some(3));
        assert_eq!((table.next_id(3), table.insert(40.0, 3)), (None, None));
        assert_eq!(
            (table.get(0), table.get(2), table.get(4)),
            (None, Some(20.0), None)
        );

        assert_eq!(table.remove(2), Some(20.0));
        assert_eq!(
            (table.remove(2), table.get(2), table.len()),
            (None, None, 2)
        );
        assert_eq!(table.next_id(3), Some(2));
        assert_eq!(table.iter().collect::<Vec<_>>(), [(1, 10.0), (3, 30.0)]);
        assert_eq!(table.insert(50.0, 3), Some(2));
        assert_eq!(table.get(2), Some(50.0));

        table.retain(|id, _| id != 1);
        assert_eq!((table.get(1), table.len()), (None, 2));
        assert_eq!(table.insert(60.0, 3), Some(1));
    }

    #[test]
    fn a_retired_id_is_never_given_out_again() {
        let mut table = IdTable::default();
        table.insert(1.0, u32::MAX);
        table.insert(2.0, u32::MAX);
        table.remove(1);
        table.retire_all();
        assert!(table.is_empty());
        assert_eq!((table.get(1), table.get(2)), (None, None));
        assert_eq!(table.insert(3.0, u32::MAX), Some(3));
        assert!(
            table.slots_mut()[..2]
                .iter()
                .all(|slot| slot.to_bits() == super::FREE)
        );
    }
}
