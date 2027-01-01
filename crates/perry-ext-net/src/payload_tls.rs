//! Sans-I/O TLS in SocketFields. Its promise and metadata are ordinary JS edges.

use super::payload_transport::{self as p, SocketAsking, TlsLayer, TlsWrite};
use super::{payload_events as events, payload_io as io, payload_socket as socket};
use crate::{Asked, Question};
use perry_ffi::native_payload::OwnerLink;
use perry_ffi::turnloop_net as tl;
use perry_ffi::{JsThis, JsValue, RawClosureHeader, TransientRootScope};
use std::collections::VecDeque;

use crate::tls::sessions::Terms;
use perry_tls_session::exporter::ExportError;

unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
    fn js_queue_next_tick(callback: i64);
    fn js_run_native_callback_checkpoint() -> i32;
}

impl p::TlsSessionOps for crate::turnloop_tls::TlsSession {
    fn retained_bytes(&self) -> usize {
        Self::retained_bytes(self)
    }
    fn keep_session(&mut self, terms: Terms) -> Option<[u8; 32]> {
        crate::tls::sessions::keep(self, terms)
    }
    fn receive(&mut self, ciphertext: &[u8]) {
        Self::receive(self, ciphertext)
    }
    fn write(&mut self, plaintext: &[u8]) {
        Self::write(self, plaintext)
    }
    fn close_notify(&mut self) {
        Self::close_notify(self)
    }
    fn set_max_fragment(&mut self, size: usize) {
        Self::set_max_fragment(self, size)
    }
    fn close_sent(&self) -> bool {
        Self::close_sent(self)
    }
    fn writes_wait(&self) -> bool {
        Self::writes_wait(self)
    }
    fn pump(&mut self) -> crate::turnloop_tls::Progress {
        Self::pump(self)
    }
    fn take_output(&mut self) -> Vec<u8> {
        Self::take_output(self)
    }
    fn take_plaintext(&mut self) -> Vec<u8> {
        Self::take_plaintext(self)
    }
    fn failure(&self) -> Option<&str> {
        Self::failure(self)
    }
    fn accepted(&self) -> Option<&std::sync::Arc<crate::Accepted>> {
        Self::accepted(self)
    }
    fn start(&mut self) -> Result<(), String> {
        Self::start(self)
    }
    fn export_keying_material(
        &self,
        length: usize,
        label: &[u8],
        context: Option<&[u8]>,
    ) -> Result<Vec<u8>, ExportError> {
        Self::export_keying_material(self, length, label, context)
    }
    fn other_host(&self) -> Option<crate::turnloop_tls::OtherHost> {
        Self::other_host(self)
    }
    fn handshake_facts(
        &self,
        servername: &str,
        verify: bool,
        data: Option<&crate::TlsClientConfigData>,
    ) -> crate::tls::HandshakeFacts {
        let mut facts = crate::tls::HandshakeFacts::from_session(self, servername, verify, data);
        // Node asks the callback only about a chain that verified.
        if self.is_client() && facts.authorized {
            facts.check_identity = Some(check_peer_identity);
        }
        facts
    }
}

impl p::TlsAcceptor for std::sync::Arc<crate::server_tls::ServerTls> {
    fn install(&self, socket: f64) -> Result<(), String> {
        install_server(socket, self)
    }
}

