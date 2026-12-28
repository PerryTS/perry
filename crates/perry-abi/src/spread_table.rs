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
