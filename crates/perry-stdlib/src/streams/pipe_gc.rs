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
}

thread_local! {
    static POINT: Cell<Option<Point>> = const { Cell::new(None) };
    static SEEN: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn collect_at(point: Point) {
    if POINT.get() == Some(point) {
        POINT.set(None);
        gc::gc_collect_minor();
    }
}

/// Collect the next time `point` is reached on this thread.
pub(crate) fn arm(point: Point) {
    POINT.set(Some(point));
}

pub(crate) fn armed() -> bool {
    POINT.get().is_some()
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
        gc::gc_collect_minor();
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
