//! Exercise the allocation boundaries in the pipe and writable algorithms.
use super::*;
use perry_runtime::gc::{self, RuntimeHandleScope};
use std::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Point {
    NativeReadable,
    PipeClosure,
    SecondHandler,
    Backpressure,
    RefusedWrite,
    RejectedPromise,
    PromiseBirth,
    Rejection,
    Resolution,
    IterResult,
}

thread_local! {
    static POINT: Cell<Option<Point>> = const { Cell::new(None) };
    static SEEN: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn collect_at(point: Point) {
    if POINT.get() == Some(point) {
        POINT.set(None);
        // A pointer a frame kept across this collection reads the poison
        // word, whatever `PERRY_GC_PROTECT_FROMSPACE` says.
        perry_runtime::arena::gc_collect_minor_poisoning_from_space();
    }
}

/// Collect the next time `point` is reached on this thread.
pub(crate) fn arm(point: Point) {
    POINT.set(Some(point));
}

pub(crate) fn armed() -> bool {
    POINT.get().is_some()
}

/// `v8.promiseHooks` JS runs inside a promise's birth and settlement and can
/// collect. The callee keeps its own arguments, as the runtime does; what the
/// caller kept in its frame is stale, and a registry lock it holds deadlocks.
pub(super) fn collect_at_rejection(promise: *mut Promise, reason: f64) -> (*mut Promise, f64) {
    collect_at_settle(Point::Rejection, promise, reason)
}

/// [`collect_at_rejection`] for a promise that is resolved.
pub(super) fn collect_at_resolution(promise: *mut Promise, value: f64) -> (*mut Promise, f64) {
    collect_at_settle(Point::Resolution, promise, value)
}

fn collect_at_settle(point: Point, promise: *mut Promise, value: f64) -> (*mut Promise, f64) {
    let scope = RuntimeHandleScope::new();
    let promise = scope.root_raw_mut_ptr(promise);
    let value = scope.root_nanbox_f64(value);
    collect_at(point);
    (promise.get_raw_mut_ptr(), value.get_nanbox_f64())
}

fn moving_test(run: impl FnOnce(&RuntimeHandleScope)) {
    let _serial = tests::serial_guard();
    gc::gc_init();
    js_promise_run_microtasks();
    struct Restore(i32);
    impl Drop for Restore {
        fn drop(&mut self) {
            POINT.set(None);
            gc::js_gc_write_barriers_emitted(0);
            gc::js_gc_force_evacuation_test_override(self.0);
        }
    }
    let _restore = Restore(gc::js_gc_force_evacuation_test_override(1));
    gc::js_gc_write_barriers_emitted(1);
    let scope = RuntimeHandleScope::new();
    let original = js_promise_new();
    let witness = scope.root_raw_mut_ptr(original);
    run(&scope);
    assert!(POINT.get().is_none());
    assert_ne!(original, witness.get_raw_mut_ptr::<Promise>());
}

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

fn source(values: &[f64]) -> f64 {
    let id = alloc_readable(0, 0, 0, 1.0);
    let mut stream = rs_rec(RsRef(id)).unwrap();
    for value in values {
        stream.push_chunk(value.to_bits(), 1.0);
    }
    stream.state = ReadableState::Closed;
    stream_value(id)
}

fn check_pipe_closure(values: &[f64]) {
    moving_test(|scope| unsafe {
        let sink = js_writable_stream_new(UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, 1.0);
        POINT.set(Some(Point::PipeClosure));
        let pipe =
            scope.root_raw_mut_ptr(js_readable_stream_pipe_to(source(values), sink, UNDEFINED));
        if values.len() > 1 {
            let ready = ws_rec(WsRef(stream_id(sink))).unwrap().ready_promise;
            assert_ne!(js_promise_reason(ready).to_bits(), 0, "ready owns the pump");
        }
        js_promise_run_microtasks();
        assert_eq!(js_promise_state(pipe.get_raw_mut_ptr()), 1);
    });
}

#[test]
fn ready_borrowed_after_completion_allocation() {
    check_pipe_closure(&[1.0, 2.0]);
}

#[test]
fn final_write_and_pipe_survive_handler_allocation() {
    check_pipe_closure(&[1.0]);
}

extern "C" fn record_chunk(_: *const ClosureHeader, _: JsThis, chunk: f64, _: f64) -> f64 {
    if chunk != 0.0 && chunk != 2.0 {
        SEEN.set(chunk.to_bits());
    }
    UNDEFINED
}

fn recorder() -> i64 {
    js_closure_alloc(
        perry_runtime::fn_info!(record_chunk, 2; with_declared(2)),
        0,
    ) as i64
}

extern "C" fn moving_size(_: *const ClosureHeader, _: JsThis, chunk: f64) -> f64 {
    if chunk == 2.0 {
        perry_runtime::arena::gc_collect_minor_poisoning_from_space();
    }
    1.0
}

#[test]
fn ready_reentry_keeps_the_reserved_write_ahead_of_the_new_one() {
    moving_test(|scope| unsafe {
        let size = scope.root_raw_mut_ptr(js_closure_alloc(
            perry_runtime::fn_info!(moving_size, 1; with_declared(1)),
            0,
        ));
        let id = alloc_writable_with_strategy(
            recorder(),
            0,
            0,
            2.0,
            size.get_raw_mut_ptr::<ClosureHeader>() as i64,
        );
        // Release a writer with one write outstanding. The pipe fills the
        // remaining slot. When ready fires, size(2) moves the reserved write.
        let writer = js_writable_stream_get_writer(stream_value(id));
        js_writer_write(writer, 0.0);
        js_writer_release_lock(writer);
        let chunk = scope.root_nanbox_f64(box_promise(js_promise_new()));
        let input = source(&[chunk.get_nanbox_f64(), 2.0]);
        let pipe = scope.root_raw_mut_ptr(js_readable_stream_pipe_to(
            input,
            stream_value(id),
            UNDEFINED,
        ));
        let queued = ws_rec(WsRef(id)).unwrap().write_queue[0].1;
        let request = scope.root_raw_mut_ptr(queued);
        js_promise_run_microtasks();
        assert_ne!(queued, request.get_raw_mut_ptr::<Promise>());
        assert_eq!(SEEN.get(), chunk.get_nanbox_u64());
        assert_eq!(js_promise_state(request.get_raw_mut_ptr()), 1);
        assert_eq!(js_promise_state(pipe.get_raw_mut_ptr()), 1);
    });
}

extern "C" fn fail_write(_: *const ClosureHeader, _: JsThis, _: f64, _: f64) -> f64 {
    let failed = internal_promise();
    js_promise_reject(failed, 17.0);
    box_promise(failed)
}

#[test]
fn rejected_write_and_sink_survive_second_handler_allocation() {
    moving_test(|scope| unsafe {
        let fail = js_closure_alloc(perry_runtime::fn_info!(fail_write, 2; with_declared(2)), 0);
        let id = alloc_writable(fail as i64, 0, 0, 1.0);
        let writer = js_writable_stream_get_writer(stream_value(id));
        POINT.set(Some(Point::SecondHandler));
        let write = scope.root_raw_mut_ptr(js_writer_write(writer, 1.0));
        js_promise_mark_internally_handled(write.get_raw_mut_ptr());
        js_promise_run_microtasks();
        assert_eq!(js_promise_state(write.get_raw_mut_ptr()), 2);
        assert_eq!(js_promise_reason(write.get_raw_mut_ptr()), 17.0);
    });
}

#[test]
fn startup_survives_second_handler_allocation() {
    moving_test(|scope| unsafe {
        POINT.set(Some(Point::SecondHandler));
        let sink = js_writable_stream_new(UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, 1.0);
        let writer = js_writable_stream_get_writer(sink);
        let write = scope.root_raw_mut_ptr(js_writer_write(writer, 1.0));
        js_promise_run_microtasks();
        assert_eq!(js_promise_state(write.get_raw_mut_ptr()), 1);
    });
}

#[test]
fn backpressure_allocation_preserves_chunk_callback_and_request() {
    moving_test(|scope| unsafe {
        let id = alloc_writable(recorder(), 0, 0, 1.0);
        let writer = js_writable_stream_get_writer(stream_value(id));
        let chunk = scope.root_nanbox_f64(box_promise(js_promise_new()));
        POINT.set(Some(Point::Backpressure));
        let write = scope.root_raw_mut_ptr(js_writer_write(writer, chunk.get_nanbox_f64()));
        assert_eq!(SEEN.get(), chunk.get_nanbox_u64());
        js_promise_run_microtasks();
        assert_eq!(js_promise_state(write.get_raw_mut_ptr()), 1);
    });
}

/// A write the stream refuses (closed, errored, or erroring while a write is
/// in flight) returns the request it rejected, read from its root after the
/// rejection's allocations moved it.
fn check_refused_write(refuse: impl FnOnce(&mut WritableStreamData, u64), type_error: bool) {
    moving_test(|scope| unsafe {
        let id = alloc_writable(0, 0, 0, 1.0);
        let writer = js_writable_stream_get_writer(stream_value(id));
        let error = scope.root_nanbox_f64(box_promise(js_promise_new()));
        refuse(&mut ws_rec(WsRef(id)).unwrap(), error.get_nanbox_u64());
        POINT.set(Some(Point::RefusedWrite));
        let write = scope.root_raw_mut_ptr(js_writer_write(writer, 1.0));
        js_promise_mark_internally_handled(write.get_raw_mut_ptr());
        // A stale request would be a forwarded copy: this collection resolves
        // the root to the copy that is still pending.
        gc::gc_collect_minor();
        js_promise_run_microtasks();
        assert_eq!(js_promise_state(write.get_raw_mut_ptr()), 2);
        let reason = js_promise_reason(write.get_raw_mut_ptr()).to_bits();
        if type_error {
            assert!(
                JSValue::from_bits(reason).is_pointer(),
                "a TypeError object"
            );
        } else {
            assert_eq!(reason, error.get_nanbox_u64());
        }
    });
}

#[test]
fn write_to_closed_stream_returns_the_rooted_request() {
    check_refused_write(|s, _| s.state = WritableState::Closed, true);
}

#[test]
fn write_to_errored_stream_returns_the_rooted_request() {
    check_refused_write(
        |s, error| {
            s.state = WritableState::Errored;
            s.error_value = error;
        },
        false,
    );
}

#[test]
fn write_to_erroring_stream_returns_the_rooted_request() {
    check_refused_write(|s, error| s.pending_error = Some(error), false);
}

/// A refusal answers with a promise made after its TypeError, so a collection
/// where the error is allocated cannot leave the caller a promise in the
/// retired nursery. A promise made before the error is unreachable at that
/// collection: [`collect_at`] poisons the from-space it retires, so the
/// live-promise check below fails for it.
unsafe fn check_rejected(
    scope: &RuntimeHandleScope,
    point: Point,
    refuse: impl FnOnce() -> *mut Promise,
) -> u64 {
    POINT.set(Some(point));
    let returned = refuse();
    assert!(POINT.get().is_none(), "the refusal reaches the point");
    // A promise held across the collection lies in the retired nursery.
    assert_eq!(
        js_value_is_promise(box_promise(returned)),
        1,
        "a live promise"
    );
    let promise = scope.root_raw_mut_ptr(returned);
    js_promise_mark_internally_handled(promise.get_raw_mut_ptr());
    gc::gc_collect_minor();
    js_promise_run_microtasks();
    assert_eq!(
        js_value_is_promise(box_promise(promise.get_raw_mut_ptr())),
        1
    );
    assert_eq!(js_promise_state(promise.get_raw_mut_ptr()), 2);
    js_promise_reason(promise.get_raw_mut_ptr()).to_bits()
}

unsafe fn check_type_error_rejection(
    scope: &RuntimeHandleScope,
    refuse: impl FnOnce() -> *mut Promise,
) {
    let reason = check_rejected(scope, Point::RejectedPromise, refuse);
    assert!(
        JSValue::from_bits(reason).is_pointer(),
        "a TypeError object"
    );
}

#[test]
fn abort_of_locked_writable_returns_a_live_rejection() {
    moving_test(|scope| unsafe {
        let id = alloc_writable(0, 0, 0, 1.0);
        js_writable_stream_get_writer(stream_value(id));
        check_type_error_rejection(scope, || {
            js_writable_stream_abort(stream_value(id), UNDEFINED)
        });
    });
}

/// `act` on a released writer refuses and leaves the stream to the next owner.
fn check_released_writer(act: unsafe fn(f64) -> *mut Promise) {
    moving_test(|scope| unsafe {
        let id = alloc_writable(0, 0, 0, 1.0);
        let writer = scope.root_nanbox_f64(js_writable_stream_get_writer(stream_value(id)));
        js_writer_release_lock(writer.get_nanbox_f64());
        let next = js_writable_stream_get_writer(stream_value(id));
        js_writer_release_lock(writer.get_nanbox_f64());
        check_type_error_rejection(scope, || act(writer.get_nanbox_f64()));
        let stream = ws_rec(WsRef(id)).unwrap();
        assert!(stream.state == WritableState::Writable);
        assert_eq!(stream.writer_handle, Some(stream_id(next)));
    });
}

#[test]
fn write_of_released_writer_returns_a_live_rejection() {
    check_released_writer(|writer| unsafe { js_writer_write(writer, 1.0) });
}

#[test]
fn close_of_released_writer_returns_a_live_rejection() {
    check_released_writer(|writer| unsafe { js_writer_close(writer) });
}

#[test]
fn abort_of_released_writer_returns_a_live_rejection() {
    check_released_writer(|writer| unsafe { js_writer_abort(writer, UNDEFINED) });
}

#[test]
fn cancel_of_locked_readable_returns_a_live_rejection() {
    moving_test(|scope| unsafe {
        let id = alloc_readable(0, 0, 0, 1.0);
        js_readable_stream_get_reader(stream_value(id));
        check_type_error_rejection(scope, || {
            js_readable_stream_cancel(stream_value(id), UNDEFINED)
        });
    });
}

#[test]
fn pipe_with_invalid_signal_returns_a_live_rejection() {
    moving_test(|scope| unsafe {
        let sink = scope.root_nanbox_f64(js_writable_stream_new(
            UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, 1.0,
        ));
        let readable = state::Held::new(scope, alloc_readable(0, 0, 0, 1.0));
        let signal = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
        let options = scope.root_raw_mut_ptr(js_object_alloc(0, 1));
        let key = js_string_from_bytes(b"signal".as_ptr(), 6);
        js_object_set_field_by_name(
            options.get_raw_mut_ptr(),
            key,
            f64::from_bits(JSValue::object_ptr(signal.get_raw_mut_ptr::<u8>()).bits()),
        );
        check_type_error_rejection(scope, || {
            let options = JSValue::object_ptr(options.get_raw_mut_ptr::<u8>()).bits();
            js_readable_stream_pipe_to(
                stream_value(readable.id()),
                sink.get_nanbox_f64(),
                f64::from_bits(options),
            )
        });
        assert!(rs_rec(RsRef(readable.id()))
            .unwrap()
            .reader_handle()
            .is_none());
    });
}

#[test]
fn pipe_from_locked_readable_returns_a_live_rejection() {
    moving_test(|scope| unsafe {
        let sink = scope.root_nanbox_f64(js_writable_stream_new(
            UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, 1.0,
        ));
        let readable = alloc_readable(0, 0, 0, 1.0);
        js_readable_stream_get_reader(stream_value(readable));
        check_type_error_rejection(scope, || {
            js_readable_stream_pipe_to(stream_value(readable), sink.get_nanbox_f64(), UNDEFINED)
        });
    });
}

#[test]
fn cancel_of_released_reader_returns_a_live_rejection() {
    moving_test(|scope| unsafe {
        let id = alloc_readable(0, 0, 0, 1.0);
        let reader = scope.root_nanbox_f64(js_readable_stream_get_reader(stream_value(id)));
        js_reader_release_lock(reader.get_nanbox_f64());
        check_type_error_rejection(scope, || {
            js_reader_cancel(reader.get_nanbox_f64(), UNDEFINED)
        });
    });
}

#[test]
fn promise_method_on_wrong_receiver_returns_a_live_rejection() {
    moving_test(|scope| unsafe {
        check_type_error_rejection(scope, || {
            let promise =
                super::prototypes::rs_cancel(std::ptr::null(), JsThis::from_f64(1.0), UNDEFINED);
            js_nanbox_get_pointer(promise) as *mut Promise
        });
    });
}

#[test]
fn transform_write_after_close_returns_a_live_rejection() {
    moving_test(|scope| unsafe {
        let transform =
            js_transform_stream_new(UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED);
        let writable = stream_id(js_transform_stream_writable(transform));
        ws_rec(WsRef(writable)).unwrap().state = WritableState::Closed;
        check_type_error_rejection(scope, || super::transform::transform_write(writable, 1.0));
    });
}

#[test]
fn transform_write_after_error_returns_a_live_rejection() {
    moving_test(|scope| unsafe {
        let transform =
            js_transform_stream_new(UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED);
        let writable = stream_id(js_transform_stream_writable(transform));
        let error = scope.root_nanbox_f64(box_promise(js_promise_new()));
        {
            let mut s = ws_rec(WsRef(writable)).unwrap();
            s.state = WritableState::Errored;
            s.error_value = error.get_nanbox_u64();
        }
        // No TypeError: the collection lands in the rejection itself.
        let reason = check_rejected(scope, Point::Rejection, || {
            super::transform::transform_write(writable, 1.0)
        });
        assert_eq!(reason, error.get_nanbox_u64());
    });
}

#[test]
fn cancel_of_errored_readable_returns_a_live_rejection() {
    moving_test(|scope| unsafe {
        let error = scope.root_nanbox_f64(box_promise(js_promise_new()));
        let id = alloc_readable(0, 0, 0, 1.0);
        js_readable_stream_controller_error(controller_value(id), error.get_nanbox_f64());
        let reason = check_rejected(scope, Point::Rejection, || {
            js_readable_stream_cancel(stream_value(id), UNDEFINED)
        });
        assert_eq!(reason, error.get_nanbox_u64());
    });
}

#[allow(improper_ctypes)]
unsafe extern "C" {
    fn js_abort_controller_new() -> *mut ObjectHeader;
    fn js_abort_controller_signal(controller: *mut ObjectHeader) -> *mut ObjectHeader;
    fn js_abort_controller_abort(controller: *mut ObjectHeader);
}

/// A pipe with an AbortSignal keeps the signal, the readable and its promise
/// across the promise's and the abort listener's allocations: the returned
/// promise is live and aborting the signal rejects it.
fn check_pipe_signal(point: Point) {
    moving_test(|scope| unsafe {
        let sink = scope.root_nanbox_f64(js_writable_stream_new(
            UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, 1.0,
        ));
        let readable = state::Held::new(scope, alloc_readable(0, 0, 0, 1.0));
        let controller = scope.root_raw_mut_ptr(js_abort_controller_new());
        let signal = js_abort_controller_signal(controller.get_raw_mut_ptr());
        let signal = scope.root_nanbox_f64(f64::from_bits(
            JSValue::object_ptr(signal as *mut u8).bits(),
        ));
        let options = scope.root_raw_mut_ptr(js_object_alloc(0, 1));
        let key = js_string_from_bytes(b"signal".as_ptr(), 6);
        js_object_set_field_by_name(options.get_raw_mut_ptr(), key, signal.get_nanbox_f64());
        let options = f64::from_bits(JSValue::object_ptr(options.get_raw_mut_ptr::<u8>()).bits());
        POINT.set(Some(point));
        let returned =
            js_readable_stream_pipe_to(stream_value(readable.id()), sink.get_nanbox_f64(), options);
        assert!(
            POINT.get().is_none(),
            "the pipe reaches the collection point"
        );
        assert_eq!(
            js_value_is_promise(box_promise(returned)),
            1,
            "a live promise"
        );
        let pipe = scope.root_raw_mut_ptr(returned);
        js_promise_mark_internally_handled(pipe.get_raw_mut_ptr());
        js_promise_run_microtasks();
        assert_eq!(
            js_promise_state(pipe.get_raw_mut_ptr()),
            0,
            "the pipe waits"
        );
        js_abort_controller_abort(controller.get_raw_mut_ptr());
        js_promise_run_microtasks();
        assert_eq!(
            js_promise_state(pipe.get_raw_mut_ptr()),
            2,
            "the listener sits on the live signal"
        );
        assert!(
            rs_rec(RsRef(readable.id()))
                .unwrap()
                .reader_handle()
                .is_none(),
            "the abort releases the live reader"
        );
    });
}

#[test]
fn pipe_signal_survives_the_promise_allocation() {
    check_pipe_signal(Point::PromiseBirth);
}

#[test]
fn pipe_signal_and_promise_survive_the_listener_allocation() {
    check_pipe_signal(Point::PipeClosure);
}

extern "C" fn record_reason(_: *const ClosureHeader, _: JsThis, reason: f64) -> f64 {
    SEEN.set(reason.to_bits());
    UNDEFINED
}

fn reason_recorder() -> i64 {
    js_closure_alloc(
        perry_runtime::fn_info!(record_reason, 1; with_declared(1)),
        0,
    ) as i64
}

/// The sink's abort() (or the source's cancel()) gets the reason, read back
/// after the answer's promise moved it.
fn check_reason_across_promise(act: impl FnOnce(f64) -> *mut Promise) {
    moving_test(|scope| {
        SEEN.set(0);
        let reason = scope.root_nanbox_f64(box_promise(js_promise_new()));
        POINT.set(Some(Point::PromiseBirth));
        let answer = scope.root_raw_mut_ptr(act(reason.get_nanbox_f64()));
        assert!(
            POINT.get().is_none(),
            "the answer's promise is a collection point"
        );
        js_promise_run_microtasks();
        assert_eq!(SEEN.get(), reason.get_nanbox_u64(), "the moved reason");
        assert_eq!(js_promise_state(answer.get_raw_mut_ptr()), 1);
    });
}

#[test]
fn abort_reason_survives_the_promise_allocation() {
    check_reason_across_promise(|reason| unsafe {
        let id = alloc_writable(0, 0, reason_recorder(), 1.0);
        js_writable_stream_abort(stream_value(id), reason)
    });
}

#[test]
fn cancel_reason_survives_the_promise_allocation() {
    check_reason_across_promise(|reason| unsafe {
        let id = alloc_readable(0, 0, reason_recorder(), 1.0);
        js_readable_stream_cancel(stream_value(id), reason)
    });
}

/// A closure whose first capture is `value`.
unsafe fn capturing(info: *const JsFunctionInfo, value: f64) -> i64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let closure = js_closure_alloc(info, 1);
    js_closure_set_capture_ptr(closure, 0, value.get_nanbox_u64() as i64);
    closure as i64
}

