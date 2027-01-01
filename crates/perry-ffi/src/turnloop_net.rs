//! turnloop P1 networking, for native bindings (`node:net` and friends).
//!
//! A binding crate is a separately linked `staticlib` whose only Cargo
//! dependency is this one, so it cannot hold a `&mut turnloop::Loop`. The
//! runtime owns the agent's loop and exposes every submission as a C-ABI
//! function (`perry-runtime/src/turnloop_net/abi.rs`); this module is the safe
//! Rust face of that, exactly as [`crate::event_pump`] is for the wait driver.
//!
//! # The coexistence rule
//!
//! [`available`] answers whether this thread may use turnloop at all. It is
//! false on a `worker_threads` agent (which has no loop until P3/P4), and on
//! a host where loop creation failed. A binding that gets `false` must keep
//! its existing transport for that socket.
//! **A socket belongs to one transport for its whole life** — there is no
//! handover, so a binding must decide once, at creation.
//!
//! # Buffers and the GC
//!
//! [`write`] copies the caller's bytes before returning, and a read's bytes
//! are borrowed only for the duration of the sink call. Nothing the binding
//! owns — and in particular nothing on the JS heap — is retained by the
//! driver, so there is no buffer to root across a collection and no GC root
//! scanner to register for the I/O path. The binding's JS-side records
//! (listener closures, write callbacks) are unaffected and keep their existing
//! scanner.

#[cfg(any(not(test), feature = "runtime-link"))]
use std::sync::atomic::{AtomicBool, Ordering};

/// Completion kind: a client socket finished connecting.
pub const NET_CONNECT: i32 = 1;
/// Completion kind: a listener produced a connection (`conn` names it).
pub const NET_ACCEPT: i32 = 2;
/// Completion kind: bytes arrived.
pub const NET_DATA: i32 = 3;
/// Completion kind: the peer closed its write side (readable EOF).
pub const NET_EOF: i32 = 4;
/// Completion kind: a write completed.
pub const NET_WROTE: i32 = 5;
/// Completion kind: the write-side shutdown from `end()` completed.
pub const NET_SHUTDOWN: i32 = 6;
/// Completion kind: the handle's final completion.
pub const NET_CLOSED: i32 = 7;
/// Completion kind: an operation failed.
pub const NET_ERROR: i32 = 8;
/// Completion kind: a subsystem-owned deadline expired (P5); `id` names it.
pub const NET_TIMER: i32 = 9;
/// Completion kind: a link connect resolved its hostname; `data` holds the
/// addresses as text, one per line.
pub const NET_LOOKUP: i32 = 10;
/// Completion kind: a multi-address connect started (`user` 0), failed (1)
/// or timed out (2) an attempt; `data` holds the address, `conn` the port.
pub const NET_ATTEMPT: i32 = 11;
/// [`NET_ATTEMPT`] kind: an attempt started.
pub const NET_ATTEMPT_START: u64 = 0;
/// [`NET_ATTEMPT`] kind: an attempt failed.
pub const NET_ATTEMPT_FAILED: u64 = 1;
/// [`NET_ATTEMPT`] kind: an attempt timed out.
pub const NET_ATTEMPT_TIMEOUT: u64 = 2;
/// `NetCompletion::flags`: a link route's completion (`id` is an owner link).
pub const NET_FLAG_LINK: i32 = 1;
/// A link `Closed` for an earlier handle of a reopened, OPEN cell. Emit only
/// the terminal event; do not mark the new transport closed.
pub const NET_FLAG_STALE: i32 = 2;
/// A link `Closed` lends its generational driver handle as four u32s
/// ([`NetCompletion::closed_handle_parts`]).
pub const NET_FLAG_HANDLE_PARTS: i32 = 4;
/// TLS plaintext, already decoded, on the socket's current link route.
pub const NET_FLAG_PLAINTEXT: i32 = 8;
/// A `Wrote` for a write the kernel took whole when the caller wrote it
/// (Node's `req.async === false`): its callback runs as a `TickObject`.
pub const NET_FLAG_SYNC_WRITE: i32 = 16;
/// A `Closed` delivered during agent teardown: release the id, but run no
/// JS, because the thread is going away.
pub const NET_FLAG_TEARDOWN: i32 = 32;

/// This module's view of the runtime's completion record.
///
/// Layout-checked against the runtime's own definition at
/// [`register_sink`] time, so the two cannot drift silently.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NetCompletion {
    /// One of the `NET_*` constants.
    pub kind: i32,
    /// Node's `err.errno` (negated OS code); zero when not an error.
    pub errno: i32,
    /// Nonzero when the operation that produced this will produce no more.
    pub terminal: i32,
    /// [`NET_FLAG_LINK`] on a link route's completions; zero otherwise.
    pub flags: i32,
    /// The socket or listener this concerns. On a link route: its owner link
    /// ([`NetCompletion::link`]).
    pub id: i64,
    /// For [`NET_ACCEPT`], the accepted connection's id; else zero. On a link
    /// route: an install slot for [`link_install_accepted`], valid during the
    /// sink call only.
    pub conn: i64,
    /// The write/end completion token the caller supplied; zero if none.
    pub user: u64,
    /// Bytes read or written.
    pub len: usize,
    /// Bytes still queued on the socket's write side.
    pub queued: usize,
    /// Read payload, valid only until the sink returns.
    pub data: *const u8,
    /// Node error code, not NUL-terminated.
    pub code: *const u8,
    /// Length of `code`.
    pub code_len: usize,
    /// Node `syscall` name, not NUL-terminated.
    pub syscall: *const u8,
    /// Length of `syscall`.
    pub syscall_len: usize,
}

impl NetCompletion {
    /// The closing driver handle's owner/key (low/high u32s), for callback
    /// context kept in the owner's JS state. No id is minted.
    ///
    /// # Safety
    /// Only during the sink call receiving this runtime completion.
    pub unsafe fn closed_handle_parts(&self) -> Option<[u32; 4]> {
        unsafe {
            if self.kind != NET_CLOSED
                || self.flags & NET_FLAG_HANDLE_PARTS == 0
                || self.data.is_null()
                || self.len != std::mem::size_of::<[u32; 4]>()
            {
                return None;
            }
            Some(std::ptr::read_unaligned(self.data.cast::<[u32; 4]>()))
        }
    }

    /// The payload this completion is for, on a link route.
    pub fn link(&self) -> Option<crate::native_payload::OwnerLink> {
        (self.flags & NET_FLAG_LINK != 0 && self.id != 0).then(|| {
            // SAFETY: the runtime put a cell address from `owner_link` here.
            unsafe { crate::native_payload::OwnerLink::from_raw(self.id as usize) }
        })
    }

    /// Borrow the read payload.
    ///
    /// # Safety
    /// Only valid inside the sink call that received this completion: the
    /// bytes live in a pooled buffer the runtime reclaims afterwards.
    pub unsafe fn bytes(&self) -> &[u8] {
        if self.data.is_null() || self.len == 0 {
            return &[];
        }
        // SAFETY: the caller promises to be inside the sink invocation.
        unsafe { std::slice::from_raw_parts(self.data, self.len) }
    }

    /// Borrow the Node error code (`"ECONNRESET"`), if this is an error.
    ///
    /// # Safety
    /// See [`NetCompletion::bytes`]; in practice this points at `'static`
    /// string data in the runtime image.
    pub unsafe fn code(&self) -> Option<&str> {
        if self.code.is_null() || self.code_len == 0 {
            return None;
        }
        // SAFETY: the runtime always builds this from a `&'static str`.
        unsafe { std::str::from_utf8(std::slice::from_raw_parts(self.code, self.code_len)).ok() }
    }

    /// Borrow the Node `syscall` name (`"read"`), if this is an error.
    ///
    /// # Safety
    /// See [`NetCompletion::code`].
    pub unsafe fn syscall(&self) -> Option<&str> {
        if self.syscall.is_null() || self.syscall_len == 0 {
            return None;
        }
        // SAFETY: the runtime always builds this from a `&'static str`.
        unsafe {
            std::str::from_utf8(std::slice::from_raw_parts(self.syscall, self.syscall_len)).ok()
        }
    }
}

/// Out-parameter the runtime fills when a submission fails before any
/// completion exists.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RawNetError {
    code: *const u8,
    code_len: usize,
    syscall: *const u8,
    syscall_len: usize,
    errno: i32,
}

