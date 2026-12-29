//! `fs.fsync`, `fs.fdatasync`, `FileHandle.sync` and `FileHandle.datasync`:
//! the wait for the disk is a job of the blocking pool, so timers, promises and
//! other I/O keep running meanwhile, as in node.
use super::*;
use crate::turnloop_pool::Delivery;

/// Syncs the file of `fd` on the pool, then calls `settle` on this thread with
/// `target` and the error, if there was one, in the async context of this call.
///
/// The job has a duplicate of the descriptor, so a close in the meantime is
/// harmless. A descriptor without a file has nothing to sync, as in
/// [`fsync_result`].
pub(super) fn request_sync(
    fd: i32,
    data_only: bool,
    target: f64,
    settle: impl FnOnce(f64, Option<f64>) + 'static,
) {
    let duplicate = FD_REGISTRY.with(|r| {
        let reg = r.borrow();
        reg.get(&fd)
            .and_then(FdEntry::os_file)
            .map(fs::File::try_clone)
    });
    let file = match duplicate {
        Some(Ok(file)) => file,
        // No descriptor is left for a duplicate, or no file is behind this one.
        Some(Err(_)) | None => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let target = scope.root_nanbox_f64(target);
            let result = unsafe {
                if data_only {
                    fdatasync_result(fd)
                } else {
                    fsync_result(fd)
                }
            };
            let error = result.err().map(|err| err.value());
            return settle(target.get_nanbox_f64(), error);
        }
    };
    #[cfg(test)]
    let fault = fd_sync_ops::SYNC_FAULT_ERRNO.with(|c| c.take());
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let snapshot = crate::async_hook_slots::async_local_storage_static_snapshot_value();
    crate::turnloop_pool::submit_or_run_inline_rooted(
        vec![target.get_nanbox_f64().to_bits(), snapshot.to_bits()],
        move || {
            #[cfg(test)]
            fd_sync_ops::SYNC_FAULT_ERRNO.with(|c| c.set(fault));
            fd_sync_ops::sync_file(&file, data_only)
        },
        move |delivery, roots| {
            let result = match delivery {
                Delivery::Done(result) => result,
                // Nobody knows whether the disk has the data.
                Delivery::Cancelled | Delivery::Failed(_) => {
                    Err(std::io::Error::from(std::io::ErrorKind::Other))
                }
            };
            let scope = crate::gc::RuntimeHandleScope::new();
            let target = scope.root_nanbox_f64(f64::from_bits(roots[0]));
            let snapshot = crate::value::js_nanbox_get_pointer(f64::from_bits(roots[1]))
                as *const ClosureHeader;
            crate::async_hook_slots::run_with_context_snapshot(snapshot, || {
                let syscall = if data_only { "fdatasync" } else { "fsync" };
                let error = result
                    .err()
                    .map(|err| unsafe { fs_error_no_path(&err, syscall) }.value());
                settle(target.get_nanbox_f64(), error);
                f64::from_bits(crate::value::TAG_UNDEFINED)
            });
        },
    );
}

/// `FileHandle.sync()` and `datasync()`: a pending promise. A `close()` of the
/// handle waits for it.
pub(super) fn filehandle_sync_promise(fd: i32, data_only: bool) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = crate::async_hook_slots::run_provider_completion("FSREQPROMISE", || {
        crate::value::js_nanbox_pointer(crate::promise::js_promise_new() as i64)
    });
    let promise = scope.root_nanbox_f64(promise);
    hold_for_writer(fd);
    request_sync(
        fd,
        data_only,
        promise.get_nanbox_f64(),
        move |promise, error| {
            let promise =
                crate::value::js_nanbox_get_pointer(promise) as *mut crate::promise::Promise;
            match error {
                None => crate::promise::js_promise_resolve(
                    promise,
                    f64::from_bits(crate::value::TAG_UNDEFINED),
                ),
                Some(error) => crate::promise::js_promise_reject(promise, error),
            }
            release_writer(fd);
        },
    );
    promise.get_nanbox_f64()
}
