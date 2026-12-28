//! Registry re-entry: caller code runs with no registry lock held.

use super::*;

/// Tight `with_handle` / `with_handle_mut` loops, ns per call. Run with
/// `cargo test --release -p perry-ffi handle_access_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn handle_access_cost() {
    const N: u64 = 20_000_000;
    let h = register_handle(7u64);
    for round in 0..3 {
        let start = Instant::now();
        let mut sum = 0u64;
        for _ in 0..N {
            sum = sum.wrapping_add(with_handle(std::hint::black_box(h), |v: &u64| *v).unwrap());
        }
        let shared = start.elapsed().as_nanos() as f64 / N as f64;
        let start = Instant::now();
        for _ in 0..N {
            with_handle_mut(std::hint::black_box(h), |v: &mut u64| {
                *v = v.wrapping_add(1)
            });
        }
        let exclusive = start.elapsed().as_nanos() as f64 / N as f64;
        println!(
            "ACCESS round={round} with_handle={shared:.2}ns with_handle_mut={exclusive:.2}ns sum={sum}"
        );
    }
    assert!(drop_handle(h));
}

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc;
use std::time::Duration;

/// Run `body` on its own thread; a deadlock fails the test instead of hanging.
fn within_deadline(body: impl FnOnce() + Send + 'static) {
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        body();
        let _ = done.send(());
    });
    finished
        .recv_timeout(Duration::from_secs(60))
        .expect("registry re-entry deadlocked or panicked");
}

/// `HANDLES`' shard for `id`, as dashmap 6 picks it for a default map
/// (`(available_parallelism * 4).next_power_of_two()` shards, high bits).
fn shard_of(id: Handle) -> usize {
    let shards =
        (std::thread::available_parallelism().map_or(1, usize::from) * 4).next_power_of_two();
    let shift = usize::BITS - shards.trailing_zeros();
    (HANDLES.hash_usize(&id) << 7) >> shift
}

/// Register handles until one lands on `outer`'s shard, the case that
/// deadlocked while `with_handle` held the shard lock. Returns the ids
/// registered; the last one shares the shard.
fn register_until_same_shard(outer: Handle) -> Vec<Handle> {
    let shard = shard_of(outer);
    let mut ids = Vec::new();
    loop {
        let id = register_handle(ids.len() as u64);
        ids.push(id);
        if shard_of(id) == shard {
            return ids;
        }
        assert!(ids.len() < 100_000, "no id hashed to the outer shard");
    }
}

#[test]
fn register_inside_with_handle_on_the_same_shard() {
    within_deadline(|| {
        let outer = register_handle(String::from("outer"));
        let inner = with_handle(outer, |value: &String| {
            let ids = register_until_same_shard(outer);
            let last = *ids.last().unwrap();
            // Look up and borrow the same-shard handle inside the closure too.
            assert_eq!(with_handle(last, |v: &u64| *v), Some(ids.len() as u64 - 1));
            assert_eq!(
                with_handle_mut(last, |v: &mut u64| *v + 1),
                Some(ids.len() as u64)
            );
            for id in &ids {
                assert!(drop_handle(*id));
            }
            value.clone()
        });
        assert_eq!(inner.as_deref(), Some("outer"));
        assert!(drop_handle(outer));
    });
}

#[test]
fn register_inside_with_handle_mut_on_the_same_shard() {
    within_deadline(|| {
        let outer = register_handle(Vec::<Handle>::new());
        let count = with_handle_mut(outer, |held: &mut Vec<Handle>| {
            *held = register_until_same_shard(outer);
            let last = *held.last().unwrap();
            assert!(
                take_handle::<u64>(last).is_some(),
                "a same-shard take completes"
            );
            held.pop();
            held.len()
        })
        .unwrap();
        let held = take_handle::<Vec<Handle>>(outer).unwrap();
        assert_eq!(held.len(), count);
        for id in held {
            assert!(drop_handle(id));
        }
    });
}

#[test]
fn nested_borrows_of_the_same_handle() {
    within_deadline(|| {
        let h = register_handle(5u32);
        // Shared in shared runs.
        assert_eq!(
            with_handle(h, |a: &u32| with_handle(h, |b: &u32| a + b)),
            Some(Some(10))
        );
        // Exclusive under shared, and anything under exclusive, is refused.
        assert_eq!(
            with_handle(h, |_: &u32| with_handle_mut(h, |b: &mut u32| *b)),
            Some(None)
        );
        assert_eq!(
            with_handle_mut(h, |_: &mut u32| with_handle(h, |b: &u32| *b)),
            Some(None)
        );
        assert_eq!(
            with_handle_mut(h, |_: &mut u32| with_handle_mut(h, |b: &mut u32| *b)),
            Some(None)
        );
        // Refusals leave no borrow behind.
        assert_eq!(
            with_handle_mut(h, |v: &mut u32| {
                *v += 1;
                *v
            }),
            Some(6)
        );
        assert_eq!(take_handle::<u32>(h), Some(6));
    });
}

