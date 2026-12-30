use super::process_stream_write::{
    string_encoding_tag, with_write_bytes, write_stderr, write_stdout,
};
use crate::string::StringHeader;
use std::cell::RefCell;

/// Node's `stream.write(chunk[, encoding][, callback])` passes an optional
/// completion callback as the last argument (whichever of the two trailing args
/// is a function). Node invokes it — asynchronously, never synchronously — once
/// the chunk has been handled, with no error argument on success.
///
/// #6672: perry's write stubs used to ignore it entirely, so
/// `await new Promise(r => process.stdout.write(x, r))` never resolved — the
/// promise hung, its awaiter never resumed, and the event loop drained and
/// exited with the continuation (and any `process.exitCode` it would have set)
/// left unrun. That is the pi print-mode exit-code divergence: pi's
/// `flushRawStdout` awaits exactly this callback, so on a request error the
/// natural-exit code stayed 0 where Node exits 1.
///
/// Pick the trailing callback and schedule it on the next tick (matching Node's
/// async completion contract). A missing/non-function arg is a no-op.
fn schedule_write_callback(arg2: f64, arg3: f64) {
    // `write(chunk, cb)` or `write(chunk, encoding, cb)`.
    let callable = crate::object::value_is_callable;
    if let Some(callback) = [arg3, arg2].into_iter().find(|arg| callable(*arg)) {
        let null = f64::from_bits(crate::value::TAG_NULL);
        crate::node_stream::queue_write_error_callback(callback, null);
    }
}

/// The closure pointer of `value` if it is a callable function, else 0.
fn callable_closure_ptr(value: f64) -> usize {
    let bits = value.to_bits();
    if crate::value::JSValue::from_bits(bits).is_pointer() {
        let ptr = (bits & crate::value::POINTER_MASK) as usize;
        if crate::closure::is_closure_ptr(ptr) {
            return ptr;
        }
    }
    0
}

/// The fd of a process stream singleton receiver: stderr is fd 2, stdout
/// fd 1. `None` for any other receiver.
fn singleton_write_fd(this: f64) -> Option<i32> {
    let bits = this.to_bits();
    if !crate::value::JSValue::from_bits(bits).is_pointer() {
        return None;
    }
    let ptr = (bits & crate::value::POINTER_MASK) as usize;
    if STDERR_STREAM_SINGLETON.with(|slot| *slot.borrow() == ptr) {
        return Some(2);
    }
    if STDOUT_STREAM_SINGLETON.with(|slot| *slot.borrow() == ptr) {
        return Some(1);
    }
    None
}

/// `value` is `process.stdout` or `process.stderr`.
pub(crate) fn is_process_output_stream(value: f64) -> bool {
    singleton_write_fd(value).is_some()
}

/// The fd a `write` call lands on, from its receiver: a singleton's own fd,
/// and for any other receiver (a derived stream, a Proxy, `Reflect.apply`
/// with a foreign `this`) its `fd` property when that is 2, else fd 1. The
/// `fd` read can run a getter.
fn write_receiver_fd(this: f64) -> i32 {
    if let Some(fd) = singleton_write_fd(this) {
        return fd;
    }
    let bits = this.to_bits();
    if !crate::value::JSValue::from_bits(bits).is_pointer() {
        return 1;
    }
    let fd = crate::object::js_object_get_field_by_name_f64(
        (bits & crate::value::POINTER_MASK) as *const crate::object::ObjectHeader,
        string_key(b"fd"),
    );
    if fd == 2.0 { 2 } else { 1 }
}

crate::perry_thread_local! {
    /// The Buffer tag that `setDefaultEncoding()` gave `process.stdout` and
    /// `process.stderr`.
    static STDIO_DEFAULT_ENCODING: [std::cell::Cell<i32>; 2] =
        const { [std::cell::Cell::new(0), std::cell::Cell::new(0)] };
}

/// Keep `encoding`, a name `Buffer` knows, when `stream` is a stdio singleton.
pub(crate) fn set_stdio_default_encoding(stream: f64, encoding: f64) {
    if let Some(fd) = singleton_write_fd(stream) {
        let tag = crate::buffer::js_encoding_tag_from_value(encoding);
        STDIO_DEFAULT_ENCODING.with(|tags| tags[usize::from(fd == 2)].set(tag));
    }
}

/// The default encoding of a `write` receiver that is no singleton itself: that
/// of the first stream on its prototype chain, whatever its `fd` says. A
/// constructed `tty.WriteStream` has UTF-8. A Proxy stands for its target, and
/// no trap runs. `fd` names the stream when the chain holds none.
fn write_receiver_default(receiver: f64, fd: i32) -> i32 {
    let mut value = receiver;
    for _ in 0..32 {
        if crate::proxy_hooks::proxy_is_proxy(value) != 0 {
            value = crate::proxy_hooks::proxy_target(value);
            continue;
        }
        if !crate::value::JSValue::from_bits(value.to_bits()).is_pointer() {
            break;
        }
        if let Some(fd) = singleton_write_fd(value) {
            return stdio_default_encoding(fd);
        }
        if crate::tty::is_tty_stream_instance(value, "WriteStream") {
            return 0;
        }
        value = crate::object::js_object_get_prototype_of(value);
    }
    stdio_default_encoding(fd)
}

fn stdio_default_encoding(fd: i32) -> i32 {
    STDIO_DEFAULT_ENCODING.with(|tags| tags[usize::from(fd == 2)].get())
}

/// [`write_chunk_in_encoding`] for `process.stdout` and `process.stderr`, with
/// the default encoding the program gave them.
pub(crate) fn write_chunk_to_fd(fd: i32, chunk: f64, arg2: f64, arg3: f64) -> f64 {
    write_chunk_in_encoding(fd, stdio_default_encoding(fd), chunk, arg2, arg3)
}

/// Write `chunk` to `fd` (2 is stderr, anything else stdout) and schedule the
/// optional completion callback, as every stream `write` does. `default` is
/// the Buffer tag a string is read in when the call names no encoding.
pub(crate) fn write_chunk_in_encoding(
    fd: i32,
    default: i32,
    chunk: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    crate::validators::refuse_key_chunk(chunk);
    crate::validators::validate_write_encoding(chunk, arg2);
    if end::is_ending(fd) {
        let callback = match callable_closure_ptr(arg3) {
            0 => arg2,
            _ => arg3,
        };
        let scope = crate::gc::RuntimeHandleScope::new();
        let callback = scope.root_nanbox_f64(callback);
        let error = crate::node_stream::writable_write_after_end_error();
        crate::node_stream::queue_write_error_callback(callback.get_nanbox_f64(), error);
        return f64::from_bits(crate::value::TAG_FALSE);
    }
    let encoding = string_encoding_tag(arg2, default);
    if fd == 2 {
        with_write_bytes(chunk, encoding, write_stderr);
    } else {
        with_write_bytes(chunk, encoding, write_stdout);
    }
    schedule_write_callback(arg2, arg3);
    f64::from_bits(crate::value::TAG_TRUE)
}

/// The `write` that `process.stdout` and `process.stderr` inherit (from
/// `process.stdio.<prototype>`, and from `tty.WriteStream.prototype` on a
/// terminal). Puts the chunk's bytes on the receiver's fd — a binary chunk
/// verbatim, a string encoded per `arg2` when that is an encoding name
/// (#10903, see [`with_write_bytes`]) — without appending a newline, then
/// fires the optional completion callback (see [`schedule_write_callback`]).
extern "C" fn process_stream_write_stub(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    chunk: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    if let Some(fd) = singleton_write_fd(this.as_f64()) {
        return write_chunk_to_fd(fd, chunk, arg2, arg3);
    }
    // The receiver's `fd` getter is user code that can move the arguments.
    let scope = crate::gc::RuntimeHandleScope::new();
    let [receiver, chunk, arg2, arg3] =
        [this.as_f64(), chunk, arg2, arg3].map(|value| scope.root_nanbox_f64(value));
    let fd = write_receiver_fd(receiver.get_nanbox_f64());
    let default = write_receiver_default(receiver.get_nanbox_f64(), fd);
    let [chunk, arg2, arg3] = [chunk, arg2, arg3].map(|value| value.get_nanbox_f64());
    write_chunk_in_encoding(fd, default, chunk, arg2, arg3)
}

