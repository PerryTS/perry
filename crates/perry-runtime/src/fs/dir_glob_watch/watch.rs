use super::*;
use crate::fs::stats::StatFields;
use crate::iter_result::iterator_result;
// Disambiguate from the private `crate::fs::string_value` pulled in by the
// `use crate::fs::*` glob below — this module wants the trunk's
// `(&[u8]) -> f64` helper.
use super::string_value;
// See the note in `opendir.rs`: the parent `fs` module's helpers are globbed in
// directly here (we are a grandchild of `fs`); the two private-to-`fs/mod.rs`
// helpers are named explicitly so a glob that skips privates can't drop them.
use crate::fs::{encoded_string_ptr, fs_encoding_option};
use crate::string::js_string_from_bytes;

use crate::agent_state::fs;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Once;

use super::watch_backend::{self, Backend, RawEvent, Source, WatchError, WatchEvent};

#[path = "watch_abort.rs"]
mod watch_abort;
use watch_abort::{
    abort_error_for_signal, abort_promise_watcher, promise_watcher_abort_impl, settle_watch_error,
};

use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
};

const WATCH_FILE_DEFAULT_INTERVAL_MS: f64 = 5007.0;

#[derive(Clone, Copy)]
struct WatchListener {
    callback: f64,
    once: bool,
}

#[cfg(any(target_os = "wasi", test))]
pub(super) fn poll_timer(id: usize) {
    if FS_WATCHERS.with(|watchers| {
        if let Some(state) = watchers.borrow_mut().get_mut(&id)
            && let Backend::Timer(timer) = &mut state.backend
        {
            timer.step(id);
            return true;
        }
        false
    }) {
        return;
    }
    PROMISE_WATCHERS.with(|watchers| {
        if let Some(Backend::Timer(timer)) = watchers
            .borrow_mut()
            .get_mut(&id)
            .and_then(|state| state.backend.as_mut())
        {
            timer.step(id);
        }
    });
}

#[cfg(test)]
pub(super) fn install_test_timer(id: usize, backend: Backend) {
    FS_WATCHERS.with(|watchers| {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        watchers.borrow_mut().insert(
            id,
            FsWatchState {
                path: String::new(),
                recursive: false,
                encoding: String::new(),
                object_value: undefined,
                backend,
                refed: false,
                listeners: HashMap::new(),
                signal: undefined,
                abort_listener: undefined,
                async_ids: crate::async_hook_slots::AsyncResourceIds {
                    async_id: 0,
                    trigger_async_id: 0,
                },
            },
        );
    });
}

#[cfg(test)]
pub(super) fn remove_test_timer(id: usize) {
    FS_WATCHERS.with(|watchers| watchers.borrow_mut().remove(&id));
}

struct FsWatchState {
    path: String,
    recursive: bool,
    encoding: String,
    object_value: f64,
    /// The OS watch (or the poll thread) behind this watcher; dropping the
    /// state releases it. See `watch_backend` (#9591).
    backend: Backend,
    /// `persistent` at creation, then `ref()` / `unref()`. A ref'd watcher
    /// keeps the event loop alive through `fs_watch_has_active`.
    refed: bool,
    listeners: HashMap<String, Vec<WatchListener>>,
    signal: f64,
    abort_listener: f64,
    async_ids: crate::async_hook_slots::AsyncResourceIds,
}

#[derive(Clone, PartialEq)]
struct StatSnapshot {
    is_file: bool,
    is_dir: bool,
    is_symlink: bool,
    size: u64,
    mode: u32,
    uid: f64,
    gid: f64,
    links: FileLinks,
    atime_ms: f64,
    mtime_ms: f64,
    ctime_ms: f64,
    birthtime_ms: f64,
}

struct WatchFileState {
    path: String,
    object_value: f64,
    timer_id: i64,
    async_id: u64,
    bigint: bool,
    previous: Option<StatSnapshot>,
    listeners: HashMap<String, Vec<WatchListener>>,
}

struct PromiseWatchState {
    path: String,
    recursive: bool,
    encoding: String,
    object_value: f64,
    /// Started lazily by the first `next()` (Node starts the FSEvent handle
    /// when the async generator body first runs); `None` until then and
    /// again once closed.
    backend: Option<Backend>,
    persistent: bool,
    active: bool,
    queue: VecDeque<WatchEvent>,
    pending: VecDeque<*mut crate::promise::Promise>,
    signal: f64,
    abort_listener: f64,
    closed: bool,
    abort_reason: Option<f64>,
}

struct GlobIteratorState {
    entries: Vec<FsGlobMatch>,
    index: usize,
    with_file_types: bool,
    closed: bool,
    validation_error: Option<f64>,
}

thread_local! {
    static NEXT_WATCH_ID: RefCell<usize> = const { RefCell::new(1) };
    static NEXT_GLOB_ITERATOR_ID: RefCell<usize> = const { RefCell::new(1) };
    static FS_WATCHERS: RefCell<HashMap<usize, FsWatchState>> = RefCell::new(HashMap::new());
    static WATCH_FILE_STATES: RefCell<HashMap<usize, WatchFileState>> = RefCell::new(HashMap::new());
    static WATCH_FILE_PATHS: RefCell<HashMap<String, usize>> = RefCell::new(HashMap::new());
    static PROMISE_WATCHERS: RefCell<HashMap<usize, PromiseWatchState>> = RefCell::new(HashMap::new());
    static GLOB_ITERATORS: RefCell<HashMap<usize, GlobIteratorState>> = RefCell::new(HashMap::new());
}

fn next_watch_id() -> usize {
    NEXT_WATCH_ID.with(|next| {
        let mut next = next.borrow_mut();
        let id = *next;
        *next = next.saturating_add(1);
        id
    })
}

fn next_glob_iterator_id() -> usize {
    NEXT_GLOB_ITERATOR_ID.with(|next| {
        let mut next = next.borrow_mut();
        let id = *next;
        *next = next.saturating_add(1);
        id
    })
}

