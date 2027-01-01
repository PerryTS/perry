//! `PHEAP_POISON=1`: a diagnostic that makes the use of
//! a freed cell fail. It exists to prove the stack scan of a build without
//! root records: a cell the scan missed is freed, and the program must then
//! fail at once instead of reading the cell's old contents.
//!
//! With the word set, a collection gives no memory back for reuse:
//! - a small page or an in-region large run with no reached cell is
//!   QUARANTINED: its pages get kind `K_QUAR`, their memory is returned
//!   (`MADV_DONTNEED`) and made inaccessible (`PROT_NONE`). Every later read
//!   or write faults, whatever the type of the field.
//! - a freed cell on a page that keeps a reached cell is OVERWRITTEN: header
//!   word [`HEADER`] (0 on finalize pages, whose rule is the zero header),
//!   every other word [`WORD`]. The page is never refilled.
//! - a freed large run with a mapping of its own becomes a ZOMBIE: run state
//!   [`L_ZOMBIE`], its first page overwritten, the rest inaccessible.
//!
//! wasm has no inaccessible memory, and its address space (4 GiB) is less than
//! what a churning program frees. There quarantined memory is overwritten, and
//! the oldest is used again once more than [`QUARANTINE_PAGES`] pages are kept
//! ([`release_oldest`]), after a last check that nothing wrote to it. What is
//! lost is a stale use that comes that many freed bytes late.
//! Every later page pass that visits a kept page checks that its freed cells
//! still hold the pattern (a store through a stale reference) and that no
//! reached cell holds it (a traced reference to a freed cell).
//!
//! Unset, the cost is one byte test per page in the page pass, per freed page
//! or run, and in the refill slow path.

use super::classes::PAGE;
use super::heap;
use super::large::{LARGE_HDR, run_state};
use super::os;
use super::page::Page;

/// Payload word of a freed cell. As a boxed value: a pointer (`POINTER_TAG`)
/// to 0x1DEA_D000_0000, which is never mapped. As a raw pointer: not a
/// canonical address. As a double: a NaN. As two u32: 0xD000_0000 and
/// 0x7FFD_1DEA.
pub const WORD: u64 = 0x7FFD_1DEA_D000_0000;
/// Header word of a freed cell: object type 0xEE (above `GC_TYPE_MAX`), no
/// flag, size 0xDEAD_DEAD.
pub const HEADER: u64 = 0xDEAD_DEAD_DEAD_00EE;
/// Run state of a freed large run that has a mapping of its own.
pub const L_ZOMBIE: u8 = 32;

/// How many quarantined pages are kept: all of them where the system can make
/// them inaccessible, else 1 GiB.
pub const QUARANTINE_PAGES: usize = if os::PROTECTS {
    usize::MAX
} else {
    (1 << 30) / PAGE
};

/// Is quarantined memory inaccessible and kept for ever? Otherwise it is
/// overwritten and in the end used again.
#[inline]
fn forever() -> bool {
    heap().quarantine_limit == usize::MAX
}

#[cold]
#[inline(never)]
fn fatal(what: std::fmt::Arguments) -> ! {
    let (y, f) = (heap().youngs, heap().fulls);
    if cfg!(test) {
        panic!("[poison] FATAL: {what} (after {y} young and {f} full collections)");
    }
    eprintln!("[poison] FATAL: {what} (after {y} young and {f} full collections)");
    std::process::abort();
}

/// Return the memory of the OS pages wholly inside `[a, a + len)` and make
/// them inaccessible. With an OS page above the heap page the rest of the
/// range stays readable: see [`alone`].
fn protect(a: usize, len: usize) {
    if !forever() {
        return;
    }
    match unsafe { os::protect(a, len) } {
        Ok(bytes) => heap().poison_protected += bytes as u64,
        Err(e) => fatal(format_args!("protecting {len} bytes at {a:#x} failed: {e}")),
    }
}

