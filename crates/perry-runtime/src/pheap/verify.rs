//! The verifier. A failed check panics (the runtime aborts on panic).
//!
//! (a) every reference reached from the roots and the remembered parents
//!     names the start of an allocated cell;
//! (b) no allocation state's free run holds a cell, be it old, a survivor or born in
//!     the open window, and no listed page has a cell of that window past its cursor;
//! (c) after a collection, a cell with an age bit has `GC_FLAG_TENURED`
//!     exactly when it is old;
//! (d) every old cell that holds a reference to a young cell is remembered
//!     (a large run: with the slot's page dirty);
//! (e) region tables, page headers and lists agree, and free cells of
//!     finalize pages have a zero header word;
//! (f) after the trace, no marked cell holds a reference to an unmarked cell.
//!
//! (b) and (e) need nothing from the host and also run at every refill.

use std::collections::HashSet;

use super::classes::{GEOM, SMALL_CLASSES};
use super::large::{L_AGE, L_MARK, LARGE_HDR, run_pages, run_state};
use super::page::{F_PINNED, F_QUEUED, Page};
use super::region::{
    C_FREE, C_LARGE, C_SMALL, FINALIZE, FREE, K_FREE, K_HEADER, K_LHEAD, K_LTAIL, K_SMALL, Loc,
    PAGES, PINNED, REGION, Region, SURVIVOR, TOUCHED,
};
use super::{
    GC_FLAG_TENURED, Gen, Heap, Host, Kind, Mode, REMEMBERED, STATES, contains, flags_of,
    for_each_cell, heap, is_cell_start, is_young_cell, large_run_of, state, test_mark,
};

/// When the verifier runs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum When {
    /// A state got a new run.
    Refill,
    /// Between collections.
    Mutator,
    /// In a collection, after the trace and before dead cells are released.
    AfterTrace,
    /// Right after a collection.
    AfterCollection,
}

macro_rules! check {
    ($cond:expr, $($arg:tt)*) => {
        if !$cond {
            panic!("pheap verify: {}", format_args!($($arg)*));
        }
    };
}

/// Run the checks that apply at `when`; with a host, also the checks that
/// follow references. Not for use while a host callback is running.
pub fn verify(when: When, host: Option<&mut dyn Host>) {
    if !crate::pheap::SWITCHES {
        return;
    }
    structural(when);
    if let Some(host) = host {
        edges(when, host);
    }
}

fn tenured(header: usize) -> bool {
    unsafe { *flags_of(header as *mut u8) & GC_FLAG_TENURED != 0 }
}

fn small_page(r: Region, p: usize, when: When, idle: bool) {
    let pg = Page(r.page_addr(p));
    let class = pg.class() as usize;
    check!(class < SMALL_CLASSES, "(e) page {:#x}: class {class}", pg.0);
    let g = &GEOM[class];
    check!(
        pg.cell_words() == g.words as usize
            && pg.nslots() == g.nslots as usize
            && pg.hdr_words() == g.hdr_words as usize
            && pg.scan() <= pg.nslots(),
        "(e) page {:#x}: header does not match class {class}",
        pg.0
    );
    check!(
        r.test(FINALIZE, p) == pg.finalize(),
        "(e) page {:#x}: finalize bit",
        pg.0
    );
    check!(
        pg.flags() & F_PINNED == 0 || r.test(PINNED, p),
        "(e) page {:#x}: pin note without its region bit",
        pg.0
    );
    let n = g.nslots as usize;
    let mut survivors = false;
    for w in 0..g.bw as usize {
        let (m, a, b) = unsafe { (*pg.mark(w), *pg.age(w), *pg.born(w)) };
        let valid = if (w + 1) * 64 <= n {
            !0
        } else {
            (1u64 << (n - w * 64)) - 1
        };
        check!(
            (m | a | b) & !valid == 0,
            "(e) page {:#x}: bit past the last cell",
            pg.0
        );
        if idle {
            check!(
                m & !a == 0,
                "(e) page {:#x}: mark without age outside a collection",
                pg.0
            );
        }
        survivors |= a & !m != 0;
    }
    if idle {
        check!(
            r.test(SURVIVOR, p) == survivors,
            "(e) page {:#x}: survivor bit",
            pg.0
        );
    }
    if !pg.finalize() && when != When::AfterCollection {
        return;
    }
    let st = state(pg.state_id());
    let (hb, bytes) = (g.hdr_words as usize * 8, g.words as usize * 8);
    for i in 0..n {
        let (m, a, b) = pg.bits(i);
        let c = pg.slot_addr(i);
        let o = hb + i * bytes;
        let open =
            unsafe { (*st).data as usize == pg.0 && o >= (*st).run_start && o < (*st).offset };
        if m || a || b || open {
            check!(
                unsafe { *(c as *const u64) } != super::poison::HEADER,
                "(p) allocated cell {c:#x} has the header of a freed cell"
            );
        }
        if pg.finalize() && !(m || a || b || open) {
            check!(
                unsafe { *(c as *const u64) } == 0,
                "(e) free finalize cell {c:#x} has a header"
            );
        }
        if when == When::AfterCollection && a {
            check!(
                tenured(c) == m,
                "(c) cell {c:#x}: TENURED is {} but old is {m}",
                tenured(c)
            );
        }
    }
}

