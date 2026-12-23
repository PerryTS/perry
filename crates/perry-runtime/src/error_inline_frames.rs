//! R-INLINE-FRAMES: the frames inlining removed, for `.stack` rendering.
//!
//! The compiler inlines a body that can record frames only where each call in
//! it that can reach the collector (and so can build an `Error`) names its
//! inline chain: the functions inlined at that call, innermost first. The
//! compact GC map's rewrite puts the chains in a cold table per function
//! (`.perry_gcinl` / `__perry_gcinl`, `perry-codegen/src/gc_map.rs`
//! `emit_cold_chains`), separate from the record stream the collector
//! decodes. Only this file reads it, and only when a `.stack` is rendered: a
//! return address, its function, the record whose offset it is (the map's own
//! offset array gives the ordinal), the chain. Capture is unchanged.
//!
//! Entry layout, 32-bit words, offsets relative to the entry's start:
//!   function, records blob, version << 24 | pairs, chains,
//!   pairs as LEB128 bytes (record ordinal delta, chain), zero padding to 4,
//!   chains x (length, length x function (0 = no nameable frame)).

use std::sync::OnceLock;

const VERSION: u32 = 2;

struct Entry {
    function: usize,
    at: usize,
}

fn word(at: usize) -> u32 {
    unsafe { (at as *const u32).read_unaligned() }
}

fn relative(at: usize, base: usize) -> usize {
    base.wrapping_add(word(at) as i32 as isize as usize)
}

/// An unsigned LEB128 at `*at` (before `end`), advancing `*at`.
fn uleb(at: &mut usize, end: usize) -> Option<usize> {
    let mut value = 0usize;
    let mut shift = 0u32;
    loop {
        if *at >= end || shift >= usize::BITS {
            return None;
        }
        let byte = unsafe { (*at as *const u8).read() };
        *at += 1;
        value |= ((byte & 0x7f) as usize) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
    }
}

/// The pairs of the entry at `at`: `(record ordinal, chain)` in ordinal
/// order (LEB128 ordinal deltas and chain indices), handed to `visit` until
/// it returns false; then the 4-aligned address of the chains.
fn pairs(at: usize, end: usize, mut visit: impl FnMut(usize, usize) -> bool) -> Option<usize> {
    let count = (word(at + 8) & 0x00ff_ffff) as usize;
    let mut cursor = at.checked_add(16)?;
    let mut ordinal = 0usize;
    for _ in 0..count {
        ordinal = ordinal.checked_add(uleb(&mut cursor, end)?)?;
        let chain = uleb(&mut cursor, end)?;
        if !visit(ordinal, chain) {
            return Some(0);
        }
    }
    cursor.checked_add(3).map(|c| c & !3)
}

fn entry_len(at: usize, end: usize) -> Option<usize> {
    if at.checked_add(16)? > end || word(at + 8) >> 24 != VERSION {
        return None;
    }
    let chains = word(at + 12) as usize;
    let mut cursor = pairs(at, end, |_, _| true)?;
    for _ in 0..chains {
        if cursor.checked_add(4)? > end {
            return None;
        }
        cursor = cursor
            .checked_add(4)?
            .checked_add((word(cursor) as usize).checked_mul(4)?)?;
    }
    (cursor <= end).then_some(cursor - at)
}

fn index() -> &'static [Entry] {
    static INDEX: OnceLock<Vec<Entry>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut out = Vec::new();
        for section in crate::gc::inline_chain_sections() {
            let base = section.as_ptr() as usize;
            let end = base + section.len();
            let mut at = base;
            while at + 4 <= end {
                // Link padding between entries is zero; no entry starts with
                // a zero word (a function is never its own entry).
                if word(at) == 0 {
                    at += 4;
                    continue;
                }
                let Some(len) = entry_len(at, end) else {
                    break;
                };
                out.push(Entry {
                    function: relative(at, at),
                    at,
                });
                at += len;
            }
        }
        out.sort_by_key(|e| e.function);
        out
    })
}

/// Whether a function whose entry lies in `named` is inlined at the call `pc`
/// returns from, in the physical function that starts at `start`. That one may
/// have no name of its own (an anonymous callback) and still hold the frame of
/// a function that has.
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub(super) fn holds_a_named_frame(pc: usize, start: usize, named: std::ops::Range<usize>) -> bool {
    let known = index().binary_search_by_key(&start, |e| e.function).is_ok();
    let mut hit = false;
    if known {
        inlined_at(pc, |entry| hit |= named.contains(&entry));
    }
    hit
}

/// The functions inlined at the call `pc` returns from, innermost first, as
/// their entry addresses (named like a physical frame of that function).
pub(super) fn inlined_at(pc: usize, mut visit: impl FnMut(usize)) {
    let index = index();
    if index.is_empty() || pc == 0 {
        return;
    }
    // The frame's function holds the call (`pc - 1`), not `pc`.
    let end = index.partition_point(|e| e.function < pc);
    let Some(last) = end.checked_sub(1) else {
        return;
    };
    let function = index[last].function;
    let Ok(target) = u32::try_from(pc - function) else {
        return;
    };
    // Functions the linker folded share an address; each has its own entry.
    for entry in index[..end]
        .iter()
        .rev()
        .take_while(|e| e.function == function)
    {
        let records = relative(entry.at + 4, entry.at);
        let chains = word(entry.at + 12) as usize;
        // The entry was measured whole when the index was built.
        let end = usize::MAX;
        let mut found = None;
        let Some(start) = pairs(entry.at, end, |ordinal, chain| {
            if word(records + ordinal * 4) == target {
                found = Some(chain);
                return false;
            }
            true
        }) else {
            return;
        };
        let _ = start;
        let Some(chain) = found else {
            continue;
        };
        if chain >= chains {
            return;
        }
        let Some(mut cursor) = pairs(entry.at, end, |_, _| true) else {
            return;
        };
        for _ in 0..chain {
            cursor += 4 + word(cursor) as usize * 4;
        }
        for k in 0..word(cursor) as usize {
            let at = cursor + 4 + k * 4;
            if word(at) != 0 {
                visit(relative(at, entry.at));
            }
        }
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A version-2 entry: header, LEB128 pairs (ordinal deltas 3 and 200,
    /// chains 1 and 0), padding to 4, then two chains.
    fn sample() -> Vec<u32> {
        let mut bytes: Vec<u8> = Vec::new();
        for w in [0u32, 0, 2 | VERSION << 24, 2] {
            bytes.extend(w.to_le_bytes());
        }
        bytes.extend([3, 1, 0xc8, 0x01, 0]);
        while bytes.len() % 4 != 0 {
            bytes.push(0);
        }
        for w in [1u32, 40, 2, 48, 0] {
            bytes.extend(w.to_le_bytes());
        }
        bytes
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect()
    }

    #[test]
    fn version_two_pairs_are_leb128_deltas_and_chains_follow_aligned() {
        let words = sample();
        let at = words.as_ptr() as usize;
        let end = at + words.len() * 4;
        let mut seen = Vec::new();
        let chains = pairs(at, end, |o, c| {
            seen.push((o, c));
            true
        })
        .unwrap();
        assert_eq!(seen, vec![(3, 1), (203, 0)]);
        assert_eq!(chains, at + 24);
        assert_eq!(entry_len(at, end), Some(words.len() * 4));
        // A truncated entry is refused, not read past.
        assert_eq!(entry_len(at, end - 4), None);
        assert_eq!(entry_len(at, at + 18), None);
    }
}
