//! Open-addressed tables of `u32`: four bytes a slot and nothing beside
//! them, between five and eight tenths full. A hub's successors and a long
//! list's rules are found through one; the tables of a large solve hold
//! tens of millions of entries.

use super::NodeId;

const EMPTY: u32 = u32::MAX;

/// Whether a table of `slots` takes no `len`-th entry.
pub(super) fn full(len: usize, slots: usize) -> bool {
    len * 5 > slots * 4
}

/// The empty table for `len` entries.
pub(super) fn table(len: usize) -> Vec<u32> {
    vec![EMPTY; len * 8 / 5 + 1]
}

/// The slot the search for `hash` starts at: its high bits, scaled.
fn home(hash: u64, slots: usize) -> usize {
    ((u128::from(hash) * slots as u128) >> 64) as usize
}

/// The entry under `hash` that `is` accepts, else the free slot it takes.
pub(super) fn find(
    slots: &[u32],
    hash: u64,
    mut is: impl FnMut(u32) -> bool,
) -> Result<u32, usize> {
    let mut s = home(hash, slots.len());
    loop {
        match slots[s] {
            EMPTY => return Err(s),
            e if is(e) => return Ok(e),
            _ => s = if s + 1 == slots.len() { 0 } else { s + 1 },
        }
    }
}

/// Puts `e`, which is not there, under `hash`.
pub(super) fn place(slots: &mut [u32], hash: u64, e: u32) {
    if let Err(s) = find(slots, hash, |_| false) {
        slots[s] = e;
    }
}

/// A set of nodes (none is `u32::MAX`).
#[derive(Clone, Debug)]
pub struct NodeSet {
    slots: Vec<u32>,
    len: usize,
}

fn hash(n: NodeId) -> u64 {
    u64::from(n).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

impl NodeSet {
    /// The set of `nodes`, which are distinct.
    pub fn of(nodes: &[NodeId]) -> Self {
        let mut slots = table(nodes.len());
        for &n in nodes {
            debug_assert_ne!(n, EMPTY);
            place(&mut slots, hash(n), n);
        }
        NodeSet {
            slots,
            len: nodes.len(),
        }
    }

    pub fn contains(&self, n: NodeId) -> bool {
        find(&self.slots, hash(n), |e| e == n).is_ok()
    }

    /// Adds `n`; false when it is there already.
    pub fn insert(&mut self, n: NodeId) -> bool {
        debug_assert_ne!(n, EMPTY);
        let Err(s) = find(&self.slots, hash(n), |e| e == n) else {
            return false;
        };
        self.len += 1;
        if full(self.len, self.slots.len()) {
            let old = std::mem::replace(&mut self.slots, table(self.len));
            for e in old.into_iter().filter(|&e| e != EMPTY) {
                place(&mut self.slots, hash(e), e);
            }
            place(&mut self.slots, hash(n), n);
        } else {
            self.slots[s] = n;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_set_answers_as_a_hash_set() {
        let mut want: std::collections::HashSet<NodeId> = (0..17).map(|n| n * 3).collect();
        let mut set = NodeSet::of(&want.iter().copied().collect::<Vec<_>>());
        let mut x = 1u32;
        for i in 0..50_000u32 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // Runs of near ids, ids that repeat, and any id.
            let n = match i % 3 {
                0 => i,
                1 => x % 5_000,
                _ => x >> 1,
            };
            assert_eq!(set.contains(n), want.contains(&n));
            assert_eq!(set.insert(n), want.insert(n), "{n}");
            assert!(set.contains(n));
        }
        assert_eq!(set.len, want.len());
        assert!(!full(set.len, set.slots.len()));
        assert!(NodeSet::of(&[]).insert(0));
    }
}
