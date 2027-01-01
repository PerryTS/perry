//! The per-socket write queue: which caller writes go to the driver now, and
//! which wait in the socket's [`Backlog`] (perry#11106).
//!
//! A socket has at most [`MAX_INFLIGHT_WRITES`] driver write operations
//! outstanding. Anything written while that many are in flight, or while the
//! connect has not completed, is appended to the backlog; each write
//! completion then submits the whole backlog as ONE buffer. The caller still
//! sees one `Wrote` completion per `write()` it made, in order, with its own
//! length and token — the coalescing is invisible above this module except in
//! how many operations it costs the loop.

use super::*;
use std::borrow::Cow;

/// Caller writes the driver refused while a backlog was being flushed. Built
/// under the `NET` borrow and reported once it has been released, because the
/// sink re-enters this module.
pub(super) struct FlushFailure {
    error: NodeError,
    users: Vec<u64>,
}

/// Bytes accepted from the caller and not yet reported written: submitted to
/// the driver plus still waiting in the backlog. Node's `writableLength`.
pub(super) fn total_queued(net: &NetState, id: i64) -> usize {
    net.entries.get(&id).map_or(0, |e| e.queued)
        + net.backlogs.get(&id).map_or(0, |b| b.bytes.len())
}

fn invalid(syscall: &'static str) -> NodeError {
    map_error(Error::new(ErrorKind::InvalidInput), syscall)
}

/// Submit `bytes` as one driver write. The caller records the
/// [`PendingWrite`]s it covers.
pub(super) fn submit_bytes(
    driver: &mut turnloop::Loop,
    name: Name,
    entry: &mut Entry,
    bytes: Vec<u8>,
) -> Result<(), Error> {
    let len = bytes.len();
    driver.write(entry.handle, WriteBuf::Owned(bytes), name.token(OP_WRITE))?;
    census::note_submit(OP_WRITE);
    entry.queued += len;
    entry.inflight += 1;
    Ok(())
}

/// How [`submit_bytes_eager`] placed a buffer.
pub(super) enum Eager {
    /// The kernel took it whole; no driver write was submitted (libuv's
    /// `uv_try_write` with no write request). The caller posts the completion.
    Whole,
    /// The kernel took this prefix; the rest is one driver write.
    Part(usize),
}

/// [`submit_bytes`] after libuv's `uv_try_write`: when no driver write is
/// ahead of `bytes`, the kernel takes what it can right now and only the
/// remainder goes to the driver. This is what makes a Node write synchronous:
/// `writableLength` drops at once, and a completion that flushes the backlog
/// decides `'drain'` on what is left (perry#9493).
pub(super) fn submit_bytes_eager(
    driver: &mut turnloop::Loop,
    name: Name,
    entry: &mut Entry,
    bytes: Bytes<'_>,
) -> Result<Eager, Error> {
    if entry.inflight != 0 {
        submit_bytes(driver, name, entry, bytes.into_rest(0))?;
        return Ok(Eager::Part(0));
    }
    let sent = match bytes.head {
        [] => try_send(driver, entry.handle, &bytes.body),
        head => try_send_two(driver, entry.handle, head, &bytes.body),
    };
    if sent == bytes.len() {
        return Ok(Eager::Whole);
    }
    submit_bytes(driver, name, entry, bytes.into_rest(sent))?;
    Ok(Eager::Part(sent))
}

/// The bytes of one write: `head`, then `body`. They are copied only when they
/// have to outlive the call: what the kernel does not take at once.
pub(super) struct Bytes<'a> {
    pub(super) head: &'a [u8],
    pub(super) body: Cow<'a, [u8]>,
}

impl Bytes<'_> {
    pub(super) fn len(&self) -> usize {
        self.head.len() + self.body.len()
    }

    /// All but the first `sent` bytes, as one buffer.
    pub(super) fn into_rest(self, sent: usize) -> Vec<u8> {
        let head = self.head.get(sent..).unwrap_or_default();
        let from = sent.saturating_sub(self.head.len());
        if !head.is_empty() {
            return [head, &self.body].concat();
        }
        match self.body {
            Cow::Borrowed(body) => body[from..].to_vec(),
            Cow::Owned(mut body) => {
                body.drain(..from);
                body
            }
        }
    }
}

