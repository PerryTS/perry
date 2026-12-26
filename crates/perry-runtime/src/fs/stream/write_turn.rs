//! The `WriteStream` turn state machine — one parked callback-timer turn per
//! stream, deciding open/drain/close from the current state each time it
//! runs (#9493).
//!
//! Split out of `stream.rs` only to keep that file under the repository's
//! 2000-line cap (`scripts/check_file_size.sh`); same subject as before, just
//! its own file (mirrors how `utf8_stream.rs`/`stream_errors.rs`/etc. were
//! already split out of this same file).

use super::*;

/// #9493: park one `WriteStream` turn on the callback-timer queue. At most one
/// is pending per stream; a turn re-schedules while work remains.
///
/// This is the mechanism `fs::deferred` uses for `fs.writeFile`: the timer
/// queue roots the closure; a pending refed callback timer is a live event
/// source, so a program that ends by draining its loop still lands every byte
/// and `'finish'` still fires; and `process.exit()` terminates through
/// `libc::_exit` without ticking the queue, so an exit in the same tick
/// abandons the parked open and writes the way Node abandons its not-yet-run
/// thread-pool requests.
pub(super) fn schedule_write_stream_turn(id: usize) {
    let should_schedule = STREAM_REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let Some(state) = registry.get_mut(&id) else {
            return false;
        };
        if state.turn_pending || state.closed {
            return false;
        }
        state.turn_pending = true;
        true
    });
    if should_schedule {
        let closure = js_closure_alloc(
            crate::fn_info!(write_stream_turn_impl, 0; with_declared(0)),
            1,
        );
        crate::closure::closure_set_capture_word(closure, 0, id as i64);
        let _ = crate::timer::schedule_native_turn(closure as i64, "FSREQCALLBACK");
    }
}

pub(super) extern "C" fn write_stream_turn_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = stream_id_of(closure);
    STREAM_REGISTRY.with(|registry| {
        if let Some(state) = registry.borrow_mut().get_mut(&id) {
            state.turn_pending = false;
        }
    });
    run_write_stream_turn(id);
    undefined_value()
}

/// What a `WriteStream` turn does, decided from the state when it runs. One
/// step per turn, each the analogue of one Node thread-pool request: the open
/// (`_construct` → `fs.open`), then the queued writes ending in `'finish'`,
/// then the close. A step schedules the next when more work remains, so a
/// microtask queued by an `'open'` or `'finish'` listener runs before the
/// first write callback / before `'close'`, as it does in Node.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WriteStreamStep {
    Open,
    Drain,
    Close,
    Idle,
}

fn write_stream_step(id: usize) -> WriteStreamStep {
    STREAM_REGISTRY.with(|registry| {
        let registry = registry.borrow();
        let Some(state) = registry.get(&id) else {
            return WriteStreamStep::Idle;
        };
        if state.kind != StreamKind::Write || state.closed {
            return WriteStreamStep::Idle;
        }
        if state.destroyed {
            return WriteStreamStep::Close;
        }
        if !state.opened && state.error_msg.is_none() && matches!(state.owner, FdOwner::Path) {
            return WriteStreamStep::Open;
        }
        if !state.pending_writes.is_empty() || (state.ended && !state.finished) {
            return WriteStreamStep::Drain;
        }
        if state.finished && state.auto_close {
            return WriteStreamStep::Close;
        }
        WriteStreamStep::Idle
    })
}

fn run_write_stream_turn(id: usize) {
    match write_stream_step(id) {
        WriteStreamStep::Open => write_stream_open_step(id),
        WriteStreamStep::Drain => write_stream_drain_step(id),
        WriteStreamStep::Close => write_stream_close_step(id),
        WriteStreamStep::Idle => {}
    }
}

pub(super) fn schedule_next_write_stream_step(id: usize) {
    if write_stream_step(id) != WriteStreamStep::Idle {
        schedule_write_stream_turn(id);
    }
}

