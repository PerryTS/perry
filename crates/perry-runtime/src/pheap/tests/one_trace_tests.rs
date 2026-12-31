use super::*;

const CELL: usize = 64;
const CELLS: usize = 20_000;

fn window_of(held: usize, cells: usize) -> usize {
    test_rule_on();
    test_set_reads(cells);
    test_set_bytes(held, 0);
    young_window_bytes().unwrap()
}

fn done() {
    test_rule_on();
    thread_exit();
}

/// A heap that keeps every byte: whatever the last windows asked for,
/// one window per doubling, not one per fixed step.
#[test]
fn a_growing_heap_collects_once_per_doubling() {
    let ceiling = crate::gc::gc_trigger_absolute_ceiling_bytes();
    let (mut held, mut windows) = (0usize, 0u32);
    while held < 64 * ceiling {
        held += window_of(held, usize::MAX >> 20);
        windows += 1;
    }
    // One fills the ceiling, then six doublings to 64 ceilings.
    assert_eq!(windows, 7);
    done();
}

/// The phase change: readings of a window that lived wholly ask for a
/// long next one; it is bounded by the data held, or by what the ceiling
/// leaves. The reading of the garbage window ends it (R2).
#[test]
fn a_wrong_guess_costs_at_most_the_data_held() {
    let ceiling = crate::gc::gc_trigger_absolute_ceiling_bytes();
    for held in [0, ceiling / 4, ceiling / 2, ceiling, 8 * ceiling] {
        assert_eq!(
            window_of(held, usize::MAX >> 20),
            held.max(ceiling - held.min(ceiling)),
            "held {held}"
        );
    }
    // The bound never asks for more than the smallest space-time product.
    let cells = 100;
    assert_eq!(
        window_of(8 * ceiling, cells),
        trace3_window_bytes([cells; 2], 8 * ceiling)
    );
    heap().young_reads = [0, usize::MAX >> 20];
    assert_eq!(young_window_bytes(), Some(REGION));
    done();
}

/// `kept` of a window of CELLS cells and one large run (rooted if any
/// cell is), beside old cells and survivors, ended by `kind`: the cell
/// reading and the share.
fn reading(kept: usize, kind: Kind) -> (usize, f64) {
    test_rule_on();
    let old: Vec<usize> = (0..50).map(|_| young(CELL, false)).collect();
    let mut h = host(&old);
    collect_full(&mut h);
    let aged: Vec<usize> = (0..70).map(|_| young(CELL, false)).collect();
    h.roots.extend(&aged);
    collect_young(&mut h);
    let window: Vec<usize> = (0..CELLS).map(|_| young(CELL, false)).collect();
    let large = young(8 * PAGE, false);
    h.roots.extend(&window[..kept]);
    if kept != 0 {
        h.roots.push(large);
    }
    match kind {
        Kind::Young => collect_young(&mut h),
        Kind::Full => collect_full(&mut h),
    }
    let read = (heap().young_reads[0], heap().stay_new[0].unwrap());
    thread_exit();
    read
}

#[test]
fn a_full_records_the_readings_of_a_young() {
    assert_eq!(reading(0, Kind::Full), (0, 0.0), "an all-garbage window");
    let (cells, share) = reading(CELLS, Kind::Full);
    assert_eq!(cells, CELLS + 1, "an all-kept window");
    assert!((0.9..=1.0).contains(&share), "{share}");
    for kept in [0, 1, CELLS / 3, CELLS] {
        assert_eq!(
            reading(kept, Kind::Full),
            reading(kept, Kind::Young),
            "kept {kept}"
        );
    }
}

/// What is expected to stay: the last survivors and the surviving share
/// of the window, times the share that survives again; the smaller of two
/// readings each.
#[test]
fn the_expected_bytes_follow_the_readings() {
    test_rule_on();
    test_set_bytes(0, 1000);
    test_set_young_bytes(4000);
    assert_eq!(
        expected_old_bytes(),
        Some(1000),
        "no reading: survivors only"
    );
    heap().stay_new = [Some(0.5), None];
    assert_eq!(expected_old_bytes(), Some(3000));
    heap().stay_new = [Some(1.0), Some(0.25)];
    heap().stay_again = [Some(0.5), Some(1.0)];
    assert_eq!(expected_old_bytes(), Some(1000));
    heap().young_rule = YoungRule::Inherited;
    assert_eq!(expected_old_bytes(), None);
    test_set_young_bytes(0);
    done();
}
