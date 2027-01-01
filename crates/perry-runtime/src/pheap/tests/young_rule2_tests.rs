use super::*;

fn rule_on(r: YoungRule) {
    heap().read_env();
    heap().young_rule = r;
}
fn feed(cells: usize) {
    heap().young_reads = [cells, heap().young_reads[0]];
}
fn window() -> usize {
    young_window_bytes().unwrap()
}
fn done() {
    heap().old_bytes = 0;
    heap().outcome.new_live_bytes = 0;
    thread_exit();
}

#[test]
fn trace2_has_no_upper_bound_and_keeps_r1_r2_and_the_region() {
    assert_eq!(trace2_window_bytes([48_000, 96_000]), 48_000 * PAGE);
    assert_eq!(trace2_window_bytes([0, 96_000]), REGION);
    assert_eq!(trace2_window_bytes([100, 100]), REGION);
    rule_on(YoungRule::Trace2);
    // No old data at all: build 24's rule holds one region here, this one follows the cells.
    heap().old_bytes = 0;
    feed(3000);
    assert_eq!(window(), REGION);
    feed(3000);
    assert_eq!(window(), 3000 * PAGE);
    heap().young_rule = YoungRule::Trace;
    assert_eq!(window(), REGION);
    heap().young_rule = YoungRule::Trace2;
    // One burst does not set the window; two large readings do, whatever the heap holds.
    feed(47_000);
    assert_eq!(window(), 3000 * PAGE);
    feed(40_000);
    assert_eq!(window(), 40_000 * PAGE);
    done();
}

#[test]
fn trace3_is_the_root_of_cells_times_pages_held() {
    // 10_000 cells, 40_000 pages held: 20_000 pages.
    assert_eq!(
        trace3_window_bytes([10_000, 10_000], 40_000 * PAGE),
        20_000 * PAGE
    );
    // The smaller reading counts.
    assert_eq!(
        trace3_window_bytes([90_000, 10_000], 40_000 * PAGE),
        20_000 * PAGE
    );
    // Between "window = data held" and "window = what the cells ask" when the cells ask for more.
    let w = trace3_window_bytes([48_000, 48_000], 3000 * PAGE);
    assert!(w > 3000 * PAGE && w < 48_000 * PAGE);
    assert_eq!(w, 12_000 * PAGE);
    // Never below one region.
    assert_eq!(trace3_window_bytes([0, 0], 1 << 30), REGION);
    assert_eq!(trace3_window_bytes([10, 10], 100 * PAGE), REGION);
}

#[test]
fn trace3_counts_data_held_as_at_least_one_region() {
    let region_pages = REGION / PAGE;
    // Nothing held: one region of data is assumed (2048 cells x 512 pages = 1024^2).
    assert_eq!(region_pages, 512);
    assert_eq!(trace3_window_bytes([2048, 2048], 0), 1024 * PAGE);
    assert_eq!(trace3_window_bytes([2048, 2048], REGION), 1024 * PAGE);
    assert_eq!(trace3_window_bytes([2048, 2048], 4 * REGION), 2048 * PAGE);
}

#[test]
fn trace3_reads_old_bytes_and_the_survivor_bytes_of_the_last_collection() {
    rule_on(YoungRule::Trace3);
    feed(10_000);
    feed(10_000);
    heap().old_bytes = 30_000 * PAGE;
    heap().outcome.new_live_bytes = 10_000 * PAGE;
    assert_eq!(window(), 20_000 * PAGE);
    // The data held shrinks (a full collection recounts old bytes): so does the window.
    heap().old_bytes = 0;
    assert_eq!(window(), 10_000 * PAGE);
    // One burst does not move it (R2).
    feed(1_000_000);
    assert_eq!(window(), 10_000 * PAGE);
    feed(0);
    assert_eq!(window(), REGION);
    done();
}

#[test]
fn the_words_select_the_rules_and_the_default_is_unchanged() {
    heap().read_env();
    heap().young_reads = [100_000, 100_000];
    heap().old_bytes = 4 * REGION;
    heap().outcome.new_live_bytes = 0;
    heap().young_rule = YoungRule::Trace;
    assert_eq!(young_window_bytes(), Some(4 * REGION));
    heap().young_rule = YoungRule::Trace2;
    assert_eq!(young_window_bytes(), Some(100_000 * PAGE));
    heap().young_rule = YoungRule::Trace3;
    assert_eq!(
        young_window_bytes(),
        Some(trace3_window_bytes([100_000, 100_000], 4 * REGION))
    );
    heap().young_rule = YoungRule::Regions(4);
    assert_eq!(young_window_bytes(), Some(4 * REGION));
    heap().young_rule = YoungRule::Inherited;
    assert_eq!(young_window_bytes(), None);
    heap().young_reads = [0; 2];
    done();
}