fn states_and_lists(h: &Heap) {
    for id in 0..STATES {
        let st = unsafe { &*state(id) };
        if st.data.is_null() {
            check!(
                st.offset == 0 && st.limit == 0,
                "(b) empty state {id} has a run"
            );
            continue;
        }
        let pg = Page(st.data as usize);
        check!(
            matches!(h.locate(pg.0), Some(Loc::Small(q)) if q == pg) && pg.state_id() == id,
            "(b) state {id}: {:#x} is not a page of its class",
            pg.0
        );
        let g = pg.geom();
        let (hb, bytes) = (g.hdr_words as usize * 8, g.words as usize * 8);
        check!(
            hb <= st.run_start
                && st.run_start <= st.offset
                && st.offset <= st.limit
                && st.limit <= hb + g.nslots as usize * bytes
                && (st.offset - hb) % bytes == 0
                && (st.limit - hb) % bytes == 0,
            "(b) state {id}: run [{}, {}) is not a run of cells",
            st.offset,
            st.limit
        );
        let (s, e) = ((st.offset - hb) / bytes, (st.limit - hb) / bytes);
        for i in s..e {
            let (m, a, b) = pg.bits(i);
            check!(
                !m && !a && !b,
                "(b) state {id}: free run holds live cell {:#x}",
                pg.slot_addr(i)
            );
        }
        check!(
            pg.scan() == e,
            "(b) state {id}: page cursor {} is not the run end {e}",
            pg.scan()
        );
        check!(
            pg.flags() & F_QUEUED == 0,
            "(e) state {id}: its page is listed as partial"
        );
        check!(
            Region::of(pg.0).test(TOUCHED, Region::page_index(pg.0)),
            "(e) state {id}: its page is not touched"
        );
    }
    for (id, q) in h.queues.iter().enumerate() {
        for &a in q {
            check!(
                matches!(h.locate(a), Some(Loc::Small(pg)) if pg.0 == a && pg.state_id() == id && pg.flags() & F_QUEUED != 0),
                "(e) partial list {id}: stale page {a:#x}"
            );
            let pg = Page(a);
            check!(
                (pg.scan()..pg.nslots()).all(|i| !pg.bits(i).2),
                "(b) partial page {a:#x}: a cell of the open window lies past the cursor {}",
                pg.scan()
            );
        }
    }
}

