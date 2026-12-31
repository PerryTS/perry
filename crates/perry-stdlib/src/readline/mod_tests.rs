//! Unit tests for the readline/stdin module.
//!
//! Split out of `mod.rs` to keep it under the 2,000-line file gate.

use super::test_support::*;
use super::*;

struct PoisonedHeapGuard;

impl PoisonedHeapGuard {
    fn new() -> Self {
        // Compiled programs initialize the runtime-handle scanner at startup.
        // This standalone crate test must do the equivalent before collecting.
        perry_runtime::gc::gc_init();
        perry_runtime::gc::testing::poison();
        perry_runtime::gc::js_gc_write_barriers_emitted(1);
        Self
    }
}

impl Drop for PoisonedHeapGuard {
    fn drop(&mut self) {
        perry_runtime::gc::js_gc_write_barriers_emitted(0);
    }
}

#[test]
fn close_without_callbacks_is_noop() {
    let _g = reset();
    let h = js_readline_create_interface(0.0);
    assert_eq!(h, STDIN_READLINE_HANDLE);
    js_readline_close(h);
    assert!(STDIN_PAUSED.load(Ordering::Acquire));
    assert!(!EOF_REACHED.load(Ordering::Acquire));
    test_inject_line("late");
    assert_eq!(js_readline_process_pending(), 0);
    assert_eq!(PENDING_LINES.lock().unwrap().len(), 1);
    assert_eq!(js_readline_has_active(), 0);
    assert_eq!(js_readline_process_pending(), 0);
}

#[test]
fn stdin_close_pauses_delivery_until_explicit_resume() {
    let _g = reset();
    let h = js_readline_create_interface(0.0);
    let event = event_name("data");
    let cb = data_counter_callback();
    let _ = js_readline_stdin_on(event, cb);

    js_readline_close(h);
    test_inject_chunk(b"late");
    assert_eq!(js_readline_process_pending(), 0);
    assert_eq!(PENDING_DATA.lock().unwrap().len(), 1);
    assert!(!EOF_REACHED.load(Ordering::Acquire));

    let _ = js_readline_stdin_resume();
    assert_eq!(js_readline_process_pending(), 1);
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
}

#[test]
fn new_stdin_interface_resumes_after_previous_interface_closed() {
    let _g = reset();
    let first = js_readline_create_interface(0.0);
    js_readline_close(first);
    assert!(STDIN_PAUSED.load(Ordering::Acquire));

    let second = js_readline_create_interface(0.0);
    assert_eq!(second, STDIN_READLINE_HANDLE);
    assert!(!STDIN_PAUSED.load(Ordering::Acquire));
    assert!(!EOF_REACHED.load(Ordering::Acquire));
}

#[test]
fn repeated_custom_close_does_not_mutate_stdin_state() {
    let _g = reset();
    let handle = allocate_interface(ReadlineInterfaceState::new(
        undefined(),
        undefined(),
        String::new(),
        false,
        true,
    ));
    let stdin = js_readline_create_interface(0.0);

    js_readline_close(handle);
    assert!(!EOF_REACHED.load(Ordering::Acquire));
    assert_eq!(with_interface(stdin, |state| state.closed), Some(false));

    js_readline_close(handle);
    assert!(!EOF_REACHED.load(Ordering::Acquire));
    assert_eq!(with_interface(stdin, |state| state.closed), Some(false));
}

#[test]
fn injected_line_drains_via_test_helper() {
    let _g = reset();
    test_inject_line("hello");
    // No callback registered → drain consumes the line silently and
    // reports 0 callbacks fired.
    assert_eq!(js_readline_process_pending(), 0);
    assert_eq!(PENDING_LINES.lock().unwrap().len(), 0);
}