/// The client socket's `checkServerIdentity`, run once the handshake is done
/// and the chain verified. Undefined accepts the peer.
fn check_peer_identity(owner: f64, resumed: bool) -> Result<f64, f64> {
    unsafe extern "C" {
        fn js_tls_client_check_identity_from_metadata(owner: i64, threw: &mut i32) -> f64;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(socket::state(owner.get()));
    let accepted = p::record_get(state.get(), "identityAccepted");
    if resumed && accepted.to_bits() == JsValue::TRUE.bits() {
        return Ok(p::undefined());
    }
    let mut threw = 0;
    let result = unsafe {
        js_tls_client_check_identity_from_metadata(p::raw_owner(owner.get()), &mut threw)
    };
    if threw != 0 { Err(result) } else { Ok(result) }
}

/// `socket.authorizationError` of a peer `checkServerIdentity` refused: Node's
/// `verifyError.code || verifyError.message`.
fn record_refusal(owner: f64, refusal: f64) {
    let scope = TransientRootScope::enter();
    let refusal = scope.root_nanbox(refusal);
    let state = scope.root_nanbox(socket::state(owner));
    let code = p::own_get(refusal.get(), "code");
    let reason = if unsafe { js_is_truthy(code) } != 0 {
        code
    } else {
        p::own_get(refusal.get(), "message")
    };
    p::record_set(state.get(), "authorizationError", reason);
    p::record_set(
        state.get(),
        "authorized",
        f64::from_bits(JsValue::FALSE.bits()),
    );
}

fn record_acceptance(owner: f64) {
    let state = socket::state(owner);
    p::record_set(state, "authorized", f64::from_bits(JsValue::TRUE.bits()));
}

/// Write `output`, then a requested shutdown. False when the socket failed.
fn transmit(
    owner: f64,
    link: OwnerLink,
    snapshot: &tl::HandleSnapshot,
    output: &[u8],
    end: Option<u64>,
    closing: bool,
) -> bool {
    let sent = unsafe {
        let Ok(core) = p::socket_core(link) else {
            return false;
        };
        if !tl::link_handle_matches(&mut *core, link, snapshot) {
            return false;
        }
        let written = if output.is_empty() {
            Ok(())
        } else {
            tl::link_write(&mut *core, link, &[], output, 0).map(drop)
        };
        written.and_then(|()| match end {
            Some(user) => tl::link_shutdown(&mut *core, link, user).map(drop),
            None => Ok(()),
        })
    };
    if let Err(error) = sent {
        fail(owner, &error.message(), closing);
        return false;
    }
    true
}

fn attach_tls_prototype(owner: f64) {
    unsafe extern "C" {
        fn js_tls_client_attach_socket_prototype(owner: i64);
    }
    unsafe {
        js_tls_client_attach_socket_prototype(p::raw_owner(owner));
    }
}

/// The layer's driver, when the socket has a TLS session.
fn layer_drive(link: OwnerLink) -> Option<fn(f64, bool)> {
    unsafe {
        p::socket_ptr(link)
            .ok()
            .and_then(|payload| (*payload).ext.tls.as_ref().map(|layer| layer.drive))
    }
}

/// The keying material of `owner`'s connection as a `Buffer`. Throws when it
/// has none.
///
/// # Safety
/// The pointers hold for their lengths; a null `context` is none.
pub(crate) unsafe extern "C" fn export_keying_material(
    owner: f64,
    length: usize,
    label: *const u8,
    label_len: usize,
    context: *const u8,
    context_len: usize,
) -> f64 {
    // SAFETY: the caller's contract.
    let (label, context) = unsafe {
        (
            std::slice::from_raw_parts(label, label_len),
            (!context.is_null()).then(|| std::slice::from_raw_parts(context, context_len)),
        )
    };
    let layer = p::socket_link(owner)
        .and_then(|link| unsafe { p::socket_ptr(link) })
        .ok()
        .and_then(|payload| unsafe { (*payload).ext.tls.as_ref() });
    let material = layer.map_or(Err(ExportError::NotSecure), |layer| {
        layer.session.export_keying_material(length, label, context)
    });
    match material {
        Ok(material) => p::boxed_addr(perry_ffi::alloc_buffer(&material) as i64),
        Err(error) => {
            perry_ffi::throw_with_code(error.message(), error.code(), perry_ffi::ErrorKind::Error)
        }
    }
}

/// The function that [`check_peer_identity`] runs.
fn identity_check(owner: f64) -> f64 {
    p::record_get(socket::state(owner), "checkServerIdentity")
}

/// `socket.getSession()`: `null` once the socket is destroyed, and undefined
/// without a session that can be resumed.
///
/// # Safety
/// `owner` is a live JS value.
pub(crate) unsafe extern "C" fn session(owner: f64) -> f64 {
    let Ok(link) = p::socket_link(owner) else {
        return p::undefined();
    };
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let destroyed = p::record_get(socket::state(owner.get()), "destroyed");
    if JsValue::from_bits(destroyed.to_bits()).to_bool() {
        return f64::from_bits(JsValue::NULL.bits());
    }
    let callback = identity_check(owner.get());
    // SAFETY: a callback-free use of a projected payload, over before the allocation.
    let text = unsafe {
        p::socket_ptr(link).ok().and_then(|payload| {
            let layer = (*payload).ext.tls.as_mut()?;
            layer.session.keep_session(Terms {
                servername: &layer.servername,
                verify: layer.verify,
                data: &layer.config,
                callback,
            })
        })
    };
    text.map_or_else(p::undefined, |text| {
        p::boxed_addr(perry_ffi::alloc_buffer(&text) as i64)
    })
}

/// `socket.setMaxSendFragment(size)`: whether the size is one of TLS.
pub(crate) fn set_max_fragment(owner: f64, size: f64) -> bool {
    let link = socket::link(owner);
    let size = super::payload_options::int32("size", size, i32::MIN, i32::MAX);
    if !(512..=16_384).contains(&size) {
        return false;
    }
    // SAFETY: The projection checks family and lifecycle, and ends before any JS.
    let payload = unsafe { p::socket_ptr(link) };
    payload.is_ok_and(|payload| {
        let layer = unsafe { (*payload).ext.tls.as_mut() };
        layer.is_some_and(|layer| {
            layer.session.set_max_fragment(size as usize);
            true
        })
    })
}

pub(crate) fn installed(link: OwnerLink) -> bool {
    unsafe {
        p::socket_ptr(link)
            .ok()
            .is_some_and(|payload| (*payload).ext.tls.is_some())
    }
}

pub(crate) fn install_client(
    owner: f64,
    servername: String,
    verify: bool,
    config: crate::TlsClientConfigData,
) -> Result<(), String> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let config = config.with_verifier();
    let name = config.host_without_sni.as_deref().unwrap_or(&servername);
    let server_name = crate::turnloop_tls::server_name(name)?;
    let terms = Terms {
        servername: &servername,
        verify,
        data: &config,
        callback: identity_check(owner.get()),
    };
    let session = crate::tls::sessions::open(terms, server_name)?;
    install_client_session(owner.get(), session, servername, verify, config)
}

/// HTTP supplies its cached verifier/configuration, retaining session
/// resumption while the Socket owns the records through a later upgrade.
pub(crate) fn install_client_config(
    owner: f64,
    client_config: std::sync::Arc<rustls::ClientConfig>,
    server_name: rustls::pki_types::ServerName<'static>,
    servername: String,
    verify: bool,
    config: crate::TlsClientConfigData,
) -> Result<(), String> {
    let session = crate::turnloop_tls::TlsSession::client(client_config, server_name)?;
    install_client_session(owner, session, servername, verify, config)
}

