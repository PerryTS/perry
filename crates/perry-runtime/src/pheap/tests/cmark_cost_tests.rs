//! What a marking cycle may cost: when a slice runs, what the sweep gives back first, and
//! what the window before a full may hold.
use super::super::cmark::{
    self, Phase, S2_DUEHELD, S2_HOOKSLAST, S2_RUNSLICES, S2_STAYREAD, sabotaged2,
};
use super::*;

const CELL: usize = 64;

#[derive(Default)]
struct Roots(Vec<usize>);
impl Host for Roots {
    fn roots(&mut self, _: Kind, visit: &mut dyn FnMut(usize)) {
        self.0.iter().for_each(|&r| visit(r));
    }
    fn trace(&mut self, _: *mut u8, _: usize, _: usize, _: &mut dyn FnMut(usize, usize)) {}
    fn finalize(&mut self, _: *mut u8) {}
}

fn marker(sab2: u8) {
    set_verify(false);
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    heap().cm.sab2 |= sab2;
}

/// The slices of `runs` births of one cell each, and whether the marker kept its pace
/// after each of them but for the last page.
fn slices(sab2: u8, runs: usize) -> (u64, bool) {
    marker(sab2);
    let mut h = Roots((0..4000).map(|_| born_old(CELL, false)).collect());
    assert!(cmark::request_start());
    collect_young(&mut h);
    let h = heap();
    // Slow enough to be open all the time.
    h.cm.room = 64 * runs * CELL;
    let mut paced = true;
    for _ in 0..runs {
        cmark::slice(h, CELL);
        let owed = |handed: usize| handed as u128 * h.cm.t0_old_bytes_in_tests() as u128;
        paced &= h.cm.phase == Phase::Done
            || h.cm.scanned as u128 * h.cm.room as u128 >= owed(h.cm.handed.saturating_sub(PAGE));
    }
    let n = h.cm.slices;
    thread_exit();
    (n, paced)
}

/// R-SLICE-PAGE.
#[test]
fn a_slice_runs_once_per_page_handed_out() {
    let runs = 40 * PAGE / CELL;
    let (n, paced) = slices(0, runs);
    assert!(paced, "less than a page behind");
    assert!((39..=41).contains(&n), "{n} slices for 40 pages");
    let (n, _) = slices(S2_RUNSLICES, runs);
    assert_eq!(n, runs as u64, "the sabotage word: one per run");
}

/// Dead cells with a hook that ran after a few pages of the sweep, on a region with many
/// pages of cells without one.
fn hooks_run_early(sab2: u8) -> usize {
    marker(sab2);
    let plain: Vec<usize> = (0..40 * PAGE / CELL)
        .map(|_| born_old(CELL, false))
        .collect();
    let owner = born_old(CELL, true);
    assert_eq!(Region::of(owner).0, Region::of(plain[0]).0, "one region");
    let mut h = Roots(plain);
    assert!(cmark::request_start());
    collect_young(&mut h);
    cmark::run_to_end(0);
    collect_end(&mut h);
    assert!(sweep::pending());
    let mut ran = 0;
    // The first pages asked for judge the name table.
    for _ in 0..8 {
        sweep::park_page(&mut |c| ran += (c as usize == owner) as usize);
    }
    sweep::finish(&mut |_| {});
    thread_exit();
    ran
}

/// R-HOOKS-FIRST.
#[test]
fn dead_owners_of_external_bytes_are_swept_first() {
    assert_eq!(hooks_run_early(0), 1);
    assert_eq!(hooks_run_early(S2_HOOKSLAST), 0, "the sabotage word");
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    Young,
    Full,
    Start,
}
/// 80 survivors, of which 20 are still held at the next collection: what it reads.
fn stayed(end: End, sab2: u8) -> Option<f64> {
    marker(sab2);
    test_rule_on();
    let aged: Vec<usize> = (0..80).map(|_| young(CELL, false)).collect();
    let mut h = Roots(aged.clone());
    collect_young(&mut h);
    let window: Vec<usize> = (0..300).map(|_| young(CELL, false)).collect();
    let old = born_old(CELL, false);
    h.0 = [&aged[..20], &window[..100], &[old][..]].concat();
    match end {
        End::Young => collect_young(&mut h),
        End::Full => collect_full(&mut h),
        End::Start => {
            assert!(cmark::request_start());
            collect_young(&mut h);
        }
    }
    let read = heap().stay_again[0];
    thread_exit();
    read
}

/// R-STAY-READ: the share of the survivors that stayed, by each kind of collection.
#[test]
fn every_collection_reads_what_became_of_the_survivors() {
    for end in [End::Young, End::Full, End::Start] {
        assert_eq!(stayed(end, 0), Some(0.25), "{end:?}");
    }
    assert_eq!(stayed(End::Full, S2_STAYREAD), None, "the sabotage word");
    assert_eq!(stayed(End::Start, S2_STAYREAD), None, "the sabotage word");
}

/// R-DUE-WINDOW.
#[test]
fn a_window_before_a_full_that_is_due_takes_no_new_memory() {
    const HELD: usize = 64 << 20;
    test_rule_on();
    test_set_reads(usize::MAX >> 20);
    heap().free_at_window = 3 * REGION;
    test_set_bytes(HELD, PAGE);
    assert!(crate::gc::survivors_alone_make_full_due(PAGE), "fixture");
    assert_eq!(young_window_bytes(), Some(3 * REGION));
    heap().cm.sab2 |= S2_DUEHELD;
    assert!(sabotaged2(S2_DUEHELD));
    let held = young_window_bytes().unwrap();
    assert!(held >= HELD, "the sabotage word: the heap doubles, {held}");
    heap().cm.sab2 = 0;
    // No survivors, or not due: the rule as it was.
    test_set_bytes(HELD, 0);
    assert!(young_window_bytes().unwrap() >= HELD);
    test_set_bytes(PAGE, PAGE);
    assert!(young_window_bytes().unwrap() > 3 * REGION);
    test_set_bytes(0, 0);
    thread_exit();
}