impl RawNetError {
    #[cfg(any(not(test), feature = "runtime-link"))]
    fn blank() -> Self {
        Self {
            code: std::ptr::null(),
            code_len: 0,
            syscall: std::ptr::null(),
            syscall_len: 0,
            errno: 0,
        }
    }
}

/// A failed submission, in the shape Node reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetError {
    /// Node's `err.code`, e.g. `"EADDRINUSE"`.
    pub code: String,
    /// Node's `err.syscall`, e.g. `"listen"`.
    pub syscall: String,
    /// Node's `err.errno` (negated OS code); zero when there was none.
    pub errno: i32,
    /// True when this thread simply has no turnloop loop, so the caller must
    /// fall back to its own transport rather than surface an error to JS.
    pub no_loop: bool,
}

impl NetError {
    /// `<syscall> <CODE>` — libuv's message shape, which Node keeps for socket
    /// errors.
    pub fn message(&self) -> String {
        if self.syscall.is_empty() {
            self.code.clone()
        } else {
            format!("{} {}", self.syscall, self.code)
        }
    }

    #[cfg(any(not(test), feature = "runtime-link"))]
    fn from_raw(raw: RawNetError, no_loop: bool) -> Self {
        // SAFETY: the runtime writes `'static` string data or nulls.
        let read = |ptr: *const u8, len: usize| -> String {
            if ptr.is_null() || len == 0 {
                return String::new();
            }
            unsafe { std::str::from_utf8(std::slice::from_raw_parts(ptr, len)) }
                .unwrap_or("")
                .to_string()
        };
        Self {
            code: read(raw.code, raw.code_len),
            syscall: read(raw.syscall, raw.syscall_len),
            errno: raw.errno,
            no_loop,
        }
    }
}

/// Called once per completion, on the agent thread that owns the loop.
pub type SinkFn = extern "C" fn(*const NetCompletion);
/// Allocates one id for an accepted connection, in the binding's handle space.
pub type AllocFn = extern "C" fn() -> i64;

#[cfg(any(not(test), feature = "runtime-link"))]
unsafe extern "C" {
    fn js_perry_net_available() -> i32;
    fn js_perry_net_abi_layout() -> u64;
    fn js_perry_net_register_sink(subsystem: i32, sink: SinkFn, alloc: AllocFn) -> i32;
    fn js_perry_net_sink_installed(subsystem: i32) -> i32;
    fn js_perry_net_error_from_os(
        os: i32,
        syscall: *const u8,
        syscall_len: usize,
        out: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_errno_for_code(code: *const u8, code_len: usize) -> i32;
    fn js_perry_net_tcp_listen(
        id: i64,
        subsystem: i32,
        host: *const u8,
        host_len: usize,
        port: u16,
        backlog: u32,
        options: i32,
        nodelay: i32,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_pipe_listen(
        id: i64,
        subsystem: i32,
        path: *const u8,
        path_len: usize,
        backlog: u32,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_accept_start(id: i64, err: *mut RawNetError) -> i32;
    fn js_perry_net_tcp_connect(
        id: i64,
        subsystem: i32,
        host: *const u8,
        host_len: usize,
        port: u16,
        nodelay: i32,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_pipe_connect(
        id: i64,
        subsystem: i32,
        path: *const u8,
        path_len: usize,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_read_start(id: i64, err: *mut RawNetError) -> i32;
    #[cfg(any(unix, windows))]
    fn js_perry_net_adopt_stream(
        id: i64,
        subsystem: i32,
        socket: i64,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_timer_arm(id: i64, subsystem: i32, delay_ms: u64, err: *mut RawNetError)
    -> i32;
    fn js_perry_net_timer_cancel(id: i64, err: *mut RawNetError) -> i32;
    fn js_perry_net_timer_park(id: i64, err: *mut RawNetError) -> i32;
    fn js_perry_net_transfer(id: i64, subsystem: i32, err: *mut RawNetError) -> i32;
    fn js_perry_net_write(
        id: i64,
        bytes: *const u8,
        len: usize,
        user: u64,
        out_queued: *mut usize,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_shutdown(id: i64, user: u64, err: *mut RawNetError) -> i32;
    fn js_perry_net_close(id: i64, err: *mut RawNetError) -> i32;
    fn js_perry_net_set_ref(id: i64, referenced: i32) -> i32;
    fn js_perry_net_queued_bytes(id: i64) -> usize;
    fn js_perry_net_is_live(id: i64) -> i32;
    fn js_perry_net_live_handles() -> usize;
    fn js_perry_net_issue_submitted();
    fn js_perry_net_refuse_attempt();
    fn js_perry_net_local_address(
        id: i64,
        out: *mut u8,
        cap: usize,
        out_len: *mut usize,
        out_port: *mut u16,
        out_family: *mut i32,
    ) -> i32;
    fn js_perry_net_peer_address(
        id: i64,
        out: *mut u8,
        cap: usize,
        out_len: *mut usize,
        out_port: *mut u16,
        out_family: *mut i32,
    ) -> i32;
}

// Everything below is reached only when a runtime is linked: a standalone
// `cargo test -p perry-ffi` takes the `runtime_call!` fallback arm on every
// path. Gated so that build is warning-clean too — without this, an isolated
// `cargo check -p perry-ffi --all-targets` is red before anyone touches it,
// and a workspace build hides that because a binding crate's dev-dependency
// unifies `runtime-link` on.
#[cfg(any(not(test), feature = "runtime-link"))]
const OK: i32 = 0;
#[cfg(any(not(test), feature = "runtime-link"))]
const ENOLOOP: i32 = -2;

/// Revision of the ABI this file is written against; must match the runtime's.
const ABI_VERSION: u8 = 3;

fn layout_digest() -> u64 {
    layout_digest_for(TRANSPORT_CORE_WORDS)
}

/// The runtime's `net_abi_layout` expression, over this crate's own structs
/// and block size.
const fn layout_digest_for(core_words: usize) -> u64 {
    use std::mem::{align_of, offset_of, size_of};
    (size_of::<NetCompletion>() as u64 & 0xFFF) << 52
        | (offset_of!(NetCompletion, id) as u64 & 0x3F) << 46
        | (offset_of!(NetCompletion, data) as u64 & 0x7F) << 39
        | (offset_of!(NetCompletion, code) as u64 & 0x7F) << 32
        | (offset_of!(NetCompletion, syscall) as u64 & 0x7F) << 25
        | (align_of::<NetCompletion>() as u64 & 0xF) << 21
        | (core_words as u64 & 0x1FF) << 12
        | (align_of::<TransportCore>() as u64 & 0xF) << 8
        | ABI_VERSION as u64
}

#[cfg(any(not(test), feature = "runtime-link"))]
static REGISTERED: AtomicBool = AtomicBool::new(false);

#[cfg(any(not(test), feature = "runtime-link"))]
fn check(rc: i32, raw: RawNetError) -> Result<(), NetError> {
    match rc {
        OK => Ok(()),
        ENOLOOP => Err(NetError::from_raw(raw, true)),
        _ => Err(NetError::from_raw(raw, false)),
    }
}

/// Whether this thread may put sockets on turnloop for `subsystem`.
///
/// A binding calls this once per socket, at creation, and keeps its legacy
/// transport when it is false. Both halves matter: the thread must own a loop
/// (false on a worker agent), and *this* subsystem's sink must be installed
/// — a binding whose registration was refused by the layout check would
/// otherwise submit work whose completions nothing would deliver.
pub fn available(subsystem: u8) -> bool {
    #[cfg(any(not(test), feature = "runtime-link"))]
    {
        // SAFETY: both are plain predicates in the linked runtime.
        unsafe {
            js_perry_net_available() != 0
                && REGISTERED.load(Ordering::Acquire)
                && js_perry_net_sink_installed(subsystem as i32) != 0
        }
    }
    #[cfg(all(test, not(feature = "runtime-link")))]
    {
        let _ = subsystem;
        false
    }
}

/// Install this binding's completion sink and accepted-connection allocator.
///
/// Returns false — and leaves [`available`] false — when the runtime's
/// completion layout does not match this crate's, which is the drift check
/// described on [`NetCompletion`]. Idempotent.
pub fn register_sink(subsystem: u8, sink: SinkFn, alloc: AllocFn) -> bool {
    #[cfg(any(not(test), feature = "runtime-link"))]
    {
        // SAFETY: both are plain registration calls in the linked runtime.
        let ok = unsafe {
            if js_perry_net_abi_layout() != layout_digest() {
                return false;
            }
            js_perry_net_register_sink(subsystem as i32, sink, alloc) != 0
        };
        if ok {
            REGISTERED.store(true, Ordering::Release);
        }
        ok
    }
    #[cfg(all(test, not(feature = "runtime-link")))]
    {
        let _ = (subsystem, sink, alloc, layout_digest());
        false
    }
}

/// Whether a sink is installed for `subsystem`. A test uses this so a
/// "turnloop carried this" claim cannot pass with nothing listening.
pub fn sink_installed(subsystem: u8) -> bool {
    #[cfg(any(not(test), feature = "runtime-link"))]
    {
        // SAFETY: a plain predicate in the linked runtime.
        unsafe { js_perry_net_sink_installed(subsystem as i32) != 0 }
    }
    #[cfg(all(test, not(feature = "runtime-link")))]
    {
        let _ = subsystem;
        false
    }
}

macro_rules! runtime_call {
    ($body:block, $fallback:expr_2021) => {{
        #[cfg(any(not(test), feature = "runtime-link"))]
        {
            $body
        }
        #[cfg(all(test, not(feature = "runtime-link")))]
        {
            $fallback
        }
    }};
}

/// The error a standalone `perry-ffi` unit test sees: there is no runtime
/// linked, so every submission reports "use your own transport".
#[cfg(all(test, not(feature = "runtime-link")))]
fn unavailable() -> NetError {
    NetError {
        code: "ENOTSUP".to_string(),
        syscall: String::new(),
        errno: 0,
        no_loop: true,
    }
}

/// Who may use the address a listener binds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BindOptions {
    /// Another socket may bind the address too (`SO_REUSEPORT`).
    pub reuse_port: bool,
    /// An IPv6 listener takes no IPv4 client.
    pub ipv6_only: bool,
}

impl BindOptions {
    /// Node's listen flags: 1 for `ipv6Only`, 2 for `reusePort`.
    pub fn from_node_flags(flags: i32) -> Self {
        BindOptions {
            reuse_port: flags & 2 != 0,
            ipv6_only: flags & 1 != 0,
        }
    }

    /// The runtime's `options` argument.
    fn bits(self) -> i32 {
        i32::from(self.reuse_port) | i32::from(self.ipv6_only) << 1
    }
}

/// The value of `reuse_port`.
impl From<bool> for BindOptions {
    fn from(reuse_port: bool) -> Self {
        BindOptions {
            reuse_port,
            ipv6_only: false,
        }
    }
}

/// Bind and listen on `host:port`. Synchronous: a bind failure is reported
/// here, not as a completion.
/// `nodelay` is applied by the accepting loop to **every** connection this
/// listener accepts, before its completion reaches the binding — which is where
/// Node applies `noDelay`, a server option rather than a per-socket one.
pub fn tcp_listen(
    id: i64,
    subsystem: u8,
    host: &str,
    port: u16,
    backlog: u32,
    options: impl Into<BindOptions>,
    nodelay: bool,
) -> Result<(), NetError> {
    let options = options.into().bits();
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `host` is a live UTF-8 slice; `raw` is writable.
            let rc = unsafe {
                js_perry_net_tcp_listen(
                    id,
                    subsystem as i32,
                    host.as_ptr(),
                    host.len(),
                    port,
                    backlog,
                    options,
                    i32::from(nodelay),
                    &mut raw,
                )
            };
            check(rc, raw)
        },
        {
            let _ = (id, subsystem, host, port, backlog, options, nodelay);
            Err(unavailable())
        }
    )
}

/// Bind and listen on a Unix-domain socket path or a Windows named pipe.
pub fn pipe_listen(id: i64, subsystem: u8, path: &str, backlog: u32) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `path` is a live UTF-8 slice; `raw` is writable.
            let rc = unsafe {
                js_perry_net_pipe_listen(
                    id,
                    subsystem as i32,
                    path.as_ptr(),
                    path.len(),
                    backlog,
                    &mut raw,
                )
            };
            check(rc, raw)
        },
        {
            let _ = (id, subsystem, path, backlog);
            Err(unavailable())
        }
    )
}

/// Start multishot accept on a listener.
pub fn accept_start(id: i64) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `raw` is writable.
            let rc = unsafe { js_perry_net_accept_start(id, &mut raw) };
            check(rc, raw)
        },
        {
            let _ = id;
            Err(unavailable())
        }
    )
}