struct CountsDrops(Arc<AtomicUsize>, u32);
impl Drop for CountsDrops {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn take_inside_its_own_closure_is_refused() {
    within_deadline(|| {
        let drops = Arc::new(AtomicUsize::new(0));
        let h = register_handle(CountsDrops(drops.clone(), 9));
        let taken = with_handle(h, |_: &CountsDrops| take_handle::<CountsDrops>(h).is_some());
        assert_eq!(taken, Some(false));
        let taken = with_handle_mut(h, |_: &mut CountsDrops| {
            take_handle::<CountsDrops>(h).is_some()
        });
        assert_eq!(taken, Some(false));
        assert!(
            handle_exists(h),
            "a refused take leaves the handle registered"
        );
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert_eq!(take_handle::<CountsDrops>(h).map(|v| v.1), Some(9));
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn drop_inside_its_own_closure_defers_to_the_closure_end() {
    within_deadline(|| {
        let drops = Arc::new(AtomicUsize::new(0));
        let h = register_handle(CountsDrops(drops.clone(), 3));
        let seen = with_handle(h, |value: &CountsDrops| {
            assert!(drop_handle(h));
            assert!(!handle_exists(h), "the handle goes at once");
            assert!(with_handle(h, |_: &CountsDrops| ()).is_none());
            assert!(!drop_handle(h), "a second drop finds nothing");
            // The payload outlives the removal until this closure returns.
            assert_eq!(drops.load(Ordering::SeqCst), 0);
            with_handle(h, |_: &CountsDrops| ());
            value.1
        });
        assert_eq!(seen, Some(3));
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "dropped when the closure returned"
        );

        // Same under an exclusive borrow, nested one level deeper.
        let h = register_handle(CountsDrops(drops.clone(), 4));
        let seen = with_handle_mut(h, |value: &mut CountsDrops| {
            value.1 += 1;
            assert!(drop_handle(h));
            assert_eq!(drops.load(Ordering::SeqCst), 1);
            value.1
        });
        assert_eq!(seen, Some(5));
        assert_eq!(drops.load(Ordering::SeqCst), 2);
    });
}

/// A payload holding a NaN-boxed JavaScript value its root scanner traces.
struct HoldsJs(u64);

#[test]
fn a_payload_dropped_in_its_own_closure_stays_a_root_until_the_closure_ends() {
    within_deadline(|| {
        const JS_VALUE: u64 = 0x7ffd_0000_0000_1234;
        let h = register_handle(HoldsJs(JS_VALUE));
        let read = with_handle(h, |value: &HoldsJs| {
            assert!(drop_handle(h));
            // A collection inside the closure: its root scan must still trace
            // the value the closure goes on to read.
            let mut traced = Vec::new();
            iter_handles_of::<HoldsJs, _>(|payload| traced.push(payload.0));
            assert_eq!(traced, [JS_VALUE], "the dropped payload left the roots");
            value.0
        });
        assert_eq!(read, Some(JS_VALUE));
        let mut traced = 0;
        iter_handles_of::<HoldsJs, _>(|_| traced += 1);
        iter_handles_of_mut::<HoldsJs, _>(|_| traced += 1);
        assert_eq!(traced, 0, "the payload leaves the roots with the closure");
    });
}

#[test]
fn take_from_another_thread_waits_for_the_borrow() {
    within_deadline(|| {
        let h = register_handle(11u64);
        let (entered, wait_entered) = mpsc::channel();
        let borrower = std::thread::spawn(move || {
            with_handle_mut(h, |v: &mut u64| {
                entered.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(50));
                *v += 1;
            })
        });
        wait_entered.recv().unwrap();
        assert_eq!(
            take_handle::<u64>(h),
            Some(12),
            "the take saw the finished borrow"
        );
        assert_eq!(borrower.join().unwrap(), Some(()));
    });
}

struct Scanned(u64);

#[test]
fn shared_scan_inside_a_shared_borrow_visits_it() {
    within_deadline(|| {
        let h = register_handle(Scanned(1));
        let visited = with_handle(h, |_: &Scanned| {
            let mut visited = 0;
            iter_handles_of::<Scanned, _>(|v| visited += v.0);
            visited
        });
        assert_eq!(visited, Some(1));
        // Outside any borrow every scan visits it.
        iter_handles_of_mut::<Scanned, _>(|v| v.0 += 1);
        iter_handle_entries_of_mut::<Scanned, _>(|id, v| v.0 += (id == h) as u64);
        assert_eq!(take_handle::<Scanned>(h).map(|v| v.0), Some(3));
    });
}

const ABORT_CHILD: &str = "PERRY_FFI_SCAN_ABORT_CHILD";

/// Child half of [`a_scan_that_would_alias_a_borrow_aborts`]: performs the
/// scan its environment names, which must abort.
#[test]
#[ignore]
fn scan_alias_child() {
    let Ok(case) = std::env::var(ABORT_CHILD) else {
        return;
    };
    let h = register_handle(Scanned(1));
    match case.as_str() {
        "mut-in-shared" => {
            with_handle(h, |_: &Scanned| iter_handles_of_mut::<Scanned, _>(|_| ()));
        }
        "mut-in-mut" => {
            with_handle_mut(h, |_: &mut Scanned| {
                iter_handle_entries_of_mut::<Scanned, _>(|_, _| ())
            });
        }
        "shared-in-mut" => {
            with_handle_mut(h, |_: &mut Scanned| iter_handles_of::<Scanned, _>(|_| ()));
        }
        other => panic!("unknown case {other}"),
    }
    println!("NO ABORT");
}

/// A GC scan that would alias a live borrow of the same payload on this
/// thread aborts the process with a named message, in release builds too.
#[test]
fn a_scan_that_would_alias_a_borrow_aborts() {
    for case in ["mut-in-shared", "mut-in-mut", "shared-in-mut"] {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "handle::reentry_tests::scan_alias_child",
                "--nocapture",
            ])
            .env(ABORT_CHILD, case)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{case}: the scan must abort");
        assert!(
            stderr.contains("PERRY_FFI_SCAN_IN_BORROW"),
            "{case}: named abort message missing: {stderr}"
        );
        assert!(!String::from_utf8_lossy(&out.stdout).contains("NO ABORT"));
    }
}