fn install_client_session(
    owner: f64,
    session: crate::turnloop_tls::TlsSession,
    servername: String,
    verify: bool,
    config: crate::TlsClientConfigData,
) -> Result<(), String> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let _account = p::AccountSocket(link);
    if installed(link) {
        return Err("socket is already TLS".into());
    }
    unsafe {
        (*p::socket_ptr(link).map_err(|_| "socket is closed")?)
            .ext
            .tls = Some(Box::new(TlsLayer {
            session: Box::new(session),
            drive,
            servername,
            verify,
            config,
            cipher_written: 0,
            cipher_acked: 0,
            pending: VecDeque::new(),
            pending_shutdown: None,
            secure_emitted: false,
            data_waits: false,
            verifying: false,
            held: Vec::new(),
            closing: false,
            server: false,
            handshake_deadline: None,
            asking: None,
        }));
    }
    attach_tls_prototype(owner.get());
    let started = unsafe {
        p::socket_ptr(link).is_ok_and(|payload| (*payload).ext.opened || (*payload).ext.connecting)
    };
    if started {
        drive(owner.get(), false);
    }
    Ok(())
}

pub(crate) fn install_server(
    owner: f64,
    tls: &std::sync::Arc<crate::server_tls::ServerTls>,
) -> Result<(), String> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let _account = p::AccountSocket(link);
    if installed(link) {
        return Err("socket is already TLS".into());
    }
    let session = crate::turnloop_tls::TlsSession::server(tls)?;
    let asking = crate::Asking::of(tls).map(|state| SocketAsking {
        state,
        receive: receive_asking,
    });
    unsafe {
        let payload = p::socket_ptr(link).map_err(|_| "socket is closed")?;
        (*payload).ext.tls = Some(Box::new(TlsLayer {
            session: Box::new(session),
            drive,
            servername: String::new(),
            verify: true,
            config: crate::TlsClientConfigData::default(),
            cipher_written: 0,
            cipher_acked: 0,
            pending: VecDeque::new(),
            pending_shutdown: None,
            secure_emitted: false,
            data_waits: false,
            verifying: false,
            held: Vec::new(),
            closing: false,
            server: true,
            handshake_deadline: tls
                .handshake_timeout()
                .map(|timeout| std::time::Instant::now() + timeout),
            asking,
        }));
        let idle = Some((*payload).ext.timeout_ms).filter(|ms| *ms != 0);
        socket::arm_deadline(&mut *payload, link, idle);
    }
    // What a listener reads of a client that never finishes the handshake.
    let state = scope.root_nanbox(socket::state(owner.get()));
    for (key, value) in [
        ("authorized", JsValue::FALSE),
        ("authorizationError", JsValue::NULL),
    ] {
        p::record_set(state.get(), key, f64::from_bits(value.bits()));
    }
    attach_tls_prototype(owner.get());
    Ok(())
}

/// Whether a server still waits for this client to finish the handshake.
pub(crate) fn handshaking(link: OwnerLink) -> bool {
    // SAFETY: a callback-free read of a projected payload.
    unsafe { p::socket_ptr(link) }.is_ok_and(|payload| {
        let layer = unsafe { (*payload).ext.tls.as_ref() };
        layer.is_some_and(|layer| layer.server && !layer.secure_emitted)
    })
}

/// Node's `onSocketClose`: the client went away before it became secure.
pub(crate) fn hang_up(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let error = hung_up();
    socket::destroy(owner.get(), error);
}

/// Not rooted.
pub fn hung_up() -> f64 {
    socket::error("ECONNRESET", "socket hang up")
}

/// Drops a client whose time for the handshake is over. False when the
/// deadline that expired was the one of `socket.setTimeout`.
pub(crate) fn timed_out(owner: f64) -> bool {
    let link = socket::link(owner);
    // SAFETY: Projection and the timer end before allocation or JS.
    unsafe {
        let Ok(payload) = p::socket_ptr(link) else {
            return false;
        };
        let layer = (*payload).ext.tls.as_ref();
        let Some(deadline) = layer.and_then(|layer| layer.handshake_deadline) else {
            return false;
        };
        if std::time::Instant::now() < deadline {
            socket::arm_deadline(&mut *payload, link, None);
            return false;
        }
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let error = socket::error("ERR_TLS_HANDSHAKE_TIMEOUT", "TLS handshake timeout");
    socket::destroy(owner.get(), error);
    true
}

pub(crate) fn queued(link: OwnerLink) -> usize {
    unsafe {
        p::socket_ptr(link)
            .ok()
            .and_then(|payload| (*payload).ext.tls.as_ref())
            .map_or(0, |layer| {
                layer.pending.iter().map(|write| write.plain_len).sum()
            })
    }
}

/// Whether the kernel took the records of every write.
pub(crate) fn all_sent(link: OwnerLink) -> bool {
    // SAFETY: the projection is live and ends without an allocation or JS.
    unsafe {
        p::socket_ptr(link).is_ok_and(|payload| {
            let layer = (*payload).ext.tls.as_ref();
            layer.is_some_and(|layer| layer.pending.iter().all(|write| write.mark.is_some()))
                && tl::link_queued_bytes(&mut (*payload).core, link) == 0
        })
    }
}

pub(crate) fn write(owner: f64, bytes: &[u8], user: u64) -> Result<usize, tl::NetError> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let window = unsafe { super::native_transport::transport_window(owner.get()) }
        .map_err(|_| bad_fd("write"))?;
    let _account = p::AccountSocket(window.link);
    unsafe { write_proven(owner.get(), window, &[], bytes, user) }
}

