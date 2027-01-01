use super::super::cmark::{
    self, SAB_EARLYEND, SAB_NOBORNMARK, SAB_NOLOG, SAB_NOSTART, SAB_NOVALIDATE, SAB_NOYOUNGSNAP,
};
use super::*;

const W: usize = 8;
const TOTAL: usize = 16 + 8 * W;

#[derive(Default)]
struct CmHost {
    roots: Vec<usize>,
}
fn get(c: usize, i: usize) -> usize {
    read(c, i).wrapping_sub(8)
}
impl Host for CmHost {
    fn roots(&mut self, _: Kind, visit: &mut dyn FnMut(usize)) {
        for &r in &self.roots {
            visit(r);
        }
    }
    fn trace(&mut self, cell: *mut u8, lo: usize, hi: usize, visit: &mut dyn FnMut(usize, usize)) {
        let c = cell as usize;
        for i in 0..slots(total_of(c)) {
            let s = slot(c, i);
            if s >= lo && s < hi && read(c, i) != 0 {
                visit(s, get(c, i));
            }
        }
    }
    fn finalize(&mut self, _: *mut u8) {}
}
/// A store as compiled code does it: log the old word, write, record.
fn put(parent: usize, i: usize, child: usize) {
    unsafe {
        crate::gc::satb_pre_store(slot(parent, i) as *const u64);
        *(slot(parent, i) as *mut usize) = if child == 0 { 0 } else { child + 8 };
    }
    if child != 0 {
        record_store(parent as *mut u8, slot(parent, i), child);
    }
}
/// An initialising store (no log).
fn init(parent: usize, i: usize, child: usize) {
    unsafe { *(slot(parent, i) as *mut usize) = child + 8 };
    record_store(parent as *mut u8, slot(parent, i), child);
}
fn log_range(c: usize, from: usize, n: usize) {
    unsafe { crate::gc::satb_log_range(slot(c, from) as *const u64, n) };
}

/// An old parent whose `W` slots name old cells, each with one old child.
fn family() -> (usize, Vec<usize>) {
    let p = born_old(TOTAL, false);
    let mut kids = Vec::new();
    for i in 0..W {
        let k = born_old(TOTAL, false);
        init(k, 0, born_old(32, false));
        init(p, i, k);
        kids.push(k);
    }
    // A stale word shaped like a reference, in a slot of the marker's that the exact trace
    // does not read (the id word): it names a young cell that dies at t0.
    let dead = super::young(32, false);
    unsafe { *((kids[2] + 8) as *mut usize) = dead + 8 };
    (p, kids)
}

/// One cycle with `action` between two `step(k)`.
fn cycle(k: usize, sab: u32, action: &mut dyn FnMut(&mut CmHost, usize, &[usize]), young: bool) {
    set_verify(false);
    cmark::configure(true, 1, sab);
    let mut h = CmHost::default();
    let (p, kids) = family();
    h.roots.push(p);
    let y = if young {
        // A young cell that holds the only reference to an old cell.
        let (y, z) = (super::young(TOTAL, false), born_old(TOTAL, false));
        init(z, 0, born_old(32, false));
        init(y, 0, z);
        h.roots.push(y);
        y
    } else {
        0
    };
    assert!(cmark::request_start());
    collect_young(&mut h);
    assert!(cmark::phase() == cmark::Phase::Marking);
    // The births of `action` must not finish the marking before its stores.
    cmark::births_pay_nothing_in_tests();
    cmark::step_words(k);
    action(&mut h, if young { y } else { p }, &kids);
    cmark::step_words(k);
    cmark::run_to_end(0);
    assert!(cmark::phase() == cmark::Phase::Done);
    let before = cmark::stats().0;
    collect_full(&mut h);
    assert!(cmark::stats().0 == before + 1 && cmark::phase() == cmark::Phase::Idle);
}
fn every_k(sab: u32, young: bool, action: &mut dyn FnMut(&mut CmHost, usize, &[usize])) {
    for k in 0..=TOTAL / 8 + 1 {
        cycle(k, sab, action, young);
    }
}

#[test]
fn no_action_marks_everything() {
    every_k(0, true, &mut |_, _, _| {});
    // A cycle whose graph died: the old cells it marked are floating, none is missed.
    cmark::configure(true, 1, 0);
    let mut h = CmHost::default();
    let (p, _) = family();
    h.roots.push(p);
    assert!(cmark::request_start());
    collect_young(&mut h);
    h.roots.clear();
    cmark::run_to_end(0);
    collect_full(&mut h);
    assert!(cmark::stats().2 >= 1 + 2 * W as u64);
}

