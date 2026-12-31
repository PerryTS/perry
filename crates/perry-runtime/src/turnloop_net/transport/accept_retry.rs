//! A listener after an accept that failed. The failure belongs to one
//! connection, or to this process for a moment (no descriptors, no memory), so
//! the listener goes on accepting, as libuv's does. The binding is not told: it
//! closes a server on an error.

use super::*;

/// The wait before the next accept when the last one failed for want of a
/// resource: at once, it would fail again and keep the thread busy.
const RESOURCE_DELAY_MS: u64 = 100;

/// Connections one shortage drops before the loop turns.
#[cfg(unix)]
const SHED_LIMIT: usize = 128;

#[cfg(unix)]
crate::perry_thread_local! {
    // Each loop owns its spare descriptor through teardown, like libuv's emfile_fd.
    static RESERVE: std::cell::Cell<Option<std::fs::File>> = const { std::cell::Cell::new(None) };
}

/// Open the spare descriptor. Called when a listener starts.
#[cfg(unix)]
pub(in crate::turnloop_net) fn reserve_descriptor() {
    RESERVE.with(|slot| {
        slot.set(
            slot.take()
                .or_else(|| std::fs::File::open("/dev/null").ok()),
        );
    });
}

#[cfg(unix)]
pub(super) fn release_descriptor() {
    RESERVE.with(|slot| slot.set(None));
}

/// Out of descriptors: accept the waiting connections on the spare one and
/// close them, so that their clients learn it and the listener is not ready. `false`
/// when there was no spare one, or it is lost to another thread.
#[cfg(unix)]
fn shed_waiting(listener: std::os::fd::RawFd) -> bool {
    if RESERVE.with(std::cell::Cell::take).is_none() {
        return false;
    }
    for _ in 0..SHED_LIMIT {
        // SAFETY: the driver owns this live nonblocking listener, and accept
        // permits null address outputs.
        let client = unsafe { libc::accept(listener, std::ptr::null_mut(), std::ptr::null_mut()) };
        if client >= 0 {
            // SAFETY: accept returned a fresh descriptor nobody else holds.
            unsafe { libc::close(client) };
        } else if std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            break;
        }
    }
    let replacement = std::fs::File::open("/dev/null").ok();
    let restored = replacement.is_some();
    RESERVE.with(|slot| slot.set(replacement));
    restored
}

/// Whether the cluster primary closed the channel that brings connections.
#[cfg(unix)]
fn channel_ended(channel: std::os::fd::RawFd) -> bool {
    let mut byte = 0u8;
    // SAFETY: the driver owns this live channel; one writable byte is given.
    let read = unsafe {
        libc::recv(
            channel,
            (&raw mut byte).cast(),
            1,
            libc::MSG_PEEK | libc::MSG_DONTWAIT,
        )
    };
    read == 0
        || read < 0
            && !matches!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::EAGAIN | libc::EINTR | libc::EMFILE | libc::ENFILE)
            )
}

#[cfg(unix)]
fn descriptor(handle: Handle) -> Option<std::os::fd::RawFd> {
    with_driver(|driver| match driver.raw_transport(handle) {
        Ok(turnloop::RawTransport::Fd(fd)) => Some(fd),
        _ => None,
    })
    .flatten()
}

/// Whether the connection is what failed, so that the next one can be accepted
/// at once.
fn connection_lost(code: &str) -> bool {
    matches!(
        code,
        "ECONNABORTED"
            | "ECONNRESET"
            | "EHOSTUNREACH"
            | "EINVAL"
            | "ENETDOWN"
            | "ENETUNREACH"
            | "ENOPROTOOPT"
            | "ENOTCONN"
            | "ENOTSUP"
            | "EPERM"
            | "EPIPE"
            | "EPROTO"
            | "ETIMEDOUT"
    )
}

enum Next {
    Now,
    Later,
    /// Nothing more can arrive.
    #[cfg(unix)]
    Never,
}

fn after_failure(handle: Handle, channel: bool, code: &str) -> Next {
    #[cfg(unix)]
    {
        let fd = descriptor(handle);
        if channel {
            if fd.is_none_or(channel_ended) {
                return Next::Never;
            }
        } else if matches!(code, "EMFILE" | "ENFILE") && fd.is_some_and(shed_waiting) {
            return Next::Now;
        }
    }
    #[cfg(not(unix))]
    let _ = (handle, channel);
    if connection_lost(code) {
        Next::Now
    } else {
        Next::Later
    }
}

/// An accept of the listener on `link` failed with `error`.
///
/// # Safety
/// A ref held for this completion keeps `link`'s cell alive.
pub(super) unsafe fn accept_failed(
    link: OwnerLink,
    handle: Option<Handle>,
    error: NodeError,
    terminal: bool,
) {
    let Some(c) = current(link, handle) else {
        return;
    };
    let Some(entry) = c.entry.as_mut().filter(|_| terminal) else {
        return; // Still accepting.
    };
    entry.accept_op = None;
    if entry.closing {
        return;
    }
    match after_failure(entry.handle, entry.channel, error.code) {
        Next::Now => resume(c, link),
        Next::Later => wait(c, link, error),
        #[cfg(unix)]
        Next::Never => report_error(c.route, link, &[], 0, error, true),
    }
}

/// Accept again, unless the listener closed; when that is refused, later.
///
/// # Safety
/// As [`accept_failed`]; `c` is `link`'s open core.
pub(super) unsafe fn resume(c: &mut TransportCore, link: OwnerLink) {
    if c.entry.as_ref().is_none_or(|entry| entry.closing) {
        return;
    }
    if let Err(error) = accept_start(c, link) {
        wait(c, link, error);
    }
}

unsafe fn wait(c: &mut TransportCore, link: OwnerLink, error: NodeError) {
    if deadline_arm(c, link, RESOURCE_DELAY_MS).is_err() {
        report_error(c.route, link, &[], 0, error, true);
    }
}

/// [`accept_failed`] of a listener with an id.
pub(in crate::turnloop_net) fn accept_failed_id(
    id: i64,
    subsystem: u8,
    error: NodeError,
    terminal: bool,
) {
    let handle = NET.with(|net| {
        let mut net = net.borrow_mut();
        let entry = net.entries.get_mut(&id).filter(|_| terminal)?;
        entry.accept_op = None;
        (!entry.closing).then_some(entry.handle)
    });
    let Some(handle) = handle else {
        return;
    };
    match after_failure(handle, false, error.code) {
        Next::Now => resume_id(id, subsystem),
        Next::Later => wait_id(id, subsystem, error),
        #[cfg(unix)]
        Next::Never => wait_id(id, subsystem, error),
    }
}

/// Whether `id` is a listener's, whose only deadline is the one of `wait_id`.
pub(in crate::turnloop_net) fn is_listener(id: i64) -> bool {
    NET.with(|net| net.borrow().entries.get(&id).is_some_and(|e| e.listener))
}

pub(in crate::turnloop_net) fn resume_id(id: i64, subsystem: u8) {
    let closing = NET.with(|net| net.borrow().entries.get(&id).is_none_or(|e| e.closing));
    if closing {
        return;
    }
    if let Err(error) = super::super::accept_start(id) {
        wait_id(id, subsystem, error);
    }
}

fn wait_id(id: i64, subsystem: u8, error: NodeError) {
    if timer_arm(id, subsystem, RESOURCE_DELAY_MS).is_err() {
        sink::emit(subsystem, NetCompletion::error(id, 0, 0, error, true));
    }
}
