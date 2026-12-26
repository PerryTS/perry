//! readline module for Perry — Phases 1 & 2 of #347
//!
//! Phase 1: line-buffered stdin reading via `readline.createInterface`:
//!   const rl = readline.createInterface({ input: process.stdin, output: process.stdout });
//!   rl.question("name? ", (answer) => { ... });
//!   rl.on("line", (line) => { ... });
//!   rl.on("close", () => { ... });
//!   rl.close();
//!
//! Phase 2: raw-mode stdin + 'data' / 'keypress' events on `process.stdin`:
//!   process.stdin.setRawMode(true);
//!   process.stdin.on("data", (chunk) => { ... });
//!   process.stdin.on("keypress", (str, key) => {
//!       // key = { name, ctrl, shift, meta, sequence }
//!   });
//!
//! Architecture: perry-runtime owns the single background fd-0 reader and
//! forwards each block here. When raw mode is OFF (default), bytes accumulate
//! into lines or cooked `'data'` chunks. When raw mode is ON, byte chunks are
//! queued immediately for `'data'`/`'keypress'` dispatch. The main event-loop
//! pump classifies each ordered block after synchronous listener changes have
//! settled, then drains both queues via `js_readline_process_pending`.
//!
//! Phase 3 (`tty.isatty`, `process.stdout.columns/rows`, SIGWINCH) is
//! independent of this file.

use std::cell::RefCell;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use perry_runtime::closure::{
    get_valid_func_ptr, js_closure_alloc, js_closure_call0, js_closure_call1, js_closure_call2,
    js_closure_get_capture_f64, js_closure_set_capture_f64, js_native_call_value, ClosureHeader,
};
use perry_runtime::object::{
    js_object_alloc_with_shape, js_object_get_field_by_name_f64, js_object_set_field, ObjectHeader,
};
use perry_runtime::string::{js_string_from_bytes, StringHeader};
use perry_runtime::value::{js_jsvalue_to_string, JSValue};

/// Singleton handle for the legacy stdin-backed readline interface.
const STDIN_READLINE_HANDLE: i64 = 1;

#[derive(Clone)]
struct ReadlineInterfaceState {
    input: f64,
    output: f64,
    prompt: String,
    line: String,
    pending: String,
    line_callback: Option<i64>,
    close_callback: Option<i64>,
    question_callback: Option<i64>,
    terminal: bool,
    closed: bool,
    cursor_cols: i32,
    cursor_rows: i32,
    uses_custom_stream: bool,
    /// Async-iteration state (`for await (const line of rl)`). Activated when
    /// `js_readline_iterator` builds the iterator object. While active, incoming
    /// lines feed the iterator instead of the `'line'` event callback.
    async_iter_active: bool,
    /// The input stream has ended (`'end'`/`'close'` fired): future `next()`
    /// calls resolve to `{ done: true }`.
    ended: bool,
    /// Lines that arrived before the consumer requested them via `next()`.
    buffered_lines: std::collections::VecDeque<String>,
    /// Raw `*mut Promise` for an outstanding `next()` awaiting a line, or 0.
    /// `for await` awaits each `next()` before issuing the next, so at most one
    /// is pending at a time.
    pending_next: usize,
}

impl ReadlineInterfaceState {
    fn new(
        input: f64,
        output: f64,
        prompt: String,
        terminal: bool,
        uses_custom_stream: bool,
    ) -> Self {
        Self {
            input,
            output,
            prompt,
            line: String::new(),
            pending: String::new(),
            line_callback: None,
            close_callback: None,
            question_callback: None,
            terminal,
            closed: false,
            cursor_cols: 0,
            cursor_rows: 0,
            uses_custom_stream,
            async_iter_active: false,
            ended: false,
            buffered_lines: std::collections::VecDeque::new(),
            pending_next: 0,
        }
    }
}

// ---------------------------------------------------------------------------
// Cross-thread state — touched by the reader thread AND the main thread, so
// it MUST be in shared statics, not thread_local. (worker_threads.rs has a
// known latent bug from the same mistake; readline.rs deliberately doesn't
// repeat it.)
// ---------------------------------------------------------------------------

/// Lines waiting for the main thread to dispatch.
static PENDING_LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Ordered blocks received from perry-runtime's sole fd-0 reader. The reader
/// thread deliberately does not classify them: synchronous JS can remove and
/// replace listeners before the next event-loop turn, and Node applies the
/// settled stream mode when it delivers that turn's bytes.
static PENDING_INPUT: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
/// Partial cooked-mode line carried between reads from the runtime-owned fd-0
/// reader. Classification and line splitting happen on the main thread.
static PENDING_LINE_BYTES: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// Raw byte chunks waiting for the main thread to dispatch as 'data' /
/// 'keypress' events.
static PENDING_DATA: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
/// Partial ANSI escape sequence carried across pump ticks: the raw-mode
/// reader queues one byte per chunk, so `\x1b[A` arrives as three chunks
/// and `pump::coalesce_escape_sequences` parks an incomplete prefix here.
static PENDING_ESCAPE: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// One-shot deadline for the escape prefix above. A wake from another timer or
/// producer must not make a held ESC look old enough to flush; only this clock
/// can do that (#9593).
static PENDING_ESCAPE_DEADLINE: Mutex<Option<Instant>> = Mutex::new(None);
/// Node's default `readline.escapeCodeTimeout`.
const ESCAPE_CODE_TIMEOUT: Duration = Duration::from_millis(500);
/// Whether the one-shot `'readable'` EOF notification has been delivered.
static READABLE_EOF_NOTIFIED: AtomicBool = AtomicBool::new(false);
/// `true` when raw mode is enabled — the reader thread checks this
/// between bytes to decide which queue to push to.
static RAW_MODE: AtomicBool = AtomicBool::new(false);
/// Set only when stdin returns EOF. Closing a readline interface pauses its
/// input stream but does not end that stream; `process.stdin.resume()` may
/// consume more bytes afterwards.
static EOF_REACHED: AtomicBool = AtomicBool::new(false);
/// Whether the physical stdin EOF has been dispatched to `end` / `close`
/// listeners. This is separate from `CLOSE_FIRED`: explicitly closing a
/// readline interface fires the interface's `close` event without ending
/// `process.stdin`.
static STDIN_END_FIRED: AtomicBool = AtomicBool::new(false);
/// Whether the background reader thread has been spawned. Atomic
/// (compare_exchange) so we don't accidentally spawn twice if two
/// init paths race on first call.
static READER_STARTED: AtomicBool = AtomicBool::new(false);
/// `process.stdin.pause()` gates raw stdin event dispatch until resume.
static STDIN_PAUSED: AtomicBool = AtomicBool::new(false);
/// Ref/unref mirrors Node's event-loop liveness contract for stdin.
static STDIN_REFED: AtomicBool = AtomicBool::new(true);
/// Destroyed stdin clears listeners/queues and no longer keeps the loop alive.
static STDIN_DESTROYED: AtomicBool = AtomicBool::new(false);
/// Set once a `process.stdin.on('data', …)` listener is registered. The
/// reader thread is on a different OS thread and can't read the main-thread
/// `DATA_CALLBACKS` cell, so this atomic mirror tells it to deliver cooked
/// (non-raw) input as 'data' chunks instead of routing it to the readline
/// 'line' queue. Without it a 'data' listener attached in cooked mode never
/// fires (#5227): bytes accumulate into `PENDING_LINES` that nothing drains.
static STDIN_DATA_FLOWING: AtomicBool = AtomicBool::new(false);

/// `process.stdin` listener lists.
///
/// These are SHARED statics, not `thread_local`. The registration
/// (`process.stdin.on(...)`, called from JS) and the dispatch
/// (`js_readline_process_pending`, invoked through the runtime's
/// `STDLIB_PUMP_FN` slot) do not reliably observe the same thread-local
/// instance: a real app registered an `on("readable")` listener and the pump
/// then drained 8 byte-chunks with an EMPTY callback list, silently discarding
/// every keystroke. A shared list is observed identically from wherever the pump
/// runs. (No GC scanner ever visited these, so sharing them changes no rooting.)
static DATA_CALLBACKS: StdinListeners = Mutex::new(Vec::new());
static KEYPRESS_CALLBACKS: StdinListeners = Mutex::new(Vec::new());
/// `on("readable")` — paused ("pull") mode: the listener takes no argument and
/// the consumer pulls the bytes itself with `process.stdin.read()`.
static READABLE_CALLBACKS: StdinListeners = Mutex::new(Vec::new());

/// `process.stdin.on("end" | "close", …)` listeners.
///
/// Node allows any number of listeners, so this cannot share the single-slot
/// readline `CLOSE_CALLBACK`: a later registration would clobber the one that
/// resolves a program's read-stdin promise.
///
/// A `Vec` keyed like DATA/READABLE_CALLBACKS, fired in registration order.
static STDIN_END_CALLBACKS: StdinListeners = Mutex::new(Vec::new());

pub(crate) use perry_runtime::os::{remove_fired_once, StdinListener, StdinListeners};