/// The cycle ends by the marker's row: nothing old is freed in the pause,
/// a dead old cell goes with the sweep of its page, a live one stays, and
/// young cells wait for their own collection.
#[test]
fn the_end_by_row_leaves_the_sweep_to_refills() {
    set_verify(false);
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    let mut h = CmHost::default();
    let ((p, kids), (dead, dead_kids)) = (family(), family());
    h.roots.push(p);
    assert!(cmark::request_start());
    collect_young(&mut h);
    assert!(cmark::phase() == cmark::Phase::Marking);
    // Born during the cycle: one young cell held by an old one, one by nobody, one old birth.
    let (y, garbage) = (super::young(TOTAL, false), super::young(TOTAL, false));
    let o = born_old(TOTAL, false);
    put(o, 0, y);
    h.roots.push(o);
    cmark::run_to_end(0);
    collect_end(&mut h);
    assert!(sweep::pending());
    assert!(!cmark::request_start(), "no cycle starts on unswept pages");
    let mut live = 0;
    for_each_cell(&mut |c| {
        let c = c.header as usize;
        assert!(c != dead && !dead_kids.contains(&c));
        live += [p, y, o, garbage].contains(&c) as usize + kids.contains(&c) as usize;
    });
    assert_eq!(live, 4 + W);
    let marked = old_bytes();
    // Two young collections over unswept pages, then the program's own refills.
    collect_young(&mut h);
    assert!(!is_cell_start(garbage) && is_cell_start(y));
    assert_eq!(old_bytes(), marked);
    collect_young(&mut h);
    let old = old_bytes();
    assert!(old > marked, "the young cell is old now");
    let mut n = 0;
    while sweep::pending() && n < 1 << 20 {
        super::young(TOTAL, false);
        n += 1;
        if n % 4096 == 0 {
            collect_young(&mut h);
            sweep::after_young(&mut |_| {});
        }
    }
    sweep::finish(&mut |_| {});
    collect_young(&mut h);
    assert_eq!(old_bytes(), old, "the marker's count is the swept heap's");
    for &k in &kids {
        assert!(is_cell_start(k) && get(p, kids.iter().position(|&x| x == k).unwrap()) == k);
    }
    // The next cycle starts from a clean row.
    assert!(cmark::request_start());
    collect_young(&mut h);
    cmark::run_to_end(0);
    collect_end(&mut h);
    sweep::finish(&mut |_| {});
    assert_eq!(old_bytes(), old);
    // A thread that ends with a cycle open closes the log.
    assert!(cmark::request_start());
    collect_young(&mut h);
    assert!(cmark::owns_log());
    collect_full(&mut h);
    assert!(!cmark::owns_log() && cmark::phase() == cmark::Phase::Idle);
}

/// `PHEAP_POISON` across the sweep of a marked cycle: the cells it frees are
/// overwritten, not taken for cells freed before and written since.
#[test]
fn poison_overwrites_what_the_sweep_after_a_cycle_frees() {
    set_verify(false);
    set_poison(true);
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    let mut h = CmHost::default();
    let ((p, kids), (dead, dead_kids)) = (family(), family());
    h.roots.push(p);
    for _ in 0..2 {
        assert!(cmark::request_start());
        collect_young(&mut h);
        cmark::run_to_end(0);
        collect_end(&mut h);
        sweep::finish(&mut |_| {});
    }
    for c in dead_kids.into_iter().chain([dead]) {
        assert!(!is_cell_start(c));
        assert_eq!(unsafe { *(c as *const u64) }, super::super::poison::HEADER);
    }
    assert!(kids.iter().all(|&k| is_cell_start(k)));
    set_poison(false);
}

/// The row the sweep reads knows a large run that owes a hook from its birth on, so
/// no birth visits it in vain, and small debts wait for a row word of pages.
#[test]
fn large_hooks_are_in_the_row_and_debts_are_paid_by_the_word() {
    use crate::pheap::region::{FINALIZE, Region};
    set_verify(false);
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    let mut h = CmHost::default();
    // It keeps the region mapped, whose rows are read at the end.
    h.roots.push(born_old(TOTAL, false));
    let run = born_old(3 * PAGE, true);
    let owes = |cell: usize| Region::of(cell).test(FINALIZE, Region::page_index(cell));
    assert!(owes(run) && !owes(born_old(3 * PAGE, false)));
    assert!(cmark::request_start());
    collect_young(&mut h);
    cmark::run_to_end(0);
    collect_end(&mut h);
    assert!(sweep::pending());
    heap().sweep_owed = PAGE;
    sweep::pay(&mut |_| {});
    assert_eq!(heap().sweep_owed, PAGE, "one page is not worth a visit");
    heap().sweep_owed = 64 * PAGE;
    sweep::pay(&mut |_| {});
    assert_eq!(heap().sweep_owed, 0);
    sweep::finish(&mut |_| {});
    assert!(!is_cell_start(run) && !owes(run));
}

