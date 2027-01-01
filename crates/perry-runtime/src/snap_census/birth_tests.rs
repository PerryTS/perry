//! Every birth of the page heap reaches the census, with its header address
//! and its size. The census itself is process-wide (page protection, signal
//! handlers), so a test arms a log of its own thread in the runner's place;
//! the hooks (`snap_census::{birth, logs_births}`) are the product's.

use super::Cells;
use crate::arena::sabotage;
use crate::arena::{
    InlineArenaState, arena_alloc, arena_alloc_gc, arena_alloc_gc_longlived,
    arena_alloc_gc_no_collect, arena_alloc_gc_old, arena_alloc_gc_young_owing, arena_alloc_old,
    js_inline_arena_slow_alloc, js_pheap_refill, try_bump_young_object,
};
use crate::gc::{GC_FLAG_ARENA, GC_HEADER_SIZE, GC_TYPE_OBJECT, GC_TYPE_STRING, GcHeader};
use std::cell::RefCell;

struct Log {
    cells: Cells,
    births: Vec<(usize, usize)>,
    /// Births on memory an earlier logged birth held.
    reborn: Vec<usize>,
}

thread_local! {
    static LOG: RefCell<Option<Log>> = const { RefCell::new(None) };
}

/// The armed log's answer for `snap_census::logs_births` (None: not armed).
pub(crate) fn logs_births() -> Option<bool> {
    LOG.with(|l| l.borrow().is_some())
        .then(|| !sabotage::skipping(sabotage::CENSUS_RUN))
}

/// The armed log takes the birth in the runner's place.
pub(crate) fn log(addr: usize, size: usize) -> bool {
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        let Some(log) = l.as_mut() else {
            return false;
        };
        if !sabotage::skipping(sabotage::CENSUS_BIRTH) {
            let seq = log.births.len() as u64 + 1;
            if log.cells.birth(addr, size, 1, seq) {
                log.reborn.push(addr);
            }
            log.births.push((addr, size));
        }
        true
    })
}

/// As `start_census`: the log is on and no run opened before it stays open.
fn arm() {
    // The first cell of the process makes the reservation.
    let first = arena_alloc_gc(8, 8, GC_TYPE_STRING);
    assert!(!first.is_null());
    let (lo, hi) = crate::arena::snap_reservation_bounds();
    assert!(lo < hi, "the reservation exists");
    let cells = unsafe { Cells::new(lo, hi, 18) };
    LOG.with(|l| {
        *l.borrow_mut() = Some(Log {
            cells,
            births: Vec::new(),
            reborn: Vec::new(),
        })
    });
    crate::pheap::retire_all();
}

fn disarm() -> Log {
    LOG.with(|l| l.borrow_mut().take()).expect("armed")
}

unsafe fn string_header(raw: *mut u8, total: usize) {
    unsafe {
        // GC_STORE_AUDIT(POINTER_FREE): type, flags and size contain no heap references.
        raw.cast::<GcHeader>().write(GcHeader {
            obj_type: GC_TYPE_STRING,
            gc_flags: GC_FLAG_ARENA,
            _reserved: 0,
            size: total as u32,
        });
        std::ptr::write_bytes(raw.add(GC_HEADER_SIZE), 0, total - GC_HEADER_SIZE);
    }
}

/// A birth as compiled code places it (`inline_birth::fixed_alloc`): bump the
/// open run, else ask for the next run and try once more, else the runtime.
unsafe fn compiled_birth(total: usize) -> usize {
    let class = crate::pheap::class_of(total);
    let cell = crate::pheap::cell_bytes(class);
    unsafe {
        let state = crate::pheap::class_state(class).cast::<InlineArenaState>();
        let bump = || {
            let at = (*state).offset;
            (at + cell <= (*state).size).then(|| {
                (*state).offset = at + cell;
                (*state).data.add(at)
            })
        };
        let raw = bump()
            .or_else(|| {
                js_pheap_refill(state);
                bump()
            })
            .unwrap_or_else(|| js_inline_arena_slow_alloc(state, total, 8));
        string_header(raw, total);
        raw as usize
    }
}

fn on_a_thread_of_its_own(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            crate::test_support::bootstrap_test_thread();
            let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            test()
        })
        .unwrap()
        .join()
        .expect("census birth test panicked");
}

/// One total that fills its size class and one with slack behind it.
const FULL: usize = 48;
const SLACK: usize = 8 * 21;
const LARGE: usize = 3 * 4096;