extern "C" fn return_capture(closure: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
    f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64)
}

extern "C" fn throw_capture(closure: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
    perry_runtime::exception::throw_program_value(f64::from_bits(js_closure_get_capture_ptr(
        closure, 0,
    ) as u64))
}

/// A sink's abort() or a source's cancel() that returns `value`.
unsafe fn returning(value: f64) -> i64 {
    let info = perry_runtime::fn_info!(return_capture, 1; with_declared(1));
    capturing(info, value)
}

/// A sink's abort() or a source's cancel() that throws `value`.
unsafe fn throwing(value: f64) -> i64 {
    let info = perry_runtime::fn_info!(throw_capture, 1; with_declared(1));
    capturing(info, value)
}

type Rooted<'s> = perry_runtime::gc::RuntimeHandle<'s>;

/// A new object behind a root: a reason or an error a collection moves.
fn moving_value(scope: &RuntimeHandleScope) -> Rooted<'_> {
    scope.root_nanbox_f64(box_promise(internal_promise()))
}

/// Run `act` with a collection at `point`. The promise it returns is live.
unsafe fn answer_across<'s>(
    scope: &'s RuntimeHandleScope,
    point: Point,
    act: impl FnOnce() -> *mut Promise,
) -> Rooted<'s> {
    POINT.set(Some(point));
    let returned = act();
    assert!(POINT.get().is_none(), "the call reaches the point");
    assert_eq!(
        js_value_is_promise(box_promise(returned)),
        1,
        "a live promise"
    );
    let answer = scope.root_raw_mut_ptr(returned);
    js_promise_mark_internally_handled(answer.get_raw_mut_ptr());
    answer
}

