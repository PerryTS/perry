//! rustls client config for `tls.connect` and the `socket.upgradeToTLS`
//! mid-stream upgrade. Split out of `lib.rs` (#1852) to keep that file under
//! the 2000-line gate. The handshake itself runs over the socket's turnloop
//! handle (`turnloop_tls_io`).

use std::borrow::Cow;
use std::sync::Arc;

use perry_ffi::{ArrayHeader, JsValue, js_array_get, js_array_length};
// `rustls` is this crate's own direct dependency — the same rustls 0.23
// `turnloop-tls` re-exports, which is why the config types unify with
// `turnloop_tls_io`'s `Arc<rustls::ClientConfig>`.
use rustls::client::danger::ServerCertVerifier;
use rustls::pki_types::{CertificateDer, pem::PemObject};

#[derive(Clone, Default)]
pub(crate) struct TlsClientConfigData {
    context: ClientContext,
    alpn_protocols: Vec<Vec<u8>>,
    custom_identity: bool,
    /// The `host` of `tls.connect`.
    host: String,
    /// The `session` option.
    session: Vec<u8>,
    /// The host an empty `servername` leaves to verify; no SNI is sent.
    pub(crate) host_without_sni: Option<String>,
    /// The verifier of a rejecting client. With `rejectUnauthorized: false` it
    /// decides `socket.authorized` once the handshake is done.
    verifier: Option<Arc<NodeVerifier>>,
}

impl TlsClientConfigData {
    pub(crate) fn for_cached_config(verifier: Arc<NodeVerifier>, certificate_pem: Vec<u8>) -> Self {
        Self {
            verifier: Some(verifier),
            context: ClientContext {
                identity: Identity {
                    cert: vec![certificate_pem],
                    ..Identity::default()
                },
                ..ClientContext::default()
            },
            ..Self::default()
        }
    }
    /// Whether a connection with `other` makes the same checks and offers the
    /// server the same.
    fn checks_as(&self, other: &Self) -> bool {
        let Self {
            context,
            alpn_protocols,
            custom_identity,
            host,
            session: _,
            host_without_sni,
            verifier: _,
        } = self;
        *context == other.context
            && *alpn_protocols == other.alpn_protocols
            && *custom_identity == other.custom_identity
            && *host == other.host
            && *host_without_sni == other.host_without_sni
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        fn vectors(values: &Vec<Vec<u8>>) -> usize {
            values.capacity() * std::mem::size_of::<Vec<u8>>()
                + values.iter().map(Vec::capacity).sum::<usize>()
        }
        self.context.ca.as_ref().map_or(0, vectors)
            + vectors(&self.context.identity.cert)
            + vectors(&self.context.identity.key)
            + vectors(&self.alpn_protocols)
    }

    /// The configuration of a caller with its own ALPN list, such as
    /// `http2.connect`. With `custom_identity` it judges the name itself.
    pub(crate) fn for_alpn(
        alpn_protocols: Vec<Vec<u8>>,
        context: ClientContext,
        custom_identity: bool,
    ) -> Self {
        Self {
            alpn_protocols,
            context,
            custom_identity,
            ..Self::default()
        }
    }
}

unsafe fn is_array(value: f64) -> bool {
    unsafe {
        unsafe extern "C" {
            fn js_array_is_array(value: f64) -> f64;
        }
        JsValue::from_bits(js_array_is_array(value).to_bits()).to_bool()
    }
}

unsafe fn value_bytes(value: f64) -> Option<Vec<u8>> {
    unsafe {
        let js = JsValue::from_bits(value.to_bits());
        if js.is_any_string() {
            return crate::jsvalue_to_socket_bytes(value);
        }
        perry_ffi::bytes::no_gc(|scope| perry_ffi::bytes::borrow(js, scope).map(<[u8]>::to_vec))
    }
}

/// The texts of a `key`, `cert` or `ca` option: one, or an array of them, where
/// a key may be `{ pem }`.
pub(crate) unsafe fn material_list(value: f64) -> Option<Vec<Vec<u8>>> {
    unsafe {
        let js = JsValue::from_bits(value.to_bits());
        if js.is_undefined() || js.is_null() {
            return Some(Vec::new());
        }
        if is_array(value) {
            // Reading `pem` runs the program.
            let scope = perry_ffi::TransientRootScope::enter();
            let array = scope.root_nanbox(value);
            let array = || crate::unbox_pointer(array.get()) as *const ArrayHeader;
            let mut out = Vec::new();
            for index in 0..js_array_length(array()) {
                let item = f64::from_bits(js_array_get(array(), index).bits());
                out.extend(match material_list(item) {
                    Some(texts) => texts,
                    None => vec![value_bytes(perry_ffi::runtime_get(item, b"pem"))?],
                });
            }
            return Some(out);
        }
        value_bytes(value).map(|bytes| vec![bytes])
    }
}

pub(crate) unsafe fn is_empty_material(value: f64) -> bool {
    let js = JsValue::from_bits(value.to_bits());
    js.is_undefined()
        || js.is_null()
        || (js.is_any_string() && unsafe { value_bytes(value) }.is_some_and(|text| text.is_empty()))
}