/// Every `process.stdin.on("end", …)` listener must fire, not just the
/// last one registered.
///
/// Claude Code registers three `stdin.on("end")` handlers; if the one that
/// resolves its read-stdin promise is dropped, the process exits
/// 0 having printed nothing.
#[test]
fn every_stdin_end_listener_fires() {
    let _g = reset();
    let a = data_counter_callback();
    let b = data_counter_callback();
    let c = data_counter_callback();
    for cb in [a, b, c] {
        js_readline_stdin_on(event_name("end"), cb);
    }
    assert_eq!(
        STDIN_END_CALLBACKS.lock().map(|v| v.len()).unwrap_or(0),
        3,
        "all three end listeners must be retained"
    );
    EOF_REACHED.store(true, Ordering::Release);
    js_readline_process_pending();
    assert_eq!(
        DATA_COUNT.with(|n| *n.borrow()),
        3,
        "each registered end listener must be invoked exactly once"
    );
}

/// The PROVIDER path — `stdin_on_op` / `stdin_off_op` — must handle
/// `end`/`close` too, not just the syntactic `js_readline_stdin_on` extern
/// that `every_stdin_end_listener_fires` above covers.
///
/// The provider is what the stdin object's native `on`/`once`/`addListener`
/// delegate to, i.e. every registration that is NOT codegen's literal
/// `process.stdin.x(…)` shape: an alias, or stdin passed as a parameter.
/// Claude Code's print-mode reader is the parameter form — `X71(process.stdin,
/// 3000)` then `stream.once("end", …)` inside — so without these arms its
/// `race(once("end"), timeout(3000))` can never resolve via `end` and
/// `echo hi | claude -p …` never completes.
///
/// These two tests guard arms that have now been lost twice, which is why they
/// assert the provider entry points directly rather than going through the
/// extern.
#[test]
fn provider_path_registers_end_listeners() {
    let _g = reset();
    let a = data_counter_callback();
    let b = data_counter_callback();
    stdin_on_op(b"end".as_ptr(), 3, a, 0);
    stdin_on_op(b"close".as_ptr(), 5, b, 1);
    assert_eq!(
        STDIN_END_CALLBACKS.lock().map(|v| v.len()).unwrap_or(0),
        2,
        "aliased end/close registrations must reach the end-listener list"
    );
    EOF_REACHED.store(true, Ordering::Release);
    js_readline_process_pending();
    assert_eq!(
        DATA_COUNT.with(|n| *n.borrow()),
        2,
        "listeners registered through the provider must fire at EOF"
    );
}

#[test]
fn provider_path_removes_end_listeners() {
    let _g = reset();
    let cb = data_counter_callback();
    stdin_on_op(b"end".as_ptr(), 3, cb, 0);
    stdin_off_op(b"end".as_ptr(), 3, cb);
    assert_eq!(
        STDIN_END_CALLBACKS.lock().map(|v| v.len()).unwrap_or(0),
        0,
        "removing an aliased end listener must clear it"
    );
}

#[test]
fn listeners_provider_roots_readable_snapshot_across_array_allocation() {
    let _g = reset();
    let _gc = PoisonedHeapGuard::new();
    ensure_gc_scanner_registered();

    let before = readable_counter_callback();
    stdin_on_op(b"readable".as_ptr(), 8, before, 0);
    let snapshot = stdin_listener_snapshot(b"readable".as_ptr(), 8);
    let listeners = listener_array_from_snapshot_impl(snapshot, || {
        perry_runtime::gc::testing::collect_rooted_only(1);
    });

    let current = READABLE_CALLBACKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())[0]
        .cb;
    assert!(
        perry_runtime::gc::testing::kept(current, before),
        "the collection must reach the callback through its registry"
    );

    let array = JSValue::from_bits(listeners.to_bits())
        .as_pointer::<perry_runtime::array::ArrayHeader>()
        as *mut perry_runtime::array::ArrayHeader;
    let returned = perry_runtime::array::js_array_get_f64(array, 0);
    let returned = JSValue::from_bits(returned.to_bits()).as_pointer::<ClosureHeader>() as i64;
    assert_eq!(
        returned, current,
        "listeners() must return the collector-rewritten callback, not its stale snapshot"
    );
}