/// The deferred `open(2)`: Node's `_construct` runs `fs.open` on the pool and
/// then emits `'open'` and `'ready'`. The queued writes are performed on a
/// LATER turn — their `fs.write` requests are only dispatched once the open
/// callback has returned.
fn write_stream_open_step(id: usize) {
    let (path, flags, mode, mode_error) = STREAM_REGISTRY.with(|registry| {
        registry
            .borrow()
            .get(&id)
            .map(|state| {
                let (path, flags) = (state.path.clone(), state.flags.clone());
                (path, flags, state.mode, state.mode_error.clone())
            })
            .unwrap_or_default()
    });
    if let Some((code, message)) = mode_error {
        let kind = if code == "ERR_OUT_OF_RANGE" { 2 } else { 1 };
        let error_value = crate::error::CoreError::with_code(&message, code, kind).value();
        write_stream_fail(id, error_value, message);
        return;
    }
    match fs_open_path_str_mode_result(&path, &flags, mode) {
        Ok(fd) => {
            if let Some(((), props)) = with_stream_props_mut(id, |state| {
                state.fd = Some(fd);
                state.opened = true;
                if matches!(state.flags.as_str(), "a" | "a+" | "ax" | "ax+") {
                    state.position = end_position_for_fd(fd);
                }
                Some(())
            }) {
                update_common_props(&props);
            }
            emit_event1(id, "open", fd as f64);
            emit_event0(id, "ready");
            schedule_next_write_stream_step(id);
        }
        Err(err) => {
            let message = err.to_string();
            let error_value = unsafe { build_fs_error_value(&err, "open", &path) };
            write_stream_fail(id, error_value, message);
        }
    }
}

/// The error cascade Node runs when the open fails: every pending write
/// callback and the `end()` callback receive the error, then `'error'` fires,
/// then the stream is destroyed and `'close'` follows on a later turn.
fn write_stream_fail(id: usize, error_value: f64, message: String) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error_handle = scope.root_nanbox_f64(error_value);
    // The value goes into the state first — the registry is a GC root and the
    // callbacks below allocate.
    let result = with_stream_props_mut(id, |state| {
        state.errored = true;
        state.error_msg = Some(message);
        state.error_value = error_handle.get_nanbox_f64();
        state.destroyed = true;
        state.writable_length = 0;
        state.writable_need_drain = false;
        let writes = std::mem::take(&mut state.pending_writes);
        let end_callback = std::mem::replace(&mut state.end_callback, undefined_value());
        Some((writes, end_callback))
    });
    let Some(((writes, end_callback), props)) = result else {
        return;
    };
    let callbacks: Vec<_> = writes
        .iter()
        .map(|write| scope.root_nanbox_f64(write.callback))
        .collect();
    let end_handle = scope.root_nanbox_f64(end_callback);
    update_common_props(&props);
    for callback in &callbacks {
        call_stream_callback1(callback.get_nanbox_f64(), error_handle.get_nanbox_f64());
    }
    call_stream_callback1(end_handle.get_nanbox_f64(), error_handle.get_nanbox_f64());
    emit_event1(id, "error", error_handle.get_nanbox_f64());
    schedule_next_write_stream_step(id);
}