/// Submit `head` and `bytes` behind it as one write, through the caller's
/// proven payload. A TLS socket takes no `head`. `owner` is rooted and the
/// window is current; the caller accounts retained bytes after submission.
/// No JS may run before the native borrow ends. TLS drive
/// runs only after that borrow, and may close or reopen the owner.
pub(crate) unsafe fn write_proven(
    owner: f64,
    window: perry_ffi::native_payload::PayloadWindow<p::SocketPayload>,
    head: &[u8],
    bytes: &[u8],
    user: u64,
) -> Result<usize, tl::NetError> {
    unsafe {
        let link = window.link;
        let drive = {
            let payload = &mut *window.payload;
            let fields = &mut payload.ext;
            if let Some(layer) = fields.tls.as_mut() {
                debug_assert!(head.is_empty());
                layer.session.write(bytes);
                fields.submitted = fields.submitted.saturating_add(bytes.len() as u64);
                layer.pending.push_back(TlsWrite {
                    user,
                    plain_len: bytes.len(),
                    // No record comes of an empty write: it is done with the last one.
                    mark: bytes.is_empty().then_some(layer.cipher_written),
                });
                layer.drive
            } else if fields.direct_tls.is_some() {
                fields.held_tls_writes.push(([head, bytes].concat(), user));
                return Ok(fields
                    .held_tls_writes
                    .iter()
                    .map(|write| write.0.len())
                    .sum());
            } else {
                let queued = tl::link_write(&mut payload.core, link, head, bytes, user)?;
                let len = head.len() + bytes.len();
                fields.submitted = fields.submitted.saturating_add(len as u64);
                return Ok(queued);
            }
        };
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(owner);
        drive(owner.get(), false);
        if bytes.is_empty() {
            retire_acked_later(owner.get(), link);
        }
        Ok(queued(link))
    }
}

/// An empty write behind bytes that all left gets no transport ack of its own.
/// Its callback runs on the next tick, never inside `write()`.
fn retire_acked_later(owner: f64, link: OwnerLink) {
    // SAFETY: the projection ends before the allocation below.
    let done = unsafe {
        p::socket_ptr(link)
            .ok()
            .and_then(|payload| (*payload).ext.tls.as_ref())
            .is_some_and(|layer| {
                let first = layer.pending.front().and_then(|write| write.mark);
                first.is_some_and(|mark| mark <= layer.cipher_acked)
            })
    };
    if !done {
        return;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let info = perry_ffi::js_function_info!(retire_tick, 0; with_flags(perry_ffi::FN_BUILTIN));
    let tick = perry_ffi::alloc_closure(info, 1);
    // SAFETY: the fresh closure has one capture slot; nothing allocates before it is filled.
    unsafe {
        perry_ffi::set_closure_capture_f64(tick, 0, owner.get());
        js_queue_next_tick(tick as i64);
    }
}

unsafe extern "C" fn retire_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    // SAFETY: the closure was allocated with one capture slot.
    let owner = unsafe { perry_ffi::closure_capture_f64(closure, 0) };
    if socket::transport_link(owner).is_ok() {
        wrote(owner, 0, true);
    }
    p::undefined()
}

pub(crate) fn shutdown(owner: f64, user: u64) -> Result<(), tl::NetError> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let _account = p::AccountSocket(link);
    let drive = unsafe {
        let fields = &mut (*p::socket_ptr(link).map_err(|_| bad_fd("shutdown"))?).ext;
        if let Some(layer) = fields.tls.as_mut() {
            // Ended before `SNICallback` answered: that refuses the client.
            if layer.asking.as_ref().is_some_and(|it| it.state.owes_name()) {
                hang_up(owner.get());
                return Ok(());
            }
            layer.session.close_notify();
            layer.pending_shutdown = Some(user);
            layer.closing = true;
            layer.drive
        } else if fields.direct_tls.is_some() {
            fields.held_tls_end = Some(user);
            return Ok(());
        } else {
            return tl::link_shutdown(
                &mut *p::socket_core(link).map_err(|_| bad_fd("shutdown"))?,
                link,
                user,
            );
        }
    };
    drive(owner.get(), false);
    Ok(())
}

fn bad_fd(syscall: &str) -> tl::NetError {
    tl::NetError {
        code: "EBADF".into(),
        syscall: syscall.into(),
        errno: -9,
        no_loop: false,
    }
}

pub(crate) fn begin_connected(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let _account = p::AccountSocket(link);
    if io::snapshot(link).is_none() {
        return;
    }
    let initial = unsafe {
        p::socket_ptr(link)
            .ok()
            .and_then(|payload| (*payload).ext.direct_tls.take())
    };
    let Some(direct) = initial else {
        if let Some(drive) = layer_drive(link) {
            drive(owner.get(), false);
        }
        return;
    };
    (direct.begin)(owner.get(), direct);
}

/// `tls.connect` on a socket that was still connecting, now connected:
/// install the client session, then replay the writes and the `end()` held
/// while it connected.
pub(crate) fn begin_direct(owner: f64, direct: crate::payload_transport::DirectTls) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let _account = p::AccountSocket(link);
    let Some(snapshot) = io::snapshot(link) else {
        return;
    };
    if let Err(message) =
        install_client(owner.get(), direct.servername, direct.verify, direct.config)
    {
        if io::matches(link, &snapshot) {
            fail(owner.get(), &message, false);
        }
        return;
    }
    // Installation and every held write can drive TLS listeners. Old held
    // writes must never flow into a replacement Socket incarnation.
    if !io::matches(link, &snapshot) {
        return;
    }
    let pending = unsafe {
        p::socket_ptr(link).ok().map(|payload| {
            (
                std::mem::take(&mut (*payload).ext.held_tls_writes),
                (*payload).ext.held_tls_end.take(),
            )
        })
    };
    if let Some((writes, end)) = pending {
        for (bytes, user) in writes {
            let result = write(owner.get(), &bytes, user);
            if !io::matches(link, &snapshot) {
                return;
            }
            if let Err(error) = result {
                fail(owner.get(), &error.message(), false);
                return;
            }
        }
        if let Some(user) = end {
            let result = shutdown(owner.get(), user);
            if !io::matches(link, &snapshot) {
                return;
            }
            if let Err(error) = result {
                fail(owner.get(), &error.message(), false);
            }
        }
    }
}