/// [`submit_bytes`] of the id route after a try at once, so that a `close()`
/// before the loop's next poll does not take the bytes back. A driver write is
/// submitted in every case: its completion, of nothing when the kernel took all,
/// reports the caller's writes. Returns whether the kernel took all.
fn submit_bytes_now(
    driver: &mut turnloop::Loop,
    name: Name,
    entry: &mut Entry,
    mut bytes: Vec<u8>,
) -> Result<bool, Error> {
    let sent = if entry.all_sent() {
        try_send(driver, entry.handle, &bytes)
    } else {
        0
    };
    bytes.drain(..sent);
    let all = bytes.is_empty();
    submit_bytes(driver, name, entry, bytes)?;
    entry.queued += sent;
    Ok(all)
}

/// The writes that wait behind one the kernel already took go out before the
/// socket closes: only that one's completion holds them.
pub(super) fn send_before_close(driver: &turnloop::Loop, entry: &Entry, backlog: &Backlog) {
    if !entry.connecting && entry.all_sent() {
        try_send(driver, entry.handle, &backlog.bytes);
    }
}

/// A failed write or shutdown whose report waits for what the peer sent before
/// the connection broke: the report destroys the socket, and with it those bytes.
pub(super) struct FailedWrite {
    pub(super) users: Vec<u64>,
    pub(super) error: NodeError,
}

/// Hold a failed operation's report back while its socket has something unread.
/// Returns the callers to report it to when there is nothing to wait for.
pub(super) fn hold_failure(
    driver: &turnloop::Loop,
    entry: &mut Entry,
    op_class: u64,
    users: Vec<u64>,
    error: NodeError,
) -> Option<Vec<u64>> {
    if let Some(failed) = entry.failed.as_mut() {
        failed.users.extend(users);
        return None;
    }
    let broken = op_class == OP_WRITE && matches!(error.code, "EPIPE" | "ECONNRESET");
    if !broken || entry.closing || entry.read_op.is_none() || !unread(driver, entry.handle) {
        return Some(users);
    }
    entry.failed = Some(Box::new(FailedWrite { users, error }));
    None
}

/// The held report, once the read ended or nothing is left to read.
pub(super) fn due_failure(driver: &turnloop::Loop, entry: &mut Entry) -> Option<Box<FailedWrite>> {
    entry.failed.as_ref()?;
    if entry.read_op.is_some() && unread(driver, entry.handle) {
        return None;
    }
    entry.failed.take()
}

/// Non-blocking `send` until the socket would block. Any error stops it: the
/// driver write of the remainder meets the same error and reports it. A
/// descriptor that is not a socket (an adopted tty or FIFO) takes nothing here.
#[cfg(unix)]
fn try_send(driver: &turnloop::Loop, handle: Handle, bytes: &[u8]) -> usize {
    let Ok(turnloop::RawTransport::Fd(fd)) = driver.raw_transport(handle) else {
        return 0;
    };
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let flags = libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let flags = libc::MSG_DONTWAIT;
    let mut sent = 0;
    while sent < bytes.len() {
        // SAFETY: `fd` is the loop's live socket and the range is initialized.
        let n = unsafe { libc::send(fd, bytes[sent..].as_ptr().cast(), bytes.len() - sent, flags) };
        if n > 0 {
            sent += n as usize;
        } else if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
        {
            continue;
        } else {
            break;
        }
    }
    sent
}

/// The loop keeps its sockets non-blocking, and Windows has no `MSG_DONTWAIT`.
#[cfg(windows)]
fn with_socket<R>(
    driver: &turnloop::Loop,
    handle: Handle,
    use_socket: impl FnOnce(&socket2::Socket) -> R,
) -> Option<R> {
    let Ok(turnloop::RawTransport::Socket(raw)) = driver.raw_transport(handle) else {
        return None;
    };
    // SAFETY: the loop owns this live socket and keeps it open during the call.
    let socket = unsafe { std::os::windows::io::BorrowedSocket::borrow_raw(raw as u64) };
    Some(use_socket(&socket2::SockRef::from(&socket)))
}

/// [`try_send`] of Unix.
#[cfg(windows)]
fn try_send(driver: &turnloop::Loop, handle: Handle, bytes: &[u8]) -> usize {
    with_socket(driver, handle, |socket| {
        let mut sent = 0;
        while sent < bytes.len() {
            match socket.send(&bytes[sent..]) {
                Ok(n) if n > 0 => sent += n,
                _ => break,
            }
        }
        sent
    })
    .unwrap_or(0)
}