fn read_string_value(value: f64) -> Option<String> {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    if let Some((ptr, len)) = crate::string::str_bytes_from_jsvalue(value, &mut scratch) {
        if ptr.is_null() {
            return Some(String::new());
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        return Some(String::from_utf8_lossy(bytes).into_owned());
    }
    None
}

fn event_name(value: f64) -> String {
    read_string_value(value).unwrap_or_default()
}

fn validate_listener(value: f64) {
    unsafe {
        let _ = validate::js_validate_event_listener(
            value.to_bits() as i64,
            b"listener".as_ptr(),
            b"listener".len() as u32,
        );
    }
}

fn optional_listener(value: f64) -> Option<f64> {
    if is_nullish(value) {
        None
    } else {
        validate_listener(value);
        Some(value)
    }
}

fn option_bool_default_local(options_value: f64, field: &[u8], default_value: bool) -> bool {
    unsafe {
        match options_field_value(options_value, field) {
            Some(value) => crate::value::js_is_truthy(f64::from_bits(value.bits())) != 0,
            None => default_value,
        }
    }
}

fn option_interval_ms(options_value: f64) -> f64 {
    unsafe {
        options_number_field(options_value, b"interval")
            .filter(|n| n.is_finite() && *n > 0.0)
            .unwrap_or(WATCH_FILE_DEFAULT_INTERVAL_MS)
    }
}

fn signal_type_error(value: f64) -> crate::error::CoreError {
    let message = format!(
        "The \"options.signal\" property must be an instance of AbortSignal. Received {}",
        validate::describe_received(value)
    );
    validate::type_error_with_registered_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn option_signal_value(options_value: f64) -> Result<Option<f64>, crate::error::CoreError> {
    let options_js = crate::value::JSValue::from_bits(options_value.to_bits());
    if options_js.is_undefined() || options_js.is_null() || options_js.is_any_string() {
        return Ok(None);
    }
    unsafe {
        let Some(signal_value) = options_field_value(options_value, b"signal") else {
            return Ok(None);
        };
        let signal = f64::from_bits(signal_value.bits());
        if is_nullish(signal) {
            return Ok(None);
        }
        if crate::event_target_hook_slots::abort_signal_ptr_from_value(signal).is_some() {
            Ok(Some(signal))
        } else {
            Err(signal_type_error(signal))
        }
    }
}

fn signal_is_aborted(signal: f64) -> bool {
    crate::event_target_hook_slots::abort_signal_ptr_from_value(signal)
        .is_some_and(|ptr| crate::event_target_hook_slots::js_abort_signal_is_aborted(ptr) != 0)
}

fn add_abort_listener(signal: f64, id: usize, func: *const crate::closure::JsFunctionInfo) -> f64 {
    let Some(signal_ptr) = crate::event_target_hook_slots::abort_signal_ptr_from_value(signal)
    else {
        return undefined_value();
    };
    let closure = js_closure_alloc(func, 1);
    js_closure_set_capture_f64(closure, 0, id as f64);
    let listener = boxed_ptr(closure as *const u8);
    crate::event_target_hook_slots::js_abort_signal_add_listener(
        signal_ptr,
        string_value(b"abort"),
        listener,
    );
    listener
}

fn remove_abort_listener(signal: f64, listener: f64) {
    if is_nullish(signal) || is_nullish(listener) {
        return;
    }
    if let Some(signal_ptr) = crate::event_target_hook_slots::abort_signal_ptr_from_value(signal) {
        crate::event_target_hook_slots::js_abort_signal_remove_listener(
            signal_ptr,
            string_value(b"abort"),
            listener,
        );
    }
}

fn stat_snapshot(path: &str) -> Option<StatSnapshot> {
    let (meta, links) = metadata_and_links(path.as_ref(), true).ok()?;
    let ft = meta.file_type();
    #[cfg(unix)]
    let mode = meta.permissions().mode();
    #[cfg(not(unix))]
    let mode = if meta.permissions().readonly() {
        0o444
    } else {
        0o666
    };
    let (uid, gid) = metadata_owner_ids(&meta);
    let (atime_ms, mtime_ms, ctime_ms, birthtime_ms) = metadata_times_ms(&meta);
    Some(StatSnapshot {
        is_file: ft.is_file(),
        is_dir: ft.is_dir(),
        is_symlink: ft.is_symlink(),
        size: meta.len(),
        mode,
        uid,
        gid,
        links,
        atime_ms,
        mtime_ms,
        ctime_ms,
        birthtime_ms,
    })
}

fn zero_stat_snapshot() -> StatSnapshot {
    StatSnapshot {
        is_file: false,
        is_dir: false,
        is_symlink: false,
        size: 0,
        mode: 0,
        uid: 0.0,
        gid: 0.0,
        links: FileLinks::default(),
        atime_ms: 0.0,
        mtime_ms: 0.0,
        ctime_ms: 0.0,
        birthtime_ms: 0.0,
    }
}

fn build_stat_value(snapshot: &StatSnapshot, bigint: bool) -> f64 {
    unsafe {
        build_stats_object(
            StatFields {
                is_file: snapshot.is_file,
                is_dir: snapshot.is_dir,
                is_symlink: snapshot.is_symlink,
                size: snapshot.size,
                mode: snapshot.mode,
                uid: snapshot.uid,
                gid: snapshot.gid,
                links: snapshot.links,
                atime_ms: snapshot.atime_ms,
                mtime_ms: snapshot.mtime_ms,
                ctime_ms: snapshot.ctime_ms,
                birthtime_ms: snapshot.birthtime_ms,
            },
            bigint,
            None,
        )
    }
}

fn add_listener(
    listeners: &mut HashMap<String, Vec<WatchListener>>,
    event: String,
    callback: f64,
    once: bool,
) {
    listeners
        .entry(event)
        .or_default()
        .push(WatchListener { callback, once });
}

fn take_event_listeners(
    listeners: &mut HashMap<String, Vec<WatchListener>>,
    event: &str,
) -> Vec<WatchListener> {
    let snapshot = listeners.get(event).cloned().unwrap_or_default();
    if snapshot.iter().any(|listener| listener.once)
        && let Some(list) = listeners.get_mut(event)
    {
        list.retain(|listener| !listener.once);
    }
    snapshot
}

fn remove_listener(
    listeners: &mut HashMap<String, Vec<WatchListener>>,
    event: &str,
    callback: f64,
) {
    if let Some(list) = listeners.get_mut(event) {
        let bits = callback.to_bits();
        list.retain(|listener| listener.callback.to_bits() != bits);
    }
}

fn has_change_listeners(listeners: &HashMap<String, Vec<WatchListener>>) -> bool {
    listeners
        .get("change")
        .is_some_and(|listeners| !listeners.is_empty())
}

fn filename_arg_value(filename: &str, encoding: &str) -> f64 {
    let bytes = filename.as_bytes();
    if encoding == "buffer" {
        crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, bytes)
    } else {
        let ptr = encoded_string_ptr(bytes, encoding);
        f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
    }
}

fn emit_listener0(object_value: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let object_handle = scope.root_nanbox_f64(object_value);
    let callback_handle = scope.root_nanbox_f64(callback);
    let cb = extract_closure_ptr(callback_handle.get_nanbox_f64());
    if cb.is_null() {
        return;
    }
    crate::exception::with_uncaught_trap(|| {
        crate::closure::js_closure_call0(
            cb,
            crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
        );
    });
}

// Keep the provider cell alive even when a listener closes its own watcher.
// Re-read its token after arbitrary JS; cells are GC-managed, not public IDs.
fn with_fs_watch_scope(
    ids: crate::async_hook_slots::AsyncResourceIds,
    state: Option<&crate::gc::RuntimeHandle<'_>>,
    completion: impl FnOnce(),
) {
    let current_id = || {
        state.map_or(ids.async_id, |state| {
            state.get_raw_mut_ptr::<crate::async_hook_slots::resource_state::ResourceState>() as u64
        })
    };
    crate::exception::with_uncaught_trap(|| {
        let ids = crate::async_hook_slots::AsyncResourceIds {
            async_id: current_id(),
            ..ids
        };
        if let Err(error) = crate::async_hook_slots::try_enter_resource_scope(ids) {
            crate::exception::rethrow_caught(error);
        }
        let outcome = crate::exception::catch_thrown(|| {
            completion();
            undefined_value()
        });
        let scope = crate::gc::RuntimeHandleScope::new();
        let error = match outcome {
            Err(error) => Some(error.root(&scope)),
            Ok(_) => None,
        };
        let leave = crate::async_hook_slots::try_leave_resource_scope(current_id());
        if let Some(error) = error {
            crate::exception::rethrow_caught(error.caught());
        }
        if let Err(error) = leave {
            crate::exception::rethrow_caught(error);
        }
    });
}

fn emit_fs_watch_event(
    ids: crate::async_hook_slots::AsyncResourceIds,
    object_value: f64,
    callbacks: Vec<WatchListener>,
    event: &WatchEvent,
    encoding: &str,
) {
    if callbacks.is_empty() {
        return;
    }
    let raw_callbacks: Vec<f64> = callbacks.iter().map(|listener| listener.callback).collect();
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = crate::async_hook_slots::resource_state::get(ids.async_id)
        .map(|state| scope.root_raw_mut_ptr(state));
    let callback_handles = scope.root_nanbox_f64_slice(&raw_callbacks);
    let object_handle = scope.root_nanbox_f64(object_value);
    let event_type = string_value(event.event_type.as_bytes());
    let event_type_handle = scope.root_nanbox_f64(event_type);
    let filename = filename_arg_value(&event.filename, encoding);
    let args = [event_type_handle.get_nanbox_f64(), filename];
    let arg_handles = scope.root_nanbox_f64_slice(&args);
    with_fs_watch_scope(ids, state.as_ref(), || {
        for callback in &callback_handles {
            let cb = extract_closure_ptr(callback.get_nanbox_f64());
            if cb.is_null() {
                continue;
            }
            crate::exception::with_uncaught_trap(|| {
                crate::closure::js_closure_call2(
                    cb,
                    crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                    arg_handles[0].get_nanbox_f64(),
                    arg_handles[1].get_nanbox_f64(),
                );
            });
        }
    });
}

fn emit_watch_file_change(
    object_value: f64,
    callbacks: Vec<WatchListener>,
    curr: &StatSnapshot,
    prev: &StatSnapshot,
    bigint: bool,
) {
    if callbacks.is_empty() {
        return;
    }
    let raw_callbacks: Vec<f64> = callbacks.iter().map(|listener| listener.callback).collect();
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback_handles = scope.root_nanbox_f64_slice(&raw_callbacks);
    let object_handle = scope.root_nanbox_f64(object_value);
    let curr_value = build_stat_value(curr, bigint);
    let curr_handle = scope.root_nanbox_f64(curr_value);
    let prev_value = build_stat_value(prev, bigint);
    let args = [curr_handle.get_nanbox_f64(), prev_value];
    let arg_handles = scope.root_nanbox_f64_slice(&args);
    for callback in &callback_handles {
        let cb = extract_closure_ptr(callback.get_nanbox_f64());
        if cb.is_null() {
            continue;
        }
        crate::exception::with_uncaught_trap(|| {
            crate::closure::js_closure_call2(
                cb,
                crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                arg_handles[0].get_nanbox_f64(),
                arg_handles[1].get_nanbox_f64(),
            );
        });
    }
}

fn close_fs_watcher(id: usize) {
    let removed = FS_WATCHERS.with(|watchers| watchers.borrow_mut().remove(&id));
    let Some(state) = removed else {
        return;
    };
    let FsWatchState {
        backend,
        object_value,
        mut listeners,
        signal,
        abort_listener,
        async_ids,
        ..
    } = state;
    // Release the OS watch before any user code runs.
    drop(backend);
    // The watcher is out of its registry: nothing else names its listeners.
    // The calls below allocate.
    let close_listeners: crate::gc::HeldValues = take_event_listeners(&mut listeners, "close")
        .iter()
        .map(|listener| listener.callback)
        .collect();
    crate::async_hook_slots::destroy(async_ids.async_id);
    remove_abort_listener(signal, abort_listener);
    for &callback in &close_listeners {
        emit_listener0(object_value, callback);
    }
}

fn close_watch_file_state(id: usize) {
    let removed = WATCH_FILE_STATES.with(|states| states.borrow_mut().remove(&id));
    if let Some(state) = removed {
        crate::timer::clearInterval(state.timer_id);
        // Node retires the underlying uv_fs_poll handle from its close
        // callback, after three check phases rather than synchronously from
        // unwatchFile(). Preserve that observable destroy-hook timing.
        crate::async_hook_slots::defer_destroy_after_check_turns(state.async_id, 3);
        WATCH_FILE_PATHS.with(|paths| {
            paths.borrow_mut().remove(&state.path);
        });
    }
}

/// The pending promises, as values.
fn close_promise_watcher_return(id: usize) -> crate::gc::HeldValues {
    let removed = PROMISE_WATCHERS.with(|watchers| watchers.borrow_mut().remove(&id));
    let Some(state) = removed else {
        return crate::gc::HeldValues::new();
    };
    let pending = state
        .pending
        .iter()
        .copied()
        .map(promise_value_from_ptr)
        .collect();
    drop(state.backend);
    remove_abort_listener(state.signal, state.abort_listener);
    pending
}

fn set_named_field(obj: *mut crate::object::ObjectHeader, name: &[u8], value: f64) {
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_set_field_by_name(obj, key, value);
}

fn watch_event_object(event: &WatchEvent, encoding: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event_type = string_value(event.event_type.as_bytes());
    let event_type_handle = scope.root_nanbox_f64(event_type);
    let filename = filename_arg_value(&event.filename, encoding);
    let filename_handle = scope.root_nanbox_f64(filename);
    let event_type_key = js_string_from_bytes(b"eventType".as_ptr(), b"eventType".len() as u32);
    let filename_key = js_string_from_bytes(b"filename".as_ptr(), b"filename".len() as u32);
    let obj = crate::object::js_object_alloc(0, 2);
    crate::object::js_object_set_field_by_name(
        obj,
        event_type_key,
        event_type_handle.get_nanbox_f64(),
    );
    crate::object::js_object_set_field_by_name(obj, filename_key, filename_handle.get_nanbox_f64());
    boxed_ptr(obj as *const u8)
}

fn promise_value_from_ptr(promise: *mut crate::promise::Promise) -> f64 {
    boxed_ptr(promise as *const u8)
}

fn resolved_iterator_promise(value: f64, done: bool) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);
    let result = iterator_result(value_handle.get_nanbox_f64(), done);
    let result_handle = scope.root_nanbox_f64(result);
    promise_value_from_ptr(crate::promise::js_promise_resolved(
        result_handle.get_nanbox_f64(),
    ))
}

