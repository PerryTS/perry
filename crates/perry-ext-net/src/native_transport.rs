//! The ordinary Socket transport shared with HTTP and attached protocols.
//!
//! Callers retain sockets, parsers and callbacks as traced JS edges. These
//! functions never reserve an id or translate one to a cell. Core projections
//! are short native borrows; no projection may survive JS, close or reopen.

use crate::{payload_io as io, payload_socket as socket, payload_transport as p};
use perry_ffi::native_payload::{OwnerLink, PayloadMiss};
use perry_ffi::turnloop_net::{self as tl, TransportCore};
use perry_ffi::{JsValue, TransientRootScope, TransientRootedNanbox};

pub const ROUTE: u8 = io::ROUTE;

/// A temporary rooted receiver for a protocol operation. Never put this in
/// a payload or a pending queue. Read `value()` again after allocation or JS.
pub struct RootedSocket {
    root: TransientRootedNanbox,
    incarnation: Option<tl::HandleSnapshot>,
    _scope: TransientRootScope,
}
impl RootedSocket {
    pub fn new(value: f64) -> Self {
        let scope = TransientRootScope::enter();
        let root = scope.root_nanbox(value);
        let incarnation = snapshot(root.get());
        Self {
            root,
            incarnation,
            _scope: scope,
        }
    }
    /// Carry the caller's expected generation without sampling a new one.
    /// Rooting is custody only: each effect must still project and check it.
    pub fn with_snapshot(value: f64, incarnation: tl::HandleSnapshot) -> Self {
        let scope = TransientRootScope::enter();
        let root = scope.root_nanbox(value);
        Self {
            root,
            incarnation: Some(incarnation),
            _scope: scope,
        }
    }
    pub fn value(&self) -> f64 {
        self.root.get()
    }
    pub fn link(&self) -> Result<OwnerLink, PayloadMiss> {
        socket_link(self.value())
    }
    pub fn is_current(&self) -> bool {
        self.incarnation
            .as_ref()
            .is_none_or(|snapshot| matches(self.value(), snapshot))
    }
    /// Execute a callback-free operation against the proven incarnation.
    /// # Safety
    /// f must not allocate JS, invoke JS, close, reopen or retain its arguments.
    pub unsafe fn with_current<R>(
        &self,
        f: impl FnOnce(&mut TransportCore, f64) -> R,
    ) -> Option<R> {
        unsafe {
            let (own, transport) = self.project_current()?;
            Some(f(&mut (*transport.payload).core, own.state))
        }
    }
    /// Root and prove an incoming completion once, then decode plaintext using
    /// that same socket proof for TLS selection, accounting and the deadline.
    /// `None` inside the result asks the caller to consume ciphertext after
    /// this native borrow ends. The returned receiver stays rooted for effects.
    /// # Safety
    /// f must not allocate JS, invoke JS, close, reopen or retain state.
    pub unsafe fn receive<R>(
        value: f64,
        plaintext: bool,
        len: usize,
        f: impl FnOnce(&RootedSocket, f64) -> R,
    ) -> Option<(Self, Option<R>)> {
        unsafe {
            let scope = TransientRootScope::enter();
            let root = scope.root_nanbox(value);
            let (own, transport) = Self::project_windows(root.get())?;
            let incarnation =
                tl::link_snapshot_handle(&mut (*transport.payload).core, transport.link);
            let socket = Self {
                root,
                incarnation,
                _scope: scope,
            };
            let result = if !plaintext && (*transport.payload).ext.tls.is_some() {
                None
            } else {
                let payload = &mut *own.payload;
                payload.ext.bytes_read = payload.ext.bytes_read.saturating_add(len as u64);
                socket::refresh_timeout_proven(&mut *transport.payload, transport.link);
                Some(f(&socket, own.state))
            };
            Some((socket, result))
        }
    }
    /// Sample the transport generation and inspect the logical socket's
    /// state in the same window, before any callback can replace either.
    /// # Safety
    /// `f` must not allocate JS, invoke JS, close/reopen the socket, enter the
    /// driver, or retain any projected state beyond the callback.
    pub unsafe fn new_with_state<R>(
        value: f64,
        f: impl FnOnce(f64) -> Option<R>,
    ) -> Option<(Self, R)> {
        unsafe {
            let scope = TransientRootScope::enter();
            let root = scope.root_nanbox(value);
            let (own, transport) = Self::project_windows(root.get())?;
            let incarnation =
                tl::link_snapshot_handle(&mut (*transport.payload).core, transport.link);
            let socket = Self {
                root,
                incarnation,
                _scope: scope,
            };
            let result = f(own.state)?;
            Some((socket, result))
        }
    }
    unsafe fn project_current(
        &self,
    ) -> Option<(
        perry_ffi::native_payload::PayloadWindow<p::SocketPayload>,
        perry_ffi::native_payload::PayloadWindow<p::SocketPayload>,
    )> {
        unsafe {
            let (own, transport) = Self::project_windows(self.value())?;
            if self.incarnation.as_ref().is_some_and(|snapshot| {
                !tl::link_handle_matches(&mut (*transport.payload).core, transport.link, snapshot)
            }) {
                return None;
            }
            Some((own, transport))
        }
    }
    unsafe fn project_windows(
        value: f64,
    ) -> Option<(
        perry_ffi::native_payload::PayloadWindow<p::SocketPayload>,
        perry_ffi::native_payload::PayloadWindow<p::SocketPayload>,
    )> {
        unsafe {
            let own =
                perry_ffi::native_payload::project::<p::SocketPayload>(value, &p::SOCKET).ok()?;
            let transport = if (*own.payload).ext.tls_parent {
                let parent = p::record_get(own.state, "tlsParent");
                perry_ffi::native_payload::project::<p::SocketPayload>(parent, &p::SOCKET).ok()?
            } else {
                perry_ffi::native_payload::PayloadWindow {
                    payload: own.payload,
                    link: own.link,
                    state: own.state,
                }
            };
            Some((own, transport))
        }
    }
    /// Execute consecutive native effects with one incarnation proof.
    /// # Safety
    /// f must not allocate JS, invoke JS, release/reopen or retain the view.
    pub unsafe fn with_native_io<R>(&self, f: impl FnOnce(&mut NativeIo<'_>) -> R) -> Option<R> {
        unsafe {
            let (own, transport) = self.project_current()?;
            let mut io = NativeIo {
                payload: &mut *transport.payload,
                link: transport.link,
                state: own.state,
            };
            let result = f(&mut io);
            p::account_socket_proven(io.payload, io.link);
            Some(result)
        }
    }
    /// Submit with one proof when the physical transport cannot drive TLS JS.
    /// Drop the native view and recheck the expected generation on fallback.
    pub fn write(&self, bytes: &[u8], user: u64) -> Option<Result<usize, tl::NetError>> {
        self.write_two(&[], bytes, user)
    }
    /// [`Self::write`] of `head` and `bytes` behind it as one write.
    pub fn write_two(
        &self,
        head: &[u8],
        bytes: &[u8],
        user: u64,
    ) -> Option<Result<usize, tl::NetError>> {
        // SAFETY: the closure submits only callback-free native I/O; it retains
        // no payload/state, and TLS driver work occurs after the view ends.
        let native = unsafe {
            self.with_native_io(|io| {
                io.can_write_without_js()
                    .then(|| io.write_two(head, bytes, user))
            })
        }?;
        if let Some(result) = native {
            if user != 0 && matches!(result, Ok(1..)) {
                crate::payload_provider::wrote_in_part(self.value());
            }
            Some(result)
        } else if self.is_current() {
            let joined;
            let bytes = if head.is_empty() {
                bytes
            } else {
                joined = [head, bytes].concat();
                &joined
            };
            Some(write(self.value(), bytes, user))
        } else {
            None
        }
    }
    /// # Safety
    /// End the projected borrow before JS, close or reopen.
    pub unsafe fn core(&self) -> Result<*mut TransportCore, PayloadMiss> {
        unsafe {
            self.with_current(|core, _| core as *mut _)
                .ok_or(PayloadMiss::Closed)
        }
    }
}

/// A callback-free view of the physical transport and its logical JS state.
/// It is borrowed for one operation batch, never stored or used across JS.
pub struct NativeIo<'a> {
    payload: &'a mut p::SocketPayload,
    link: OwnerLink,
    state: f64,
}
impl NativeIo<'_> {
    pub fn can_write_without_js(&self) -> bool {
        self.payload.ext.tls.is_none()
    }
    /// The logical socket's state record.
    pub fn state(&self) -> f64 {
        self.state
    }
    /// The bytes of the writes that completed.
    pub fn bytes_written(&self) -> u64 {
        self.payload.ext.bytes_written
    }
    pub fn write(&mut self, bytes: &[u8], user: u64) -> Result<usize, tl::NetError> {
        self.write_two(&[], bytes, user)
    }
    fn write_two(&mut self, head: &[u8], bytes: &[u8], user: u64) -> Result<usize, tl::NetError> {
        assert!(self.can_write_without_js());
        // This is the same submission routine used by Socket.write and TLS.
        unsafe {
            crate::payload_tls::write_proven(
                p::undefined(),
                perry_ffi::native_payload::PayloadWindow {
                    payload: self.payload,
                    link: self.link,
                    state: self.state,
                },
                head,
                bytes,
                user,
            )
        }
    }
    pub fn deadline(&mut self, ms: Option<u64>) {
        self.payload.ext.timer_at = None;
        if let Some(ms) = ms {
            let _ = tl::link_deadline_arm(&mut self.payload.core, self.link, ms);
        } else {
            let _ = tl::link_deadline_cancel(&mut self.payload.core, self.link);
        }
    }
    /// Stop (`false`) or restart (`true`) the transport's multishot read.
    pub fn set_reading(&mut self, reading: bool) -> bool {
        if reading {
            tl::link_read_start(&mut self.payload.core, self.link).is_ok()
        } else {
            tl::link_read_stop(&mut self.payload.core, self.link).is_ok()
        }
    }
    /// The binding initializes refed as an ordinary data edge at birth.
    /// Refuse an incomplete record instead of allocating in this window.
    pub fn set_ref(&mut self, referenced: bool) -> bool {
        let value = JsValue::from_bool(referenced);
        if unsafe {
            perry_ffi::object_record_set(JsValue::from_bits(self.state.to_bits()), "refed", value)
        } {
            tl::link_set_ref(&mut self.payload.core, self.link, referenced);
            true
        } else {
            false
        }
    }
}

