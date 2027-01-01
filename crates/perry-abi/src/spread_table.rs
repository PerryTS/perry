//! The agent's table of the object spreads it made (`perry-runtime`
//! `object::spread::Spreads`, at [`crate::AGENT_PTR_SPREADS`]): the layout of a
//! row, which the emitted copy (`perry-codegen` `expr::object_spread`) reads,
//! and the row a copy is in.

pub const ROWS: usize = 4096;
/// How many rows, from its own on, a copy may be in.
pub const PROBES: usize = 4;
pub const ROW_BYTES: usize = 64;

/// Offsets in a row.
pub const KEY: usize = 0;
pub const LITERAL: usize = 8;
pub const HEADER: usize = 16;
pub const LAYOUT: usize = 24;
pub const FACTS: usize = 32;
pub const AFTER: usize = 40;
pub const MAP: usize = 48;
pub const BIRTH: usize = 56;

/// The word at [`BIRTH`] for a result of `total` bytes (header included): the
/// offset of its size class's bump state in `PERRY_PHEAP_STATES`, and above it
/// the bytes of one cell, which the birth adds to the cursor.
pub const fn birth(total: usize) -> u64 {
    let class = crate::pheap_classes::class_of(total);
    (class as usize * crate::pheap_classes::STATE_BYTES) as u64
        | (crate::pheap_classes::cell_bytes(class) as u64) << 32
}

/// Shifts of the bytes in the word at [`FACTS`], whose lowest is the count.
pub const BASE: u32 = 8;
pub const WIDTH: u32 = 16;
pub const FILLED: u32 = 24;
pub const PREFIX: u32 = 32;
pub const CHECK_BITS: u32 = 40;

/// The slot byte of a key that is found or defined by name.
pub const NO_SLOT: u64 = 255;
/// The bit of the word at [`LITERAL`] for a row that needs a closer look.
pub const NOT_PLAIN: usize = 1;
/// The bits of the byte at [`CHECK_BITS`].
pub const MAY_LACK_KEY: u8 = 1;
pub const MAY_OVERFLOW: u8 = 2;

/// The row of a copy from a source on layout `word` onto an object on `prefix`
/// (0 for none), in a literal whose constant has `counts`. Layout words are
/// dense, so the sum spreads them; the compiler folds the literal's part.
pub const fn row(word: u32, prefix: u32, counts: u64) -> usize {
    (word as usize)
        .wrapping_add(literal_row(counts))
        .wrapping_add((prefix as usize) << PREFIX_SPACING)
        & (ROWS - 1)
}

pub const PREFIX_SPACING: u32 = 3;

/// The part of [`row`] that the literal decides.
pub const fn literal_row(counts: u64) -> usize {
    (counts.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52) as usize
}

#[cfg(test)]
mod tests {
    use crate::pheap_classes::{CLASS_WORDS, STATE_BYTES};

    #[test]
    fn a_birth_word_names_the_state_that_hands_out_its_cells() {
        // The widest result the emitted copy makes has 62 slots.
        for slots in 0..=62 {
            let total = 24 + slots * 8;
            let word = super::birth(total);
            let (state, cell) = (word as u32 as usize, (word >> 32) as usize);
            assert_eq!(state % STATE_BYTES, 0);
            assert_eq!(CLASS_WORDS[state / STATE_BYTES] as usize * 8, cell);
            assert!(cell >= total, "{total}");
        }
    }
}
