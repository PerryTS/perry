//! Size classes of the page heap (`perry-runtime/src/pheap`).
//!
//! A small cell holds one object of at most [`MAX_SMALL_BYTES`] total bytes
//! (header included). Classes are counted in 8-byte words: every size from 2
//! to 16 words has its own class, larger ones are spaced so that the unused
//! part of a cell stays below 25%. Generated code and the runtime both pick a
//! class with [`class_of`] and advance by [`cell_bytes`], so the two agree on
//! where a cell ends.

/// Number of small size classes.
pub const SMALL_CLASSES: usize = 31;
/// Largest total size (header included) that lives in a small cell.
pub const MAX_SMALL_BYTES: usize = 2048;
/// Cell size of each class in 8-byte words.
pub const CLASS_WORDS: [u16; SMALL_CLASSES] = [
    2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 20, 24, 28, 32, 40, 48, 56, 64, 80, 96,
    112, 128, 160, 192, 224, 256,
];
/// Bytes from the bump state of one class to the next (`PERRY_PHEAP_STATES`).
pub const STATE_BYTES: usize = 64;
/// Class of an object by its size in words (index 0..=256).
pub const CLASS_BY_WORDS: [u8; MAX_SMALL_BYTES / 8 + 1] = {
    let mut t = [0u8; MAX_SMALL_BYTES / 8 + 1];
    let mut w = 0;
    let mut c = 0;
    while w <= MAX_SMALL_BYTES / 8 {
        while (CLASS_WORDS[c] as usize) < w {
            c += 1;
        }
        t[w] = c as u8;
        w += 1;
    }
    t
};

/// The class whose cells hold an object of `total` bytes (header included).
/// `total` must not exceed [`MAX_SMALL_BYTES`].
pub const fn class_of(total: usize) -> u8 {
    assert!(total <= MAX_SMALL_BYTES);
    CLASS_BY_WORDS[total.div_ceil(8)]
}

/// Size in bytes of one cell of `class`.
pub const fn cell_bytes(class: u8) -> usize {
    CLASS_WORDS[class as usize] as usize * 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_size_fits_its_class_and_not_the_one_below() {
        for total in 0..=MAX_SMALL_BYTES {
            let c = class_of(total);
            assert!(cell_bytes(c) >= total, "{total}");
            if c > 0 {
                assert!(cell_bytes(c - 1) < total, "{total}");
            }
            if total > 128 {
                assert!((cell_bytes(c) - total) * 4 < cell_bytes(c), "{total}");
            } else if total >= 16 {
                assert!(cell_bytes(c) - total < 8, "{total}");
            }
        }
        assert_eq!(class_of(MAX_SMALL_BYTES) as usize, SMALL_CLASSES - 1);
    }
}