/// An `on("readable")` listener puts stdin in paused/pull mode, where the
/// fd-0 reader must buffer bytes for `process.stdin.read()` instead of
/// routing them to readline's line queue (which `read()` never drains).
#[test]
fn readable_listener_enables_pull_mode() {
    let _g = reset();
    assert!(!STDIN_PULL_MODE.load(Ordering::Acquire));
    let cb = readable_counter_callback();
    js_readline_stdin_on(event_name("readable"), cb);
    assert!(
        STDIN_PULL_MODE.load(Ordering::Acquire),
        "a readable listener must switch the reader into pull mode"
    );
    js_readline_stdin_remove_listener(event_name("readable"), cb);
    assert!(
        !STDIN_PULL_MODE.load(Ordering::Acquire),
        "removing the last readable listener must leave pull mode"
    );
}

#[test]
fn has_active_reflects_state() {
    let _g = reset();
    EOF_REACHED.store(true, Ordering::Release);
    assert_eq!(js_readline_has_active(), 0);
    test_inject_line("x");
    assert_eq!(js_readline_has_active(), 1);
    PENDING_LINES.lock().unwrap().clear();
    assert_eq!(js_readline_has_active(), 0);
}

#[test]
fn injected_chunk_drains_via_data_queue() {
    let _g = reset();
    test_inject_chunk(b"a");
    // No data callback registered → drain consumes silently.
    assert_eq!(js_readline_process_pending(), 0);
    assert_eq!(PENDING_DATA.lock().unwrap().len(), 0);
}

#[test]
fn stdin_remove_listener_detaches_data_callback() {
    let _g = reset();
    let event = event_name("data");
    // Allocate the event string before the raw callback pointer. The real
    // JS caller roots both arguments; this unit test must not leave its
    // freshly allocated closure unrooted across `event_name`.
    let cb = data_counter_callback();
    let _ = js_readline_stdin_on(event, cb);
    let _ = js_readline_stdin_remove_listener(event, cb);
    test_inject_chunk(b"x");
    assert_eq!(js_readline_process_pending(), 0);
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 0));
    assert_eq!(js_readline_has_active(), 0);
}

#[test]
fn stdin_pause_resume_gates_data_dispatch() {
    let _g = reset();
    let event = event_name("data");
    let cb = data_counter_callback();
    let _ = js_readline_stdin_on(event, cb);
    let _ = js_readline_stdin_pause();
    test_inject_chunk(b"x");
    assert_eq!(js_readline_process_pending(), 0);
    assert_eq!(PENDING_DATA.lock().unwrap().len(), 1);
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 0));

    let _ = js_readline_stdin_resume();
    assert_eq!(js_readline_process_pending(), 1);
    assert_eq!(PENDING_DATA.lock().unwrap().len(), 0);
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
}

#[test]
fn stdin_data_listener_flows_without_raw_mode() {
    // #5227: a 'data' listener attached in cooked (non-raw) mode must
    // switch stdin into flowing mode and keep the loop alive so the
    // reader can deliver chunks, as raw mode does.
    let _g = reset();
    READER_STARTED.store(true, Ordering::Release);
    assert!(!RAW_MODE.load(Ordering::Acquire));
    assert!(!STDIN_DATA_FLOWING.load(Ordering::Acquire));

    let event = event_name("data");
    let cb = data_counter_callback();
    let _ = js_readline_stdin_on(event, cb);
    assert!(STDIN_DATA_FLOWING.load(Ordering::Acquire));
    // Cooked-mode data listener keeps the event loop alive.
    assert_eq!(js_readline_has_active(), 1);

    // Cooked-mode chunks (delivered by the reader with the newline
    // included) drain to the 'data' callback.
    test_inject_chunk(b"hello world\n");
    assert_eq!(js_readline_process_pending(), 1);
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 1));

    // Removing the last data listener clears flowing mode.
    let _ = js_readline_stdin_remove_listener(event, cb);
    assert!(!STDIN_DATA_FLOWING.load(Ordering::Acquire));
}