/// The shared `write` closure value, stored on the stdio and tty prototypes.
/// `write` takes up to three positional args — `write(chunk[, encoding][,
/// callback])`; the info declares all three, so dispatch pads/truncates to
/// exactly the three the stub takes, and sizing the call to the call site
/// would drop the trailing callback (#6672).
pub(crate) fn process_stream_write_value() -> f64 {
    let closure = crate::closure::js_closure_alloc_singleton(
        crate::fn_info!(#[realm(realm_decl! { "process.stdio.<prototype>.write", provider = closure_alloc; "node:tty.WriteStream.prototype.write", provider = closure_alloc; })] export crate::os::process_streams::process_stream_write_stub, 3; with_declared(3)),
    );
    crate::object::set_bound_native_closure_name(closure, "write");
    crate::object::set_builtin_closure_length(closure as usize, 3);
    crate::value::js_nanbox_pointer(closure as i64)
}

/// `process.stdio.<prototype>`: the [[Prototype]] of the non-TTY
/// `process.stdout` / `process.stderr`, holding their `write` and inheriting
/// from `stream.Writable.prototype`. Built once; the slot is a mutable GC root.
pub(super) fn process_stdio_prototype_bits() -> u64 {
    if let Some(bits) = STDIO_PROTOTYPE.with(|slot| {
        let slot = *slot.borrow();
        (slot != 0).then(|| crate::value::JSValue::pointer(slot as *const u8).bits())
    }) {
        return bits;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let writable = scope.root_nanbox_f64(crate::node_stream::stream_prototype_value("Writable"));
    let keys = b"write\0end\0";
    let proto = scope.root_raw_mut_ptr(crate::realm_decl! { birth crate::object::js_object_alloc_with_shape(
        0x7FFF_FF2A,
        2,
        keys.as_ptr(),
        keys.len() as u32,
    ); realm { "process.stdio.<prototype>", extends = "node:stream.Writable.prototype", members = { write, attrs = writable | enumerable | configurable; end, attrs = writable | enumerable | configurable; }; } });
    let write = process_stream_write_value();
    let end = end::process_stream_end_value();
    let proto = proto.with_mut_ptr::<crate::object::ObjectHeader, _>(|p| {
        crate::object::js_object_set_field(p, 0, crate::value::JSValue::from_bits(write.to_bits()));
        crate::object::js_object_set_field(p, 1, crate::value::JSValue::from_bits(end.to_bits()));
        crate::object::prototype_chain::object_set_static_prototype(
            p as usize,
            writable.get_nanbox_u64(),
        );
        p as usize
    });
    STDIO_PROTOTYPE.with(|slot| *slot.borrow_mut() = proto);
    crate::value::JSValue::pointer(proto as *const u8).bits()
}

/// `write` impl for process.stdin. Reading from stdin via `.write` is
/// nonsensical; keep it as a no-op that returns `true`, but still honor the
/// optional completion callback so an awaited `stdin.write(x, cb)` resolves.
extern "C" fn process_stdin_write_noop_stub(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _chunk: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    schedule_write_callback(arg2, arg3);
    f64::from_bits(crate::value::TAG_TRUE)
}

extern "C" fn process_stream_emit_stub(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_TRUE)
}

extern "C" fn process_stream_on_once_stub(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// #3962: set when a TUI tears down stdin via `process.stdin.destroy()` or
/// `.pause()`. `perry-stdlib`'s readline `has_active` consults
/// `stdin_is_detached()` so the runtime stops holding the event loop open for
/// the stdin reader, letting the process quiesce after teardown without an
/// explicit `process.exit()`.
///
/// `unref()` does not set this latch: the fd-0 reader below breaks its loop and exits on
/// it. `unref()` sets `STDIN_UNREFED` instead (#9676).
static STDIN_DETACHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// #9676: set by `process.stdin.unref()`, cleared by `.ref()`.
///
/// Node's `ref`/`unref` govern ONLY whether the handle keeps the event loop
/// alive — an unref'd stdin still delivers data. So this flag feeds the
/// liveness view (`stdin_is_detached`) but NOT the reader loop, which keeps
/// reading. That separation is what makes the pair symmetric: `ref()` restores
/// the hold, and no keystroke is lost in between.
static STDIN_UNREFED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True once `process.stdin` no longer holds the event loop open — either it
/// was detached (`destroy`/`pause`) or it was `unref()`d. This is the LIVENESS
/// view; the fd-0 reader uses `stdin_reader_should_stop()` instead, which
/// deliberately ignores `unref`.
pub fn stdin_is_detached() -> bool {
    STDIN_DETACHED.load(std::sync::atomic::Ordering::Acquire)
        || STDIN_UNREFED.load(std::sync::atomic::Ordering::Acquire)
}

/// Whether the fd-0 reader thread should stop. `unref()` must NOT stop it
/// (#9676) — only an explicit `destroy()`/`pause()` does.
fn stdin_reader_should_stop() -> bool {
    STDIN_DETACHED.load(std::sync::atomic::Ordering::Acquire)
}

/// `destroy`/`pause` impl for `process.stdin` — releases the stdin reader's
/// hold on the event loop and stops the reader. No-op return (`undefined`).
extern "C" fn process_stdin_detach_stub(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    STDIN_DETACHED.store(true, std::sync::atomic::Ordering::Release);
    note_process_stdin_paused();
    // #9676: mirror it into readline's flow state, so `pause()` means the same
    // thing whichever spelling reached it (and so the `resume()` below is a
    // true inverse rather than a partial one).
    if let Some(pause) = stdin_flow_op(&STDIN_FLOW_PAUSE_FN) {
        pause();
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `process.stdin.unref()` — drop the event-loop hold WITHOUT stopping
/// delivery (#9676). Node's contract: an unref'd stdin still emits `'data'`.
extern "C" fn process_stdin_unref_stub(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    STDIN_UNREFED.store(true, std::sync::atomic::Ordering::Release);
    this.as_f64()
}

/// `process.stdin.ref()` — restore the event-loop hold (#9676). Was a no-op
/// stub, which is what made `unref()` a one-way latch.
///
/// Deliberately does NOT start the shared reader. `ref` is the inverse of
/// `unref` and nothing more, exactly as in Node: it does not resume a paused
/// stream. `resume()` remains the one call that restarts a stopped reader.
extern "C" fn process_stdin_ref_stub(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    STDIN_UNREFED.store(false, std::sync::atomic::Ordering::Release);
    this.as_f64()
}

thread_local! {
    static STDIN_STREAM_SINGLETON: RefCell<usize> = const { RefCell::new(0) };
    static STDOUT_STREAM_SINGLETON: RefCell<usize> = const { RefCell::new(0) };
    static STDERR_STREAM_SINGLETON: RefCell<usize> = const { RefCell::new(0) };
}

#[cfg(test)]
thread_local! {
    /// Test seam: runs at the start of the stdout birth.
    pub(crate) static BIRTH_TEST_HOOK: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
}

crate::perry_thread_local! {
    static STDIO_PROTOTYPE: RefCell<usize> = const { RefCell::new(0) };
    /// `end()` of stdout and of stderr waits for its tick.
    static STDIO_ENDING: std::cell::Cell<[bool; 2]> = const { std::cell::Cell::new([false; 2]) };
}

fn string_key(key: &[u8]) -> *mut StringHeader {
    crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32)
}

fn set_stdin_bool_field(name: &[u8], value: bool) {
    STDIN_STREAM_SINGLETON.with(|slot| {
        let obj = *slot.borrow() as *mut crate::object::ObjectHeader;
        if obj.is_null() {
            return;
        }
        crate::object::js_object_set_field_by_name(
            obj,
            string_key(name),
            f64::from_bits(crate::value::JSValue::bool(value).bits()),
        );
    });
}

/// Field slot of `readableFlowing` on the stdin shape; see the key list in
/// `os_process_streams_build.rs`.
const STDIN_FLOWING_FIELD: u32 = 24;

/// `process.stdin.readableFlowing`: 0 = `null` (paused, nobody asked for data),
/// 1 = `true`, 2 = `false`. Node's Readable starts at `null`; only a `data`
/// listener, `resume()` or `pipe()` flip it to `true`, and `pause()` or a
/// `readable` listener flip it to `false`.
static STDIN_FLOWING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn stdin_flowing_value() -> f64 {
    f64::from_bits(
        match STDIN_FLOWING.load(std::sync::atomic::Ordering::Acquire) {
            1 => crate::value::TAG_TRUE,
            2 => crate::value::TAG_FALSE,
            _ => crate::value::TAG_NULL,
        },
    )
}

fn set_stdin_flowing(flowing: bool) {
    STDIN_FLOWING.store(
        if flowing { 1 } else { 2 },
        std::sync::atomic::Ordering::Release,
    );
    STDIN_STREAM_SINGLETON.with(|slot| {
        let obj = *slot.borrow() as *mut crate::object::ObjectHeader;
        if !obj.is_null() {
            crate::object::js_object_set_field(
                obj,
                STDIN_FLOWING_FIELD,
                crate::value::JSValue::from_bits(stdin_flowing_value().to_bits()),
            );
        }
    });
}

/// `resume()` / `pipe()`: stdin is flowing.
pub fn note_process_stdin_resumed() {
    set_stdin_flowing(true);
}

/// `pause()`: stdin is explicitly paused.
pub fn note_process_stdin_paused() {
    set_stdin_flowing(false);
}

/// Mirror Node's `Readable.on(event)` flow transitions: a `data` listener
/// resumes a stream that was not explicitly paused, a `readable` listener
/// leaves it paused (`false`), and every other event leaves it untouched.
pub fn note_process_stdin_listener(event: &str) {
    match event {
        "data" => {
            if STDIN_FLOWING.load(std::sync::atomic::Ordering::Acquire) != 2 {
                set_stdin_flowing(true);
            }
        }
        "readable" => set_stdin_flowing(false),
        _ => {}
    }
}

/// `process.stdin.isPaused()`.
extern "C" fn process_stdin_is_paused(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    f64::from_bits(
        crate::value::JSValue::bool(STDIN_FLOWING.load(std::sync::atomic::Ordering::Acquire) == 2)
            .bits(),
    )
}

pub fn set_process_stdin_raw_state(enabled: bool) {
    set_stdin_bool_field(b"isRaw", enabled);
}

pub fn mark_process_stdin_destroyed() {
    STDIN_DETACHED.store(true, std::sync::atomic::Ordering::Release);
    disable_process_stdin_keypress_events();
    set_stdin_bool_field(b"readable", false);
    set_stdin_bool_field(b"readableEnded", true);
    set_stdin_bool_field(b"destroyed", true);
    set_stdin_bool_field(b"closed", true);
    set_stdin_bool_field(b"isRaw", false);
}

// ── #input: process.stdin as a functional raw-mode Readable ──────────────
// Node TUIs read the keyboard via `process.stdin` — real `ink` uses
// `setRawMode(true)` + `on("data", …)`, and the bundle uses
// `setRawMode(!0); on("readable", () => { let c = stdin.read(); while (c !==
// null) { …; c = stdin.read() } })`. The runtime-owned reader
// thread reads fd 0, routes the bytes and wakes the event loop; the loop
// pump (`pump_process_stdin`, called each tick from `js_callback_timer_tick`)
// drains the buffer and fires the registered `data`/`readable` listeners.
static STDIN_BUFFER: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
static STDIN_DATA_LISTENERS: StdinListeners = std::sync::Mutex::new(Vec::new());
static STDIN_READABLE_LISTENERS: StdinListeners = std::sync::Mutex::new(Vec::new());
// `end`/`close` listeners. Node fires `'end'` on stdin EOF; code that reads a
// prompt via `process.stdin.once('end', …)` (racing a timeout) relies on it.
// These fire from the main-thread pump once the reader hits EOF and the byte
// buffer has drained (so `'data'` precedes `'end'`, per Node).
static STDIN_END_LISTENERS: StdinListeners = std::sync::Mutex::new(Vec::new());

/// One entry of a stdin listener list, in registration order: the closure
/// pointer and whether it was registered with `once`. perry-stdlib's readline
/// keeps its lists in the same form.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StdinListener {
    pub cb: i64,
    pub once: bool,
}

pub type StdinListeners = std::sync::Mutex<Vec<StdinListener>>;

/// Add `cb` to `list` with `STDIN_LISTENER_*` `flags`.
pub fn add_stdin_listener_entry(list: &StdinListeners, cb: i64, flags: i32) {
    let entry = StdinListener {
        cb,
        once: flags & STDIN_LISTENER_ONCE != 0,
    };
    let mut v = list
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if flags & STDIN_LISTENER_PREPEND != 0 {
        v.insert(0, entry);
    } else {
        v.push(entry);
    }
}

/// Remove the `once` entry for `cb`, the closure about to run for an emit:
/// Node's `once` wrapper removes itself before it calls the listener. `cb` is
/// the pointer reloaded from the dispatch handle, which the GC root scanner
/// keeps equal to the list entry.
pub fn remove_fired_once(list: &StdinListeners, cb: i64) {
    let mut v = list
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(i) = v.iter().position(|l| l.once && l.cb == cb) {
        v.remove(i);
    }
}

/// turnloop P0: set before the first push into any of the listener lists
/// above and never cleared. Until then those lists are provably empty, so
/// `stdin_listeners_keep_loop_alive` — asked on every event-loop turn — answers
/// with one atomic load instead of three mutexes. After it, the exact check runs.
static STDIN_LISTENERS_ARMED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// fd 0 is the primary agent's: Node gives a Worker its own `process.stdin`,
/// never the terminal. The byte buffer and every listener list here are
/// process-global and hold closures of the heap that registered them, so only
/// the primary agent registers into them, drains them or is kept alive by
/// them. A worker's event loop draining them swallowed the main thread's input
/// and ran main-heap closures on the worker thread.
pub fn process_stdin_is_owned_here() -> bool {
    crate::agent::current_agent() == crate::agent::PRIMARY_AGENT
}

fn arm_stdin_listeners() {
    // #11471: the hook must exist before the first entry does.
    static REGISTER_THREAD_EXIT_HOOK: std::sync::Once = std::sync::Once::new();
    REGISTER_THREAD_EXIT_HOOK.call_once(|| {
        crate::arena::thread_exit::register_thread_exit_range_hook(
            release_stdin_listeners_in_freed_ranges,
        );
    });
    STDIN_LISTENERS_ARMED.store(true, std::sync::atomic::Ordering::Release);
}

/// #11471: drop every stdin listener whose closure lives in an exiting
/// thread's arena. The lists are process-global while `process.stdin.on`
/// can run on any thread; left behind, the main-thread pump would call a freed
/// (or reused) closure address and the root scanner would visit it. Removing
/// the entries also keeps `stdin_listeners_keep_loop_alive` honest: a dead
/// thread's listener no longer pins the event loop open. Registered (from
/// `arm_stdin_listeners`, which every push runs first) rather than called from
/// `release_freed_ranges`, because this module is private to `os`.
fn release_stdin_listeners_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges) {
    for list in [
        &STDIN_DATA_LISTENERS,
        &STDIN_READABLE_LISTENERS,
        &STDIN_END_LISTENERS,
    ] {
        list.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|l| !freed.holds_i64(l.cb));
    }
}
// Set by the reader thread on fd-0 EOF; observed by the main-thread pump.
static STDIN_EOF_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// Set once the `'end'`/`'close'` listeners have fired, so they fire at most once.
static STDIN_END_FIRED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static STDIN_READER_STARTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Optional consumer installed by perry-stdlib's readline implementation.
///
/// fd 0 must have exactly one physical reader: two threads holding `StdinLock` leave the
/// winner every byte and the other parked forever. The runtime owns the
/// sole reader and forwards each read (and EOF) through these callbacks when
/// readline is linked. The callbacks only enqueue Rust-owned bytes/flags; JS
/// dispatch remains on the main-thread pumps.
static STDIN_READER_DATA_FN: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
static STDIN_READER_EOF_FN: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// Serializes the initial buffered-byte handoff with live reader deliveries.
/// Without it, a read that arrives just after callback registration could be
/// forwarded before bytes that the runtime reader had already buffered.
static STDIN_READER_ROUTE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn stdin_reader_data_consumer() -> Option<extern "C" fn(*const u8, usize)> {
    let ptr = STDIN_READER_DATA_FN.load(std::sync::atomic::Ordering::Acquire);
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `js_register_stdin_reader_consumer` stores this exact ABI.
        Some(unsafe { std::mem::transmute::<*mut (), extern "C" fn(*const u8, usize)>(ptr) })
    }
}