/// Threads borrow shared and per-thread handles while registering, borrowing
/// and dropping others (some on the same shard) inside the closures.
#[test]
fn reentrant_access_under_threads() {
    within_deadline(|| {
        let shared = register_handle(AtomicUsize::new(0));
        let threads: Vec<_> = (0..8)
            .map(|t| {
                std::thread::spawn(move || {
                    for i in 0..2_000u64 {
                        let own = register_handle(i);
                        with_handle(shared, |hits: &AtomicUsize| {
                            hits.fetch_add(1, Ordering::Relaxed);
                            with_handle_mut(own, |v: &mut u64| {
                                let inner = register_handle(*v + t);
                                assert_eq!(with_handle(inner, |x: &u64| *x), Some(i + t));
                                with_handle(shared, |_: &AtomicUsize| ());
                                if i % 2 == 0 {
                                    assert_eq!(take_handle::<u64>(inner), Some(i + t));
                                } else {
                                    assert!(drop_handle(inner));
                                }
                                *v += 1;
                            });
                        });
                        if i % 3 == 0 {
                            with_handle(own, |_: &u64| assert!(drop_handle(own)));
                        } else {
                            assert_eq!(take_handle::<u64>(own), Some(i + 1));
                        }
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(
            take_handle::<AtomicUsize>(shared).map(|hits| hits.into_inner()),
            Some(8 * 2_000)
        );
    });
}

/// Borrow `handles[depth..]` nested, one closure inside the next, and run
/// `innermost` at the bottom.
fn nest(handles: &[Handle], innermost: &mut dyn FnMut()) {
    match handles.split_first() {
        None => innermost(),
        Some((&first, rest)) => {
            if first % 2 == 0 {
                with_handle(first, |_: &u64| nest(rest, innermost)).unwrap();
            } else {
                with_handle_mut(first, |_: &mut u64| nest(rest, innermost)).unwrap();
            }
        }
    }
}

/// The same-thread rules hold at depth 100, far past the inline borrow
/// records: a conflicting borrow of the outermost handle is refused rather
/// than waiting on itself.
#[test]
fn conflicting_borrow_at_depth_100_is_refused() {
    within_deadline(|| {
        let drops = Arc::new(AtomicUsize::new(0));
        let victim = register_handle(CountsDrops(drops.clone(), 1));
        let handles: Vec<Handle> = (0..99).map(|i| register_handle(i as u64)).collect();
        with_handle(victim, |_: &CountsDrops| {
            nest(&handles, &mut || {
                assert!(with_handle_mut(victim, |_: &mut CountsDrops| ()).is_none());
                assert_eq!(with_handle(victim, |v: &CountsDrops| v.1), Some(1));
                assert!(take_handle::<CountsDrops>(victim).is_none());
                for &h in &handles {
                    assert!(
                        with_handle_mut(h, |_: &mut u64| ()).is_none(),
                        "depth record of {h}"
                    );
                    if h % 2 == 1 {
                        assert!(
                            with_handle(h, |_: &u64| ()).is_none(),
                            "exclusive record of {h}"
                        );
                    }
                    assert!(take_handle::<u64>(h).is_none());
                }
                // A drop deep inside defers to the outermost closure.
                assert!(drop_handle(victim));
                assert_eq!(drops.load(Ordering::SeqCst), 0);
            });
            assert_eq!(drops.load(Ordering::SeqCst), 0);
        });
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        // Every record was popped: the handles are free again.
        for h in handles {
            assert!(with_handle_mut(h, |_: &mut u64| ()).is_some());
            assert!(drop_handle(h));
        }
    });
}