#[cfg(not(any(unix, windows)))]
fn try_send(_driver: &turnloop::Loop, _handle: Handle, _bytes: &[u8]) -> usize {
    0
}

/// [`try_send`] of `head` and `body` with one call for both.
#[cfg(unix)]
fn try_send_two(driver: &turnloop::Loop, handle: Handle, head: &[u8], body: &[u8]) -> usize {
    let Ok(turnloop::RawTransport::Fd(fd)) = driver.raw_transport(handle) else {
        return 0;
    };
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let flags = libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let flags = libc::MSG_DONTWAIT;
    let mut parts = [head, body].map(|part| libc::iovec {
        iov_base: part.as_ptr().cast_mut().cast(),
        iov_len: part.len(),
    });
    // SAFETY: all zeros is a message without address, parts or control data.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = parts.as_mut_ptr();
    message.msg_iovlen = parts.len() as _;
    loop {
        // SAFETY: `fd` is the loop's live socket; `message` names two initialized
        // ranges, which the call only reads.
        let n = unsafe { libc::sendmsg(fd, &message, flags) };
        if n >= 0 {
            let sent = n as usize;
            // The kernel stops early when its buffer is full, or for a signal:
            // one more try for the body tells which.
            return match sent.checked_sub(head.len()) {
                Some(from) if from < body.len() => sent + try_send(driver, handle, &body[from..]),
                _ => sent,
            };
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return 0;
        }
    }
}

#[cfg(not(unix))]
fn try_send_two(_driver: &turnloop::Loop, _handle: Handle, _head: &[u8], _body: &[u8]) -> usize {
    0
}

/// Whether a read of `handle` would not block.
#[cfg(unix)]
pub(super) fn unread(driver: &turnloop::Loop, handle: Handle) -> bool {
    let Ok(turnloop::RawTransport::Fd(fd)) = driver.raw_transport(handle) else {
        return false;
    };
    let mut byte = 0u8;
    let flags = libc::MSG_PEEK | libc::MSG_DONTWAIT;
    // SAFETY: `fd` is the loop's live socket and `byte` is writable.
    let read = unsafe { libc::recv(fd, (&raw mut byte).cast(), 1, flags) };
    read >= 0
        || !matches!(
            std::io::Error::last_os_error().kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
        )
}

#[cfg(windows)]
pub(super) fn unread(driver: &turnloop::Loop, handle: Handle) -> bool {
    with_socket(driver, handle, |socket| {
        let mut byte = [std::mem::MaybeUninit::uninit()];
        socket.peek(&mut byte).map_or_else(
            |error| error.kind() != std::io::ErrorKind::WouldBlock,
            |_| true,
        )
    })
    .unwrap_or(false)
}

/// Read and drop what the peer sent. Winsock answers a close with unread bytes
/// with a reset, and the peer then loses what it was sent and did not read yet.
#[cfg(windows)]
pub(super) fn discard_unread(driver: &turnloop::Loop, handle: Handle) {
    with_socket(driver, handle, |socket| {
        let mut bytes = [std::mem::MaybeUninit::uninit(); 16 * 1024];
        // A peer that goes on sending does not hold the loop here.
        for _ in 0..64 {
            if !socket.recv(&mut bytes).is_ok_and(|read| read > 0) {
                break;
            }
        }
    });
}

#[cfg(not(any(unix, windows)))]
pub(super) fn unread(_driver: &turnloop::Loop, _handle: Handle) -> bool {
    false
}

/// Submit the write-side shutdown. Returns whether it went to a Windows pipe
/// drain job instead (a job, not a handle operation: a link route must hold a
/// ref for it until its terminal completion).
pub(super) fn submit_shutdown(
    driver: &mut turnloop::Loop,
    name: Name,
    entry: &mut Entry,
    user: u64,
) -> Result<bool, Error> {
    #[cfg(windows)]
    let drain = if windows_pipe::is_pipe(driver, entry) {
        windows_pipe::submit(driver, name, entry)?;
        true
    } else {
        driver.shutdown(entry.handle, name.token(OP_SHUTDOWN))?;
        false
    };
    #[cfg(not(windows))]
    let drain = {
        driver.shutdown(entry.handle, name.token(OP_SHUTDOWN))?;
        false
    };
    census::note_submit(OP_SHUTDOWN);
    // The user token rides the pending-write queue's tail slot so the
    // `Shutdown` completion can echo it back; a zero-length entry never
    // affects `queued`.
    entry.writes.push_back(PendingWrite {
        user,
        len: 0,
        sent: 0,
        sync: false,
        posted: false,
        last: true,
    });
    Ok(drain)
}