fn stdin_reader_eof_consumer() -> Option<extern "C" fn()> {
    let ptr = STDIN_READER_EOF_FN.load(std::sync::atomic::Ordering::Acquire);
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `js_register_stdin_reader_consumer` stores this exact ABI.
        Some(unsafe { std::mem::transmute::<*mut (), extern "C" fn()>(ptr) })
    }
}

/// Register readline as a subscriber to the runtime-owned fd-0 reader.
///
/// Bytes read before stdlib initialized are handed over synchronously while
/// the route lock is held, preserving their order relative to future reads.
#[unsafe(no_mangle)]
pub extern "C" fn js_register_stdin_reader_consumer(
    on_data: extern "C" fn(*const u8, usize),
    on_eof: extern "C" fn(),
) {
    let _route = STDIN_READER_ROUTE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    STDIN_READER_DATA_FN.store(on_data as *mut (), std::sync::atomic::Ordering::Release);
    STDIN_READER_EOF_FN.store(on_eof as *mut (), std::sync::atomic::Ordering::Release);

    let pending = STDIN_BUFFER
        .lock()
        .map(|mut bytes| std::mem::take(&mut *bytes))
        .unwrap_or_default();
    if !pending.is_empty() {
        on_data(pending.as_ptr(), pending.len());
    }
    if STDIN_EOF_SEEN.load(std::sync::atomic::Ordering::Acquire) {
        on_eof();
    }
}

/// Serializes the reader's decision to STOP with every request to (re)START it
/// (#10895).
///
/// `pause()` sets `STDIN_DETACHED`; the reader notices at the top of its loop
/// and exits, and `resume()` clears the latch and calls `ensure_stdin_reader`,
/// which spawns a reader only when `STDIN_READER_STARTED` is false. Those two
/// flags are separate, so without the lock this interleaving loses the restart for good:
///
///   reader: sees `STDIN_DETACHED == true`, decides to exit
///   main:   `resume()` → `STDIN_DETACHED = false`; CAS(STARTED: false→true)
///           FAILS — the dying reader has not cleared STARTED yet
///   reader: clears STARTED and is gone
///
/// fd 0 then has no reader while every liveness view still says stdin is open
/// and flowing, so the process idles forever with input unread. The async
/// iterator pauses/resumes the source once per delivered chunk, so a piped
/// `for await (const chunk of process.stdin)` rolled this dice hundreds of
/// times per megabyte.
///
/// Holding this lock across the reader's check-and-clear and across the
/// restart CAS makes the two atomic with respect to each other: a restart
/// request either runs entirely before the stop decision (the reader then sees
/// the cleared latch and keeps going) or entirely after it (STARTED is already
/// false, so a fresh reader is spawned). It is never held across `read()`.
static STDIN_READER_LIFECYCLE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn stdin_reader_lifecycle() -> std::sync::MutexGuard<'static, ()> {
    STDIN_READER_LIFECYCLE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The stop half of the lifecycle handshake, over an explicit slot flag so the
/// unit tests can replay interleavings without touching the process-global
/// one. `should_stop` is evaluated UNDER the lock, and a true answer releases
/// the slot in the same step.
fn reader_slot_claim_stop(
    started: &std::sync::atomic::AtomicBool,
    should_stop: impl FnOnce() -> bool,
) -> bool {
    let _lifecycle = stdin_reader_lifecycle();
    if should_stop() {
        started.store(false, std::sync::atomic::Ordering::Release);
        true
    } else {
        false
    }
}

/// The restart half: true when the caller now owns the (single) reader slot
/// and must spawn the reader.
fn reader_slot_claim_start(started: &std::sync::atomic::AtomicBool) -> bool {
    use std::sync::atomic::Ordering;
    let _lifecycle = stdin_reader_lifecycle();
    started
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
}

/// The reader's top-of-loop stop check. Returns true when the reader must
/// exit; STARTED has then ALREADY been cleared, under the lifecycle lock, so
/// the caller must not clear it again (a late clear would clobber the `true`
/// of a reader respawned in between and let a third one start).
fn stdin_reader_claim_stop() -> bool {
    reader_slot_claim_stop(&STDIN_READER_STARTED, stdin_reader_should_stop)
}

fn stdin_reader_claim_start() -> bool {
    reader_slot_claim_start(&STDIN_READER_STARTED)
}

/// fd 0 reached EOF: record it so the main-thread pump can fire JS
/// `'end'`/`'close'` listeners after the buffer drains, and wake the loop so a
/// final pump runs even when no more bytes arrive (e.g. `< /dev/null`).
fn stdin_deliver_eof() {
    let _route = STDIN_READER_ROUTE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    STDIN_EOF_SEEN.store(true, std::sync::atomic::Ordering::Release);
    if let Some(on_eof) = stdin_reader_eof_consumer() {
        on_eof();
    }
    crate::event_pump::js_notify_main_thread();
}

/// Bytes read from fd 0: to readline's consumer when linked, else the buffer
/// `process.stdin.read()` drains; then wake the loop.
fn stdin_deliver_data(bytes: &[u8]) {
    let _route = STDIN_READER_ROUTE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(on_data) = stdin_reader_data_consumer() {
        on_data(bytes.as_ptr(), bytes.len());
    } else if let Ok(mut q) = STDIN_BUFFER.lock() {
        q.extend_from_slice(bytes);
    }
    crate::event_pump::js_notify_main_thread();
}

/// WASI (preview 1 and 0.2) has no helper threads, so there is no reader
/// thread: the slot only records that the program reads stdin, and the event
/// loop (the ordinary pump with a zero-timeout poll, the park with its wait)
/// watches fd 0 and calls `wasi_stdin_ready` when it is readable. #13953: the
/// WASIp2 build used to spawn the reader thread and panicked in the spawn.
#[cfg(target_os = "wasi")]
pub(crate) fn wasi_stdin_wanted() -> bool {
    use std::sync::atomic::Ordering;
    STDIN_READER_STARTED.load(Ordering::Acquire)
        && !STDIN_EOF_SEEN.load(Ordering::Acquire)
        && !stdin_reader_should_stop()
}

/// fd 0 is readable (or at EOF): one read cannot block, so deliver what it
/// returns exactly as the reader thread does elsewhere.
#[cfg(target_os = "wasi")]
pub(crate) fn wasi_stdin_ready() {
    use std::io::Read;
    let mut buf = [0u8; 65536];
    match std::io::stdin().lock().read(&mut buf) {
        Ok(0) => stdin_deliver_eof(),
        Ok(n) => stdin_deliver_data(&buf[..n]),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
            ) => {}
        // As the reader thread does: a failed read stops the reader.
        Err(_) => STDIN_READER_STARTED.store(false, std::sync::atomic::Ordering::Release),
    }
}

