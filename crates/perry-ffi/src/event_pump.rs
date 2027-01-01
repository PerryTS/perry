//! Event-pump surface — wakes the main thread when a tokio worker
//! (or other background thread) has produced an event that user
//! callbacks need to fire on.
//!
//! # Why
//!
//! Wrappers that expose `.on('event', cb)` semantics — `ws`, `http`,
//! `net`, `fastify` request/reply, `events.EventEmitter` (already
//! ported but in-process so no notify needed) — produce events on
//! tokio worker threads but must invoke user callbacks on the main
//! thread (perry-runtime's GC, NaN-boxing tag visibility, and
//! single-threaded JS semantics all assume main-thread callback
//! execution).
//!
//! The flow:
//!
//! ```text
//! tokio worker:        main thread:
//!   receive event        wait_for_event() →
//!   push onto queue          (woken by notify)
//!   notify_main_thread() → process_pending() drains queue
//!                          → JsClosure::call0/1/N for each listener
//! ```
//!
//! Wrappers manage their own per-module pending-events queue
//! (`Mutex<Vec<MyEvent>>` typical). At initialization they pass their
//! `process_pending` and `has_active` callbacks to
//! [`register_aux_event_pump`]. The runtime invokes those callbacks through
//! its registry, so neither codegen nor stdlib hard-references extension
//! symbols. The queue's producer side calls [`notify_main_thread`] after
//! pushing so the main loop wakes promptly instead of waiting on the
//! heartbeat cap.

#[cfg(any(not(test), feature = "runtime-link"))]
use std::sync::Once;

unsafe extern "C" {
    /// Wake the main thread from `js_wait_for_event`.
    ///
    /// Safe to call from any thread, including the main thread
    /// itself. Multiple notifies between consumer waits collapse to
    /// one wake — the main-loop tick drains every queue each pass
    /// regardless.
    fn js_notify_main_thread();
    #[cfg(any(not(test), feature = "runtime-link"))]
    fn js_register_aux_tick_begin(f: extern "C" fn());
    fn js_register_aux_pump(f: extern "C" fn() -> i32);
    fn js_register_agent_aux_pump(f: extern "C" fn() -> i32);
    fn js_register_aux_has_active(f: extern "C" fn() -> i32);
}

#[cfg(any(not(test), feature = "runtime-link"))]
static HANDLE_TICK_HOOK_REGISTRATION: Once = Once::new();

/// Install handle recycling before the registry can allocate its first id.
/// The runtime registration is itself idempotent, while `Once` keeps the hot
/// allocation path to a single atomic check after initialization.
pub(crate) fn ensure_handle_tick_hook_registered() {
    // Standalone perry-ffi unit tests do not link the runtime symbol. Product
    // binaries always resolve it when the compiler links libperry_runtime.
    #[cfg(any(not(test), feature = "runtime-link"))]
    HANDLE_TICK_HOOK_REGISTRATION.call_once(|| unsafe {
        js_register_aux_tick_begin(drain_handle_quarantine_at_tick_begin);
    });
}

/// Register an extension event pump and activity probe with the runtime.
/// Registration is idempotent for each function pointer.
pub fn register_aux_event_pump(pump: extern "C" fn() -> i32, has_active: extern "C" fn() -> i32) {
    ensure_handle_tick_hook_registered();
    unsafe {
        js_register_aux_pump(pump);
        js_register_aux_has_active(has_active);
    }
}

/// Like [`register_aux_event_pump`], for a pump whose queue is keyed by
/// [`crate::agent_post::current_agent`]: it drains only the calling agent's
/// events, so a `worker_threads` worker's loop runs it too.
pub fn register_agent_event_pump(pump: extern "C" fn() -> i32, has_active: extern "C" fn() -> i32) {
    ensure_handle_tick_hook_registered();
    unsafe {
        js_register_agent_aux_pump(pump);
        js_register_aux_has_active(has_active);
    }
}

