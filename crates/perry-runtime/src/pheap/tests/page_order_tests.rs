use super::*;

/// The free pages of an empty region.
const WHOLE: usize = PAGES - 1;
const HELD: usize = 48;
const PASSING: usize = 64;
/// One window: 10,000 cells of the held class, one in `KEEP_ONE_IN` of them
/// kept, between 24,000 cells of a class that keeps nothing.
const HELD_BIRTHS: usize = 10_000;
const PASSING_BIRTHS: usize = 24_000;
const KEEP_ONE_IN: usize = 40;
const WINDOW: usize = HELD_BIRTHS * HELD + PASSING_BIRTHS * PASSING;

fn window(h: &mut TestHost) {
    let mut passing = 0;
    for i in 0..HELD_BIRTHS {
        let c = young(HELD, false);
        if i % KEEP_ONE_IN == 0 {
            h.roots.push(c);
        }
        while passing * HELD_BIRTHS < (i + 1) * PASSING_BIRTHS {
            young(PASSING, false);
            passing += 1;
        }
    }
}

/// The regions mapped after 10 and after 45 windows of the same program, and
/// the bytes it promoted in between.
fn mapped_over_a_steady_state(order: Option<bool>) -> (usize, usize, usize) {
    let mut h = host(&[]);
    set_verify(false);
    set_gaps_first(order);
    let mut early = (0, 0);
    for n in 0..45 {
        if n == 10 {
            early = (committed_bytes(), old_bytes());
        }
        window(&mut h);
        collect_young(&mut h);
        return_surplus(WINDOW);
    }
    let promoted = old_bytes() - early.1;
    let out = (early.0 / REGION, committed_bytes() / REGION, promoted);
    check_now(&mut h);
    set_gaps_first(None);
    thread_exit();
    out
}

/// A window keeps few of its cells. The heap maps no region for the pages
/// they scatter over: what is mapped stays flat for 35 windows. The control
/// takes free pages first and maps one region after the other.
#[test]
fn a_steady_state_maps_nothing_more() {
    let (early, late, promoted) = mapped_over_a_steady_state(None);
    assert!(promoted > 0 && promoted < REGION, "{promoted} promoted");
    assert_eq!(late, early, "regions mapped, {promoted} bytes promoted");
    let (early, late, _) = mapped_over_a_steady_state(Some(false));
    assert!(
        late >= early + 5,
        "the control: {early} then {late} regions"
    );
}

/// Cells of a dense heap die at scattered places. Births go there only while
/// the free pages do not hold the next window; pages of a returned region
/// are not counted as free.
#[test]
fn gaps_are_filled_only_when_the_free_pages_do_not_hold_the_window() {
    let mut h = host(&[]);
    for _ in 0..60_000 {
        h.roots.push(young(HELD, false));
    }
    collect_young(&mut h);
    collect_young(&mut h);
    let mut i = 0;
    h.roots.retain(|_| {
        i += 1;
        i % 50 != 0
    });
    collect_full(&mut h);
    let used: HashSet<usize> = h.roots.iter().map(|c| Page::of(*c).0).collect();
    let in_gap = |c: usize| used.contains(&Page::of(c).0);
    // Nothing is known about the next window: gaps.
    assert!(in_gap(young(HELD, false)));

    let free = heap().resident_free();
    assert!(free > 0 && free < WHOLE, "{free} free pages");
    collect_young(&mut h);
    let free = heap().resident_free();
    return_surplus(free * PAGE);
    assert!(!in_gap(young(HELD, false)), "the window fits");
    collect_young(&mut h);
    return_surplus(free * PAGE + 1);
    assert!(in_gap(young(HELD, false)), "the window does not fit");

    // Three regions of garbage: the regions a small window does not reach go
    // back to the system, and a large window does not fit into the rest.
    for _ in 0..3 * REGION / PASSING {
        young(PASSING, false);
    }
    collect_young(&mut h);
    return_surplus(4 * REGION);
    let all = heap().resident_free();
    // No window took a page since: the limit alone is the reach.
    collect_young(&mut h);
    return_surplus(PAGE);
    let rest = heap().resident_free();
    if os::RETURNS {
        assert!(rest + WHOLE <= all, "{rest} of {all} stay");
        assert!(!in_gap(young(HELD, false)));
        collect_young(&mut h);
        heap().order_pages(Some(all * PAGE));
        assert!(
            in_gap(young(HELD, false)),
            "returned pages are not resident"
        );
    }
    thread_exit();
}