fn rejected_promise_value(reason: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let reason_handle = scope.root_nanbox_f64(reason);
    promise_value_from_ptr(crate::promise::js_promise_rejected(
        reason_handle.get_nanbox_f64(),
    ))
}

fn resolve_promise_with_event(
    promise: *mut crate::promise::Promise,
    event: WatchEvent,
    encoding: String,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_handle = scope.root_raw_mut_ptr(promise);
    let event_value = watch_event_object(&event, &encoding);
    let event_handle = scope.root_nanbox_f64(event_value);
    let result = iterator_result(event_handle.get_nanbox_f64(), false);
    let result_handle = scope.root_nanbox_f64(result);
    promise_handle.with_mut_ptr::<crate::promise::Promise, _>(|promise_handle_ptr| {
        crate::promise::js_promise_resolve(promise_handle_ptr, result_handle.get_nanbox_f64())
    });
}

fn resolve_promise_done(promise: *mut crate::promise::Promise) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_handle = scope.root_raw_mut_ptr(promise);
    let result = iterator_result(undefined_value(), true);
    let result_handle = scope.root_nanbox_f64(result);
    promise_handle.with_mut_ptr::<crate::promise::Promise, _>(|promise_handle_ptr| {
        crate::promise::js_promise_resolve(promise_handle_ptr, result_handle.get_nanbox_f64())
    });
}

fn reject_promise(promise: *mut crate::promise::Promise, reason: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_handle = scope.root_raw_mut_ptr(promise);
    let reason_handle = scope.root_nanbox_f64(reason);
    promise_handle.with_mut_ptr::<crate::promise::Promise, _>(|promise_handle_ptr| {
        crate::promise::js_promise_reject(promise_handle_ptr, reason_handle.get_nanbox_f64())
    });
}

// ============================================================================
// #9591 — delivery. Events arrive on the backend's queue (notify's thread or
// the poll thread); the runtime pump slot below drains them once per event-
// loop turn and routes each to the JS watchers it concerns.
// ============================================================================

/// One routed event, keyed by watcher id only. The JS values delivery needs
/// (the watcher object, its listeners, a pending promise) are read from the
/// state maps at delivery time, right before they are rooted — never cached
/// across another watcher's callback, where a copying collection would leave
/// a cached value stale. A watcher closed by an earlier callback in the same
/// batch simply drops its later events, as Node does after `close()`.
enum Delivery {
    Event { id: usize, event: WatchEvent },
    Error { id: usize, error: WatchError },
}

fn ensure_pump_registered() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        crate::stdlib_pump::register_runtime_pump(2, fs_watch_pump_extern);
        crate::stdlib_pump::register_runtime_has_active(0, fs_watch_has_active_extern);
    });
}

extern "C" fn fs_watch_pump_extern() {
    pump_fs_watch_events();
}

extern "C" fn fs_watch_has_active_extern() -> i32 {
    i32::from(fs_watch_has_active())
}

/// A ref'd `fs.watch` handle or a started, persistent `fsPromises.watch`
/// iterator keeps the event loop alive.
fn fs_watch_has_active() -> bool {
    FS_WATCHERS.with(|watchers| watchers.borrow().values().any(|state| state.refed))
        || PROMISE_WATCHERS.with(|watchers| {
            watchers
                .borrow()
                .values()
                .any(|state| state.active && state.persistent && !state.closed)
        })
}

/// Drain the backend queue: route every raw event to the watchers it
/// concerns (state maps borrowed, no JS runs), then deliver (borrows
/// released, JS runs).
fn pump_fs_watch_events() {
    let raw = watch_backend::drain_queue();
    if raw.is_empty() {
        return;
    }
    let mut deliveries = Vec::new();
    for item in raw {
        route_raw_event(item, &mut deliveries);
    }
    for delivery in deliveries {
        match delivery {
            Delivery::Event { id, event } => deliver_event(id, event),
            Delivery::Error { id, error } => deliver_error(id, error),
        }
    }
}

fn route_raw_event(item: RawEvent, out: &mut Vec<Delivery>) {
    match item {
        RawEvent::Polled { id, event } => out.push(Delivery::Event { id, event }),
        RawEvent::Native {
            source,
            path,
            class,
        } => {
            for (id, filename, exact_root) in native_targets(source, &path) {
                out.push(Delivery::Event {
                    id,
                    event: WatchEvent {
                        event_type: class.node_name_for_target(exact_root),
                        filename,
                    },
                });
            }
        }
        RawEvent::Error {
            source,
            paths,
            error,
        } => {
            for id in error_targets(source, &paths, &error) {
                out.push(Delivery::Error {
                    id,
                    error: error.clone(),
                });
            }
        }
    }
}

