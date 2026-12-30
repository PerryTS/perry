//! The slot bits of large runs (`remset`, `large::slot_words`).

use super::*;

/// The memory of a new run may hold anything where its slot bits go: they are
/// zeroed with the first listing, so the first store is alone.
#[test]
fn a_run_on_used_memory_starts_without_due_slots() {
    let big = born_old(3 * PAGE, false);
    let mut h = host(&[big]);
    let run = big - 16;
    let words = large::run_pages(run) * large::SLOT_WORDS;
    unsafe { large::slot_words(run).write_bytes(0xff, words) };
    store(big, 62, young(64, false));
    collect_young(&mut h);
    assert_eq!(slots_scanned(&mut h, big), [62]);
    thread_exit();
}

/// Every other slot of two pages is due: two scans, one per page, that name
/// exactly those slots. (One scan per range of slots cost a walk of the
/// object's descriptors for each slot.)
#[test]
fn a_page_with_due_slots_is_one_scan() {
    let big = born_old(4 * PAGE, false);
    let _h = host(&[big]);
    let c = young(64, false);
    let from = first_slot(big, 1);
    let at: Vec<usize> = (from..from + 2 * PAGE / 8).step_by(2).collect();
    for &i in &at {
        store(big, i, c);
    }
    let (mut scans, mut seen) = (0, Vec::new());
    for_each_remembered(&mut |_, due| {
        if due.lo == 0 || due.hi == usize::MAX {
            return;
        }
        scans += 1;
        due.for_each_in(due.lo, PAGE / 8, |i| {
            assert!(due.holds(due.lo + i * 8) && !due.holds(due.lo + i * 8 + 8));
            seen.push((due.lo + i * 8 - slot(big, 0)) / 8);
        });
    });
    assert_eq!((scans, seen), (2, at));
    thread_exit();
}

/// A range recorded word by word: exactly the slots the caller answers for.
#[test]
fn a_recorded_range_makes_its_young_slots_due() {
    for total in [3 * PAGE, 65 * PAGE] {
        let big = born_old(total, false);
        let mut h = host(&[big]);
        let n = slots(total);
        let all = |_: u64| true;
        remember_range(big as *mut u8, slot(big, 0), n, |word| word != 0);
        assert_eq!(remset_len(), 0, "no young child, no entry");
        let at = [0, 1, 61, 62, 200, 509, 510, 511, n - 1];
        for &i in &at {
            unsafe { *(slot(big, i) as *mut usize) = young(64, false) };
        }
        remember_range(big as *mut u8, slot(big, 0), n, |word| word != 0);
        assert_eq!(remset_len(), 1);
        collect_young(&mut h);
        assert_eq!(slots_scanned(&mut h, big), at, "{total}");
        collect_full(&mut h);
        remember_range(big as *mut u8, slot(big, 60), 5, all);
        collect_young(&mut h);
        assert_eq!(slots_scanned(&mut h, big), [60, 61, 62, 63, 64]);
        thread_exit();
    }
}

/// A large cell takes the smallest run that holds it with its bits.
#[test]
fn a_run_is_the_smallest_that_holds_its_cell() {
    let around = |n: usize| (n * PAGE - 256..n * PAGE + 256).step_by(8);
    let sizes = [1, 2, 3, 62, 63, 64, 65, 66, 127, 128, 129, 1040];
    for total in sizes.into_iter().flat_map(around) {
        let n = (1..).find(|&n| total <= large::room(n));
        assert_eq!(Some(large::pages_for(total)), n, "{total}");
    }
}
