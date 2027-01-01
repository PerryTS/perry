//! A child's stdio pipe slots as `net.Socket`s (unix), as Node's
//! `ChildProcess.spawn` wraps each pipe handle with `createSocket(pipe, i > 0)`
//! once the spawn succeeded. The ChildProcess closes the way Node's
//! `maybeClose` does: `_closesNeeded` is 1 (the exit) + every readable pipe
//! socket + the IPC channel; the exit, each readable socket's `'close'` and
//! the IPC close each bump `_closesGot`, and `'close'` follows at equality.

use super::*;

/// The socket (or `null`) of every stdio slot, rooted in the caller's scope,
/// and the fds of the readable ones whose `'close'` the ChildProcess waits for.
/// Building, registering and watching the sockets allocates and may collect,
/// so a socket is read from its root at each use.
#[cfg(unix)]
pub(in crate::child_process) struct CpPipeSockets<'scope> {
    stdio: crate::gc::RootedSlice<'scope>,
    pub readable: Vec<usize>,
}

#[cfg(unix)]
impl CpPipeSockets<'_> {
    pub fn slot(&self, fd: usize) -> f64 {
        self.stdio
            .get(fd)
            .map_or(TAG_NULL_F64, |socket| socket.get_nanbox_f64())
    }
}

/// Wrap each pipe slot's parent end in a socket that owns it, and publish
/// `stdin`/`stdout`/`stderr`/`stdio` on the ChildProcess. Slots that are not
/// pipes read `null`. The sockets stay rooted in `scope`.
#[cfg(unix)]
pub(in crate::child_process) fn cp_attach_pipe_sockets<'scope>(
    scope: &'scope crate::gc::RuntimeHandleScope,
    cp: f64,
    kinds: &[CpStdio],
    parents: Vec<(usize, std::os::fd::OwnedFd)>,
) -> CpPipeSockets<'scope> {
    let cp = scope.root_nanbox_f64(cp);
    let count = kinds.len().max(3);
    let slots: crate::gc::RootedSlice<'_> = (0..count)
        .map(|_| scope.root_nanbox_f64(TAG_NULL_F64))
        .collect();
    for (fd, parent) in parents {
        let socket = super::super::builder::cp_pipe_socket(fd > 0, parent);
        slots[fd].set_nanbox_f64(socket);
    }
    let stdio = scope.root_nanbox_f64(cp_box_ptr(
        crate::array::js_array_alloc(count as u32) as *const u8
    ));
    for slot in &slots {
        let array = cp_array_ptr(stdio.get_nanbox_f64()).expect("stdio array");
        let grown = crate::array::js_array_push_f64(array, slot.get_nanbox_f64());
        stdio.set_nanbox_f64(cp_box_ptr(grown as *const u8));
    }
    for (key, value) in [
        (&b"stdin"[..], &slots[0]),
        (b"stdout", &slots[1]),
        (b"stderr", &slots[2]),
        (b"stdio", &stdio),
    ] {
        cp_set_field(cp.get_nanbox_f64(), key, value.get_nanbox_f64());
    }
    let readable = slots
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, socket)| socket.get_nanbox_u64() != TAG_NULL_F64.to_bits())
        .map(|(fd, _)| fd)
        .collect();
    CpPipeSockets {
        stdio: slots,
        readable,
    }
}

