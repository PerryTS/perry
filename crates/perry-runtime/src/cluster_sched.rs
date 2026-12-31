//! `node:cluster` scheduling: primary-coordinated shared ports + SCHED_RR
//! fd-passing (#4962, follow-up to #4914).
//!
//! Two Node-fidelity behaviors live here, both riding the existing
//! `child_process.fork()` IPC socketpair (fd 3 in the worker):
//!
//! 1. **`listen(0)` shared ephemeral port.** A worker that binds port 0 (or any
//!    shared port) first asks the primary for the concrete port via a
//!    `queryServer` round-trip (`{cmd:"NODE_CLUSTER",act:"queryServer"}`). The
//!    primary binds/reserves the address once and replies with the resolved
//!    port (`act:"queryServerReply"`); every worker then ends up on the *same*
//!    port instead of N different OS-assigned ephemerals.
//!
//! 2. **`SCHED_RR` fd-passing.** Under round-robin scheduling the primary owns
//!    the listening socket, runs an accept loop, and hands each accepted
//!    connection's fd to the next worker over that worker's IPC socketpair with
//!    `SCM_RIGHTS` (tagged with a small binary frame so the worker reader can
//!    tell an fd from a JSON message). Workers under RR do not bind at all;
//!    they pull injected fds and serve them as if locally accepted.
//!
//! `SCHED_NONE` keeps the #4914 SO_REUSEPORT path (kernel-balanced) and just
//! layers the shared-port round-trip on top.

#[cfg(any(unix, windows))]
use std::collections::HashMap;
#[cfg(any(unix, windows))]
use std::collections::VecDeque;
#[cfg(unix)]
use std::os::unix::io::{AsRawFd, FromRawFd, IntoRawFd, RawFd};
#[cfg(any(unix, windows))]
use std::sync::{Condvar, Mutex};
#[cfg(any(unix, windows))]
use std::time::Duration;

#[cfg(any(unix, windows))]
pub(crate) mod indexed;

#[cfg(any(unix, windows))]
struct Reply {
    port: i32,
    descriptor: Option<indexed::ListenerDescriptor>,
}

// Binary fd-frame on the IPC byte stream: a reserved 0xFE tag followed by the
// 4-byte big-endian routing key id. JSON never starts with this byte, and an
// advanced IPC length prefix cannot start with it for a representable payload
// in this process. The accompanying fd rides in the `SCM_RIGHTS` ancillary
// data of the same `sendmsg`.
#[cfg(unix)]
const FD_FRAME_TAG: u8 = 0xFE;
#[cfg(unix)]
const FD_FRAME_LEN: usize = 5; // tag + u32 key id

/// Stable 32-bit routing key for an address. Both primary (fd-frame tag) and
/// worker (injection queue) derive it from the *resolved* address so they
/// always agree, even when the worker originally requested port 0.
pub fn compute_key_id(host: &str, port: u16, address_type: i32) -> u32 {
    // FNV-1a over "<addrType>:<host>:<port>" — small, stable, no_std-friendly.
    let mut hash: u32 = 0x811c_9dc5;
    let s = format!("{address_type}:{host}:{port}");
    for b in s.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// What a worker asks of the primary's listener. On the wire and in the C ABI it
/// is one number: 1 for `rr`, 2 for `ipv6_only`.
#[cfg(unix)]
#[derive(Clone, Copy)]
pub struct ListenMode {
    /// The primary owns the socket and passes the connections.
    pub rr: bool,
    pub ipv6_only: bool,
}

#[cfg(unix)]
impl ListenMode {
    pub(crate) fn from_bits(bits: i32) -> Self {
        ListenMode {
            rr: bits & 1 != 0,
            ipv6_only: bits & 2 != 0,
        }
    }

    fn bits(self) -> i32 {
        i32::from(self.rr) | i32::from(self.ipv6_only) << 1
    }
}

/// `reqKey` echoed in the queryServer round-trip so a worker can match a reply
/// to the exact (possibly port-0) listen it issued. The scheduling mode is part
/// of the key so an RR query never reuses a non-RR primary entry (which would
/// return a port but spawn no accept thread, hanging the RR worker).
#[cfg(unix)]
fn req_key(host: &str, req_port: i32, address_type: i32, mode: ListenMode) -> String {
    let ListenMode { rr, ipv6_only } = mode;
    let mode = if rr { "rr" } else { "n" };
    let only = if ipv6_only { "only" } else { "" };
    format!("{address_type}{only}:{mode}:{host}:{req_port}")
}

// ---------------------------------------------------------------------------
// Worker side
// ---------------------------------------------------------------------------

/// Injected connection fds awaiting a worker accept loop, keyed by routing key
/// id, plus the channel-closed flag. Both live under one mutex (paired with
/// `fd_cv`) so `recv_fd`'s predicate check and condvar wait are atomic against
/// the close handler — a separate `closed` lock would let a notify slip between
/// the check and the wait and hang the waiter forever.
#[cfg(unix)]
#[derive(Default)]
struct FdInbox {
    queues: HashMap<u32, VecDeque<RawFd>>,
    closed: bool,
}

#[cfg(any(unix, windows))]
struct WorkerState {
    /// IPC correlation sequence, shared by all pending indexed requests.
    next_request: std::sync::atomic::AtomicU64,
    /// In-flight queryServer round-trips: reqKey -> resolved port (None until
    /// the primary replies).
    queries: Mutex<HashMap<String, Option<Reply>>>,
    query_cv: Condvar,
    #[cfg(unix)]
    fd_inbox: Mutex<FdInbox>,
    #[cfg(unix)]
    fd_cv: Condvar,
}

#[cfg(any(unix, windows))]
impl WorkerState {
    fn new() -> Self {
        Self {
            next_request: std::sync::atomic::AtomicU64::new(1),
            queries: Mutex::new(HashMap::new()),
            query_cv: Condvar::new(),
            #[cfg(unix)]
            fd_inbox: Mutex::new(FdInbox::default()),
            #[cfg(unix)]
            fd_cv: Condvar::new(),
        }
    }
}

#[cfg(any(unix, windows))]
fn worker_state() -> &'static WorkerState {
    use std::sync::OnceLock;
    static WS: OnceLock<WorkerState> = OnceLock::new();
    WS.get_or_init(WorkerState::new)
}

