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
//!   pairs x (record ordinal, chain),
//!   chains x (length, length x function (0 = no nameable frame)).

use std::sync::OnceLock;

const VERSION: u32 = 1;

struct Entry {
    function: usize,
    at: usize,
}

fn word(at: usize) -> u32 {
    // SAFETY: every address read lies inside a mapped chain section or the
    // records blob its entry names (bounds checked when the index is built).
    unsafe { (at as *const u32).read_unaligned() }
}

fn relative(at: usize, base: usize) -> usize {
    base.wrapping_add(word(at) as i32 as isize as usize)
}

/// Total bytes of the entry at `at` (inside `[at, end)`), or `None`.
fn entry_len(at: usize, end: usize) -> Option<usize> {
    if at.checked_add(16)? > end || word(at + 8) >> 24 != VERSION {
        return None;
    }
    let pairs = (word(at + 8) & 0x00ff_ffff) as usize;
    let chains = word(at + 12) as usize;
    let mut cursor = at.checked_add(16)?.checked_add(pairs.checked_mul(8)?)?;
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
        let pairs = (word(entry.at + 8) & 0x00ff_ffff) as usize;
        let chains = word(entry.at + 12) as usize;
        for pair in 0..pairs {
            let ordinal = word(entry.at + 16 + pair * 8) as usize;
            if word(records + ordinal * 4) != target {
                continue;
            }
            let chain = word(entry.at + 20 + pair * 8) as usize;
            if chain >= chains {
                return;
            }
            let mut cursor = entry.at + 16 + pairs * 8;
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
}