/// `callback` when an event of the loop brought `bytes`, with no JS below it.
pub(crate) fn receive(owner: f64, bytes: &[u8], callback: bool) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let _account = p::AccountSocket(link);
    let next = unsafe {
        let Some(layer) = p::socket_ptr(link)
            .ok()
            .and_then(|payload| (*payload).ext.tls.as_mut())
        else {
            return;
        };
        match &layer.asking {
            None => {
                layer.session.receive(bytes);
                Err(layer.drive)
            }
            Some(asking) => Ok(asking.receive),
        }
    };
    match next {
        Ok(receive) => receive(owner.get(), link, bytes, callback),
        Err(drive) => drive(owner.get(), callback),
    }
}

/// `SocketAsking::receive` of a server with callbacks. `owner` is rooted by the caller.
fn receive_asking(owner: f64, link: OwnerLink, bytes: &[u8], callback: bool) {
    // SAFETY: a callback-free use of a projected payload.
    let asked = unsafe {
        p::socket_ptr(link)
            .ok()
            .and_then(|payload| (*payload).ext.tls.as_mut()?.asking.as_mut())
            .map(|asking| asking.state.receive(bytes))
    };
    if let Some(asked) = asked {
        follow(owner, link, asked, callback);
    }
}

/// The fields of the socket's state that hold the callbacks of the server.
const SNI_CALLBACK: &str = "sniCallback";
const ALPN_CALLBACK: &str = "alpnCallback";

/// Has the `SNICallback` and the `ALPNCallback` of its server choose for an
/// accepted `socket`.
pub fn set_server_callbacks(socket: f64, [sni, alpn]: [f64; 2]) {
    if [sni, alpn].map(f64::to_bits) == [p::undefined().to_bits(); 2] {
        return;
    }
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(socket::state(socket));
    let [sni, alpn] = [sni, alpn].map(|it| scope.root_nanbox(it));
    p::record_set(state.get(), SNI_CALLBACK, sni.get());
    p::record_set(state.get(), ALPN_CALLBACK, alpn.get());
    // The callbacks get a TLSSocket, though its handshake has not started.
    p::record_set(
        state.get(),
        "encrypted",
        f64::from_bits(JsValue::TRUE.bits()),
    );
}

/// Asks what is left to ask, then starts the handshake. `owner` is rooted by
/// the caller; an `SNICallback` goes on in [`answered`].
fn follow(owner: f64, link: OwnerLink, mut asked: Asked, callback: bool) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    loop {
        match asked {
            Asked::Wait => return,
            Asked::Ask(Question::Name(name)) => return ask_name(owner.get(), link, &name),
            Asked::Ask(Question::Protocol(name, offered)) => {
                if !ask_protocol(owner.get(), link, name.as_deref(), &offered) {
                    return;
                }
                let Some(next) = next_question(link) else {
                    return;
                };
                asked = next;
            }
            Asked::Start(bytes) => {
                note_hello(link, None);
                let _account = p::AccountSocket(link);
                // SAFETY: the projection ends before the drive, which can run JS.
                let started = unsafe {
                    p::socket_ptr(link).ok().and_then(|payload| {
                        let layer = (*payload).ext.tls.as_mut()?;
                        layer.asking = None;
                        let started = layer.session.start();
                        layer.session.receive(&bytes);
                        Some(started.map(|()| layer.drive))
                    })
                };
                match started {
                    Some(Ok(drive)) => drive(owner.get(), callback),
                    Some(Err(message)) => fail(owner.get(), &message, false),
                    None => {}
                }
                return;
            }
        }
    }
}

/// Tells the choice of a certificate what the hello said.
fn note_hello(link: OwnerLink, name: Option<&str>) {
    // SAFETY: a callback-free read of a projected payload.
    let layer = unsafe { p::socket_ptr(link).ok().map(|it| &(*it).ext.tls) };
    if let Some(asking) = layer.and_then(|it| it.as_ref()?.asking.as_ref()) {
        with_accepted(link, |accepted| accepted.asked(name, &asking.state));
    }
}

/// `None` when the connection is gone.
fn next_question(link: OwnerLink) -> Option<Asked> {
    // SAFETY: a callback-free use of a projected payload.
    let layer = unsafe { (*p::socket_ptr(link).ok()?).ext.tls.as_mut() }?;
    Some(layer.asking.as_mut()?.state.proceed())
}

/// The callback in `field`, rooted by the caller; and the name the client sent
/// is known from now on, also to the listeners of a refused client.
fn asks(state: f64, link: OwnerLink, field: &str, name: Option<&str>) -> f64 {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(state);
    if let Some(name) = name {
        let servername = events::string(name);
        p::record_set(state.get(), "servername", servername);
        note_hello(link, Some(name));
    }
    let callback = scope.root_nanbox(p::record_get(state.get(), field));
    p::record_set(state.get(), field, p::undefined());
    callback.get()
}