/// True when round-robin scheduling is in effect for this worker (Node's
/// non-Windows default). The primary forwards its policy via
/// `NODE_CLUSTER_SCHED_POLICY` in the worker env.
pub fn worker_sched_is_rr() -> bool {
    crate::agent_state::env::std_var("NODE_CLUSTER_SCHED_POLICY")
        .map(|p| p != "none")
        .unwrap_or(true)
}

/// Ask the primary for the concrete port to bind `host:req_port`. Blocks on the
/// IPC reply (bounded timeout so an absent/slow primary degrades to the
/// caller's own bind instead of hanging). Returns the resolved port, or `None`
/// on timeout/failure. `rr` selects fd-passing (primary owns the socket) vs the
/// reuseport reservation used by SCHED_NONE and the non-injectable listeners.
#[cfg(unix)]
pub fn worker_query_listen(
    host: &str,
    req_port: i32,
    address_type: i32,
    mode: ListenMode,
) -> Option<u16> {
    let key = req_key(host, req_port, address_type, mode);
    let json = format!(
        "{{\"cmd\":\"NODE_CLUSTER\",\"act\":\"queryServer\",\"reqKey\":\"{}\",\"host\":\"{}\",\"port\":{},\"addressType\":{},\"rr\":{}}}",
        key.replace('\\', "\\\\").replace('"', "\\\""),
        host.replace('\\', "\\\\").replace('"', "\\\""),
        req_port,
        address_type,
        mode.bits()
    );
    u16::try_from(round_trip(&key, &json).ok()?.port).ok()
}

/// What `io::Error` holds when the primary is gone, and when it does not answer.
#[cfg(unix)]
const CHANNEL_ERRORS: (i32, i32) = (libc::EPIPE, libc::ETIMEDOUT);
#[cfg(windows)]
const CHANNEL_ERRORS: (i32, i32) = (
    windows_sys::Win32::Foundation::ERROR_BROKEN_PIPE as i32,
    windows_sys::Win32::Networking::WinSock::WSAETIMEDOUT,
);

#[cfg(any(unix, windows))]
fn round_trip(key: &str, message: &str) -> std::io::Result<Reply> {
    worker_state()
        .queries
        .lock()
        .unwrap()
        .insert(key.to_owned(), None);
    if !crate::process::ipc::process_ipc_send_raw_json(message) {
        worker_state().queries.lock().unwrap().remove(key);
        return Err(std::io::Error::from_raw_os_error(CHANNEL_ERRORS.0));
    }
    // Absolute deadline: spurious/early wakeups must not extend the total wait
    // past the 10s cap (a per-iteration `wait_timeout(10s)` would).
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut q = worker_state().queries.lock().unwrap();
    loop {
        if let Some(reply) = q.get_mut(key).and_then(Option::take) {
            q.remove(key);
            return Ok(reply);
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            q.remove(key);
            return Err(std::io::Error::from_raw_os_error(CHANNEL_ERRORS.1));
        }
        q = worker_state()
            .query_cv
            .wait_timeout(q, remaining)
            .unwrap()
            .0;
    }
}