fn assert_resolved(promise: &Rooted<'_>, what: &str) {
    assert_eq!(js_promise_state(promise.get_raw_mut_ptr()), 1, "{what}");
}

fn assert_rejected(promise: &Rooted<'_>, reason: &Rooted<'_>, what: &str) {
    assert_eq!(js_promise_state(promise.get_raw_mut_ptr()), 2, "{what}");
    assert_eq!(
        js_promise_reason(promise.get_raw_mut_ptr()).to_bits(),
        reason.get_nanbox_u64(),
        "{what}: the moved reason"
    );
}

/// The answer follows the action promise: pending until it settles.
unsafe fn assert_follows(answer: &Rooted<'_>, action: &Rooted<'_>) {
    js_promise_run_microtasks();
    assert_eq!(
        js_promise_state(answer.get_raw_mut_ptr()),
        0,
        "the answer waits for the action"
    );
    let promise = js_nanbox_get_pointer(action.get_nanbox_f64()) as *mut Promise;
    js_promise_resolve(promise, UNDEFINED);
    js_promise_run_microtasks();
    assert_resolved(answer, "the answer follows the action");
}

/// cancel() with a read pending: closing the read allocates its result.
unsafe fn cancel_across_pending_read<'s>(
    scope: &'s RuntimeHandleScope,
    readable: usize,
) -> Rooted<'s> {
    let readable = state::Held::new(scope, readable);
    let reader = scope.root_nanbox_f64(js_readable_stream_get_reader(stream_value(readable.id())));
    let read = scope.root_raw_mut_ptr(js_reader_read(reader.get_nanbox_f64()));
    let answer = answer_across(scope, Point::IterResult, || {
        js_reader_cancel(reader.get_nanbox_f64(), UNDEFINED)
    });
    js_promise_run_microtasks();
    assert_resolved(&read, "the pending read ends");
    answer
}