/// The watchers an OS event on `path` from `source` is delivered to, with the
/// filename each reports. An own instance has exactly one owner; a shared
/// instance's event is offered to every shared watcher whose root is the
/// path or its parent (`filename_for` applies the depth rule).
fn native_targets(source: Source, path: &Path) -> Vec<(usize, String, bool)> {
    let mut out = Vec::new();
    let mut consider = |id: usize, backend: &Backend, recursive: bool| {
        let root = match (source, backend) {
            (Source::Own(owner), Backend::Own { root, .. }) if owner == id => root,
            (Source::Shared, Backend::Shared { root }) => root,
            _ => return,
        };
        if let Some(filename) = watch_backend::filename_for(root, path, recursive) {
            out.push((id, filename, root.as_path() == path));
        }
    };
    FS_WATCHERS.with(|watchers| {
        for (id, state) in watchers.borrow().iter() {
            consider(*id, &state.backend, state.recursive);
        }
    });
    PROMISE_WATCHERS.with(|watchers| {
        for (id, state) in watchers.borrow().iter() {
            if let Some(backend) = &state.backend {
                consider(*id, backend, state.recursive);
            }
        }
    });
    out
}

fn error_targets(source: Source, paths: &[PathBuf], error: &WatchError) -> Vec<usize> {
    let mut out = Vec::new();
    let mut consider = |id: usize, backend: &Backend| {
        let concerned = match (source, backend) {
            (Source::Own(owner), Backend::Own { root, .. }) if owner == id => {
                watch_backend::error_concerns_own_root(root, paths, error)
            }
            (Source::Shared, Backend::Shared { root }) => {
                watch_backend::error_concerns_root(root, paths)
            }
            _ => false,
        };
        if concerned {
            out.push(id);
        }
    };
    FS_WATCHERS.with(|watchers| {
        for (id, state) in watchers.borrow().iter() {
            consider(*id, &state.backend);
        }
    });
    PROMISE_WATCHERS.with(|watchers| {
        for (id, state) in watchers.borrow().iter() {
            if let Some(backend) = &state.backend {
                consider(*id, backend);
            }
        }
    });
    out
}

/// Deliver one event to watcher `id`: a callback watcher's `'change'`
/// listeners, or a promise watcher's oldest pending `next()` (queued when
/// none is waiting). Ids are unique across both maps.
fn deliver_event(id: usize, event: WatchEvent) {
    let fs_target = FS_WATCHERS.with(|watchers| {
        let mut watchers = watchers.borrow_mut();
        let state = watchers.get_mut(&id)?;
        let callbacks = take_event_listeners(&mut state.listeners, "change");
        Some((
            state.object_value,
            callbacks,
            state.encoding.clone(),
            state.async_ids,
        ))
    });
    if let Some((object_value, callbacks, encoding, ids)) = fs_target {
        emit_fs_watch_event(ids, object_value, callbacks, &event, &encoding);
        return;
    }
    let mut event = Some(event);
    let promise_target = PROMISE_WATCHERS.with(|watchers| {
        let mut watchers = watchers.borrow_mut();
        let state = watchers.get_mut(&id)?;
        if state.closed {
            return None;
        }
        match state.pending.pop_front() {
            Some(promise) => Some((promise, state.encoding.clone())),
            None => {
                state
                    .queue
                    .push_back(event.take().expect("event consumed once"));
                None
            }
        }
    });
    if let (Some((promise, encoding)), Some(event)) = (promise_target, event) {
        resolve_promise_with_event(promise, event, encoding);
    }
}

/// Deliver a backend error to watcher `id` as a Node-shaped fs error: the
/// callback watcher's `'error'` listeners (uncaught when there are none), or
/// the promise watcher's pending `next()` rejections, after which the
/// iterator is finished.
fn deliver_error(id: usize, error: WatchError) {
    let fs_target = FS_WATCHERS.with(|watchers| {
        let mut watchers = watchers.borrow_mut();
        let state = watchers.get_mut(&id)?;
        let callbacks = take_event_listeners(&mut state.listeners, "error");
        Some((
            state.object_value,
            callbacks,
            state.path.clone(),
            state.async_ids,
        ))
    });
    if let Some((object_value, callbacks, path, ids)) = fs_target {
        emit_fs_watch_error(ids, object_value, callbacks, &error.to_io_error(), &path);
        return;
    }
    let promise_path = PROMISE_WATCHERS.with(|watchers| {
        let watchers = watchers.borrow();
        let state = watchers.get(&id)?;
        if state.closed {
            return None;
        }
        Some(state.path.clone())
    });
    if let Some(path) = promise_path {
        let scope = crate::gc::RuntimeHandleScope::new();
        let reason = unsafe { build_fs_error_value(&error.to_io_error(), "watch", &path) };
        let reason_handle = scope.root_nanbox_f64(reason);
        let pending = abort_promise_watcher(id, reason_handle.get_nanbox_f64());
        settle_watch_error(pending, reason_handle.get_nanbox_f64());
    }
}

/// `'error'` delivery. With no listener Node's EventEmitter throws the error
/// as an uncaught exception; do the same through the process funnel.
fn emit_fs_watch_error(
    ids: crate::async_hook_slots::AsyncResourceIds,
    object_value: f64,
    callbacks: Vec<WatchListener>,
    error: &std::io::Error,
    path: &str,
) {
    let raw_callbacks: Vec<f64> = callbacks.iter().map(|listener| listener.callback).collect();
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = crate::async_hook_slots::resource_state::get(ids.async_id)
        .map(|state| scope.root_raw_mut_ptr(state));
    let callback_handles = scope.root_nanbox_f64_slice(&raw_callbacks);
    let object_handle = scope.root_nanbox_f64(object_value);
    let err_value = unsafe { build_fs_error_value(error, "watch", path) };
    let err_handle = scope.root_nanbox_f64(err_value);
    with_fs_watch_scope(ids, state.as_ref(), || {
        if callbacks.is_empty() {
            crate::os_hook_slots::emit_process_uncaught_exception(err_handle.get_nanbox_f64());
            return;
        }
        for callback in &callback_handles {
            let cb = extract_closure_ptr(callback.get_nanbox_f64());
            if cb.is_null() {
                continue;
            }
            crate::exception::with_uncaught_trap(|| {
                crate::closure::js_closure_call1(
                    cb,
                    crate::closure::JsThis::from_f64(object_handle.get_nanbox_f64()),
                    err_handle.get_nanbox_f64(),
                );
            });
        }
    });
}

/// Starts the backend with `PROMISE_WATCHERS` released: the WASI poller
/// allocates and arms a timer, and both read the watcher maps.
fn start_promise_watcher(id: usize) {
    let Some((path, recursive)) = PROMISE_WATCHERS.with(|watchers| {
        watchers
            .borrow()
            .get(&id)
            .filter(|state| !state.active && !state.closed && state.abort_reason.is_none())
            .map(|state| (state.path.clone(), state.recursive))
    }) else {
        return;
    };
    ensure_pump_registered();
    let backend = Backend::start(id, &path, recursive);
    PROMISE_WATCHERS.with(|watchers| {
        if let Some(state) = watchers.borrow_mut().get_mut(&id) {
            state.backend = Some(backend);
            state.active = true;
        }
    });
}

extern "C" fn watch_file_poll_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let delivery = WATCH_FILE_STATES.with(|states| {
        let mut states = states.borrow_mut();
        let state = states.get_mut(&id)?;
        let current = stat_snapshot(&state.path);
        if current == state.previous {
            return None;
        }
        let prev = state.previous.clone().unwrap_or_else(zero_stat_snapshot);
        let curr = current.clone().unwrap_or_else(zero_stat_snapshot);
        state.previous = current;
        let callbacks = take_event_listeners(&mut state.listeners, "change");
        Some((state.object_value, callbacks, curr, prev, state.bigint))
    });
    if let Some((object_value, callbacks, curr, prev, bigint)) = delivery {
        emit_watch_file_change(object_value, callbacks, &curr, &prev, bigint);
    }
    undefined_value()
}