/// Block until the primary passes a connection fd for `key_id` (SCHED_RR
/// accept loop). Returns the raw fd, or -1 once the IPC channel closes.
#[cfg(unix)]
pub fn worker_recv_fd(key_id: u32) -> RawFd {
    let mut inbox = worker_state().fd_inbox.lock().unwrap();
    loop {
        if let Some(fd) = inbox.queues.get_mut(&key_id).and_then(|q| q.pop_front()) {
            return fd;
        }
        if inbox.closed {
            return -1;
        }
        inbox = worker_state().fd_cv.wait(inbox).unwrap();
    }
}

/// Worker IPC read loop for cluster workers. Replaces the plain
/// `BufReader::lines()` reader (which cannot receive `SCM_RIGHTS`) with a
/// `recvmsg` loop that splits the byte stream into JSON or advanced frames and
/// routes ancillary connection fds. `queryServerReply` frames are consumed
/// here; every other frame is handed to the matching callback so normal
/// `process.on('message')` delivery is unaffected.
#[cfg(unix)]
pub fn worker_recv_loop(
    stream: std::os::unix::net::UnixStream,
    advanced: bool,
    mut on_message: impl FnMut(String),
    mut on_advanced: impl FnMut(Vec<u8>),
    on_closed: impl FnOnce(),
) {
    let fd = stream.as_raw_fd();
    // Keep the stream alive for the loop's lifetime; the fd is borrowed.
    let _owned = stream;

    // Data buffer == ancillary fd capacity guarantees a single recvmsg can
    // never carry more fd-frames than the cmsg space holds, so MSG_CTRUNC
    // cannot silently drop a passed fd (every fd-frame is >= 1 data byte).
    const BUF: usize = 1024;
    let mut data = [0u8; BUF];
    let mut acc: Vec<u8> = Vec::with_capacity(BUF * 2);
    let mut fd_queue: VecDeque<RawFd> = VecDeque::new();
    let cmsg_space =
        unsafe { libc::CMSG_SPACE((BUF * std::mem::size_of::<RawFd>()) as u32) } as usize;
    let mut cmsg_buf = vec![0u8; cmsg_space];

    loop {
        let mut iov = libc::iovec {
            iov_base: data.as_mut_ptr() as *mut libc::c_void,
            iov_len: data.len(),
        };
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = std::ptr::addr_of_mut!(iov);
        msg.msg_iovlen = 1;
        msg.msg_control = cmsg_buf.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = cmsg_buf.len() as _;

        #[cfg(any(target_os = "linux", target_os = "android"))]
        let flags = libc::MSG_CMSG_CLOEXEC;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let flags = 0;
        let n = unsafe { libc::recvmsg(fd, &mut msg, flags) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if n <= 0 {
            break; // EOF or error
        }

        // Collect any passed fds (in order) before touching the data bytes.
        unsafe {
            let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
            while !cmsg.is_null() {
                if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                    let data_ptr = libc::CMSG_DATA(cmsg) as *const RawFd;
                    let payload = (*cmsg).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                    let count = payload / std::mem::size_of::<RawFd>();
                    for i in 0..count {
                        fd_queue.push_back(std::ptr::read_unaligned(data_ptr.add(i)));
                    }
                }
                cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
            }
        }

        acc.extend_from_slice(&data[..n as usize]);
        if advanced {
            drain_advanced_frames(&mut acc, &mut fd_queue, &mut on_advanced);
        } else {
            drain_json_frames(&mut acc, &mut fd_queue, &mut on_message);
        }
    }

    // Channel closed: flag it + drain any already-routed-but-unpulled fds under
    // the inbox lock, then wake every worker blocked in `recv_fd`.
    {
        let mut inbox = worker_state().fd_inbox.lock().unwrap();
        inbox.closed = true;
        for q in inbox.queues.values_mut() {
            for fd in q.drain(..) {
                unsafe {
                    libc::close(fd);
                }
            }
        }
    }
    worker_state().fd_cv.notify_all();
    // Reader-local fds received but not yet routed to a queue.
    for fd in fd_queue.drain(..) {
        unsafe {
            libc::close(fd);
        }
    }
    fail_pending_queries();
    on_closed();
}

/// The channel closed: nobody answers the queries that still wait.
#[cfg(any(unix, windows))]
fn fail_pending_queries() {
    let mut queries = worker_state().queries.lock().unwrap();
    for reply in queries.values_mut().filter(|reply| reply.is_none()) {
        *reply = Some(Reply {
            port: -CHANNEL_ERRORS.0,
            descriptor: None,
        });
    }
    drop(queries);
    worker_state().query_cv.notify_all();
}

/// Give `reply` to the caller that waits for `key`. Without one its descriptor closes here.
#[cfg(any(unix, windows))]
fn answer_query(key: &str, reply: Reply) {
    let mut queries = worker_state().queries.lock().unwrap();
    if let Some(slot) = queries.get_mut(key) {
        *slot = Some(reply);
        drop(queries);
        worker_state().query_cv.notify_all();
    }
}

