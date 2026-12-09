//! Coalesced native turns for file-backed Readable reads.

use super::*;

/// A read runs after the caller has attached its chained listeners. Coalesce
/// repeated requests until the queued native FS callback takes its turn.
pub(super) fn schedule_read_stream_turn(id: usize) {
    let should_schedule = STREAM_REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let Some(state) = registry.get_mut(&id) else {
            return false;
        };
        if state.turn_pending || state.closed || state.destroyed {
            return false;
        }
        state.turn_pending = true;
        true
    });
    if should_schedule {
        let closure = js_closure_alloc(
            crate::fn_info!(read_stream_turn_impl, 0; with_declared(0)),
            1,
        );
        crate::closure::closure_set_capture_word(closure, 0, id as i64);
        let _ = crate::timer::schedule_native_turn(closure as i64, "FSREQCALLBACK");
    }
}

pub(super) extern "C" fn read_stream_turn_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = stream_id_of(closure);
    // A pipe, socket or terminal: the read waits on the blocking pool and its
    // outcome comes back as a completion of this thread's loop, so timers,
    // promises and other I/O keep running meanwhile. The turn stays pending
    // until then (one read in flight per stream).
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    if let Some((fd, amount)) = stream_fd_read_request(id) {
        let submitted = crate::turnloop_pool::submit_long(
            move || read_owned_fd(fd, amount),
            move |delivery| {
                end_read_turn(id);
                match delivery {
                    crate::turnloop_pool::Delivery::Done(result) => {
                        deliver_read_outcome(id, finish_stream_fd_read(id, result));
                    }
                    crate::turnloop_pool::Delivery::Failed(_) => {
                        deliver_read_outcome(
                            id,
                            Err(FsReadFailure::read(std::io::Error::from(
                                std::io::ErrorKind::Other,
                            ))),
                        );
                    }
                    crate::turnloop_pool::Delivery::Cancelled => {}
                }
            },
        );
        if submitted.is_ok() {
            return undefined_value();
        }
    }
    end_read_turn(id);
    read_stream_deliver_impl(closure, _this);
    undefined_value()
}

fn end_read_turn(id: usize) {
    STREAM_REGISTRY.with(|registry| {
        if let Some(state) = registry.borrow_mut().get_mut(&id) {
            state.turn_pending = false;
        }
    });
}