#[test]
fn stdin_unref_and_destroy_release_active_state() {
    let _g = reset();
    READER_STARTED.store(true, Ordering::Release);
    RAW_MODE.store(true, Ordering::Release);
    let _ = js_readline_stdin_on(event_name("data"), data_counter_callback());
    assert_eq!(js_readline_has_active(), 1);

    let _ = js_readline_stdin_unref();
    assert_eq!(js_readline_has_active(), 0);

    let _ = js_readline_stdin_ref();
    test_inject_chunk(b"x");
    assert_eq!(js_readline_has_active(), 1);
    let _ = js_readline_stdin_destroy();
    assert_eq!(js_readline_has_active(), 0);
    assert_eq!(PENDING_DATA.lock().unwrap().len(), 0);
    assert!(DATA_CALLBACKS.lock().map(|v| v.is_empty()).unwrap_or(true));
    assert!(STDIN_DESTROYED.load(Ordering::Acquire));
}

#[test]
fn complete_escape_sequence_reassembles_to_single_keypress() {
    // The raw-mode reader queues one byte per chunk, so an arrow key
    // arrives as `\x1b`, `[`, `A` in three chunks. The pump must
    // reassemble them into ONE 'up' keypress, not escape + [ + A.
    let _g = reset();
    let event = event_name("keypress");
    let cb = keypress_recorder_callback();
    let _ = js_readline_stdin_on(event, cb);
    test_inject_chunk(b"\x1b");
    test_inject_chunk(b"[");
    test_inject_chunk(b"A");
    let fired = js_readline_process_pending();
    KEYPRESS_NAMES.with(|names| assert_eq!(*names.borrow(), vec!["up".to_string()]));
    assert_eq!(fired, 1);
}

#[test]
fn split_escape_sequence_reassembles_before_timeout() {
    // ESC can arrive in one read and the rest of an arrow in a later read.
    // The completing bytes cancel the one-shot instead of observing a tick as
    // an implicit timeout and tearing the arrow apart.
    let _g = reset();
    let event = event_name("keypress");
    let cb = keypress_recorder_callback();
    let _ = js_readline_stdin_on(event, cb);
    test_inject_chunk(b"\x1b");
    assert_eq!(js_readline_process_pending(), 0);
    assert!(js_readline_next_wake_ms() > 0.0);
    test_inject_chunk(b"[");
    test_inject_chunk(b"C");
    assert_eq!(js_readline_process_pending(), 1);
    KEYPRESS_NAMES.with(|names| assert_eq!(*names.borrow(), vec!["right".to_string()]));
    assert_eq!(js_readline_next_wake_ms(), -1.0);
}

#[test]
fn bare_escape_flushes_only_after_escape_code_timeout() {
    // A lone ESC can't be distinguished from the start of a sequence. Pump
    // turns before the deadline must leave it held; expiry emits one keypress.
    let _g = reset();
    let event = event_name("keypress");
    let cb = keypress_recorder_callback();
    let _ = js_readline_stdin_on(event, cb);
    test_inject_chunk(b"\x1b");
    assert_eq!(js_readline_process_pending(), 0);
    // The held prefix keeps the loop alive so the flush tick runs.
    assert_eq!(js_readline_has_active(), 1);
    let remaining = js_readline_next_wake_ms();
    assert!((1.0..=500.0).contains(&remaining));
    assert_eq!(js_readline_process_pending(), 0);
    *PENDING_ESCAPE_DEADLINE.lock().unwrap() = Some(Instant::now() - Duration::from_millis(1));
    assert_eq!(js_readline_process_pending(), 1);
    KEYPRESS_NAMES.with(|names| assert_eq!(*names.borrow(), vec!["escape".to_string()]));
    assert_eq!(js_readline_next_wake_ms(), -1.0);
}