/// The PEM texts a `ca` option trusts, or the configured default ones. `None`
/// leaves the system's roots.
pub(crate) unsafe fn trusted_ca(option: Option<f64>) -> Option<Vec<Vec<u8>>> {
    unsafe extern "C" {
        fn js_tls_default_ca_is_configured() -> i32;
        fn js_tls_get_ca_certificates(ca_type: f64) -> f64;
    }
    unsafe {
        // Node reads a falsy `ca` as absent; an empty array trusts nothing.
        option
            .filter(|value| !is_empty_material(*value))
            .and_then(|value| material_list(value))
            .or_else(|| {
                (js_tls_default_ca_is_configured() != 0).then(|| {
                    let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
                    material_list(js_tls_get_ca_certificates(undefined))
                })?
            })
    }
}

/// `ALPNProtocols`: an array of names, or the wire format in one buffer.
///
/// # Safety
/// `value` is a live NaN-boxed JS value.
pub unsafe fn parse_alpn(value: f64) -> Vec<Vec<u8>> {
    unsafe {
        if is_array(value) {
            // Reading a short name allocates.
            let scope = perry_ffi::TransientRootScope::enter();
            let array = scope.root_nanbox(value);
            let array = || crate::unbox_pointer(array.get()) as *const ArrayHeader;
            return (0..js_array_length(array()))
                .filter_map(|index| {
                    let item = f64::from_bits(js_array_get(array(), index).bits());
                    crate::jsvalue_to_socket_bytes(item)
                })
                .collect();
        }
        let Some(encoded) = value_bytes(value) else {
            return Vec::new();
        };
        let mut offset = 0usize;
        let mut out = Vec::new();
        while offset < encoded.len() {
            let len = encoded[offset] as usize;
            offset += 1;
            if len == 0 || offset + len > encoded.len() {
                break;
            }
            out.push(encoded[offset..offset + len].to_vec());
            offset += len;
        }
        out
    }
}