/// Is a heap page an OS page of its own? Then a quarantined page is
/// inaccessible from the moment it is quarantined. Otherwise (16 KiB and
/// 64 KiB systems) it becomes inaccessible only once every heap page of its
/// OS page is quarantined, so the freed cells of a page quarantined whole are
/// overwritten as well: until then a stale read sees the pattern, not the old
/// contents. What stays weaker there: a write into such a page is not checked
/// (the page pass never visits a quarantined page again), and a freed large
/// run's pages that share an OS page with a page in use keep their contents.
#[inline]
fn alone() -> bool {
    os::page() <= PAGE
}

/// Quarantine `n` whole pages at `a` (their kinds are set by the caller);
/// `[lo, lo + len)` is what the caller found may become inaccessible now
/// (`Heap::quarantined_range`).
pub(super) fn quarantine(a: usize, n: usize, lo: usize, len: usize, large: bool) {
    if !crate::pheap::SWITCHES {
        return;
    }
    let st = &mut heap().poison_stats;
    if st[2] + st[3] == 0 && !cfg!(test) {
        eprintln!("[poison] on: first quarantined page {a:#x}");
    }
    st[if large { 3 } else { 2 }] += n as u64;
    if large && !forever() {
        // `small_page` overwrote the cells of a small page.
        unsafe {
            fill(
                (a + LARGE_HDR) as *mut u64,
                (n * PAGE - LARGE_HDR) / 8,
                false,
            )
        };
    }
    protect(lo, len);
    remember(a, n, large);
}

fn remember(a: usize, n: usize, large: bool) {
    if !forever() {
        let h = heap();
        h.quarantined.push_back((a, n, large));
        h.quarantined_pages += n;
    }
}

/// The end of a collection: give back the memory that was quarantined first
/// until no more than the limit is kept. Its cells must still hold the pattern.
pub(super) fn release_oldest() {
    if !crate::pheap::SWITCHES {
        return;
    }
    let h = heap();
    while h.quarantined_pages > h.quarantine_limit {
        let (a, n, large) = h.quarantined.pop_front().expect("the pages are listed");
        h.quarantined_pages -= n;
        h.poison_stats[6] += n as u64;
        unsafe {
            if large {
                let first = (a + LARGE_HDR) as *mut u64;
                check_free(first, (n * PAGE - LARGE_HDR) / 8, false);
            } else {
                let pg = Page(a); // its header was left as it was
                let words = pg.geom().words as usize;
                for i in 0..pg.nslots() {
                    check_free(pg.slot_addr(i) as *mut u64, words, pg.finalize());
                }
            }
            std::ptr::write_bytes(a as *mut u8, 0, n * PAGE);
        }
        if let Some(i) = h.zombies.iter().position(|&run| run == a) {
            h.zombies.swap_remove(i);
        }
        h.end_quarantine(a, n);
    }
}

unsafe fn fill(c: *mut u64, words: usize, finalize: bool) {
    unsafe {
        *c = if finalize { 0 } else { HEADER };
        for k in 1..words {
            *c.add(k) = WORD;
        }
    }
}

/// A slot without a bit before this pass: never handed out (all zero: pages
/// come fresh from the system in this mode) or freed by an earlier pass.
unsafe fn check_free(c: *mut u64, words: usize, finalize: bool) {
    unsafe {
        let w0 = *c;
        let w1 = if words > 1 { *c.add(1) } else { 0 };
        let (header, body) = if w0 == 0 && w1 == 0 {
            (0, 0)
        } else if finalize {
            (0, WORD)
        } else {
            (HEADER, WORD)
        };
        if w0 != header {
            fatal(format_args!(
                "freed cell {:#x} ({} bytes) was written after it was freed: header word holds {w0:#x} (expected {header:#x})",
                c as usize,
                words * 8
            ));
        }
        for k in 1..words {
            if *c.add(k) != body {
                fatal(format_args!(
                    "freed cell {:#x} ({} bytes) was written after it was freed: word {k} holds {:#x} (expected {body:#x})",
                    c as usize,
                    words * 8,
                    *c.add(k)
                ));
            }
        }
    }
}