#[test]
fn cancel_action_and_answer_survive_the_pending_read() {
    moving_test(|scope| unsafe {
        let action = moving_value(scope);
        let id = alloc_readable(0, 0, returning(action.get_nanbox_f64()), 1.0);
        let answer = cancel_across_pending_read(scope, id);
        assert_follows(&answer, &action);
    });
}

#[test]
fn cancel_error_and_answer_survive_the_pending_read() {
    moving_test(|scope| unsafe {
        let error = moving_value(scope);
        let id = alloc_readable(0, 0, throwing(error.get_nanbox_f64()), 1.0);
        let answer = cancel_across_pending_read(scope, id);
        assert_rejected(&answer, &error, "the answer");
    });
}

#[test]
fn cancel_of_transform_readable_survives_the_pending_read() {
    moving_test(|scope| unsafe {
        let transform =
            js_transform_stream_new(UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED);
        let id = stream_id(js_transform_stream_readable(transform));
        let answer = cancel_across_pending_read(scope, id);
        assert_resolved(&answer, "the answer follows the writable's abort");
    });
}

#[test]
fn cancel_answer_survives_its_resolution() {
    moving_test(|scope| unsafe {
        let id = alloc_readable(0, 0, 0, 1.0);
        let answer = answer_across(scope, Point::Resolution, || {
            js_readable_stream_cancel(stream_value(id), UNDEFINED)
        });
        assert_resolved(&answer, "the answer");
    });
}