/// The program's stdin as a reader (`agent_state::stdio::read_stdin`).
struct AgentStdin;

impl std::io::Read for AgentStdin {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        crate::agent_state::stdio::read_stdin(buf)
    }
}

fn ensure_stdin_reader() {
    if cfg!(target_os = "wasi") {
        #[cfg(target_os = "wasi")]
        crate::turnloop_net::register_pump();
        stdin_reader_claim_start();
        return;
    }
    // A previous reader may have exited (EOF, error, or explicit detach), which
    // resets `STDIN_READER_STARTED` to false so a later `resume()`/`on(...)`
    // can spin up a fresh reader. The claim is atomic with a live reader's
    // decision to stop (#10895).
    if stdin_reader_claim_start() {
        std::thread::spawn(|| {
            use std::io::Read;
            // On an EOF / error / panic exit, clear STARTED so the reader can
            // be restarted later. The detach exit clears it itself, inside
            // `stdin_reader_claim_stop`, and disarms this guard.
            struct ReaderGuard {
                armed: bool,
            }
            impl Drop for ReaderGuard {
                fn drop(&mut self) {
                    if self.armed {
                        let _lifecycle = stdin_reader_lifecycle();
                        STDIN_READER_STARTED.store(false, std::sync::atomic::Ordering::Release);
                    }
                }
            }
            let mut guard = ReaderGuard { armed: true };
            // fd 0: the process's stdin, or an embedded agent's host-given
            // handle (the null device by default: EOF at once).
            let mut handle = AgentStdin;
            // Read in chunks, not one byte at a time. A paste or a fast-typed
            // burst arrives as many bytes; the old `[0u8; 1]` read did one
            // `read` syscall + one STDIN_BUFFER lock + one main-thread notify
            // (and thus one event-loop wake + pump) PER BYTE, so an N-byte
            // burst paid N round trips. `read` still returns as soon as any
            // bytes are available (it does not wait to fill the buffer), so a
            // lone keystroke is unaffected — it returns 1 byte immediately —
            // while a burst collapses into one lock + one notify.
            // 64 KiB matches Node's pipe read size and the former readline
            // reader's #9489 chunking contract. With this module now owning
            // the sole fd-0 read, a smaller buffer would regress a 1 MiB pipe
            // from ~16 `data` events to hundreds.
            let mut buf = [0u8; 65536];
            loop {
                // #9676: `stdin_reader_should_stop`, NOT `stdin_is_detached` —
                // an `unref()`d stdin still delivers data in Node, and reading
                // the liveness view here is what killed the reader for good.
                // #10895: the check and the STARTED reset are one step under
                // the lifecycle lock, so a concurrent `resume()` can never
                // find STARTED still true for a reader that is already leaving.
                if stdin_reader_claim_stop() {
                    guard.armed = false;
                    break;
                }
                match handle.read(&mut buf) {
                    Ok(0) => {
                        stdin_deliver_eof();
                        break;
                    }
                    Ok(n) => stdin_deliver_data(&buf[..n]),
                    Err(_) => break,
                }
            }
        });
    }
}

/// Start (or restart) the single runtime-owned fd-0 reader.
///
/// Readline calls this after installing its consumer callbacks. Keeping the
/// compare/exchange in this module makes it impossible for the two surfaces to
/// race separate `StdinLock`s again.
pub fn ensure_process_stdin_reader() {
    ensure_stdin_reader();
}

/// Append bytes to the buffer that `process.stdin.read()` drains.
///
/// `process.stdin.on(...)` / `.setRawMode(...)` / `.pause()` / `.resume()` do NOT
/// dispatch on this object — codegen lowers them to direct extern calls into
/// `perry-stdlib`'s readline. `read()` has no such route, so it stays a method
/// here and drains `STDIN_BUFFER`. The shared reader's stdlib consumer deposits
/// non-flowing bytes here so `on("readable")` and `read()` use the same buffer.
/// `perry-stdlib`'s readline owns the `process.stdin` listener lists (codegen
/// lowers `stdin.on(...)` to a direct extern into it), but the stdin *object*
/// lives here — so `stdin.listeners(event)` cannot see them without a bridge.
/// stdlib registers a provider at init; the method below calls through it.
///
/// Node TUIs need this: they suspend the keyboard by reading
/// `stdin.listeners("readable")`, stashing them, and removing each one, then
/// restore them afterwards. With `listeners` missing, that call throws
/// `TypeError: listeners is not a function` and the restore never happens.
static STDIN_LISTENERS_FN: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

#[unsafe(no_mangle)]
pub extern "C" fn js_register_stdin_listeners_provider(f: extern "C" fn(*const u8, usize) -> f64) {
    STDIN_LISTENERS_FN.store(f as *mut (), std::sync::atomic::Ordering::Release);
}

/// Registration ops, owned by perry-stdlib's readline for the same reason as the
/// listener list itself. `addListener`/`removeListener`/`off` on the stdin OBJECT
/// were no-op stubs, so a TUI that registers through an aliased binding —
/// `const {stdin} = props; stdin.addListener("readable", handler)`, which is what
/// real TUI libraries do — had its keyboard handler silently discarded, while the
/// direct `process.stdin.on(...)` form (lowered to a readline extern by codegen)
/// worked. Route both to the same registry so there is one listener list and one
/// fd-0 reader.
static STDIN_ON_FN: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
static STDIN_OFF_FN: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
static STDIN_REMOVE_ALL_FN: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// Encoding set via `process.stdin.setEncoding(enc)`. `None` — Node's default —
/// means `data` chunks arrive as **Buffers**, not strings.
/// Otherwise the encoding's buffer tag (`js_encoding_tag_from_value`).
static STDIN_ENCODING: std::sync::Mutex<Option<i32>> = std::sync::Mutex::new(None);

/// True once `setEncoding` has been called; readline's pump consults this too, so
/// both stdin delivery paths agree on Buffer-vs-string.
pub fn stdin_has_encoding() -> bool {
    STDIN_ENCODING.lock().map(|e| e.is_some()).unwrap_or(false)
}

/// Incremental decode state for `process.stdin`, live once
/// `setEncoding` has been called (#9490).
///
/// `process.stdin` is a process-global stream, so one decoder serves both
/// delivery paths (the runtime's own pump and perry-stdlib's readline pump)
/// and `read()`. Only one of those is ever active for a given program, and
/// sharing the state is what lets a character split across a chunk boundary
/// survive whichever path picks the halves up.
static STDIN_DECODER: std::sync::Mutex<crate::utf8_stream_decoder::Utf8StreamDecoder> =
    std::sync::Mutex::new(crate::utf8_stream_decoder::Utf8StreamDecoder::new());

/// Decode raw stdin bytes under the active `setEncoding`, holding back a
/// trailing incomplete group for the next chunk unless this is the `end`.
/// Returns `None` when there is no text: Node emits no `'data'` event for that.
fn stdin_decode_encoded(chunk: &[u8], end: bool) -> Option<f64> {
    use crate::utf8_stream_decoder::Grouping;
    let encoding = STDIN_ENCODING.lock().ok().and_then(|encoding| *encoding)?;
    let bytes = match Grouping::of_encoding(encoding) {
        Some(grouping) => {
            let mut decoder = STDIN_DECODER
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if end {
                decoder.take_all(chunk, grouping)
            } else {
                decoder.take_complete(chunk, grouping)
            }
        }
        None => chunk.into(),
    };
    if bytes.is_empty() {
        return None;
    }
    let text = crate::buffer::decode_bytes_to_string(&bytes, encoding)
        .unwrap_or_else(|error| error.throw());
    Some(f64::from_bits(
        crate::value::JSValue::string_ptr(text).bits(),
    ))
}

/// End-of-stream flush: the text of a held incomplete group, delivered as its
/// own final `'data'` chunk before `'end'` (Node's
/// `StringDecoder.prototype.end`, and how Node's Readable emits it).
pub fn stdin_encoding_flush_jsvalue() -> Option<f64> {
    stdin_decode_encoded(&[], true)
}

/// A `data` chunk as Node delivers it: a Buffer by default, a decoded string
/// once an encoding is set. `None` means "emit no event for this chunk" —
/// the bytes were absorbed into the decoder's held partial.
pub fn stdin_chunk_jsvalue_opt(chunk: &[u8]) -> Option<f64> {
    if stdin_has_encoding() {
        return stdin_decode_encoded(chunk, false);
    }
    Some(crate::buffer::bytes::from_slice(
        crate::buffer::bytes::Brand::Buffer,
        chunk,
    ))
}

/// `process.stdin.setEncoding(enc)`. Was a no-op stub, which forced every `data`
/// chunk to be delivered as a string. Node delivers a **Buffer** unless an
/// encoding has been set — so code that does `Buffer.concat([buf, chunk])` on
/// stdin data (a normal pattern) got a string and threw. Record the encoding so
/// the reader can decide.
extern "C" fn process_stdin_set_encoding(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    encoding: f64,
) -> f64 {
    let name = stdin_event_name(encoding).unwrap_or_default();
    if let Ok(mut e) = STDIN_ENCODING.lock() {
        *e = (!name.is_empty()).then(|| crate::buffer::js_encoding_tag_from_value(encoding));
    }
    // A new encoding starts a new decoder.
    if let Ok(mut decoder) = STDIN_DECODER.lock() {
        decoder.reset();
    }
    stdin_this_value()
}

/// Flag bits of the `on` op registered below: a one-shot listener, and one
/// that goes ahead of the listeners already registered for its event.
pub const STDIN_LISTENER_ONCE: i32 = 1;
pub const STDIN_LISTENER_PREPEND: i32 = 2;

#[unsafe(no_mangle)]
pub extern "C" fn js_register_stdin_listener_ops(
    on: extern "C" fn(*const u8, usize, i64, i32),
    off: extern "C" fn(*const u8, usize, i64),
    remove_all: extern "C" fn(*const u8, usize, i32),
) {
    STDIN_ON_FN.store(on as *mut (), std::sync::atomic::Ordering::Release);
    STDIN_OFF_FN.store(off as *mut (), std::sync::atomic::Ordering::Release);
    STDIN_REMOVE_ALL_FN.store(remove_all as *mut (), std::sync::atomic::Ordering::Release);
}

