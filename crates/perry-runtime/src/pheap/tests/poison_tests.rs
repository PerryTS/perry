use super::super::large::room;
use super::super::poison::{HEADER, L_ZOMBIE, WORD};
use super::super::region::{K_FREE, K_QUAR, Region};
use super::*;

fn word(a: usize) -> u64 {
    unsafe { *(a as *const u64) }
}
fn kind(a: usize) -> u8 {
    Region::of(a).kind(Region::page_index(a))
}

#[test]
fn a_freed_cell_on_a_kept_page_holds_the_pattern_and_is_not_handed_out_again() {
    set_poison(true);
    let (a, dead, b) = (young(40, false), young(40, false), young(40, false));
    let mut h = host(&[a, b]);
    collect_young(&mut h);
    assert_eq!(generation_of(dead), None);
    assert_eq!(
        (word(dead), word(dead + 8), word(dead + 32)),
        (HEADER, WORD, WORD)
    );
    for _ in 0..300 {
        let n = young(40, false);
        assert!(
            n & !(PAGE - 1) != a & !(PAGE - 1),
            "the page of a freed cell was refilled"
        );
    }
    // The next passes find the pattern intact; a full collection keeps a and b.
    collect_young(&mut h);
    collect_full(&mut h);
    assert_eq!((word(dead), word(dead + 8)), (HEADER, WORD));
    assert_eq!(
        (generation_of(a), generation_of(b)),
        (Some(Gen::Old), Some(Gen::Old))
    );
    thread_exit();
}

/// The same for an old cell, which a full collection frees.
#[test]
fn a_freed_old_cell_holds_the_pattern_and_no_old_birth_takes_it() {
    set_poison(true);
    let (a, dead, b) = (young(40, false), young(40, false), young(40, false));
    let mut h = host(&[a, dead, b]);
    collect_young(&mut h);
    collect_young(&mut h);
    assert_eq!(generation_of(dead), Some(Gen::Old));
    h.roots = vec![a, b];
    collect_full(&mut h);
    assert_eq!(generation_of(dead), None);
    assert_eq!(
        (word(dead), word(dead + 8), word(dead + 32)),
        (HEADER, WORD, WORD)
    );
    for _ in 0..300 {
        let n = born_old(40, false);
        assert_ne!(n, dead, "a freed cell was handed out again");
        h.roots.push(n);
    }
    collect_full(&mut h);
    assert_eq!((word(dead), word(dead + 8)), (HEADER, WORD));
    thread_exit();
}

#[test]
fn a_page_or_run_without_a_reached_cell_is_quarantined() {
    set_poison(true);
    let keep = young(40, false);
    let mut h = host(&[keep]);
    let small = young(200, false);
    let fin = young(72, true);
    let run = young(room(10), false);
    let own = young(600 * PAGE, false);
    let mapped = committed_bytes();
    collect_young(&mut h);
    assert_eq!(h.finalized.len(), 1);
    assert_eq!(
        (kind(small), kind(fin), kind(run), kind(run + 9 * PAGE)),
        (K_QUAR, K_QUAR, K_QUAR, K_QUAR)
    );
    assert!(
        cell_of(small).is_none()
            && cell_of(run).is_none()
            && cell_of(own).is_none()
            && cell_of(own + 300 * PAGE).is_none()
    );
    // The run with a mapping of its own is a zombie: listed, first page overwritten.
    assert_eq!(
        unsafe { *super::super::large::run_state(own - 16) },
        L_ZOMBIE
    );
    assert_eq!(
        (word(own), word(own + 8), committed_bytes()),
        (HEADER, WORD, mapped)
    );
    // Nothing comes back: a new run does not take the freed one's pages.
    let again = young(room(8), false);
    assert!(again != run && kind(again) != K_QUAR);
    collect_young(&mut h);
    collect_full(&mut h);
    collect_full(&mut h);
    assert_eq!(generation_of(keep), Some(Gen::Old));
    thread_exit();
}

#[test]
#[should_panic(expected = "was written after it was freed: word 2")]
fn a_store_through_a_stale_reference_is_fatal_at_the_next_pass() {
    set_poison(true);
    let (a, dead) = (young(40, false), young(40, false));
    let mut h = host(&[a]);
    collect_young(&mut h);
    unsafe { *((dead + 16) as *mut u64) = 1 };
    collect_young(&mut h);
}

#[test]
#[should_panic(expected = "was written after it was freed: word 3")]
fn a_store_into_a_zombie_is_fatal_at_the_next_pass() {
    set_poison(true);
    let own = young(600 * PAGE, false);
    let mut h = host(&[]);
    collect_young(&mut h);
    unsafe { *((own + 24) as *mut u64) = 1 };
    collect_young(&mut h);
}

/// Where nothing can be made inaccessible (wasm) the quarantine is bounded.
/// The limit holds what one round frees, not what two do: the first round
/// stays whole, and the second one drives out runs of the first, never its
/// own. Red without `release_oldest`, and if it gives back the newest.
#[test]
fn a_bounded_quarantine_gives_back_what_was_freed_first() {
    set_poison(true);
    set_quarantine_limit(1500);
    let keep = young(40, false);
    let mut h = host(&[keep]);
    let round = |h: &mut TestHost| {
        let cells = [
            young(200, false),
            young(72, true),
            young(room(10), false),
            young(600 * PAGE, false),
        ];
        collect_young(h);
        cells
    };
    let first = round(&mut h);
    let kept = heap().quarantined_pages;
    assert!(kept <= 1500 && 2 * kept > 1500, "{kept} pages in a round");
    assert_eq!((kind(first[0]), kind(first[2])), (K_QUAR, K_QUAR));
    assert_eq!((word(first[2]), word(first[2] + 9 * PAGE)), (HEADER, WORD));
    let second = round(&mut h);
    assert_ne!(second[2], first[2], "a quarantined run was handed out");
    assert_eq!((kind(first[2]), word(first[2])), (K_FREE, 0));
    assert_eq!((kind(second[0]), kind(second[2])), (K_QUAR, K_QUAR));
    assert_eq!(word(second[3]), HEADER);
    for _ in 0..2 {
        round(&mut h);
    }
    let mapped = committed_bytes();
    let runs: std::collections::HashSet<_> = (0..50).map(|_| round(&mut h)[2]).collect();
    assert!(runs.len() < 50, "a quarantined run was never used again");
    assert_eq!(committed_bytes(), mapped);
    collect_full(&mut h);
    assert_eq!(generation_of(keep), Some(Gen::Old));
    thread_exit();
}

/// The run fills the quarantine to its limit, so the first collection keeps it
/// and the page freed by the second drives it out.
#[test]
#[should_panic(expected = "was written after it was freed: word 700")]
fn a_store_into_quarantined_memory_is_fatal_before_it_is_used_again() {
    set_poison(true);
    set_quarantine_limit(10);
    let run = young(room(10), false);
    let mut h = host(&[]);
    collect_young(&mut h);
    assert_eq!((kind(run), heap().quarantined_pages), (K_QUAR, 10));
    unsafe { *((run + 700 * 8) as *mut u64) = 1 };
    let _ = young(200, false);
    collect_young(&mut h);
}
