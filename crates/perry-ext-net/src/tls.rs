//! rustls client config for `tls.connect` and the `socket.upgradeToTLS`
//! mid-stream upgrade. Split out of `lib.rs` (#1852) to keep that file under
//! the 2000-line gate. The handshake itself runs over the socket's turnloop
//! handle (`turnloop_tls_io`).

use std::sync::Arc;

use perry_ffi::{js_array_get, js_array_length, ArrayHeader, JsValue};
// `rustls` is this crate's own direct dependency — the same rustls 0.23
// `turnloop-tls` re-exports, which is why the config types unify with
// `turnloop_tls_io`'s `Arc<rustls::ClientConfig>`.
use rustls::client::danger::ServerCertVerifier;

#[derive(Clone, Default)]
pub(crate) struct TlsClientConfigData {
    ca: Option<Vec<Vec<u8>>>,
    cert: Vec<u8>,
    key: Vec<u8>,
    alpn_protocols: Vec<Vec<u8>>,
    version_mask: i32,
    custom_identity: bool,
    allow_partial_trust_chain: bool,
    /// The host an empty `servername` leaves to verify; no SNI is sent.
    pub(crate) host_without_sni: Option<String>,
    /// The verifier of a rejecting client. With `rejectUnauthorized: false` it
    /// decides `socket.authorized` once the handshake is done.
    verifier: Option<Arc<NodeVerifier>>,
    /// For the connection that a server of this process gives this client.
    pub(crate) choice: Option<Arc<crate::Choice>>,
}

impl TlsClientConfigData {
    pub(crate) fn for_cached_config(verifier: Arc<NodeVerifier>, certificate_pem: Vec<u8>) -> Self {
        Self {
            verifier: Some(verifier),
            cert: certificate_pem,
            ..Self::default()
        }
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        fn vectors(values: &Vec<Vec<u8>>) -> usize {
            values.capacity() * std::mem::size_of::<Vec<u8>>()
                + values.iter().map(Vec::capacity).sum::<usize>()
        }
        self.ca.as_ref().map_or(0, vectors)
            + self.cert.capacity()
            + self.key.capacity()
            + vectors(&self.alpn_protocols)
    }