/// The first stat of a watched file found nothing: node calls the listeners
/// once for it, with two empty Stats. Not when a poll has seen the file since,
/// or the watcher is gone.
extern "C" fn watch_file_missing_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let delivery = WATCH_FILE_STATES.with(|states| {
        let mut states = states.borrow_mut();
        let state = states.get_mut(&id)?;
        if state.previous.is_some() {
            return None;
        }
        let callbacks = take_event_listeners(&mut state.listeners, "change");
        Some((state.object_value, callbacks, state.bigint))
    });
    if let Some((object_value, callbacks, bigint)) = delivery {
        let empty = zero_stat_snapshot();
        emit_watch_file_change(object_value, callbacks, &empty, &empty, bigint);
    }
    undefined_value()
}

extern "C" fn fs_watcher_abort_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    close_fs_watcher(id);
    undefined_value()
}

extern "C" fn fs_watcher_close_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    close_fs_watcher(id);
    self_value
}

extern "C" fn fs_watcher_ref_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    FS_WATCHERS.with(|watchers| {
        if let Some(state) = watchers.borrow_mut().get_mut(&id) {
            state.refed = true;
        }
    });
    self_value
}

extern "C" fn fs_watcher_unref_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    FS_WATCHERS.with(|watchers| {
        if let Some(state) = watchers.borrow_mut().get_mut(&id) {
            state.refed = false;
        }
    });
    self_value
}

extern "C" fn fs_watcher_on_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event_value: f64,
    listener: f64,
) -> f64 {
    validate_listener(listener);
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    let event = event_name(event_value);
    FS_WATCHERS.with(|watchers| {
        if let Some(state) = watchers.borrow_mut().get_mut(&id) {
            add_listener(&mut state.listeners, event, listener, false);
        }
    });
    self_value
}

extern "C" fn fs_watcher_once_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event_value: f64,
    listener: f64,
) -> f64 {
    validate_listener(listener);
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    let event = event_name(event_value);
    FS_WATCHERS.with(|watchers| {
        if let Some(state) = watchers.borrow_mut().get_mut(&id) {
            add_listener(&mut state.listeners, event, listener, true);
        }
    });
    self_value
}

extern "C" fn fs_watcher_off_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event_value: f64,
    listener: f64,
) -> f64 {
    validate_listener(listener);
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    let event = event_name(event_value);
    FS_WATCHERS.with(|watchers| {
        if let Some(state) = watchers.borrow_mut().get_mut(&id) {
            remove_listener(&mut state.listeners, &event, listener);
        }
    });
    self_value
}

extern "C" fn stat_watcher_ref_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    WATCH_FILE_STATES.with(|states| {
        if let Some(state) = states.borrow().get(&id) {
            crate::timer::js_timer_ref(state.timer_id);
        }
    });
    self_value
}

extern "C" fn stat_watcher_unref_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    WATCH_FILE_STATES.with(|states| {
        if let Some(state) = states.borrow().get(&id) {
            crate::timer::js_timer_unref(state.timer_id);
        }
    });
    self_value
}

extern "C" fn stat_watcher_on_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event_value: f64,
    listener: f64,
) -> f64 {
    validate_listener(listener);
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    let event = event_name(event_value);
    WATCH_FILE_STATES.with(|states| {
        if let Some(state) = states.borrow_mut().get_mut(&id) {
            add_listener(&mut state.listeners, event, listener, false);
        }
    });
    self_value
}

extern "C" fn stat_watcher_once_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event_value: f64,
    listener: f64,
) -> f64 {
    validate_listener(listener);
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    let event = event_name(event_value);
    WATCH_FILE_STATES.with(|states| {
        if let Some(state) = states.borrow_mut().get_mut(&id) {
            add_listener(&mut state.listeners, event, listener, true);
        }
    });
    self_value
}

extern "C" fn stat_watcher_off_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event_value: f64,
    listener: f64,
) -> f64 {
    validate_listener(listener);
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let self_value = js_closure_get_capture_f64(closure, 1);
    let event = event_name(event_value);
    WATCH_FILE_STATES.with(|states| {
        if let Some(state) = states.borrow_mut().get_mut(&id) {
            remove_listener(&mut state.listeners, &event, listener);
        }
    });
    self_value
}

enum PromiseNextAction {
    Done,
    Reject(f64),
    Event(WatchEvent, String),
    Pending,
}

enum GlobNextAction {
    Done,
    Reject(f64),
    Entry(FsGlobMatch, bool),
}

extern "C" fn glob_iterator_next_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let action = GLOB_ITERATORS.with(|iterators| {
        let mut iterators = iterators.borrow_mut();
        let Some(state) = iterators.get_mut(&id) else {
            return GlobNextAction::Done;
        };
        if let Some(reason) = state.validation_error.take() {
            state.closed = true;
            return GlobNextAction::Reject(reason);
        }
        if state.closed || state.index >= state.entries.len() {
            state.closed = true;
            return GlobNextAction::Done;
        }
        let entry = state.entries[state.index].clone();
        state.index += 1;
        GlobNextAction::Entry(entry, state.with_file_types)
    });
    match action {
        GlobNextAction::Done => resolved_iterator_promise(undefined_value(), true),
        GlobNextAction::Reject(reason) => rejected_promise_value(reason),
        GlobNextAction::Entry(entry, with_file_types) => {
            resolved_iterator_promise(glob_entry_value(&entry, with_file_types), false)
        }
    }
}

extern "C" fn glob_iterator_return_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    GLOB_ITERATORS.with(|iterators| {
        iterators.borrow_mut().remove(&id);
    });
    resolved_iterator_promise(undefined_value(), true)
}

extern "C" fn glob_iterator_self_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    js_closure_get_capture_f64(closure, 1)
}

extern "C" fn bun_glob_sync_iterator_next_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let action = GLOB_ITERATORS.with(|iterators| {
        let mut iterators = iterators.borrow_mut();
        let Some(state) = iterators.get_mut(&id) else {
            return GlobNextAction::Done;
        };
        if let Some(reason) = state.validation_error.take() {
            state.closed = true;
            return GlobNextAction::Reject(reason);
        }
        if state.closed || state.index >= state.entries.len() {
            state.closed = true;
            return GlobNextAction::Done;
        }
        let entry = state.entries[state.index].clone();
        state.index += 1;
        GlobNextAction::Entry(entry, state.with_file_types)
    });
    match action {
        GlobNextAction::Done => iterator_result(undefined_value(), true),
        // Native validation/regex errors and caught glob callback failures share this channel.
        GlobNextAction::Reject(reason) => crate::exception::throw_open(reason),
        GlobNextAction::Entry(entry, with_file_types) => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let value = scope.root_nanbox_f64(glob_entry_value(&entry, with_file_types));
            iterator_result(value.get_nanbox_f64(), false)
        }
    }
}

extern "C" fn bun_glob_sync_iterator_return_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    GLOB_ITERATORS.with(|iterators| {
        iterators.borrow_mut().remove(&id);
    });
    iterator_result(undefined_value(), true)
}

extern "C" fn bun_glob_sync_iterator_self_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    js_closure_get_capture_f64(closure, 1)
}

extern "C" fn promise_watcher_next_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    start_promise_watcher(id);
    let action = PROMISE_WATCHERS.with(|watchers| {
        let mut watchers = watchers.borrow_mut();
        let Some(state) = watchers.get_mut(&id) else {
            return PromiseNextAction::Done;
        };
        if let Some(reason) = state.abort_reason.take() {
            return PromiseNextAction::Reject(reason);
        }
        if state.closed {
            return PromiseNextAction::Done;
        }
        if let Some(event) = state.queue.pop_front() {
            return PromiseNextAction::Event(event, state.encoding.clone());
        }
        PromiseNextAction::Pending
    });
    match action {
        PromiseNextAction::Done => resolved_iterator_promise(undefined_value(), true),
        PromiseNextAction::Reject(reason) => rejected_promise_value(reason),
        PromiseNextAction::Event(event, encoding) => {
            let value = watch_event_object(&event, &encoding);
            resolved_iterator_promise(value, false)
        }
        PromiseNextAction::Pending => {
            let promise = crate::promise::js_promise_new();
            PROMISE_WATCHERS.with(|watchers| {
                if let Some(state) = watchers.borrow_mut().get_mut(&id) {
                    state.pending.push_back(promise);
                }
            });
            promise_value_from_ptr(promise)
        }
    }
}

extern "C" fn promise_watcher_return_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_f64(closure, 0) as usize;
    let pending = close_promise_watcher_return(id);
    for &promise in &pending {
        resolve_promise_done(
            crate::value::js_nanbox_get_pointer(promise) as *mut crate::promise::Promise
        );
    }
    resolved_iterator_promise(undefined_value(), true)
}