/// Whether the handshake goes on.
fn ask_protocol(owner: f64, link: OwnerLink, name: Option<&str>, offered: &[Vec<u8>]) -> bool {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = asks(socket::state(owner.get()), link, ALPN_CALLBACK, name);
    // SAFETY: both are live values, which the callee roots.
    let chosen = match unsafe { crate::ask_protocol(callback, owner.get(), name, offered) } {
        Ok(chosen) => chosen,
        Err(thrown) => {
            refuse(owner.get(), thrown);
            return false;
        }
    };
    if chosen.is_none() {
        // SAFETY: a callback-free use of a projected payload.
        let layer = unsafe { p::socket_ptr(link).ok().map(|it| &mut (*it).ext.tls) };
        if let Some(asking) = layer.and_then(|it| it.as_mut()?.asking.as_mut()) {
            asking.state.refused();
        }
    }
    with_accepted(link, |accepted| accepted.answer_protocol(chosen)).is_some()
}

/// `socket.setKeyCert(context)`. It changes a client of a server until its
/// handshake starts, and nothing on a client socket.
pub fn set_key_cert(
    socket: f64,
    options: crate::ServerOptions,
) -> Result<(), crate::server_tls::OptionError> {
    let link = socket::transport_link(socket).ok();
    let set = link.and_then(|link| {
        with_accepted(link, |accepted| {
            options.key_cert(true)?;
            accepted.set_key_cert(options.clone())
        })
    });
    set.unwrap_or_else(|| options.key_cert(false).map(drop))
}

fn ask_name(owner: f64, link: OwnerLink, name: &str) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = socket::state(owner.get());
    let callback = scope.root_nanbox(asks(state, link, SNI_CALLBACK, Some(name)));
    let info = perry_ffi::js_function_info!(answered, 2; with_flags(perry_ffi::FN_BUILTIN));
    let answer = perry_ffi::alloc_closure(info, 2);
    // SAFETY: the fresh closure has two capture slots; nothing allocates before
    // they are filled. Every value is live, and the callee roots them.
    let asked = unsafe {
        perry_ffi::set_closure_capture_f64(answer, 0, owner.get());
        perry_ffi::set_closure_capture_f64(answer, 1, p::undefined());
        crate::ask_name(
            callback.get(),
            owner.get(),
            name,
            p::boxed_addr(answer as i64),
        )
    };
    if let Err(thrown) = asked {
        refuse(owner.get(), thrown);
    }
}

/// Drops a client, without an alert as in Node, for what a callback threw.
fn refuse(owner: f64, thrown: f64) {
    if JsValue::from_bits(thrown.to_bits()).is_undefined() {
        hang_up(owner);
    } else {
        socket::destroy(owner, thrown);
    }
}

/// `callback(error, context)` of an `SNICallback`. The first answer counts, if
/// the client still waits, and a second one is an error of the program.
unsafe extern "C" fn answered(
    closure: *const RawClosureHeader,
    _: JsThis,
    error: f64,
    context: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    // SAFETY: the closure was allocated with two capture slots.
    let owner = scope.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    let Ok(link) = socket::transport_link(owner.get()) else {
        return p::undefined();
    };
    let server = || {
        waits(link)
            .then(|| with_accepted(link, |accepted| accepted.server()))
            .flatten()
    };
    // SAFETY: as above; the arguments are live, and no layer is borrowed.
    match unsafe { crate::name_answer(closure, error, context, server) } {
        Ok(chosen) => {
            with_accepted(link, |accepted| accepted.answer(chosen));
            if let Some(next) = next_question(link) {
                follow(owner.get(), link, next, false);
            }
        }
        // Without an alert, as in Node.
        Err(Some(error)) => {
            socket::destroy(owner.get(), error);
        }
        Err(None) => {}
    }
    p::undefined()
}

/// Whether the server's `SNICallback` still owes this client an answer.
fn waits(link: OwnerLink) -> bool {
    // SAFETY: a callback-free read of a projected payload.
    unsafe { p::socket_ptr(link) }.is_ok_and(|payload| {
        let layer = unsafe { (*payload).ext.tls.as_ref() };
        layer.is_some_and(|layer| layer.asking.as_ref().is_some_and(|it| it.state.owes_name()))
    })
}

/// `f` neither allocates in the JS heap nor runs JS.
fn with_accepted<R>(
    link: OwnerLink,
    f: impl FnOnce(&std::sync::Arc<crate::Accepted>) -> R,
) -> Option<R> {
    // SAFETY: the payload is live and `f` keeps nothing of it.
    let layer = unsafe { (*p::socket_ptr(link).ok()?).ext.tls.as_ref() }?;
    layer.session.accepted().map(f)
}

/// `ticked`: this runs in the tick the write itself queued.
pub(crate) fn wrote(owner: f64, len: usize, ticked: bool) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let _account = p::AccountSocket(link);
    let Some(snapshot) = io::snapshot(link) else {
        return;
    };
    let mut acked = len as u64;
    // One at a time: a callback can add an empty write that is already done.
    while io::matches(link, &snapshot) {
        let done = unsafe {
            p::socket_ptr(link).ok().and_then(|payload| {
                let layer = (*payload).ext.tls.as_mut()?;
                layer.cipher_acked = layer
                    .cipher_acked
                    .saturating_add(std::mem::take(&mut acked));
                let acked = layer.cipher_acked;
                layer
                    .pending
                    .pop_front_if(|write| write.mark.is_some_and(|mark| mark <= acked))
            })
        };
        let Some(write) = done else {
            return;
        };
        io::wrote(
            owner.get(),
            write.user,
            write.plain_len,
            queued(link),
            ticked,
        );
    }
}