pub fn new_socket(route: u8, options: f64) -> f64 {
    socket::new_socket(route, options)
}
pub fn new_server(options: f64, callback: f64) -> f64 {
    crate::payload_server::new_server(ROUTE, options, callback)
}
/// The listener accepts for `public`, the server the program has: the
/// `blockList` of that one decides.
pub fn accept_for(owner: f64, public: f64) {
    let scope = TransientRootScope::enter();
    let public = scope.root_nanbox(public);
    let state = server_state(owner);
    p::record_set(state, crate::payload_server::PUBLIC_SERVER, public.get());
}
/// Initialize net.Server on HTTP's actual constructor receiver. Node passes
/// allowHalfOpen=true and pauseOnConnect=false to this constructor.
pub fn init_http_server(owner: f64) -> bool {
    crate::payload_io::register();
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    perry_ffi::native_payload::prototype(&p::SERVER, "net");
    let fields = p::ServerFields {
        allow_half_open: true,
        ..Default::default()
    };
    // SAFETY: SERVER describes exactly ServerPayload. Its JS edges live on
    // the receiver's traced record, including for a foreign primary family.
    if server_link(owner.get()).is_err()
        && !unsafe {
            perry_ffi::native_payload::attach_http_transport(
                owner.get(),
                &p::SERVER,
                p::ServerPayload::new(ROUTE, fields),
                std::mem::size_of::<p::ServerPayload>(),
            )
        }
    {
        return false;
    }
    let state = scope.root_nanbox(server_state(owner.get()));
    p::record_set(state.get(), "refed", f64::from_bits(JsValue::TRUE.bits()));
    p::record_set(
        state.get(),
        "allowHalfOpen",
        f64::from_bits(JsValue::TRUE.bits()),
    );
    p::record_set(
        state.get(),
        "pauseOnConnect",
        f64::from_bits(JsValue::FALSE.bits()),
    );
    true
}