/// True while at least one `process.stdin.on("readable", …)` listener is
/// registered — Node's paused ("pull") mode, where bytes are buffered until the
/// consumer calls `read()` rather than pushed to a `data` listener.
///
/// The fd-0 reader consults this the same way it consults `RAW_MODE` /
/// `STDIN_DATA_FLOWING`. Without it, pull-mode bytes fell into the reader's
/// final `else` branch and were queued as readline *lines* (`PENDING_LINES`),
/// which nothing in the `read()` path ever drains — the exact hazard the
/// `PENDING_LINES` comment above records for the `data` case (#5227), left
/// unfixed for `readable`. Symptom: `echo hi | app` where the app uses
/// `stdin.on("readable")` + `read()` (which is what Claude Code's `-p` stdin
/// path does) reads nothing and the event loop parks forever waiting for input
/// that was already consumed and discarded.
///
/// An `AtomicBool` rather than a `READABLE_CALLBACKS.lock()` test because the
/// reader checks it once per byte.
static STDIN_PULL_MODE: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// Main-thread-only state — callbacks are dispatched from the main thread
// only (where the GC/runtime are safe to touch), so thread_local is correct.
// ---------------------------------------------------------------------------

thread_local! {
    static READLINE_INTERFACES: RefCell<Vec<Option<ReadlineInterfaceState>>> =
        const { RefCell::new(Vec::new()) };
    static NEXT_READLINE_HANDLE: RefCell<i64> = const { RefCell::new(2) };
    /// One-shot callback registered by `rl.question(prompt, cb)`.
    static QUESTION_CALLBACK: RefCell<Option<i64>> = const { RefCell::new(None) };
    /// Persistent callback registered by `rl.on('line', cb)`.
    static LINE_CALLBACK: RefCell<Option<i64>> = const { RefCell::new(None) };
    /// Persistent callback registered by `rl.on('close', cb)`.
    static CLOSE_CALLBACK: RefCell<Option<i64>> = const { RefCell::new(None) };
    /// Whether the close callback has already fired.
    static CLOSE_FIRED: RefCell<bool> = const { RefCell::new(false) };
}

// ---------------------------------------------------------------------------
// GC root scanner for readline / stdin listener closures.
//
// The stdin listener lists (DATA/KEYPRESS/READABLE_CALLBACKS) and the readline
// interface callbacks (line/close/question) hold JS closure pointers as raw
// `i64` in native storage. The moving copying minor RELOCATES a young closure
// and leaves these native slots pointing at the stale from-space address; the next
// `js_readline_process_pending` then dispatches through the stale pointer and
// reads forwarding bytes → "value is not a function". Registering a mutable
// root scanner makes the moving collector REWRITE these slots (and mark them),
// matching the net.Socket listener scanner (issue #35). Runs at a GC safepoint on the main thread; the dispatch path
// clones each list and drops the lock before invoking callbacks, so no lock or
// borrow is ever held across an allocation that could re-enter this scanner.
// ---------------------------------------------------------------------------

thread_local! {
    // The mutable-root scanner registry is thread-local, so this latch must be too.
    static READLINE_GC_REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn ensure_gc_scanner_registered() {
    ensure_stdin_listener_thread_exit_hook_registered();
    READLINE_GC_REGISTERED.with(|registered| {
        if registered.get() {
            return;
        }
        perry_runtime::gc::gc_register_mutable_root_scanner_named(
            "stdlib:readline",
            scan_readline_roots_mut,
        );
        registered.set(true);
    });
}

/// #11471: the shared stdin listener lists hold closure pointers of whichever
/// thread called `process.stdin.on(...)`. Both insert paths call this first.
fn ensure_stdin_listener_thread_exit_hook_registered() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        use perry_runtime::arena::thread_exit::register_thread_exit_range_hook as register;
        register(release_stdin_listeners_in_freed_ranges)
    });
}

/// Thread-exit hook (#11471): drop the exiting thread's stdin listener closures
/// as `removeListener` would (clearing the flowing / pull-mode mirrors when a
/// list empties). Process-global locks only, one at a time.
fn release_stdin_listeners_in_freed_ranges(freed: &perry_runtime::arena::thread_exit::FreedRanges) {
    let prune = |list: &StdinListeners| -> bool {
        let mut list = list.lock().unwrap_or_else(|p| p.into_inner());
        let before = list.len();
        list.retain(|l| !freed.holds_i64(l.cb));
        list.len() != before && list.is_empty()
    };
    if prune(&DATA_CALLBACKS) {
        STDIN_DATA_FLOWING.store(false, Ordering::Release);
    }
    if prune(&READABLE_CALLBACKS) {
        STDIN_PULL_MODE.store(false, Ordering::Release);
    }
    prune(&KEYPRESS_CALLBACKS);
    prune(&STDIN_END_CALLBACKS);
}

/// #11471 test probes: the readline test lock, and "is `cb` listening on `event`?".
#[cfg(test)]
pub(crate) fn thread_exit_test_guard() -> std::sync::MutexGuard<'static, ()> {
    test_support::reset()
}
#[cfg(test)]
pub(crate) fn stdin_listener_registered_for_test(event: &str, cb: i64) -> bool {
    let lists = [&DATA_CALLBACKS, &KEYPRESS_CALLBACKS, &READABLE_CALLBACKS];
    let i = ["data", "keypress", "readable"]
        .iter()
        .position(|e| *e == event);
    let list = i.map_or(&STDIN_END_CALLBACKS, |i| lists[i]);
    list.lock().unwrap().iter().any(|l| l.cb == cb)
}