#[test]
fn cancel_answer_survives_its_rejection() {
    moving_test(|scope| unsafe {
        let error = moving_value(scope);
        let id = alloc_readable(0, 0, throwing(error.get_nanbox_f64()), 1.0);
        let answer = answer_across(scope, Point::Rejection, || {
            js_readable_stream_cancel(stream_value(id), UNDEFINED)
        });
        assert_rejected(&answer, &error, "the answer");
    });
}

#[test]
fn cancel_of_unknown_reader_survives_its_resolution() {
    moving_test(|scope| unsafe {
        let answer = answer_across(scope, Point::Resolution, || {
            js_reader_cancel(UNDEFINED, UNDEFINED)
        });
        assert_resolved(&answer, "the answer");
    });
}

/// A sink with a write in flight and a close request behind it, aborted with
/// a collection at the first rejection. Returns the answer; the writer's
/// closed promise and the close request reject with the moved reason.
unsafe fn abort_across_rejection<'s>(
    scope: &'s RuntimeHandleScope,
    abort: impl FnOnce() -> i64,
) -> Rooted<'s> {
    let write = moving_value(scope);
    let abort = scope.root_raw_mut_ptr(abort() as *mut ClosureHeader);
    let write = returning(write.get_nanbox_f64());
    let id = alloc_writable(
        write,
        0,
        abort.get_raw_mut_ptr::<ClosureHeader>() as i64,
        1.0,
    );
    let writer = js_writable_stream_get_writer(stream_value(id));
    js_promise_mark_internally_handled(js_writer_write(writer, 1.0));
    let close = scope.root_raw_mut_ptr(js_writer_close(writer));
    js_promise_mark_internally_handled(close.get_raw_mut_ptr());
    let closed = scope.root_raw_mut_ptr(js_writer_closed(writer));
    let reason = moving_value(scope);
    let answer = answer_across(scope, Point::Rejection, || {
        js_writer_abort(writer, reason.get_nanbox_f64())
    });
    assert_rejected(&closed, &reason, "closed");
    assert_rejected(&close, &reason, "the close request");
    answer
}