pub fn enabled() -> bool {
    io::enabled()
}
pub fn listen_tcp(
    owner: f64,
    host: &str,
    port: u16,
    backlog: u32,
    options: tl::BindOptions,
    no_delay: bool,
    tls_config: Option<std::sync::Arc<crate::ServerTls>>,
) -> Result<tl::Endpoint, tl::NetError> {
    crate::payload_server::listen_tcp(owner, host, port, backlog, options, no_delay, tls_config)
}

/// Listen on a Unix socket or a Windows named pipe.
pub fn listen_pipe(
    owner: f64,
    path: &str,
    backlog: u32,
    tls_config: Option<std::sync::Arc<crate::ServerTls>>,
) -> Result<(), tl::NetError> {
    crate::payload_server::listen_pipe(owner, path, backlog, tls_config)
}
pub fn socket_link(owner: f64) -> Result<OwnerLink, PayloadMiss> {
    socket::transport_link(owner)
}
pub use crate::payload_server::report_connections;

/// `getConnections(callback)` of a net.Server; returns it.
pub fn get_connections(owner: f64, callback: f64) -> f64 {
    crate::payload_server::get_connections(owner, callback)
}

pub fn server_link(owner: f64) -> Result<OwnerLink, PayloadMiss> {
    p::server_link(owner)
}

/// # Safety
/// Root the owner before calling. End the projection before any operation
/// that can run JS, explicitly close the owner or attach a new incarnation.
pub unsafe fn core(owner: f64) -> Result<*mut TransportCore, PayloadMiss> {
    unsafe {
        let window = transport_window(owner)?;
        Ok(std::ptr::addr_of_mut!((*window.payload).core))
    }
}

/// The result is a JS value; root it before allocating or running JS.
pub fn state(owner: f64) -> f64 {
    socket::state(owner)
}
/// The net transport's listening bit. A parser can sample it without running JS.
pub fn is_listening(link: OwnerLink) -> bool {
    unsafe { p::server_ptr(link).is_ok_and(|server| (*server).ext.listening) }
}

/// Read the bound port without invoking a user override of address().
pub fn server_port(owner: f64) -> Option<u16> {
    let link = server_link(owner).ok()?;
    // SAFETY: the family projection and copy run without JS or allocation.
    unsafe {
        (*p::server_ptr(link).ok()?)
            .ext
            .local
            .map(|addr| addr.port())
    }
}

pub fn server_state(owner: f64) -> f64 {
    crate::payload_server::state(owner)
}

/// Snapshot children from every live listener incarnation's ordinary edges.
/// Closed listeners retain their children until the final child's close.
pub fn for_each_server_child(owner: f64, mut visit: impl FnMut(&RootedSocket)) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(server_state(owner.get()));
    let active = scope.root_nanbox(own_get(state.get(), "activeGroup"));
    let closing = scope.root_nanbox(own_get(state.get(), "closeCallbacks"));
    let mut groups = vec![active];
    let values = |array: f64| -> Vec<f64> {
        let value = perry_ffi::JsValue::from_bits(array.to_bits());
        if !value.is_pointer() {
            return Vec::new();
        }
        let array = value.as_pointer::<perry_ffi::ArrayHeader>();
        (0..unsafe { perry_ffi::js_array_length(array) })
            .map(|index| f64::from_bits(unsafe { perry_ffi::js_array_get(array, index).bits() }))
            .collect()
    };
    #[cfg(test)]
    let include_closing =
        std::env::var("PERRY_NET_A_CHILDREN_SABOTAGE").as_deref() != Ok("old_group");
    #[cfg(not(test))]
    let include_closing = true;
    if include_closing {
        groups.extend(
            values(closing.get())
                .into_iter()
                .map(|group| scope.root_nanbox(group)),
        );
    }
    let mut children = Vec::new();
    for group in groups {
        if !perry_ffi::JsValue::from_bits(group.get().to_bits()).is_pointer() {
            continue;
        }
        let array = scope.root_nanbox(own_get(group.get(), "children"));
        children.extend(
            values(array.get())
                .into_iter()
                .map(|child| scope.root_nanbox(child)),
        );
    }
    for child in children {
        visit(&RootedSocket::new(child.get()));
    }
}
pub fn own_get(object: f64, key: &str) -> f64 {
    p::own_get(object, key)
}
/// Read an opaque parser/transport state record without invoking JS.
pub fn record_get(object: f64, key: &str) -> f64 {
    p::record_get(object, key)
}
/// Write one, without allocating the key of a field it already has.
pub fn record_set(object: f64, key: &str, value: f64) {
    p::record_set(object, key, value)
}
pub fn own_set(object: f64, key: &str, value: f64) {
    p::own_set(object, key, value)
}