/// Connect a TCP client socket, resolving a hostname off the loop thread.
pub fn tcp_connect(
    id: i64,
    subsystem: u8,
    host: &str,
    port: u16,
    nodelay: bool,
) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `host` is a live UTF-8 slice; `raw` is writable.
            let rc = unsafe {
                js_perry_net_tcp_connect(
                    id,
                    subsystem as i32,
                    host.as_ptr(),
                    host.len(),
                    port,
                    i32::from(nodelay),
                    &mut raw,
                )
            };
            check(rc, raw)
        },
        {
            let _ = (id, subsystem, host, port, nodelay);
            Err(unavailable())
        }
    )
}

/// Connect to a Unix-domain socket path or a Windows named pipe.
pub fn pipe_connect(id: i64, subsystem: u8, path: &str) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `path` is a live UTF-8 slice; `raw` is writable.
            let rc = unsafe {
                js_perry_net_pipe_connect(id, subsystem as i32, path.as_ptr(), path.len(), &mut raw)
            };
            check(rc, raw)
        },
        {
            let _ = (id, subsystem, path);
            Err(unavailable())
        }
    )
}

/// An already-connected stream socket a binding hands to [`adopt_stream`]:
/// a file descriptor on Unix, a `SOCKET` on Windows.
#[cfg(unix)]
pub type AdoptedSocket = std::os::fd::OwnedFd;
/// See the Unix definition.
#[cfg(windows)]
pub type AdoptedSocket = std::os::windows::io::OwnedSocket;

/// Adopt an already-connected stream socket — one some other transport
/// opened — as a connected socket on this thread's loop, under `id`.
///
/// Completions for it go to `subsystem`'s sink exactly as for a socket this
/// loop connected itself; the caller starts reading with [`read_start`].
/// `socket` is **consumed on every outcome**: a refusal (no loop on this
/// thread, a descriptor turnloop cannot adopt) closes it.
#[cfg(any(unix, windows))]
pub fn adopt_stream(id: i64, subsystem: u8, socket: AdoptedSocket) -> Result<(), NetError> {
    #[cfg(unix)]
    let raw = {
        use std::os::fd::IntoRawFd;
        socket.into_raw_fd() as i64
    };
    #[cfg(windows)]
    let raw = {
        use std::os::windows::io::IntoRawSocket;
        socket.into_raw_socket() as i64
    };
    runtime_call!(
        {
            let mut raw_err = RawNetError::blank();
            // SAFETY: `raw` is an owned socket whose ownership the runtime
            // takes on every outcome; `raw_err` is writable.
            let rc = unsafe { js_perry_net_adopt_stream(id, subsystem as i32, raw, &mut raw_err) };
            check(rc, raw_err)
        },
        {
            // No runtime to hand it to: honour the "consumed on every outcome"
            // contract by closing it here.
            // SAFETY (both arms): `raw` came from `into_raw_*` just above and
            // nothing else owns it, so this is its one reconstruction.
            #[cfg(unix)]
            drop(unsafe {
                <std::os::fd::OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(raw as i32)
            });
            #[cfg(windows)]
            drop(unsafe {
                <std::os::windows::io::OwnedSocket as std::os::windows::io::FromRawSocket>::from_raw_socket(raw as u64)
            });
            let _ = (id, subsystem);
            Err(unavailable())
        }
    )
}

/// Start multishot reading on a connected socket.
pub fn read_start(id: i64) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `raw` is writable.
            let rc = unsafe { js_perry_net_read_start(id, &mut raw) };
            check(rc, raw)
        },
        {
            let _ = id;
            Err(unavailable())
        }
    )
}

/// Arm — or move — a one-shot deadline `delay_ms` from now, delivered as a
/// [`NET_TIMER`] completion naming `id` (P5).
///
/// Perry's server timeouts (`keepAliveTimeout`, `headersTimeout`,
/// `requestTimeout`, a TLS handshake deadline) are per-connection deadlines,
/// and a binding has no way to create a JS timer. Arming one here puts it in
/// the loop's `next_deadline()`, so a park that has nothing but an idle
/// keep-alive connection still ends on time. The deadline is unreferenced: it
/// never keeps the process alive by itself.
pub fn timer_arm(id: i64, subsystem: u8, delay_ms: u64) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `raw` is writable.
            let rc = unsafe { js_perry_net_timer_arm(id, subsystem as i32, delay_ms, &mut raw) };
            check(rc, raw)
        },
        {
            let _ = (id, subsystem, delay_ms);
            Err(unavailable())
        }
    )
}