/// A queryListener reply carries its request sequence and the assigned port
/// (or negative errno). Only a successful reply carries an SCM_RIGHTS fd; on
/// Windows the socket's description follows every reply.
#[cfg(any(unix, windows))]
const LISTENER_REPLY_TAG: u8 = 0xFD;
#[cfg(any(unix, windows))]
const LISTENER_REPLY_LEN: usize = 1 + 8 + 4 + 1;

#[cfg(unix)]
fn receive_listener_reply(frame: &[u8], fds: &mut VecDeque<RawFd>) {
    let request = u64::from_be_bytes(frame[1..9].try_into().unwrap());
    let port = i32::from_be_bytes(frame[9..13].try_into().unwrap());
    let descriptor = if port < 0 {
        None
    } else {
        // SAFETY: recvmsg transferred ownership of this frame's descriptor.
        fds.pop_front()
            .map(|fd| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
    };
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let (port, descriptor) = match descriptor.as_ref() {
        // SAFETY: this reply owns the freshly received file descriptor.
        Some(fd) if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } < 0 => {
            let errno = std::io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EIO);
            (-errno, None)
        }
        _ => (port, descriptor),
    };
    let descriptor = descriptor.map(|fd| {
        if frame[13] == 1 {
            indexed::ListenerDescriptor::AcceptedSocketChannel(fd)
        } else {
            indexed::ListenerDescriptor::ListeningSocket(fd)
        }
    });
    answer_query(&request.to_string(), Reply { port, descriptor });
}

#[cfg(any(unix, windows))]
fn listener_reply(request: u64, result: i32, rr: bool) -> [u8; LISTENER_REPLY_LEN] {
    let mut frame = [0; LISTENER_REPLY_LEN];
    frame[0] = LISTENER_REPLY_TAG;
    frame[1..9].copy_from_slice(&request.to_be_bytes());
    frame[9..13].copy_from_slice(&result.to_be_bytes());
    frame[13] = u8::from(rr);
    frame
}

#[cfg(unix)]
pub(crate) fn send_listener_reply(
    mut socket: &std::os::unix::net::UnixStream,
    request: u64,
    result: i32,
    fd: Option<RawFd>,
    rr: bool,
) -> bool {
    use std::io::Write;
    let frame = listener_reply(request, result, rr);
    match fd {
        Some(fd) => send_rights(socket, &frame, fd, 0).is_ok(),
        None => socket.write_all(&frame).is_ok(),
    }
}

/// Split `acc` into complete frames in place: NUL-led binary fd-frames route a
/// queued fd to its injection queue; newline-delimited JSON lines are either
/// consumed (queryServerReply) or forwarded to `on_message`.
#[cfg(unix)]
fn drain_json_frames(
    acc: &mut Vec<u8>,
    fd_queue: &mut VecDeque<RawFd>,
    on_message: &mut impl FnMut(String),
) {
    let mut pos = 0usize;
    loop {
        if pos >= acc.len() {
            break;
        }
        if acc[pos] == LISTENER_REPLY_TAG {
            let Some(frame) = acc[pos..].get(..LISTENER_REPLY_LEN) else {
                break;
            };
            receive_listener_reply(frame, fd_queue);
            pos += LISTENER_REPLY_LEN;
            continue;
        }
        if acc[pos] == FD_FRAME_TAG {
            if acc.len() - pos < FD_FRAME_LEN {
                break; // partial fd-frame; wait for more bytes
            }
            let key_id =
                u32::from_be_bytes([acc[pos + 1], acc[pos + 2], acc[pos + 3], acc[pos + 4]]);
            // The fd for this frame arrived no later than its tag byte, so it
            // is already queued (FIFO matches frame order).
            if let Some(cfd) = fd_queue.pop_front() {
                let mut inbox = worker_state().fd_inbox.lock().unwrap();
                inbox.queues.entry(key_id).or_default().push_back(cfd);
                drop(inbox);
                worker_state().fd_cv.notify_all();
            }
            pos += FD_FRAME_LEN;
            continue;
        }
        // JSON line up to the next newline.
        match acc[pos..].iter().position(|&b| b == b'\n') {
            Some(rel) => {
                let line = &acc[pos..pos + rel];
                if !line.is_empty()
                    && !try_consume_query_reply(line)
                    && let Ok(s) = std::str::from_utf8(line)
                {
                    on_message(s.to_string());
                }
                pos += rel + 1;
            }
            None => break, // partial JSON line
        }
    }
    if pos > 0 {
        acc.drain(..pos);
    }
}