/// An option that Node takes by copying the options: only an own enumerable
/// property, `undefined` included. It is read once.
unsafe fn copied_option(options: f64, name: &'static str) -> Option<f64> {
    unsafe extern "C" {
        fn js_object_property_is_enumerable(object: f64, key: f64) -> f64;
    }
    if !JsValue::from_bits(options.to_bits()).is_pointer() {
        return None;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let key = JsValue::from_string_ptr(perry_ffi::alloc_string(name).as_raw());
    // SAFETY: the caller's options are rooted, and the key is used at once.
    unsafe {
        let given = js_object_property_is_enumerable(options.get(), f64::from_bits(key.bits()));
        (given.to_bits() == JsValue::TRUE.bits())
            .then(|| perry_ffi::runtime_get(options.get(), name.as_bytes()))
    }
}

/// `options.rejectUnauthorized` of a client, for every client that has the
/// option: `None` when it is not given, else whether an unauthorized server is
/// refused. As in Node only the literal `false` accepts one.
///
/// # Safety
/// `options` is a live JS value.
pub unsafe fn reject_unauthorized(options: f64) -> Option<bool> {
    let value = unsafe { copied_option(options, "rejectUnauthorized") }?;
    Some(value.to_bits() != JsValue::FALSE.bits())
}

/// `options.checkServerIdentity` of a client. Throws Node's error for one that
/// is no function.
///
/// # Safety
/// `options` is a live JS value.
pub unsafe fn identity_callback(options: f64) -> Option<f64> {
    unsafe extern "C" {
        fn js_runtime_describe_received(value: f64) -> f64;
    }
    // SAFETY: the value is described before the next allocation.
    unsafe {
        let callback = copied_option(options, "checkServerIdentity")?;
        if !crate::payload_socket::is_callback(callback) {
            let received = crate::jsvalue_to_owned_string(js_runtime_describe_received(callback));
            perry_ffi::throw_with_code(
                &format!(
                    "The \"options.checkServerIdentity\" property must be of type function. Received {}",
                    received.unwrap_or_default()
                ),
                "ERR_INVALID_ARG_TYPE",
                perry_ffi::ErrorKind::TypeError,
            );
        }
        Some(callback)
    }
}

/// The bytes of `options.session`, none for a falsy one. Throws Node's error
/// for one that is neither a buffer nor a string, which is read as latin1.
unsafe fn offered_session(options: f64) -> Vec<u8> {
    unsafe extern "C" {
        fn js_is_truthy(value: f64) -> i32;
    }
    // SAFETY: the value is read before the next allocation.
    unsafe {
        let session = copied_option(options, "session").filter(|it| js_is_truthy(*it) != 0);
        let Some(session) = session else {
            return Vec::new();
        };
        if JsValue::from_bits(session.to_bits()).is_any_string() {
            let text = crate::jsvalue_to_owned_string(session).unwrap_or_default();
            return text.chars().map(|it| it as u8).collect();
        }
        value_bytes(session).unwrap_or_else(|| {
            perry_ffi::throw_with_code(
                "Session must be a buffer",
                "ERR_INVALID_ARG_TYPE",
                perry_ffi::ErrorKind::TypeError,
            )
        })
    }
}

unsafe fn tls_client_config_data(options: f64) -> TlsClientConfigData {
    let scope = perry_ffi::TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    // SAFETY: `options` is live, and each value read is used at once.
    unsafe {
        let context = ClientContext::read(options.get());
        let option = |name| crate::get_object_value_field(options.get(), name);
        TlsClientConfigData {
            context,
            alpn_protocols: option("ALPNProtocols")
                .map_or_else(Vec::new, |value| parse_alpn(value)),
            custom_identity: copied_option(options.get(), "checkServerIdentity").is_some_and(
                |value| {
                    let js = JsValue::from_bits(value.to_bits());
                    !js.is_undefined() && !js.is_null()
                },
            ),
            session: offered_session(options.get()),
            ..TlsClientConfigData::default()
        }
    }
}

/// The versions of `context`, the fields of a SecureContext, for the side of a
/// connection that a `secureProtocol` ending in `other_side` is not for.
///
/// # Safety
/// `context` is a live JS value.
pub(crate) unsafe fn context_versions(context: f64, other_side: &str) -> i32 {
    unsafe extern "C" {
        fn js_tls_effective_version_mask(options: f64) -> i32;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let context = scope.root_nanbox(context);
    // SAFETY: the method is copied before the next allocation.
    unsafe {
        let method = perry_ffi::runtime_get(context.get(), b"secureProtocol");
        match crate::jsvalue_to_owned_string(method) {
            Some(method) if method.ends_with(other_side) => perry_ffi::TLS_VERSIONS_NONE,
            _ => js_tls_effective_version_mask(context.get()),
        }
    }
}

pub(crate) fn protocol_versions(mask: i32) -> Vec<&'static rustls::SupportedProtocolVersion> {
    let mask = if mask == 0 { 0b11 } else { mask };
    let mut versions = Vec::new();
    if mask & 0b10 != 0 {
        versions.push(&rustls::version::TLS13);
    }
    if mask & 0b01 != 0 {
        versions.push(&rustls::version::TLS12);
    }
    versions
}

unsafe fn signal_is_pre_aborted(options: f64) -> bool {
    unsafe {
        let Some(signal) = crate::get_object_value_field(options, "signal") else {
            return false;
        };
        unsafe extern "C" {
            fn js_abort_signal_resolve_ptr(value: f64) -> *mut u8;
            fn js_abort_signal_is_aborted(signal: *mut u8) -> i32;
        }
        let signal = js_abort_signal_resolve_ptr(signal);
        !signal.is_null() && js_abort_signal_is_aborted(signal) != 0
    }
}

#[cfg(test)]
#[path = "tls/rejection_tests.rs"]
mod rejection_tests;

mod algorithms;
mod client_context;
pub(crate) mod identity;
pub(crate) mod sessions;
pub use algorithms::Algorithms;
pub use client_context::ClientContext;
pub use identity::Identity;
pub use perry_tls_session::verify::permissive::AcceptAnyChain;
pub use perry_tls_session::verify::{NodeVerifier, certificate_common_name};
pub(crate) use perry_tls_session::verify::{openssl_chain, permissive};

/// The rustls client configuration Node's options describe. `turnloop_tls_io`
/// drives its unbuffered session with it directly; splitting it out of the old
/// `TlsConnector` path is what let a turnloop socket be upgraded at all.
pub(crate) fn build_client_config(
    verify: bool,
    data: Option<&TlsClientConfigData>,
) -> Result<Arc<rustls::ClientConfig>, String> {
    // rustls panics resolving the process-level CryptoProvider when both
    // `ring` and `aws-lc-rs` end up in the dep graph. Server paths install
    // one before their first handshake; a client-only program (no tls/https
    // server) reached `ClientConfig::builder()` with none installed once
    // #4971 made `tls.connect` actually resolve its host. Idempotent —
    // `install_default` errors (ignored) if a provider is already set.
    let _ = rustls::crypto::ring::default_provider().install_default();
    if !verify {
        return client_config_with(Arc::new(AcceptAnyChain), data);
    }
    let verifier = data.and_then(|data| data.verifier.clone());
    let verifier = verifier.unwrap_or_else(|| Arc::new(node_verifier(data)));
    client_config_with(verifier, data)
}

impl TlsClientConfigData {
    pub(crate) fn drop_verifier(&mut self) {
        self.verifier = None;
    }

    /// Keep the rejecting client's verifier until the handshake has read it: it
    /// can hold a root store of its own.
    pub(crate) fn with_verifier(mut self) -> Self {
        self.verifier = Some(Arc::new(node_verifier(Some(&self))));
        self
    }
}

/// The verifier a rejecting client with these options runs: it trusts the
/// `ca` option when given, else the system's roots.
fn node_verifier(data: Option<&TlsClientConfigData>) -> NodeVerifier {
    let skip_hostname = data.is_some_and(|data| data.custom_identity);
    let context = data.map(|data| &data.context);
    let (built_in, ca) = trust(
        context.and_then(|context| context.ca.as_deref()),
        context.map_or(&[], |context| &context.identity.issuers),
    );
    let partial = data.and_then(|data| data.context.allow_partial_trust_chain);
    NodeVerifier::new(built_in, &ca, skip_hostname).allow_partial_chain(partial == Some(true))
}

/// The built-in roots and the PEM texts to trust with this `ca`, and with the
/// `issuers` that came in a `pfx`.
pub(crate) fn trust<'a>(
    ca: Option<&'a [Vec<u8>]>,
    issuers: &'a [Vec<u8>],
) -> (Arc<rustls::RootCertStore>, Cow<'a, [Vec<u8>]>) {
    match ca {
        Some(ca) if issuers.is_empty() => (rustls::RootCertStore::empty().into(), ca.into()),
        Some(ca) => (
            rustls::RootCertStore::empty().into(),
            [ca, issuers].concat().into(),
        ),
        None => (system_root_store(), issuers.into()),
    }
}