/// Accept one caller write: straight to the driver when nothing is ahead of
/// it, otherwise into the backlog. Returns the socket's total queued bytes.
pub(super) fn accept_write(
    driver: &mut turnloop::Loop,
    net: &mut NetState,
    id: i64,
    bytes: Vec<u8>,
    user: u64,
) -> NetResult<usize> {
    let NetState {
        entries,
        plans,
        backlogs,
        ..
    } = &mut *net;
    // Between two attempts of a connect plan the failed attempt's entry is
    // still there, closing, until its `Closed` starts the next address. A
    // write in that window belongs to the attempt that follows, not to the
    // handle being torn down (refusing it would report `'error'` and destroy a socket that
    // was about to connect).
    let retrying = plans.get(&id).is_some_and(|p| p.retrying);
    match entries.get_mut(&id) {
        Some(entry) if !retrying => {
            if entry.listener || entry.closing {
                return Err(invalid("write"));
            }
            let waiting = backlogs.get(&id).is_some_and(|b| !b.is_idle());
            if !entry.connecting && !waiting && entry.inflight < MAX_INFLIGHT_WRITES {
                let len = bytes.len();
                let sync = submit_bytes_now(driver, Name::Id(id), entry, bytes)
                    .map_err(|e| map_error(e, "write"))?;
                entry.writes.push_back(PendingWrite {
                    user,
                    len,
                    sent: 0,
                    sync,
                    posted: false,
                    last: true,
                });
            } else {
                let backlog = backlogs.entry(id).or_default();
                if backlog.shutdown.is_some() {
                    return Err(invalid("write"));
                }
                backlog.push(bytes, user);
            }
        }
        // Still resolving (no handle yet), or between attempts.
        _ if plans.contains_key(&id) => {
            let backlog = backlogs.entry(id).or_default();
            if backlog.shutdown.is_some() {
                return Err(invalid("write"));
            }
            backlog.push(bytes, user);
        }
        // No entry and no plan (`retrying` implies a plan, so never `Some`).
        _ => return Err(not_found("write")),
    }
    Ok(total_queued(net, id))
}

/// Accept `end()`: the shutdown is queued behind every write accepted before
/// it, which on a connecting socket means waiting for `Connected`.
pub(super) fn accept_shutdown(
    driver: &mut turnloop::Loop,
    net: &mut NetState,
    id: i64,
    user: u64,
) -> NetResult<()> {
    let retrying = net.plans.get(&id).is_some_and(|p| p.retrying);
    let deferred = match net.entries.get(&id) {
        // Between attempts: see `accept_write`.
        Some(_) if retrying => true,
        Some(entry) if entry.listener || entry.closing => return Err(invalid("shutdown")),
        Some(entry) => entry.connecting,
        None if net.plans.contains_key(&id) => true,
        None => return Err(not_found("shutdown")),
    };
    let backlog = net.backlogs.entry(id).or_default();
    if backlog.shutdown.is_some() {
        // A second shutdown while the first still waits would replace its
        // token and strand that caller's callback; the binding coalesces
        // repeated `end()` calls before they get here.
        return Err(invalid("shutdown"));
    }
    backlog.shutdown = Some(user);
    if deferred {
        return Ok(());
    }
    // `force`: the shutdown must go out behind the backlog now, whatever is
    // in flight — turnloop orders a handle's writes before its shutdown.
    match flush(driver, net, id, true) {
        Some(failure) => Err(failure.error),
        None => Ok(()),
    }
}

