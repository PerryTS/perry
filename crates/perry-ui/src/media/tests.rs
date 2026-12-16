use super::*;
use perry_ffi::{alloc_closure, js_function_info, ClosureHeader};

const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;

thread_local! {
    static PLAYERS: Players<f64> = const { Players::new() };
    static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "C" {
    fn js_gc_collect();
}

fn boxed(closure: *mut ClosureHeader) -> f64 {
    f64::from_bits(POINTER_TAG | closure as u64)
}

fn log(call: String) {
    CALLS.with(|c| c.borrow_mut().push(call));
}

fn take_log() -> Vec<String> {
    CALLS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// One tick that finds every player in `state` at the position its native
/// value holds.
fn poll(state: MediaState) {
    PLAYERS.with(|p| p.poll(|_, player| (state, player.native)));
}

/// Calls back into the registry, as a program's own callback does, and
/// collects while the registry is being polled.
unsafe extern "C" fn state_changed(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
    PLAYERS.with(|p| {
        log(format!("state {:?}", p.state(1.0)));
        p.with_mut(1.0, |player| player.has_started = true);
    });
    unsafe { js_gc_collect() };
    0.0
}

unsafe extern "C" fn time_updated(_: *const ClosureHeader, _: JsThis, at: f64, of: f64) -> f64 {
    log(format!("time {at}/{of}"));
    0.0
}

unsafe extern "C" fn destroys(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
    log("destroy".into());
    PLAYERS.with(|p| p.remove(1.0));
    0.0
}

struct TestRoots;

impl perry_ffi::StandaloneRootScanner for TestRoots {
    const SOURCE: &'static str = "perry-ui media tests";

    fn scan(visitor: &mut GcRootVisitor<'_>) {
        PLAYERS.with(|p| p.scan_gc_roots(visitor));
    }
}

#[test]
fn callbacks_may_use_the_registry_and_collect() {
    perry_ffi::gc_register_standalone_mutable_root_scanner::<TestRoots>();
    PLAYERS.with(|p| {
        assert_eq!(p.insert(3.0), 1);
        p.with_mut(1.0, |player| player.duration_seconds = 9.0);
        p.on_state_change(
            1.0,
            boxed(alloc_closure(js_function_info!(state_changed, 1), 0)),
        );
        p.on_time_update(
            1.0,
            boxed(alloc_closure(js_function_info!(time_updated, 2), 0)),
        );
    });
    poll(MediaState::Playing);
    assert_eq!(take_log(), ["state Playing", "time 3/9"]);
    poll(MediaState::Playing);
    assert_eq!(take_log(), ["time 3/9"]);
    poll(MediaState::Paused);
    assert_eq!(take_log(), ["state Paused"]);
    PLAYERS.with(|p| assert_eq!(p.with(1.0, |player| player.has_started), Some(true)));
}

#[test]
fn a_player_destroyed_by_its_state_callback_gets_no_time_update() {
    PLAYERS.with(|p| {
        p.insert(0.0);
        p.on_state_change(1.0, boxed(alloc_closure(js_function_info!(destroys, 1), 0)));
        p.on_time_update(
            1.0,
            boxed(alloc_closure(js_function_info!(time_updated, 2), 0)),
        );
    });
    poll(MediaState::Playing);
    assert_eq!(take_log(), ["destroy"]);
    PLAYERS.with(|p| {
        assert_eq!(p.state(1.0), MediaState::Idle);
        assert_eq!(p.first_handle(), None);
        let next = p.insert(0.0) as f64;
        assert_ne!(next, 1.0, "the old handle must not reach the next player");
        assert_eq!(p.first_handle(), Some(next));
    });
}

#[test]
fn the_end_is_the_last_quarter_second_of_a_started_player() {
    PLAYERS.with(|p| {
        let handle = p.insert(0.0) as f64;
        let at_end = |at| p.with(handle, |player| player.at_end(at)).unwrap();
        assert!(!at_end(10.0), "unknown duration");
        p.with_mut(handle, |player| player.duration_seconds = 10.0);
        assert!(!at_end(10.0), "never started");
        p.with_mut(handle, |player| player.has_started = true);
        assert!(!at_end(9.7));
        assert!(at_end(9.75));
    });
}