/// The system's roots, read once per process as Node does: macOS takes about
/// 90 ms, on the event loop, and every connection without a `ca` needs them.
fn system_root_store() -> Arc<rustls::RootCertStore> {
    static ROOTS: std::sync::OnceLock<Arc<rustls::RootCertStore>> = std::sync::OnceLock::new();
    if let Some(roots) = ROOTS.get() {
        return roots.clone();
    }
    let mut root_store = rustls::RootCertStore::empty();
    #[cfg(not(target_os = "wasi"))]
    for cert in rustls_native_certs::load_native_certs().certs {
        let _ = root_store.add(cert);
    }
    #[cfg(target_os = "wasi")]
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let root_store = Arc::new(root_store);
    // A failed read stays out, so the next connection tries again.
    if !root_store.is_empty() {
        let _ = ROOTS.set(root_store.clone());
    }
    root_store
}

/// Lends the runtime what `getPeerCertificate(true)` needs to know the issuers,
/// and the exporter and the session of a socket's connection.
fn lend_verifier() {
    type SignedBy = unsafe extern "C" fn(*const u8, usize, *const u8, usize) -> i32;
    type ExportKeyingMaterial =
        unsafe extern "C" fn(f64, usize, *const u8, usize, *const u8, usize) -> f64;
    type IssuingRoot = unsafe extern "C" fn(*const u8, usize, i32, &mut *const u8) -> usize;
    unsafe extern "C" {
        fn js_tls_lend_verifier(signed_by: SignedBy, issuing_root: Option<IssuingRoot>);
        fn js_tls_lend_exporter(export: ExportKeyingMaterial);
        fn js_tls_lend_session(session: unsafe extern "C" fn(f64) -> f64);
    }
    unsafe extern "C" fn signed_by(
        certificate: *const u8,
        certificate_len: usize,
        issuer: *const u8,
        issuer_len: usize,
    ) -> i32 {
        // SAFETY: the runtime passes two live slices.
        let (certificate, issuer) = unsafe {
            (
                std::slice::from_raw_parts(certificate, certificate_len),
                std::slice::from_raw_parts(issuer, issuer_len),
            )
        };
        openssl_chain::der_signed_by(certificate, issuer).map_or(-1, i32::from)
    }
    unsafe extern "C" fn issuing_root(
        certificate: *const u8,
        certificate_len: usize,
        wanted: i32,
        root: &mut *const u8,
    ) -> usize {
        // SAFETY: the runtime passes a live slice.
        let certificate = unsafe { std::slice::from_raw_parts(certificate, certificate_len) };
        let wanted = (wanted >= 0).then_some(wanted == 1);
        let found = openssl_chain::issuing_root(certificate, system_root_certificates(), wanted);
        *root = found.map_or(std::ptr::null(), <[u8]>::as_ptr);
        found.map_or(0, <[u8]>::len)
    }
    // SAFETY: the functions keep the contract of the runtime's types.
    unsafe {
        js_tls_lend_verifier(signed_by, Some(issuing_root));
        js_tls_lend_exporter(crate::payload_tls::export_keying_material);
        js_tls_lend_session(crate::payload_tls::session);
    }
}

/// The certificates [`system_root_store`] was made from, of which it keeps only
/// the name and key. Read on the first `getPeerCertificate(true)` that needs one.
fn system_root_certificates() -> &'static [rustls::pki_types::CertificateDer<'static>] {
    #[cfg(target_os = "wasi")]
    return &[];
    #[cfg(not(target_os = "wasi"))]
    {
        static ROOTS: std::sync::OnceLock<Vec<rustls::pki_types::CertificateDer<'static>>> =
            std::sync::OnceLock::new();
        ROOTS.get_or_init(|| rustls_native_certs::load_native_certs().certs)
    }
}