#[test]
fn readable_only_fires_with_new_chunks() {
    // A registered 'readable' listener must not be invoked on ticks
    // that delivered no new data (that was a per-tick JS busy loop).
    let _g = reset();
    let event = event_name("readable");
    let cb = readable_counter_callback();
    let _ = js_readline_stdin_on(event, cb);
    assert_eq!(js_readline_process_pending(), 0);
    assert_eq!(js_readline_process_pending(), 0);
    test_inject_chunk(b"x");
    assert_eq!(js_readline_process_pending(), 1);
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    // Queue drained again → quiet ticks stay quiet.
    assert_eq!(js_readline_process_pending(), 0);
}

#[test]
fn raw_mode_toggle_flips_atomic() {
    let _g = reset();
    assert!(!RAW_MODE.load(Ordering::Acquire));
    // Truthy → enable.
    let _ = js_readline_set_raw_mode(f64::from_bits(JSValue::bool(true).bits()));
    assert!(RAW_MODE.load(Ordering::Acquire));
    // Falsy → disable.
    let _ = js_readline_set_raw_mode(f64::from_bits(JSValue::bool(false).bits()));
    assert!(!RAW_MODE.load(Ordering::Acquire));
}

#[test]
fn once_data_listener_fires_for_the_first_chunk_only() {
    use perry_runtime::os::STDIN_LISTENER_ONCE;
    let _g = reset();
    let once = data_counter_callback();
    let persistent = data_counter_callback();
    stdin_on_op(b"data".as_ptr(), 4, once, STDIN_LISTENER_ONCE);
    stdin_on_op(b"data".as_ptr(), 4, persistent, 0);

    test_inject_chunk(b"first");
    test_inject_chunk(b"second");
    assert_eq!(js_readline_process_pending(), 3);
    test_inject_chunk(b"third");
    assert_eq!(js_readline_process_pending(), 1);
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 4));
    let left: Vec<i64> = DATA_CALLBACKS
        .lock()
        .unwrap()
        .iter()
        .map(|l| l.cb)
        .collect();
    assert_eq!(left, [persistent]);
}

/// The last `once` data listener leaves flowing mode when it fires, as
/// `off()` does, and a later chunk of the same drain reaches no listener.
#[test]
fn last_once_data_listener_leaves_flowing_mode() {
    use perry_runtime::os::STDIN_LISTENER_ONCE;
    let _g = reset();
    stdin_on_op(
        b"data".as_ptr(),
        4,
        data_counter_callback(),
        STDIN_LISTENER_ONCE,
    );
    assert!(STDIN_DATA_FLOWING.load(Ordering::Acquire));

    test_inject_chunk(b"first");
    test_inject_chunk(b"second");
    assert_eq!(js_readline_process_pending(), 1);
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    assert!(!STDIN_DATA_FLOWING.load(Ordering::Acquire));
    assert!(DATA_CALLBACKS.lock().unwrap().is_empty());
}

#[test]
fn prepended_listener_goes_first() {
    use perry_runtime::os::{STDIN_LISTENER_ONCE, STDIN_LISTENER_PREPEND};
    let _g = reset();
    let a = readable_counter_callback();
    let b = readable_counter_callback();
    let c = readable_counter_callback();
    stdin_on_op(b"readable".as_ptr(), 8, a, 0);
    stdin_on_op(b"readable".as_ptr(), 8, b, STDIN_LISTENER_PREPEND);
    stdin_on_op(
        b"readable".as_ptr(),
        8,
        c,
        STDIN_LISTENER_PREPEND | STDIN_LISTENER_ONCE,
    );
    let order: Vec<(i64, bool)> = READABLE_CALLBACKS
        .lock()
        .unwrap()
        .iter()
        .map(|l| (l.cb, l.once))
        .collect();
    assert_eq!(order, [(c, true), (b, false), (a, false)]);
}