    /// The configuration an **in-process** caller needs: an ALPN list, and
    /// everything else left at the platform default.
    ///
    /// Every other constructor reads JS values (`ca`, `cert`, `key`,
    /// `secureContext`), which a caller with no options object cannot produce.
    /// `http2.connect('https://…')` is that caller: it has an authority and a
    /// protocol requirement and nothing else, and before this it had no way to
    /// say so — which is the whole reason `turnloop_tls_io` exposed only a
    /// server installer.
    pub(crate) fn for_alpn(alpn_protocols: Vec<Vec<u8>>, ca: Option<Vec<Vec<u8>>>) -> Self {
        Self {
            alpn_protocols,
            ca,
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

unsafe fn option_value(options: f64, secure_context: f64, name: &str) -> Option<f64> {
    unsafe {
        crate::get_object_value_field(options, name).and_then(|value| {
            let js = JsValue::from_bits(value.to_bits());
            if js.is_undefined() {
                crate::get_object_value_field(secure_context, name)
            } else {
                Some(value)
            }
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
            let array = crate::unbox_pointer(value) as *const ArrayHeader;
            return (0..js_array_length(array))
                .filter_map(|index| {
                    let item = f64::from_bits(js_array_get(array, index).bits());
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

unsafe fn tls_client_config_data(options: f64) -> TlsClientConfigData {
    unsafe {
        unsafe extern "C" {
            fn js_tls_secure_context_fields(value: f64) -> f64;
        }
        let secure_context = crate::get_object_value_field(options, "secureContext")
            .unwrap_or_else(|| f64::from_bits(JsValue::UNDEFINED.bits()));
        let secure_context = js_tls_secure_context_fields(secure_context);
        let ca = trusted_ca(option_value(options, secure_context, "ca"));
        let cert = option_value(options, secure_context, "cert")
            .and_then(|value| value_bytes(value))
            .unwrap_or_default();
        let key = option_value(options, secure_context, "key")
            .and_then(|value| value_bytes(value))
            .unwrap_or_default();
        let alpn_protocols = option_value(options, secure_context, "ALPNProtocols")
            .map(|value| parse_alpn(value))
            .unwrap_or_default();
        unsafe extern "C" {
            fn js_tls_effective_version_mask(options: f64) -> i32;
            fn js_is_truthy(value: f64) -> i32;
        }
        // A given context decides alone: the connection's own option can neither
        // widen nor narrow what it trusts.
        let trust_options = if js_is_truthy(secure_context) != 0 {
            secure_context
        } else {
            options
        };
        TlsClientConfigData {
            ca,
            cert,
            key,
            alpn_protocols,
            version_mask: js_tls_effective_version_mask(options),
            custom_identity: option_value(options, secure_context, "checkServerIdentity")
                .is_some_and(|value| {
                    let js = JsValue::from_bits(value.to_bits());
                    !js.is_undefined() && !js.is_null()
                }),
            allow_partial_trust_chain: crate::get_object_value_field(
                trust_options,
                "allowPartialTrustChain",
            )
            .is_some_and(|value| js_is_truthy(value) != 0),
            host_without_sni: None,
            verifier: None,
            choice: None,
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

#[cfg(not(any(target_os = "wasi", target_os = "ios", target_os = "android")))]
unsafe fn run_server_callbacks(
    port: u16,
    servername: &str,
    options: f64,
    chosen: &mut *const crate::Choice,
) -> i32 {
    unsafe {
        unsafe extern "C" {
            fn js_tls_client_preflight(
                port: f64,
                servername_ptr: *const u8,
                servername_len: usize,
                options: f64,
                chosen: *mut *const std::ffi::c_void,
            ) -> i32;
        }
        js_tls_client_preflight(
            port as f64,
            servername.as_ptr(),
            servername.len(),
            options,
            std::ptr::from_mut(chosen).cast(),
        )
    }
}

#[cfg(any(target_os = "wasi", target_os = "ios", target_os = "android"))]
unsafe fn run_server_callbacks(
    _port: u16,
    _servername: &str,
    _options: f64,
    _chosen: &mut *const crate::Choice,
) -> i32 {
    // This hook selects callbacks on an in-process stdlib TLS server. WASI,
    // iOS and Android do not link that server (perry-stdlib's `tls` module is
    // desktop only), so nothing defines `js_tls_client_preflight` there and a
    // program importing `node:http` did not link. rustls still negotiates
    // SNI/ALPN on the wire.
    0
}

/// Runs the callbacks of a server of this process that listens on `port`.
unsafe fn tls_preflight(
    port: u16,
    servername: &str,
    options: f64,
) -> Result<Option<Arc<crate::Choice>>, &'static str> {
    let mut chosen = std::ptr::null();
    match unsafe { run_server_callbacks(port, servername, options, &mut chosen) } {
        // SAFETY: A successful call gives the reference it holds in `chosen`.
        0 => Ok((!chosen.is_null()).then(|| unsafe { Arc::from_raw(chosen) })),
        code => Err(preflight_error(code)),
    }
}

fn preflight_error(code: i32) -> &'static str {
    match code {
        1 => "ERR_TLS_ALPN_CALLBACK_INVALID_RESULT",
        2 => concat!(
            "ERR_SSL_TLSV1_ALERT_NO_APPLICATION_PROTOCOL:",
            "ERR_SSL_TLSV1_ALERT_NO_APPLICATION_PROTOCOL"
        ),
        3 => "ERR_TLS_SNI_CALLBACK_FAILED",
        _ => "ERR_TLS_HANDSHAKE_FAILED",
    }
}

#[cfg(test)]
#[path = "tls/rejection_tests.rs"]
mod rejection_tests;

mod node_verifier;
pub(crate) use node_verifier::node_cause;
pub use node_verifier::{certificate_common_name, NodeVerifier};
mod openssl_chain;
pub(crate) mod permissive;
pub use permissive::AcceptAnyChain;

fn signature_algorithms() -> rustls::crypto::WebPkiSupportedAlgorithms {
    rustls::crypto::ring::default_provider().signature_verification_algorithms
}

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
    let (built_in, ca) = trust(data.and_then(|data| data.ca.as_deref()));
    NodeVerifier::new(built_in, ca, skip_hostname)
        .allow_partial_chain(data.is_some_and(|data| data.allow_partial_trust_chain))
}

/// The built-in roots and the PEM texts to trust with this `ca`.
fn trust(ca: Option<&[Vec<u8>]>) -> (Arc<rustls::RootCertStore>, &[Vec<u8>]) {
    match ca {
        Some(ca) => (rustls::RootCertStore::empty().into(), ca),
        None => (system_root_store(), &[]),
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

/// Lends the runtime what `getPeerCertificate(true)` needs to know the issuers.
fn lend_verifier() {
    type SignedBy = unsafe extern "C" fn(*const u8, usize, *const u8, usize) -> i32;
    type IssuingRoot = unsafe extern "C" fn(*const u8, usize, i32, &mut *const u8) -> usize;
    unsafe extern "C" {
        fn js_tls_lend_verifier(signed_by: SignedBy, issuing_root: Option<IssuingRoot>);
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
    // SAFETY: both functions keep the contract of the runtime's types.
    unsafe { js_tls_lend_verifier(signed_by, Some(issuing_root)) }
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
    let versions = protocol_versions(data.map_or(0b11, |data| data.version_mask));
    let builder = rustls::ClientConfig::builder_with_provider(
        rustls::crypto::ring::default_provider().into(),
    )
    .with_protocol_versions(&versions)
    .map_err(|error| format!("tls protocol versions: {error}"))?
    .dangerous()
    .with_custom_certificate_verifier(verifier);
    let mut config = if let Some((certs, key)) = data.and_then(client_auth_material) {
        builder
            .with_client_auth_cert(certs, key)
            .map_err(|error| format!("tls client certificate: {error}"))?
    } else {
        builder.with_no_client_auth()
    };
    if let Some(data) = data {
        config.alpn_protocols = data.alpn_protocols.clone();
        config.enable_sni = data.host_without_sni.is_none();
    }
    Ok(Arc::new(config))
}

fn client_auth_material(
    data: &TlsClientConfigData,
) -> Option<(
    Vec<rustls::pki_types::CertificateDer<'static>>,
    rustls::pki_types::PrivateKeyDer<'static>,
)> {
    let mut cert_cursor = std::io::Cursor::new(&data.cert);
    let certs: Vec<_> = rustls_pemfile::certs(&mut cert_cursor).flatten().collect();
    if certs.is_empty() {
        return None;
    }
    let mut key_cursor = std::io::Cursor::new(&data.key);
    let key = rustls_pemfile::private_key(&mut key_cursor)
        .ok()
        .flatten()?;
    Some((certs, key))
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
    /// A client session's `checkServerIdentity` step; a server has none. It
    /// takes `resumed`, and `Err` is what the callback threw.
    pub(crate) check_identity: Option<fn(f64, bool) -> Result<f64, f64>>,
}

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
        let mut cursor = std::io::Cursor::new(&data.cert);
        let certificate = rustls_pemfile::certs(&mut cursor)
            .flatten()
            .next()
            .map(|cert| cert.as_ref().to_vec())
            .unwrap_or_default();
        certificate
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
            get_object_bool_field, get_object_number_field, get_object_string_field,
            is_nanboxed_pointer, jsvalue_to_owned_string,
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
        // Cert verification only goes off when the caller says so explicitly —
        // a missing/undefined flag keeps it on.
        let explicitly_off = |v: f64| -> bool {
            let j = JsValue::from_bits(v.to_bits());
            (j.is_bool() && !j.to_bool()) || (j.is_number() && j.to_number() == 0.0)
        };

        let (host, port, servername, verify, callback_arg, metadata_options_arg);
        if let Some(h) = as_string(rooted_args[0].get()) {
            // Legacy Perry positional: (host, port, servername?, verify?).
            let p = JsValue::from_bits(rooted_args[1].get().to_bits());
            if !p.is_number() {
                return 0;
            }
            port = p.to_number() as u16;
            servername = as_string(rooted_args[2].get()).unwrap_or_else(|| h.clone());
            host = h;
            verify = !explicitly_off(rooted_args[3].get());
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
                if opt_host.is_none() {
                    if let Some(h) = as_string(v) {
                        opt_host = Some(h);
                        continue;
                    }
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
                .and_then(|index| {
                    get_object_bool_field(rooted_args[index].get(), "rejectUnauthorized")
                })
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
            {
                if !JsValue::from_bits(socket_value.to_bits()).is_undefined() {
                    let parent = root_scope.root_nanbox(socket_value);
                    crate::payload_socket::link(parent.get());
                    let owner = root_scope
                        .root_nanbox(crate::payload_socket::new_tls_wrapper(parent.get()));
                    let host = get_object_string_field(rooted_args[0].get(), "host")
                        .or_else(|| get_object_string_field(rooted_args[0].get(), "hostname"))
                        .unwrap_or_else(|| "localhost".to_owned());
                    let servername = get_object_string_field(rooted_args[0].get(), "servername")
                        .unwrap_or_else(|| host.clone());
                    let verify = get_object_bool_field(rooted_args[0].get(), "rejectUnauthorized")
                        .unwrap_or(true);
                    let mut config = tls_client_config_data(rooted_args[0].get());
                    record_start(owner.get(), rooted_args[0].get(), &servername);
                    record_connect_target(owner.get(), &rooted_args);
                    if servername.is_empty() {
                        verify_without_sni(owner.get(), &mut config, host);
                    }
                    crate::payload_socket::once(owner.get(), "secureConnect", rooted_args[1].get());
                    if crate::payload_transport::socket_ptr(crate::payload_socket::link(
                        parent.get(),
                    ))
                    .is_err()
                    {
                        crate::payload_io::queue_closed_wrapper(owner.get());
                        return crate::payload_transport::raw_owner(owner.get());
                    }
                    let installed = tls_preflight(0, &servername, rooted_args[0].get())
                        .map_err(str::to_owned)
                        .and_then(|choice| {
                            config.choice = choice;
                            crate::payload_tls::install_client(
                                owner.get(),
                                servername,
                                verify,
                                config,
                            )
                        });
                    if let Err(message) = installed {
                        defer_failure(owner.get(), &message);
                    }
                    return crate::payload_transport::raw_owner(owner.get());
                }
            }
            port = match get_object_number_field(rooted_args[0].get(), "port") {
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
            servername = get_object_string_field(rooted_args[0].get(), "servername")
                .unwrap_or_else(|| host.clone());
            verify =
                get_object_bool_field(rooted_args[0].get(), "rejectUnauthorized").unwrap_or(true);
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
        match tls_preflight(port, &servername, metadata_options()) {
            Ok(choice) => config.choice = choice,
            Err(message) => {
                defer_failure(owner.get(), message);
                return crate::payload_transport::raw_owner(owner.get());
            }
        }
        let connect_options = root_scope.root_nanbox(crate::payload_lookup::connect_options(
            metadata_options_arg.map(|index| rooted_args[index].get()),
            port,
            &host,
        ));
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
pub unsafe extern "C" fn js_ext_tls_connect(arg1: f64, arg2: f64, arg3: f64, arg4: f64) -> i64 {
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
        for arg in args {
            let value = JsValue::from_bits(arg.get().to_bits());
            let given = match key {
                "port" if value.is_number() => value,
                "host" if value.is_any_string() => value,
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
    let error = scope.root_nanbox(crate::payload_socket::error(code, message));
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