/// R-ROW-MARKS: births, survivors and a large run that the start makes old are marked
/// and counted, a young cell it does not reach is neither.
#[test]
fn the_start_marks_what_becomes_old_by_the_word() {
    set_verify(false);
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    let mut h = CmHost::default();
    let (p, _) = family();
    let survivor = super::young(TOTAL, false);
    h.roots.extend([p, survivor]);
    collect_young(&mut h);
    let (birth, garbage) = (super::young(TOTAL, false), super::young(TOTAL, false));
    let large = super::young(3 * PAGE, false);
    h.roots.extend([birth, large]);
    assert!(cmark::request_start());
    collect_young(&mut h);
    let old = [survivor, birth, large];
    assert!(old.iter().all(|&c| generation_of(c) == Some(Gen::Old)));
    assert!(!is_cell_start(garbage));
    let bytes = old_bytes();
    cmark::run_to_end(0);
    collect_end(&mut h);
    assert_eq!(old_bytes(), bytes, "the marker counts every live byte once");
    sweep::finish(&mut |_| {});
    assert!(old.iter().all(|&c| is_cell_start(c)));
    thread_exit();
}

/// A cycle ends, and its sweep frees old cells of a page the open window has births
/// on. Returns such a birth and the cells handed out after the sweep.
fn births_over_a_swept_page_of_the_window(sabotage: bool) -> (usize, Vec<usize>) {
    set_verify(false);
    set_gaps_first(Some(true));
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    let mut h = CmHost::default();
    let ((p, _), (dead, _)) = (family(), family());
    h.roots.push(p);
    assert!(cmark::request_start());
    collect_young(&mut h);
    let y = super::young(TOTAL, false);
    h.roots.push(y);
    assert!([p, dead].iter().all(|c| c / PAGE == y / PAGE), "one page");
    cmark::run_to_end(0);
    collect_end(&mut h);
    heap().sabotage_sweepcursor = sabotage;
    sweep::finish(&mut |_| {});
    heap().sabotage_sweepcursor = false;
    assert!(is_cell_start(y) && !is_cell_start(dead));
    set_gaps_first(None);
    if sabotage {
        verify(When::Mutator, None);
    }
    (
        y,
        (0..PAGE / TOTAL)
            .map(|_| super::young(TOTAL, false))
            .collect(),
    )
}

/// R-SWEEP-CURSOR: a birth of the open window has no mark and no age yet. The page's
/// cursor is what keeps the next runs off it, so the sweep leaves it in its place.
#[test]
fn the_sweep_hands_out_no_cell_of_the_open_window() {
    let (y, births) = births_over_a_swept_page_of_the_window(false);
    assert!(!births.contains(&y));
    verify(When::Mutator, None);
    thread_exit();
}
#[test]
#[should_panic(expected = "a cell of the open window lies past the cursor")]
fn the_verifier_reports_a_cursor_before_a_cell_of_the_open_window() {
    births_over_a_swept_page_of_the_window(true);
}

/// An old array with young children on many separate pages: the ending
/// collection does not scan it, and the next young collection finds each child.
#[test]
fn the_end_leaves_a_large_remembered_parent_to_the_young_collection() {
    struct Counting {
        inner: CmHost,
        big: usize,
        scans: usize,
    }
    impl Host for Counting {
        fn roots(&mut self, kind: Kind, visit: &mut dyn FnMut(usize)) {
            self.inner.roots(kind, visit);
        }
        fn trace(
            &mut self,
            cell: *mut u8,
            lo: usize,
            hi: usize,
            visit: &mut dyn FnMut(usize, usize),
        ) {
            self.scans += (cell as usize == self.big) as usize;
            self.inner.trace(cell, lo, hi, visit);
        }
        fn finalize(&mut self, _: *mut u8) {}
    }
    const PER_PAGE: usize = PAGE / 8;
    set_verify(false);
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    let big = born_old(16 + 8 * 20 * PER_PAGE, false);
    let inner = CmHost { roots: vec![big] };
    let mut h = Counting {
        inner,
        big,
        scans: 0,
    };
    assert!(cmark::request_start());
    collect_young(&mut h);
    cmark::run_to_end(0);
    let kids: Vec<usize> = (0..9)
        .map(|i| {
            let kid = super::young(TOTAL, false);
            put(big, (2 * i + 1) * PER_PAGE, kid);
            kid
        })
        .collect();
    h.scans = 0;
    collect_end(&mut h);
    sweep::finish(&mut |_| {});
    assert_eq!(h.scans, 0);
    collect_young(&mut h);
    assert!(kids.iter().all(|&k| is_cell_start(k)));
}

