//! A failed spawn has no live reactor entry. On unix its pipe slots are
//! sockets whose child ends never reached a child, so they read EOF and close
//! by themselves, and `'close'` is counted on the ChildProcess
//! (`reactor::cp_attach_failed_pipe_sockets`). Elsewhere the empty streams are
//! finished after the child error and before child close.
use super::*;

/// Node's `onexit` for a spawn that failed: destroy stdin, emit the error,
/// then count the exit toward `'close'` (unix), or schedule close only after
/// delivering the error (elsewhere: a close timer armed at spawn time can
/// already be overdue before the error's setImmediate callback runs).
pub(super) extern "C" fn emit_error_then_close(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    throw_if_unhandled(error_then_close(closure, this, false));
    cp_undefined()
}

/// The same for `exec` and `execFile`, which listen for `'error'` themselves
/// in Node: it is never unhandled, and `'close'` always follows.
pub(super) extern "C" fn emit_exec_error_then_close(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    error_then_close(closure, this, true);
    cp_undefined()
}

fn error_then_close(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    heard: bool,
) -> Option<f64> {
    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let cp = scope.root_nanbox_f64(cp_this(this, closure));
        #[cfg(unix)]
        reactor::cp_destroy_pipe(cp.get_nanbox_f64(), b"stdin");
        let unhandled = emit_spawn_error(cp.get_nanbox_f64()).filter(|_| !heard);
        // An unhandled error ends the process in Node before `close` fires.
        #[cfg(unix)]
        if unhandled.is_none() {
            reactor::cp_failed_count_close(cp.get_nanbox_f64());
        }
        #[cfg(not(unix))]
        if unhandled.is_none() {
            let close = crate::closure::js_closure_alloc(
                crate::fn_info!(reactor::cp_emit_spawn_close, 0),
                1,
            );
            crate::closure::js_closure_set_capture_ptr(
                close,
                0,
                cp.get_nanbox_f64().to_bits() as i64,
            );
            crate::timer::schedule_native_timeout(close as i64, 1.0, "PIPEWRAP");
        }
        unhandled
    }
}

/// Emit the deferred spawn/fork failure `error` on the ChildProcess `cp`.
///
/// Returns the error when no `error` listener took it (#10730). Node's
/// EventEmitter throws an `error` event nobody listens for, so a failed
/// `spawn("/no/such/file")` without a handler dies with `Unhandled 'error'
/// event`.
pub(super) fn emit_spawn_error(cp: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let err = scope.root_nanbox_f64(cp_get_field(cp.get_nanbox_f64(), b"__cpError"));
    if JSValue::from_bits(err.get_nanbox_f64().to_bits()).is_undefined() {
        return None;
    }
    let handled = cp_emit(cp.get_nanbox_f64(), "error", &[err.get_nanbox_f64()]);
    cp_set_field(cp.get_nanbox_f64(), b"signalCode", TAG_NULL_F64);
    (!handled).then(|| err.get_nanbox_f64())
}

/// Throw `unhandled` as an uncaught exception. Called only once every handle
/// scope in the emitting frame has dropped, so the throw skips no cleanup.
pub(super) fn throw_if_unhandled(unhandled: Option<f64>) {
    if let Some(err) = unhandled {
        crate::exception::throw_open(err);
    }
}

#[cfg(not(unix))]
pub(super) fn finish_outputs(cp: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let stdio = scope.root_nanbox_f64(cp_get_field(cp.get_nanbox_f64(), b"stdio"));
    let count = cp_array_ptr(stdio.get_nanbox_f64())
        .map(|array| crate::array::js_array_length(array))
        .unwrap_or(0);
    // fd 0 is writable stdin; every other pipe built by spawn is readable.
    // Ignored/inherited fds are null and must not receive synthetic events.
    for fd in 1..count {
        let Some(array) = cp_array_ptr(stdio.get_nanbox_f64()) else {
            break;
        };
        let stream = crate::array::js_array_get_f64(array, fd);
        finish_output(stream);
    }
}

#[cfg(not(unix))]
fn finish_output(stream: f64) {
    if cp_object_ptr(stream).is_none() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    if cp_get_field(stream.get_nanbox_f64(), b"closed").to_bits() == TAG_TRUE_F64.to_bits() {
        return;
    }
    cp_readable_end(stream.get_nanbox_f64());
    cp_set_field(stream.get_nanbox_f64(), b"destroyed", TAG_TRUE_F64);
    cp_set_field(stream.get_nanbox_f64(), b"closed", TAG_TRUE_F64);
    cp_emit(stream.get_nanbox_f64(), "close", &[]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(unix))]
    #[test]
    fn failed_output_retains_end_and_closed_state() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(cp_build_readable());
        for _ in 0..2 {
            finish_output(stream.get_nanbox_f64());
            assert_eq!(
                cp_get_field(stream.get_nanbox_f64(), b"readable").to_bits(),
                TAG_FALSE_F64.to_bits()
            );
            for key in [b"readableEnded".as_slice(), b"destroyed", b"closed"] {
                assert_eq!(
                    cp_get_field(stream.get_nanbox_f64(), key).to_bits(),
                    TAG_TRUE_F64.to_bits()
                );
            }
        }
    }

    extern "C" fn swallow_error(
        _closure: *const ClosureHeader,
        _this: crate::closure::JsThis,
        _err: f64,
    ) -> f64 {
        cp_undefined()
    }

    /// A failed-spawn ChildProcess stand-in: just the fields the emit reads.
    fn failed_child<'s>(scope: &'s crate::gc::RuntimeHandleScope) -> crate::gc::RuntimeHandle<'s> {
        let cp = scope.root_nanbox_f64(cp_box_ptr(crate::object::js_object_alloc(0, 4).cast()));
        let err = cp_make_error(
            "spawn /missing ENOENT",
            &[("code", CpErrField::Str("ENOENT"))],
        );
        cp_set_field(cp.get_nanbox_f64(), b"__cpError", err);
        cp
    }

    /// #10730: with no `error` listener the error comes back to be thrown.
    /// Before the fix the emit reported nothing, so the error was dropped.
    #[test]
    fn spawn_error_without_listener_is_unhandled() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let cp = failed_child(&scope);
        let err = cp_get_field(cp.get_nanbox_f64(), b"__cpError");
        let unhandled = emit_spawn_error(cp.get_nanbox_f64())
            .expect("an error event nobody listens for must be thrown");
        assert_eq!(
            unhandled.to_bits(),
            err.to_bits(),
            "Node rethrows the same object"
        );
    }

    #[test]
    fn spawn_error_with_listener_is_handled() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let cp = failed_child(&scope);
        let listener = crate::closure::js_closure_alloc(crate::fn_info!(swallow_error, 1), 0);
        super::super::emitter::cp_register(
            cp.get_nanbox_f64(),
            cp_box_string("error"),
            cp_box_ptr(listener.cast()),
        );
        assert!(emit_spawn_error(cp.get_nanbox_f64()).is_none());
    }

    #[cfg(not(unix))]
    #[test]
    fn absent_failed_output_is_ignored() {
        finish_output(TAG_NULL_F64);
        finish_output(cp_undefined());
    }
}