/// Install the parser's ordinary edge and its memory-only explicit release.
///
/// # Safety
/// `release` must be static code which neither runs JS nor reaches the
/// driver. The parser's Rust payload must contain no JS values or GC pointers.
pub unsafe fn set_codec(owner: f64, key: &str, codec: f64, release: unsafe fn(f64)) {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(owner);
        let codec = scope.root_nanbox(codec);
        let link = socket::link(owner.get());
        let state = scope.root_nanbox(socket::state(owner.get()));
        p::record_set(state.get(), key, codec.get());
        let physical =
            scope.root_nanbox(perry_ffi::native_payload::link_event_owner(link).unwrap());
        let physical_state = scope.root_nanbox(socket::state(physical.get()));
        p::record_set(physical_state.get(), "codecOwner", owner.get());
        (*p::socket_ptr(link).unwrap_or_else(crate::payload_prototype::throw_miss))
            .ext
            .close_codec = Some(release);
    }
}

pub(crate) fn release_codec(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let release = unsafe {
        socket::transport_link(owner.get()).ok().and_then(|link| {
            p::socket_ptr(link)
                .ok()
                .and_then(|payload| (*payload).ext.close_codec.take())
        })
    };
    if let Some(release) = release {
        let link = socket::link(owner.get());
        let physical = scope
            .root_nanbox(unsafe { perry_ffi::native_payload::link_event_owner(link) }.unwrap());
        let physical_state = scope.root_nanbox(socket::state(physical.get()));
        let codec_owner = scope.root_nanbox(p::record_get(physical_state.get(), "codecOwner"));
        p::record_set(physical_state.get(), "codecOwner", p::undefined());
        unsafe { release(codec_owner.get()) };
    }
}

pub fn set_route(owner: f64, route: u8) -> Result<(), tl::NetError> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    unsafe { p::set_route(socket::link(owner.get()), route) }
}
pub fn emit(owner: f64, event: &str, args: &[f64]) -> f64 {
    crate::payload_events::emit(owner, event, args)
}
pub fn set_ref(owner: f64, referenced: bool) {
    socket::set_ref(owner, referenced);
}
pub fn has_ref(owner: f64) -> bool {
    // A pump probe is a callback-free state read, including after explicit
    // release while a terminal completion is still owed. Do not allocate a
    // key string, create state or open field scopes on every poll turn.
    let state = perry_ffi::native_payload::js_state(owner, &p::SOCKET, false);
    JsValue::from_bits(p::record_get(state, "refed").to_bits()).to_bool()
}