/// `(what, header address, size)` of births of every way a cell is handed out.
unsafe fn every_kind_of_birth() -> Vec<(&'static str, usize, usize)> {
    let slack = |total| crate::pheap::cell_bytes(crate::pheap::class_of(total)) - total;
    assert!(slack(FULL) == 0 && slack(SLACK) > 0);
    let mut made = Vec::new();
    let payload = |total: usize| total - GC_HEADER_SIZE;
    let header = |user: *mut u8| user as usize - GC_HEADER_SIZE;
    unsafe {
        for total in [FULL, SLACK] {
            // More than a page of them: runs end and pages change.
            for _ in 0..200 {
                made.push(("small inline", compiled_birth(total), total));
            }
            for _ in 0..200 {
                let p = arena_alloc_gc(payload(total), 8, GC_TYPE_STRING);
                string_header(p.sub(GC_HEADER_SIZE), total);
                made.push(("small runtime", header(p), total));
            }
            let p = arena_alloc_gc_no_collect(payload(total), 8, GC_TYPE_STRING);
            if !p.is_null() {
                made.push(("small without a collection", header(p), total));
            }
            let p = arena_alloc_gc_young_owing(payload(total), 8, GC_TYPE_STRING);
            made.push(("small owing the trigger", header(p), total));
            let image =
                u64::from(GC_TYPE_OBJECT) | u64::from(GC_FLAG_ARENA) << 8 | (total as u64) << 32;
            let p = try_bump_young_object(image);
            if !p.is_null() {
                made.push(("small by header image", header(p), total));
            }
            let p = arena_alloc_gc_old(payload(total), 8, GC_TYPE_STRING);
            made.push(("old", header(p), total));
            let p = arena_alloc_gc_longlived(payload(total), 8, GC_TYPE_STRING);
            made.push(("longlived", header(p), total));
            let raw = arena_alloc(total, 8);
            string_header(raw, total);
            made.push(("raw", raw as usize, total));
            let raw = arena_alloc_old(total, 8);
            string_header(raw, total);
            made.push(("raw old", raw as usize, total));
        }
        let p = arena_alloc_gc(payload(LARGE), 8, GC_TYPE_STRING);
        made.push(("large", header(p), LARGE));
        let p = arena_alloc_gc_old(payload(LARGE), 8, GC_TYPE_STRING);
        made.push(("large old", header(p), LARGE));
    }
    made
}

/// The births the log misses or has with another size, by kind.
fn missed(log: &Log, made: &[(&'static str, usize, usize)]) -> Vec<&'static str> {
    let logged: std::collections::HashSet<(usize, usize)> = log.births.iter().copied().collect();
    let mut missed: Vec<&'static str> = made
        .iter()
        .filter(|&&(_, a, size)| {
            !logged.contains(&(a, size))
                || log.cells.holder(a + size - 8) != Some(a)
                || log.cells.birth_init(a) != Some(1)
        })
        .map(|m| m.0)
        .collect();
    missed.dedup();
    missed
}

#[test]
fn every_birth_is_logged_with_its_header_address_and_size() {
    on_a_thread_of_its_own(|| unsafe {
        arm();
        let made = every_kind_of_birth();
        let log = disarm();
        assert_eq!(missed(&log, &made), Vec::<&str>::new());
        assert_eq!(log.births.len(), made.len(), "one record a birth");
        // The other way round: every cell the heap holds from these births is
        // where the log says a birth lives, and the slack of a cell is nobody's.
        for &(_, a, size) in &made {
            let end = a + size;
            assert_ne!(log.cells.holder(end), Some(a));
        }
    });
}

/// Sabotage: without the hook no birth is logged, with whole runs only the
/// births of compiled code that bump them are missing.
#[test]
fn negative_controls_lose_the_births() {
    on_a_thread_of_its_own(|| unsafe {
        arm();
        let made = {
            let _off = sabotage::Guard::arm(sabotage::CENSUS_BIRTH);
            every_kind_of_birth()
        };
        let lost = missed(&disarm(), &made);
        for kind in ["small inline", "small runtime", "old", "large"] {
            assert!(lost.contains(&kind), "{kind} is seen without the hook");
        }

        arm();
        let made = {
            let _off = sabotage::Guard::arm(sabotage::CENSUS_RUN);
            every_kind_of_birth()
        };
        assert_eq!(missed(&disarm(), &made), ["small inline"]);
    });
}

/// A cell a collection freed is handed out again: the log names the new birth
/// there and retires the old one.
#[test]
fn a_freed_cell_handed_out_again_is_a_new_birth() {
    fn reborn(sabotaged: bool) -> usize {
        let out = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let o = out.clone();
        on_a_thread_of_its_own(move || unsafe {
            const N: usize = 4000;
            arm();
            for _ in 0..N {
                compiled_birth(FULL);
            }
            crate::gc::life_collect_full();
            let first = LOG.with(|l| l.borrow().as_ref().unwrap().births.len());
            let _off = sabotaged.then(|| sabotage::Guard::arm(sabotage::CENSUS_BIRTH));
            let again: Vec<usize> = (0..N).map(|_| compiled_birth(FULL)).collect();
            let log = disarm();
            let old: std::collections::HashSet<usize> =
                log.births[..first].iter().map(|b| b.0).collect();
            let reused: Vec<usize> = again.into_iter().filter(|a| old.contains(a)).collect();
            assert!(reused.len() > N / 4, "the freed cells are used again");
            let new = |a: &&usize| {
                log.reborn.contains(*a)
                    && log
                        .cells
                        .born_by
                        .get(**a as u64)
                        .is_some_and(|(_, seq)| seq > first as u64)
            };
            let seen = reused.iter().filter(new).count();
            if !sabotaged {
                assert_eq!(seen, reused.len());
            }
            o.store(seen, std::sync::atomic::Ordering::Relaxed);
        });
        out.load(std::sync::atomic::Ordering::Relaxed)
    }
    assert!(reborn(false) > 0);
    assert_eq!(reborn(true), 0, "sabotage: the new births are unseen");
}

/// `GC_TYPE_OBJECT` births by descriptor image go through the same hook.
#[test]
fn an_object_birth_is_logged() {
    on_a_thread_of_its_own(|| unsafe {
        arm();
        let obj = crate::object::js_object_alloc(0, 4) as usize - GC_HEADER_SIZE;
        // The header word: the type in the low byte, the size in the high half.
        let word = *(obj as *const u64);
        let log = disarm();
        assert_eq!(word as u8, GC_TYPE_OBJECT);
        assert!(log.births.contains(&(obj, (word >> 32) as usize)));
    });
}