/// What may go to the transport now: the withheld ciphertext and the shutdown
/// that follows it, or nothing while the peer's identity is being checked.
fn released(layer: &mut TlsLayer) -> (Vec<u8>, Option<u64>) {
    if layer.verifying {
        return (Vec::new(), None);
    }
    let end = if layer.session.close_sent() {
        layer.pending_shutdown.take()
    } else {
        None
    };
    (std::mem::take(&mut layer.held), end)
}

/// Complete every native borrow before publishing facts or emitting JS.
fn drive(owner: f64, callback: bool) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let _account = p::AccountSocket(link);
    let Some(snapshot) = io::snapshot(link) else {
        return;
    };
    let driven = unsafe {
        p::socket_ptr(link).ok().and_then(|payload| {
            let layer = (*payload).ext.tls.as_mut()?;
            let progress = layer.session.pump();
            let output = layer.session.take_output();
            if !output.is_empty() {
                layer.cipher_written = layer.cipher_written.saturating_add(output.len() as u64);
                // A flight of the handshake carries no write.
                let carried = !layer.session.writes_wait();
                for write in layer
                    .pending
                    .iter_mut()
                    .filter(|write| carried && write.mark.is_none())
                {
                    write.mark = Some(layer.cipher_written);
                }
            }
            let facts = if progress.handshake_done && !layer.secure_emitted {
                layer.secure_emitted = true;
                let waited = layer.handshake_deadline.take().is_some();
                let facts = layer.session.handshake_facts(
                    &layer.servername,
                    layer.verify,
                    Some(&layer.config),
                );
                layer.config.drop_verifier();
                if waited {
                    let idle = Some((*payload).ext.timeout_ms).filter(|ms| *ms != 0);
                    socket::arm_deadline(&mut *payload, link, idle);
                }
                Some(facts)
            } else {
                None
            };
            layer.verifying |= facts
                .as_ref()
                .is_some_and(|facts| facts.check_identity.is_some());
            // As in Node, a refused client gets no Finished and no session.
            if !facts.as_ref().is_some_and(|facts| facts.refused) {
                layer.held.extend(output);
            }
            let (output, end) = released(layer);
            layer.closing |= progress.peer_closed;
            let plain = layer.session.take_plaintext();
            let eof = progress.peer_closed && !layer.data_waits;
            layer.data_waits |= facts.is_some() && !plain.is_empty();
            Some((
                output,
                end,
                facts,
                layer.server,
                plain,
                eof,
                layer.session.failure().map(str::to_owned),
                layer.closing,
                layer.verify,
            ))
        })
    };
    let Some((output, end, facts, server, plain, eof, failure, closing, verify)) = driven else {
        return;
    };
    if (!output.is_empty() || end.is_some())
        && !transmit(owner.get(), link, &snapshot, &output, end, closing)
    {
        return;
    }
    if let Some(message) = failure {
        fail(owner.get(), &message, closing);
        return;
    }
    if let Some(facts) = facts {
        publish(owner.get(), &facts);
        if facts.refused {
            p::record_set(
                socket::state(owner.get()),
                "identityRefused",
                f64::from_bits(JsValue::TRUE.bits()),
            );
            hang_up(owner.get());
            return;
        }
        if let Some(check_identity) = facts.check_identity {
            let checked = check_identity(owner.get(), facts.resumed);
            let threw = checked.is_err();
            let refusal = scope.root_nanbox(checked.unwrap_or_else(|thrown| thrown));
            if threw {
                // Node raises it uncaught and never reports the socket secure.
                events::uncaught(refusal.get());
            }
            if !io::matches(link, &snapshot) {
                return;
            }
            if threw {
                settle_upgrade(owner.get(), Some("TLS identity callback threw"));
                socket::destroy(owner.get(), p::undefined());
                return;
            }
            // Node's `if (verifyError)`: any truthy result refuses the peer.
            if unsafe { js_is_truthy(refusal.get()) } != 0 {
                record_refusal(owner.get(), refusal.get());
                if verify {
                    p::record_set(
                        socket::state(owner.get()),
                        "identityRefused",
                        f64::from_bits(JsValue::TRUE.bits()),
                    );
                    settle_upgrade(owner.get(), Some("TLS identity callback rejected the peer"));
                    socket::destroy(owner.get(), refusal.get());
                    return;
                }
            } else {
                record_acceptance(owner.get());
            }
            let (output, end) = unsafe {
                let Some(layer) = p::socket_ptr(link)
                    .ok()
                    .and_then(|payload| (*payload).ext.tls.as_mut())
                else {
                    return;
                };
                layer.verifying = false;
                released(layer)
            };
            if !transmit(owner.get(), link, &snapshot, &output, end, closing) {
                return;
            }
        }
        if !io::matches(link, &snapshot) {
            return;
        }
        settle_upgrade(owner.get(), None);
        events::emit(owner.get(), "secure", &[]);
        if !server && io::matches(link, &snapshot) {
            events::emit(owner.get(), "secureConnect", &[]);
        }
    }
    if !io::matches(link, &snapshot) {
        return;
    }
    if !plain.is_empty() {
        // The handshake's secure listener can change the codec. Read its
        // current route after JS, preserving the cell/read token/ref count.
        unsafe {
            if let Some(layer) = p::socket_ptr(link)
                .ok()
                .and_then(|payload| (*payload).ext.tls.as_mut())
            {
                layer.data_waits = false;
            }
            if let Ok(core) = p::socket_core(link) {
                let _ = tl::link_dispatch_plaintext(core, link, &plain, false);
            }
        }
    }
    if eof && callback && !plain.is_empty() {
        // What the listeners of the data queued runs before the EOF, as after
        // each of the two callbacks in Node.
        // SAFETY: no payload borrow is held here, and no JS runs below.
        unsafe { js_run_native_callback_checkpoint() };
    }
    if eof && io::matches(link, &snapshot) {
        unsafe {
            if let Ok(core) = p::socket_core(link) {
                let _ = tl::link_dispatch_plaintext(core, link, &[], true);
            }
        }
    }
}