fn scan_readline_roots_mut(visitor: &mut perry_runtime::gc::RuntimeRootVisitor<'_>) {
    // Shared cross-thread stdin listener lists. Recover from a poisoned lock so
    // a rewrite is never silently skipped (a skipped rewrite = the stale-ref
    // crash this scanner exists to prevent).
    for cbs in [
        &DATA_CALLBACKS,
        &KEYPRESS_CALLBACKS,
        &READABLE_CALLBACKS,
        // #8861: the stdin `end` listener list. Its closures are reachable
        // only from here between registration and EOF, so without this a
        // collection in that window leaves stale pointers the pump calls.
        &STDIN_END_CALLBACKS,
    ] {
        let mut list = cbs.lock().unwrap_or_else(|p| p.into_inner());
        for listener in list.iter_mut() {
            visitor.visit_i64_slot(&mut listener.cb);
        }
    }
    // Main-thread one-shot / persistent readline callbacks. `try_borrow_mut`
    // is defensive: at the moving safepoint (wait-entry) no dispatch is in
    // flight so it always succeeds; if a non-moving GC ever re-enters mid-borrow
    // the skip is harmless (non-moving never relocates).
    for cell in [&QUESTION_CALLBACK, &LINE_CALLBACK, &CLOSE_CALLBACK] {
        cell.with(|c| {
            if let Ok(mut b) = c.try_borrow_mut() {
                if let Some(v) = b.as_mut() {
                    visitor.visit_i64_slot(v);
                }
            }
        });
    }
    READLINE_INTERFACES.with(|ifaces| {
        if let Ok(mut b) = ifaces.try_borrow_mut() {
            for st in b.iter_mut().flatten() {
                visitor.visit_nanbox_f64_slot(&mut st.input);
                visitor.visit_nanbox_f64_slot(&mut st.output);
                if let Some(v) = st.line_callback.as_mut() {
                    visitor.visit_i64_slot(v);
                }
                if let Some(v) = st.close_callback.as_mut() {
                    visitor.visit_i64_slot(v);
                }
                if let Some(v) = st.question_callback.as_mut() {
                    visitor.visit_i64_slot(v);
                }
                if st.pending_next != 0 {
                    visitor.visit_usize_slot(&mut st.pending_next);
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Pump-registration shim. The async_bridge module is gated on the
// `async-bridge` feature; without it, `ensure_pump_registered` doesn't
// exist. We still want a project to compile when it imports `readline`
// without the bridge (e.g. a one-shot rl.close() smoke test). When
// async-bridge is off, this is a no-op — rl.close() still fires
// synchronously, but live stdin events won't drain. (The bridge has not
// needed tokio since turnloop P8 lane L.)
// ---------------------------------------------------------------------------

/// Provider for `process.stdin.listeners(event)`.
///
/// The stdin *object* lives in perry-runtime, but codegen lowers
/// `stdin.on(...)` to a direct extern into this module, so the listener lists
/// live here. Registered with the runtime at init so the object's `listeners()`
/// method can see them.
extern "C" fn stdin_listeners_provider(name_ptr: *const u8, name_len: usize) -> f64 {
    listener_array_from_snapshot(stdin_listener_snapshot(name_ptr, name_len))
}

fn stdin_listener_snapshot(name_ptr: *const u8, name_len: usize) -> Vec<i64> {
    let name = if name_ptr.is_null() {
        ""
    } else {
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(name_ptr, name_len) }).unwrap_or("")
    };
    let list = match name {
        "data" => &DATA_CALLBACKS,
        "readable" => &READABLE_CALLBACKS,
        "keypress" => &KEYPRESS_CALLBACKS,
        _ => return Vec::new(),
    };
    list.lock()
        .map(|v| v.iter().map(|l| l.cb).collect())
        .unwrap_or_default()
}

fn listener_array_from_snapshot(list: Vec<i64>) -> f64 {
    listener_array_from_snapshot_impl(list, || {})
}

fn listener_array_from_snapshot_impl<F>(list: Vec<i64>, before_array_alloc: F) -> f64
where
    F: FnOnce(),
{
    // `listeners()` is used by Ink to suspend terminal input: it snapshots
    // every `readable` callback, removes it, then restores that snapshot. The
    // array allocation below can run a moving collection. The mutable-root
    // scanner rewrites the callbacks in the authoritative listener list, but
    // it cannot see raw pointers copied into this local Vec. Root the entire
    // snapshot before the first Perry allocation so a collection cannot make
    // Ink remove/re-add stale from-space closures (#9672).
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let listeners: Vec<_> = list
        .into_iter()
        .map(|cb| scope.root_raw_const_ptr(cb as *const ClosureHeader))
        .collect();

    // The callback makes the collection boundary deterministic in the unit
    // test and compiles to a no-op at the production call site.
    before_array_alloc();

    let arr = perry_runtime::array::js_array_alloc(listeners.len() as u32);
    let arr_handle = scope.root_raw_mut_ptr(arr);
    for cb in listeners {
        let v = f64::from_bits(
            JSValue::pointer(cb.get_raw_const_ptr::<ClosureHeader>() as *const u8).bits(),
        );
        let arr = perry_runtime::array::js_array_push_f64(arr_handle.get_raw_mut_ptr(), v);
        arr_handle.set_raw_mut_ptr(arr);
    }
    f64::from_bits(JSValue::array_ptr(arr_handle.get_raw_mut_ptr()).bits())
}

/// `stdin.pause()` reached as an OBJECT method (an aliased binding). Bridged so
/// it latches the SAME `STDIN_PAUSED` flag as codegen's literal
/// `process.stdin.pause()` extern (#9676).
extern "C" fn stdin_pause_op() {
    STDIN_PAUSED.store(true, Ordering::Release);
}

/// `stdin.resume()` reached as an OBJECT method. This is the half that was
/// missing: `rl.close()` and the literal `process.stdin.pause()` both set
/// `STDIN_PAUSED`, and the pump's paused branch then leaves `PENDING_DATA`
/// undrained while the reader keeps consuming bytes off the terminal. Only the
/// literal `process.stdin.resume()` could clear it, so a TUI that holds stdin
/// in a variable (`const s = process.stdin; ... s.resume()`) went permanently
/// deaf — bytes consumed, CPU burnt on every keystroke, nothing dispatched.
extern "C" fn stdin_resume_op() {
    if !STDIN_DESTROYED.load(Ordering::Acquire) {
        STDIN_PAUSED.store(false, Ordering::Release);
        try_register_pump();
        ensure_reader_started();
    }
}

/// `stdin.addListener/on(event, cb)` reached as an OBJECT method (an aliased
/// binding, e.g. `const {stdin} = props; stdin.addListener("readable", h)`).
/// Registered with the runtime so both that form and codegen's direct
/// `process.stdin.on(...)` extern land in this one registry.
extern "C" fn stdin_on_op(name_ptr: *const u8, name_len: usize, cb: i64, flags: i32) {
    ensure_gc_scanner_registered();
    let name = if name_ptr.is_null() {
        ""
    } else {
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(name_ptr, name_len) }).unwrap_or("")
    };
    match name {
        "data" => {
            perry_runtime::os::add_stdin_listener_entry(&DATA_CALLBACKS, cb, flags);
            STDIN_DATA_FLOWING.store(true, Ordering::Release);
        }
        "readable" => {
            perry_runtime::os::add_stdin_listener_entry(&READABLE_CALLBACKS, cb, flags);
            STDIN_PULL_MODE.store(true, Ordering::Release);
        }
        "keypress" => {
            perry_runtime::os::add_stdin_listener_entry(&KEYPRESS_CALLBACKS, cb, flags);
        }
        // #8861: `end`/`close` MUST be handled here, not only in the syntactic
        // `js_readline_stdin_on` extern.
        //
        // This provider is what the stdin OBJECT's native `on`/`once`/
        // `addListener` methods delegate to — i.e. every registration that does
        // not match codegen's literal `process.stdin.x(…)` pattern: an alias
        // (`const s = process.stdin; s.once("end", …)`) or stdin passed as a
        // parameter (`helper(process.stdin)`). That is exactly what Claude
        // Code's print-mode reader does: `X71(process.stdin, 3000)`, then
        // `stream.once("end", …)` on the parameter inside.
        //
        // Falling into the `_ => return` below silently discards those
        // listeners. Node fires the direct, aliased and parameter forms alike;
        // without this arm perry fires only the direct one, so the `end` half
        // of the reader's `race(once("end"), timeout(3000))` can never win and
        // `echo hi | claude -p …` never completes.
        // An `end`/`close` listener does not start reading fd 0 (Node's stdin
        // stays paused until a `data`/`readable` listener, `resume()`, `pipe()`
        // or `read()`), so it only arms the pump for when something else does.
        "end" | "close" => {
            perry_runtime::os::add_stdin_listener_entry(&STDIN_END_CALLBACKS, cb, flags);
            #[cfg(all(feature = "async-bridge", not(test)))]
            crate::common::async_bridge::ensure_pump_registered();
            return;
        }
        _ => return,
    }
    // The provider is already installed before this callback can run. Avoid
    // re-entering bridge registration while pre-provider listeners are being
    // migrated; only the pump and shared reader need arming here.
    #[cfg(all(feature = "async-bridge", not(test)))]
    crate::common::async_bridge::ensure_pump_registered();
    start_shared_stdin_reader();
}

extern "C" fn stdin_off_op(name_ptr: *const u8, name_len: usize, cb: i64) {
    let name = if name_ptr.is_null() {
        ""
    } else {
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(name_ptr, name_len) }).unwrap_or("")
    };
    match name {
        "data" => {
            if let Ok(mut v) = DATA_CALLBACKS.lock() {
                v.retain(|r| r.cb != cb);
                if v.is_empty() {
                    STDIN_DATA_FLOWING.store(false, Ordering::Release);
                }
            }
        }
        "readable" => {
            if let Ok(mut v) = READABLE_CALLBACKS.lock() {
                v.retain(|r| r.cb != cb);
                if v.is_empty() {
                    STDIN_PULL_MODE.store(false, Ordering::Release);
                }
            }
        }
        "keypress" => {
            if let Ok(mut v) = KEYPRESS_CALLBACKS.lock() {
                v.retain(|r| r.cb != cb);
            }
        }
        // Mirror of the `end`/`close` arm in `stdin_on_op`. Without it a
        // listener registered through the provider path can be added but never
        // removed, so `removeListener`/`off` leaks it and the pump keeps a
        // stale callback pointer.
        "end" | "close" => {
            if let Ok(mut v) = STDIN_END_CALLBACKS.lock() {
                v.retain(|r| r.cb != cb);
            }
            CLOSE_CALLBACK.with(|slot| {
                let mut slot = slot.borrow_mut();
                if *slot == Some(cb) {
                    *slot = None;
                }
            });
        }
        _ => {}
    }
}

/// `stdin.removeAllListeners([event])` reached through the runtime-owned stdin
/// object. `has_event == 0` distinguishes the no-argument form from an empty
/// event name.
extern "C" fn stdin_remove_all_op(name_ptr: *const u8, name_len: usize, has_event: i32) {
    let name = if has_event == 0 || name_ptr.is_null() {
        None
    } else {
        Some(
            std::str::from_utf8(unsafe { std::slice::from_raw_parts(name_ptr, name_len) })
                .unwrap_or(""),
        )
    };
    match name {
        Some("data") => {
            if let Ok(mut callbacks) = DATA_CALLBACKS.lock() {
                callbacks.clear();
            }
            STDIN_DATA_FLOWING.store(false, Ordering::Release);
            perry_runtime::os::disable_process_stdin_keypress_events();
        }
        Some("readable") => {
            if let Ok(mut callbacks) = READABLE_CALLBACKS.lock() {
                callbacks.clear();
            }
            STDIN_PULL_MODE.store(false, Ordering::Release);
        }
        Some("keypress") => {
            if let Ok(mut callbacks) = KEYPRESS_CALLBACKS.lock() {
                callbacks.clear();
            }
        }
        Some("end") | Some("close") => {
            if let Ok(mut callbacks) = STDIN_END_CALLBACKS.lock() {
                callbacks.clear();
            }
        }
        Some(_) => {}
        None => {
            for callbacks in [
                &DATA_CALLBACKS,
                &READABLE_CALLBACKS,
                &KEYPRESS_CALLBACKS,
                &STDIN_END_CALLBACKS,
            ] {
                if let Ok(mut callbacks) = callbacks.lock() {
                    callbacks.clear();
                }
            }
            STDIN_DATA_FLOWING.store(false, Ordering::Release);
            STDIN_PULL_MODE.store(false, Ordering::Release);
            perry_runtime::os::disable_process_stdin_keypress_events();
        }
    }
}