fn client_config_with(
    verifier: Arc<dyn ServerCertVerifier>,
    data: Option<&TlsClientConfigData>,
) -> Result<Arc<rustls::ClientConfig>, String> {
    let Some(data) = data else {
        return ClientContext::default().config(verifier).map(Arc::new);
    };
    let mut config = data.context.config(verifier)?;
    config.alpn_protocols = data.alpn_protocols.clone();
    config.enable_sni = data.host_without_sni.is_none();
    Ok(Arc::new(config))
}

/// The handshake outcome a socket publishes to JS, read out of the turnloop
/// path's unbuffered session: what `socket.authorized` / `getProtocol()` /
/// `getPeerCertificate()` report.
pub(crate) struct HandshakeFacts {
    pub(crate) protocol: &'static str,
    pub(crate) cipher: Option<(String, String)>,
    pub(crate) alpn: Vec<u8>,
    pub(crate) peer: Vec<u8>,
    pub(crate) issuers: PeerIssuers,
    pub(crate) own_certificate: Vec<u8>,
    pub(crate) authorized: bool,
    /// `socket.authorizationError` when `authorized` is false.
    pub(crate) authorization_error: Option<&'static str>,
    /// The server does not take this client.
    pub(crate) refused: bool,
    pub(crate) servername: String,
    pub(crate) server: bool,
    /// The handshake resumed an earlier session, so no certificate was sent.
    pub(crate) resumed: bool,
    /// A client session's `checkServerIdentity` step; a server has none.
    pub(crate) check_identity: Option<CheckIdentity>,
}

/// Takes the socket and [`HandshakeFacts::resumed`]; `Err` is what the callback threw.
pub(crate) type CheckIdentity = fn(f64, bool) -> Result<f64, f64>;

/// What `getPeerCertificate(true)` looks for the issuers of a peer in, as DER
/// one after another.
#[derive(Clone, Default)]
pub struct PeerIssuers {
    /// The certificates after the leaf that can be an issuer.
    pub sent: Vec<u8>,
    /// Those of `ca` that issued the chain.
    pub trusted: Vec<u8>,
    pub trusts_default_roots: bool,
}

impl PeerIssuers {
    pub(crate) fn of(chain: &[Vec<u8>], verifier: Option<&NodeVerifier>) -> Self {
        lend_verifier();
        Self {
            sent: openssl_chain::sent_issuers(chain),
            trusted: verifier
                .map(|verifier| verifier.trusted_issuers(chain))
                .unwrap_or_default(),
            trusts_default_roots: verifier.is_some_and(NodeVerifier::trusts_built_in),
        }
    }
}

impl HandshakeFacts {
    pub(crate) fn from_session(
        session: &crate::turnloop_tls::TlsSession,
        servername: &str,
        verify: bool,
        data: Option<&TlsClientConfigData>,
    ) -> Self {
        let chain = session.peer_certificates().unwrap_or_default();
        let accepted = session.accepted();
        let verifier = match accepted {
            Some(accepted) => accepted.trust(),
            None => data.and_then(|data| data.verifier.as_deref()),
        };
        // A rejecting client session has already verified its peer.
        let client = match (accepted, session.server_name().filter(|_| !verify)) {
            (Some(accepted), _) => accepted.client(&chain),
            (None, Some(name)) => {
                let verdict = permissive::verdict(
                    verifier.map(|verifier| verifier as _),
                    &chain,
                    name,
                    rustls::pki_types::UnixTime::now(),
                );
                crate::server_tls::Client {
                    authorized: verdict.is_ok(),
                    error: verdict.err(),
                    refused: false,
                }
            }
            (None, None) => crate::server_tls::Client {
                authorized: session.is_client(),
                error: None,
                refused: false,
            },
        };
        Self {
            protocol: session.protocol_version(),
            cipher: session.cipher_names(),
            alpn: session.alpn_protocol().unwrap_or_default(),
            authorized: client.authorized,
            authorization_error: client.error,
            refused: client.refused,
            peer: chain.first().cloned().unwrap_or_default(),
            issuers: PeerIssuers::of(&chain, verifier),
            own_certificate: accepted
                .map_or_else(|| own_certificate(data), |accepted| accepted.certificate()),
            servername: accepted
                .and_then(|accepted| accepted.requested_name())
                .unwrap_or(servername)
                .to_string(),
            server: !session.is_client(),
            resumed: session.resumed(),
            check_identity: None,
        }
    }
}