pub fn destroy(owner: f64) {
    socket::destroy(owner, p::undefined());
}
/// Drop what the peer sent, before a close whose last bytes it has to get.
pub fn discard_unread(owner: f64) {
    unsafe {
        if let Ok(window) = transport_window(owner) {
            tl::link_discard_unread(&mut (*window.payload).core, window.link);
        }
    }
}
/// `socket.destroy(error)`.
pub fn destroy_with(owner: f64, error: f64) {
    socket::destroy(owner, error);
}
/// Destroy a socket whose name did not resolve, after its `'lookup'` event.
pub fn destroy_lookup_error(owner: f64, code: &str, message: &str) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let error = scope.root_nanbox(socket::error(code, message));
    crate::payload_lookup::failed(owner.get(), error.get());
    socket::destroy(owner.get(), error.get());
}
pub fn destroy_error(owner: f64, code: &str, message: &str) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let error = scope.root_nanbox(socket::error(code, message));
    socket::destroy(owner.get(), error.get());
}
pub fn eof(owner: f64) {
    io::eof(owner);
}
pub fn flow(owner: f64) {
    socket::flow(owner);
}
/// A protocol takes a socket the program had until now: what it read and
/// nobody consumed, and whether the peer ended after that. The transport reads
/// from here on, also when the program had paused it. `None` for a value that
/// is no open plaintext `net.Socket`, and for one a protocol has already.
pub fn take_over(owner: f64) -> Option<(Vec<u8>, bool)> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket_link(owner.get()).ok()?;
    // SAFETY: The projection proves this payload live, and the borrow ends
    // before the read starts, which can run JS.
    let (bytes, ended, start) = unsafe {
        let fields = &mut (*p::socket_ptr(link).ok()?).ext;
        let encrypted = fields.tls_parent || fields.tls.is_some() || fields.direct_tls.is_some();
        if !fields.opened || encrypted || fields.close_codec.is_some() {
            return None;
        }
        let start = !fields.read_ended && (!fields.read_started || fields.read_stopped);
        fields.paused = false;
        fields.read_stopped = false;
        fields.read_started = true;
        let bytes = Vec::from(std::mem::take(&mut fields.read_buffer));
        (bytes, fields.read_ended, start)
    };
    if start && !socket::start_read(owner.get(), link) {
        return None;
    }
    Some((bytes, ended))
}
pub fn adopted(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    unsafe {
        (*p::socket_ptr(link).unwrap_or_else(crate::payload_prototype::throw_miss))
            .ext
            .opened = true;
    }
    socket::update_addresses(link);
}
pub fn received(owner: f64, len: usize) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    unsafe {
        if let Ok(payload) = p::socket_ptr(link) {
            (*payload).ext.bytes_read = (*payload).ext.bytes_read.saturating_add(len as u64);
        }
    }
    socket::refresh_timeout(link);
}
pub fn endpoint(owner: f64, peer: bool) -> Option<tl::Endpoint> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    unsafe {
        let core = p::socket_core(link).ok()?;
        if peer {
            tl::link_peer_address(&mut *core, link)
        } else {
            tl::link_local_address(&mut *core, link)
        }
    }
}
pub fn deadline_arm(owner: f64, ms: u64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    unsafe {
        if let Ok(payload) = p::socket_ptr(link) {
            (*payload).ext.timer_at = None;
            let _ = tl::link_deadline_arm(&mut (*payload).core, link, ms);
        }
    }
}
pub fn deadline_park(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    unsafe {
        if let Ok(payload) = p::socket_ptr(link) {
            (*payload).ext.timer_at = None;
            let _ = tl::link_deadline_park(&mut (*payload).core, link);
        }
    }
}
pub fn deadline_cancel(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    unsafe {
        if let Ok(payload) = p::socket_ptr(link) {
            (*payload).ext.timer_at = None;
            let _ = tl::link_deadline_cancel(&mut (*payload).core, link);
        }
    }
}

/// Whether the timer is known to go off by `at`.
pub fn deadline_known_by(owner: f64, at: std::time::Instant) -> bool {
    unsafe {
        transport_window(owner)
            .is_ok_and(|window| (*window.payload).ext.timer_at.is_some_and(|set| set <= at))
    }
}
/// [`deadline_arm`] for `at`, which is `ms` away, rounded up. Until
/// [`deadline_expired`] or another move, [`deadline_known_by`] answers for it.
pub fn deadline_arm_at(owner: f64, at: std::time::Instant, ms: u64) {
    unsafe {
        if let Ok(window) = transport_window(owner) {
            let payload = &mut *window.payload;
            let armed = tl::link_deadline_arm(&mut payload.core, window.link, ms).is_ok();
            payload.ext.timer_at = armed.then_some(at);
        }
    }
}
/// The timer went off, so it is not set any more.
pub fn deadline_expired(owner: f64) {
    unsafe {
        if let Ok(window) = transport_window(owner) {
            (*window.payload).ext.timer_at = None;
        }
    }
}

/// Set once the timeout of a socket whose timer the HTTP server runs is set or
/// turned off: until then no connection asks for its own.
static INACTIVITY_USED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn inactivity_used() -> bool {
    INACTIVITY_USED.load(std::sync::atomic::Ordering::Relaxed)
}

/// `setTimeout` of a socket whose timer another protocol runs. That timer may
/// already be set for something sooner, which this must not postpone: it wakes
/// soon, also when the program sets the timeout again and again, and the
/// protocol then takes the first of the two.
pub(crate) fn note_inactivity_timeout(payload: &mut p::SocketPayload, link: OwnerLink) {
    let ms = payload.ext.timeout_ms;
    payload.ext.timeout_set = true;
    INACTIVITY_USED.store(true, std::sync::atomic::Ordering::Relaxed);
    if ms == 0 {
        payload.ext.active_at = None;
        return;
    }
    payload.ext.active_at = Some(std::time::Instant::now());
    payload.ext.stuck_bytes = 0;
    let ms = ms.min(1_000);
    let at = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    if payload.ext.timer_at.is_some_and(|set| set <= at) {
        return;
    }
    let armed = tl::link_deadline_arm(&mut payload.core, link, ms).is_ok();
    payload.ext.timer_at = armed.then_some(at);
}

/// `socket.setTimeout(ms)` without its checks.
pub fn set_timeout(owner: f64, ms: u64) {
    unsafe {
        if let Ok(window) = transport_window(owner) {
            (*window.payload).ext.timeout_ms = ms;
            note_inactivity_timeout(&mut *window.payload, window.link);
        }
    }
}

/// Whether the timeout was set, or turned off, since [`forget_timeout_set`].
pub fn timeout_set(owner: f64) -> bool {
    unsafe { transport_window(owner).is_ok_and(|window| (*window.payload).ext.timeout_set) }
}

/// Another limit takes the place of the timeout, until it is set again.
pub fn forget_timeout_set(owner: f64) {
    unsafe {
        if let Ok(window) = transport_window(owner) {
            (*window.payload).ext.timeout_set = false;
        }
    }
}

/// Take over the socket's timer, or give it back.
pub fn share_deadline(owner: f64, shared: bool) {
    unsafe {
        if let Ok(window) = transport_window(owner) {
            (*window.payload).ext.shared_deadline = shared;
        }
    }
}

