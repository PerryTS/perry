//! Size classes and the geometry of a small page for each class.

pub use perry_abi::pheap_classes::{
    CLASS_WORDS, MAX_SMALL_BYTES, SMALL_CLASSES, cell_bytes, class_of,
};

pub const PAGE: usize = 4096;
pub const PAGE_WORDS: usize = PAGE / 8;

/// Layout of a small page of one class.
#[derive(Clone, Copy)]
pub struct Geom {
    /// Cell size in words.
    pub words: u16,
    /// Cells in the page.
    pub nslots: u16,
    /// Page header size in words: one word plus three bitmaps.
    pub hdr_words: u8,
    /// Words in each bitmap.
    pub bw: u8,
    /// Byte offset in the page where its last cell ends.
    pub end: u16,
    /// `(word_offset * inv) >> 32 == word_offset / words` for every offset in a page.
    pub inv: u32,
}

/// Bitmap rows of a page header: mark, age, born, and the full marker's `fmark` (`cmark`).
const ROWS: usize = if super::cmark::BUILT { 4 } else { 3 };

const fn geom(words: usize) -> Geom {
    let mut hdr = 4;
    let mut nslots;
    let mut bw;
    loop {
        nslots = (PAGE_WORDS - hdr) / words;
        bw = nslots.div_ceil(64);
        if 1 + ROWS * bw <= hdr {
            break;
        }
        hdr += 1;
    }
    let inv = (1u64 << 32) / words as u64 + 1;
    let mut off = 0u64;
    while off < PAGE_WORDS as u64 {
        assert!((off * inv) >> 32 == off / words as u64);
        off += 1;
    }
    // `scan` in the page header is one byte.
    assert!(nslots >= 1 && nslots <= 255);
    Geom {
        words: words as u16,
        nslots: nslots as u16,
        hdr_words: hdr as u8,
        bw: bw as u8,
        end: ((hdr + nslots * words) * 8) as u16,
        inv: inv as u32,
    }
}

pub const GEOM: [Geom; SMALL_CLASSES] = {
    let mut g = [geom(2); SMALL_CLASSES];
    let mut c = 0;
    while c < SMALL_CLASSES {
        g[c] = geom(CLASS_WORDS[c] as usize);
        c += 1;
    }
    g
};