fn own_certificate(data: Option<&TlsClientConfigData>) -> Vec<u8> {
    data.map(|data| {
        CertificateDer::pem_slice_iter(data.context.certificate_pem())
            .flatten()
            .next()
            .map(|cert| cert.as_ref().to_vec())
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

// ─── FFI: tls.connect ────────────────────────────────────────────────────────

/// `tls.connect(...)` — opens a plain TCP socket and runs the TLS handshake
/// before firing `'connect'`/`'secureConnect'`. Use this for HTTPS-style
/// protocols that start TLS from byte 0.
///
/// Resolves Node's overloads plus Perry's legacy positional form (#4971 —
/// pre-fix only the legacy form existed; `tls.connect({ port })` had its
/// options object string-coerced by the NA_STR table row, returned handle 0,
/// and every method call on the "socket" hit the runtime's null-pointer
/// guard):
///
/// - `tls.connect(options[, callback])` — `port` required; `host`/`hostname`
///   default `"localhost"`; `servername` defaults to the host;
///   `rejectUnauthorized: false` disables cert verification.
/// - `tls.connect(port[, host][, options][, callback])`
/// - Legacy Perry positional: `tls.connect(host, port, servername?, verify?)`.
///
/// The `callback` (whichever slot it lands in) registers as a
/// `'secureConnect'` listener, matching the Node spec.
///
/// # Safety
///
/// All four args must be raw NaN-boxed Perry-runtime values per the codegen
/// ABI — see `NA_F64` lowering in perry-codegen.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_connect(arg1: f64, arg2: f64, arg3: f64, arg4: f64) -> i64 {
    unsafe {
        // `js_tls_prepare_connect` may invoke a user-replaced createSecureContext
        // before overload resolution. Keep every incoming value in the runtime's
        // moving-GC root stack, and re-read the selected options/callback values
        // after every later callback-capable runtime call.
        let root_scope = perry_ffi::TransientRootScope::enter();
        let rooted_args = [
            root_scope.root_nanbox(arg1),
            root_scope.root_nanbox(arg2),
            root_scope.root_nanbox(arg3),
            root_scope.root_nanbox(arg4),
        ];
        unsafe extern "C" {
            fn js_tls_prepare_connect();
        }
        js_tls_prepare_connect();
        unsafe extern "C" {
            fn js_net_validate_connect_port(value: f64);
        }
        use crate::{
            get_object_number_field, get_object_string_field, is_nanboxed_pointer,
            jsvalue_to_owned_string,
        };
        use perry_ffi::JsValue;

        unsafe extern "C" {
            fn js_value_is_closure(value_bits: i64) -> i32;
        }
        let is_closure =
            |v: f64| is_nanboxed_pointer(v) && js_value_is_closure(v.to_bits() as i64) != 0;
        let as_string = |v: f64| -> Option<String> {
            // #1781: accept BOTH heap (STRING_TAG) and inline SSO
            // (SHORT_STRING_TAG) strings. The strict `is_string()` matched
            // STRING_TAG only, so a short tls arg (`tls.connect("h", …)`)
            // was dropped before `js_get_string_pointer_unified` — which
            // already materializes either repr — ever ran.
            if !JsValue::from_bits(v.to_bits()).is_any_string() {
                return None;
            }
            jsvalue_to_owned_string(v)
        };

        let (host, port, servername, verify, callback_arg, metadata_options_arg);
        let mut path = None;
        let legacy = JsValue::from_bits(rooted_args[1].get().to_bits()).is_number();
        if let Some(name) = as_string(rooted_args[0].get())
            .filter(|name| !legacy && !name.is_empty() && name.trim().parse::<f64>().is_err())
        {
            // Node path form: tls.connect(path[, options][, cb]).
            let options = [1, 2].into_iter().find(|&index| {
                let value = rooted_args[index].get();
                is_nanboxed_pointer(value) && !is_closure(value)
            });
            let text = |key| {
                options.and_then(|index| get_object_string_field(rooted_args[index].get(), key))
            };
            host = text("host")
                .filter(|host| !host.is_empty())
                .unwrap_or_else(|| "localhost".to_string());
            servername = text("servername").unwrap_or_default();
            verify = options
                .and_then(|index| reject_unauthorized(rooted_args[index].get()))
                .unwrap_or(true);
            callback_arg = [1, 2]
                .into_iter()
                .find(|&index| is_closure(rooted_args[index].get()));
            metadata_options_arg = options;
            port = 0;
            path = Some(name);
        } else if let Some(h) = as_string(rooted_args[0].get()) {
            // Legacy Perry positional: (host, port, servername?, verify?).
            let p = JsValue::from_bits(rooted_args[1].get().to_bits());
            if !p.is_number() {
                return 0;
            }
            port = p.to_number() as u16;
            servername = as_string(rooted_args[2].get()).unwrap_or_else(|| h.clone());
            host = h;
            verify = rooted_args[3].get().to_bits() != JsValue::FALSE.bits();
            callback_arg = None;
            metadata_options_arg = None;
        } else if JsValue::from_bits(rooted_args[0].get().to_bits()).is_number() {
            // Node positional form: tls.connect(port[, host][, options][, cb]).
            js_net_validate_connect_port(rooted_args[0].get());
            port = JsValue::from_bits(rooted_args[0].get().to_bits()).to_number() as u16;
            let mut opt_host: Option<String> = None;
            let mut opts_arg: Option<usize> = None;
            let mut cb_arg: Option<usize> = None;
            for index in [1, 2, 3] {
                let v = rooted_args[index].get();
                if opt_host.is_none()
                    && let Some(h) = as_string(v)
                {
                    opt_host = Some(h);
                    continue;
                }
                if is_closure(v) {
                    cb_arg = cb_arg.or(Some(index));
                } else if is_nanboxed_pointer(v) {
                    opts_arg = opts_arg.or(Some(index));
                }
            }
            if let Some(index) = opts_arg {
                unsafe extern "C" {
                    fn js_tls_validate_positional_connect_options(options: f64);
                }
                js_tls_validate_positional_connect_options(rooted_args[index].get());
            }
            host = opt_host
                .or_else(|| {
                    opts_arg.and_then(|index| {
                        let options = rooted_args[index].get();
                        get_object_string_field(options, "host").or_else(|| {
                            get_object_string_field(rooted_args[index].get(), "hostname")
                        })
                    })
                })
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| "localhost".to_string());
            servername = opts_arg
                .and_then(|index| get_object_string_field(rooted_args[index].get(), "servername"))
                .unwrap_or_else(|| host.clone());
            verify = opts_arg
                .and_then(|index| reject_unauthorized(rooted_args[index].get()))
                .unwrap_or(true);
            callback_arg = cb_arg;
            metadata_options_arg = opts_arg;
        } else if is_nanboxed_pointer(rooted_args[0].get()) && !is_closure(rooted_args[0].get()) {
            // Node options form: tls.connect(options[, callback]).
            unsafe extern "C" {
                fn js_tls_validate_connect_options(options: f64);
            }
            js_tls_validate_connect_options(rooted_args[0].get());
            if let Some(socket_value) =
                crate::get_object_value_field(rooted_args[0].get(), "socket")
                && !JsValue::from_bits(socket_value.to_bits()).is_undefined()
            {
                let parent = root_scope.root_nanbox(socket_value);
                let mut config = tls_client_config_data(rooted_args[0].get());
                crate::payload_socket::link(parent.get());
                let owner =
                    root_scope.root_nanbox(crate::payload_socket::new_tls_wrapper(parent.get()));
                let host = get_object_string_field(rooted_args[0].get(), "host")
                    .or_else(|| get_object_string_field(rooted_args[0].get(), "hostname"))
                    .unwrap_or_else(|| "localhost".to_owned());
                let servername = get_object_string_field(rooted_args[0].get(), "servername")
                    .unwrap_or_else(|| host.clone());
                let verify = reject_unauthorized(rooted_args[0].get()).unwrap_or(true);
                config.host.clone_from(&host);
                record_start(owner.get(), rooted_args[0].get(), &servername);
                record_connect_target(owner.get(), &rooted_args);
                if servername.is_empty() {
                    verify_without_sni(owner.get(), &mut config, host);
                }
                crate::payload_socket::once(owner.get(), "secureConnect", rooted_args[1].get());
                if crate::payload_transport::socket_ptr(crate::payload_socket::link(parent.get()))
                    .is_err()
                {
                    crate::payload_io::queue_closed_wrapper(owner.get());
                    return crate::payload_transport::raw_owner(owner.get());
                }
                let installed =
                    crate::payload_tls::install_client(owner.get(), servername, verify, config);
                if let Err(message) = installed {
                    defer_failure(owner.get(), &message);
                }
                return crate::payload_transport::raw_owner(owner.get());
            }
            path = get_object_string_field(rooted_args[0].get(), "path")
                .filter(|path| !path.is_empty());
            port = match get_object_number_field(rooted_args[0].get(), "port") {
                _ if path.is_some() => 0,
                Some(p) => {
                    js_net_validate_connect_port(p);
                    p as u16
                }
                None => return 0,
            };
            host = match get_object_string_field(rooted_args[0].get(), "host")
                .or_else(|| get_object_string_field(rooted_args[0].get(), "hostname"))
            {
                Some(h) if !h.is_empty() => h,
                _ => "localhost".to_string(),
            };
            // The server of a path is told no name that the program did not give.
            servername = get_object_string_field(rooted_args[0].get(), "servername")
                .unwrap_or_else(|| {
                    path.as_ref()
                        .map_or_else(|| host.clone(), |_| String::new())
                });
            verify = reject_unauthorized(rooted_args[0].get()).unwrap_or(true);
            callback_arg = is_closure(rooted_args[1].get()).then_some(1);
            metadata_options_arg = Some(0);
        } else {
            return 0;
        }

        let metadata_options = || {
            metadata_options_arg
                .map(|index| rooted_args[index].get())
                .unwrap_or_else(|| f64::from_bits(0x7FFC_0000_0000_0001))
        };
        let mut config = tls_client_config_data(metadata_options());
        config.host.clone_from(&host);
        let owner = root_scope.root_nanbox(crate::payload_socket::new_socket(
            crate::payload_io::ROUTE,
            metadata_options(),
        ));
        record_start(owner.get(), metadata_options(), &servername);
        record_connect_target(owner.get(), &rooted_args);
        if servername.is_empty() {
            verify_without_sni(owner.get(), &mut config, host.clone());
        }
        if let Some(index) = callback_arg {
            crate::payload_socket::once(owner.get(), "secureConnect", rooted_args[index].get());
        }
        if signal_is_pre_aborted(metadata_options()) {
            defer_failure(owner.get(), "ABORT_ERR:The operation was aborted");
            return crate::payload_transport::raw_owner(owner.get());
        }
        let connect_options = root_scope.root_nanbox(match &path {
            Some(path) => {
                let options =
                    root_scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
                let path = crate::payload_events::string(path);
                crate::payload_transport::own_set(options.get(), "path", path);
                options.get()
            }
            None => crate::payload_lookup::connect_options(
                metadata_options_arg.map(|index| rooted_args[index].get()),
                port,
                &host,
            ),
        });
        crate::payload_socket::connect(
            owner.get(),
            connect_options.get(),
            crate::payload_transport::undefined(),
            crate::payload_transport::undefined(),
        );
        if let Ok(payload) =
            crate::payload_transport::socket_ptr(crate::payload_socket::link(owner.get()))
        {
            (*payload).ext.direct_tls = Some(crate::payload_transport::DirectTls {
                servername,
                verify,
                config,
                begin: crate::payload_tls::begin_direct,
            });
        }
        crate::payload_transport::raw_owner(owner.get())
    }
}

/// Collision-proof entry point for AOT calls. Both bundled stdlib net and
/// perry-ext-net export `js_tls_connect`; auto-optimized binaries may bind the
/// shared name to the bundled registry while their event pump owns ext-net
/// sockets. Keep generated TLS clients in the same backend as the pump.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_ext_tls_connect(
    arg1: f64,
    arg2: f64,
    arg3: f64,
    arg4: f64,
) -> i64 {
    unsafe { js_tls_connect(arg1, arg2, arg3, arg4) }
}