#[test]
fn abort_values_survive_the_rejected_answer() {
    moving_test(|scope| unsafe {
        let error = moving_value(scope);
        let answer = abort_across_rejection(scope, || throwing(error.get_nanbox_f64()));
        assert_rejected(&answer, &error, "the answer");
    });
}

#[test]
fn abort_action_survives_the_rejected_closed_promise() {
    moving_test(|scope| unsafe {
        let action = moving_value(scope);
        let answer = abort_across_rejection(scope, || returning(action.get_nanbox_f64()));
        assert_follows(&answer, &action);
    });
}

#[test]
fn abort_answer_survives_its_resolution() {
    moving_test(|scope| unsafe {
        let id = alloc_writable(0, 0, 0, 1.0);
        let answer = answer_across(scope, Point::Resolution, || {
            js_writable_stream_abort(stream_value(id), UNDEFINED)
        });
        assert_resolved(&answer, "the answer");
    });
}

#[test]
fn abort_of_closed_writable_survives_its_resolution() {
    moving_test(|scope| unsafe {
        let id = alloc_writable(0, 0, 0, 1.0);
        ws_rec(WsRef(id)).unwrap().state = WritableState::Closed;
        let answer = answer_across(scope, Point::Resolution, || {
            js_writable_stream_abort(stream_value(id), UNDEFINED)
        });
        assert_resolved(&answer, "the answer");
    });
}

