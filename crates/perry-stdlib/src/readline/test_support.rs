use super::*;
use std::sync::{Mutex, MutexGuard};

static TEST_LOCK: Mutex<()> = Mutex::new(());
thread_local! {
    pub(super) static DATA_COUNT: RefCell<usize> = const { RefCell::new(0) };
    /// Bytes of a pending-line buffer that `take_lines` searched or moved.
    pub(super) static LINE_BUFFER_BYTES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    pub(super) static KEYPRESS_NAMES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn count_line_buffer_bytes(bytes: usize) {
    LINE_BUFFER_BYTES.set(LINE_BUFFER_BYTES.get() + bytes as u32);
}

pub(super) fn test_inject_line(line: &str) {
    PENDING_LINES.lock().unwrap().push((line.to_string(), true));
}

pub(super) fn test_inject_chunk(chunk: &[u8]) {
    PENDING_DATA.lock().unwrap().push(chunk.to_vec());
}

extern "C" fn count_data_callback(
    _closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _chunk: f64,
) -> f64 {
    DATA_COUNT.with(|count| *count.borrow_mut() += 1);
    undefined()
}

pub(super) fn data_counter_callback() -> i64 {
    js_closure_alloc(perry_runtime::fn_info!(count_data_callback, 1), 0) as i64
}

extern "C" fn count_readable_callback(
    _closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    DATA_COUNT.with(|count| *count.borrow_mut() += 1);
    undefined()
}

extern "C" fn record_line_callback(
    _closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    line: f64,
) -> f64 {
    KEYPRESS_NAMES.with(|names| names.borrow_mut().push(value_to_string(line)));
    undefined()
}

pub(super) fn line_recorder_callback() -> i64 {
    js_closure_alloc(perry_runtime::fn_info!(record_line_callback, 1), 0) as i64
}

pub(super) fn readable_counter_callback() -> i64 {
    js_closure_alloc(perry_runtime::fn_info!(count_readable_callback, 0), 0) as i64
}

extern "C" fn record_keypress_callback(
    _closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    _seq: f64,
    key_obj: f64,
) -> f64 {
    let name = object_field(key_obj, b"name")
        .map(value_to_string)
        .unwrap_or_default();
    KEYPRESS_NAMES.with(|names| names.borrow_mut().push(name));
    undefined()
}

pub(super) fn keypress_recorder_callback() -> i64 {
    js_closure_alloc(perry_runtime::fn_info!(record_keypress_callback, 2), 0) as i64
}

pub(super) fn event_name(name: &str) -> *mut StringHeader {
    js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

pub(super) fn reset() -> MutexGuard<'static, ()> {
    let guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    crate::test_runtime::initialize();
    DATA_COUNT.with(|count| *count.borrow_mut() = 0);
    KEYPRESS_NAMES.with(|names| names.borrow_mut().clear());
    if let Ok(mut v) = DATA_CALLBACKS.lock() {
        v.clear();
    }
    if let Ok(mut v) = KEYPRESS_CALLBACKS.lock() {
        v.clear();
    }
    if let Ok(mut v) = READABLE_CALLBACKS.lock() {
        v.clear();
    }
    if let Ok(mut v) = STDIN_END_CALLBACKS.lock() {
        v.clear();
    }
    STDIN_PULL_MODE.store(false, Ordering::Release);
    PENDING_LINES.lock().unwrap().clear();
    PENDING_INPUT.lock().unwrap().clear();
    PENDING_LINE_BYTES.lock().unwrap().clear();
    PENDING_DATA.lock().unwrap().clear();
    PENDING_ESCAPE.lock().unwrap().clear();
    *PENDING_ESCAPE_DEADLINE.lock().unwrap() = None;
    EOF_REACHED.store(false, Ordering::Release);
    STDIN_END_FIRED.store(false, Ordering::Release);
    READABLE_EOF_NOTIFIED.store(false, Ordering::Release);
    STDIN_PAUSED.store(false, Ordering::Release);
    STDIN_REFED.store(true, Ordering::Release);
    STDIN_DESTROYED.store(false, Ordering::Release);
    RAW_MODE.store(false, Ordering::Release);
    STDIN_DATA_FLOWING.store(false, Ordering::Release);
    READLINE_INTERFACES.with(|interfaces| interfaces.borrow_mut().clear());
    READER_STARTED.store(false, Ordering::Release);
    // `js_readline_stdin_destroy` also latches the runtime's process-global
    // stdin detach flag, which `js_readline_has_active` consults first.
    perry_runtime::os::reset_process_stdin_liveness_for_tests();
    guard
}

/// An `end` listener that collects: at EOF the registry gave up its list.
extern "C" fn collecting_end_callback(
    _closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    DATA_COUNT.with(|count| *count.borrow_mut() += 1);
    perry_runtime::gc::js_gc_collect();
    undefined()
}

/// A cell of its own per call: the body reads a capture.
pub(super) fn collecting_end_listener() -> i64 {
    let closure = js_closure_alloc(perry_runtime::fn_info!(collecting_end_callback, 0), 1);
    perry_runtime::closure::js_closure_set_capture_f64(closure, 0, 1.0);
    closure as i64
}