/// Hand a live socket to another subsystem, keeping its id and every
/// outstanding operation (P5).
///
/// This is how an HTTP `'upgrade'` becomes a raw `net.Socket`: the multishot
/// read is not cancelled, so the next byte is delivered straight to the new
/// owner. The old owner hands over whatever it had already buffered itself.
pub fn transfer(id: i64, subsystem: u8) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `raw` is writable.
            let rc = unsafe { js_perry_net_transfer(id, subsystem as i32, &mut raw) };
            check(rc, raw)
        },
        {
            let _ = (id, subsystem);
            Err(unavailable())
        }
    )
}

/// Disarm a deadline while keeping its handle, so the next `timer_arm` for the
/// same id moves the deadline in place instead of building a handle. Idempotent.
pub fn timer_park(id: i64) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `raw` is writable.
            let rc = unsafe { js_perry_net_timer_park(id, &mut raw) };
            check(rc, raw)
        },
        {
            let _ = id;
            Err(unavailable())
        }
    )
}

/// Cancel a deadline. Idempotent: an id with no deadline is not an error.
pub fn timer_cancel(id: i64) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `raw` is writable.
            let rc = unsafe { js_perry_net_timer_cancel(id, &mut raw) };
            check(rc, raw)
        },
        {
            let _ = id;
            Err(unavailable())
        }
    )
}

/// Queue bytes for writing; they are copied before this returns.
///
/// `user` is echoed back on the [`NET_WROTE`] completion, for the binding's
/// write callback. The returned value is the socket's total queued byte count
/// — Node's `writableLength`, and what decides `socket.write()`'s boolean.
pub fn write(id: i64, bytes: &[u8], user: u64) -> Result<usize, NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            let mut queued: usize = 0;
            // SAFETY: `bytes` is a live slice; both out-params are writable.
            let rc = unsafe {
                js_perry_net_write(id, bytes.as_ptr(), bytes.len(), user, &mut queued, &mut raw)
            };
            check(rc, raw).map(|()| queued)
        },
        {
            let _ = (id, bytes, user);
            Err(unavailable())
        }
    )
}

/// Half-close: shut the write side down after queued writes have gone out.
pub fn shutdown(id: i64, user: u64) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `raw` is writable.
            let rc = unsafe { js_perry_net_shutdown(id, user, &mut raw) };
            check(rc, raw)
        },
        {
            let _ = (id, user);
            Err(unavailable())
        }
    )
}

/// Close the handle; a [`NET_CLOSED`] completion follows.
pub fn close(id: i64) -> Result<(), NetError> {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `raw` is writable.
            let rc = unsafe { js_perry_net_close(id, &mut raw) };
            check(rc, raw)
        },
        {
            let _ = id;
            Err(unavailable())
        }
    )
}

/// Node's `ref()`/`unref()` for one handle.
pub fn set_ref(id: i64, referenced: bool) -> bool {
    runtime_call!(
        {
            // SAFETY: a plain setter in the linked runtime.
            unsafe { js_perry_net_set_ref(id, i32::from(referenced)) == OK }
        },
        {
            let _ = (id, referenced);
            false
        }
    )
}

/// Bytes handed to the driver and not yet reported written.
pub fn queued_bytes(id: i64) -> usize {
    runtime_call!(
        {
            // SAFETY: a plain getter in the linked runtime.
            unsafe { js_perry_net_queued_bytes(id) }
        },
        {
            let _ = id;
            0
        }
    )
}

/// Whether `id` names a live turnloop-backed handle on this thread.
pub fn is_live(id: i64) -> bool {
    runtime_call!(
        {
            // SAFETY: a plain predicate in the linked runtime.
            unsafe { js_perry_net_is_live(id) != 0 }
        },
        {
            let _ = id;
            false
        }
    )
}

/// Live turnloop-backed handles on this thread. A test that claims turnloop
/// carried a workload must see this above zero while the workload runs.
pub fn live_handles() -> usize {
    runtime_call!(
        {
            // SAFETY: a plain getter in the linked runtime.
            unsafe { js_perry_net_live_handles() }
        },
        0
    )
}

/// Issue the operations submitted so far, so that a connect is on the wire
/// before the poll phase. Their completions are still dispatched there.
pub fn issue_submitted() {
    runtime_call!(
        {
            // SAFETY: takes no arguments and runs no JS.
            unsafe { js_perry_net_issue_submitted() }
        },
        ()
    )
}

/// Skip the address of the [`NET_ATTEMPT_START`] being delivered: it is never
/// dialed, and the connect goes on with its next address.
pub fn refuse_attempt() {
    runtime_call!(
        {
            // SAFETY: takes no arguments and runs no JS.
            unsafe { js_perry_net_refuse_attempt() }
        },
        ()
    )
}

/// Map an OS error code onto Node's `code`/`errno`/`syscall` triple.
///
/// For the transports P1 did not move: they hold a `std::io::Error` and still
/// have to report the same triple, and a second copy of the table in a binding
/// is how `code` and `errno` come to describe different failures on different
/// platforms.
pub fn error_from_os(os: Option<i32>, syscall: &str) -> NetError {
    runtime_call!(
        {
            let mut raw = RawNetError::blank();
            // SAFETY: `syscall` is a live UTF-8 slice; `raw` is writable.
            unsafe {
                js_perry_net_error_from_os(
                    os.unwrap_or(0),
                    syscall.as_ptr(),
                    syscall.len(),
                    &mut raw,
                )
            };
            NetError::from_raw(raw, false)
        },
        {
            let _ = (os, syscall);
            NetError {
                code: "UNKNOWN".to_string(),
                syscall: syscall.to_string(),
                errno: 0,
                no_loop: false,
            }
        }
    )
}

/// libuv's `err.errno` for a Node error name: the negated OS code on Linux
/// and macOS, libuv's own `-4xxx` number on Windows. Zero when the name is not
/// one this table knows.
pub fn errno_for_code(code: &str) -> i32 {
    runtime_call!(
        {
            // SAFETY: `code` is a live UTF-8 slice.
            unsafe { js_perry_net_errno_for_code(code.as_ptr(), code.len()) }
        },
        {
            let _ = code;
            0
        }
    )
}

/// One endpoint of a socket, as Node reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// Textual IP address, or the empty string for a local (pipe) socket.
    pub address: String,
    /// TCP port, zero for a local socket.
    pub port: u16,
    /// 4 or 6.
    pub family: i32,
}

#[cfg(any(not(test), feature = "runtime-link"))]
fn endpoint(
    id: i64,
    f: unsafe extern "C" fn(i64, *mut u8, usize, *mut usize, *mut u16, *mut i32) -> i32,
) -> Option<Endpoint> {
    // 45 bytes covers the longest textual IPv6 form, plus room to spare.
    let mut buf = [0u8; 64];
    let mut len: usize = 0;
    let mut port: u16 = 0;
    let mut family: i32 = 4;
    // SAFETY: `buf` is writable for its own length and every out-param is a
    // live local.
    let rc = unsafe {
        f(
            id,
            buf.as_mut_ptr(),
            buf.len(),
            &mut len,
            &mut port,
            &mut family,
        )
    };
    if rc != OK {
        return None;
    }
    Some(Endpoint {
        address: String::from_utf8_lossy(&buf[..len]).into_owned(),
        port,
        family,
    })
}

/// `server.address()` / `socket.localAddress`.
pub fn local_address(id: i64) -> Option<Endpoint> {
    runtime_call!({ endpoint(id, js_perry_net_local_address) }, {
        let _ = id;
        None
    })
}

/// `socket.remoteAddress`.
pub fn peer_address(id: i64) -> Option<Endpoint> {
    runtime_call!({ endpoint(id, js_perry_net_peer_address) }, {
        let _ = id;
        None
    })
}