#[test]
fn aborted_transform_writes_survive_each_rejection() {
    moving_test(|scope| unsafe {
        let transform =
            js_transform_stream_new(UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED);
        let writable = stream_id(js_transform_stream_writable(transform));
        // No read demand yet: both writes wait as deferred jobs.
        let writes = [1.0, 2.0].map(|chunk| {
            let write = super::transform::transform_write(writable, chunk);
            js_promise_mark_internally_handled(write);
            scope.root_raw_mut_ptr(write)
        });
        let reason = moving_value(scope);
        js_writable_stream_abort(stream_value(writable), reason.get_nanbox_f64());
        POINT.set(Some(Point::Rejection));
        js_promise_run_microtasks();
        assert!(POINT.get().is_none(), "the abort reaches the point");
        assert_rejected(&writes[0], &reason, "the first write");
        assert_rejected(&writes[1], &reason, "the second write");
    });
}

#[test]
fn abort_of_transform_keeps_the_reason_for_waiting_writes() {
    moving_test(|scope| unsafe {
        let transform =
            js_transform_stream_new(UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED, UNDEFINED);
        let writable = stream_id(js_transform_stream_writable(transform));
        let write = scope.root_raw_mut_ptr(super::transform::transform_write(writable, 1.0));
        js_promise_mark_internally_handled(write.get_raw_mut_ptr());
        let reason = moving_value(scope);
        // The closed promise rejects first, the waiting write after it.
        answer_across(scope, Point::Rejection, || {
            js_writable_stream_abort(stream_value(writable), reason.get_nanbox_f64())
        });
        js_promise_run_microtasks();
        assert_rejected(&write, &reason, "the waiting write");
    });
}

/// An abort that waits for a running transform(): its answer and its reason
/// survive a collection during the wait and one at the first settle.
#[test]
fn abort_waiting_for_a_transform_keeps_its_answer_and_reason() {
    moving_test(|scope| unsafe {
        let running = scope.root_raw_mut_ptr(js_promise_new());
        let transform = js_transform_stream_new(
            UNDEFINED,
            perry_runtime::value::js_nanbox_pointer(returning(box_promise(
                running.get_raw_mut_ptr(),
            ))),
            UNDEFINED,
            UNDEFINED,
            UNDEFINED,
        );
        let readable = js_transform_stream_readable(transform);
        let reader = scope.root_nanbox_f64(js_readable_stream_get_reader(readable));
        let read = scope.root_raw_mut_ptr(js_reader_read(reader.get_nanbox_f64()));
        js_promise_mark_internally_handled(read.get_raw_mut_ptr());
        let writer = js_writable_stream_get_writer(js_transform_stream_writable(transform));
        let closed = scope.root_raw_mut_ptr(js_writer_closed(writer));
        js_promise_mark_internally_handled(closed.get_raw_mut_ptr());
        let write = scope.root_raw_mut_ptr(js_writer_write(writer, 1.0));
        js_promise_run_microtasks();
        let reason = moving_value(scope);
        let answer = scope.root_raw_mut_ptr(js_writer_abort(writer, reason.get_nanbox_f64()));
        perry_runtime::arena::gc_collect_minor_poisoning_from_space();
        for promise in [&answer, &closed, &read, &write] {
            assert_eq!(js_promise_state(promise.get_raw_mut_ptr()), 0);
        }
        js_promise_resolve(running.get_raw_mut_ptr(), UNDEFINED);
        POINT.set(Some(Point::Rejection));
        js_promise_run_microtasks();
        assert_resolved(&write, "the write");
        assert_resolved(&answer, "the abort");
        assert_rejected(&read, &reason, "the read");
        assert_rejected(&closed, &reason, "closed");
    });
}