/// `for await (const line of rl)` over the stdin interface is one more
/// 'line' listener: the pump feeds it (lines that arrive before `next()`
/// buffer), it keeps the loop alive, and stdin EOF ends it. Before, the
/// pump fed only the line/close callbacks, so the iterator never saw a line
/// and the process exited with its `next()` pending.
#[test]
fn stdin_async_iterator_buffers_lines_and_ends_at_eof() {
    let _g = reset();
    let h = js_readline_create_interface(0.0);
    let _iter = js_readline_iterator(h);
    assert_eq!(js_readline_has_active(), 1);
    test_inject_line("a");
    test_inject_line("b");
    assert_eq!(js_readline_process_pending(), 2);
    let buffered = with_interface(h, |s| s.buffered_lines.iter().cloned().collect::<Vec<_>>());
    assert_eq!(buffered, Some(vec!["a".to_string(), "b".to_string()]));
    assert!(!with_interface(h, |s| s.ended).unwrap());
    EOF_REACHED.store(true, Ordering::Release);
    // EOF published but not yet dispatched: the open iterator holds the loop.
    assert_eq!(js_readline_has_active(), 1);
    js_readline_process_pending();
    assert!(with_interface(h, |s| s.ended).unwrap());
    // Buffered lines still drain before `{ done: true }`.
    assert_eq!(with_interface(h, |s| s.buffered_lines.len()), Some(2));
    assert_eq!(js_readline_has_active(), 0);
}

/// `rl.close()` on the stdin interface emits 'close', which ends iteration.
#[test]
fn stdin_close_ends_async_iteration() {
    let _g = reset();
    let h = js_readline_create_interface(0.0);
    let _iter = js_readline_iterator(h);
    assert_eq!(js_readline_has_active(), 1);
    js_readline_close(h);
    assert!(with_interface(h, |s| s.ended).unwrap());
    assert_eq!(js_readline_has_active(), 0);
}

#[test]
fn take_lines_keeps_the_partial_line_across_chunks() {
    let mut pending = String::new();
    assert!(take_lines(&mut pending, "").is_empty());
    assert!(take_lines(&mut pending, "ab").is_empty());
    assert!(take_lines(&mut pending, "c\u{e9}").is_empty());
    assert_eq!(take_lines(&mut pending, "\n\n\u{65e5}"), ["abc\u{e9}", ""]);
    assert_eq!(take_lines(&mut pending, "\u{672c}\r"), Vec::<String>::new());
    assert_eq!(take_lines(&mut pending, "\nx"), ["\u{65e5}\u{672c}"]);
    assert_eq!(take_lines(&mut pending, "\n\r\r\n"), ["x", "\r"]);
    assert_eq!(
        take_lines(&mut pending, "a\rb\u{2028}c"),
        Vec::<String>::new()
    );
    assert_eq!(pending, "a\rb\u{2028}c");
}

/// A chunk of many lines, and a long line in many chunks, each cost time
/// proportional to their bytes.
#[test]
fn take_lines_is_linear_in_the_input() {
    let cost = |chunks: &[&str]| {
        LINE_BUFFER_BYTES.set(0);
        let mut pending = String::new();
        for chunk in chunks {
            take_lines(&mut pending, chunk);
        }
        LINE_BUFFER_BYTES.get() as usize
    };
    let many_lines = "line\n".repeat(1000);
    let spent = cost(&[&many_lines]);
    assert!(spent <= 2 * many_lines.len(), "many lines: {spent}");
    let piece = "x".repeat(64);
    let mut long_line = vec![piece.as_str(); 1000];
    long_line.push("\n");
    let spent = cost(&long_line);
    assert!(spent <= 2 * (64 * 1000 + 1), "long line: {spent}");
}

#[test]
fn a_character_cut_between_chunks_is_decoded_whole() {
    let text = "a\u{f1}\u{20ac}\u{1f600}z".as_bytes();
    for size in 1..=text.len() {
        let mut partial = Vec::new();
        let decoded: String = text
            .chunks(size)
            .map(|chunk| decode_chunk(&mut partial, chunk))
            .collect();
        assert_eq!(decoded.as_bytes(), text, "chunks of {size}");
        assert!(partial.is_empty());
    }
    // Bytes that no later one can complete are not kept.
    let mut partial = Vec::new();
    assert_eq!(
        decode_chunk(&mut partial, b"\xe2(\xff"),
        "\u{fffd}(\u{fffd}"
    );
    assert!(partial.is_empty());
}