/// A `data` chunk as Node would deliver it: a Buffer by default, a decoded
/// string once an encoding has been set with `setEncoding`. `None` means the
/// chunk was absorbed into the UTF-8 decoder's held partial and Node would
/// fire no `'data'` event for it (#9490).
fn stdin_chunk_value(chunk: &[u8]) -> Option<f64> {
    perry_runtime::os::stdin_chunk_jsvalue_opt(chunk)
}

fn try_register_pump() {
    // Unit tests drive the queues directly through
    // `js_readline_process_pending`; initializing the whole stdlib dispatch
    // graph here requires the generated-program bootstrap and throws in the
    // standalone Rust test harness.
    #[cfg(all(feature = "async-bridge", not(test)))]
    crate::common::async_bridge::ensure_pump_registered();
    ensure_stdin_listeners_provider_registered();
}

fn ensure_stdin_listeners_provider_registered() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        unsafe extern "C" {
            fn js_register_stdin_listeners_provider(f: extern "C" fn(*const u8, usize) -> f64);
            fn js_register_stdin_listener_ops(
                on: extern "C" fn(*const u8, usize, i64, i32),
                off: extern "C" fn(*const u8, usize, i64),
                remove_all: extern "C" fn(*const u8, usize, i32),
            );
            // #9676: the flow half of the same bridge — see `stdin_pause_op`.
            fn js_register_stdin_flow_ops(pause: extern "C" fn(), resume: extern "C" fn());
        }
        unsafe {
            js_register_stdin_listeners_provider(stdin_listeners_provider);
            js_register_stdin_listener_ops(stdin_on_op, stdin_off_op, stdin_remove_all_op);
            js_register_stdin_flow_ops(stdin_pause_op, stdin_resume_op);
        }
    });

    // Registrations made through an alias before readline initialized live in
    // the runtime fallback lists. Adopt them before fd-0's already-buffered
    // bytes are handed to `stdin_reader_data`, preserving both ownership and
    // event order.
    unsafe extern "C" {
        fn js_migrate_stdin_listeners_to_provider();
    }
    unsafe {
        js_migrate_stdin_listeners_to_provider();
    }

    static READER_CONSUMER_ONCE: Once = Once::new();
    READER_CONSUMER_ONCE.call_once(|| {
        unsafe extern "C" {
            fn js_register_stdin_reader_consumer(
                on_data: extern "C" fn(*const u8, usize),
                on_eof: extern "C" fn(),
            );
        }
        unsafe {
            js_register_stdin_reader_consumer(stdin_reader_data, stdin_reader_eof);
        }
    });
}

fn undefined() -> f64 {
    f64::from_bits(JSValue::undefined().bits())
}

fn boxed_str(bytes: &[u8]) -> f64 {
    let ptr = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn string_header_to_string(ptr: *const StringHeader) -> String {
    unsafe { crate::common::string_from_header_lossy(ptr) }.unwrap_or_default()
}

fn value_to_string(value: f64) -> String {
    let ptr = js_jsvalue_to_string(value) as *const StringHeader;
    string_header_to_string(ptr)
}

fn object_ptr_from_value(value: f64) -> Option<*const ObjectHeader> {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        return None;
    }
    let ptr = js.as_pointer::<ObjectHeader>();
    if (ptr as usize) < 0x10000 {
        None
    } else {
        Some(ptr)
    }
}

fn raw_ptr_from_value(value: f64) -> Option<i64> {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        return None;
    }
    let raw = js.as_pointer::<u8>() as i64;
    if raw >= 0x10000 {
        Some(raw)
    } else {
        None
    }
}

fn key_ptr(key: &[u8]) -> *mut StringHeader {
    js_string_from_bytes(key.as_ptr(), key.len() as u32)
}

fn object_field(value: f64, key: &[u8]) -> Option<f64> {
    // Creating the property-name string can trigger a moving collection.
    // Keep the receiver rooted and derive its raw pointer only after that
    // allocation; otherwise option/custom-stream reads can dereference a
    // stale from-space object.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = key_ptr(key);
    let obj = object_ptr_from_value(value.get_nanbox_f64())?;
    let field = js_object_get_field_by_name_f64(obj, key);
    if JSValue::from_bits(field.to_bits()).is_undefined() {
        None
    } else {
        Some(field)
    }
}

fn is_callable(value: f64) -> bool {
    raw_ptr_from_value(value)
        .map(|raw| !get_valid_func_ptr(raw as *const ClosureHeader).is_null())
        .unwrap_or(false)
}

fn throw_type_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let err = perry_runtime::error::CoreError::type_error(msg);
    perry_runtime::exception::throw_core(err)
}