/// When the socket's own timeout ends. `None` without one, or once it ended
/// and the socket was not active since.
pub fn inactivity_due(owner: f64) -> Option<std::time::Instant> {
    if !inactivity_used() {
        return None;
    }
    unsafe {
        let payload = &(*transport_window(owner).ok()?.payload).ext;
        let limit = std::time::Duration::from_millis(payload.timeout_ms);
        (payload.timeout_ms != 0).then_some(())?;
        payload.active_at?.checked_add(limit)
    }
}

/// Whether the timeout ended now, which it does once for each time the socket
/// is silent. A write that the peer still takes in parts is activity.
pub fn take_inactivity(owner: f64) -> bool {
    if inactivity_due(owner).is_none_or(|due| due > std::time::Instant::now()) {
        return false;
    }
    let queued = queued_bytes(owner);
    unsafe {
        let Ok(window) = transport_window(owner) else {
            return false;
        };
        let fields = &mut (*window.payload).ext;
        end_silence(&mut fields.active_at, &mut fields.stuck_bytes, queued)
    }
}

/// A timeout set before another protocol took the socket's timer goes on.
pub fn keep_timeout(owner: f64) {
    unsafe {
        if let Ok(window) = transport_window(owner)
            && (*window.payload).ext.timeout_ms != 0
        {
            note_inactivity_timeout(&mut *window.payload, window.link);
        }
    }
}

/// The timeout of a protocol above a socket, apart from the socket's own.
#[derive(Clone, Copy, Debug, Default)]
pub struct Inactivity {
    ms: u64,
    active_at: Option<std::time::Instant>,
    stuck_bytes: usize,
}

impl Inactivity {
    /// None for `0`.
    pub fn new(ms: u64) -> Self {
        let active_at = (ms != 0).then(std::time::Instant::now);
        Self {
            ms,
            active_at,
            stuck_bytes: 0,
        }
    }
    pub fn touch(&mut self) {
        if self.ms != 0 {
            self.active_at = Some(std::time::Instant::now());
        }
    }
    /// As [`inactivity_due`].
    pub fn due(&self) -> Option<std::time::Instant> {
        self.active_at?
            .checked_add(std::time::Duration::from_millis(self.ms))
    }
    /// As [`take_inactivity`].
    pub fn take(&mut self, queued: usize) -> bool {
        self.due()
            .is_some_and(|due| due <= std::time::Instant::now())
            && end_silence(&mut self.active_at, &mut self.stuck_bytes, queued)
    }
}

/// Whether a timeout that is due ends the silence: `false` while the peer still
/// takes a write in parts, which starts it again.
fn end_silence(
    active_at: &mut Option<std::time::Instant>,
    stuck_bytes: &mut usize,
    queued: usize,
) -> bool {
    let moving = queued > 0 && queued != *stuck_bytes;
    *stuck_bytes = queued;
    *active_at = moving.then(std::time::Instant::now);
    !moving
}

/// Start the program's own `setTimeout` again, as activity does.
pub fn deadline_refresh(owner: f64) {
    socket::refresh_timeout(socket::link(owner));
}
pub fn queued_bytes(owner: f64) -> usize {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    unsafe {
        p::socket_core(link)
            .ok()
            .map_or(0, |core| tl::link_queued_bytes(&mut *core, link))
    }
}
/// What was written and the socket did not take yet, as the program wrote it.
pub fn pending_bytes(owner: f64) -> usize {
    match crate::payload_tls::queued(socket::link(owner)) {
        0 => queued_bytes(owner),
        plain => plain,
    }
}
/// Whether the peer sent something, or ended, that nobody has read yet.
pub fn has_pending_read(owner: f64) -> bool {
    unsafe {
        transport_window(owner)
            .is_ok_and(|w| tl::link_has_pending_read(&mut (*w.payload).core, w.link))
    }
}
/// Callback-free physical transport facts; wrappers keep their own JS state.
pub(crate) unsafe fn transport_window(
    owner: f64,
) -> Result<perry_ffi::native_payload::PayloadWindow<p::SocketPayload>, PayloadMiss> {
    unsafe {
        let own = perry_ffi::native_payload::project::<p::SocketPayload>(owner, &p::SOCKET)?;
        if (*own.payload).ext.tls_parent {
            perry_ffi::native_payload::project(p::record_get(own.state, "tlsParent"), &p::SOCKET)
        } else {
            Ok(own)
        }
    }
}

pub fn snapshot(owner: f64) -> Option<tl::HandleSnapshot> {
    unsafe {
        let window = transport_window(owner).ok()?;
        tl::link_snapshot_handle(&mut (*window.payload).core, window.link)
    }
}
/// The incarnation of the handle `owner` has open, as an exact number: its
/// driver slot and that slot's generation.
pub fn incarnation(owner: f64) -> Option<f64> {
    unsafe {
        let window = transport_window(owner).ok()?;
        let [_, _, slot, generation] =
            tl::link_handle_parts(&mut (*window.payload).core, window.link)?;
        Some(f64::from(generation) * f64::from(1u32 << 21) + f64::from(slot))
    }
}
pub fn matches(owner: f64, snapshot: &tl::HandleSnapshot) -> bool {
    unsafe {
        transport_window(owner).ok().is_some_and(|window| {
            tl::link_handle_matches(&mut (*window.payload).core, window.link, snapshot)
        })
    }
}