/// Checks (b) and (e), and (c) after a collection.
pub(super) fn structural(when: When) {
    if !crate::pheap::SWITCHES {
        return;
    }
    let h = heap();
    let idle = h.mode == Mode::Idle;
    let (mut prev_end, mut committed) = (0, 0);
    for s in h.regions.iter() {
        check!(
            s.base >= prev_end && s.base % REGION == 0,
            "(e) span {:#x} out of order",
            s.base
        );
        prev_end = s.base + s.n * REGION;
        committed += s.n * REGION;
        let r = Region(s.base);
        check!(
            h.owner_matches(r),
            "(e) region {:#x}: magic or owner",
            s.base
        );
        check!(r.kind(0) == K_HEADER, "(e) region {:#x}: page 0", s.base);
        let (mut free, mut small, mut large) = (0u32, 0u32, 0usize);
        let mut p = 1;
        check!(
            (0..PAGES).all(|q| r.test(FREE, q) == (s.n == 1 && r.kind(q) == K_FREE)),
            "(e) region {:#x}: the free row is not the free pages",
            s.base
        );
        while p < PAGES {
            match r.kind(p) {
                K_FREE => {
                    free += 1;
                    check!(
                        s.n > 1 || r.page_addr(p) >= h.pool_hint,
                        "(e) free page {p} of {:#x} lies below the pool hint",
                        s.base
                    );
                    if s.n == 1 && r.kind(p - 1) != K_FREE {
                        let n = (p..PAGES).take_while(|q| r.kind(*q) == K_FREE).count();
                        check!(
                            (1..=n).all(|n| r.page_addr(p) >= h.run_bound(n)),
                            "(e) {n} free pages at {p} of {:#x} lie below a search start",
                            s.base
                        );
                    }
                    check!(
                        !r.test(TOUCHED, p) && !r.test(SURVIVOR, p) && !r.test(FINALIZE, p),
                        "(e) free page {p} of {:#x} has a bit",
                        s.base
                    );
                }
                K_SMALL => {
                    small += 1;
                    small_page(r, p, when, idle);
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    let n = run_pages(run);
                    let here = if s.n > 1 { PAGES - 1 } else { n };
                    check!(
                        n >= 1
                            && p + here <= PAGES
                            && (s.n == 1 || (p == 1 && n > PAGES - 1 && n < s.n * PAGES)),
                        "(e) large run {run:#x}: {n} pages"
                    );
                    for q in p + 1..p + here {
                        check!(
                            r.kind(q) == K_LTAIL && r.head(q) == p,
                            "(e) large run {run:#x}: page {q} is not its tail"
                        );
                    }
                    let st = unsafe { *run_state(run) };
                    let (m, a) = (st & L_MARK != 0, st & L_AGE != 0);
                    if idle && st & super::poison::L_ZOMBIE == 0 {
                        check!(a || !m, "(e) large run {run:#x}: mark without age");
                        check!(
                            h.young_large.contains(&run) != (m && a),
                            "(e) large run {run:#x}: young list"
                        );
                    }
                    if when == When::AfterCollection && a {
                        check!(tenured(run + LARGE_HDR) == m, "(c) large cell of {run:#x}");
                    }
                    large += here;
                    p += here - 1;
                }
                super::region::K_QUAR => {}
                k => check!(false, "(e) region {:#x} page {p}: stray kind {k}", s.base),
            }
            p += 1;
        }
        let counts = unsafe { (*r.count(C_FREE), *r.count(C_SMALL), *r.count(C_LARGE)) };
        check!(
            counts == (free, small, large as u32),
            "(e) region {:#x}: counts {counts:?}, found {:?}",
            s.base,
            (free, small, large)
        );
    }
    check!(committed == h.committed, "(e) committed bytes");
    states_and_lists(h);
}

fn note(value: usize, from: usize, seen: &mut HashSet<usize>, work: &mut Vec<usize>) {
    if !contains(value) {
        return;
    }
    check!(
        is_cell_start(value),
        "(a) {from:#x} names {value:#x}, which is not an allocated cell"
    );
    if seen.insert(value) {
        work.push(value);
    }
}

/// Checks (a), (d) and (f).
fn edges(when: When, host: &mut dyn Host) {
    let mut seen = HashSet::new();
    let mut work = Vec::new();
    host.roots(Kind::Full, &mut |v| note(v, 0, &mut seen, &mut work));
    let parents = heap().remset.clone();
    for p in parents {
        check!(
            unsafe { *flags_of(p as *mut u8) } & REMEMBERED != 0,
            "(e) listed parent {p:#x} lacks the flag"
        );
        host.trace(p as *mut u8, 0, usize::MAX, &mut |_, v| {
            note(v, p, &mut seen, &mut work)
        });
    }
    while let Some(c) = work.pop() {
        host.trace(c as *mut u8, 0, usize::MAX, &mut |_, v| {
            note(v, c, &mut seen, &mut work)
        });
    }
    let mut cells = Vec::new();
    if when == When::AfterTrace {
        for_each_cell(&mut |c| {
            if test_mark(c.header) {
                cells.push(c.header as usize);
            }
        });
        for c in cells {
            host.trace(c as *mut u8, 0, usize::MAX, &mut |slot, v| {
                check!(
                    !contains(v) || test_mark(v as *mut u8),
                    "(f) marked cell {c:#x}, slot {slot:#x}, names unmarked cell {v:#x}"
                );
            });
        }
        return;
    }
    for_each_cell(&mut |c| {
        if c.generation == Gen::Old {
            cells.push(c.header as usize);
        }
    });
    for c in cells {
        let remembered = unsafe { *flags_of(c as *mut u8) } & REMEMBERED != 0;
        let run = large_run_of(c as *mut u8);
        host.trace(c as *mut u8, 0, usize::MAX, &mut |slot, v| {
            if !is_young_cell(v) {
                return;
            }
            check!(
                remembered,
                "(d) old cell {c:#x}, slot {slot:#x}, names young {v:#x} and is not remembered"
            );
            // Per slot: a young child in a slot of an old run that is not
            // due is one the next young collection does not reach.
            if let Some((run, page)) =
                run.and_then(|run| super::remset::dirty_page(run, slot).map(|page| (run, page)))
            {
                check!(
                    super::remset::is_due(run, page, slot),
                    "(d) large cell {c:#x}: slot {slot:#x} in page {page} is not due"
                );
            }
        });
    }
}