/// Publish `stdin`/`stdout`/`stderr`/`stdio` on the ChildProcess. A pipe above
/// stderr shows an ended stream until [`cp_attach_extra_sockets`] replaces it,
/// which a failed spawn never does. The fork channel's slot reads `null`.
#[cfg(not(unix))]
pub(in crate::child_process) fn cp_publish_stdio(
    cp: &crate::gc::RuntimeHandle<'_>,
    kinds: &[CpStdio],
    objects: [&crate::gc::RuntimeHandle<'_>; 3],
    ipc_fd: Option<usize>,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stdio = scope.root_nanbox_f64(cp_box_ptr(
        crate::array::js_array_alloc(kinds.len() as u32) as *const u8
    ));
    for (fd, kind) in kinds.iter().enumerate() {
        let value = match objects.get(fd) {
            _ if *kind != CpStdio::Pipe || Some(fd) == ipc_fd => TAG_NULL_F64,
            Some(object) => object.get_nanbox_f64(),
            None => super::super::builder::cp_build_readable(),
        };
        let array = cp_array_ptr(stdio.get_nanbox_f64()).expect("stdio array");
        let grown = crate::array::js_array_push_f64(array, value);
        stdio.set_nanbox_f64(cp_box_ptr(grown as *const u8));
        if let Some(key) = [&b"stdin"[..], b"stdout", b"stderr"].get(fd) {
            let value = crate::array::js_array_get_f64(grown, fd as u32);
            cp_set_field(cp.get_nanbox_f64(), key, value);
        }
    }
    cp_set_field(cp.get_nanbox_f64(), b"stdio", stdio.get_nanbox_f64());
}

/// Put a socket that owns the parent's end in `stdio` for each pipe above
/// stderr, and return their slots.
#[cfg(windows)]
pub(in crate::child_process) fn cp_attach_extra_sockets(
    cp: &crate::gc::RuntimeHandle<'_>,
    parents: Vec<(usize, std::fs::File)>,
) -> Vec<usize> {
    let mut slots = Vec::with_capacity(parents.len());
    for (fd, parent) in parents {
        let socket = super::super::builder::cp_pipe_socket(true, parent);
        let stdio = cp_array_ptr(cp_get_field(cp.get_nanbox_f64(), b"stdio"));
        crate::array::js_array_set_f64(stdio.expect("stdio array"), fd as u32, socket);
        slots.push(fd);
    }
    slots
}

#[cfg(windows)]
pub(in crate::child_process) fn cp_watch_extra_closes(
    handle: u64,
    cp: &crate::gc::RuntimeHandle<'_>,
    slots: &[usize],
) {
    for &fd in slots {
        cp_watch_pipe_close(handle, || cp_stdio_stream(cp.get_nanbox_f64(), fd));
    }
}

/// `socket` is read after the listener is made, which may collect.
#[cfg(any(unix, windows))]
fn cp_watch_pipe_close(handle: u64, socket: impl Fn() -> f64) {
    let listener = js_closure_alloc(
        crate::fn_info!(cp_pipe_socket_closed, 0; with_declared(0)),
        1,
    );
    crate::closure::closure_set_capture_word(listener, 0, handle as i64);
    cp_listen(socket(), "close", cp_box_ptr(listener as *const u8));
}

/// Count each readable pipe socket's `'close'` toward the ChildProcess's.
#[cfg(unix)]
pub(in crate::child_process) fn cp_watch_pipe_closes(handle: u64, sockets: &CpPipeSockets<'_>) {
    for &fd in &sockets.readable {
        cp_watch_pipe_close(handle, || sockets.slot(fd));
    }
}

/// exec/execFile: give the child's stdout and stderr sockets the call's
/// encoding, also when the program did not start.
#[cfg(unix)]
pub(in crate::child_process) fn cp_set_output_encoding(cp: f64, encoding: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    for stream in [&b"stdout"[..], b"stderr"] {
        let encoding = scope.root_nanbox_f64(cp_box_string(encoding));
        let socket = cp_get_field(cp.get_nanbox_f64(), stream);
        cp_call_socket(socket, "setEncoding", &[encoding.get_nanbox_f64()]);
    }
}

/// exec/execFile: collect what the stdout/stderr sockets read for the callback
/// (`maxBuffer` kills the child).
#[cfg(unix)]
pub(in crate::child_process) fn cp_watch_exec_output(handle: u64, sockets: &CpPipeSockets<'_>) {
    for &fd in &sockets.readable {
        let listener =
            js_closure_alloc(crate::fn_info!(cp_exec_socket_data, 1; with_declared(1)), 2);
        crate::closure::closure_set_capture_word(listener, 0, handle as i64);
        crate::closure::closure_set_capture_word(listener, 1, fd as i64);
        cp_listen(sockets.slot(fd), "data", cp_box_ptr(listener as *const u8));
    }
}

#[cfg(any(unix, windows))]
fn cp_listen(socket: f64, event: &str, listener: f64) {
    // The event name allocates: the socket and the listener are rooted across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(socket);
    let listener = scope.root_nanbox_f64(listener);
    let event = cp_box_string(event);
    let args = [event, listener.get_nanbox_f64()];
    cp_call_socket(socket.get_nanbox_f64(), "on", &args);
}

#[cfg(any(unix, windows))]
fn cp_call_socket(socket: f64, method: &str, args: &[f64]) {
    // SAFETY: `socket` is a live net.Socket and `method` one of its methods.
    unsafe {
        crate::object::js_native_call_method(
            socket,
            method.as_ptr() as *const i8,
            method.len(),
            args.as_ptr(),
            args.len(),
        );
    }
}

#[cfg(any(unix, windows))]
extern "C" fn cp_pipe_socket_closed(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let handle = js_closure_get_capture_ptr(closure, 0) as u64;
    cp_count_close(handle);
    cp_undefined()
}

#[cfg(unix)]
extern "C" fn cp_exec_socket_data(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let handle = js_closure_get_capture_ptr(closure, 0) as u64;
    let fd = js_closure_get_capture_ptr(closure, 1) as usize;
    cp_exec_collect(handle, fd == 2, chunk);
    cp_undefined()
}

/// One of the ChildProcess's closes (exit, a readable pipe socket, the IPC
/// channel) happened: bump `_closesGot`. On unix the close that completes the
/// count after `exit` runs the terminal step right here, as Node's
/// `maybeClose` emits `'close'` inside that socket's `'close'` (before the
/// program's own listeners on it) or right after `'exit'`. Otherwise the pump
/// emits `'close'`.
pub(in crate::child_process) fn cp_count_close(handle: u64) {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut finish: Option<CpCloseItem> = None;
    let counted = cp_live_lock()
        .as_mut()
        .and_then(|map| map.get_mut(&handle))
        .map(|lc| {
            lc.closes_got += 1;
            #[cfg(unix)]
            if lc.exit_emitted
                && !lc.closed
                && lc.closes_got >= lc.closes_needed
                && crate::agent::owns(lc.owner)
            {
                lc.closed = true;
                let (code, signal) = lc.exited.unwrap_or((None, None));
                finish = Some(CpCloseItem {
                    handle,
                    code,
                    signal,
                    pid: lc.pid,
                    abort_signal_bits: std::mem::take(&mut lc.abort_signal_bits),
                    abort_listener_bits: std::mem::take(&mut lc.abort_listener_bits),
                    exec: lc.exec.take(),
                    process_ids: lc.process_ids,
                    pipe_ids: lc.pipe_ids,
                    refed: lc.refed,
                    close: true,
                });
            }
            (lc.cp_bits, lc.closes_got)
        });
    if let Some((cp_bits, got)) = counted {
        // The field key allocates and the terminal step runs the program.
        let _held = finish.as_ref().map(CpCloseItem::held);
        cp_set_field(f64::from_bits(cp_bits), b"_closesGot", got as f64);
        match finish {
            Some(item) => cp_finish_close(item),
            None => crate::event_pump::js_notify_main_thread(),
        }
    }
}

/// A spawn that failed once its pipes existed (ENOENT, EACCES…): Node still
/// wraps every pipe slot in a socket (`createSocket(handle, i > 0)`) and the
/// ChildProcess waits for its exit (the error) and each readable socket's
/// `'close'` before its own `'close'`. The child ends never reached a child,
/// so each readable socket reads EOF and closes. A failed `fork` also waits
/// for its IPC channel, which closes in the check phase after the error.
/// There is no live child: the closes are counted on the ChildProcess.
#[cfg(unix)]
pub(in crate::child_process) fn cp_attach_failed_pipe_sockets(
    cp: f64,
    kinds: &[CpStdio],
    parents: Vec<(usize, std::os::fd::OwnedFd)>,
    ipc: bool,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let sockets = cp_attach_pipe_sockets(&scope, cp.get_nanbox_f64(), kinds, parents);
    let needed = 1 + sockets.readable.len() + ipc as usize;
    cp_set_field(cp.get_nanbox_f64(), b"_closesNeeded", needed as f64);
    cp_set_field(cp.get_nanbox_f64(), b"_closesGot", 0.0);
    for &fd in &sockets.readable {
        let listener = js_closure_alloc(
            crate::fn_info!(cp_failed_socket_closed, 0; with_declared(0)),
            1,
        );
        crate::closure::js_closure_set_capture_ptr(
            listener,
            0,
            cp.get_nanbox_f64().to_bits() as i64,
        );
        cp_listen(sockets.slot(fd), "close", cp_box_ptr(listener as *const u8));
    }
    if ipc {
        let closed = js_closure_alloc(
            crate::fn_info!(cp_failed_socket_closed, 0; with_declared(0)),
            1,
        );
        crate::closure::js_closure_set_capture_ptr(closed, 0, cp.get_nanbox_f64().to_bits() as i64);
        crate::timer::schedule_native_immediate(closed as i64, &[], "PIPEWRAP");
    }
}

#[cfg(unix)]
extern "C" fn cp_failed_socket_closed(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let cp = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    cp_failed_count_close(cp);
    cp_undefined()
}

/// One close of a failed spawn (its exit, a readable pipe socket, the IPC
/// channel): Node's `maybeClose`, so `'close'` follows the last one at once.
#[cfg(unix)]
pub(in crate::child_process) fn cp_failed_count_close(cp: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let number = |key: &[u8]| {
        let value = cp_get_field(cp.get_nanbox_f64(), key);
        if JSValue::from_bits(value.to_bits()).is_number() {
            value
        } else {
            0.0
        }
    };
    let got = number(b"_closesGot") + 1.0;
    cp_set_field(cp.get_nanbox_f64(), b"_closesGot", got);
    if got == number(b"_closesNeeded") {
        let code = cp_get_field(cp.get_nanbox_f64(), b"exitCode");
        // Reached from a pipe socket's `close` inside the pump's socket
        // settle: a throwing listener must not unwind the pump.
        cp_loop_turn(|| {
            cp_emit(cp.get_nanbox_f64(), "close", &[code, TAG_NULL_F64]);
        });
    }
}