// ── Link routes (NET-TRANSPORT-DESIGN P0) ───────────────────────────────────
//
// A converted binding owns each socket in a native payload
// (`crate::native_payload`): its payload type is `TransportPayload<E>`, the
// runtime's transport state first and the binding's own fields after it. Every
// call names the socket by `(&mut payload.core, owner_link)` instead of an id;
// every completion's `id` is that owner link ([`NetCompletion::link`]). While
// the driver owes a terminal completion (a handle's close, a resolve, a
// deadline) the payload's cell is pinned, so a listening server or open socket
// with no JS reference lives until it is closed, as in Node.

/// Words of the opaque block that holds the runtime's transport state. Part of
/// the ABI digest: a runtime with another block size refuses this binding.
#[cfg(not(windows))]
pub const TRANSPORT_CORE_WORDS: usize = 39;
/// See the non-Windows definition.
#[cfg(windows)]
pub const TRANSPORT_CORE_WORDS: usize = 48;

/// The runtime's transport state for one socket or listener, held inline in
/// the binding's payload (one allocation per socket). Opaque: only the
/// runtime reads it. Dropping it frees memory only.
#[repr(C, align(8))]
pub struct TransportCore {
    // Rust may leave struct padding and reserved tail words uninitialized.
    // The binding never reads words; MaybeUninit makes moving the opaque
    // storage valid without pretending those bytes are initialized integers.
    words: [std::mem::MaybeUninit<u64>; TRANSPORT_CORE_WORDS],
}

impl TransportCore {
    /// An idle core whose completions go to the link sink `route`.
    pub fn new(route: u8) -> Self {
        let mut core = std::mem::MaybeUninit::<Self>::uninit();
        runtime_call!(
            {
                // Refuse a different block layout BEFORE the runtime writes it.
                assert!(
                    unsafe { js_perry_net_abi_layout() == layout_digest() }
                        && crate::native_payload::abi_matches(),
                    "transport core ABI mismatch"
                );
                // SAFETY: `core` is writable for the whole block and 8-aligned.
                let rc =
                    unsafe { js_perry_net_core_init(core.as_mut_ptr().cast(), i32::from(route)) };
                assert_eq!(rc, OK, "link route {route} is outside the sink table");
                // SAFETY: runtime fields are initialized; padding/reserved bytes
                // remain valid MaybeUninit storage and are never read here.
                unsafe { core.assume_init() }
            },
            {
                let _ = route;
                // SAFETY: an all-zero block; the fallback build never reads it.
                unsafe {
                    core.as_mut_ptr().write_bytes(0, 1);
                    core.assume_init()
                }
            }
        )
    }

    fn raw(&mut self) -> *mut std::ffi::c_void {
        (self as *mut Self).cast()
    }
}

impl Drop for TransportCore {
    fn drop(&mut self) {
        runtime_call!(
            {
                // SAFETY: initialized by `new`, dropped exactly once.
                unsafe { js_perry_net_core_drop(self.raw()) }
            },
            {}
        )
    }
}

/// A family payload that owns a transport: the core first (the runtime reads
/// it at offset 0 of the payload a link names), then the binding's fields.
#[repr(C)]
pub struct TransportPayload<E> {
    /// The runtime's transport state.
    pub core: TransportCore,
    /// The binding's own fields.
    pub ext: E,
}
/// A transport: a descriptor, TLS state and the driver's records.
impl<E: 'static> crate::native_stream::Payload for TransportPayload<E> {
    const RELEASE: crate::native_stream::ReleaseKind = crate::native_stream::ReleaseKind::Foreign;
}

impl<E> TransportPayload<E> {
    /// An idle transport for the link sink `route`, plus the binding's fields.
    pub fn new(route: u8, ext: E) -> Self {
        Self {
            core: TransportCore::new(route),
            ext,
        }
    }
}

use crate::native_payload::OwnerLink;