/// The queued writes, in order — Node batches them into one `writev` — then
/// Node's `afterWrite` order: `'drain'` (when a `write()` returned `false`
/// and the stream is not ending) BEFORE the completed writes' callbacks. Once
/// `end()` has been called and nothing is left: the `end()` callback and
/// `'finish'`; with `autoClose`, the close lands on the next turn.
fn write_stream_drain_step(id: usize) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut completed = Vec::new();
    loop {
        let next = STREAM_REGISTRY.with(|registry| {
            let mut registry = registry.borrow_mut();
            let state = registry.get_mut(&id)?;
            if state.destroyed {
                return None;
            }
            state.pending_writes.pop_front()
        });
        let Some(write) = next else {
            break;
        };
        let callback = scope.root_nanbox_f64(write.callback);
        match write_to_stream_fd(id, &write.bytes) {
            Ok(()) => completed.push(callback),
            Err(message) => {
                // The writes that did land complete normally; the failing one
                // gets the error, then the rest of the queue does via the
                // error cascade.
                for done in &completed {
                    call_stream_callback0(done.get_nanbox_f64());
                }
                let error_value = scope.root_nanbox_f64(make_error_value(&message));
                call_stream_callback1(callback.get_nanbox_f64(), error_value.get_nanbox_f64());
                write_stream_fail(id, error_value.get_nanbox_f64(), message);
                return;
            }
        }
    }
    let result = with_stream_props_mut(id, |state| {
        if state.destroyed {
            return None;
        }
        state.writable_length = 0;
        let emit_drain = state.writable_need_drain && !state.ended;
        state.writable_need_drain = false;
        let mut finish = false;
        if state.ended && !state.finished {
            if state.error_msg.is_none() {
                state.finished = true;
                finish = true;
            } else {
                state.destroyed = true;
            }
        }
        Some((emit_drain, finish))
    });
    let Some(((emit_drain, finish), props)) = result else {
        return;
    };
    update_common_props(&props);
    if emit_drain {
        emit_event0(id, "drain");
    }
    for callback in &completed {
        call_stream_callback0(callback.get_nanbox_f64());
    }
    if finish {
        let end_callback = STREAM_REGISTRY.with(|registry| {
            registry
                .borrow_mut()
                .get_mut(&id)
                .map(|state| std::mem::replace(&mut state.end_callback, undefined_value()))
                .unwrap_or_else(undefined_value)
        });
        let scope = crate::gc::RuntimeHandleScope::new();
        let end_callback = scope.root_nanbox_f64(end_callback);
        call_stream_callback0(end_callback.get_nanbox_f64());
        emit_event0(id, "finish");
    }
    schedule_next_write_stream_step(id);
}