/// A large young array with a mapping of its own is named by an old cell at
/// t0, dropped, and freed by a young collection inside the cycle. The
/// marker takes the dropped word from the log after the mapping is gone.
#[test]
fn a_logged_word_may_name_a_mapping_that_is_gone() {
    set_verify(false);
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    let mut h = CmHost::default();
    let (p, kids) = family();
    h.roots.push(p);
    assert!(cmark::request_start());
    collect_young(&mut h);
    // Born after t0: what the start reaches is old, and stays to the end.
    let big = super::young(2 * REGION, false);
    put(kids[0], 1, big);
    put(kids[0], 1, 0);
    assert!(contains(big), "alive until a young collection judges it");
    collect_young(&mut h);
    assert!(!contains(big), "its mapping is gone");
    // The birth of `big` paid for more words than this heap has, so marking has
    // terminated (R-PACE-ROOM). The cycle is open all the same and its log with it: the
    // end reads the dropped word, which names no memory by now.
    assert!(cmark::marking());
    let read = heap().cm.logged;
    cmark::run_to_end(0);
    collect_end(&mut h);
    assert!(
        heap().cm.logged > read,
        "SUBJECT: the word was read after the mapping went"
    );
    sweep::finish(&mut |_| {});
    assert!(kids.iter().all(|&k| is_cell_start(k)));
}

/// Plain object: a slot is overwritten; the old value lives on in a "register".
#[test]
fn store_into_an_old_object() {
    for j in [0, W - 1] {
        every_k(0, false, &mut |h, p, kids| {
            put(p, j, kids[(j + 1) % W]);
            h.roots.push(kids[j]);
        });
    }
}

/// Hide in a new object: the loaded reference moves to a cell born after t0.
#[test]
fn store_then_hide_in_a_new_object() {
    every_k(0, false, &mut |h, p, kids| {
        let n = super::young(TOTAL, false);
        init(n, 0, kids[W - 1]);
        put(p, W - 1, 0);
        h.roots.push(n);
    });
}

/// Array growth: a new cell, the source range logged, the copy, the owner slot swapped.
#[test]
fn grow_to_a_new_cell() {
    every_k(0, false, &mut |_, p, kids| {
        let (a, n) = (kids[0], super::young(TOTAL + 64, false));
        log_range(a, 0, W);
        init(n, 0, get(a, 0));
        unsafe { *(slot(a, 0) as *mut usize) = 0 };
        put(p, 0, n);
    });
}

/// Truncate: the dropped range is logged first; a dropped element lives on in a register.
#[test]
fn truncate_logs_the_dropped_range() {
    every_k(0, false, &mut |h, p, kids| {
        log_range(p, W / 2, W - W / 2);
        for i in W / 2..W {
            unsafe { *(slot(p, i) as *mut usize) = 0 };
        }
        h.roots.push(kids[W - 1]);
    });
}

/// Delete with a left shift inside the cell: the moved range is logged first.
#[test]
fn delete_shifts_left_after_logging() {
    every_k(0, false, &mut |_, p, _| {
        log_range(p, 0, W);
        for i in 0..W - 1 {
            unsafe { *(slot(p, i) as *mut usize) = read(p, i + 1) };
        }
        unsafe { *(slot(p, W - 1) as *mut usize) = 0 };
    });
}

/// Promotion while the cycle runs: the promoted cell is born marked.
#[test]
fn promote_during_the_cycle() {
    every_k(0, true, &mut |h, _, _| {
        collect_young(h);
    });
}

/// Old birth while the cycle runs: born marked, and what it names is kept by the log.
#[test]
fn old_birth_during_the_cycle() {
    every_k(0, false, &mut |h, p, kids| {
        let n = born_old(TOTAL, false);
        init(n, 0, kids[W - 1]);
        put(p, W - 1, 0);
        h.roots.push(n);
    });
}

/// Map/Set shape: header -> store cell -> entries; a rehash swaps in a new old store.
#[test]
fn rehash_to_a_new_store() {
    every_k(0, false, &mut |_, p, kids| {
        let (old_store, n) = (kids[1], born_old(TOTAL, false));
        log_range(old_store, 0, W);
        init(n, 3, get(old_store, 0));
        put(p, 1, n);
    });
}