#[cfg(any(not(test), feature = "runtime-link"))]
extern "C" fn drain_handle_quarantine_at_tick_begin() {
    crate::handle::drain_quarantined_handles();
}

/// Wake the main thread so it picks up a pending event the calling
/// (worker) thread just pushed onto its wrapper's queue.
///
/// ```ignore
/// // Inside a tokio worker that received a websocket message:
/// MY_PENDING_EVENTS.lock().unwrap().push(event);
/// perry_ffi::notify_main_thread();
/// ```
pub fn notify_main_thread() {
    // SAFETY: the runtime entry is `extern "C"` and takes no args;
    // it can be called from any thread.
    unsafe { js_notify_main_thread() };
}

#[cfg(all(test, feature = "runtime-link"))]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};

    unsafe extern "C" {
        fn js_run_stdlib_pump();
    }

    static LIFECYCLE_PHASE: AtomicUsize = AtomicUsize::new(0);
    static CALLBACK_HANDLE: AtomicI64 = AtomicI64::new(0);
    static NESTED_HANDLE: AtomicI64 = AtomicI64::new(0);
    static CALLBACK_DROPPED: AtomicBool = AtomicBool::new(false);

    extern "C" fn lifecycle_probe() -> i32 {
        // Record observations, then assert outside the C callback boundary.
        match LIFECYCLE_PHASE.fetch_add(1, Ordering::SeqCst) {
            0 => {
                let handle = crate::register_handle(30_u64);
                CALLBACK_HANDLE.store(handle, Ordering::SeqCst);
                CALLBACK_DROPPED.store(crate::drop_handle(handle), Ordering::SeqCst);
                // A callback re-entering the real runtime pump remains in
                // the same outer tick, so its newly retired id stays parked.
                unsafe { js_run_stdlib_pump() };
            }
            1 => {
                NESTED_HANDLE.store(crate::register_handle(40_u64), Ordering::SeqCst);
            }
            _ => {}
        }
        0
    }

    extern "C" fn lifecycle_idle() -> i32 {
        0
    }

    /// Runs the test `name` again in a process of its own, which has no id, hook or pump of
    /// another test. True: this is that process.
    fn alone(name: &str) -> bool {
        const CHILD: &str = "PERRY_TEST_OUTER_TICK_LIFECYCLE_CHILD";
        if std::env::var_os(CHILD).as_deref() == Some(std::ffi::OsStr::new("1")) {
            return true;
        }
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("event_pump::tests::{name}")])
            .env(CHILD, "1")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        let mut timed_out = false;
        while child.try_wait().unwrap().is_none() {
            if std::time::Instant::now() >= deadline {
                timed_out = true;
                let _ = child.kill();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let output = child.wait_with_output().unwrap();
        assert!(
            !timed_out && output.status.success(),
            "{name}: timed_out={timed_out}, status={}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        false
    }

    /// The premise of these tests: no traced word names a retired id. The collector reads
    /// every word of the stack, and a small number there is an id. So a test keeps its ids
    /// in a box, handles them in frames that have ended ([`apart`]) before a collection, and
    /// gets ids that are no small numbers. They are taken from the pool itself: taking them
    /// through an entry under test would install the hook the test is about.
    fn skip_small_ids() {
        use crate::{NativeRegistrationKind::Reserved, NativeRegistryDomain};
        let (pool, domain) = (
            crate::handle::shared_handle_id_pool(),
            NativeRegistryDomain::new().unwrap(),
        );
        for _ in 0..1 << 16 {
            assert!(pool.publish(pool.begin_registration_in_domain(domain, Reserved).unwrap()));
        }
    }

    /// The state stays behind a pointer the optimizer knows nothing of. Without that it
    /// passes a boxed id by value, and the caller keeps it in a register of its own.
    #[inline(never)]
    fn apart<T>(state: &mut T, step: impl FnOnce(&mut T)) {
        step(std::hint::black_box(state));
    }

    /// Two real full collections on this mutator: the first ages every parked
    /// id past its young epoch, the second releases what no traced word names.
    fn collect_unobserved() {
        for _ in 0..2 {
            scrub();
            perry_runtime::gc::js_gc_collect();
        }
    }

    /// Overwrites what the frames that have ended left on the stack.
    #[inline(never)]
    fn scrub() {
        std::hint::black_box(&mut [0u64; 8192]);
    }

    /// The counter-check of the premise: a live frame names a retired id, and no number of
    /// collections releases it until the frame forgets it.
    #[test]
    fn an_id_a_live_frame_names_is_not_released() {
        if !alone("an_id_a_live_frame_names_is_not_released") {
            return;
        }
        perry_runtime::gc::gc_init();
        skip_small_ids();
        let mut id = Box::new(0);
        apart(&mut *id, |id| {
            *id = crate::reserve_handle_id();
            crate::free_handle_id(*id);
        });
        let parked = |id: &mut i64, expected: bool| {
            apart(id, |id| {
                assert_eq!(crate::handle_lifecycle::is_parked(*id), expected);
            });
        };
        // The frame that names the id ends with the closure. A slot cleared in a frame
        // that lives on would not do: the compiler may keep a second copy of the id.
        apart(&mut *id, |id| {
            let mut frame = [0_i64];
            apart(&mut frame, |frame| frame[0] = *id);
            for _ in 0..3 {
                collect_unobserved();
                parked(id, true);
            }
            std::hint::black_box(&mut frame);
        });
        collect_unobserved();
        parked(&mut id, false);
    }

    #[derive(Default)]
    struct Reserved {
        retired: i64,
        lease: Option<crate::NativeRegistrationLease>,
        others: Vec<i64>,
    }

    #[test]
    fn private_domain_reservation_installs_outer_tick_recycling_hook() {
        // Hook registration is process-wide: an ordinary payload registration
        // must not conceal a missing hook on the private-domain entrypoint.
        if !alone("private_domain_reservation_installs_outer_tick_recycling_hook") {
            return;
        }

        // This thread is the mutator whose full traces decide its retired ids.
        perry_runtime::gc::gc_init();
        skip_small_ids();
        let domain = crate::NativeRegistryDomain::new().unwrap();
        let mut ids = Box::new(Reserved::default());
        apart(&mut *ids, |ids| {
            ids.retired = crate::reserve_handle_id_in_domain(domain);
            assert_ne!(ids.retired, 0);
            let identity = crate::handle_registration(ids.retired).unwrap();
            // An operation lease outlives the proof, so the release lands in the
            // tick quarantine: only the outer-tick hook can finish it.
            ids.lease = Some(
                crate::acquire_handle_registration(identity, crate::NativeLeaseKind::Operation)
                    .unwrap(),
            );
            crate::free_handle_id(ids.retired);
            let held = crate::reserve_handle_id_in_domain(domain);
            assert_ne!(held, ids.retired, "a retired id waits for the collector");
            ids.others.push(held);
        });

        // Exercise the real runtime tick. The test must not call the drain
        // helper directly because the registration edge is the behavior under
        // test.
        unsafe { js_run_stdlib_pump() };
        apart(&mut *ids, |ids| {
            let after_tick = crate::reserve_handle_id_in_domain(domain);
            assert_ne!(
                after_tick, ids.retired,
                "an outer tick never reissues a retired id"
            );
            ids.others.push(after_tick);
        });
        collect_unobserved();
        apart(&mut *ids, |ids| {
            let while_leased = crate::reserve_handle_id_in_domain(domain);
            assert_ne!(
                while_leased, ids.retired,
                "a proven id still waits for its lease and the next tick"
            );
            ids.others.push(while_leased);
            drop(ids.lease.take());
        });
        unsafe { js_run_stdlib_pump() };
        let reused = crate::reserve_handle_id_in_domain(domain);
        assert_eq!(
            reused, ids.retired,
            "private-domain reservation installs the tick hook"
        );

        ids.others.push(reused);
        for &id in &ids.others {
            crate::free_handle_id(id);
        }
        unsafe { js_run_stdlib_pump() };
    }

    #[test]
    fn outer_ticks_recycle_handles_before_callbacks_without_http() {
        // Other handle tests share the process-wide freelist. A fresh
        // test process makes the exact reuse observations deterministic
        // and starts with no HTTP pump or auxiliary registry entries.
        if !alone("outer_ticks_recycle_handles_before_callbacks_without_http") {
            return;
        }

        // Allocation must install the lifecycle hook even when no extension
        // event pump has been initialized. Never drain the quarantine directly.
        perry_runtime::gc::gc_init();
        skip_small_ids();
        let mut ids = Box::new(Reserved::default());
        apart(&mut *ids, |ids| {
            ids.retired = crate::register_handle(10_u64);
            let identity = crate::handle_registration(ids.retired).unwrap();
            ids.lease = Some(
                crate::acquire_handle_registration(identity, crate::NativeLeaseKind::Operation)
                    .unwrap(),
            );
            assert!(crate::drop_handle(ids.retired));
            let held = crate::register_handle(20_u64);
            assert_ne!(held, ids.retired, "a retired id waits for the collector");
            ids.others.push(held);
        });
        unsafe { js_run_stdlib_pump() };
        apart(&mut *ids, |ids| {
            let after_tick = crate::register_handle(15_u64);
            assert_ne!(
                after_tick, ids.retired,
                "an outer tick never reissues a retired id"
            );
            ids.others.push(after_tick);
        });
        collect_unobserved();
        apart(&mut *ids, |ids| drop(ids.lease.take()));
        unsafe { js_run_stdlib_pump() };
        apart(&mut *ids, |ids| {
            let allocation_only = crate::register_handle(16_u64);
            assert_eq!(
                allocation_only, ids.retired,
                "allocation installs the tick hook"
            );
            ids.others.push(allocation_only);
        });

        // Now exercise the public extension registration seam and actual
        // callback dispatch, including re-entry within an outer tick.
        register_aux_event_pump(lifecycle_probe, lifecycle_idle);
        unsafe { js_run_stdlib_pump() };
        assert_eq!(LIFECYCLE_PHASE.load(Ordering::SeqCst), 2);
        assert!(CALLBACK_DROPPED.load(Ordering::SeqCst));
        apart(&mut *ids, |ids| {
            let nested = NESTED_HANDLE.load(Ordering::SeqCst);
            assert_ne!(
                nested,
                CALLBACK_HANDLE.load(Ordering::SeqCst),
                "nested pumps must not promote this tick's ids"
            );
            assert_eq!(*crate::get_handle::<u64>(nested).unwrap(), 40);
            ids.others.push(nested);
        });

        unsafe { js_run_stdlib_pump() };
        assert_eq!(LIFECYCLE_PHASE.load(Ordering::SeqCst), 3);
        apart(&mut *ids, |ids| {
            let next_tick = crate::register_handle(50_u64);
            assert_ne!(
                next_tick,
                CALLBACK_HANDLE.load(Ordering::SeqCst),
                "a later outer tick reissues nothing"
            );
            ids.others.push(next_tick);
        });
        collect_unobserved();
        let proven = crate::register_handle(60_u64);
        assert_eq!(
            proven,
            CALLBACK_HANDLE.load(Ordering::SeqCst),
            "two full traces that name nothing reissue the callback's id"
        );
        ids.others.push(proven);
        for &handle in &ids.others {
            assert!(crate::drop_handle(handle));
        }
        unsafe { js_run_stdlib_pump() };
    }

    #[test]
    fn notify_main_thread_does_not_panic() {
        // The pump is initialized lazily by perry-runtime; calling
        // notify before any consumer has waited is a no-op success.
        // We just want to confirm the extern symbol is wired.
        notify_main_thread();
    }
}