#[cfg(any(not(test), feature = "runtime-link"))]
unsafe extern "C" {
    fn js_perry_net_register_link_sink(subsystem: i32, sink: SinkFn) -> i32;
    fn js_perry_net_link_set_route(
        core: *mut std::ffi::c_void,
        link: usize,
        route: i32,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_core_init(core: *mut std::ffi::c_void, route: i32) -> i32;
    fn js_perry_net_core_drop(core: *mut std::ffi::c_void);
    fn js_perry_net_link_tcp_listen(
        core: *mut std::ffi::c_void,
        link: usize,
        host: *const u8,
        host_len: usize,
        port: u16,
        backlog: u32,
        options: i32,
        nodelay: i32,
        err: *mut RawNetError,
    ) -> i32;
    #[cfg(any(unix, windows))]
    fn js_perry_net_link_cluster_listen(
        core: *mut std::ffi::c_void,
        link: usize,
        host: *const u8,
        host_len: usize,
        port: u16,
        backlog: u32,
        options: i32,
        nodelay: i32,
        token: *mut *mut std::ffi::c_void,
        bytes: *mut usize,
        err: *mut RawNetError,
    ) -> i32;
    #[cfg(any(unix, windows))]
    fn js_perry_net_cluster_listener_release(token: *mut std::ffi::c_void);
    #[cfg(any(unix, windows))]
    fn js_perry_net_cluster_listener_drop(token: *mut std::ffi::c_void);
    fn js_perry_net_link_pipe_listen(
        core: *mut std::ffi::c_void,
        link: usize,
        path: *const u8,
        path_len: usize,
        backlog: u32,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_accept_start(
        core: *mut std::ffi::c_void,
        link: usize,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_install_accepted(
        core: *mut std::ffi::c_void,
        link: usize,
        completion: *const NetCompletion,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_tcp_connect(
        core: *mut std::ffi::c_void,
        link: usize,
        host: *const u8,
        host_len: usize,
        port: u16,
        nodelay: i32,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_tcp_connect_pending(
        core: *mut std::ffi::c_void,
        link: usize,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_tcp_connect_addrs(
        core: *mut std::ffi::c_void,
        link: usize,
        addrs: *const RawSocketAddr,
        count: usize,
        nodelay: i32,
        attempt_timeout_ms: u32,
        err: *mut RawNetError,
    ) -> i32;

    fn js_perry_net_link_pipe_connect(
        core: *mut std::ffi::c_void,
        link: usize,
        path: *const u8,
        path_len: usize,
        err: *mut RawNetError,
    ) -> i32;
    #[cfg(any(unix, windows))]
    fn js_perry_net_link_adopt_stream(
        core: *mut std::ffi::c_void,
        link: usize,
        socket: i64,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_adopt_descriptor(
        core: *mut std::ffi::c_void,
        link: usize,
        fd: i32,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_listen_descriptor(
        core: *mut std::ffi::c_void,
        link: usize,
        fd: i32,
        backlog: u32,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_read_start(
        core: *mut std::ffi::c_void,
        link: usize,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_read_stop(
        core: *mut std::ffi::c_void,
        link: usize,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_write(
        core: *mut std::ffi::c_void,
        link: usize,
        head: *const u8,
        head_len: usize,
        bytes: *const u8,
        len: usize,
        user: u64,
        out_queued: *mut usize,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_shutdown(
        core: *mut std::ffi::c_void,
        link: usize,
        user: u64,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_close(
        core: *mut std::ffi::c_void,
        link: usize,
        out_closed: *mut i32,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_set_ref(core: *mut std::ffi::c_void, link: usize, referenced: i32) -> i32;
    fn js_perry_net_link_queued_bytes(core: *mut std::ffi::c_void, link: usize) -> usize;
    fn js_perry_net_link_has_pending_read(core: *mut std::ffi::c_void, link: usize) -> i32;
    fn js_perry_net_link_discard_unread(core: *mut std::ffi::c_void, link: usize);
    fn js_perry_net_link_reset_on_close(core: *mut std::ffi::c_void, link: usize) -> i32;
    fn js_perry_net_link_deadline_arm(
        core: *mut std::ffi::c_void,
        link: usize,
        delay_ms: u64,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_deadline_park(
        core: *mut std::ffi::c_void,
        link: usize,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_link_deadline_cancel(
        core: *mut std::ffi::c_void,
        link: usize,
        err: *mut RawNetError,
    ) -> i32;
    fn js_perry_net_accepted_local_address(
        slot: i64,
        out: *mut u8,
        cap: usize,
        out_len: *mut usize,
        out_port: *mut u16,
        out_family: *mut i32,
    ) -> i32;
    fn js_perry_net_accepted_peer_address(
        slot: i64,
        out: *mut u8,
        cap: usize,
        out_len: *mut usize,
        out_port: *mut u16,
        out_family: *mut i32,
    ) -> i32;
    fn js_perry_net_link_local_address(
        core: *mut std::ffi::c_void,
        link: usize,
        out: *mut u8,
        cap: usize,
        out_len: *mut usize,
        out_port: *mut u16,
        out_family: *mut i32,
    ) -> i32;
    fn js_perry_net_link_peer_address(
        core: *mut std::ffi::c_void,
        link: usize,
        out: *mut u8,
        cap: usize,
        out_len: *mut usize,
        out_port: *mut u16,
        out_family: *mut i32,
    ) -> i32;
}

/// The addresses for a server's TCP `drop` event without installing a Socket.
///
/// # Safety
/// `event` must be a live link accept completion, before `link_install_accepted`.
pub unsafe fn accepted_addresses(event: &NetCompletion) -> Option<(Endpoint, Endpoint)> {
    runtime_call!(
        {
            Some((
                endpoint(event.conn, js_perry_net_accepted_local_address)?,
                endpoint(event.conn, js_perry_net_accepted_peer_address)?,
            ))
        },
        {
            let _ = event;
            None
        }
    )
}

/// Install a link-routed binding's completion sink (no id allocator: the sink
/// allocates the payload of an accepted connection itself and calls
/// [`link_install_accepted`]). Refused, leaving the route unusable, when the
/// runtime's completion or core layout differs from this crate's.
pub fn register_link_sink(subsystem: u8, sink: SinkFn) -> bool {
    runtime_call!(
        {
            // SAFETY: plain registration calls in the linked runtime.
            let ok = unsafe {
                if js_perry_net_abi_layout() != layout_digest()
                    || !crate::native_payload::abi_matches()
                {
                    return false;
                }
                js_perry_net_register_link_sink(i32::from(subsystem), sink) != 0
            };
            if ok {
                REGISTERED.store(true, Ordering::Release);
            }
            ok
        },
        {
            let _ = (subsystem, sink, layout_digest());
            false
        }
    )
}

/// Run one link call with an error out-param.
#[cfg(any(not(test), feature = "runtime-link"))]
fn link_call(f: impl FnOnce(*mut RawNetError) -> i32) -> Result<(), NetError> {
    let mut raw = RawNetError::blank();
    let rc = f(&mut raw);
    check(rc, raw)
}

/// Bind and listen on `host:port` (link form of [`tcp_listen`]). The handle
/// pins the payload until its close completes.
pub fn link_tcp_listen(
    core: &mut TransportCore,
    link: OwnerLink,
    host: &str,
    port: u16,
    backlog: u32,
    options: impl Into<BindOptions>,
    nodelay: bool,
) -> Result<(), NetError> {
    let options = options.into().bits();
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_tcp_listen(
                    core.raw(),
                    link.raw(),
                    host.as_ptr(),
                    host.len(),
                    port,
                    backlog,
                    options,
                    i32::from(nodelay),
                    err,
                )
            })
        },
        {
            let _ = (core, link, host, port, backlog, options, nodelay);
            Err(unavailable())
        }
    )
}

/// One worker query. The server payload owns this unique registration, which holds no JS values, for the lifetime of its current listener.
#[cfg(any(unix, windows))]
pub struct ClusterRegistration {
    pointer: std::ptr::NonNull<std::ffi::c_void>,
    /// Native registration bytes charged to the owning payload.
    pub retained_bytes: usize,
}

#[cfg(any(unix, windows))]
impl ClusterRegistration {
    /// Release this listener index and its membership in the primary listen group.
    pub fn release(self) {
        let token = std::mem::ManuallyDrop::new(self);
        // SAFETY: explicit close consumes the only owner before the payload is dropped.
        runtime_call!(
            { unsafe { js_perry_net_cluster_listener_release(token.pointer.as_ptr()) } },
            {
                let _ = token;
            }
        );
    }
}

#[cfg(any(unix, windows))]
impl Drop for ClusterRegistration {
    fn drop(&mut self) {
        // SAFETY: teardown only deallocates Rust memory. The worker's exit
        // retires primary membership, and its module owns the GC state.
        runtime_call!(
            { unsafe { js_perry_net_cluster_listener_drop(self.pointer.as_ptr()) } },
            {}
        );
    }
}

/// Join the primary's shared TCP listen group for this worker.
#[cfg(any(unix, windows))]
pub fn link_cluster_listen(
    core: &mut TransportCore,
    link: OwnerLink,
    host: &str,
    port: u16,
    backlog: u32,
    options: BindOptions,
    nodelay: bool,
) -> Result<ClusterRegistration, NetError> {
    runtime_call!(
        {
            let mut token = std::ptr::null_mut();
            let mut retained_bytes = 0;
            link_call(|err| unsafe {
                js_perry_net_link_cluster_listen(
                    core.raw(),
                    link.raw(),
                    host.as_ptr(),
                    host.len(),
                    port,
                    backlog,
                    options.bits(),
                    i32::from(nodelay),
                    &mut token,
                    &mut retained_bytes,
                    err,
                )
            })?;
            // SAFETY: success transfers the box returned by Box::into_raw.
            Ok(ClusterRegistration {
                pointer: unsafe { std::ptr::NonNull::new_unchecked(token) },
                retained_bytes,
            })
        },
        {
            let _ = (core, link, host, port, backlog, options, nodelay);
            Err(unavailable())
        }
    )
}

/// Listen on a Unix-domain socket path or a Windows named pipe. Unlink the
/// path yourself, synchronously, at close.
pub fn link_pipe_listen(
    core: &mut TransportCore,
    link: OwnerLink,
    path: &str,
    backlog: u32,
) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_pipe_listen(
                    core.raw(),
                    link.raw(),
                    path.as_ptr(),
                    path.len(),
                    backlog,
                    err,
                )
            })
        },
        {
            let _ = (core, link, path, backlog);
            Err(unavailable())
        }
    )
}

/// Start the listener's multishot accept.
pub fn link_accept_start(core: &mut TransportCore, link: OwnerLink) -> Result<(), NetError> {
    runtime_call!(
        { link_call(|err| unsafe { js_perry_net_link_accept_start(core.raw(), link.raw(), err) }) },
        {
            let _ = (core, link);
            Err(unavailable())
        }
    )
}

/// Inside the sink, for a [`NET_ACCEPT`] completion: install the accepted
/// connection into a fresh payload's core. A connection not installed before
/// the sink returns is closed by the runtime.
pub fn link_install_accepted(
    core: &mut TransportCore,
    link: OwnerLink,
    completion: &NetCompletion,
) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_install_accepted(core.raw(), link.raw(), completion, err)
            })
        },
        {
            let _ = (core, link, completion);
            Err(unavailable())
        }
    )
}

/// Connect a TCP client (link form of [`tcp_connect`]).
pub fn link_tcp_connect(
    core: &mut TransportCore,
    link: OwnerLink,
    host: &str,
    port: u16,
    nodelay: bool,
) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_tcp_connect(
                    core.raw(),
                    link.raw(),
                    host.as_ptr(),
                    host.len(),
                    port,
                    i32::from(nodelay),
                    err,
                )
            })
        },
        {
            let _ = (core, link, host, port, nodelay);
            Err(unavailable())
        }
    )
}

/// Begin a TCP connect whose addresses the binding is still resolving: writes
/// and `end()` are held for the attempt [`link_tcp_connect_addrs`] starts.
pub fn link_tcp_connect_pending(core: &mut TransportCore, link: OwnerLink) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_tcp_connect_pending(core.raw(), link.raw(), err)
            })
        },
        {
            let _ = (core, link);
            Err(unavailable())
        }
    )
}

/// The runtime's `PerrySocketAddr`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct RawSocketAddr {
    octets: [u8; 16],
    scope_id: u32,
    port: u16,
}

