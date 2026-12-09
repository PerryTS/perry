//! UTF-8 rows with a generated little-endian byte-offset index.
pub(super) struct Rows {
    pub text: &'static str,
    pub offsets: &'static [u8],
}

impl Rows {
    pub fn len(&self) -> usize {
        self.offsets.len() / 4 - 1
    }

    pub fn get(&self, index: usize) -> Option<&'static str> {
        if index >= self.len() {
            return None;
        }
        let offset = |i| u32::from_le_bytes(self.offsets[i..i + 4].try_into().unwrap()) as usize;
        let pos = index * 4;
        Some(&self.text[offset(pos)..offset(pos + 4) - 1])
    }

    pub fn lower_bound(&self, mut before: impl FnMut(&str) -> bool) -> usize {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if before(self.get(mid).unwrap()) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
}