/// The log chunk is flushed by the termination test: one word logged after the stack is empty.
#[test]
fn a_word_logged_at_the_end_is_marked() {
    cycle(
        0,
        0,
        &mut |h, _, kids| {
            let g = get(kids[0], 0);
            put(kids[0], 0, 0);
            h.roots.push(g);
        },
        false,
    );
}

/// The stores between the end of the marking and the cycle's end leave less
/// than one chunk of the log to that pause.
#[test]
fn a_full_chunk_of_the_log_is_read_by_the_store_that_fills_it() {
    set_verify(false);
    cmark::configure(true, 1, 0);
    let mut h = CmHost::default();
    let (p, kids) = family();
    h.roots.push(p);
    assert!(cmark::request_start());
    collect_young(&mut h);
    cmark::run_to_end(0);
    for i in 0..5000 {
        put(p, 0, kids[i % 2]);
        assert_eq!(cmark::queued_log_words(), 0);
    }
    collect_full(&mut h);
    assert!(cmark::phase() == cmark::Phase::Idle);
}

// The sabotage words: each makes the equality check fail.
#[test]
#[should_panic(expected = "missed by the marker")]
fn sabotage_nostart_is_caught() {
    cycle(0, SAB_NOSTART, &mut |_, _, _| {}, false);
}
#[test]
#[should_panic(expected = "missed by the marker")]
fn sabotage_noyoungsnap_is_caught() {
    cycle(0, SAB_NOYOUNGSNAP, &mut |_, _, _| {}, true);
}
#[test]
#[should_panic(expected = "missed by the marker")]
fn sabotage_nobornmark_is_caught_by_a_promotion() {
    cycle(0, SAB_NOBORNMARK, &mut |h, _, _| collect_young(h), true);
}
#[test]
#[should_panic(expected = "missed by the marker")]
fn sabotage_nobornmark_is_caught_by_an_old_birth() {
    cycle(
        0,
        SAB_NOBORNMARK,
        &mut |h, _, _| h.roots.push(born_old(TOTAL, false)),
        false,
    );
}
#[test]
#[should_panic(expected = "missed by the marker")]
fn sabotage_earlyend_is_caught() {
    // Nothing is scanned yet; a slot is cleared: its old word is in the
    // unflushed chunk only, and the marker later reads the cleared slot.
    cycle(
        0,
        SAB_EARLYEND,
        &mut |h, _, kids| {
            let g = get(kids[0], 0);
            put(kids[0], 0, 0);
            h.roots.push(g);
        },
        false,
    );
}
/// The hand-over drops the chunk: the cleared slot's old word never reaches the marker.
#[test]
#[should_panic(expected = "missed by the marker")]
fn sabotage_nolog_is_caught() {
    cycle(
        0,
        SAB_NOLOG,
        &mut |h, _, kids| {
            let g = get(kids[0], 0);
            put(kids[0], 0, 0);
            h.roots.push(g);
        },
        false,
    );
}
/// CHECK=3: the cleared slot's old value is DROPPED by the program, so no trace at the
/// end can miss it; the t0 copy still shows the overwrite whose log entry was lost.
#[test]
fn t0_copy_catches_a_dropped_word_without_a_log_entry() {
    for (sab, want) in [(0, false), (SAB_NOLOG, true), (SAB_EARLYEND, true)] {
        set_verify(false);
        cmark::configure(true, 3, sab);
        let mut h = CmHost::default();
        let (p, kids) = family();
        h.roots.push(p);
        assert!(cmark::request_start());
        collect_young(&mut h);
        assert!(cmark::phase() == cmark::Phase::Marking);
        let before = cmark::t0_violations();
        put(kids[0], 0, 0);
        cmark::run_to_end(0);
        assert!(cmark::phase() == cmark::Phase::Done);
        collect_full(&mut h);
        assert_eq!(
            cmark::t0_violations() != before,
            want,
            "sabotage word {sab}"
        );
    }
}
/// M2: a word shaped like a reference to a slot that holds no old cell.
#[test]
#[should_panic(expected = "fmark on a cell that is not old")]
fn sabotage_novalidate_is_caught() {
    cycle(0, SAB_NOVALIDATE, &mut |_, _, _| {}, false);
}
/// The same fixture with validation on: the stale word is dropped.
#[test]
fn a_stale_word_is_not_followed() {
    cycle(0, 0, &mut |_, _, _| {}, false);
}