/// Connect a TCP client to addresses already resolved, tried in order. With
/// `attempt_timeout_ms` and more than one address, a pending attempt gives
/// way to the next when it expires, and each attempt arrives as
/// [`NET_ATTEMPT`]. The first attempt is reported before this returns, so the
/// binding's listeners may run, and close the socket, during the call.
///
/// # Safety
/// `core` is `link`'s live payload core on this thread, and the caller holds
/// no reference into that payload across the call.
pub unsafe fn link_tcp_connect_addrs(
    core: *mut TransportCore,
    link: OwnerLink,
    addrs: &[std::net::SocketAddr],
    nodelay: bool,
    attempt_timeout_ms: u32,
) -> Result<(), NetError> {
    runtime_call!(
        {
            let addrs: Vec<RawSocketAddr> = addrs
                .iter()
                .map(|addr| match addr {
                    std::net::SocketAddr::V4(v4) => RawSocketAddr {
                        octets: v4.ip().to_ipv6_mapped().octets(),
                        scope_id: 0,
                        port: v4.port(),
                    },
                    std::net::SocketAddr::V6(v6) => RawSocketAddr {
                        octets: v6.ip().octets(),
                        scope_id: v6.scope_id(),
                        port: v6.port(),
                    },
                })
                .collect();
            link_call(|err| unsafe {
                js_perry_net_link_tcp_connect_addrs(
                    core.cast(),
                    link.raw(),
                    addrs.as_ptr(),
                    addrs.len(),
                    i32::from(nodelay),
                    attempt_timeout_ms,
                    err,
                )
            })
        },
        {
            let _ = (core, link, addrs, nodelay, attempt_timeout_ms);
            Err(unavailable())
        }
    )
}

/// Connect to a Unix-domain socket or a Windows named pipe.
pub fn link_pipe_connect(
    core: &mut TransportCore,
    link: OwnerLink,
    path: &str,
) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_pipe_connect(
                    core.raw(),
                    link.raw(),
                    path.as_ptr(),
                    path.len(),
                    err,
                )
            })
        },
        {
            let _ = (core, link, path);
            Err(unavailable())
        }
    )
}

/// Adopt an already-connected stream socket; consumed on every outcome.
#[cfg(any(unix, windows))]
pub fn link_adopt_stream(
    core: &mut TransportCore,
    link: OwnerLink,
    socket: AdoptedSocket,
) -> Result<(), NetError> {
    runtime_call!(
        {
            #[cfg(unix)]
            let raw_socket = {
                use std::os::fd::IntoRawFd;
                i64::from(socket.into_raw_fd())
            };
            #[cfg(windows)]
            let raw_socket = {
                use std::os::windows::io::IntoRawSocket;
                socket.into_raw_socket() as i64
            };
            link_call(|err| unsafe {
                js_perry_net_link_adopt_stream(core.raw(), link.raw(), raw_socket, err)
            })
        },
        {
            // Consumed on every outcome: dropping it closes it.
            drop(socket);
            let _ = (core, link);
            Err(unavailable())
        }
    )
}

/// `new net.Socket({ fd })`: the socket takes ownership of the program's
/// descriptor `fd` as its open stream; closing the socket closes it.
pub fn link_adopt_descriptor(
    core: &mut TransportCore,
    link: OwnerLink,
    fd: i32,
) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_adopt_descriptor(core.raw(), link.raw(), fd, err)
            })
        },
        {
            let _ = (core, link, fd);
            Err(unavailable())
        }
    )
}

/// `server.listen({ fd })`: listen on the program's socket `fd`, which the
/// server owns from then on. `EINVAL` for anything else, and on Windows.
pub fn link_listen_descriptor(
    core: &mut TransportCore,
    link: OwnerLink,
    fd: i32,
    backlog: u32,
) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_listen_descriptor(core.raw(), link.raw(), fd, backlog, err)
            })
        },
        {
            let _ = (core, link, fd, backlog);
            Err(unavailable())
        }
    )
}

/// Start the multishot read.
pub fn link_read_start(core: &mut TransportCore, link: OwnerLink) -> Result<(), NetError> {
    runtime_call!(
        { link_call(|err| unsafe { js_perry_net_link_read_start(core.raw(), link.raw(), err) }) },
        {
            let _ = (core, link);
            Err(unavailable())
        }
    )
}

/// Stop the multishot read until [`link_read_start`].
pub fn link_read_stop(core: &mut TransportCore, link: OwnerLink) -> Result<(), NetError> {
    runtime_call!(
        { link_call(|err| unsafe { js_perry_net_link_read_stop(core.raw(), link.raw(), err) }) },
        {
            let _ = (core, link);
            Err(unavailable())
        }
    )
}

/// Write `head` and `bytes` behind it as one write; what the kernel does not
/// take at once is copied. Returns the socket's total queued bytes.
pub fn link_write(
    core: &mut TransportCore,
    link: OwnerLink,
    head: &[u8],
    bytes: &[u8],
    user: u64,
) -> Result<usize, NetError> {
    runtime_call!(
        {
            let mut queued = 0usize;
            link_call(|err| unsafe {
                js_perry_net_link_write(
                    core.raw(),
                    link.raw(),
                    head.as_ptr(),
                    head.len(),
                    bytes.as_ptr(),
                    bytes.len(),
                    user,
                    &mut queued,
                    err,
                )
            })
            .map(|()| queued)
        },
        {
            let _ = (core, link, head, bytes, user);
            Err(unavailable())
        }
    )
}

/// `end()`: shut the write side down behind the queued writes.
pub fn link_shutdown(core: &mut TransportCore, link: OwnerLink, user: u64) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_shutdown(core.raw(), link.raw(), user, err)
            })
        },
        {
            let _ = (core, link, user);
            Err(unavailable())
        }
    )
}

/// Release the transport: the handle moves into the driver's close, the
/// deadline and a pending resolve go with it. `Ok(true)`: a [`NET_CLOSED`]
/// for this link follows, without handle parts for a connect still resolving;
/// `Ok(false)`: there was neither a handle nor a connect, so a binding that
/// owes a `close` event schedules it itself. Then release the payload
/// (`native_payload::close`); never close from `Drop`.
pub fn link_close(core: &mut TransportCore, link: OwnerLink) -> Result<bool, NetError> {
    runtime_call!(
        {
            let mut closed = 0i32;
            link_call(|err| unsafe {
                js_perry_net_link_close(core.raw(), link.raw(), &mut closed, err)
            })
            .map(|()| closed != 0)
        },
        {
            let _ = (core, link);
            Err(unavailable())
        }
    )
}

/// Node's `ref()`/`unref()`; remembered for handles installed later.
pub fn link_set_ref(core: &mut TransportCore, link: OwnerLink, referenced: bool) -> bool {
    runtime_call!(
        {
            // SAFETY: `core`/`link` name one payload of this thread.
            unsafe {
                js_perry_net_link_set_ref(core.raw(), link.raw(), i32::from(referenced)) == OK
            }
        },
        {
            let _ = (core, link, referenced);
            false
        }
    )
}

/// Make the close of this TCP connection discard unsent bytes and send RST.
/// `false` when there is no connection or the platform refuses.
pub fn link_reset_on_close(core: &mut TransportCore, link: OwnerLink) -> bool {
    runtime_call!(
        {
            // SAFETY: `core`/`link` name one payload of this thread.
            unsafe { js_perry_net_link_reset_on_close(core.raw(), link.raw()) == OK }
        },
        {
            let _ = (core, link);
            false
        }
    )
}

/// Drop what the peer sent, before a close whose last bytes it has to get.
pub fn link_discard_unread(core: &mut TransportCore, link: OwnerLink) {
    runtime_call!(
        {
            // SAFETY: `core`/`link` name one payload of this thread.
            unsafe { js_perry_net_link_discard_unread(core.raw(), link.raw()) }
        },
        {
            let _ = (core, link);
        }
    )
}

/// Bytes accepted and not yet reported written (`writableLength`).
pub fn link_queued_bytes(core: &mut TransportCore, link: OwnerLink) -> usize {
    runtime_call!(
        {
            // SAFETY: `core`/`link` name one payload of this thread.
            unsafe { js_perry_net_link_queued_bytes(core.raw(), link.raw()) }
        },
        {
            let _ = (core, link);
            0
        }
    )
}

/// Whether data, an end or a failure waits to be read from this connection.
pub fn link_has_pending_read(core: &mut TransportCore, link: OwnerLink) -> bool {
    runtime_call!(
        {
            // SAFETY: `core`/`link` name one payload of this thread.
            unsafe { js_perry_net_link_has_pending_read(core.raw(), link.raw()) != 0 }
        },
        {
            let _ = (core, link);
            false
        }
    )
}

/// Arm or move the socket's deadline; its expiry arrives as [`NET_TIMER`].
pub fn link_deadline_arm(
    core: &mut TransportCore,
    link: OwnerLink,
    delay_ms: u64,
) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_deadline_arm(core.raw(), link.raw(), delay_ms, err)
            })
        },
        {
            let _ = (core, link, delay_ms);
            Err(unavailable())
        }
    )
}