/// #9676: perry-stdlib's readline `pause`/`resume`, so the stdin OBJECT's
/// `pause()`/`resume()` reach the same flow state as codegen's literal
/// `process.stdin.pause()` / `.resume()`.
///
/// Without this bridge the two spellings latched DIFFERENT flags. `rl.close()`
/// and a literal `process.stdin.pause()` both set readline's `STDIN_PAUSED`,
/// whose pump branch returns without draining `PENDING_DATA` — while the shared
/// fd-0 reader keeps reading and notifying the main thread. Recovering
/// with an ALIASED `stdin.resume()` (`const s = process.stdin; s.resume()`, and
/// every TUI that holds stdin in a variable) landed on the runtime object stub,
/// which cleared only the runtime's own flags and left `STDIN_PAUSED` set for
/// the life of the process. The result is exactly the reported wedge: bytes are
/// consumed off the terminal, the process wakes and burns CPU on every
/// keystroke, and nothing is ever dispatched to JS.
static STDIN_FLOW_PAUSE_FN: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());
static STDIN_FLOW_RESUME_FN: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

#[unsafe(no_mangle)]
pub extern "C" fn js_register_stdin_flow_ops(pause: extern "C" fn(), resume: extern "C" fn()) {
    STDIN_FLOW_PAUSE_FN.store(pause as *mut (), std::sync::atomic::Ordering::Release);
    STDIN_FLOW_RESUME_FN.store(resume as *mut (), std::sync::atomic::Ordering::Release);
}

fn stdin_flow_op(slot: &std::sync::atomic::AtomicPtr<()>) -> Option<extern "C" fn()> {
    let p = slot.load(std::sync::atomic::Ordering::Acquire);
    if p.is_null() {
        return None;
    }
    // SAFETY: `js_register_stdin_flow_ops` only ever stores this exact ABI.
    Some(unsafe { std::mem::transmute::<*mut (), extern "C" fn()>(p) })
}

/// Add, remove and remove all listeners of an event.
type StdinOps = (
    extern "C" fn(*const u8, usize, i64, i32),
    extern "C" fn(*const u8, usize, i64),
    extern "C" fn(*const u8, usize, i32),
);

/// True when readline owns the stdin listener registry (it always does once
/// perry-stdlib is linked).
fn stdin_ops_provider() -> Option<StdinOps> {
    let on = STDIN_ON_FN.load(std::sync::atomic::Ordering::Acquire);
    let off = STDIN_OFF_FN.load(std::sync::atomic::Ordering::Acquire);
    let remove_all = STDIN_REMOVE_ALL_FN.load(std::sync::atomic::Ordering::Acquire);
    if on.is_null() || off.is_null() || remove_all.is_null() {
        return None;
    }
    unsafe {
        Some((
            std::mem::transmute::<*mut (), extern "C" fn(*const u8, usize, i64, i32)>(on),
            std::mem::transmute::<*mut (), extern "C" fn(*const u8, usize, i64)>(off),
            std::mem::transmute::<*mut (), extern "C" fn(*const u8, usize, i32)>(remove_all),
        ))
    }
}

/// Move listeners registered on the stdin object before readline initialized
/// into readline's canonical registry. This is called only after stdlib has
/// finished installing the provider, and before the reader-buffer handoff, so
/// no already-read byte can overtake an earlier listener registration.
#[unsafe(no_mangle)]
pub extern "C" fn js_migrate_stdin_listeners_to_provider() {
    let Some((on, _, _)) = stdin_ops_provider() else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    for (name, list) in [
        (b"data".as_slice(), &STDIN_DATA_LISTENERS),
        (b"readable".as_slice(), &STDIN_READABLE_LISTENERS),
        (b"end".as_slice(), &STDIN_END_LISTENERS),
    ] {
        let listeners = list
            .lock()
            .map(|mut listeners| std::mem::take(&mut *listeners))
            .unwrap_or_default();
        let callbacks: crate::gc::RootedSlice<'_> = listeners
            .iter()
            .map(|l| scope.root_raw_const_ptr(l.cb as *const crate::closure::ClosureHeader))
            .collect();
        for (callback, listener) in callbacks.iter().zip(&listeners) {
            let flags = if listener.once {
                STDIN_LISTENER_ONCE
            } else {
                0
            };
            callback.with_const_ptr::<crate::closure::ClosureHeader, _>(|callback| {
                on(name.as_ptr(), name.len(), callback as i64, flags)
            });
        }
    }
}

/// Whether `readline.emitKeypressEvents(process.stdin)` has installed its
/// data-to-keypress parser. Keypress listeners alone do not make Node emit;
/// the readline helper is the plumbing that activates them.
static STDIN_KEYPRESS_EVENTS_ENABLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn stdin_keypress_events_enabled() -> bool {
    STDIN_KEYPRESS_EVENTS_ENABLED.load(std::sync::atomic::Ordering::Acquire)
}

pub fn disable_process_stdin_keypress_events() {
    STDIN_KEYPRESS_EVENTS_ENABLED.store(false, std::sync::atomic::Ordering::Release);
}

/// True when a raw object handle is the process-global stdin singleton.
pub fn is_process_stdin_handle(handle: i64) -> bool {
    STDIN_STREAM_SINGLETON.with(|slot| *slot.borrow() == handle as usize)
}

/// Install the hidden `data` listener used by
/// `readline.emitKeypressEvents(process.stdin)` into the same registry as
/// ordinary stdin data listeners. That makes cooked/piped input flow through
/// the keypress parser too, and lets `removeAllListeners("data")` remove the
/// plumbing exactly as Node does.
pub fn enable_process_stdin_keypress_events(callback: i64) {
    if !process_stdin_is_owned_here() {
        return;
    }
    if STDIN_KEYPRESS_EVENTS_ENABLED.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    note_process_stdin_listener("data");
    if let Some((on, _, _)) = stdin_ops_provider() {
        on(b"data".as_ptr(), 4, callback, 0);
    } else {
        arm_stdin_listeners();
        add_stdin_listener_entry(&STDIN_DATA_LISTENERS, callback, 0);
    }
    ensure_stdin_reader();
}

/// Register `callback` for `event` with `STDIN_LISTENER_*` `flags`: in
/// readline's registry once it owns stdin, else on the runtime lists.
fn add_stdin_listener(this: crate::closure::JsThis, event: f64, callback: f64, flags: i32) -> f64 {
    if !process_stdin_is_owned_here() {
        return stdin_this_value();
    }
    // `keypress` stays on node:stream's emitter, which the keypress parser
    // emits to, so every registration method orders on the same registry.
    let name = stdin_event_name(event).unwrap_or_default();
    if let Some((on, _, _)) = stdin_ops_provider().filter(|_| name != "keypress") {
        let cb = stdin_callback_ptr(callback);
        if cb != 0 {
            note_process_stdin_listener(&name);
            on(name.as_ptr(), name.len(), cb, flags);
        }
        return stdin_this_value();
    }
    register_on_runtime_lists(event, callback, flags);
    this.as_f64()
}

/// `process.stdin.addListener(event, cb)` reached as an object method.
extern "C" fn process_stdin_add_listener(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    add_stdin_listener(this, event, callback, 0)
}

/// `process.stdin.once(event, cb)` reached as an object method.
extern "C" fn process_stdin_add_listener_once(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    add_stdin_listener(this, event, callback, STDIN_LISTENER_ONCE)
}

/// `process.stdin.prependListener(event, cb)`.
extern "C" fn process_stdin_prepend_listener(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    add_stdin_listener(this, event, callback, STDIN_LISTENER_PREPEND)
}

/// `process.stdin.prependOnceListener(event, cb)`.
extern "C" fn process_stdin_prepend_once_listener(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    add_stdin_listener(
        this,
        event,
        callback,
        STDIN_LISTENER_ONCE | STDIN_LISTENER_PREPEND,
    )
}

crate::realm_decl! { info // `process.stdin.removeListener(event, cb)` / `.off(...)`.
// One info for `removeListener` and `off`: both install the same singleton
// function object (`off === removeListener`).
crate::fn_info!(export static PROCESS_STDIN_REMOVE_LISTENER_INFO = crate::os::process_streams::process_stdin_remove_listener, 2; with_declared(2)); realm { process.stdin.off, constructible = true; } }

extern "C" fn process_stdin_remove_listener(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    let cb = stdin_callback_ptr(callback);
    if cb == 0 {
        return stdin_this_value();
    }
    let name = stdin_event_name(event).unwrap_or_default();
    if let Some((_, off, _)) = stdin_ops_provider() {
        off(name.as_ptr(), name.len(), cb);
    }
    // #9399: ALSO drop it from the runtime-local lists. `on`/`once` on the
    // stdin object file listeners here (see `process_stdin_on`), while `off`
    // only ever reached readline's registry — so a listener added and then
    // removed through the object stayed in this list forever. That was merely
    // wasteful until `stdin_listeners_keep_loop_alive` started reporting these
    // lists to the event loop; from then on a program that removes its stdin
    // listener to let itself exit would have been pinned open until EOF, which
    // never comes on a TTY. Remove from both registries so `off` means off.
    for list in [
        &STDIN_DATA_LISTENERS,
        &STDIN_READABLE_LISTENERS,
        &STDIN_END_LISTENERS,
    ] {
        if let Ok(mut l) = list.lock() {
            l.retain(|entry| entry.cb != cb);
        }
    }
    // A `keypress` listener registered before readline's provider existed is
    // kept in node:stream's generic emitter registry (the hidden parser emits
    // there). Removing through the stdin object must reach it too.
    if name == "keypress" {
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(stdin_this_value());
        let event = scope.root_nanbox_f64(event);
        let callback = scope.root_nanbox_f64(callback);
        let stream_raw = crate::value::js_nanbox_get_pointer(stream.get_nanbox_f64());
        if stream_raw != 0 {
            let _ = crate::node_stream::js_node_stream_method_remove_listener(
                stream_raw,
                event.get_nanbox_f64(),
                callback.get_nanbox_f64(),
            );
        }
    }
    stdin_this_value()
}

fn clear_stdin_listener_list(list: &StdinListeners) {
    if let Ok(mut listeners) = list.lock() {
        listeners.clear();
    }
}