/// Hand the backlog (and a deferred shutdown) to the driver if the socket can
/// take it now. `force` ignores the in-flight cap: an `end()`, or a connection
/// that just completed with writes waiting.
pub(super) fn flush(
    driver: &mut turnloop::Loop,
    net: &mut NetState,
    id: i64,
    force: bool,
) -> Option<FlushFailure> {
    let NetState {
        entries, backlogs, ..
    } = &mut *net;
    let entry = entries.get_mut(&id)?;
    if entry.connecting || entry.closing {
        return None;
    }
    let backlog = backlogs.get_mut(&id)?;
    let mut failure = None;
    if !backlog.writes.is_empty() {
        if !force && entry.inflight >= MAX_INFLIGHT_WRITES {
            return None;
        }
        let bytes = std::mem::take(&mut backlog.bytes);
        let mut writes = std::mem::take(&mut backlog.writes);
        match submit_bytes_now(driver, Name::Id(id), entry, bytes) {
            Ok(sync) => {
                writes.iter_mut().for_each(|w| w.sync = sync);
                if let Some(tail) = writes.last_mut() {
                    tail.last = true;
                }
                entry.writes.extend(writes);
            }
            Err(e) => {
                let mut users: Vec<u64> = writes.iter().map(|w| w.user).collect();
                users.extend(backlog.shutdown.take());
                failure = Some(FlushFailure {
                    error: map_error(e, "write"),
                    users,
                });
            }
        }
    }
    #[cfg(windows)]
    if failure.is_none()
        && backlog.shutdown.is_some()
        && entry.inflight > 0
        && windows_pipe::is_pipe(driver, entry)
    {
        return None;
    }
    if failure.is_none()
        && let Some(user) = backlog.shutdown.take()
        && let Err(e) = submit_shutdown(driver, Name::Id(id), entry, user)
    {
        failure = Some(FlushFailure {
            error: map_error(e, "shutdown"),
            users: vec![user],
        });
    }
    if backlog.is_idle() {
        backlogs.remove(&id);
    }
    failure
}

/// [`flush`] from a completion, with the driver and the `NET` borrow taken
/// here and released before anything is reported.
pub(super) fn flush_after(subsystem: u8, id: i64, force: bool) {
    let failure =
        with_driver(|driver| NET.with(|net| flush(driver, &mut net.borrow_mut(), id, force)))
            .flatten();
    if let Some(failure) = failure {
        report_failure(subsystem, id, failure);
    }
}

/// Retire the caller writes one driver write (or shutdown) covered, oldest
/// first. Each comes back with the socket's total queued bytes after it, so
/// the caller can report `writableLength` exactly as it stood.
pub(super) fn retire(net: &mut NetState, id: i64, op_class: u64) -> Vec<(u64, usize, usize)> {
    let waiting = net.backlogs.get(&id).map_or(0, |b| b.bytes.len());
    let Some(entry) = net.entries.get_mut(&id) else {
        return Vec::new();
    };
    if op_class == OP_WRITE {
        entry.inflight = entry.inflight.saturating_sub(1);
    }
    let mut retired = Vec::new();
    while let Some(w) = entry.writes.pop_front() {
        entry.queued = entry.queued.saturating_sub(w.len - w.sent);
        retired.push((w.user, w.len, entry.queued + waiting));
        if w.last {
            break;
        }
    }
    retired
}

/// Report a refused flush the way a failed write is reported: every covered
/// write callback gets the error, and the binding sees at least one `'error'`.
pub(super) fn report_failure(subsystem: u8, id: i64, failure: FlushFailure) {
    let queued = NET.with(|net| total_queued(&net.borrow(), id));
    report_error(subsystem, id, &failure.users, queued, failure.error, false);
}

/// One error completion per covered write that has a callback, or a single
/// one with no token when none of them had one.
pub(super) fn report_error(
    subsystem: u8,
    id: i64,
    users: &[u64],
    queued: usize,
    error: NodeError,
    terminal: bool,
) {
    let mut reported = false;
    for &user in users.iter().filter(|&&user| user != 0) {
        sink::emit(
            subsystem,
            NetCompletion::error(id, user, queued, error, terminal),
        );
        reported = true;
    }
    if !reported {
        sink::emit(
            subsystem,
            NetCompletion::error(id, 0, queued, error, terminal),
        );
    }
}

#[cfg(test)]
mod bytes_tests {
    use super::*;

    /// Whatever the kernel took, the rest is what follows it, from the head or
    /// from the body, borrowed or owned.
    #[test]
    fn the_rest_of_a_write_starts_where_the_kernel_stopped() {
        let whole = b"headbody";
        for split in 0..=whole.len() {
            let (head, body) = whole.split_at(split);
            for sent in 0..=whole.len() {
                for body in [Cow::Borrowed(body), Cow::Owned(body.to_vec())] {
                    let bytes = Bytes { head, body };
                    assert_eq!(bytes.len(), whole.len());
                    assert_eq!(bytes.into_rest(sent), &whole[sent..], "{split} {sent}");
                }
            }
        }
    }
}