/// `authorized` stays false until `checkServerIdentity` accepted the peer, so
/// the callback itself never sees its peer vouched for.
fn publish(owner: f64, facts: &crate::tls::HandshakeFacts) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(socket::state(owner.get()));
    p::record_set(
        state.get(),
        "tlsConnected",
        f64::from_bits(JsValue::TRUE.bits()),
    );
    p::record_set(
        state.get(),
        "encrypted",
        f64::from_bits(JsValue::TRUE.bits()),
    );
    p::record_set(
        state.get(),
        "authorized",
        f64::from_bits(
            JsValue::from_bool(facts.authorized && facts.check_identity.is_none()).bits(),
        ),
    );
    if let Some((name, standard)) = facts.cipher.as_ref() {
        let cipher = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        p::own_set(cipher.get(), "name", events::string(name));
        p::own_set(cipher.get(), "standardName", events::string(standard));
        p::own_set(cipher.get(), "version", events::string(facts.protocol));
        p::record_set(state.get(), "cipher", cipher.get());
    }
    p::record_set(state.get(), "protocol", events::string(facts.protocol));
    // Node reports `false` on a server socket whose client sent no SNI.
    p::record_set(
        state.get(),
        "servername",
        if facts.server && facts.servername.is_empty() {
            f64::from_bits(JsValue::FALSE.bits())
        } else {
            events::string(&facts.servername)
        },
    );
    p::record_set(
        state.get(),
        "alpnProtocol",
        if facts.alpn.is_empty() {
            f64::from_bits(JsValue::FALSE.bits())
        } else {
            events::string(&String::from_utf8_lossy(&facts.alpn))
        },
    );
    p::record_set(
        state.get(),
        "authorizationError",
        facts
            .authorization_error
            .map_or_else(|| f64::from_bits(JsValue::NULL.bits()), events::string),
    );
    for (key, der) in [
        ("peerCertificateDer", &facts.peer),
        ("sentIssuersDer", &facts.issuers.sent),
        ("trustedIssuersDer", &facts.issuers.trusted),
        ("ownCertificateDer", &facts.own_certificate),
    ] {
        let buffer = JsValue::from_object_ptr(perry_ffi::alloc_buffer(der));
        p::record_set(state.get(), key, f64::from_bits(buffer.bits()));
    }
    for (key, value) in [
        ("trustsDefaultRoots", facts.issuers.trusts_default_roots),
        ("chainAuthorized", facts.authorized),
        ("sessionReused", facts.resumed),
    ] {
        p::record_set(
            state.get(),
            key,
            f64::from_bits(JsValue::from_bool(value).bits()),
        );
    }
}

pub(crate) fn settle_upgrade(owner: f64, failure: Option<&str>) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(socket::state(owner.get()));
    let promise = scope.root_nanbox(p::record_get(state.get(), "upgradePromise"));
    if !JsValue::from_bits(promise.get().to_bits()).is_pointer() {
        return;
    }
    p::record_set(state.get(), "upgradePromise", p::undefined());
    let promise = unsafe {
        perry_ffi::JsPromise::from_raw(
            JsValue::from_bits(promise.get().to_bits()).as_pointer::<perry_ffi::Promise>(),
        )
    };
    match failure {
        Some(message) => promise.reject_string(message),
        None => promise.resolve_undefined(),
    }
}

pub const ENDED_BEFORE_SECURE: &str =
    "Client network socket disconnected before secure TLS connection was established";

/// Node's `onConnectEnd`: the error of a client whose peer ended the
/// connection before the handshake was done.
pub(crate) fn ended_before_secure(owner: f64) -> Option<f64> {
    let link = socket::link(owner);
    let waiting = unsafe {
        p::socket_ptr(link).ok().is_some_and(|payload| {
            let layer = (*payload).ext.tls.as_ref();
            layer.is_some_and(|layer| !layer.server && !layer.secure_emitted)
        })
    };
    if !waiting {
        return None;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    settle_upgrade(owner.get(), Some(ENDED_BEFORE_SECURE));
    let error = scope.root_nanbox(socket::error("ECONNRESET", ENDED_BEFORE_SECURE));
    let state = scope.root_nanbox(socket::state(owner.get()));
    let target = scope.root_nanbox(p::record_get(state.get(), "connectTarget"));
    if JsValue::from_bits(target.get().to_bits()).is_pointer() {
        for key in crate::tls::CONNECT_TARGET {
            let value = scope.root_nanbox(p::own_get(target.get(), key));
            p::own_set(error.get(), key, value.get());
        }
    }
    Some(error.get())
}

fn fail(owner: f64, message: &str, closing: bool) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    settle_upgrade(owner.get(), Some(message));
    let error = if closing {
        p::undefined()
    } else {
        // SAFETY: the payload is read before anything allocates.
        let other_host = unsafe { p::socket_ptr(socket::link(owner.get())) }
            .ok()
            .and_then(|payload| unsafe { (*payload).ext.tls.as_ref() }?.session.other_host());
        other_host.and_then(|it| it.error()).unwrap_or_else(|| {
            let (code, text) = crate::turnloop_tls::node_failure(message);
            socket::error(code, &text)
        })
    };
    socket::destroy(owner.get(), error);
}