extern "C" fn promise_watcher_self_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    js_closure_get_capture_f64(closure, 1)
}

fn method_value(func: *const crate::closure::JsFunctionInfo, id: usize, self_value: f64) -> f64 {
    let closure = js_closure_alloc(func, 2);
    js_closure_set_capture_f64(closure, 0, id as f64);
    js_closure_set_capture_f64(closure, 1, self_value);
    boxed_ptr(closure as *const u8)
}

fn poll_closure_value(
    func: *const crate::closure::JsFunctionInfo,
    id: usize,
) -> *mut ClosureHeader {
    let closure = js_closure_alloc(func, 1);
    js_closure_set_capture_f64(closure, 0, id as f64);
    closure
}

// The watcher objects: own fields holding closures over (id, the watcher),
// which read their captured watcher (`islot(callee, self)`), never `this`:
// `const on = w.on; on("change", cb)` registers on `w`. `on`/`once`/
// `addListener` keep the listener for the watcher's events (`listeners`,
// one internal slot for every event name: the declaring call runs them
// with the union of the events' arguments); `close` runs the `close`
// listeners with the watcher as `this`. Each object holds its own closures
// (one value per holder in the facts as in the runtime).
fn build_fs_watcher_object(id: usize) -> f64 {
    let obj = crate::object::js_object_alloc(0, 8);
    let self_value = boxed_ptr(obj as *const u8);
    let close = crate::fn_info!(#[realm(realm_decl! { "%FsWatcherClose%", provider = closure, effects = { calls(islot(islot(callee, self), listeners), this = islot(callee, self), args = []); stores(fresh); returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::fs_watcher_close_impl, 0; with_declared(0));
    let ref_ = crate::fn_info!(#[realm(realm_decl! { "%FsWatcherRef%", provider = closure, effects = { returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::fs_watcher_ref_impl, 0; with_declared(0));
    let unref = crate::fn_info!(#[realm(realm_decl! { "%FsWatcherUnref%", provider = closure, effects = { returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::fs_watcher_unref_impl, 0; with_declared(0));
    let on = crate::fn_info!(#[realm(realm_decl! { "%FsWatcherOn%", provider = closure, effects = { stores(arg(1) -> islot(islot(callee, self), listeners)); returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::fs_watcher_on_impl, 2; with_declared(2));
    let once = crate::fn_info!(#[realm(realm_decl! { "%FsWatcherOnce%", provider = closure, effects = { stores(arg(1) -> islot(islot(callee, self), listeners)); returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::fs_watcher_once_impl, 2; with_declared(2));
    let off = crate::fn_info!(#[realm(realm_decl! { "%FsWatcherOff%", provider = closure, effects = { returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::fs_watcher_off_impl, 2; with_declared(2));
    let fields: [(&[u8], _); 8] = [
        (b"close", close),
        (b"ref", ref_),
        (b"unref", unref),
        (b"on", on),
        (b"once", once),
        (b"addListener", on),
        (b"removeListener", off),
        (b"off", off),
    ];
    for (name, func) in fields {
        set_named_field(obj, name, method_value(func, id, self_value));
    }
    self_value
}

fn build_stat_watcher_object(id: usize) -> f64 {
    let obj = crate::object::js_object_alloc(0, 7);
    let self_value = boxed_ptr(obj as *const u8);
    let ref_ = crate::fn_info!(#[realm(realm_decl! { "%StatWatcherRef%", provider = closure, effects = { returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::stat_watcher_ref_impl, 0; with_declared(0));
    let unref = crate::fn_info!(#[realm(realm_decl! { "%StatWatcherUnref%", provider = closure, effects = { returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::stat_watcher_unref_impl, 0; with_declared(0));
    let on = crate::fn_info!(#[realm(realm_decl! { "%StatWatcherOn%", provider = closure, effects = { stores(arg(1) -> islot(islot(callee, self), listeners)); returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::stat_watcher_on_impl, 2; with_declared(2));
    let once = crate::fn_info!(#[realm(realm_decl! { "%StatWatcherOnce%", provider = closure, effects = { stores(arg(1) -> islot(islot(callee, self), listeners)); returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::stat_watcher_once_impl, 2; with_declared(2));
    let off = crate::fn_info!(#[realm(realm_decl! { "%StatWatcherOff%", provider = closure, effects = { returns(islot(callee, self)) } })] export crate::fs::dir_glob_watch::watch::stat_watcher_off_impl, 2; with_declared(2));
    let fields: [(&[u8], _); 7] = [
        (b"ref", ref_),
        (b"unref", unref),
        (b"on", on),
        (b"once", once),
        (b"addListener", on),
        (b"removeListener", off),
        (b"off", off),
    ];
    for (name, func) in fields {
        set_named_field(obj, name, method_value(func, id, self_value));
    }
    self_value
}

fn build_promise_watcher_object(id: usize) -> f64 {
    let obj = crate::object::js_object_alloc(0, 2);
    let self_value = boxed_ptr(obj as *const u8);
    set_named_field(
        obj,
        b"next",
        method_value(
            crate::fn_info!(promise_watcher_next_impl, 0; with_declared(0)),
            id,
            self_value,
        ),
    );
    set_named_field(
        obj,
        b"return",
        method_value(
            crate::fn_info!(promise_watcher_return_impl, 0; with_declared(0)),
            id,
            self_value,
        ),
    );
    let async_iterator = crate::symbol::well_known_symbol("asyncIterator");
    if !async_iterator.is_null() {
        let symbol_value = boxed_ptr(async_iterator as *const u8);
        let method = method_value(
            crate::fn_info!(promise_watcher_self_impl, 0; with_declared(0)),
            id,
            self_value,
        );
        unsafe {
            crate::symbol::js_object_set_symbol_property(self_value, symbol_value, method);
        }
    }
    self_value
}

fn build_glob_iterator_object(id: usize) -> f64 {
    let obj = crate::object::js_object_alloc(0, 3);
    let self_value = boxed_ptr(obj as *const u8);
    set_named_field(
        obj,
        b"next",
        method_value(
            crate::fn_info!(glob_iterator_next_impl, 0; with_declared(0)),
            id,
            self_value,
        ),
    );
    set_named_field(
        obj,
        b"return",
        method_value(
            crate::fn_info!(glob_iterator_return_impl, 0; with_declared(0)),
            id,
            self_value,
        ),
    );
    let async_iterator = crate::symbol::well_known_symbol("asyncIterator");
    if !async_iterator.is_null() {
        let symbol_value = boxed_ptr(async_iterator as *const u8);
        let method = method_value(
            crate::fn_info!(glob_iterator_self_impl, 0; with_declared(0)),
            id,
            self_value,
        );
        unsafe {
            crate::symbol::js_object_set_symbol_property(self_value, symbol_value, method);
        }
    }
    self_value
}

fn build_bun_glob_sync_iterator_object(id: usize) -> f64 {
    let obj = crate::object::js_object_alloc(0, 3);
    let self_value = boxed_ptr(obj as *const u8);
    set_named_field(
        obj,
        b"next",
        method_value(
            crate::fn_info!(bun_glob_sync_iterator_next_impl, 0; with_declared(0)),
            id,
            self_value,
        ),
    );
    set_named_field(
        obj,
        b"return",
        method_value(
            crate::fn_info!(bun_glob_sync_iterator_return_impl, 0; with_declared(0)),
            id,
            self_value,
        ),
    );
    let iterator = crate::symbol::well_known_symbol("iterator");
    if !iterator.is_null() {
        let symbol_value = boxed_ptr(iterator as *const u8);
        let method = method_value(
            crate::fn_info!(bun_glob_sync_iterator_self_impl, 0; with_declared(0)),
            id,
            self_value,
        );
        unsafe {
            crate::symbol::js_object_set_symbol_property(self_value, symbol_value, method);
        }
    }
    self_value
}

pub(crate) fn js_fs_promises_glob_iterator(pattern_value: f64, options_value: f64) -> f64 {
    let (entries, with_file_types, validation_error) =
        match run_fs_glob_result(pattern_value, options_value) {
            Ok(run) => (run.matches, run.with_file_types, None),
            Err(err) => failed_glob(err),
        };
    let id = next_glob_iterator_id();
    GLOB_ITERATORS.with(|iterators| {
        iterators.borrow_mut().insert(
            id,
            GlobIteratorState {
                entries,
                index: 0,
                with_file_types,
                closed: false,
                validation_error,
            },
        );
    });
    build_glob_iterator_object(id)
}

pub(crate) fn js_bun_glob_async_iterator(pattern_value: f64, options_value: f64) -> f64 {
    let (entries, with_file_types, validation_error) =
        match run_bun_glob_result(pattern_value, options_value) {
            Ok(run) => (run.matches, run.with_file_types, None),
            Err(err) => failed_glob(err),
        };
    let id = next_glob_iterator_id();
    GLOB_ITERATORS.with(|iterators| {
        iterators.borrow_mut().insert(
            id,
            GlobIteratorState {
                entries,
                index: 0,
                with_file_types,
                closed: false,
                validation_error,
            },
        );
    });
    build_glob_iterator_object(id)
}

pub(crate) fn js_bun_glob_sync_iterator(pattern_value: f64, options_value: f64) -> f64 {
    let run = match run_bun_glob_result(pattern_value, options_value) {
        Ok(run) => run,
        // Native validation/regex errors and caught glob callback failures share this channel.
        Err(err) => crate::exception::throw_open(err),
    };
    let id = next_glob_iterator_id();
    GLOB_ITERATORS.with(|iterators| {
        iterators.borrow_mut().insert(
            id,
            GlobIteratorState {
                entries: run.matches,
                index: 0,
                with_file_types: run.with_file_types,
                closed: false,
                validation_error: None,
            },
        );
    });
    build_bun_glob_sync_iterator_object(id)
}

fn normalized_watch_args(arg1: f64, arg2: f64) -> (f64, Option<f64>) {
    if is_callable(arg1) {
        (undefined_value(), Some(arg1))
    } else {
        let listener = optional_listener(arg2);
        (arg1, listener)
    }
}

// What it does to the program's values: the path, the options' four keys
// ([[Get]]; a string options is the encoding), the listener (arg(1) when
// callable, else arg(2)) kept on the watcher it returns; every listener the
// watcher holds runs later with the watcher as `this`: 'change' with
// (eventType string, filename string or Buffer), 'error' with an fs Error,
// 'close' with none (the union per position). The abort listener it adds to
// `options.signal` is its own closure, whose only effect is that close.
// The watcher it makes is the resource `init_resource("FSEVENTWRAP")` hands to
// `init` of every enabled async hook.
crate::realm_decl! { "node:fs.watch", effects = { path(arg(0)); reads(field(arg(1), encoding)); reads(field(arg(1), persistent)); reads(field(arg(1), recursive)); reads(field(arg(1), signal)); stores(arg(1) -> islot(result, listeners)); stores(arg(2) -> islot(result, listeners)); stores(fresh); async_resource(result); returns(fresh(Object.prototype, fields = {close: native("%FsWatcherClose%"), ref: native("%FsWatcherRef%"), unref: native("%FsWatcherUnref%"), on: native("%FsWatcherOn%"), once: native("%FsWatcherOnce%"), addListener: native("%FsWatcherOn%"), removeListener: native("%FsWatcherOff%"), off: native("%FsWatcherOff%")})); calls(islot(result, listeners), this = result, args = [prim(str | undefined) | fresh(Error.prototype), prim(str | undefined) | fresh(Buffer.prototype)]) } }
/// `fs.watch(path[, options][, listener])` — OS-event-backed watcher (#9591);
/// see `watch_backend`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_watch(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    crate::fs::install_watcher_roots();
    validate::validate_path("filename", path_value);
    let (options_value, listener) = normalized_watch_args(arg1, arg2);
    let path = unsafe {
        decode_path_value(path_value)
            .and_then(crate::fs::FsPath::into_utf8)
            .unwrap_or_else(|| validate::throw_invalid_path_arg("filename", path_value))
    };
    let encoding = fs_encoding_option(options_value).unwrap_or_else(|| "utf8".to_string());
    let persistent = option_bool_default_local(options_value, b"persistent", true);
    let recursive = option_bool_default_local(options_value, b"recursive", false);
    let signal = match option_signal_value(options_value) {
        Ok(signal) => signal,
        Err(err) => crate::exception::throw_core(err),
    };
    // Node throws ENOENT & co. at call time; one stat answers that without
    // a full walk of the target.
    if let Err(err) = fs::symlink_metadata(&path) {
        unsafe {
            crate::exception::throw_core(crate::io_error::fs_error(&err, "watch", &path));
        }
    }
    let id = next_watch_id();
    let object_value = build_fs_watcher_object(id);
    let async_ids = crate::async_hook_slots::init_resource("FSEVENTWRAP", object_value, true);
    ensure_pump_registered();
    let backend = Backend::start(id, &path, recursive);
    let abort_listener = signal
        .map(|signal| add_abort_listener(signal, id, crate::fn_info!(fs_watcher_abort_impl, 0)))
        .unwrap_or_else(undefined_value);
    let signal_value = signal.unwrap_or_else(undefined_value);
    let mut listeners = HashMap::new();
    if let Some(listener) = listener {
        add_listener(&mut listeners, "change".to_string(), listener, false);
    }
    FS_WATCHERS.with(|watchers| {
        watchers.borrow_mut().insert(
            id,
            FsWatchState {
                path,
                recursive,
                encoding,
                object_value,
                backend,
                refed: persistent,
                listeners,
                signal: signal_value,
                abort_listener,
                async_ids,
            },
        );
    });
    if signal.map(signal_is_aborted).unwrap_or(false) {
        close_fs_watcher(id);
    }
    object_value
}

// One StatWatcher per path, kept by the runtime (`WATCH_FILE_PATHS`): a
// second call on a watched path adds its listener to that watcher and
// returns it. The facts keep every watcher it returned in an internal slot
// of the function (`islot(callee, watchers)`), so a result is a fresh
// watcher or one an earlier call returned. Every listener a watcher holds
// runs later with it as `this` and two Stats objects (curr, prev) as
// statSync makes them.
// The watcher it makes is the resource `init_resource("STATWATCHER")` hands to
// `init` of every enabled async hook.
crate::realm_decl! { "node:fs.watchFile", effects = { path(arg(0)); reads(field(arg(1), interval)); reads(field(arg(1), persistent)); reads(field(arg(1), bigint)); stores(fresh); async_resource(result); returns(fresh(Object.prototype, fields = {ref: native("%StatWatcherRef%"), unref: native("%StatWatcherUnref%"), on: native("%StatWatcherOn%"), once: native("%StatWatcherOnce%"), addListener: native("%StatWatcherOn%"), removeListener: native("%StatWatcherOff%"), off: native("%StatWatcherOff%")})); returns(islot(callee, watchers)); stores(result -> islot(callee, watchers)); stores(arg(1) -> islot(result, listeners)); stores(arg(2) -> islot(result, listeners)); calls(islot(result, listeners), this = result, args = [fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)}), fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})]) } }
/// `fs.watchFile(path[, options], listener)` — stat-polling watcher.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_watch_file(path_value: f64, arg1: f64, arg2: f64) -> f64 {
    crate::fs::install_watcher_roots();
    validate::validate_path("filename", path_value);
    let (options_value, listener) = if is_callable(arg1) {
        (undefined_value(), arg1)
    } else {
        validate_listener(arg2);
        (arg1, arg2)
    };
    let path = unsafe {
        decode_path_value(path_value)
            .and_then(crate::fs::FsPath::into_utf8)
            .unwrap_or_else(|| validate::throw_invalid_path_arg("filename", path_value))
    };
    if let Some(existing_id) = WATCH_FILE_PATHS.with(|paths| paths.borrow().get(&path).copied()) {
        WATCH_FILE_STATES.with(|states| {
            if let Some(state) = states.borrow_mut().get_mut(&existing_id) {
                add_listener(&mut state.listeners, "change".to_string(), listener, false);
            }
        });
        return WATCH_FILE_STATES.with(|states| {
            states
                .borrow()
                .get(&existing_id)
                .map(|state| state.object_value)
                .unwrap_or_else(undefined_value)
        });
    }
    let id = next_watch_id();
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options_value);
    let listener = scope.root_nanbox_f64(listener);
    let object = scope.root_nanbox_f64(build_stat_watcher_object(id));
    let async_id =
        crate::async_hook_slots::init_resource("STATWATCHER", object.get_nanbox_f64(), true)
            .async_id;
    let interval = option_interval_ms(options.get_nanbox_f64());
    let persistent = option_bool_default_local(options.get_nanbox_f64(), b"persistent", true);
    let bigint = unsafe { options_bool_field(options.get_nanbox_f64(), b"bigint") };
    let timer_callback = poll_closure_value(
        crate::fn_info!(watch_file_poll_impl, 0; with_declared(0)),
        id,
    );
    let timer_id = crate::timer::schedule_interval_callback(timer_callback as i64, interval);
    if !persistent {
        crate::timer::js_timer_unref(timer_id);
    }
    let previous = stat_snapshot(&path);
    let missing = previous.is_none();
    let mut listeners = HashMap::new();
    add_listener(
        &mut listeners,
        "change".to_string(),
        listener.get_nanbox_f64(),
        false,
    );
    WATCH_FILE_STATES.with(|states| {
        states.borrow_mut().insert(
            id,
            WatchFileState {
                path: path.clone(),
                object_value: object.get_nanbox_f64(),
                timer_id,
                async_id,
                bigint,
                previous,
                listeners,
            },
        );
    });
    WATCH_FILE_PATHS.with(|paths| {
        paths.borrow_mut().insert(path, id);
    });
    if missing {
        let report = poll_closure_value(
            crate::fn_info!(watch_file_missing_impl, 0; with_declared(0)),
            id,
        );
        // A "Timeout" as the poll is: the watcher is the one STATWATCHER.
        crate::timer::schedule_native_callback(report as i64, &[], "Timeout");
    }
    object.get_nanbox_f64()
}

// The listener is compared, never called or kept.
crate::realm_decl! { "node:fs.unwatchFile", effects = { path(arg(0)); stores(fresh); returns(prim(undefined)) } }
/// `fs.unwatchFile(path[, listener])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_unwatch_file(path_value: f64, listener: f64) -> f64 {
    validate::validate_path("filename", path_value);
    let path = unsafe {
        decode_path_value(path_value)
            .and_then(crate::fs::FsPath::into_utf8)
            .unwrap_or_else(|| validate::throw_invalid_path_arg("filename", path_value))
    };
    let Some(id) = WATCH_FILE_PATHS.with(|paths| paths.borrow().get(&path).copied()) else {
        return undefined_value();
    };
    if is_nullish(listener) {
        close_watch_file_state(id);
        return undefined_value();
    }
    validate_listener(listener);
    let should_close = WATCH_FILE_STATES.with(|states| {
        let mut states = states.borrow_mut();
        let Some(state) = states.get_mut(&id) else {
            return false;
        };
        remove_listener(&mut state.listeners, "change", listener);
        !has_change_listeners(&state.listeners)
    });
    if should_close {
        close_watch_file_state(id);
    }
    undefined_value()
}

pub extern "C" fn js_fs_promises_watch(path_value: f64, options_value: f64) -> f64 {
    crate::fs::install_watcher_roots();
    let scope = crate::gc::RuntimeHandleScope::new();
    let path_value = scope.root_nanbox_f64(path_value);
    let options_value = scope.root_nanbox_f64(options_value);
    validate::validate_path("filename", path_value.get_nanbox_f64());
    let path = unsafe {
        decode_path_value(path_value.get_nanbox_f64())
            .and_then(crate::fs::FsPath::into_utf8)
            .unwrap_or_else(|| {
                validate::throw_invalid_path_arg("filename", path_value.get_nanbox_f64())
            })
    };
    let encoding =
        fs_encoding_option(options_value.get_nanbox_f64()).unwrap_or_else(|| "utf8".to_string());
    let persistent = option_bool_default_local(options_value.get_nanbox_f64(), b"persistent", true);
    let recursive = option_bool_default_local(options_value.get_nanbox_f64(), b"recursive", false);
    let signal = match option_signal_value(options_value.get_nanbox_f64()) {
        Ok(signal) => signal,
        Err(err) => crate::exception::throw_core(err),
    };
    let signal = signal.map(|signal| scope.root_nanbox_f64(signal));
    // Validate the path synchronously, matching Node's `watch()` which throws
    // (ENOENT etc.) at call time rather than at first iteration. The OS watch
    // itself starts on the first `next()` (`start_promise_watcher`).
    if let Err(err) = fs::symlink_metadata(&path) {
        unsafe {
            crate::exception::throw_core(crate::io_error::fs_error(&err, "watch", &path));
        }
    }
    let id = next_watch_id();
    let object_value = scope.root_nanbox_f64(build_promise_watcher_object(id));
    let abort_listener = signal
        .as_ref()
        .filter(|signal| !signal_is_aborted(signal.get_nanbox_f64()))
        .map(|signal| {
            add_abort_listener(
                signal.get_nanbox_f64(),
                id,
                crate::fn_info!(promise_watcher_abort_impl, 0),
            )
        })
        .unwrap_or_else(undefined_value);
    let abort_listener = scope.root_nanbox_f64(abort_listener);
    let signal_value = || {
        signal
            .as_ref()
            .map(|signal| signal.get_nanbox_f64())
            .unwrap_or_else(undefined_value)
    };
    let abort_reason = if signal_is_aborted(signal_value()) {
        Some(abort_error_for_signal(signal_value()))
    } else {
        None
    };
    PROMISE_WATCHERS.with(|watchers| {
        watchers.borrow_mut().insert(
            id,
            PromiseWatchState {
                path,
                recursive,
                encoding,
                object_value: object_value.get_nanbox_f64(),
                backend: None,
                persistent,
                active: false,
                queue: VecDeque::new(),
                pending: VecDeque::new(),
                signal: signal_value(),
                abort_listener: abort_listener.get_nanbox_f64(),
                closed: abort_reason.is_some(),
                abort_reason,
            },
        );
    });
    object_value.get_nanbox_f64()
}

pub(crate) fn scan_fs_watcher_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    FS_WATCHERS.with(|watchers| {
        for state in watchers.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.object_value);
            visitor.visit_nanbox_f64_slot(&mut state.signal);
            visitor.visit_nanbox_f64_slot(&mut state.abort_listener);
            for listeners in state.listeners.values_mut() {
                for listener in listeners {
                    visitor.visit_nanbox_f64_slot(&mut listener.callback);
                }
            }
        }
    });
    WATCH_FILE_STATES.with(|states| {
        for state in states.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.object_value);
            for listeners in state.listeners.values_mut() {
                for listener in listeners {
                    visitor.visit_nanbox_f64_slot(&mut listener.callback);
                }
            }
        }
    });
    PROMISE_WATCHERS.with(|watchers| {
        for state in watchers.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.object_value);
            visitor.visit_nanbox_f64_slot(&mut state.signal);
            visitor.visit_nanbox_f64_slot(&mut state.abort_listener);
            if let Some(reason) = &mut state.abort_reason {
                visitor.visit_nanbox_f64_slot(reason);
            }
            for promise in state.pending.iter_mut() {
                visitor.visit_raw_mut_ptr_slot(promise);
            }
        }
    });
}