/// Split an advanced channel into `[u32 BE length][V8 payload]` frames while
/// still recognizing the reserved fd-passing frame. Query-server replies are
/// decoded without constructing JS heap values on this reader thread because
/// the JS main thread is synchronously waiting for that reply inside `listen()`.
#[cfg(unix)]
fn drain_advanced_frames(
    acc: &mut Vec<u8>,
    fd_queue: &mut VecDeque<RawFd>,
    on_message: &mut impl FnMut(Vec<u8>),
) {
    let mut pos = 0usize;
    loop {
        if pos >= acc.len() {
            break;
        }
        if acc[pos] == LISTENER_REPLY_TAG {
            let Some(frame) = acc[pos..].get(..LISTENER_REPLY_LEN) else {
                break;
            };
            receive_listener_reply(frame, fd_queue);
            pos += LISTENER_REPLY_LEN;
            continue;
        }
        if acc[pos] == FD_FRAME_TAG {
            if acc.len() - pos < FD_FRAME_LEN {
                break;
            }
            let key_id =
                u32::from_be_bytes([acc[pos + 1], acc[pos + 2], acc[pos + 3], acc[pos + 4]]);
            if let Some(cfd) = fd_queue.pop_front() {
                let mut inbox = worker_state().fd_inbox.lock().unwrap();
                inbox.queues.entry(key_id).or_default().push_back(cfd);
                drop(inbox);
                worker_state().fd_cv.notify_all();
            }
            pos += FD_FRAME_LEN;
            continue;
        }
        if acc.len() - pos < 4 {
            break;
        }
        let len = u32::from_be_bytes([acc[pos], acc[pos + 1], acc[pos + 2], acc[pos + 3]]) as usize;
        if acc.len() - pos - 4 < len {
            break;
        }
        let start = pos + 4;
        let payload = &acc[start..start + len];
        if !try_consume_advanced_query_reply(payload) {
            on_message(payload.to_vec());
        }
        pos = start + len;
    }
    if pos > 0 {
        acc.drain(..pos);
    }
}

/// Extract the three fields in Perry's flat advanced `queryServerReply`
/// object without constructing JS heap values on the IPC reader thread.
#[cfg(unix)]
fn try_consume_advanced_query_reply(payload: &[u8]) -> bool {
    let mut reader = FlatV8Reader::new(payload);
    let Some(fields) = reader.read_object() else {
        return false;
    };
    if fields.act.as_deref() != Some("queryServerReply") {
        return false;
    }
    let Some(req_key) = fields.req_key else {
        return false;
    };
    let port = fields.port.unwrap_or(-1);
    let mut queries = worker_state().queries.lock().unwrap();
    if let Some(slot) = queries.get_mut(&req_key) {
        *slot = Some(Reply {
            port,
            descriptor: None,
        });
        drop(queries);
        worker_state().query_cv.notify_all();
    }
    true
}

#[cfg(unix)]
#[derive(Default)]
struct QueryReplyFields {
    act: Option<String>,
    req_key: Option<String>,
    port: Option<i32>,
}

/// Tiny, allocation-safe V8 reader for a flat object whose keys/values are
/// strings or numbers. This intentionally is not a second structured-clone
/// implementation; it only recognizes the cluster control message above.
#[cfg(unix)]
struct FlatV8Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

#[cfg(unix)]
impl<'a> FlatV8Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn byte(&mut self) -> Option<u8> {
        let value = *self.bytes.get(self.pos)?;
        self.pos += 1;
        Some(value)
    }

    fn varint(&mut self) -> Option<u64> {
        let mut value = 0u64;
        let mut shift = 0;
        loop {
            let byte = self.byte()?;
            value |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
            shift += 7;
            if shift >= 64 {
                return None;
            }
        }
    }

    fn raw(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let bytes = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(bytes)
    }

    fn string(&mut self) -> Option<String> {
        match self.byte()? {
            b'S' | b'"' => {
                let len = self.varint()? as usize;
                Some(String::from_utf8_lossy(self.raw(len)?).into_owned())
            }
            b'c' => {
                let len = self.varint()? as usize;
                let bytes = self.raw(len)?;
                if bytes.len() % 2 != 0 {
                    return None;
                }
                let units = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&pair| u16::from_le_bytes(pair))
                    .collect::<Vec<_>>();
                String::from_utf16(&units).ok()
            }
            _ => None,
        }
    }

    fn number(&mut self) -> Option<i32> {
        match self.byte()? {
            b'I' => {
                let value = self.varint()?;
                Some(((value >> 1) as i64 ^ -((value & 1) as i64)) as i32)
            }
            b'U' => Some(self.varint()? as i32),
            b'N' => {
                let mut bytes = [0u8; 8];
                bytes.copy_from_slice(self.raw(8)?);
                Some(f64::from_le_bytes(bytes) as i32)
            }
            _ => None,
        }
    }

    fn read_object(&mut self) -> Option<QueryReplyFields> {
        if self.byte()? != 0xff {
            return None;
        }
        self.varint()?;
        if self.byte()? != b'o' {
            return None;
        }
        let mut fields = QueryReplyFields::default();
        loop {
            if self.bytes.get(self.pos) == Some(&b'{') {
                self.pos += 1;
                let _ = self.varint()?;
                return Some(fields);
            }
            let key = self.string()?;
            match key.as_str() {
                "cmd" => {
                    let _ = self.string()?;
                }
                "act" => fields.act = Some(self.string()?),
                "reqKey" => fields.req_key = Some(self.string()?),
                "port" => fields.port = Some(self.number()?),
                _ => return None,
            }
        }
    }
}