/// `process.stdin.removeAllListeners([event])` across both stdin registries.
///
/// The stdin object has its own native listener surface, while
/// `emitKeypressEvents` uses node:stream's hidden EventEmitter storage for its
/// generated `keypress` emission. Both must be cleared or callbacks survive a
/// call that Node treats as authoritative.
extern "C" fn process_stdin_remove_all_listeners(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    event: f64,
) -> f64 {
    let name = stdin_event_name(event);
    if let Some((_, _, remove_all)) = stdin_ops_provider() {
        match name.as_deref() {
            Some(name) => remove_all(name.as_ptr(), name.len(), 1),
            None => remove_all(std::ptr::null(), 0, 0),
        }
    }

    match name.as_deref() {
        Some("data") => {
            clear_stdin_listener_list(&STDIN_DATA_LISTENERS);
            disable_process_stdin_keypress_events();
        }
        Some("readable") => {
            clear_stdin_listener_list(&STDIN_READABLE_LISTENERS);
        }
        Some("end") | Some("close") => {
            clear_stdin_listener_list(&STDIN_END_LISTENERS);
        }
        Some(_) => {}
        None => {
            for list in [
                &STDIN_DATA_LISTENERS,
                &STDIN_READABLE_LISTENERS,
                &STDIN_END_LISTENERS,
            ] {
                clear_stdin_listener_list(list);
            }
            disable_process_stdin_keypress_events();
        }
    }

    // A pre-provider keypress listener lives in node:stream's generic emitter
    // registry, so clear that registry too. Root both values across the array
    // allocations performed by remove-all.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stdin_this_value());
    let event = scope.root_nanbox_f64(event);
    let stream_value = stream.get_nanbox_f64();
    let stream_raw = crate::value::js_nanbox_get_pointer(stream_value);
    if stream_raw != 0 {
        let _ = crate::node_stream::js_node_stream_method_remove_all_listeners(
            stream_raw,
            event.get_nanbox_f64(),
        );
    }
    stream.get_nanbox_f64()
}

/// `process.stdin.listeners(event)` — the registered listeners for `event`,
/// as a real array (empty when there are none), like Node's EventEmitter.
extern "C" fn process_stdin_listeners(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    event: f64,
) -> f64 {
    let name = stdin_event_name(event).unwrap_or_default();
    let f = STDIN_LISTENERS_FN.load(std::sync::atomic::Ordering::Acquire);
    if !f.is_null() {
        let func: extern "C" fn(*const u8, usize) -> f64 = unsafe { std::mem::transmute(f) };
        return func(name.as_ptr(), name.len());
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stdin_this_value());
    let event = scope.root_nanbox_f64(event);
    let stream_raw = crate::value::js_nanbox_get_pointer(stream.get_nanbox_f64());
    if stream_raw != 0 {
        let listeners =
            crate::node_stream::js_node_stream_method_listeners(stream_raw, event.get_nanbox_f64());
        return f64::from_bits(
            crate::value::JSValue::array_ptr(listeners as *mut crate::array::ArrayHeader).bits(),
        );
    }
    let arr = crate::array::js_array_alloc(0);
    f64::from_bits(crate::value::JSValue::array_ptr(arr).bits())
}

/// Whether a `process.stdin` listener registered on the stdin OBJECT still
/// needs the event loop to keep turning.
///
/// #9399. `process.stdin.on(...)` reached as an object method — an alias
/// (`const s = process.stdin`), a parameter, or a field, which is what
/// claude-code's MCP stdio transport does with `this._stdin.on("data",
/// this._ondata)` — files the callback in the runtime-local lists below and
/// starts [`ensure_stdin_reader`]. Those lists were invisible to every
/// has-active check the generated event loop consults, so the loop found no
/// work and the process exited 0 *with the pipe still open and the bytes
/// unread*: `claude mcp serve` died ~1.7 s after start and never answered a
/// request. (The literal `process.stdin.on(...)` spelling was unaffected —
/// codegen lowers that one straight to a readline extern, whose registry
/// `js_readline_has_active` does report.)
///
/// The liveness window matches Node's: a `data`/`readable`/`end` listener holds
/// the process open until stdin reaches EOF and the buffered bytes have been
/// delivered, then — once `'end'`/`'close'` have fired, or when nobody is
/// listening for them — lets it exit. `pause()`/`unref()`/`destroy()` release
/// the hold immediately, via the same `stdin_is_detached` latch readline uses.
/// Test-only: seed or clear the runtime-local `'data'` listener registry.
///
/// #9416's unit test drives `js_stdlib_has_active_handles` — the symbol the
/// generated event loop calls — through the same registry a real
/// `const s = process.stdin; s.on("data", …)` fills, without spawning an fd-0
/// reader that would fight the test harness for the terminal.
#[cfg(test)]
pub(crate) fn test_set_stdin_data_listener(cb: Option<i64>) {
    use std::sync::atomic::Ordering;
    clear_stdin_listener_list(&STDIN_DATA_LISTENERS);
    if let Some(cb) = cb {
        arm_stdin_listeners();
        add_stdin_listener_entry(&STDIN_DATA_LISTENERS, cb, 0);
    }
    STDIN_EOF_SEEN.store(false, Ordering::Release);
    STDIN_END_FIRED.store(false, Ordering::Release);
}

pub fn stdin_listeners_keep_loop_alive() -> bool {
    if !process_stdin_is_owned_here()
        || !STDIN_LISTENERS_ARMED.load(std::sync::atomic::Ordering::Acquire)
        || stdin_is_detached()
    {
        return false;
    }
    let non_empty = |l: &StdinListeners| l.lock().map(|v| !v.is_empty()).unwrap_or(false);
    // An `end`/`close` listener alone does not start reading, so it only holds
    // the loop while another consumer has the reader running (or EOF is pending).
    let has_end_listener = non_empty(&STDIN_END_LISTENERS)
        && (STDIN_READER_STARTED.load(std::sync::atomic::Ordering::Acquire)
            || STDIN_EOF_SEEN.load(std::sync::atomic::Ordering::Acquire));
    let has_any_listener = has_end_listener
        || non_empty(&STDIN_DATA_LISTENERS)
        || non_empty(&STDIN_READABLE_LISTENERS);
    if !has_any_listener {
        return false;
    }
    // Bytes already read but not yet handed to JS: the pump must run again.
    if STDIN_BUFFER.lock().map(|b| !b.is_empty()).unwrap_or(false) {
        return true;
    }
    use std::sync::atomic::Ordering;
    if !STDIN_EOF_SEEN.load(Ordering::Acquire) {
        // stdin is still open — more bytes may arrive, exactly as in Node.
        return true;
    }
    // EOF reached and drained: the only work left is the terminal
    // `'end'`/`'close'` dispatch, and only if somebody asked for it.
    has_end_listener && !STDIN_END_FIRED.load(Ordering::Acquire)
}

pub fn stdin_push_bytes(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    if let Ok(mut buf) = STDIN_BUFFER.lock() {
        buf.extend_from_slice(bytes);
    }
}

/// The `process.stdin` stream object as a JS value, for `this`-binding during
/// listener dispatch (Node calls stream listeners with `this === stream`).
fn stdin_this_value() -> f64 {
    STDIN_STREAM_SINGLETON.with(|slot| {
        let obj = *slot.borrow();
        if obj == 0 {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        } else {
            f64::from_bits(crate::value::JSValue::pointer(obj as *const u8).bits())
        }
    })
}

fn stdin_event_name(value: f64) -> Option<String> {
    let ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    if ptr.is_null() {
        return None;
    }
    unsafe {
        let header = &*ptr;
        let len = header.byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        Some(String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned())
    }
}

fn stdin_callback_ptr(value: f64) -> i64 {
    let jsval = crate::value::JSValue::from_bits(value.to_bits());
    if !jsval.is_pointer() {
        return 0;
    }
    (value.to_bits() & crate::value::POINTER_MASK) as i64
}

fn register_stdin_listener(name: &str, callback: f64, list: &StdinListeners, flags: i32) {
    let cb = stdin_callback_ptr(callback);
    if cb == 0 || !process_stdin_is_owned_here() {
        return;
    }
    // EventEmitter allows the same listener registered multiple times; only
    // `on` callers dedupe in practice, but each `once` registration must fire
    // independently, so don't dedupe there.
    let once = flags & STDIN_LISTENER_ONCE != 0;
    let registered = list
        .lock()
        .map(|l| l.iter().any(|e| e.cb == cb && !e.once))
        .unwrap_or(false);
    if once || !registered {
        arm_stdin_listeners();
        add_stdin_listener_entry(list, cb, flags);
    }
    // Only `data`/`readable` start reading: `end`/`close` listeners wait for
    // another consumer to drive the stream to EOF, as in Node.
    if matches!(name, "data" | "readable") {
        note_process_stdin_listener(name);
        ensure_stdin_reader();
    }
}

fn register_generic_stdin_keypress_listener(event: f64, callback: f64, flags: i32) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stdin_this_value());
    let event = scope.root_nanbox_f64(event);
    let callback = scope.root_nanbox_f64(callback);
    let stream_raw = crate::value::js_nanbox_get_pointer(stream.get_nanbox_f64());
    if stream_raw == 0 {
        return;
    }
    let register = match flags {
        STDIN_LISTENER_ONCE => crate::node_stream::js_node_stream_method_once,
        STDIN_LISTENER_PREPEND => crate::node_stream::js_node_stream_method_prepend_listener,
        f if f == STDIN_LISTENER_ONCE | STDIN_LISTENER_PREPEND => {
            crate::node_stream::js_node_stream_method_prepend_once_listener
        }
        _ => crate::node_stream::js_node_stream_method_on,
    };
    let _ = register(
        stream_raw,
        event.get_nanbox_f64(),
        callback.get_nanbox_f64(),
    );
}

/// `process.stdin.on(event, cb)` — registers a persistent listener and, for
/// `data`/`readable`, starts the reader. Returns `this` so callers can chain.
extern "C" fn process_stdin_on(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    // Once readline owns the listener registry, the runtime lists are no
    // longer drained, so `on` registers there like `addListener` (#15621).
    add_stdin_listener(this, event, callback, 0)
}

/// Register on the runtime's own lists, used while readline does not own
/// stdin.
fn register_on_runtime_lists(event: f64, callback: f64, flags: i32) {
    if stdin_callback_ptr(callback) == 0 {
        return;
    }
    let Some(name) = stdin_event_name(event) else {
        return;
    };
    let list = match name.as_str() {
        "data" => &STDIN_DATA_LISTENERS,
        "readable" => &STDIN_READABLE_LISTENERS,
        "end" | "close" => &STDIN_END_LISTENERS,
        "keypress" => return register_generic_stdin_keypress_listener(event, callback, flags),
        _ => return,
    };
    register_stdin_listener(&name, callback, list, flags);
}

