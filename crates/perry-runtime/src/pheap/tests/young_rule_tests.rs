use super::*;

const MB: usize = 1 << 20;

fn rule_on() {
    heap().read_env();
    heap().young_rule = YoungRule::Trace;
}
fn feed(cells: usize) {
    heap().young_reads = [cells, heap().young_reads[0]];
}
fn window() -> usize {
    young_window_bytes().unwrap()
}

#[test]
fn r1_window_pages_are_the_cells_the_collection_traced() {
    // Old generation large enough not to bound; both readings equal.
    assert_eq!(trace_window_bytes([1000, 1000], 1 << 40), 1000 * PAGE);
    assert_eq!(trace_window_bytes([27_000, 27_000], 1 << 40), 27_000 * PAGE);
    rule_on();
    heap().old_bytes = 1 << 40;
    feed(3000);
    feed(3000);
    assert_eq!(window(), 3000 * PAGE);
    heap().old_bytes = 0;
    thread_exit();
}

#[test]
fn r2_the_smaller_of_the_last_two_readings_counts() {
    rule_on();
    heap().old_bytes = 1 << 40;
    feed(2000);
    // One reading only: the one before it is "nothing traced".
    assert_eq!(window(), REGION);
    feed(2000);
    assert_eq!(window(), 2000 * PAGE);
    // One burst does not set the window ...
    feed(47_000);
    assert_eq!(window(), 2000 * PAGE);
    // ... and the reading after it does not either.
    feed(1500);
    assert_eq!(window(), 1500 * PAGE);
    // Two large readings in a row do.
    feed(40_000);
    feed(30_000);
    assert_eq!(window(), 30_000 * PAGE);
    assert_eq!(young_reads(), [30_000, 40_000]);
    heap().old_bytes = 0;
    thread_exit();
    assert_eq!(young_reads(), [0, 0]);
}

#[test]
fn r3_never_below_one_region() {
    assert_eq!(trace_window_bytes([0, 0], 0), REGION);
    assert_eq!(trace_window_bytes([0, 0], 1 << 40), REGION);
    assert_eq!(trace_window_bytes([5, 9], 1 << 40), REGION);
    assert_eq!(
        trace_window_bytes([REGION / PAGE, REGION / PAGE], 1 << 40),
        REGION
    );
    assert_eq!(
        trace_window_bytes([REGION / PAGE + 1, REGION / PAGE + 7], 1 << 40),
        REGION + PAGE
    );
    // Nothing promoted yet: one region, whatever was traced.
    assert_eq!(trace_window_bytes([50_000, 50_000], 0), REGION);
    assert_eq!(trace_window_bytes([50_000, 50_000], REGION - 8), REGION);
}

#[test]
fn r3_never_above_the_old_generation() {
    assert_eq!(trace_window_bytes([50_000, 50_000], 3 * MB), 3 * MB);
    assert_eq!(
        trace_window_bytes([50_000, 60_000], 25 * MB + 40),
        25 * MB + 40
    );
    assert_eq!(
        trace_window_bytes([usize::MAX, usize::MAX], 64 * MB),
        64 * MB
    );
    // The window grows as the old generation grows and follows it down after a full collection.
    rule_on();
    feed(50_000);
    feed(50_000);
    for old in [0, MB, 2 * MB, 5 * MB, 80 * MB, 195 * MB, 400 * MB, 6 * MB] {
        heap().old_bytes = old;
        let w = window();
        assert_eq!(w, (50_000 * PAGE).min(old).max(REGION));
        assert!(w <= old.max(REGION));
    }
    heap().old_bytes = 0;
    thread_exit();
}

#[test]
fn a_young_collection_records_the_cells_born_in_its_window() {
    rule_on();
    let (a, b, _dead) = (young(40, false), young(40, false), young(40, false));
    let big = young(3 * PAGE, false);
    let mut h = host(&[a, b, big]);
    collect_young(&mut h);
    // Two small cells and one large run (one cell, whatever its pages).
    assert_eq!(young_reads(), [3, 0]);
    let c = young(40, false);
    h.roots = vec![a, c];
    collect_young(&mut h);
    // `a` was a survivor (promoted now): only `c` was born in this window.
    assert_eq!(young_reads(), [1, 3]);
    assert_eq!(window(), REGION);
    h.roots.clear();
    collect_young(&mut h);
    assert_eq!(young_reads(), [0, 1]);
    collect_full(&mut h);
    // A full collection takes no reading.
    assert_eq!(young_reads(), [0, 1]);
    thread_exit();
}

#[test]
fn the_env_word_values_keep_the_other_rules() {
    heap().read_env();
    heap().young_rule = YoungRule::Inherited;
    assert_eq!(young_window_bytes(), None);
    heap().young_rule = YoungRule::Regions(4);
    heap().young_reads = [100_000, 100_000];
    heap().old_bytes = 1 << 40;
    assert_eq!(young_window_bytes(), Some(4 * REGION));
    heap().old_bytes = 0;
    thread_exit();
}