/// Resolve a `queryServerReply` line (lightweight scan — runs on the reader
/// thread, so no JS-runtime parsing). Returns true if the line was a reply.
#[cfg(unix)]
fn try_consume_query_reply(line: &[u8]) -> bool {
    let Ok(s) = std::str::from_utf8(line) else {
        return false;
    };
    if !s.contains("\"act\":\"queryServerReply\"") {
        return false;
    }
    let Some(req_key) = json_str_field(s, "reqKey") else {
        return false;
    };
    let port = json_num_field(s, "port").unwrap_or(-1);
    let mut q = worker_state().queries.lock().unwrap();
    if let Some(slot) = q.get_mut(&req_key) {
        *slot = Some(Reply {
            port,
            descriptor: None,
        });
        drop(q);
        worker_state().query_cv.notify_all();
    }
    true
}

/// Extract `"name":"<value>"` from a flat JSON object string (no nested escapes
/// beyond the `\\`/`\"` our own senders produce).
#[cfg(unix)]
fn json_str_field(s: &str, name: &str) -> Option<String> {
    let needle = format!("\"{name}\":\"");
    let start = s.find(&needle)? + needle.len();
    let rest = &s[start..];
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            _ => out.push(c),
        }
    }
    None
}

/// Extract `"name":<number>` from a flat JSON object string.
#[cfg(unix)]
fn json_num_field(s: &str, name: &str) -> Option<i32> {
    let needle = format!("\"{name}\":");
    let start = s.find(&needle)? + needle.len();
    let rest = &s[start..];
    let end = rest
        .find(|c: char| c != '-' && !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse::<i32>().ok()
}

// ---------------------------------------------------------------------------
// Primary side
// ---------------------------------------------------------------------------

#[cfg(unix)]
struct PrimaryKey {
    actual_port: u16,
    key_id: u32,
    #[allow(dead_code)] // retained for diagnostics / future per-key policy
    rr: bool,
    inner: Mutex<PrimaryKeyInner>,
}

#[cfg(unix)]
#[derive(Default)]
struct PrimaryKeyInner {
    workers: Vec<u64>,
    rr_index: usize,
}

#[cfg(any(unix, windows))]
enum Binding {
    #[cfg(unix)]
    Legacy(std::sync::Arc<PrimaryKey>),
    Indexed(indexed::Group),
}

#[cfg(any(unix, windows))]
fn primary_keys() -> &'static Mutex<HashMap<String, Binding>> {
    use std::sync::OnceLock;
    static KEYS: OnceLock<Mutex<HashMap<String, Binding>>> = OnceLock::new();
    crate::once_init::get_or_init(&KEYS, || Mutex::new(HashMap::new()))
}

/// Handle a worker's `queryServer`: bind/reserve the address once per key, add
/// the worker to its round-robin set, and return the resolved port the worker
/// should report. `None` means the primary could not bind (worker falls back).
#[cfg(unix)]
pub fn primary_handle_query(
    worker_handle: u64,
    host: &str,
    req_port: i32,
    address_type: i32,
    mode: ListenMode,
) -> Option<u16> {
    let rr = mode.rr;
    let key = req_key(host, req_port, address_type, mode);
    let mut map = primary_keys().lock().unwrap();
    if let Some(Binding::Legacy(existing)) = map.get(&key) {
        let mut inner = existing.inner.lock().unwrap();
        if !inner.workers.contains(&worker_handle) {
            inner.workers.push(worker_handle);
        }
        return Some(existing.actual_port);
    }

    // Default the wildcard bind to the requested family — `0.0.0.0` would force
    // an IPv6 (`addressType == 6`) listen onto the wrong family.
    let bind_host = if !host.is_empty() {
        host
    } else if address_type == 6 {
        "::"
    } else {
        "0.0.0.0"
    };
    let bind_port = req_port.max(0) as u16;
    let listener = bind_primary_listener(bind_host, bind_port, address_type, mode)?;
    let actual_port = listener.local_addr().ok()?.port();
    let key_id = compute_key_id(host, actual_port, address_type);

    let entry = std::sync::Arc::new(PrimaryKey {
        actual_port,
        key_id,
        rr,
        inner: Mutex::new(PrimaryKeyInner {
            workers: vec![worker_handle],
            rr_index: 0,
        }),
    });

    if rr {
        // Primary owns the socket and distributes accepted fds round-robin.
        spawn_accept_thread(entry.clone(), listener);
    } else {
        // SCHED_NONE / non-injectable: the bind only served to *discover* a free
        // port (so `listen(0)` resolves to one shared port). Drop it — a bound
        // primary socket would otherwise sit in the kernel SO_REUSEPORT set and,
        // on macOS, swallow a share of connections it never accepts. The
        // workers' own SO_REUSEPORT listeners (#4914) own the port from here.
        drop(listener);
    }

    map.insert(key, Binding::Legacy(entry));
    Some(actual_port)
}