/// `process.stdin.read([size])` — returns buffered input as a string (stdin is
/// `setEncoding("utf8")` in practice) or `null` when nothing is buffered, per
/// Node's `Readable.read()` contract.
extern "C" fn process_stdin_read(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    ensure_stdin_reader();
    let bytes = match STDIN_BUFFER.lock() {
        Ok(mut b) => std::mem::take(&mut *b),
        Err(_) => return f64::from_bits(crate::value::TAG_NULL),
    };
    if bytes.is_empty() {
        // EOF with an incomplete sequence still held: Node's last `read()`
        // yields the decoder's flush rather than `null` (#9490).
        if STDIN_EOF_SEEN.load(std::sync::atomic::Ordering::Acquire)
            && let Some(flushed) = stdin_encoding_flush_jsvalue()
        {
            return flushed;
        }
        return f64::from_bits(crate::value::TAG_NULL);
    }
    // Pull mode ("readable" + read()) shares the stream decoder, so a
    // character split across two reads is reassembled.
    if stdin_has_encoding() {
        return stdin_decode_encoded(&bytes, false)
            .unwrap_or(f64::from_bits(crate::value::TAG_NULL));
    }
    let s = String::from_utf8_lossy(&bytes).into_owned();
    let sh = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    // Nanbox as a STRING value (not a generic object pointer) so JS sees a
    // real string from `read()` — `typeof` / `+` / `!== null` all rely on this.
    f64::from_bits(crate::value::STRING_TAG | (sh as u64 & crate::value::POINTER_MASK))
}

/// Put the process-global stdin liveness latches back to their startup state.
///
/// `destroy()` (`mark_process_stdin_destroyed`) and `unref()` set them for the
/// life of the process, which is right for a program and wrong for a test
/// binary: one readline test that destroys stdin made
/// `js_readline_has_active()` answer 0 for every later test in the process
/// (#11417). Test fixtures call this from their reset; programs never do.
#[doc(hidden)]
pub fn reset_process_stdin_liveness_for_tests() {
    STDIN_DETACHED.store(false, std::sync::atomic::Ordering::Release);
    STDIN_UNREFED.store(false, std::sync::atomic::Ordering::Release);
}

/// `process.stdin.resume()` — flowing mode. Clears any prior detach (from
/// `pause`/`destroy`) and any prior `unref()`, and (re)starts the reader, so a
/// paused stdin can resume.
extern "C" fn process_stdin_resume(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    STDIN_DETACHED.store(false, std::sync::atomic::Ordering::Release);
    STDIN_UNREFED.store(false, std::sync::atomic::Ordering::Release);
    note_process_stdin_resumed();
    // #9676: clear readline's `STDIN_PAUSED` too. `rl.close()` and a literal
    // `process.stdin.pause()` set it, its pump branch stops draining
    // `PENDING_DATA`, and before this bridge only the LITERAL
    // `process.stdin.resume()` could clear it — an aliased `s.resume()` left
    // stdin permanently deaf while the reader kept consuming bytes.
    if let Some(resume) = stdin_flow_op(&STDIN_FLOW_RESUME_FN) {
        resume();
    }
    ensure_stdin_reader();
    this.as_f64()
}

/// Drain buffered stdin and fire `data`/`readable` listeners. Called once per
/// event-loop iteration from `js_callback_timer_tick` — a safe JS-execution
/// point (the same place timer callbacks fire), NOT from `js_wait_for_event`
/// (calling JS from the wait primitive reenters and wedges the runtime). Each
/// listener call is wrapped in a GC handle scope that roots the closure (and
/// any string arg) across the call, mirroring the timer dispatch. `data`
/// listeners (ink's flowing path) get the bytes directly; otherwise `readable`
/// listeners are notified and pull via `read()`.
pub fn pump_process_stdin() {
    if !process_stdin_is_owned_here() {
        return;
    }
    // Deliver any buffered bytes as `'data'`/`'readable'` first, then — once the
    // reader has hit EOF and the buffer is empty — dispatch `'end'`/`'close'`.
    pump_stdin_data_chunks();
    maybe_fire_stdin_end();
}

/// An active reader may publish bytes between queue checks. Conservatively
/// keep its ordinary timer phase, including EOF delivery after the reader
/// has exited. `stdin_push_bytes` can also populate the buffer without one.
pub(crate) fn process_stdin_needs_pump() -> bool {
    use std::sync::atomic::Ordering;
    if !process_stdin_is_owned_here() {
        return false;
    }
    STDIN_READER_STARTED.load(Ordering::Acquire)
        || (STDIN_EOF_SEEN.load(Ordering::Acquire) && !STDIN_END_FIRED.load(Ordering::Acquire))
        || STDIN_BUFFER.lock().map(|b| !b.is_empty()).unwrap_or(true)
}

#[cfg(test)]
mod empty_checkpoint_tests {
    use super::*;

    #[test]
    fn reader_and_undelivered_eof_require_the_stdin_phase() {
        use std::sync::atomic::Ordering;
        assert!(!process_stdin_needs_pump());
        STDIN_READER_STARTED.store(true, Ordering::Release);
        assert!(process_stdin_needs_pump());
        STDIN_READER_STARTED.store(false, Ordering::Release);
        STDIN_EOF_SEEN.store(true, Ordering::Release);
        assert!(process_stdin_needs_pump());
        STDIN_END_FIRED.store(true, Ordering::Release);
        assert!(!process_stdin_needs_pump());
        STDIN_EOF_SEEN.store(false, Ordering::Release);
        STDIN_END_FIRED.store(false, Ordering::Release);
    }
}

#[cfg(test)]
#[path = "os_process_streams/reader_lifecycle_tests.rs"]
mod reader_lifecycle_tests;

#[cfg(test)]
#[path = "os_process_streams/stdin_on_provider_tests.rs"]
mod stdin_on_provider_tests;

#[cfg(test)]
#[path = "os_process_streams/held_listeners_tests.rs"]
mod held_listeners_tests;

#[cfg(test)]
#[path = "os_process_streams/birth_collects_tests.rs"]
mod birth_collects_tests;

#[cfg(test)]
#[path = "os_process_streams/write_receiver_tests.rs"]
mod write_receiver_tests;

fn pump_stdin_data_chunks() {
    let has_bytes = STDIN_BUFFER.lock().map(|b| !b.is_empty()).unwrap_or(false);
    if !has_bytes {
        return;
    }
    // `data` (flowing) takes precedence: a `data` listener consumes the bytes.
    let has_data_listener = STDIN_DATA_LISTENERS
        .lock()
        .map(|l| !l.is_empty())
        .unwrap_or(false);
    if has_data_listener {
        let bytes = STDIN_BUFFER
            .lock()
            .map(|mut b| std::mem::take(&mut *b))
            .unwrap_or_default();
        if bytes.is_empty() {
            return;
        }
        // #9490: decode ONCE per chunk. The UTF-8 decoder carries state
        // across chunks, so decoding per listener would push the same bytes
        // through it N times and give the second listener a continuation of
        // the first one's leftovers. `None` = the chunk was absorbed whole
        // into a held partial, for which Node fires no `'data'` event.
        let Some(arg) = stdin_chunk_jsvalue_opt(&bytes) else {
            return;
        };
        // The value is built ONCE, so it must survive every listener call:
        // a GC inside listener N can move the string listener N+1 still has to
        // receive, and a bare `f64` local would then be stale. Root it in a
        // scope that outlives the loop and re-read the handle each iteration.
        let arg_scope = crate::gc::RuntimeHandleScope::new();
        let arg_handle = arg_scope.root_nanbox_f64(arg);
        emit_stdin_listeners(&STDIN_DATA_LISTENERS, |closure, this| {
            crate::closure::js_closure_call1(closure, this, arg_handle.get_nanbox_f64());
        });
        return;
    }
    emit_stdin_listeners(&STDIN_READABLE_LISTENERS, |closure, this| {
        crate::closure::js_closure_call0(closure, this);
    });
}

/// Fire `process.stdin` `'end'`/`'close'` listeners once the reader has hit EOF
/// and all buffered bytes have drained (so `'data'` precedes `'end'`, per Node).
/// Runs on the main thread from the pump, so calling JS is safe here. Idempotent:
/// the `STDIN_END_FIRED` latch guarantees at-most-once, and we only latch when
/// there is at least one listener to fire so a listener attached shortly after
/// EOF (the prompt-reader race) still runs.
fn maybe_fire_stdin_end() {
    use std::sync::atomic::Ordering;
    if !STDIN_EOF_SEEN.load(Ordering::Acquire) || STDIN_END_FIRED.load(Ordering::Acquire) {
        return;
    }
    // Node emits `'end'` only after the readable side is fully consumed.
    let has_bytes = STDIN_BUFFER.lock().map(|b| !b.is_empty()).unwrap_or(false);
    if has_bytes {
        return;
    }
    // A group left incomplete at EOF is flushed in its own final `'data'` event, BEFORE `'end'`.
    //
    // Only when a `data` listener exists to receive it: in pull mode the
    // flush belongs to the consumer's last `read()`, and taking it here would
    // consume the decoder state and drop its text.
    let has_data_listener = STDIN_DATA_LISTENERS
        .lock()
        .map(|l| !l.is_empty())
        .unwrap_or(false);
    if has_data_listener && let Some(flushed) = stdin_encoding_flush_jsvalue() {
        let flush_scope = crate::gc::RuntimeHandleScope::new();
        let flush_handle = flush_scope.root_nanbox_f64(flushed);
        emit_stdin_listeners(&STDIN_DATA_LISTENERS, |closure, this| {
            crate::closure::js_closure_call1(closure, this, flush_handle.get_nanbox_f64());
        });
    }
    let has_end_listener = STDIN_END_LISTENERS
        .lock()
        .map(|l| !l.is_empty())
        .unwrap_or(false);
    if !has_end_listener {
        // No listener yet — leave EOF pending so a slightly-later `once('end')`
        // (racing the reader) still fires on a subsequent pump.
        return;
    }
    if STDIN_END_FIRED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    emit_stdin_listeners(&STDIN_END_LISTENERS, |closure, this| {
        crate::closure::js_closure_call0(closure, this);
    });
}

/// Call every listener of `list` for one emit, in registration order. The
/// whole snapshot is rooted before the first call: a listener is user code
/// and can move every closure after it.
fn emit_stdin_listeners(
    list: &StdinListeners,
    mut call: impl FnMut(*const crate::closure::ClosureHeader, crate::closure::JsThis),
) {
    let snapshot = list.lock().map(|l| l.clone()).unwrap_or_default();
    let scope = crate::gc::RuntimeHandleScope::new();
    let handles: crate::gc::RootedSlice<'_> = snapshot
        .iter()
        .map(|l| scope.root_raw_const_ptr(l.cb as *const crate::closure::ClosureHeader))
        .collect();
    for (handle, listener) in handles.iter().zip(&snapshot) {
        // Node calls stream listeners with `this === stream`. Re-read the
        // singleton per listener: the previous listener was user code, so it
        // may have moved (#9445).
        let this = crate::closure::JsThis::from_f64(stdin_this_value());
        handle.with_const_ptr::<crate::closure::ClosureHeader, _>(|closure| {
            if listener.once {
                remove_fired_once(list, closure as i64);
            }
            call(closure, this);
        });
    }
}