/// A flush() that fails, with a collection at the first rejection: the root
/// scan takes the writable registry's lock, so none may be held there.
#[test]
fn failed_flush_settles_every_promise_across_a_collection() {
    moving_test(|scope| unsafe {
        let error = moving_value(scope);
        let failed = scope.root_raw_mut_ptr(js_promise_rejected(error.get_nanbox_f64()));
        js_promise_mark_internally_handled(failed.get_raw_mut_ptr());
        let flush = returning(box_promise(failed.get_raw_mut_ptr()));
        let transform = js_transform_stream_new(
            UNDEFINED,
            UNDEFINED,
            perry_runtime::value::js_nanbox_pointer(flush),
            UNDEFINED,
            UNDEFINED,
        );
        let readable = js_transform_stream_readable(transform);
        let reader = scope.root_nanbox_f64(js_readable_stream_get_reader(readable));
        let read = scope.root_raw_mut_ptr(js_reader_read(reader.get_nanbox_f64()));
        js_promise_mark_internally_handled(read.get_raw_mut_ptr());
        let writer = js_writable_stream_get_writer(js_transform_stream_writable(transform));
        let closed = scope.root_raw_mut_ptr(js_writer_closed(writer));
        let answer = answer_across(scope, Point::Rejection, || js_writer_close(writer));
        assert_rejected(&answer, &error, "the close request");
        assert_rejected(&closed, &error, "closed");
        assert_rejected(&read, &error, "the read");
    });
}

/// Cancelling both branches: the source's cancel() and both answers survive a
/// collection at `point`.
fn check_tee_cancel(point: Point) {
    moving_test(|scope| unsafe {
        let error = moving_value(scope);
        let id = alloc_readable(0, 0, throwing(error.get_nanbox_f64()), 1.0);
        let branches = js_readable_stream_tee(stream_value(id));
        let branches = scope.root_nanbox_f64(branches);
        let branch = |i| {
            let array = js_nanbox_get_pointer(branches.get_nanbox_f64()) as *const ArrayHeader;
            f64::from_bits(js_array_get(array, i).bits())
        };
        let first = scope.root_raw_mut_ptr(js_readable_stream_cancel(branch(0), 1.0));
        js_promise_mark_internally_handled(first.get_raw_mut_ptr());
        assert_eq!(js_promise_state(first.get_raw_mut_ptr()), 0);
        let second = answer_across(scope, point, || js_readable_stream_cancel(branch(1), 2.0));
        assert_rejected(&first, &error, "the first branch's answer");
        assert_rejected(&second, &error, "the second branch's answer");
    });
}

#[test]
fn tee_cancel_survives_the_promise_allocation() {
    check_tee_cancel(Point::PromiseBirth);
}

#[test]
fn tee_cancel_survives_its_rejection() {
    check_tee_cancel(Point::Rejection);
}

/// The writable and the readable side of a native transform (`TextEncoderStream`).
unsafe fn native_sides<'s>(scope: &'s RuntimeHandleScope, object: f64) -> (usize, state::Held<'s>) {
    let side = |name: &[u8]| perry_runtime::value::js_get_property(object, name.as_ptr() as i64, 8);
    let writable = stream_id(side(b"writable"));
    assert!(ws_rec(WsRef(writable)).unwrap().state == WritableState::Writable);
    (
        writable,
        state::Held::new(scope, stream_id(side(b"readable"))),
    )
}

#[test]
fn native_transform_write_survives_its_resolution() {
    moving_test(|scope| unsafe {
        let encoder = js_stream_web_text_encoder_stream_new();
        let (writable, readable) = native_sides(scope, encoder);
        let answer = answer_across(scope, Point::Resolution, || {
            super::transform::transform_write(writable, 1.0)
        });
        assert_resolved(&answer, "the write");
        assert_eq!(rs_rec(RsRef(readable.id())).unwrap().chunk_count(), 1);
    });
}

#[test]
fn native_transform_write_survives_its_rejection() {
    moving_test(|scope| unsafe {
        let decoder = js_stream_web_text_decoder_stream_new(UNDEFINED, UNDEFINED);
        let (writable, readable) = native_sides(scope, decoder);
        // A number is no buffer source: the decoder refuses the chunk.
        let answer = answer_across(scope, Point::Rejection, || {
            super::transform::transform_write(writable, 1.0)
        });
        let error = rs_rec(RsRef(readable.id())).unwrap().error_value();
        let error = scope.root_nanbox_u64(error);
        assert_rejected(&answer, &error, "the write");
    });
}

#[test]
fn read_of_released_reader_rejects_the_live_promise() {
    moving_test(|scope| unsafe {
        let id = alloc_readable(0, 0, 0, 1.0);
        let reader = scope.root_nanbox_f64(js_readable_stream_get_reader(stream_value(id)));
        js_reader_release_lock(reader.get_nanbox_f64());
        check_type_error_rejection(scope, || js_reader_read(reader.get_nanbox_f64()));
    });
}