/// The error a glob ended with waits in its state for the first `next()`.
fn scan_glob_iterator_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    GLOB_ITERATORS.with(|iterators| {
        for state in iterators.borrow_mut().values_mut() {
            if let Some(error) = &mut state.validation_error {
                visitor.visit_nanbox_f64_slot(error);
            }
        }
    });
}

/// The state of a glob that ended with `error`.
fn failed_glob(error: f64) -> (Vec<FsGlobMatch>, bool, Option<f64>) {
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "crate::fs::scan_glob_iterator_roots_mut",
        scan_glob_iterator_roots_mut,
    );
    (Vec::new(), false, Some(error))
}

pub(crate) fn promise_value_fs(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    crate::async_hook_slots::run_provider_completion("FSREQPROMISE", || {
        let promise = crate::promise::js_promise_resolved(value.get_nanbox_f64());
        f64::from_bits(crate::value::JSValue::pointer(promise as *const u8).bits())
    })
}

pub(crate) fn promise_undefined_fs() -> f64 {
    promise_value_fs(f64::from_bits(crate::value::TAG_UNDEFINED))
}

pub(crate) fn promise_rejected_fs(reason: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    crate::async_hook_slots::run_provider_completion("FSREQPROMISE", || {
        let promise = crate::promise::js_promise_new();
        crate::promise::js_promise_reject(promise, reason.get_nanbox_f64());
        f64::from_bits(crate::value::JSValue::pointer(promise as *const u8).bits())
    })
}

#[cfg(test)]
#[path = "watch/tests.rs"]
mod tests;