fn bool_to_f64(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn is_true_value(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_bool() && js.as_bool()
}

fn stream_is_readable(value: f64) -> bool {
    is_true_value(perry_runtime::node_stream::js_node_stream_is_readable(
        value,
    ))
}

fn stream_is_writable(value: f64) -> bool {
    is_true_value(perry_runtime::node_stream::js_node_stream_is_writable(
        value,
    ))
}

/// A `child_process` stdio pipe (e.g. `child.stdout`) is a synthetic
/// EventEmitter marked with `__cpHandle`, not a `node:stream` instance, so
/// `js_node_stream_is_readable` returns null for it. Recognise it here so
/// `readline.createInterface({ input: child.stdout })` drives a per-interface
/// custom stream instead of silently falling back to the stdin singleton.
/// Gating on the `__cpHandle` marker keeps `process.stdin` (which also exposes
/// a callable `.on`) on its dedicated Phase 1/2 path.
fn is_event_emitter_input(value: f64) -> bool {
    object_field(value, b"__cpHandle").is_some()
        && object_field(value, b"on").is_some_and(is_callable)
}

fn call_write_value(output: f64, text: &str) {
    let chunk = boxed_str(text.as_bytes());
    if stream_is_writable(output) {
        if let Some(raw) = raw_ptr_from_value(output) {
            let _ = perry_runtime::node_stream::js_node_stream_method_write(
                raw,
                chunk,
                undefined(),
                undefined(),
            );
            return;
        }
    }
    if let Some(write) = object_field(output, b"write").filter(|v| is_callable(*v)) {
        let args = [chunk];
        unsafe {
            let _ = js_native_call_value(
                write,
                perry_runtime::closure::plain_call_receiver(),
                args.as_ptr(),
                args.len(),
            );
        }
        return;
    }
    let stdout = perry_runtime::agent_state::stdio::stdout();
    let mut h = stdout.lock();
    let _ = h.write_all(text.as_bytes());
    let _ = h.flush();
}

fn allocate_interface(state: ReadlineInterfaceState) -> i64 {
    READLINE_INTERFACES.with(|interfaces| {
        let mut interfaces = interfaces.borrow_mut();
        let handle = if state.uses_custom_stream {
            NEXT_READLINE_HANDLE.with(|next| {
                let handle = *next.borrow();
                *next.borrow_mut() = handle + 1;
                handle
            })
        } else {
            STDIN_READLINE_HANDLE
        };
        let index = handle as usize;
        if interfaces.len() <= index {
            interfaces.resize_with(index + 1, || None);
        }
        interfaces[index] = Some(state);
        handle
    })
}

fn with_interface_mut<R>(
    handle: i64,
    f: impl FnOnce(&mut ReadlineInterfaceState) -> R,
) -> Option<R> {
    READLINE_INTERFACES.with(|interfaces| {
        let mut interfaces = interfaces.borrow_mut();
        interfaces
            .get_mut(handle as usize)
            .and_then(|slot| slot.as_mut())
            .map(f)
    })
}

fn with_interface<R>(handle: i64, f: impl FnOnce(&ReadlineInterfaceState) -> R) -> Option<R> {
    READLINE_INTERFACES.with(|interfaces| {
        let interfaces = interfaces.borrow();
        interfaces
            .get(handle as usize)
            .and_then(|slot| slot.as_ref())
            .map(f)
    })
}

fn callback_arg(line: &str) -> f64 {
    boxed_str(line.as_bytes())
}

fn close_custom_interface(handle: i64) {
    // End async iteration before delivering the `'close'` event.
    let _ = end_async_iter(handle);
    let cb = with_interface_mut(handle, |state| {
        if state.closed {
            None
        } else {
            state.closed = true;
            state.close_callback.take()
        }
    })
    .flatten();
    if let Some(cb_i64) = cb {
        js_closure_call0(
            cb_i64 as *const ClosureHeader,
            perry_runtime::closure::plain_call_receiver(),
        );
        // Release the slot once the close notification has an observer. If the
        // custom stream completed before user code could attach `rl.on`
        // listeners, retain the closed state temporarily; `js_readline_on`
        // replays the buffered lines and close below. This compensates for
        // Perry's native-call checkpoint draining Readable.from microtasks
        // between adjacent JS statements (#6764).
        release_interface(handle);
    }
}

/// Frees the slot of a closed interface, unless its async iterator still has
/// lines to hand out: those come before `{ done: true }`.
fn release_interface(handle: i64) {
    READLINE_INTERFACES.with(|interfaces| {
        if let Some(slot) = interfaces.borrow_mut().get_mut(handle as usize) {
            slot.take_if(|state| !state.async_iter_active || state.buffered_lines.is_empty());
        }
    });
}

/// Appends `text` to `pending` and takes out every complete line, without its
/// `\n` or `\r\n`. `pending` holds no `\n` between calls, so only `text` is
/// searched, and the consumed lines leave the buffer in one move.
fn take_lines(pending: &mut String, text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let (mut start, mut from) = (0, pending.len());
    pending.push_str(text);
    while let Some(pos) = pending[from..].find('\n') {
        let end = from + pos;
        #[cfg(test)]
        test_support::count_line_buffer_bytes(pos + 1);
        let line = &pending[start..end];
        lines.push(line.strip_suffix('\r').unwrap_or(line).to_owned());
        start = end + 1;
        from = start;
    }
    #[cfg(test)]
    test_support::count_line_buffer_bytes(pending.len() - from);
    if start > 0 {
        #[cfg(test)]
        test_support::count_line_buffer_bytes(pending.len() - start);
        pending.drain(..start);
    }
    lines
}

fn append_custom_input(handle: i64, chunk: f64) {
    let text = value_to_string(chunk);
    // Collect complete lines first, then dispatch outside the state borrow so
    // line delivery (which may resolve a Promise and run JS) doesn't re-enter a
    // held `with_interface_mut` borrow.
    let lines = with_interface_mut(handle, |state| take_lines(&mut state.pending, &text))
        .unwrap_or_default();
    deliver_custom_lines(handle, lines, true);
}

/// Give `lines` to the async iterator, or to a waiting question if they can
/// answer one (`answers`), or to the `'line'` listener.
fn deliver_custom_lines(handle: i64, lines: Vec<String>, answers: bool) {
    if with_interface(handle, |state| state.async_iter_active).unwrap_or(false) {
        for line in lines {
            deliver_async_iter_line(handle, line);
        }
    } else {
        // Pull the callback under a short borrow, invoke with it released:
        // the callback may re-enter the interface (`rl.close()`, a nested
        // emit) — a held RefCell borrow panics, and the GC scanner skips
        // borrowed interface slots (stale roots under a moving GC).
        for line in lines {
            let cb = with_interface_mut(handle, |state| {
                state.line.clear();
                let question = if answers {
                    state.question_callback.take()
                } else {
                    None
                };
                question.or(state.line_callback)
            })
            .flatten();
            if let Some(cb_i64) = cb {
                js_closure_call1(
                    cb_i64 as *const ClosureHeader,
                    perry_runtime::closure::plain_call_receiver(),
                    callback_arg(&line),
                );
            } else {
                let _ = with_interface_mut(handle, |state| {
                    state.buffered_lines.push_back(line);
                });
            }
        }
    }
}

/// Feed a line to the async iterator: resolve a waiting `next()` Promise if one
/// is outstanding, otherwise buffer it for the next `next()` call.
fn deliver_async_iter_line(handle: i64, line: String) {
    let pending = with_interface_mut(handle, |state| {
        let p = state.pending_next;
        if p != 0 {
            state.pending_next = 0;
            Some((p, line))
        } else {
            state.buffered_lines.push_back(line);
            None
        }
    })
    .flatten();
    if let Some((promise, line)) = pending {
        let p = promise as *mut perry_runtime::Promise;
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise_handle = scope.root_raw_mut_ptr(p);
        let value = boxed_str(line.as_bytes());
        resolve_pending_next(
            promise_handle.get_raw_mut_ptr::<perry_runtime::Promise>() as usize,
            value,
            false,
        );
    }
}

/// The interface emitted `'close'`: end its async iteration (Node's
/// `events.on(rl, 'line', { close: ['close'] })`). Lines already buffered
/// still come first; an outstanding `next()` only waits on an empty buffer,
/// so it resolves `{ done: true }`. Returns whether it resolved one.
fn end_async_iter(handle: i64) -> bool {
    let pending = with_interface_mut(handle, |state| {
        if state.async_iter_active {
            state.ended = true;
            std::mem::take(&mut state.pending_next)
        } else {
            0
        }
    })
    .unwrap_or(0);
    if pending == 0 {
        return false;
    }
    resolve_pending_next(pending, undefined(), true);
    true
}

/// Whether the stdin-backed interface has a `for await` consumer that has
/// not ended. It is a line listener like `rl.on('line')`: the pump feeds it
/// and it keeps the stdin reader alive.
fn stdin_async_iter_open() -> bool {
    with_interface(STDIN_READLINE_HANDLE, |state| {
        state.async_iter_active && !state.ended
    })
    .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Async iteration: `for await (const line of rl)`
// ---------------------------------------------------------------------------

const READLINE_ITER_SHAPE_ID: u32 = 0x7FFF_FF4B;

/// Build a `{ value, done }` iterator-result object.
fn iter_result(value: f64, done: bool) -> f64 {
    unsafe {
        perry_runtime::iter_result::make_iter_result(JSValue::from_bits(value.to_bits()), done)
    }
}

/// A Promise already resolved with `{ value, done }`.
fn resolved_iter_promise(value: f64, done: bool) -> f64 {
    let p = perry_runtime::promise::js_promise_resolved(iter_result(value, done));
    f64::from_bits(JSValue::pointer(p as *const u8).bits())
}

/// Resolve an outstanding `next()` Promise (raw pointer) with `{ value, done }`.
/// The promise has left the scanned `pending_next` slot, so it is rooted
/// across the result allocation (which may run a moving collection).
fn resolve_pending_next(promise: usize, value: f64, done: bool) {
    let p = promise as *mut perry_runtime::Promise;
    if !p.is_null() {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise_handle = scope.root_raw_mut_ptr(p);
        let result = iter_result(value, done);
        perry_runtime::js_promise_resolve(
            promise_handle.get_raw_mut_ptr::<perry_runtime::Promise>(),
            result,
        );
    }
}

fn register_aiter_arities() {}

enum NextAction {
    Line(String),
    Done,
    Pending,
}

extern "C" fn readline_aiter_next(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let handle = js_closure_get_capture_f64(closure, 0) as i64;
    // Decide the outcome without holding the interface borrow across the Promise
    // allocation below (GC must be free to scan READLINE_INTERFACES).
    let action = with_interface_mut(handle, |state| {
        if let Some(line) = state.buffered_lines.pop_front() {
            NextAction::Line(line)
        } else if state.ended {
            NextAction::Done
        } else {
            NextAction::Pending
        }
    })
    .unwrap_or(NextAction::Done);
    match action {
        NextAction::Line(line) => resolved_iter_promise(boxed_str(line.as_bytes()), false),
        NextAction::Done => resolved_iter_promise(undefined(), true),
        NextAction::Pending => {
            let p = perry_runtime::js_promise_new();
            with_interface_mut(handle, |state| {
                state.pending_next = p as usize;
            });
            f64::from_bits(JSValue::pointer(p as *const u8).bits())
        }
    }
}

extern "C" fn readline_aiter_return(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let handle = js_closure_get_capture_f64(closure, 0) as i64;
    let pending = with_interface_mut(handle, |state| {
        state.ended = true;
        state.buffered_lines.clear();
        let p = state.pending_next;
        state.pending_next = 0;
        p
    })
    .unwrap_or(0);
    if pending != 0 {
        resolve_pending_next(pending, undefined(), true);
    }
    resolved_iter_promise(undefined(), true)
}

extern "C" fn readline_aiter_self(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    js_closure_get_capture_f64(closure, 0)
}

/// `rl.iterator()` / `rl[Symbol.asyncIterator]()` — build the async iterator
/// object backing `for await (const line of rl)`. Lines from the interface's
/// input stream feed this iterator (see `deliver_async_iter_line`).
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_iterator(handle: i64) -> i64 {
    // The interface state this iterator feeds holds NaN-boxed stream values
    // and a raw pending-promise pointer — make sure the moving collector
    // rewrites them even when `question`/`on` were never called.
    ensure_gc_scanner_registered();
    register_aiter_arities();
    with_interface_mut(handle, |state| {
        state.async_iter_active = true;
    });
    // Drain anything already pending in the line buffer is handled lazily by
    // `next()`. Build the iterator object: `{ next, return }` + asyncIterator.
    // `obj` is rooted across the closure/symbol allocations below — any of
    // them can trigger a moving minor GC that would relocate it.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let packed = b"next\0return\0";
    let obj = js_object_alloc_with_shape(
        READLINE_ITER_SHAPE_ID + 1,
        2,
        packed.as_ptr(),
        packed.len() as u32,
    );
    let obj_handle = scope.root_raw_mut_ptr(obj);
    let next_cl = js_closure_alloc(
        perry_runtime::fn_info!(readline_aiter_next, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_f64(next_cl, 0, handle as f64);
    js_object_set_field(
        obj_handle.get_raw_mut_ptr::<ObjectHeader>(),
        0,
        JSValue::pointer(next_cl as *const u8),
    );
    let ret_cl = js_closure_alloc(
        perry_runtime::fn_info!(readline_aiter_return, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_f64(ret_cl, 0, handle as f64);
    js_object_set_field(
        obj_handle.get_raw_mut_ptr::<ObjectHeader>(),
        1,
        JSValue::pointer(ret_cl as *const u8),
    );

    let sym = perry_runtime::symbol::well_known_symbol("asyncIterator");
    if !sym.is_null() {
        let iter_val = f64::from_bits(
            JSValue::pointer(obj_handle.get_raw_mut_ptr::<ObjectHeader>() as *const u8).bits(),
        );
        let iter_handle = scope.root_nanbox_f64(iter_val);
        let self_cl = js_closure_alloc(
            perry_runtime::fn_info!(readline_aiter_self, 0; with_declared(0)),
            1,
        );
        js_closure_set_capture_f64(self_cl, 0, iter_handle.get_nanbox_f64());
        let self_val = f64::from_bits(JSValue::pointer(self_cl as *const u8).bits());
        // Re-fetch the interned symbol: the closure allocation above may
        // have moved between the first lookup and this use.
        let sym = perry_runtime::symbol::well_known_symbol("asyncIterator");
        let sym_val = f64::from_bits(JSValue::pointer(sym as *const u8).bits());
        unsafe {
            perry_runtime::symbol::js_object_set_symbol_property(
                iter_handle.get_nanbox_f64(),
                sym_val,
                self_val,
            );
        }
    }
    obj_handle.get_raw_mut_ptr::<ObjectHeader>() as i64
}

extern "C" fn custom_input_data(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    chunk: f64,
) -> f64 {
    let handle = js_closure_get_capture_f64(closure, 0) as i64;
    append_custom_input(handle, chunk);
    undefined()
}

/// The input ended: the text after the last newline is lines too, as in Node.
/// A `\r` ends one like any other. What no `\r` ends goes to the `'line'`
/// listener only: it does not answer a question.
extern "C" fn custom_input_end(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let handle = js_closure_get_capture_f64(closure, 0) as i64;
    let rest = with_interface_mut(handle, |state| std::mem::take(&mut state.pending));
    let rest = rest.unwrap_or_default();
    let open = || with_interface(handle, |state| !state.closed).unwrap_or(false);
    let (ended, tail) = rest.rsplit_once('\r').unzip();
    if let Some(ended) = ended.filter(|_| open()) {
        let ended = ended.split('\r').map(str::to_owned).collect();
        deliver_custom_lines(handle, ended, true);
    }
    let tail = tail.unwrap_or(&rest);
    if !tail.is_empty() && open() {
        deliver_custom_lines(handle, vec![tail.to_owned()], false);
    }
    close_custom_interface(handle);
    undefined()
}

extern "C" fn custom_input_close(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let handle = js_closure_get_capture_f64(closure, 0) as i64;
    close_custom_interface(handle);
    undefined()
}

fn attach_custom_input(handle: i64, input: f64) {
    if raw_ptr_from_value(input).is_none() {
        return;
    }
    // These are native listener closures, so the generic stream emitter needs
    // their public arities before it can select call0/call1 correctly. Without
    // registration Readable.from-backed interfaces retained the callbacks but
    // never delivered `data`/`end`, leaving the top-level readline Promise
    // unsettled.
    // Root every value built here: each later closure/string allocation (and
    // the JS `.on` calls below) can trigger a moving minor GC, leaving an
    // unrooted listener pointer in from-space. Re-read handles at each use.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let input_handle = scope.root_nanbox_f64(input);
    let data = js_closure_alloc(
        perry_runtime::fn_info!(custom_input_data, 1; with_declared(1)),
        1,
    );
    js_closure_set_capture_f64(data, 0, handle as f64);
    let data_handle =
        scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(data as *const u8).bits()));
    let close = js_closure_alloc(
        perry_runtime::fn_info!(custom_input_close, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_f64(close, 0, handle as f64);
    let close_handle =
        scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(close as *const u8).bits()));
    let end = js_closure_alloc(
        perry_runtime::fn_info!(custom_input_end, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_f64(end, 0, handle as f64);
    let end_handle =
        scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(end as *const u8).bits()));
    let data_event = scope.root_nanbox_f64(boxed_str(b"data"));
    let end_event = scope.root_nanbox_f64(boxed_str(b"end"));
    let close_event = scope.root_nanbox_f64(boxed_str(b"close"));
    // A `child_process` stdio pipe is not a `node:stream` instance, so the
    // node_stream `on` helper can't be used. Register through the object's own
    // bound `.on` method (its closure already carries `this`), which routes the
    // listener into the child_process reactor's event delivery.
    if !stream_is_readable(input_handle.get_nanbox_f64()) {
        let on = object_field(input_handle.get_nanbox_f64(), b"on").filter(|v| is_callable(*v));
        if let Some(on) = on {
            let on_handle = scope.root_nanbox_f64(on);
            for (event, cb) in [
                (data_event, data_handle),
                (end_event, end_handle),
                (close_event, close_handle),
            ] {
                // Each `.on` call runs JS and may GC — rebuild the argument
                // slice from the handles every iteration.
                let args = [event.get_nanbox_f64(), cb.get_nanbox_f64()];
                unsafe {
                    let _ = js_native_call_value(
                        on_handle.get_nanbox_f64(),
                        perry_runtime::closure::plain_call_receiver(),
                        args.as_ptr(),
                        args.len(),
                    );
                }
            }
        }
        return;
    }
    for (event, cb) in [
        (data_event, data_handle),
        (end_event, end_handle),
        (close_event, close_handle),
    ] {
        // Recompute the raw stream pointer per call: the previous `.on`
        // may have moved the stream object.
        let Some(raw) = raw_ptr_from_value(input_handle.get_nanbox_f64()) else {
            return;
        };
        let _ = perry_runtime::node_stream::js_node_stream_method_on(
            raw,
            event.get_nanbox_f64(),
            cb.get_nanbox_f64(),
        );
    }
}

fn prompt_from_options(opts: f64) -> String {
    object_field(opts, b"prompt")
        .map(value_to_string)
        .unwrap_or_else(|| "> ".to_string())
}

fn terminal_from_options(opts: f64) -> bool {
    object_field(opts, b"terminal")
        .map(|v| perry_runtime::value::js_is_truthy(v) != 0)
        .unwrap_or(false)
}

fn create_interface_from_options(opts: f64) -> i64 {
    let Some(_) = object_ptr_from_value(opts) else {
        return allocate_interface(ReadlineInterfaceState::new(
            undefined(),
            undefined(),
            "> ".to_string(),
            false,
            false,
        ));
    };
    let Some(input) = object_field(opts, b"input") else {
        throw_type_error("input.on is not a function");
    };
    if !stream_is_readable(input) && !object_field(input, b"on").is_some_and(is_callable) {
        throw_type_error("input.on is not a function");
    }
    let output = object_field(opts, b"output").unwrap_or_else(undefined);
    let prompt = prompt_from_options(opts);
    let terminal = terminal_from_options(opts);
    let uses_custom_stream = stream_is_readable(input) || is_event_emitter_input(input);
    let handle = allocate_interface(ReadlineInterfaceState::new(
        input,
        output,
        prompt,
        terminal,
        uses_custom_stream,
    ));
    if uses_custom_stream {
        attach_custom_input(handle, input);
    }
    handle
}

// ---------------------------------------------------------------------------
// Runtime-owned stdin reader consumer
// ---------------------------------------------------------------------------

/// Enqueue one block from perry-runtime's sole fd-0 reader. This callback runs
/// on the reader thread and must never call JS or touch the GC. In particular,
/// it leaves mode classification to the main-thread pump so a synchronous
/// remove/re-add sequence cannot race the producer thread.
extern "C" fn stdin_reader_data(bytes_ptr: *const u8, bytes_len: usize) {
    if bytes_ptr.is_null() || bytes_len == 0 || STDIN_DESTROYED.load(Ordering::Acquire) {
        return;
    }
    let bytes = unsafe { std::slice::from_raw_parts(bytes_ptr, bytes_len) };
    if let Ok(mut pending) = PENDING_INPUT.lock() {
        pending.push(bytes.to_vec());
    }
}

/// EOF notification from the runtime-owned reader. Queued input is flushed by
/// `route_pending_stdin_input` on the main thread before EOF events dispatch.
extern "C" fn stdin_reader_eof() {
    EOF_REACHED.store(true, Ordering::Release);
}

/// Connect readline to perry-runtime's reader and ask that single owner to
/// start. Under unit tests we keep the historical no-I/O behavior.
fn start_shared_stdin_reader() {
    READER_STARTED.store(true, Ordering::Release);
    #[cfg(not(test))]
    perry_runtime::os::ensure_process_stdin_reader();
}

fn ensure_reader_started() {
    ensure_stdin_listeners_provider_registered();
    start_shared_stdin_reader();
}

mod raw_mode;
use raw_mode::termios_impl;

// ---------------------------------------------------------------------------
// Public FFI — readline interface (Phase 1)
// ---------------------------------------------------------------------------

/// readline.createInterface(opts) — returns a NaN-boxed POINTER handle
/// pointing at an interface handle. Explicit Node stream inputs are
/// wired through their data/end events; the legacy no-options path keeps
/// the stdin-backed singleton behavior.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_create_interface(opts: f64) -> i64 {
    // The interface state stores NaN-boxed input/output stream values the
    // moving collector must rewrite even if `question`/`on` are never
    // called on this interface.
    ensure_gc_scanner_registered();
    CLOSE_FIRED.with(|f| *f.borrow_mut() = false);
    CLOSE_CALLBACK.with(|cb| *cb.borrow_mut() = None);
    try_register_pump();
    let handle = create_interface_from_options(opts);
    if !with_interface(handle, |state| state.uses_custom_stream).unwrap_or(false) {
        // Node's Interface constructor calls input.resume(). This matters for
        // a second interface created after the first one was closed, since
        // close() pauses the shared stdin stream.
        if !STDIN_DESTROYED.load(Ordering::Acquire) && !EOF_REACHED.load(Ordering::Acquire) {
            STDIN_PAUSED.store(false, Ordering::Release);
        }
        ensure_reader_started();
    }
    handle
}

/// rl.question(prompt, callback) — write `prompt` to stdout (no
/// trailing newline) and register `callback` as a one-shot to fire with
/// the next line read.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_question(
    handle: i64,
    prompt_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    ensure_gc_scanner_registered();
    let prompt = string_header_to_string(prompt_ptr);
    if with_interface_mut(handle, |state| {
        if state.uses_custom_stream {
            call_write_value(state.output, &prompt);
            state.question_callback = Some(callback);
            true
        } else {
            false
        }
    })
    .unwrap_or(false)
    {
        return undefined();
    }
    if !prompt.is_empty() {
        let stdout = perry_runtime::agent_state::stdio::stdout();
        let mut h = stdout.lock();
        let _ = h.write_all(prompt.as_bytes());
        let _ = h.flush();
    }
    QUESTION_CALLBACK.with(|cb| *cb.borrow_mut() = Some(callback));
    try_register_pump();
    ensure_reader_started();
    undefined()
}

/// rl.on(event, callback) — register a persistent callback for the
/// `'line'` or `'close'` event.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_on(
    handle: i64,
    event_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    ensure_gc_scanner_registered();
    if event_ptr.is_null() {
        return undefined();
    }
    let event = string_header_to_string(event_ptr);
    let mut replay_lines = false;
    let mut replay_close = false;
    if with_interface_mut(handle, |state| {
        if !state.uses_custom_stream {
            return false;
        }
        match event.as_str() {
            "line" => {
                state.line_callback = Some(callback);
                replay_lines = !state.buffered_lines.is_empty();
            }
            "close" => {
                state.close_callback = Some(callback);
                replay_close = state.closed;
            }
            _ => {}
        }
        true
    })
    .unwrap_or(false)
    {
        if replay_lines {
            loop {
                let next =
                    with_interface_mut(handle, |state| state.buffered_lines.pop_front()).flatten();
                let Some(line) = next else {
                    break;
                };
                let cb = with_interface(handle, |state| state.line_callback).flatten();
                if let Some(cb_i64) = cb {
                    js_closure_call1(
                        cb_i64 as *const ClosureHeader,
                        perry_runtime::closure::plain_call_receiver(),
                        callback_arg(&line),
                    );
                }
            }
        }
        if replay_close {
            let cb = with_interface(handle, |state| state.close_callback).flatten();
            if let Some(cb_i64) = cb {
                js_closure_call0(
                    cb_i64 as *const ClosureHeader,
                    perry_runtime::closure::plain_call_receiver(),
                );
            }
            release_interface(handle);
        }
        return undefined();
    }
    match event.as_str() {
        "line" => {
            LINE_CALLBACK.with(|cb| *cb.borrow_mut() = Some(callback));
            try_register_pump();
            ensure_reader_started();
        }
        "close" => {
            CLOSE_CALLBACK.with(|cb| *cb.borrow_mut() = Some(callback));
        }
        _ => {}
    }
    undefined()
}

/// rl.close() — synchronously pause the input and fire the close callback,
/// matching Node's `Interface.close()` semantics.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_close(_handle: i64) -> f64 {
    match with_interface(_handle, |state| state.uses_custom_stream) {
        Some(true) => {
            close_custom_interface(_handle);
            return undefined();
        }
        // Custom-interface handles are never reused. A missing non-stdin slot
        // therefore means this interface was already closed and released;
        // do not fall through and mutate the unrelated stdin singleton.
        None if _handle != STDIN_READLINE_HANDLE => return undefined(),
        _ => {}
    }
    // Node implements Interface.close() by calling Interface.pause(), which
    // in turn pauses the input stream. Do not mark stdin as EOF: user code can
    // explicitly resume the shared stream after the interface is gone.
    STDIN_PAUSED.store(true, Ordering::Release);
    // Node stops emitting 'line' after close(). Without clearing these, the
    // pump would still deliver a queued late line to the 'line' handler and
    // `has_line_callbacks` would keep the event loop alive.
    QUESTION_CALLBACK.with(|cb| *cb.borrow_mut() = None);
    LINE_CALLBACK.with(|cb| *cb.borrow_mut() = None);
    let _ = end_async_iter(STDIN_READLINE_HANDLE);
    let already = CLOSE_FIRED.with(|f| {
        let was = *f.borrow();
        *f.borrow_mut() = true;
        was
    });
    if !already {
        let cb = CLOSE_CALLBACK.with(|c| c.borrow_mut().take());
        if let Some(cb_i64) = cb {
            let closure = cb_i64 as *const ClosureHeader;
            js_closure_call0(closure, perry_runtime::closure::plain_call_receiver());
        }
    }
    undefined()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_pause(handle: i64) -> i64 {
    match with_interface(handle, |state| (state.uses_custom_stream, state.input)) {
        Some((true, input)) => {
            if let Some(raw) = raw_ptr_from_value(input) {
                let _ = perry_runtime::node_stream::js_node_stream_method_pause(raw);
            }
        }
        Some((false, _)) => {
            // Stdin-backed interface: its input is not a node stream, so
            // pausing must gate the shared stdin state or 'line' delivery
            // keeps flowing (the pump holds queued lines while paused).
            STDIN_PAUSED.store(true, Ordering::Release);
        }
        None => {}
    }
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_resume(handle: i64) -> i64 {
    match with_interface(handle, |state| (state.uses_custom_stream, state.input)) {
        Some((true, input)) => {
            if let Some(raw) = raw_ptr_from_value(input) {
                let _ = perry_runtime::node_stream::js_node_stream_method_resume(raw);
            }
        }
        Some((false, _)) => {
            if !STDIN_DESTROYED.load(Ordering::Acquire) {
                STDIN_PAUSED.store(false, Ordering::Release);
                try_register_pump();
                ensure_reader_started();
            }
        }
        None => {}
    }
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_prompt(handle: i64) -> f64 {
    // Write outside the interface borrow: `call_write_value` can run a JS
    // `write` method that re-enters the interface (RefCell) or allocates
    // while the GC scanner would skip the borrowed slots.
    let out = with_interface_mut(handle, |state| {
        state.cursor_cols = state.prompt.chars().count() as i32;
        (state.output, state.prompt.clone())
    });
    if let Some((output, prompt)) = out {
        call_write_value(output, &prompt);
    }
    undefined()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_set_prompt(handle: i64, prompt_ptr: *const StringHeader) -> f64 {
    let prompt = string_header_to_string(prompt_ptr);
    with_interface_mut(handle, |state| {
        state.prompt = prompt;
    });
    undefined()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_get_prompt(handle: i64) -> *mut StringHeader {
    let prompt = with_interface(handle, |state| state.prompt.clone()).unwrap_or_default();
    js_string_from_bytes(prompt.as_ptr(), prompt.len() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_write(handle: i64, chunk: f64) -> f64 {
    let text = value_to_string(chunk);
    // Node's Interface.write() writes the chunk to the output stream. Write
    // outside the borrow (see js_readline_prompt).
    let output = with_interface_mut(handle, |state| {
        state.cursor_cols = state.cursor_cols.max(text.chars().count() as i32);
        state.output
    });
    if let Some(output) = output {
        call_write_value(output, &text);
    }
    undefined()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_get_cursor_pos(handle: i64) -> i64 {
    let (cols, rows) =
        with_interface(handle, |state| (state.cursor_cols, state.cursor_rows)).unwrap_or((0, 0));
    let mut fields = [cols as f64, rows as f64];
    unsafe {
        perry_runtime::object::runtime_layouts::RECORD_F568_0::build_record(&mut fields) as i64
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_line(handle: i64) -> *mut StringHeader {
    let line = with_interface(handle, |state| state.line.clone()).unwrap_or_default();
    js_string_from_bytes(line.as_ptr(), line.len() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_terminal(handle: i64) -> f64 {
    bool_to_f64(with_interface(handle, |state| state.terminal).unwrap_or(false))
}

// ---------------------------------------------------------------------------
// Public FFI — process.stdin.setRawMode / process.stdin.on (Phase 2)
// ---------------------------------------------------------------------------

/// process.stdin.setRawMode(enabled) — toggle raw mode on stdin. The
/// boolean comes in as a NaN-boxed JSValue; we extract via
/// `js_is_truthy` semantics (any value other than false/null/undefined/0
/// counts as enable). Returns the stdin handle (Node returns the
/// ReadStream itself for chaining).
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_set_raw_mode(enabled: f64) -> f64 {
    ensure_stdin_listeners_provider_registered();
    if STDIN_DESTROYED.load(Ordering::Acquire) {
        throw_type_error("process.stdin.setRawMode cannot be used after process.stdin.destroy()");
    }
    let truthy = perry_runtime::value::js_is_truthy(enabled) != 0;
    if truthy {
        let _ = termios_impl::enable();
        RAW_MODE.store(true, Ordering::Release);
    } else {
        let _ = termios_impl::disable();
        RAW_MODE.store(false, Ordering::Release);
    }
    perry_runtime::os::set_process_stdin_raw_state(truthy);
    try_register_pump();
    ensure_reader_started();
    // Any non-undefined value serves here; Node returns `this`.
    perry_runtime::value::js_nanbox_handle(STDIN_READLINE_HANDLE)
}

/// process.stdin.on(event, callback) — register a callback for raw-mode
/// stdin events. Supported events: "data" (raw byte chunk as a string),
/// "keypress" (parsed key info — see below), "end" (alias for the
/// readline 'close' event since Node fires 'end' on stdin EOF).
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_stdin_on(event_ptr: *const StringHeader, callback: i64) -> f64 {
    // This is the extern codegen lowers `process.stdin.on(...)` to directly
    // (bypassing stdin_on_op) — the listener lists it fills are GC roots the
    // moving collector must rewrite.
    ensure_gc_scanner_registered();
    if event_ptr.is_null() || !perry_runtime::os::process_stdin_is_owned_here() {
        return undefined();
    }
    if STDIN_DESTROYED.load(Ordering::Acquire) {
        throw_type_error("process.stdin.on cannot be used after process.stdin.destroy()");
    }
    let event = string_header_to_string(event_ptr);
    perry_runtime::os::note_process_stdin_listener(&event);
    match event.as_str() {
        "data" => {
            // Install the provider first: it migrates listeners registered
            // earlier through the runtime, which must stay ahead of this one.
            try_register_pump();
            perry_runtime::os::add_stdin_listener_entry(&DATA_CALLBACKS, callback, 0);
            // A 'data' listener switches stdin into flowing mode (Node
            // auto-resumes on the first data listener). Tell the reader to
            // deliver cooked input as 'data' chunks even without raw mode.
            STDIN_DATA_FLOWING.store(true, Ordering::Release);
            ensure_reader_started();
        }
        "keypress" => {
            perry_runtime::os::add_stdin_listener_entry(&KEYPRESS_CALLBACKS, callback, 0);
            try_register_pump();
            ensure_reader_started();
        }
        // Paused ("pull") mode — `on("readable", …)` + `read()`. Node TUIs use
        // this as much as the flowing `on("data", …)` form, and it was silently
        // dropped by the catch-all below: the listener was never registered, the
        // reader never started, and the keyboard was dead. Deliberately does NOT
        // set STDIN_DATA_FLOWING: in paused mode the bytes are not pushed to a
        // listener, they are buffered until the consumer pulls them.
        "readable" => {
            try_register_pump();
            perry_runtime::os::add_stdin_listener_entry(&READABLE_CALLBACKS, callback, 0);
            STDIN_PULL_MODE.store(true, Ordering::Release);
            ensure_reader_started();
        }
        "end" | "close" => {
            // Node supports many `end` listeners; keep them all (see
            // STDIN_END_CALLBACKS). Registering one does not start reading:
            // `end` fires once another consumer drives stdin to EOF.
            try_register_pump();
            perry_runtime::os::add_stdin_listener_entry(&STDIN_END_CALLBACKS, callback, 0);
        }
        _ => {}
    }
    undefined()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_stdin_remove_listener(
    event_ptr: *const StringHeader,
    callback: i64,
) -> f64 {
    if event_ptr.is_null() {
        return perry_runtime::value::js_nanbox_handle(STDIN_READLINE_HANDLE);
    }
    let event = string_header_to_string(event_ptr);
    match event.as_str() {
        "readable" => {
            if let Ok(mut v) = READABLE_CALLBACKS.lock() {
                v.retain(|registered| registered.cb != callback);
                if v.is_empty() {
                    STDIN_PULL_MODE.store(false, Ordering::Release);
                }
            }
        }
        "end" | "close" => {
            if let Ok(mut v) = STDIN_END_CALLBACKS.lock() {
                v.retain(|registered| registered.cb != callback);
            }
        }
        "data" => {
            if let Ok(mut v) = DATA_CALLBACKS.lock() {
                v.retain(|registered| registered.cb != callback);
                if v.is_empty() {
                    STDIN_DATA_FLOWING.store(false, Ordering::Release);
                }
            }
        }
        "keypress" => {
            if let Ok(mut v) = KEYPRESS_CALLBACKS.lock() {
                v.retain(|registered| registered.cb != callback);
            }
        }
        _ => {}
    }
    perry_runtime::value::js_nanbox_handle(STDIN_READLINE_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_stdin_pause() -> f64 {
    STDIN_PAUSED.store(true, Ordering::Release);
    perry_runtime::os::note_process_stdin_paused();
    perry_runtime::value::js_nanbox_handle(STDIN_READLINE_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_stdin_resume() -> f64 {
    if !STDIN_DESTROYED.load(Ordering::Acquire) {
        STDIN_PAUSED.store(false, Ordering::Release);
        perry_runtime::os::note_process_stdin_resumed();
        try_register_pump();
        ensure_reader_started();
    }
    perry_runtime::value::js_nanbox_handle(STDIN_READLINE_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_stdin_unref() -> f64 {
    STDIN_REFED.store(false, Ordering::Release);
    perry_runtime::value::js_nanbox_handle(STDIN_READLINE_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_stdin_ref() -> f64 {
    if !STDIN_DESTROYED.load(Ordering::Acquire) {
        STDIN_REFED.store(true, Ordering::Release);
    }
    perry_runtime::value::js_nanbox_handle(STDIN_READLINE_HANDLE)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_stdin_destroy() -> f64 {
    STDIN_DESTROYED.store(true, Ordering::Release);
    STDIN_REFED.store(false, Ordering::Release);
    STDIN_PAUSED.store(true, Ordering::Release);
    RAW_MODE.store(false, Ordering::Release);
    STDIN_DATA_FLOWING.store(false, Ordering::Release);
    EOF_REACHED.store(true, Ordering::Release);
    STDIN_END_FIRED.store(true, Ordering::Release);
    let _ = termios_impl::disable();
    if let Ok(mut q) = PENDING_DATA.lock() {
        q.clear();
    }
    if let Ok(mut p) = PENDING_ESCAPE.lock() {
        p.clear();
    }
    if let Ok(mut deadline) = PENDING_ESCAPE_DEADLINE.lock() {
        *deadline = None;
    }
    if let Ok(mut q) = PENDING_LINES.lock() {
        q.clear();
    }
    if let Ok(mut q) = PENDING_INPUT.lock() {
        q.clear();
    }
    if let Ok(mut q) = PENDING_LINE_BYTES.lock() {
        q.clear();
    }
    if let Ok(mut v) = DATA_CALLBACKS.lock() {
        v.clear();
    }
    if let Ok(mut v) = KEYPRESS_CALLBACKS.lock() {
        v.clear();
    }
    if let Ok(mut v) = READABLE_CALLBACKS.lock() {
        v.clear();
    }
    QUESTION_CALLBACK.with(|cb| *cb.borrow_mut() = None);
    LINE_CALLBACK.with(|cb| *cb.borrow_mut() = None);
    CLOSE_CALLBACK.with(|cb| *cb.borrow_mut() = None);
    CLOSE_FIRED.with(|f| *f.borrow_mut() = true);
    perry_runtime::os::mark_process_stdin_destroyed();
    perry_runtime::value::js_nanbox_handle(STDIN_READLINE_HANDLE)
}

// ---------------------------------------------------------------------------
// Drain / pump — lives in `pump.rs` (this file was past the 2000-line CI
// cap). Re-exported so the `readline::*` path in lib.rs keeps exposing the
// `js_readline_process_pending` / `js_readline_has_active` externs.
// ---------------------------------------------------------------------------

mod pump;
pub(crate) use pump::js_readline_next_wake_ms;
pub use pump::{js_readline_has_active, js_readline_process_pending};

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod test_support;

#[cfg(test)]
mod mod_tests;
