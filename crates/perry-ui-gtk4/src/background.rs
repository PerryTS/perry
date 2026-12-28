//! The crate's background async driver — one parked thread, no tokio.
//!
//! The tray handshake and MPRIS updates use `block_on`. zruntime drives the
//! D-Bus connections independently. Tray refreshes must work before GTK's
//! main loop starts, so `spawn_detached` runs them on a dedicated thread.

#![cfg(target_os = "linux")]

use async_executor::Executor;
use std::future::Future;
use std::sync::OnceLock;

/// The shared executor, and the thread that ticks it.
///
/// `None` means the driver thread could not be started; callers degrade
/// to "the update does not happen" rather than failing the JS call, the
/// same way the old code degraded when `Runtime` construction failed.
fn executor() -> Option<&'static Executor<'static>> {
    // `Executor::new` is `const`, so this needs no allocation and no
    // `OnceLock` of its own — only the thread has to be started once.
    static EXECUTOR: Executor<'static> = Executor::new();
    static STARTED: OnceLock<bool> = OnceLock::new();

    let started = *STARTED.get_or_init(|| {
        match std::thread::Builder::new()
            .name("perry-ui-async".into())
            .spawn(|| {
                // Runs until the process exits. `pending()` never
                // resolves, so `run` keeps polling whatever has been
                // spawned and parks when there is nothing to do.
                futures_lite::future::block_on(EXECUTOR.run(futures_lite::future::pending::<()>()));
            }) {
            Ok(_) => true,
            Err(e) => {
                eprintln!(
                    "[perry] warning: could not start the perry-ui-async thread: {e} \
                     — tray icon updates and MPRIS shutdown will not be delivered"
                );
                false
            }
        }
    });
    started.then_some(&EXECUTOR)
}

/// Run `future` in the background and forget about it.
///
/// The replacement for `tokio::runtime::Runtime::spawn`. Safe to call
/// from any thread, including the GTK main thread; it never blocks.
pub(crate) fn spawn_detached(future: impl Future<Output = ()> + Send + 'static) {
    let Some(executor) = executor() else {
        return;
    };
    executor.spawn(future).detach();
}

/// Run `future` to completion on the calling thread.
///
pub(crate) fn block_on<T>(future: impl Future<Output = T>) -> T {
    futures_lite::future::block_on(future)
}