/// A page of an ended marking cycle is about to be swept: overwrite the dead
/// old cells, check the free slots.
pub(super) fn swept_page(pg: Page) {
    if !crate::pheap::SWITCHES {
        return;
    }
    let g = pg.geom();
    let (words, fin) = (g.words as usize, pg.finalize());
    let kept = (0..g.bw as usize)
        .any(|w| unsafe { (*pg.mark(w) | *pg.age(w) | *pg.born(w)) & pg.live_at_end(w) != 0 });
    let (mut freed, mut checked) = (0u64, 0u64);
    for i in 0..g.nslots as usize {
        let (m, a, b) = pg.bits(i);
        let c = pg.slot_addr(i) as *mut u64;
        if !(m || a || b) {
            checked += 1;
            unsafe { check_free(c, words, fin) };
        } else if pg.live_at_end(i >> 6) & (1u64 << (i & 63)) == 0 {
            freed += 1;
            // A page without a kept cell is quarantined whole.
            if kept || !alone() || !forever() {
                unsafe { fill(c, words, fin) };
            }
        }
    }
    let st = &mut heap().poison_stats;
    st[0] += freed;
    st[1] += checked;
}

/// The page pass is about to age `pg` (the trace is over, the bits are those
/// of the collection's end): overwrite the cells it frees, check the cells
/// freed before and the reached ones.
pub(super) fn small_page(pg: Page) {
    if !crate::pheap::SWITCHES {
        return;
    }
    let g = pg.geom();
    let (n, words, fin) = (g.nslots as usize, g.words as usize, pg.finalize());
    let mut kept = false;
    for w in 0..g.bw as usize {
        kept |= unsafe { *pg.mark(w) } != 0;
    }
    let (mut freed, mut checked) = (0u64, 0u64);
    for i in 0..n {
        let (m, a, b) = pg.bits(i);
        let c = pg.slot_addr(i) as *mut u64;
        unsafe {
            if m {
                if *c == HEADER || (fin && *c == 0 && words > 1 && *c.add(1) == WORD) {
                    fatal(format_args!(
                        "the collection reached the freed cell {:#x} ({} bytes): a traced object or a root names it",
                        c as usize,
                        words * 8
                    ));
                }
            } else if a || b {
                freed += 1;
                // A page without a reached cell is quarantined whole.
                if kept || !alone() || !forever() {
                    fill(c, words, fin);
                }
            } else {
                checked += 1;
                check_free(c, words, fin);
            }
        }
    }
    let st = &mut heap().poison_stats;
    st[0] += freed;
    st[1] += checked;
}

/// A large run with a mapping of its own died: `len` bytes after its first
/// page become inaccessible, the first page holds the pattern.
pub(super) fn zombify(run: usize, len: usize) {
    if !crate::pheap::SWITCHES {
        return;
    }
    unsafe {
        *run_state(run) = L_ZOMBIE;
        let overwritten = if forever() { PAGE } else { PAGE + len };
        fill(
            (run + LARGE_HDR) as *mut u64,
            (overwritten - LARGE_HDR) / 8,
            false,
        );
    }
    protect(run + PAGE, len);
    let st = &mut heap().poison_stats;
    st[4] += 1;
    st[5] += (len / PAGE) as u64 + 1;
    remember(run, len / PAGE + 1, true);
}

/// Start of a page pass: no zombie was reached or written.
pub(super) fn check_zombies() {
    if !crate::pheap::SWITCHES {
        return;
    }
    let runs = heap().zombies.clone();
    for run in runs {
        let s = unsafe { *run_state(run) };
        let c = (run + LARGE_HDR) as *mut u64;
        if s != L_ZOMBIE {
            fatal(format_args!(
                "the collection reached the freed large cell {:#x} (run state {s:#x}): a traced object or a root names it",
                c as usize
            ));
        }
        unsafe { check_free(c, (PAGE - LARGE_HDR) / 8, false) };
    }
}

/// One line at exit when the mode is on.
pub(super) fn report() {
    let h = heap();
    if !h.poison {
        return;
    }
    let s = h.poison_stats;
    eprintln!(
        "[poison] freed_cells={} checked_slots={} quarantined_small_pages={} quarantined_run_pages={} zombies={} zombie_pages={} youngs={} fulls={} released_pages={} protected_bytes={} os_page={}",
        s[0],
        s[1],
        s[2],
        s[3],
        s[4],
        s[5],
        h.youngs,
        h.fulls,
        s[6],
        h.poison_protected,
        os::page()
    );
}