/// What the error of a connection that ends too early says of its target.
pub(crate) const CONNECT_TARGET: [&str; 4] = ["path", "host", "port", "localAddress"];

/// Keeps [`CONNECT_TARGET`] as the arguments of `tls.connect` give it.
unsafe fn record_connect_target(owner: f64, args: &[perry_ffi::TransientRootedNanbox]) {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let target = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    unsafe extern "C" {
        fn js_value_is_closure(value_bits: i64) -> i32;
    }
    for key in CONNECT_TARGET {
        let mut found = JsValue::UNDEFINED;
        for (index, arg) in args.iter().enumerate() {
            let value = JsValue::from_bits(arg.get().to_bits());
            // A string in front names the path, unless a port follows it.
            let is_path = index == 0 && !JsValue::from_bits(args[1].get().to_bits()).is_number();
            let given = match key {
                "port" if value.is_number() => value,
                "path" if value.is_any_string() && is_path => value,
                "host" if value.is_any_string() && !is_path => value,
                _ if value.is_pointer()
                    && unsafe { js_value_is_closure(value.bits() as i64) } == 0 =>
                {
                    let field = unsafe { crate::get_object_value_field(arg.get(), key) };
                    field.map_or(JsValue::UNDEFINED, |field| {
                        JsValue::from_bits(field.to_bits())
                    })
                }
                _ => continue,
            };
            if !given.is_undefined() {
                found = given;
                break;
            }
        }
        crate::payload_transport::own_set(target.get(), key, f64::from_bits(found.bits()));
    }
    let state = crate::payload_socket::state(owner.get());
    crate::payload_transport::record_set(state, "connectTarget", target.get());
}