pub fn call(callback: f64, this: perry_ffi::JsThis, args: &[f64]) -> f64 {
    crate::payload_events::call(callback, this, args)
}
pub fn uncaught(error: f64) {
    crate::payload_events::uncaught(error)
}
pub fn close_server_with_callback(owner: f64, callback: f64) -> f64 {
    crate::payload_server::close(owner, callback)
}
pub fn close_server(owner: f64) {
    crate::payload_server::close(owner, p::undefined());
}
pub fn connect(owner: f64, a: f64, b: f64, c: f64) -> f64 {
    socket::connect(owner, a, b, c)
}

/// A copy of a client options object's resolution options, for a dial that
/// happens after the caller may have changed the object.
pub fn resolution_options(options: f64) -> Option<f64> {
    crate::payload_lookup::resolution_options(options)
}

/// Dial `host:port` with the resolution options of a client's `options`
/// object (`lookup`, `family`, `hints`, `autoSelectFamily`).
pub fn connect_with_options(owner: f64, options: f64, port: u16, host: &str) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let options = scope.root_nanbox(crate::payload_lookup::connect_options(
        Some(options),
        port,
        host,
    ));
    let undefined = crate::payload_transport::undefined();
    socket::connect(owner.get(), options.get(), undefined, undefined)
}
pub fn get(owner: f64, key: &str) -> f64 {
    socket::get(owner, key)
}

/// Protocol bytes use the Socket's TLS session and native write accounting.
/// They do not own JS callbacks; the protocol payload retains its own bytes.
pub fn write(owner: f64, bytes: &[u8], user: u64) -> Result<usize, tl::NetError> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let result = crate::payload_tls::write(owner.get(), bytes, user);
    if user != 0 && matches!(result, Ok(1..)) {
        crate::payload_provider::wrote_in_part(owner.get());
    }
    result
}
/// Registers `callback` for the next write submitted with the returned token.
/// It runs once the socket reports that write complete, or with an error when
/// the socket closes first.
pub fn write_callback(owner: f64, callback: f64) -> u64 {
    socket::write_callback(owner, callback)
}
/// Whether a write submitted now has another one ahead of it: bytes on their way
/// to the socket, or a callback that has not run.
pub fn writes_ahead(owner: f64) -> bool {
    queued_bytes(owner) != 0 || socket::owes_callback(owner)
}
/// End the write side on the protocol layer's behalf. This is `socket.end()` as
/// far as the Socket is concerned (Node ends an HTTP connection with
/// `destroySoon()`), so it marks `write_ended`: an application's own `end()`
/// afterwards is then a no-op, as in Node, instead of a second transport
/// shutdown. That one fails (EPIPE on WASI), and `end()` reports the failure by
/// destroying the socket with an `'error'` nothing listens for on a server
/// connection.
pub fn shutdown(owner: f64, user: u64) -> Result<(), tl::NetError> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        if let Ok(payload) = p::socket_ptr(link) {
            (*payload).ext.write_ended = true;
        }
    }
    crate::payload_tls::shutdown(owner.get(), user)
}
pub fn install_server_tls(
    owner: f64,
    tls: &std::sync::Arc<crate::ServerTls>,
) -> Result<(), String> {
    crate::payload_tls::install_server(owner, tls)
}
pub use crate::payload_tls::{set_key_cert, set_server_callbacks};

/// Owned certificate facts for a prebuilt client configuration. Callback
/// identity and promises belong to the Socket's ordinary JS state.
#[derive(Clone)]
pub struct ClientTlsMetadata {
    pub servername: String,
    pub verify: bool,
    /// The verifier of a rejecting request. When `verify` is off, it decides
    /// `socket.authorized`.
    pub verifier: std::sync::Arc<crate::NodeVerifier>,
    pub certificate_pem: Vec<u8>,
}

pub fn install_client_tls(
    owner: f64,
    config: std::sync::Arc<rustls::ClientConfig>,
    server_name: rustls::pki_types::ServerName<'static>,
    metadata: ClientTlsMetadata,
) -> Result<(), String> {
    crate::payload_tls::install_client_config(
        owner,
        config,
        server_name,
        metadata.servername,
        metadata.verify,
        crate::TlsClientConfigData::for_cached_config(metadata.verifier, metadata.certificate_pem),
    )
}
/// The request's `checkServerIdentity(host, cert)`, which the handshake runs
/// against the peer's certificate. `accepted` says it already accepted the
/// session this connection may resume; a full handshake asks it again.
pub fn set_identity_check(owner: f64, callback: f64, host: &str, accepted: bool) {
    let scope = TransientRootScope::enter();
    let callback = scope.root_nanbox(callback);
    let state = scope.root_nanbox(socket::state(owner));
    p::record_set(state.get(), "checkServerIdentity", callback.get());
    set_identity_host(state.get(), host);
    p::record_set(
        state.get(),
        "identityAccepted",
        f64::from_bits(JsValue::from_bool(accepted).bits()),
    );
}
/// The host `checkServerIdentity` is asked about when it is not `servername`.
pub(crate) fn set_identity_host(state: f64, host: &str) {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(state);
    let host = scope.root_nanbox(crate::payload_events::string(host));
    p::record_set(state.get(), "identityHost", host.get());
}
/// Whether the TLS socket with this `state` never got to talk: the handshake
/// failed, or completed with a peer this side refuses.
pub fn handshake_failed(state: f64) -> bool {
    let is_set = |key| p::record_get(state, key).to_bits() == JsValue::TRUE.bits();
    !is_set("tlsConnected") || is_set("identityRefused")
}
/// The error of a client that went away before it became secure, not rooted.
pub use crate::payload_tls::hung_up;
/// Whether the socket's bytes go through TLS, or will once it connects.
pub fn tls_installed(owner: f64) -> bool {
    socket::transport_link(owner).is_ok_and(|link| {
        crate::payload_tls::installed(link)
            || unsafe {
                p::socket_ptr(link).is_ok_and(|payload| (*payload).ext.direct_tls.is_some())
            }
    })
}
/// The error message of a client whose peer ended before the handshake was done.
pub use crate::payload_tls::ENDED_BEFORE_SECURE;
pub fn receive_tls(owner: f64, bytes: &[u8]) {
    crate::payload_tls::receive(owner, bytes, false);
}