/// Drop a dead worker from every key's rotation so the accept loop stops
/// targeting it. Called from the cluster `exit` path.
#[cfg(any(unix, windows))]
pub fn primary_remove_worker(worker_handle: u64) {
    let mut map = primary_keys().lock().unwrap();
    map.retain(|_, binding| match binding {
        Binding::Indexed(group) => !group.remove(worker_handle, None),
        #[cfg(unix)]
        Binding::Legacy(entry) => {
            let mut inner = entry.inner.lock().unwrap();
            if let Some(pos) = inner.workers.iter().position(|h| *h == worker_handle) {
                inner.workers.remove(pos);
                if inner.rr_index >= inner.workers.len().max(1) {
                    inner.rr_index = 0;
                }
            }
            true
        }
    });
}

#[cfg(unix)]
fn bind_primary_listener(
    host: &str,
    port: u16,
    address_type: i32,
    ListenMode { rr, ipv6_only }: ListenMode,
) -> Option<std::net::TcpListener> {
    use socket2::{Domain, Protocol, Socket, Type};
    use std::net::ToSocketAddrs;

    let addr = format!("{host}:{port}");
    let sock_addr = addr
        .to_socket_addrs()
        .ok()?
        .find(|a| {
            if address_type == 6 {
                a.is_ipv6()
            } else {
                a.is_ipv4()
            }
        })
        .or_else(|| addr.to_socket_addrs().ok()?.next())?;

    let socket = Socket::new(
        Domain::for_address(sock_addr),
        Type::STREAM,
        Some(Protocol::TCP),
    )
    .ok()?;
    if ipv6_only && sock_addr.is_ipv6() {
        socket.set_only_v6(true).ok()?;
    }
    socket.set_reuse_address(true).ok()?;
    if !rr {
        // Reserve the port in a way that coexists with the workers' own
        // SO_REUSEPORT binds.
        socket.set_reuse_port(true).ok()?;
    }
    socket.bind(&sock_addr.into()).ok()?;
    // RR: the primary owns the listening socket and accepts. SCHED_NONE: the
    // primary only *reserves* the port (bound, NOT listening) — the workers'
    // own SO_REUSEPORT listeners take every connection, so a listening primary
    // socket would join the kernel balance set and silently swallow a share.
    if rr {
        socket.listen(511).ok()?;
    }
    Some(socket.into())
}

/// Round-robin accept loop: pass each accepted connection's fd to the next live
/// worker over its IPC socketpair.
#[cfg(unix)]
fn spawn_accept_thread(entry: std::sync::Arc<PrimaryKey>, listener: std::net::TcpListener) {
    std::thread::spawn(move || {
        let key_id = entry.key_id;
        for accepted in listener.incoming() {
            let stream = match accepted {
                Ok(s) => s,
                Err(_) => continue,
            };
            let fd = stream.into_raw_fd();
            // SCM_RIGHTS dups the fd into the receiver, so the primary always
            // closes its own copy after the send (whether or not a worker took
            // it) — the connection lives on through the worker's dup.
            dispatch_fd_round_robin(&entry, key_id, fd);
            unsafe {
                libc::close(fd);
            }
        }
    });
}

/// Pass the fd to the next live worker in rotation. Returns whether any worker
/// took it.
#[cfg(unix)]
fn dispatch_fd_round_robin(entry: &PrimaryKey, key_id: u32, fd: RawFd) -> bool {
    let mut inner = entry.inner.lock().unwrap();
    let n = inner.workers.len();
    if n == 0 {
        return false;
    }
    let start = inner.rr_index % n;
    for off in 0..n {
        let idx = (start + off) % n;
        let handle = inner.workers[idx];
        if crate::child_process::reactor::cp_ipc_send_fd(handle, key_id, fd) {
            inner.rr_index = (idx + 1) % n;
            return true;
        }
    }
    false
}