/// Disarm the deadline, keeping its handle for a cheap re-arm.
pub fn link_deadline_park(core: &mut TransportCore, link: OwnerLink) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe { js_perry_net_link_deadline_park(core.raw(), link.raw(), err) })
        },
        {
            let _ = (core, link);
            Err(unavailable())
        }
    )
}

/// Cancel the deadline. Idempotent.
pub fn link_deadline_cancel(core: &mut TransportCore, link: OwnerLink) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_deadline_cancel(core.raw(), link.raw(), err)
            })
        },
        {
            let _ = (core, link);
            Err(unavailable())
        }
    )
}

#[cfg(any(not(test), feature = "runtime-link"))]
fn link_endpoint(
    core: &mut TransportCore,
    link: OwnerLink,
    f: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        usize,
        *mut u8,
        usize,
        *mut usize,
        *mut u16,
        *mut i32,
    ) -> i32,
) -> Option<Endpoint> {
    let mut buf = [0u8; 64];
    let mut len: usize = 0;
    let mut port: u16 = 0;
    let mut family: i32 = 4;
    // SAFETY: `buf` is writable for its own length and every out-param is a
    // live local.
    let rc = unsafe {
        f(
            core.raw(),
            link.raw(),
            buf.as_mut_ptr(),
            buf.len(),
            &mut len,
            &mut port,
            &mut family,
        )
    };
    if rc != OK {
        return None;
    }
    Some(Endpoint {
        address: String::from_utf8_lossy(&buf[..len]).into_owned(),
        port,
        family,
    })
}

/// The local endpoint (`server.address()`, `socket.localAddress`).
pub fn link_local_address(core: &mut TransportCore, link: OwnerLink) -> Option<Endpoint> {
    runtime_call!(
        { link_endpoint(core, link, js_perry_net_link_local_address) },
        {
            let _ = (core, link);
            None
        }
    )
}

/// The peer endpoint (`socket.remoteAddress`).
pub fn link_peer_address(core: &mut TransportCore, link: OwnerLink) -> Option<Endpoint> {
    runtime_call!(
        { link_endpoint(core, link, js_perry_net_link_peer_address) },
        {
            let _ = (core, link);
            None
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_digest_changes_when_the_struct_does() {
        // Not a tautology: it pins the field offsets this crate's decoder and
        // the runtime's encoder both depend on. A reordering that keeps the
        // size identical still moves `data`, and that is the drift this digest
        // is here to catch.
        let digest = layout_digest();
        assert_eq!(digest as u8, ABI_VERSION);
        assert_eq!(
            (digest >> 52) as usize,
            std::mem::size_of::<NetCompletion>()
        );
        assert_eq!(
            ((digest >> 39) & 0x7f) as usize,
            std::mem::offset_of!(NetCompletion, data)
        );
        // The opaque core block is part of the contract: a binding built
        // against another block size computes another digest.
        assert_eq!(((digest >> 12) & 0x1ff) as usize, TRANSPORT_CORE_WORDS);
        assert_ne!(digest, layout_digest_for(TRANSPORT_CORE_WORDS + 1));
    }

    /// The runtime and this crate agree on the completion and the core block
    /// (linked runs). Sabotage: change `TRANSPORT_CORE_WORDS` here by one.
    #[cfg(feature = "runtime-link")]
    #[test]
    fn the_runtime_agrees_on_the_completion_and_core_layout() {
        // SAFETY: a plain getter in the linked runtime.
        assert_eq!(unsafe { js_perry_net_abi_layout() }, layout_digest());
    }

    #[test]
    fn an_endpoint_decodes_a_truncated_address_without_panicking() {
        // `write_addr` truncates rather than failing when the buffer is short;
        // the decoder must stay lossy-safe rather than assume valid UTF-8.
        let raw = b"127.0.0.1";
        assert_eq!(String::from_utf8_lossy(&raw[..5]), "127.0");
    }
}

/// Switch a transport's completion sink by storing its route. Outstanding
/// reads retain their original tokens and are neither cancelled nor submitted again.
pub fn link_set_route(
    core: &mut TransportCore,
    link: OwnerLink,
    route: u8,
) -> Result<(), NetError> {
    runtime_call!(
        {
            link_call(|err| unsafe {
                js_perry_net_link_set_route(core.raw(), link.raw(), i32::from(route), err)
            })
        },
        {
            let _ = (core, link, route);
            Err(unavailable())
        }
    )
}

/// An ephemeral copy of the driver's generational handle or pending resolve,
/// for checking the incarnation after JS re-entry. Opaque native data: no JS
/// pointer, ref, id or ownership of the resource.
#[repr(C, align(8))]
#[derive(Clone, Copy)]
pub struct HandleSnapshot {
    words: [std::mem::MaybeUninit<u64>; 4],
}

#[cfg(any(not(test), feature = "runtime-link"))]
unsafe extern "C" {
    fn js_perry_net_link_handle_parts(
        core: *mut std::ffi::c_void,
        link: usize,
        out: *mut u32,
    ) -> i32;
    fn js_perry_net_link_snapshot_handle(
        core: *mut std::ffi::c_void,
        link: usize,
        out: *mut std::ffi::c_void,
    ) -> i32;
    fn js_perry_net_link_handle_matches(
        core: *mut std::ffi::c_void,
        link: usize,
        snapshot: *const std::ffi::c_void,
    ) -> i32;
    fn js_perry_net_link_retained_bytes(core: *mut std::ffi::c_void, link: usize) -> usize;
    fn js_perry_net_link_dispatch_plaintext(
        core: *mut std::ffi::c_void,
        link: usize,
        bytes: *const u8,
        len: usize,
        eof: i32,
        err: *mut RawNetError,
    ) -> i32;
}

/// The installed handle as four u32s.
pub fn link_handle_parts(core: &mut TransportCore, link: OwnerLink) -> Option<[u32; 4]> {
    runtime_call!(
        {
            let mut parts = [0u32; 4];
            (unsafe { js_perry_net_link_handle_parts(core.raw(), link.raw(), parts.as_mut_ptr()) }
                != 0)
                .then_some(parts)
        },
        {
            let _ = (core, link);
            None
        }
    )
}

/// Snapshot the current handle (or pending resolve) before running JS.
pub fn link_snapshot_handle(core: &mut TransportCore, link: OwnerLink) -> Option<HandleSnapshot> {
    runtime_call!(
        {
            let mut snapshot = HandleSnapshot {
                words: [std::mem::MaybeUninit::uninit(); 4],
            };
            (unsafe {
                js_perry_net_link_snapshot_handle(
                    core.raw(),
                    link.raw(),
                    (&mut snapshot as *mut HandleSnapshot).cast(),
                )
            } != 0)
                .then_some(snapshot)
        },
        {
            let _ = (core, link);
            None
        }
    )
}

/// Whether the freshly projected core still holds the snapshot's resource.
pub fn link_handle_matches(
    core: &mut TransportCore,
    link: OwnerLink,
    snapshot: &HandleSnapshot,
) -> bool {
    runtime_call!(
        {
            unsafe {
                js_perry_net_link_handle_matches(
                    core.raw(),
                    link.raw(),
                    (snapshot as *const HandleSnapshot).cast(),
                ) != 0
            }
        },
        {
            let _ = (core, link, snapshot);
            false
        }
    )
}

/// Heap bytes the core owns, for the payload's external-bytes accounting.
pub fn link_retained_bytes(core: &mut TransportCore, link: OwnerLink) -> usize {
    runtime_call!(
        { unsafe { js_perry_net_link_retained_bytes(core.raw(), link.raw()) } },
        {
            let _ = (core, link);
            0
        }
    )
}

/// Deliver decoded TLS plaintext (or EOF) on the core's current route.
///
/// # Safety
/// `core`/`link` name an OPEN payload whose owner is rooted. The sink may run
/// JS: re-project the core afterwards.
pub unsafe fn link_dispatch_plaintext(
    core: *mut TransportCore,
    link: OwnerLink,
    bytes: &[u8],
    eof: bool,
) -> Result<(), NetError> {
    unsafe {
        runtime_call!(
            {
                link_call(|err| {
                    js_perry_net_link_dispatch_plaintext(
                        core.cast(),
                        link.raw(),
                        bytes.as_ptr(),
                        bytes.len(),
                        i32::from(eof),
                        err,
                    )
                })
            },
            {
                let _ = (core, link, bytes, eof);
                Err(unavailable())
            }
        )
    }
}
