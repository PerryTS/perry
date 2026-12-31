//! What a marking cycle may cost: when a slice runs, what the sweep gives back first, and
//! what the window before a full may hold.
use super::super::cmark::{
    self, Phase, S2_DUEHELD, S2_HOOKSLAST, S2_RUNSLICES, S2_UNSWEPTALL, sabotaged2,
};
use super::super::region::{K_FREE, K_LHEAD, K_LTAIL, K_SMALL, UNSWEPT};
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

fn marker(sab2: u32) {
    set_verify(false);
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
    heap().cm.sab2 |= sab2;
}

/// The slices of `runs` births of one cell each, and whether the marker kept its pace
/// after each of them but for the last page.
fn slices(sab2: u32, runs: usize) -> (u64, bool) {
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
fn hooks_run_early(sab2: u32) -> usize {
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

/// R-DUE-WINDOW.
#[test]
fn a_window_before_a_full_that_is_due_ends_a_cycles_room_earlier() {
    const HELD: usize = 64 << 20;
    test_rule_on();
    marker(0);
    test_set_reads(usize::MAX >> 20);
    test_set_bytes(HELD, PAGE);
    assert!(crate::gc::survivors_alone_make_full_due(PAGE), "fixture");
    let room = cmark::next_room(heap(), 0);
    assert!(room > PAGE, "fixture: a cycle needs {room}");
    let window = || young_window_bytes().unwrap();
    let due = window();
    heap().cm.sab2 |= S2_DUEHELD;
    assert!(sabotaged2(S2_DUEHELD));
    let whole = window();
    assert_eq!(due, whole - room, "the sabotage word: the whole window");
    heap().cm.sab2 = 0;
    heap().cm.on = false;
    assert_eq!(window(), whole, "the marker is off");
    heap().cm.on = true;
    heap().cm.phase = Phase::Marking;
    assert_eq!(window(), whole, "the full is under way");
    heap().cm.phase = Phase::Idle;
    // No survivors: the next collection is no full by them.
    test_set_bytes(HELD, 0);
    let none = window();
    heap().cm.on = false;
    assert_eq!(none, window());
    test_set_bytes(0, 0);
    thread_exit();
}

/// R-OLD-ROOM, both halves, over the states the rule reads: while the reading rises by
/// less than the room no cycle is due, and the young limit is not above the window.
#[test]
fn the_room_and_the_limit_hold_for_every_rise_below_the_room() {
    test_rule_on();
    marker(0);
    let band = crate::gc::cmark_band();
    let (mut asked, mut fell, mut late) = (0, 0, 0);
    for old in [0, REGION, band / 5, band / 2, band - 5 * PAGE] {
        for promoted in [0, old / 2, old] {
            for out in [1, 1 << 16, band / 4, 2 * band] {
                test_set_bytes(old, 0);
                heap().cm.promoted = promoted;
                cmark::handed_out_in_tests(out);
                if cmark::start_due(old, 0, band) {
                    continue;
                }
                let room = cmark::start_room(old, band);
                assert!(room < band - old, "{old} {promoted} {out}: {room}");
                for rise in [0, room / 3, room / 2, room.saturating_sub(1)] {
                    test_set_bytes(old + rise, 0);
                    assert!(
                        rise >= room.max(1) || !cmark::start_due(old + rise, 0, band),
                        "{old} {promoted} {out}: due at {rise} of {room}"
                    );
                    asked += 1;
                }
                test_set_bytes(band - 1, 0);
                late += cmark::start_due(band - 1, 0, band) as u32;
            }
        }
    }
    assert!(asked > 100 && late > 10, "fixture: {asked} {late}");
    heap().cm.promoted = 0;
    for cells in [500, 20_000, usize::MAX >> 20] {
        for old in [0, band / 3, band - 4 * REGION] {
            for survivors in [0, PAGE, 3 * REGION] {
                test_set_reads(cells);
                test_set_bytes(old, survivors);
                let window = young_window_bytes().unwrap();
                // A young heap that has reached its window is due and is not asked about
                // (`young_scavenge_cap_probe`). Asked all the same, the answer is no
                // quiet: the window itself, for no rise at all.
                for young in [window, window + PAGE] {
                    assert_eq!(young_limit_over(young, window, band - old), (window, 0));
                }
                let below = [0, REGION, window / 2, window - PAGE, window - 1];
                // The least window is one region.
                for young in below.into_iter().filter(|&young| young < window) {
                    let asked_of = if young < REGION { REGION } else { window };
                    let (limit, room) = young_limit_over(young, asked_of, band - old);
                    assert!(young < limit && limit <= window, "{young} {limit} {window}");
                    for rise in [0, room / 2, room.saturating_sub(1)] {
                        test_set_bytes(old + rise, survivors);
                        let now = young_window_bytes().unwrap();
                        assert!(
                            limit <= now,
                            "{cells} {old} {survivors}: limit {limit}, window {now} after {rise} of {room}"
                        );
                        fell += (now < window) as u32;
                    }
                    test_set_bytes(old, survivors);
                }
            }
        }
    }
    assert!(fell > 10, "fixture: the window never fell");
    test_set_reads(0);
    test_set_bytes(0, 0);
    heap().cm.on = false;
    thread_exit();
}

/// The questions about cells that stay young, asked while a collection marks.
struct Asks {
    before: Option<bool>,
    after: Option<bool>,
    born: usize,
}
impl Host for Asks {
    fn roots(&mut self, _: Kind, visit: &mut dyn FnMut(usize)) {
        if self.before.is_none() {
            self.before = Some(cmark::some_stay_young());
            self.born = young(CELL, false);
            self.after = Some(cmark::some_stay_young());
        }
        visit(self.born);
    }
    fn trace(&mut self, _: *mut u8, _: usize, _: usize, _: &mut dyn FnMut(usize, usize)) {}
    fn finalize(&mut self, _: *mut u8) {}
}
fn asked(start: bool, sab: u32) -> (bool, bool) {
    set_verify(false);
    cmark::configure(true, 0, sab);
    cmark::end_by_row_in_tests();
    let _window = young(CELL, false);
    if start {
        assert!(cmark::request_start());
    }
    let mut h = Asks {
        before: None,
        after: None,
        born: 0,
    };
    collect_young(&mut h);
    assert!(
        !is_old(h.born as *mut u8),
        "a birth of the collection stays young"
    );
    thread_exit();
    (h.before.unwrap(), h.after.unwrap())
}

/// R-START-NO-REPAIR.
#[test]
fn nothing_stays_young_after_a_start_but_what_is_born_in_it() {
    assert_eq!(asked(true, 0), (false, true));
    assert_eq!(
        asked(true, cmark::SAB_STARTAGES),
        (true, true),
        "the sabotage word"
    );
    assert_eq!(asked(false, 0), (true, true), "no start");
}

/// Three runs of three pages side by side, the middle one dead: which pages of each run
/// are unswept after the end of a cycle, and after every step of the sweep.
fn unswept_of_three_runs(sab2: u32) -> Vec<Vec<[bool; 3]>> {
    marker(sab2);
    let runs: Vec<usize> = (0..3).map(|_| born_old(2 * PAGE + CELL, false)).collect();
    let page = |c: usize| Region::page_index(c);
    let r = Region::of(runs[0]);
    for (n, &run) in runs.iter().enumerate() {
        assert_eq!(page(run), page(runs[0]) + 3 * n, "fixture: neighbours");
    }
    let mut h = Roots(vec![runs[0], runs[2]]);
    assert!(cmark::request_start());
    collect_young(&mut h);
    cmark::run_to_end(0);
    collect_end(&mut h);
    let now = || -> Vec<[bool; 3]> {
        runs.iter()
            .map(|&c| [0, 1, 2].map(|q| r.test(UNSWEPT, page(c) + q)))
            .collect()
    };
    let mut seen = vec![now()];
    while sweep::pending() {
        sweep::park_page(&mut |_| {});
        seen.push(now());
    }
    thread_exit();
    seen
}

/// The sweep of a run answers for all its pages, and for no page beside it. After a cycle
/// a run has one unswept page, its head (R-UNSWEPT-HEADS); under the sabotage word it has
/// three, and the sweep of the run still answers for each of them.
#[test]
fn a_swept_run_leaves_no_page_of_its_own_unswept() {
    for (sab2, due) in [(0, [true, false, false]), (S2_UNSWEPTALL, [true; 3])] {
        let seen = unswept_of_three_runs(sab2);
        let swept = [false; 3];
        assert_eq!(seen[0], [due; 3], "at the end of the cycle");
        assert!(
            seen.iter()
                .flatten()
                .all(|run| *run == swept || *run == due),
            "{seen:?}"
        );
        assert!(
            seen.contains(&vec![swept, due, due]) && seen.contains(&vec![swept, swept, due]),
            "{seen:?}"
        );
        assert_eq!(seen[seen.len() - 1], [swept; 3], "all is swept");
    }
}

/// After the end of a cycle over small pages, large runs and free pages: the kinds of the
/// pages, each with "is it unswept".
fn unswept_after_the_end(sab2: u32) -> Vec<(u8, bool)> {
    marker(sab2);
    let mut cells: Vec<usize> = (0..20 * PAGE / CELL)
        .map(|_| born_old(CELL, false))
        .collect();
    cells.extend((1..9).map(|n| born_old(n * 3 * PAGE - 16, n % 2 == 0)));
    let mut h = Roots(cells);
    assert!(cmark::request_start());
    collect_young(&mut h);
    cmark::run_to_end(0);
    collect_end(&mut h);
    assert!(sweep::pending());
    let mut pages = Vec::new();
    for s in heap().regions.iter().filter(|s| s.n == 1) {
        let r = Region(s.base);
        pages.extend((0..super::super::region::PAGES).map(|p| (r.kind(p), r.test(UNSWEPT, p))));
    }
    sweep::finish(&mut |_| {});
    thread_exit();
    pages
}

/// R-UNSWEPT-HEADS.
#[test]
fn only_pages_that_head_something_are_unswept_at_the_end() {
    let pages = unswept_after_the_end(0);
    for kind in [K_FREE, K_SMALL, K_LHEAD, K_LTAIL] {
        assert!(pages.iter().any(|p| p.0 == kind), "premise: kind {kind}");
    }
    for (p, &(kind, unswept)) in pages.iter().enumerate() {
        let head = matches!(kind, K_SMALL | K_LHEAD);
        assert_eq!(unswept, head, "page {p} of kind {kind}");
    }
    let pages = unswept_after_the_end(S2_UNSWEPTALL);
    assert!(pages.iter().all(|p| p.1), "the sabotage word: every page");
}