fn write_stream_close_step(id: usize) {
    let force = STREAM_REGISTRY.with(|registry| {
        registry
            .borrow()
            .get(&id)
            .map(|state| state.destroyed)
            .unwrap_or(false)
    });
    maybe_close_stream(id, force);
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static CALLS: RefCell<Vec<(usize, bool)>> = const { RefCell::new(Vec::new()) };
    }

    extern "C" fn note_write(
        closure: *const ClosureHeader,
        _this: crate::closure::JsThis,
        error: f64,
    ) -> f64 {
        let index = crate::closure::js_closure_get_capture_f64(closure, 0) as usize;
        CALLS.with(|calls| {
            calls
                .borrow_mut()
                .push((index, error.to_bits() != crate::value::TAG_UNDEFINED))
        });
        undefined_value()
    }

    extern "C" fn ignore_error(
        _closure: *const ClosureHeader,
        _this: crate::closure::JsThis,
        _error: f64,
    ) -> f64 {
        undefined_value()
    }

    /// Queue `count` four-byte writes, each with a callback recording its index.
    fn queue_writes<'a>(
        scope: &'a crate::gc::RuntimeHandleScope,
        path: &Path,
        count: usize,
    ) -> crate::gc::RuntimeHandle<'a> {
        crate::gc::gc_init();
        crate::object::static_shapes::js_shape_run_static_seed();
        let path = scope.root_nanbox_f64(string_value(path.to_str().unwrap().as_bytes()));
        let stream = scope.root_nanbox_f64(js_fs_create_write_stream(
            path.get_nanbox_f64(),
            undefined_value(),
        ));
        for index in 0..count {
            let chunk = scope.root_nanbox_f64(string_value(format!("{index:04}").as_bytes()));
            let callback =
                scope.root_raw_mut_ptr(js_closure_alloc(crate::fn_info!(note_write, 1), 1));
            callback.with_mut_ptr(|callback| {
                crate::closure::js_closure_set_capture_f64(callback, 0, index as f64)
            });
            let callback = callback.with_mut_ptr(|callback: *mut ClosureHeader| {
                crate::value::js_nanbox_pointer(callback as i64)
            });
            call_js_method2(
                stream.get_nanbox_f64(),
                b"write",
                chunk.get_nanbox_f64(),
                callback,
            );
        }
        stream
    }

    fn drain_turns() {
        for _ in 0..8 {
            crate::promise::js_promise_run_microtasks();
            crate::timer::js_callback_timer_tick();
        }
    }

    fn expected_file(count: usize) -> String {
        (0..count).map(|index| format!("{index:04}")).collect()
    }

    fn queued_callbacks() -> Vec<u64> {
        STREAM_REGISTRY.with(|registry| {
            registry
                .borrow()
                .values()
                .flat_map(|state| state.pending_writes.iter().map(|w| w.callback.to_bits()))
                .collect()
        })
    }

    #[test]
    fn a_long_queue_survives_a_collection_and_drains_in_order() {
        // Force a moving minor whose only roots are the registered scanners.
        let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _evacuate = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
        crate::gc::register_runtime_handle_root_scanner_for_tests();
        for scanner in [
            crate::object::shapes::scan_shape_table_rekey_mut,
            crate::object::scan_shape_cache_roots_mut,
            crate::object::scan_native_callable_export_roots_mut,
            crate::timer::scan_timer_roots_mut,
        ] {
            crate::gc::gc_register_mutable_root_scanner(scanner);
        }
        const COUNT: usize = 2000;
        let path = std::env::temp_dir().join(format!("perry-write-queue-{}", std::process::id()));
        let scope = crate::gc::RuntimeHandleScope::new();
        let _stream = queue_writes(&scope, &path, COUNT);

        let before = queued_callbacks();
        crate::gc::gc_collect_minor();
        let after = queued_callbacks();
        assert_eq!(after.len(), COUNT);
        assert!(
            before.iter().zip(&after).all(|(a, b)| a != b),
            "the collection must have moved, and rewritten, every queued callback"
        );

        drain_turns();
        CALLS.with(|calls| {
            assert!(calls
                .borrow()
                .iter()
                .copied()
                .eq((0..COUNT).map(|index| (index, false))))
        });
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            expected_file(COUNT)
        );
        std::fs::remove_file(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_write_failing_mid_queue_errors_itself_and_the_rest_in_order() {
        let _lock = crate::gc::global_side_table_test_lock();
        let path = std::env::temp_dir().join(format!("perry-write-fail-{}", std::process::id()));
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = queue_writes(&scope, &path, 6);
        // Without a listener the stream's 'error' is an uncaught exception.
        let event = scope.root_nanbox_f64(string_value(b"error"));
        let listener =
            scope.root_raw_mut_ptr(js_closure_alloc(crate::fn_info!(ignore_error, 1), 0));
        let listener = listener.with_mut_ptr(|listener: *mut ClosureHeader| {
            crate::value::js_nanbox_pointer(listener as i64)
        });
        call_js_method2(
            stream.get_nanbox_f64(),
            b"on",
            event.get_nanbox_f64(),
            listener,
        );
        // Two whole chunks fit; the third write fails with EFBIG. Each test has
        // its own process, so the limit reaches nothing else.
        let limit = libc::rlimit {
            rlim_cur: 10,
            rlim_max: libc::RLIM_INFINITY,
        };
        // SAFETY: plain libc calls with a valid, fully initialized limit.
        unsafe {
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
        }

        drain_turns();
        CALLS.with(|calls| {
            assert_eq!(
                calls.borrow().as_slice(),
                [
                    (0, false),
                    (1, false),
                    (2, true),
                    (3, true),
                    (4, true),
                    (5, true)
                ]
            )
        });
        assert!(queued_callbacks().is_empty());
        std::fs::remove_file(path).unwrap();
    }
}