/// Low-level `sendmsg` of one fd with its routing tag. Used by the reactor
/// (under the live-child lock, so writes to the socket stay serialized).
#[cfg(unix)]
pub fn send_fd_over(sock_fd: RawFd, key_id: u32, payload_fd: RawFd) -> bool {
    let mut frame = [0u8; FD_FRAME_LEN];
    frame[0] = FD_FRAME_TAG;
    frame[1..5].copy_from_slice(&key_id.to_be_bytes());

    use std::os::fd::{AsFd, BorrowedFd};
    // SAFETY: the live-child lock keeps sock_fd open throughout this send.
    let socket = unsafe { BorrowedFd::borrow_raw(sock_fd) };
    send_frame(socket.as_fd(), &frame, payload_fd, 0).is_ok()
}

#[cfg(unix)]
fn send_rights(
    socket: &std::os::unix::net::UnixStream,
    frame: &[u8],
    payload_fd: RawFd,
    flags: i32,
) -> std::io::Result<()> {
    use std::os::fd::AsFd;
    send_frame(socket.as_fd(), frame, payload_fd, flags)
}

#[cfg(unix)]
fn send_frame(
    socket: std::os::fd::BorrowedFd<'_>,
    frame: &[u8],
    payload_fd: RawFd,
    flags: i32,
) -> std::io::Result<()> {
    use std::io;
    let mut iov = libc::iovec {
        iov_base: frame.as_ptr().cast_mut().cast(),
        iov_len: frame.len(),
    };
    let mut control = [0_usize; 8];
    // SAFETY: msghdr is zero-initialized, then points at live payload and aligned control storage.
    unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as _) as _;
        let cmsg = libc::CMSG_FIRSTHDR(&msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as _) as _;
        // GC_STORE_AUDIT(POINTER_FREE): this is a file descriptor in the ancillary buffer.
        std::ptr::write_unaligned(libc::CMSG_DATA(cmsg).cast::<RawFd>(), payload_fd);
        let mut offset = 0;
        while offset < frame.len() {
            let n = libc::sendmsg(socket.as_raw_fd(), &msg, flags | libc::MSG_NOSIGNAL);
            if n < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            offset += n as usize;
            (*msg.msg_iov).iov_base = frame[offset..].as_ptr().cast_mut().cast();
            (*msg.msg_iov).iov_len = frame.len() - offset;
            msg.msg_control = std::ptr::null_mut();
            msg.msg_controllen = 0;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// C ABI surface for the HTTP listen sites. These remain aligned with
// perry-ffi's helpers and `perry_cluster_worker_listening`.
// ---------------------------------------------------------------------------

#[cfg(unix)]
unsafe fn read_host(ptr: *const u8, len: u32) -> String {
    if ptr.is_null() || len == 0 {
        String::new()
    } else {
        String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len as usize)).into_owned()
    }
}

/// 1 when this worker uses SCHED_RR, else 0. Always 0 off Unix.
#[unsafe(no_mangle)]
pub extern "C" fn perry_cluster_worker_sched_is_rr() -> i32 {
    #[cfg(unix)]
    {
        if crate::cluster::is_cluster_worker() && worker_sched_is_rr() {
            return 1;
        }
    }
    0
}

/// queryServer round-trip → resolved port, or -1 on timeout/failure/non-unix.
/// `mode` is a [`ListenMode`].
#[unsafe(no_mangle)]
pub extern "C" fn perry_cluster_worker_query_listen(
    host_ptr: *const u8,
    host_len: u32,
    port: i32,
    address_type: i32,
    mode: i32,
) -> i32 {
    #[cfg(unix)]
    {
        if !crate::cluster::is_cluster_worker() {
            return -1;
        }
        let host = unsafe { read_host(host_ptr, host_len) };
        match worker_query_listen(&host, port, address_type, ListenMode::from_bits(mode)) {
            Some(p) => p as i32,
            None => -1,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (host_ptr, host_len, port, address_type, mode);
        -1
    }
}

/// Block for the next SCHED_RR connection fd for `key_id`; -1 on channel close.
#[unsafe(no_mangle)]
pub extern "C" fn perry_cluster_worker_recv_fd(key_id: u32) -> i32 {
    #[cfg(unix)]
    {
        worker_recv_fd(key_id) as i32
    }
    #[cfg(not(unix))]
    {
        let _ = key_id;
        -1
    }
}

/// Stable routing key id for a resolved address (matches the primary's tag).
#[unsafe(no_mangle)]
pub extern "C" fn perry_cluster_compute_key_id(
    host_ptr: *const u8,
    host_len: u32,
    port: i32,
    address_type: i32,
) -> u32 {
    #[cfg(unix)]
    {
        let host = unsafe { read_host(host_ptr, host_len) };
        compute_key_id(&host, port.max(0) as u16, address_type)
    }
    #[cfg(not(unix))]
    {
        let _ = (host_ptr, host_len, port, address_type);
        0
    }
}
