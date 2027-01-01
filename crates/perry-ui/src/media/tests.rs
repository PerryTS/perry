use super::*;
use std::cell::Cell;
use std::rc::Rc;

use perry_ffi::{ClosureHeader, alloc_closure, js_function_info};

const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;

thread_local! {
    static PLAYERS: Players<Fake> = const { Players::new() };
    static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// A system player that a test moves, and that records its orders.
#[derive(Clone)]
struct Fake(Rc<FakeState>);

struct FakeState {
    position: Cell<f64>,
    duration: Cell<f64>,
    activity: Cell<Activity>,
    ended: Cell<bool>,
    orders: RefCell<String>,
}

impl Fake {
    fn new(position: f64, duration: f64) -> Self {
        Self(Rc::new(FakeState {
            position: Cell::new(position),
            duration: Cell::new(duration),
            activity: Cell::new(Activity::Still),
            ended: Cell::new(false),
            orders: RefCell::default(),
        }))
    }

    fn order(&self, order: &str) {
        self.0.orders.borrow_mut().push_str(order);
    }

    fn take_orders(&self) -> String {
        self.0.orders.take()
    }
}

impl Engine for Fake {
    fn play(&self) {
        self.order("play ");
        self.0.activity.set(Activity::Playing);
    }
    fn pause(&self) {
        self.order("pause ");
        self.0.activity.set(Activity::Still);
    }
    fn seek(&self, seconds: f64) {
        self.order(&format!("seek {seconds} "));
        self.0.position.set(seconds);
    }
    fn set_volume(&self, volume: f64) {
        self.order(&format!("volume {volume} "));
    }
    fn set_rate(&self, rate: f64) {
        self.order(&format!("rate {rate} "));
    }
    fn position(&self) -> f64 {
        self.0.position.get()
    }
    fn duration(&self) -> f64 {
        self.0.duration.get()
    }
    fn activity(&self) -> Activity {
        self.0.activity.get()
    }
    fn take_ended(&self) -> bool {
        self.0.ended.take()
    }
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

fn poll() {
    PLAYERS.with(|p| p.poll(|_, _, _| {}));
}

/// Calls back into the registry, as a program's own callback does, and
/// collects while the registry is being polled.
unsafe extern "C" fn state_changed(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
    PLAYERS.with(|p| {
        log(format!("state {:?}", p.state(1.0)));
        p.set_volume(1.0, 2.0);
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
    let native = Fake::new(3.0, 9.0);
    PLAYERS.with(|p| {
        assert_eq!(p.insert(native.clone()), 1);
        p.play(1.0);
        p.on_state_change(
            1.0,
            boxed(alloc_closure(js_function_info!(state_changed, 1), 0)),
        );
        p.on_time_update(
            1.0,
            boxed(alloc_closure(js_function_info!(time_updated, 2), 0)),
        );
    });
    poll();
    assert_eq!(take_log(), ["state Playing", "time 3/9"]);
    poll();
    assert_eq!(take_log(), ["time 3/9"]);
    PLAYERS.with(|p| p.pause(1.0));
    poll();
    assert_eq!(take_log(), ["state Paused"]);
    assert_eq!(native.take_orders(), "play volume 1 pause volume 1 ");
}

#[test]
fn a_player_destroyed_by_its_state_callback_gets_no_time_update() {
    PLAYERS.with(|p| {
        p.insert(Fake::new(0.0, 0.0));
        p.play(1.0);
        p.on_state_change(1.0, boxed(alloc_closure(js_function_info!(destroys, 1), 0)));
        p.on_time_update(
            1.0,
            boxed(alloc_closure(js_function_info!(time_updated, 2), 0)),
        );
    });
    poll();
    assert_eq!(take_log(), ["destroy"]);
    PLAYERS.with(|p| {
        assert_eq!(p.state(1.0), MediaState::Idle);
        assert_eq!(p.first_handle(), None);
        let next = p.insert(Fake::new(0.0, 0.0)) as f64;
        assert_ne!(next, 1.0, "the old handle must not reach the next player");
        assert_eq!(p.first_handle(), Some(next));
    });
}

/// What a program sees after a tick.
fn state_after_a_poll(handle: f64) -> MediaState {
    poll();
    PLAYERS.with(|p| p.state(handle))
}

fn player(position: f64, duration: f64) -> (f64, Fake) {
    let native = Fake::new(position, duration);
    let handle = PLAYERS.with(|p| p.insert(native.clone()));
    (handle as f64, native)
}

#[test]
fn the_end_is_the_last_quarter_second_of_a_started_player() {
    let (handle, native) = player(10.0, 0.0);
    PLAYERS.with(|p| p.play(handle));
    assert_eq!(state_after_a_poll(handle), MediaState::Playing);
    native.0.duration.set(10.25);
    assert_eq!(
        state_after_a_poll(handle),
        MediaState::Playing,
        "it goes on"
    );
    native.0.activity.set(Activity::Still);
    assert_eq!(state_after_a_poll(handle), MediaState::Ended);
    PLAYERS.with(|p| p.pause(handle));
    assert_eq!(state_after_a_poll(handle), MediaState::Ended, "it stays");
    native.0.position.set(9.9);
    assert_eq!(state_after_a_poll(handle), MediaState::Paused);
    let (handle, _) = player(10.0, 10.0);
    let state = state_after_a_poll(handle);
    assert_eq!(state, MediaState::Ready, "it never started");
}

#[test]
fn a_player_plays_again_after_its_end() {
    let (handle, native) = player(0.0, 0.0);
    PLAYERS.with(|p| p.play(handle));
    native.0.ended.set(true);
    assert_eq!(state_after_a_poll(handle), MediaState::Ended);
    assert_eq!(state_after_a_poll(handle), MediaState::Ended, "it stays");
    native.take_orders();
    PLAYERS.with(|p| p.play(handle));
    assert_eq!(native.take_orders(), "seek 0 play ");
    assert_eq!(state_after_a_poll(handle), MediaState::Playing);

    native.0.ended.set(true);
    poll();
    PLAYERS.with(|p| {
        p.seek(handle, 4.0);
        p.play(handle);
    });
    assert_eq!(
        native.take_orders(),
        "seek 4 play ",
        "the program chose where"
    );
    assert_eq!(state_after_a_poll(handle), MediaState::Playing);
}

#[test]
fn a_pause_close_to_the_end_resumes_there() {
    let (handle, native) = player(9.9, 10.0);
    PLAYERS.with(|p| p.play(handle));
    poll();
    PLAYERS.with(|p| p.pause(handle));
    assert_eq!(state_after_a_poll(handle), MediaState::Paused);
    PLAYERS.with(|p| p.play(handle));
    assert_eq!(native.take_orders(), "play pause play ");
}

#[test]
fn an_order_between_two_polls_sees_the_player_as_it_is() {
    let (handle, native) = player(0.0, 0.0);
    PLAYERS.with(|p| {
        p.play(handle);
        p.toggle(handle);
        assert_eq!(native.take_orders(), "play pause ");
        p.play(handle);
        native.0.ended.set(true);
        p.play(handle);
        assert_eq!(native.take_orders(), "play seek 0 play ");
        native.0.ended.set(true);
        p.toggle(handle);
        assert_eq!(native.take_orders(), "seek 0 play ");
    });
}

#[test]
fn a_speed_is_above_zero() {
    let (handle, native) = player(0.0, 0.0);
    PLAYERS.with(|p| {
        for rate in [0.0, -1.0, f64::NAN, f64::INFINITY, 1.5] {
            p.set_rate(handle, rate);
        }
    });
    assert_eq!(native.take_orders(), "rate 1.5 ");
}

#[test]
fn a_stopped_player_is_ready_at_the_start() {
    let (handle, native) = player(5.0, 9.0);
    PLAYERS.with(|p| {
        p.pause(handle);
        assert_eq!(native.take_orders(), "", "there is nothing to pause");
        p.toggle(handle);
        p.stop(handle);
        p.seek(handle, -1.0);
    });
    assert_eq!(native.take_orders(), "play pause seek 0 seek 0 ");
    assert_eq!(state_after_a_poll(handle), MediaState::Ready);
    native.0.activity.set(Activity::Failed);
    assert_eq!(state_after_a_poll(handle), MediaState::Error);
}

/// The functions a backend gets from [`media_player`].
#[allow(dead_code)]
mod exported {
    use super::{Fake, Players};

    thread_local! {
        pub static PLAYERS: Players<Fake> = const { Players::new() };
    }
    crate::media_player!(PLAYERS, ensure_gc_roots);

    fn ensure_gc_roots() {
        perry_ffi::gc_register_mutable_root_scanner_named("media-tests", scan_gc_roots);
    }
}

fn new_exported_player() -> f64 {
    exported::PLAYERS.with(|players| players.insert(Fake::new(0.0, 1.0))) as f64
}

/// The first callback registers the scanner, whatever the backend did before.
#[test]
fn a_state_callback_given_before_the_window_survives() {
    crate::reactive::gc_roots_tests::survives(|closure| {
        exported::on_state_change(new_exported_player(), closure);
    });
}

#[test]
fn a_time_callback_given_before_the_window_survives() {
    crate::reactive::gc_roots_tests::survives(|closure| {
        exported::on_time_update(new_exported_player(), closure);
    });
}