#[test]
fn a_once_listener_hears_one_line_and_an_added_one_the_rest() {
    let _g = reset();
    let h = js_readline_create_interface(0.0);
    let (always, once) = (line_recorder_callback(), line_recorder_callback());
    js_readline_on(h, event_name("line"), always);
    js_readline_once(h, event_name("line"), once);
    assert_eq!(js_readline_listener_count(h, event_name("line")), 2.0);
    test_inject_line("a");
    js_readline_process_pending();
    assert_eq!(js_readline_listener_count(h, event_name("line")), 1.0);
    test_inject_line("b");
    js_readline_process_pending();
    KEYPRESS_NAMES.with(|lines| assert_eq!(*lines.borrow(), ["a", "a", "b"]));
}

#[test]
fn pause_and_resume_are_emitted_once_per_change() {
    let _g = reset();
    let h = js_readline_create_interface(0.0);
    js_readline_on(h, event_name("pause"), readable_counter_callback());
    js_readline_on(h, event_name("resume"), readable_counter_callback());
    js_readline_pause(h);
    js_readline_pause(h);
    js_readline_resume(h);
    js_readline_resume(h);
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 2));
}

#[test]
fn a_second_question_leaves_the_first_one_waiting() {
    let _g = reset();
    let h = js_readline_create_interface(0.0);
    let ask = || {
        let answer = perry_runtime::value::js_nanbox_pointer(line_recorder_callback());
        js_readline_question(h, event_name("?"), answer, undefined())
    };
    ask();
    ask();
    test_inject_line("one");
    test_inject_line("two");
    js_readline_process_pending();
    KEYPRESS_NAMES.with(|lines| assert_eq!(*lines.borrow(), ["one"]));
}

extern "C" fn close_on_line(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _line: f64,
) -> f64 {
    js_readline_close(js_closure_get_capture_f64(closure, 0) as i64)
}

#[test]
fn a_close_inside_a_chunk_frees_the_interface_after_its_lines() {
    let _g = reset();
    let none = undefined();
    let state = ReadlineInterfaceState::new(none, none, String::new(), false, true);
    let h = allocate_interface(state);
    let close = js_closure_alloc(perry_runtime::fn_info!(close_on_line, 1), 1);
    js_closure_set_capture_f64(close, 0, h as f64);
    js_readline_on(h, event_name("line"), close as i64);
    js_readline_on(h, event_name("line"), line_recorder_callback());
    js_readline_once(h, event_name("close"), readable_counter_callback());
    append_custom_input(h, boxed_str(b"a\nb\nc\n"));
    KEYPRESS_NAMES.with(|lines| assert_eq!(*lines.borrow(), ["a", "b", "c"]));
    DATA_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    assert!(with_interface(h, |_| ()).is_none());
}

/// At EOF the pump takes the `end` list out of its registry, so nothing but
/// the pump names the listeners while they run: a list on the Rust heap, in a
/// program without root records. Freed cells are poisoned here.
///
/// Red control: `PHEAP_SABOTAGE=nohandles` (held lists are not visited).
#[test]
fn an_end_listener_that_collects_leaves_the_later_ones_callable() {
    let _g = reset();
    let _gc = PoisonedHeapGuard::new();
    ensure_gc_scanner_registered();
    #[inline(never)]
    fn register() {
        for _ in 0..8 {
            js_readline_stdin_on(event_name("end"), collecting_end_listener());
        }
    }
    register();
    EOF_REACHED.store(true, Ordering::Release);
    js_readline_process_pending();
    assert_eq!(DATA_COUNT.with(|n| *n.borrow()), 8);
}