/// Make a native-method closure value (`.length` `arity`) for the body
/// `info` describes.
fn stdin_native_method(info: *const crate::closure::JsFunctionInfo, name: &str, arity: u32) -> f64 {
    let closure = crate::closure::js_closure_alloc_singleton(info);
    crate::object::set_bound_native_closure_name(closure, name);
    crate::object::set_builtin_closure_length(closure as usize, arity);
    crate::value::js_nanbox_pointer(closure as i64)
}

pub fn scan_process_stream_singleton_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    {
        let mut visit_slot = |slot: &RefCell<usize>| {
            let mut value = slot.borrow_mut();
            if *value != 0 {
                let mut ptr = *value as *mut crate::object::ObjectHeader;
                if visitor.visit_raw_mut_ptr_slot(&mut ptr) {
                    *value = ptr as usize;
                }
            }
        };
        STDIN_STREAM_SINGLETON.with(&mut visit_slot);
        STDOUT_STREAM_SINGLETON.with(&mut visit_slot);
        STDERR_STREAM_SINGLETON.with(&mut visit_slot);
        STDIO_PROTOTYPE.with(&mut visit_slot);
    }
    // The registered stdin listeners (raw closure addresses) are GC roots:
    // a TUI that registers an anonymous handler and drops its only JS
    // reference must not have that closure swept or relocated out from under
    // us before the next keypress fires it.
    for registry in [
        &STDIN_DATA_LISTENERS,
        &STDIN_READABLE_LISTENERS,
        &STDIN_END_LISTENERS,
    ] {
        if let Ok(mut listeners) = registry.lock() {
            for cb in listeners.iter_mut().map(|l| &mut l.cb) {
                if *cb != 0 {
                    let mut ptr = *cb as *mut crate::object::ObjectHeader;
                    if visitor.visit_raw_mut_ptr_slot(&mut ptr) {
                        *cb = ptr as i64;
                    }
                }
            }
        }
    }
}

/// The stream in `slot`, built by `birth` if there is none yet, and whether
/// this call built it.
///
/// `birth` allocates, so it can collect, and
/// `scan_process_stream_singleton_roots_mut` borrows the slot: `birth` runs
/// while the slot is not borrowed.
fn stream_or_birth(
    slot: &'static crate::tls_hot::LocalKey<RefCell<usize>>,
    birth: impl FnOnce() -> *mut crate::object::ObjectHeader,
) -> (*mut crate::object::ObjectHeader, bool) {
    let born = slot.with(|slot| *slot.borrow());
    if born != 0 {
        return (born as *mut crate::object::ObjectHeader, false);
    }
    let built = birth();
    slot.with(|slot| {
        let mut slot = slot.borrow_mut();
        debug_assert_eq!(*slot, 0, "the birth of a stream built the same stream");
        *slot = built as usize;
    });
    (built, true)
}

/// process.stdin -> stream object whose `.write(...)` is a no-op.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stdin() -> f64 {
    use crate::value::JSValue;
    let (obj, fresh) = stream_or_birth(&STDIN_STREAM_SINGLETON, || {
        build_stream_object_with_write(
            Some(crate::fn_info!(#[realm(process.stdin.write, provider = closure_alloc)] export crate::os::process_streams::process_stdin_write_noop_stub, 3)),
            0.0,
            f64::from_bits(crate::value::TAG_UNDEFINED),
        )
    });
    let value = f64::from_bits(JSValue::pointer(obj as *const u8).bits());
    if !fresh {
        return value;
    }
    // #9400: `for await (const chunk of process.stdin)` — Node's stdin is a
    // Readable and therefore async-iterable. The install has to happen after
    // the singleton slot is populated, because the iterator closure captures
    // this very value, and only once, or each call would re-install it.
    crate::node_stream::async_iterator::install_method_listener_readable_async_iterator_symbol(
        value,
    );
    // The install allocates (two hidden fields, a closure, a symbol property),
    // so a collection can relocate the just-born stdin object underneath it.
    // `STDIN_STREAM_SINGLETON` is a MUTABLE root (see
    // `scan_process_stream_singleton_roots_mut`), so the slot is rewritten to
    // the new address — re-read it rather than handing JS the pre-install
    // pointer, which after a move is a dangling one.
    STDIN_STREAM_SINGLETON.with(|slot| {
        let obj = *slot.borrow() as *mut crate::object::ObjectHeader;
        f64::from_bits(JSValue::pointer(obj as *const u8).bits())
    })
}

/// Write `text()` through a user-replaced `write` of `process.stdout` (`fd`
/// 1) or `process.stderr` (`fd` 2), as Node's global console does, and
///    return true; return false, without building the text, while `write` is
///    not replaced so the caller prints to the fd itself.
///
/// `write` counts as replaced when the stream's `write` (own or inherited) is
/// present and is not the native stub, callable or not: Node's console calls it and
/// swallows the `TypeError` a non-callable raises. It is called once as
/// `write(text, errorHandler)` with `this` = the stream, `errorHandler` a
/// function of length 1 that ignores its argument. Like Node's console
/// (`kWriteToConsole`), an exception from `write` is swallowed except a stack
/// overflow, which is rethrown: a `write` that calls `console.log`
/// unconditionally recurses until it overflows and that error reaches the
/// caller.
#[cfg(not(feature = "ohos-napi"))]
pub(crate) fn write_through_stream_override(fd: u8, text: impl FnOnce() -> String) -> bool {
    // Console never builds a stream: only an already born one can carry a
    // replaced , so the slot is the whole input.
    let slot = match fd {
        1 => &STDOUT_STREAM_SINGLETON,
        _ => &STDERR_STREAM_SINGLETON,
    };
    let obj = slot.with(|slot| *slot.borrow());
    if obj == 0 {
        return false;
    }
    // A full property read: it walks the prototype chain, so a `write` stored
    // on the stream's prototype counts, and an accessor-installed one runs its
    // getter.
    // Node reads `stream.write` inside console's try block, so a throwing
    // getter is swallowed like a throwing `write`.
    let key = crate::string::js_string_from_bytes(b"write".as_ptr(), 5);
    let write = match crate::exception::catch_thrown(|| {
        crate::object::js_object_get_field_by_name_f64(
            obj as *const crate::object::ObjectHeader,
            key,
        )
    }) {
        Ok(write) => write,
        Err(caught) => {
            if crate::stack_guard::is_stack_overflow_error(caught.value()) {
                crate::exception::rethrow_caught(caught);
            }
            return true;
        }
    };
    if crate::value::JSValue::from_bits(write.to_bits()).is_undefined() {
        return false;
    }
    let ptr = callable_closure_ptr(write);
    if ptr != 0
        && unsafe { (*(ptr as *const crate::closure::ClosureHeader)).code() }
            == process_stream_write_stub as *const u8
    {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let write = scope.root_nanbox_f64(write);
    let text = text();
    let chunk = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let chunk = scope.root_nanbox_f64(f64::from_bits(
        crate::value::JSValue::string_ptr(chunk).bits(),
    ));
    let on_error = crate::closure::js_closure_alloc(
        crate::fn_info!(process_stream_on_once_stub, 1; with_declared(1)),
        0,
    );
    let on_error = scope.root_nanbox_f64(f64::from_bits(
        crate::value::JSValue::pointer(on_error as *const u8).bits(),
    ));
    // The generic value call: closures, bound functions and proxies run,
    // anything else throws the `TypeError` Node's console swallows.
    let called = crate::exception::catch_thrown(|| unsafe {
        crate::closure::call_value(
            write.get_nanbox_f64(),
            // The born stream, read again after the allocations above.
            crate::closure::JsThis::from_f64(f64::from_bits(
                crate::value::JSValue::pointer(slot.with(|slot| *slot.borrow()) as *const u8)
                    .bits(),
            )),
            &[chunk.get_nanbox_f64(), on_error.get_nanbox_f64()],
        )
    });
    if let Err(caught) = called
        && crate::stack_guard::is_stack_overflow_error(caught.value())
    {
        crate::exception::rethrow_caught(caught);
    }
    true
}

/// process.stdout -> stream object whose `.write(s)` writes `s` to fd 1.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stdout() -> f64 {
    use crate::value::JSValue;
    #[cfg(test)]
    if STDOUT_STREAM_SINGLETON.with(|slot| *slot.borrow() == 0)
        && let Some(hook) = BIRTH_TEST_HOOK.with(std::cell::Cell::get)
    {
        // Test seam: a collection at the start of the stdout birth.
        hook();
    }
    let (obj, _) = stream_or_birth(&STDOUT_STREAM_SINGLETON, || {
        build_stream_object_with_write(None, 1.0, f64::from_bits(crate::value::TAG_TRUE))
    });
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

/// Node's SIGWINCH listener on a TTY `process.stdout` / `process.stderr`
/// (`_refreshSize`): re-read the window size into each built TTY stream's own
/// `columns` / `rows`. Streams not built yet read it when they are.
pub(crate) fn refresh_tty_stream_sizes() {
    for (slot, fd) in [(&STDOUT_STREAM_SINGLETON, 1), (&STDERR_STREAM_SINGLETON, 2)] {
        let obj = slot.with(|slot| *slot.borrow()) as *mut crate::object::ObjectHeader;
        if !obj.is_null() && unsafe { (*obj).class_id } == crate::tty::CLASS_ID_TTY_WRITE_STREAM {
            crate::tty::refresh_write_stream_size(obj, fd);
        }
    }
}

/// process.stderr -> stream object whose `.write(s)` writes `s` to fd 2.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stderr() -> f64 {
    use crate::value::JSValue;
    let (obj, _) = stream_or_birth(&STDERR_STREAM_SINGLETON, || {
        build_stream_object_with_write(None, 2.0, f64::from_bits(crate::value::TAG_TRUE))
    });
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

#[path = "os_process_streams_build.rs"]
mod build;
#[path = "os_process_streams_end.rs"]
pub(crate) mod end;
use build::build_stream_object_with_write;

#[path = "os_process_streams_unborn.rs"]
pub(crate) mod unborn;
