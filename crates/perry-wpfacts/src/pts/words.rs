//! The members of a large points-to set as bits: one 64-bit word for each
//! run of 64 ids that holds a member. A copy moves a few bytes for each run
//! and not a slot for each member, and the members are read in ascending
//! order without a sort. A member costs 12 bytes at most.

#[derive(Clone, Debug, Default)]
pub(super) struct Words {
    /// The runs that hold a member (`id / 64`), ascending.
    at: Vec<u32>,
    /// The members of each run of `at`, never 0.
    bits: Vec<u64>,
    len: usize,
}

fn split(t: u32) -> (u32, u64) {
    (t >> 6, 1 << (t & 63))
}

impl Words {
    pub(super) fn len(&self) -> usize {
        self.len
    }

    pub(super) fn contains(&self, t: u32) -> bool {
        let (run, bit) = split(t);
        let Some(&last) = self.at.last() else {
            return false;
        };
        if run > last {
            return false;
        }
        // Run `r` is at index `r` less the runs below it that hold none, and
        // at most `absent` hold none: a dense set is searched in a few steps.
        let absent = last as usize + 1 - self.at.len();
        let from = (run as usize).saturating_sub(absent);
        let to = self.at.len().min(run as usize + 1);
        self.at[from..to]
            .binary_search(&run)
            .is_ok_and(|i| self.bits[from + i] & bit != 0)
    }

    pub(super) fn insert(&mut self, t: u32) -> bool {
        let (run, bit) = split(t);
        // Ascending ids, as `collect` gives them, only append.
        let i = match self.at.last() {
            Some(&last) if last >= run => match self.at.binary_search(&run) {
                Ok(i) => i,
                Err(i) => {
                    self.at.insert(i, run);
                    self.bits.insert(i, 0);
                    i
                }
            },
            _ => {
                self.at.push(run);
                self.bits.push(0);
                self.at.len() - 1
            }
        };
        let new = self.bits[i] & bit == 0;
        self.bits[i] |= bit;
        self.len += new as usize;
        new
    }

    /// Every member of `self` is one of `other`, found run by run.
    pub(super) fn all_in(&self, other: &Words) -> bool {
        let mut rest = other.at.iter().zip(&other.bits);
        self.len <= other.len
            && self.at.iter().zip(&self.bits).all(|(run, bits)| {
                rest.find(|(r, _)| *r >= run)
                    .is_some_and(|(r, b)| r == run && bits & !b == 0)
            })
    }

    /// The members, ascending.
    pub(super) fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.at.iter().zip(&self.bits).flat_map(|(&run, &bits)| {
            std::iter::successors(Some(bits), |b| Some(b & (b - 1)).filter(|&b| b != 0))
                .map(move |b| (run << 6) | b.trailing_zeros())
        })
    }
}

impl FromIterator<u32> for Words {
    fn from_iter<I: IntoIterator<Item = u32>>(members: I) -> Self {
        let mut w = Words::default();
        for t in members {
            w.insert(t);
        }
        w
    }
}