/// The Socket a completion of `link` is for: the `TLSSocket` that wraps the
/// link's own Socket, when there is one.
pub fn receiver(link: OwnerLink) -> Option<f64> {
    // SAFETY: the completion's owed ref keeps the link's cell alive, and no
    // read here allocates or runs JS.
    unsafe {
        let owner = perry_ffi::native_payload::link_event_owner(link)?;
        if !crate::payload_tls::installed(link) {
            return Some(owner);
        }
        let wrapper = p::record_get(p::socket_state(link, false), "tlsWrapper");
        let open = p::socket_link(wrapper).is_ok_and(|own| p::socket_ptr(own).is_ok());
        Some(if open { wrapper } else { owner })
    }
}

/// A TLS server hears no end, error or deadline of a client that is still
/// handshaking from its protocol route: the socket decides those. False when
/// the event is the route's own.
///
/// # Safety
/// `event` must be the live completion supplied by the runtime to this sink.
pub unsafe fn dispatch_handshake(event: &tl::NetCompletion) -> bool {
    let ours = matches!(event.kind, tl::NET_EOF | tl::NET_ERROR | tl::NET_TIMER)
        && event.link().is_some_and(crate::payload_tls::handshaking);
    if ours {
        io::sink(event);
    }
    ours
}

/// Common transport completions still belong to the Socket when its parser
/// owns the route. Data/EOF/deadlines remain for the protocol sink to decode.
/// The completion's owed ref roots its cell; this function roots the owner.
///
/// # Safety
/// `event` must be the live completion supplied by the runtime to this sink.
pub unsafe fn dispatch_common(event: &tl::NetCompletion) -> bool {
    unsafe {
        let Some(link) = event.link() else {
            return false;
        };
        let Some(owner) = perry_ffi::native_payload::link_event_owner(link) else {
            return true;
        };
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(owner);
        if socket::transport_link(owner.get()).is_err() {
            return true;
        }
        let wrapped = receiver(link).is_some_and(|to| to.to_bits() != owner.get().to_bits());
        match event.kind {
            // A wrapper closed before its transport is in no live link: only the
            // ordinary sink finds it, in the close it filed.
            tl::NET_CLOSED => io::sink(event),
            tl::NET_CONNECT | tl::NET_WROTE | tl::NET_SHUTDOWN if wrapped => io::sink(event),
            tl::NET_CONNECT => io::connected(owner.get()),
            tl::NET_WROTE => {
                if crate::payload_tls::installed(link) {
                    crate::payload_tls::wrote(owner.get(), event.len, false);
                } else {
                    io::wrote(
                        owner.get(),
                        event.user,
                        event.len,
                        event.queued,
                        event.flags & tl::NET_FLAG_SYNC_WRITE != 0,
                    );
                }
            }
            tl::NET_SHUTDOWN => io::shutdown(owner.get(), event.user),
            tl::NET_LOOKUP => crate::payload_lookup::resolved(owner.get(), event.bytes()),
            tl::NET_ATTEMPT => crate::payload_lookup::attempted(owner.get(), event),
            _ => return false,
        }
        true
    }
}

/// Destroy the socket of a `NET_ERROR` completion with the error an ordinary
/// Socket reports for it.
///
/// # Safety
/// As [`dispatch_common`].
pub unsafe fn fail_common(event: &tl::NetCompletion) {
    io::sink(event);
}

/// Install an ordinary emitter listener; callbacks remain solely in JS fields.
pub fn once(owner: f64, event: &str, callback: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    let event = scope.root_nanbox(crate::payload_events::string(event));
    unsafe extern "C" {
        fn js_node_stream_method_once(owner: i64, event: f64, callback: f64) -> f64;
    }
    unsafe {
        js_node_stream_method_once(
            crate::payload_transport::raw_owner(owner.get()),
            event.get(),
            callback.get(),
        );
    }
}

/// Remove an ordinary emitter listener while keeping all operands rooted.
pub fn remove_listener(owner: f64, event: &str, callback: f64) {
    if !socket::is_callback(callback) {
        return;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    let event = scope.root_nanbox(crate::payload_events::string(event));
    unsafe extern "C" {
        fn js_node_stream_method_remove_listener(owner: i64, event: f64, callback: f64) -> f64;
    }
    unsafe {
        js_node_stream_method_remove_listener(
            crate::payload_transport::raw_owner(owner.get()),
            event.get(),
            callback.get(),
        );
    }
}