unsafe fn record_start(owner: f64, options: f64, servername: &str) {
    unsafe {
        unsafe extern "C" {
            fn js_tls_client_record_start(handle: i64, options: f64, name: *const u8, len: usize);
            fn js_tls_client_attach_socket_prototype(handle: i64);
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let owner = scope.root_nanbox(owner);
        let options = scope.root_nanbox(options);
        js_tls_client_attach_socket_prototype(crate::payload_transport::raw_owner(owner.get()));
        js_tls_client_record_start(
            crate::payload_transport::raw_owner(owner.get()),
            options.get(),
            servername.as_ptr(),
            servername.len(),
        );
    }
}

/// `servername: ""` sends no SNI, and the host is the name to verify.
fn verify_without_sni(owner: f64, config: &mut TlsClientConfigData, host: String) {
    let state = crate::payload_socket::state(owner);
    crate::native_transport::set_identity_host(state, &host);
    config.host_without_sni = Some(host);
}

pub(crate) fn defer_failure(owner: f64, message: &str) {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let (code, message) = message
        .split_once(':')
        .unwrap_or(("ERR_TLS_HANDSHAKE_FAILED", message));
    let error = scope.root_nanbox(crate::payload_socket::error(code, message.trim_start()));
    if code == "ABORT_ERR" {
        crate::payload_transport::own_set(
            error.get(),
            "name",
            crate::payload_events::string("AbortError"),
        );
    }
    // Explicit release happens now; the ordinary terminal job or the driver's
    // Closed completion delivers error/close after callers attach listeners.
    crate::payload_socket::destroy(owner.get(), error.get());
}
