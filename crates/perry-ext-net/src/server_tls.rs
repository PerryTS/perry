//! The TLS side of `tls.createServer`, `https.createServer` and
//! `http2.createSecureServer`: which options they honour, and what the
//! certificate of a client is worth.
//!
//! As in Node, any certificate completes the handshake and is judged after it,
//! against the context its SNI selected. So the answer is the same for a
//! resumed session, which sends no certificate: it is judged again, never
//! remembered.

use std::net::SocketAddr;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{ClientHello, ProducesTickets, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{
    CipherSuite, DigitallySignedStruct, ServerConfig, SignatureAlgorithm, SignatureScheme,
};

use crate::tls::{self, permissive, NodeVerifier, PeerIssuers};

mod choice;
pub use choice::Choice;

/// An option that cannot be used: Node's `err.code`, empty for none, and a text.
pub type OptionError = (&'static str, String);

/// The options that decide a handshake.
#[derive(Clone, Default)]
pub struct ServerOptions {
    /// PEM texts, a key for each type of `cert`.
    pub key: Vec<Vec<u8>>,
    /// PEM chains, of which the last of each type counts.
    pub cert: Vec<Vec<u8>>,
    /// PEM texts; `None` trusts the default roots.
    pub ca: Option<Vec<Vec<u8>>>,
    /// Bit 0 is TLS 1.2 and bit 1 TLS 1.3; zero allows both, `TLS_VERSIONS_NONE` neither.
    pub version_mask: i32,
    pub request_cert: bool,
    /// `rejectUnauthorized: false`.
    pub accept_unauthorized: bool,
    /// The first option given that would restrict clients and is not supported.
    pub unsupported: Option<&'static str>,
    pub alpn: Vec<Vec<u8>>,
    pub ticketer: Option<Arc<dyn ProducesTickets>>,
    /// Milliseconds; `None` is Node's 120 seconds.
    pub handshake_timeout: Option<f64>,
}

/// `options.handshakeTimeout`; throws what Node throws for one of a wrong type.
fn handshake_timeout(value: f64) -> Option<f64> {
    unsafe extern "C" {
        fn js_is_truthy(value: f64) -> i32;
        fn js_runtime_describe_received(value: f64) -> f64;
    }
    // SAFETY: both take any live JS value.
    unsafe {
        if js_is_truthy(value) == 0 {
            return None;
        }
        if !perry_ffi::JsValue::from_bits(value.to_bits()).is_number() {
            let received = js_runtime_describe_received(value);
            let received = crate::jsvalue_to_owned_string(received).unwrap_or_default();
            perry_ffi::throw_with_code(
                &format!(
                    "The \"options.handshakeTimeout\" property must be of type number. \
                     Received {received}"
                ),
                "ERR_INVALID_ARG_TYPE",
                perry_ffi::ErrorKind::TypeError,
            );
        }
    }
    Some(value)
}

unsafe extern "C" {
    fn js_object_spread_fresh(prefix: f64, source: f64, tail: u32) -> f64;
    fn js_tls_create_secure_context(options: f64) -> f64;
    fn js_tls_effective_version_mask(options: f64) -> i32;
    fn js_tls_is_secure_context(value: f64) -> bool;
    fn js_tls_secure_context_fields(value: f64) -> f64;
}

/// `{ ...options }`: `https` and `http2` count only the own options.
///
/// # Safety
/// `options` is a live JS value.
pub unsafe fn own_options(options: f64) -> f64 {
    let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
    unsafe { js_object_spread_fresh(undefined, options, 0) }
}

impl ServerOptions {
    /// Reads all but `alpn` and `ticketer`, each option once. Throws what Node
    /// throws for an option of a wrong type.
    ///
    /// # Safety
    /// `options` is a live JS value.
    pub unsafe fn read(options: f64) -> Self {
        if !perry_ffi::JsValue::from_bits(options.to_bits()).is_pointer() {
            return Self::default();
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(options);
        // An ordinary read, so that an inherited option or a getter counts.
        let field = |name| unsafe { perry_ffi::runtime_get(options.get(), name) };
        let is = |name, constant: perry_ffi::JsValue| field(name).to_bits() == constant.bits();
        // SAFETY: every value read is used before the next allocation.
        let context = unsafe { Self::of_context(js_tls_create_secure_context(options.get())) };
        let sni = !unsafe { tls::is_empty_material(field(b"SNICallback")) };
        Self {
            request_cert: is(b"requestCert", perry_ffi::JsValue::TRUE),
            accept_unauthorized: is(b"rejectUnauthorized", perry_ffi::JsValue::FALSE),
            unsupported: context.unsupported.or(sni.then_some("SNICallback")),
            handshake_timeout: handshake_timeout(field(b"handshakeTimeout")),
            ..context
        }
    }

    /// Reads the `context` of `addContext`: a SecureContext, or options for one.
    /// A falsy one stands for no options.
    ///
    /// # Safety
    /// `context` is a live JS value.
    pub unsafe fn read_context(context: f64) -> Self {
        let scope = perry_ffi::TransientRootScope::enter();
        let context = scope.root_nanbox(context);
        // SAFETY: the new context is read before the next allocation.
        unsafe {
            Self::of_context(if js_tls_is_secure_context(context.get()) {
                context.get()
            } else {
                js_tls_create_secure_context(context.get())
            })
        }
    }

    /// What a SecureContext holds.
    unsafe fn of_context(context: f64) -> Self {
        let scope = perry_ffi::TransientRootScope::enter();
        // SAFETY: every value read is used before the next allocation.
        unsafe {
            let context = scope.root_nanbox(js_tls_secure_context_fields(context));
            let field = |name| perry_ffi::runtime_get(context.get(), name);
            Self {
                key: tls::material_list(field(b"key")).unwrap_or_default(),
                cert: tls::material_list(field(b"cert")).unwrap_or_default(),
                ca: tls::trusted_ca(Some(field(b"ca"))),
                version_mask: match crate::jsvalue_to_owned_string(field(b"secureProtocol")) {
                    Some(method) if method.ends_with("_client_method") => {
                        perry_ffi::TLS_VERSIONS_NONE
                    }
                    _ => js_tls_effective_version_mask(context.get()),
                },
                unsupported: (!tls::is_empty_material(field(b"crl"))).then_some("crl"),
                ..Self::default()
            }
        }
    }
}

/// Throws `error` to the program that gave the option.
pub fn throw_option_error((code, message): OptionError) -> ! {
    perry_ffi::throw_with_code(&message, code, perry_ffi::ErrorKind::Error)
}

fn require_object(value: f64, name: &str) {
    if !perry_ffi::JsValue::from_bits(value.to_bits()).is_pointer() {
        perry_ffi::throw_with_code(
            &format!("The \"{name}\" argument must be of type object"),
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        );
    }
}

/// What `createSecureContext` makes: a certificate to serve and whom to trust.
#[derive(Debug)]
struct Context {
    /// One of each type, the one that TLS 1.3 prefers first.
    keys: Vec<Arc<CertifiedKey>>,
    current: Current,
    /// Set when the server asks clients for a certificate.
    clients: Option<Arc<NodeVerifier>>,
    tls13: bool,
    config: Arc<ServerConfig>,
}

/// The configuration of one server, shared by its connections.
#[derive(Debug)]
pub struct ServerTls {
    default: RwLock<Arc<Context>>,
    /// `addContext`, oldest first. `None` leaves the default context in charge.
    named: RwLock<Vec<(String, Option<Arc<Context>>)>>,
    request_cert: bool,
    accept_unauthorized: bool,
    alpn: Vec<Vec<u8>>,
    ticketer: Option<Arc<dyn ProducesTickets>>,
    handshake_timeout: Option<Duration>,
}

impl ServerTls {
    /// A server without `key` or `cert` starts, and fails every handshake.
    pub fn new(options: ServerOptions) -> Result<Arc<Self>, OptionError> {
        let context = Context::new(&options)?;
        Ok(Arc::new(Self {
            default: RwLock::new(Arc::new(context)),
            named: RwLock::default(),
            request_cert: options.request_cert,
            accept_unauthorized: options.accept_unauthorized,
            alpn: options.alpn,
            ticketer: options.ticketer,
            // One of zero or less is none; the cap is that of a Node timer.
            handshake_timeout: Some(options.handshake_timeout.unwrap_or(120_000.0))
                .filter(|ms| *ms > 0.0)
                .map(|ms| Duration::from_millis(ms.clamp(1.0, f64::from(i32::MAX)) as u64)),
        }))
    }

    /// How long a client may take to complete the handshake.
    pub fn handshake_timeout(&self) -> Option<Duration> {
        self.handshake_timeout
    }

    /// `server.setSecureContext(options)`, for the connections after it.
    pub fn set_context(&self, options: ServerOptions) -> Result<(), OptionError> {
        let context = self.context(options)?;
        *self.default.write().unwrap() = Arc::new(context);
        Ok(())
    }

    /// `server.addContext(name, options)`; the last one that matches wins.
    pub fn add_context(&self, name: String, options: ServerOptions) -> Result<(), OptionError> {
        // Node makes a regular expression of the name and escapes all but these.
        if name.contains(['(', ')', '|']) {
            return Err((
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                format!("Perry does not support \"(\", \")\" and \"|\" in a server name: {name}"),
            ));
        }
        let context = self.context(options)?.selected_by_name();
        self.named
            .write()
            .unwrap()
            .push((name, context.map(Arc::new)));
        Ok(())
    }

    /// `server.setSecureContext(options)` of a program; throws as Node does. A
    /// SecureContext has none of the options, so with one nobody gets in.
    ///
    /// # Safety
    /// `options` is a live JS value.
    pub unsafe fn set_context_value(&self, options: f64) {
        require_object(options, "options");
        // SAFETY: the context is read before the next allocation.
        self.set_context(unsafe {
            ServerOptions::of_context(js_tls_create_secure_context(options))
        })
        .unwrap_or_else(|error| throw_option_error(error));
    }

    /// `server.addContext(name, context)` of a program; throws as Node does.
    ///
    /// # Safety
    /// `name` and `context` are live JS values.
    pub unsafe fn add_context_value(&self, name: f64, context: f64) {
        let name = unsafe { crate::jsvalue_to_owned_string(name) }.unwrap_or_default();
        if name.is_empty() {
            perry_ffi::throw_with_code(
                "\"servername\" is required parameter for Server.addContext",
                "ERR_TLS_REQUIRED_SERVER_NAME",
                perry_ffi::ErrorKind::Error,
            );
        }
        self.add_context(name, unsafe { ServerOptions::read_context(context) })
            .unwrap_or_else(|error| throw_option_error(error));
    }

    fn named_context(&self, name: &str) -> Option<Arc<Context>> {
        let named = self.named.read().unwrap();
        let found = named
            .iter()
            .rev()
            .find(|(it, _)| name_matches(it.as_bytes(), name.as_bytes()));
        found.and_then(|(_, context)| context.clone())
    }

    /// Whom to ask for a certificate belongs to the server, not to a context.
    fn context(&self, options: ServerOptions) -> Result<Context, OptionError> {
        Context::new(&ServerOptions {
            request_cert: self.request_cert,
            accept_unauthorized: self.accept_unauthorized,
            alpn: self.alpn.clone(),
            ticketer: self.ticketer.clone(),
            ..options
        })
    }

    /// The DER certificate a client that sends no name gets.
    pub fn certificate(&self) -> Vec<u8> {
        self.default.read().unwrap().certificate()
    }

    /// What one connection handshakes with. Ask [`Accepted::client`] before
    /// anything is read from it.
    pub fn accept(self: &Arc<Self>) -> (Arc<ServerConfig>, Arc<Accepted>) {
        self.accept_between(None, None)
    }

    /// [`ServerTls::accept`] for a server whose callbacks make a [`Choice`].
    pub fn accept_between(
        self: &Arc<Self>,
        local: Option<SocketAddr>,
        peer: Option<SocketAddr>,
    ) -> (Arc<ServerConfig>, Arc<Accepted>) {
        let default = self.default.read().unwrap().clone();
        let mut config = (*default.config).clone();
        let accepted = Arc::new(Accepted {
            server: self.clone(),
            default,
            selected: OnceLock::new(),
            served: OnceLock::new(),
            requested_name: OnceLock::new(),
            ends: local
                .zip(peer)
                .map(|(local, peer)| choice::ends(local, peer)),
            choice: OnceLock::new(),
        });
        config.cert_resolver = accepted.clone();
        (Arc::new(config), accepted)
    }
}

impl ServerOptions {
    /// The DER certificate that `socket.setKeyCert(context)` changes to; `None`
    /// for a client, where it does nothing. Fails as in Node.
    pub fn key_cert(&self, server_side: bool) -> Result<Option<Vec<u8>>, OptionError> {
        match self.certified_keys()?.1 {
            _ if !server_side => Ok(None),
            Current::Pair(key) => Ok(Some(leaf(&key))),
            Current::OnlyCertificate => Err((
                "ERR_SSL_PASSED_A_NULL_PARAMETER",
                "error:0A0C0102:SSL routines::passed a null parameter".into(),
            )),
            Current::Nothing => Err(("", "SetKeyCert".into())),
        }
    }

    /// As OpenSSL keeps them: a certificate of each type, and the keys that fit.
    /// A key without a certificate of its type is ignored. The second result is
    /// what the last key, or without keys the last certificate, points to.
    fn certified_keys(&self) -> Result<(Vec<Arc<CertifiedKey>>, Current), OptionError> {
        let invalid = |text: &str| ("ERR_SSL_CTX_USE_CERTIFICATE_CHAIN", text.to_owned());
        let mut chains = Vec::new();
        for pem in &self.cert {
            let chain: Vec<_> = rustls_pemfile::certs(&mut pem.as_slice())
                .flatten()
                .collect();
            let Some(leaf) = chain.first() else {
                return Err(invalid("empty certificate chain"));
            };
            let algorithm = permissive::key_algorithm(leaf);
            chains.push((algorithm.ok_or_else(|| invalid("bad certificate"))?, chain));
        }
        let mut current = match chains.is_empty() {
            true => Current::Nothing,
            false => Current::OnlyCertificate,
        };
        let mut keys = Vec::new();
        for pem in &self.key {
            let key = rustls_pemfile::private_key(&mut pem.as_slice());
            let Some(key) = key.ok().flatten() else {
                return Err(("ERR_OSSL_UNSUPPORTED", "Invalid private key".into()));
            };
            // `with_single_cert` would refuse the version 1 certificates that
            // Node serves.
            let key = rustls::crypto::ring::default_provider()
                .key_provider
                .load_private_key(key)
                .map_err(|error| invalid(&error.to_string()))?;
            let algorithm = key.algorithm();
            let Some((_, chain)) = chains.iter().rev().find(|(it, _)| *it == algorithm) else {
                current = Current::Nothing;
                continue;
            };
            let certified = CertifiedKey::new(chain.clone(), key);
            let mismatch = rustls::InconsistentKeys::KeyMismatch;
            if certified.keys_match() == Err(rustls::Error::InconsistentKeys(mismatch)) {
                return Err((
                    "ERR_OSSL_X509_KEY_VALUES_MISMATCH",
                    "error:05800074:x509 certificate routines::key values mismatch".into(),
                ));
            }
            keys.push(Arc::new(certified));
            current = Current::Pair(keys[keys.len() - 1].clone());
        }
        keys.sort_by_key(|it| match it.key.algorithm() {
            SignatureAlgorithm::ECDSA => 0,
            SignatureAlgorithm::RSA => 2,
            _ => 1,
        });
        Ok((keys, current))
    }
}

/// OpenSSL's current certificate, the only one that Node takes of a context
/// which a name selects.
#[derive(Debug)]
enum Current {
    Nothing,
    OnlyCertificate,
    Pair(Arc<CertifiedKey>),
}

impl Context {
    fn new(options: &ServerOptions) -> Result<Self, OptionError> {
        if let Some(name) = options.unsupported.filter(|_| options.request_cert) {
            return Err((
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                format!("Perry does not support the \"{name}\" option of a server with requestCert: it would accept clients that Node refuses"),
            ));
        }
        let versions = tls::protocol_versions(options.version_mask);
        if versions.is_empty() {
            return Err((
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                "Perry serves TLS 1.2 and 1.3, and these options allow neither".into(),
            ));
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let builder = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&versions)
            .map_err(|error| ("ERR_SSL_NO_PROTOCOLS_AVAILABLE", error.to_string()))?;
        let builder = if options.request_cert {
            builder.with_client_cert_verifier(Arc::new(AnyClient {
                mandatory: !options.accept_unauthorized,
            }))
        } else {
            builder.with_no_client_auth()
        };
        // Each connection resolves with its own `Accepted`.
        let mut config = builder.with_cert_resolver(Arc::new(NoCertificate));
        config.alpn_protocols = options.alpn.clone();
        if let Some(ticketer) = &options.ticketer {
            config.ticketer = ticketer.clone();
        }
        let (keys, current) = options.certified_keys()?;
        Ok(Self {
            keys,
            current,
            tls13: versions.contains(&&rustls::version::TLS13),
            clients: options
                .request_cert
                .then(|| Arc::new(NodeVerifier::of_clients(options.ca.as_deref()))),
            config: Arc::new(config),
        })
    }

    /// Node ignores the whole context, its `ca` too, when it has no current
    /// certificate. One without a key fails the handshake.
    fn selected_by_name(mut self) -> Option<Self> {
        self.keys = match &self.current {
            Current::Nothing => return None,
            Current::OnlyCertificate => Vec::new(),
            Current::Pair(key) => vec![key.clone()],
        };
        Some(self)
    }

    fn certificate(&self) -> Vec<u8> {
        self.keys.first().map(|key| leaf(key)).unwrap_or_default()
    }

    /// What Node serves: in TLS 1.2 its ciphers prefer RSA, and in TLS 1.3 its
    /// signatures prefer it least.
    fn key_for(&self, schemes: &[SignatureScheme], tls13: bool) -> Option<Arc<CertifiedKey>> {
        let mut fitting: Vec<_> = self.keys.iter().collect();
        fitting.retain(|it| it.key.choose_scheme(schemes).is_some());
        let rsa = |it: &&&Arc<CertifiedKey>| it.key.algorithm() == SignatureAlgorithm::RSA;
        let preferred = fitting.iter().find(rsa).filter(|_| !tls13);
        preferred.or(fitting.first()).map(|it| (*it).clone())
    }
}

/// One connection: its context, and what it makes of the client.
#[derive(Debug)]
pub struct Accepted {
    server: Arc<ServerTls>,
    default: Arc<Context>,
    selected: OnceLock<Arc<Context>>,
    served: OnceLock<Arc<CertifiedKey>>,
    requested_name: OnceLock<String>,
    ends: Option<choice::Ends>,
    choice: OnceLock<Arc<Choice>>,
}

/// `socket.authorized` and `socket.authorizationError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Client {
    pub authorized: bool,
    pub error: Option<&'static str>,
    /// The server must drop the connection and report `'tlsClientError'`.
    pub refused: bool,
}

impl Accepted {
    /// The verdict on the chain a client sent, leaf first, now or in the
    /// session it resumes.
    pub fn client<T: AsRef<[u8]>>(&self, chain: &[T]) -> Client {
        if !self.server.request_cert {
            return Client {
                authorized: false,
                error: None,
                refused: false,
            };
        }
        let verdict = match self.trust() {
            Some(trust) if !chain.is_empty() => {
                permissive::client_verdict(trust, chain, UnixTime::now())
            }
            _ => Err("UNABLE_TO_GET_ISSUER_CERT"),
        };
        Client {
            authorized: verdict.is_ok(),
            error: verdict.err(),
            refused: verdict.is_err() && !self.server.accept_unauthorized,
        }
    }

    /// What judged the client; `None` when the server asked for no certificate.
    pub(crate) fn trust(&self) -> Option<&NodeVerifier> {
        self.selected.get().and_then(|it| it.clients.as_deref())
    }

    /// What `getPeerCertificate(true)` looks for the issuers of `chain` in.
    pub fn issuers(&self, chain: &[Vec<u8>]) -> PeerIssuers {
        PeerIssuers::of(chain, self.trust())
    }

    /// The certificate this connection was served, as DER.
    pub fn certificate(&self) -> Vec<u8> {
        self.served.get().map(|key| leaf(key)).unwrap_or_default()
    }

    /// The SNI host name the client asked for.
    pub fn requested_name(&self) -> Option<&str> {
        self.requested_name.get().map(String::as_str)
    }

    /// The name that a client of this process gave, which can be one that TLS
    /// does not send, or else the one it sent.
    pub fn servername(&self) -> Option<&str> {
        let chosen = self.choice.get().map(|choice| choice.servername());
        chosen.or_else(|| self.requested_name())
    }
}

/// rustls resolves on every ClientHello, a resuming one included.
impl ResolvesServerCert for Accepted {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let named = hello.server_name().and_then(|name| {
            let _ = self.requested_name.set(name.to_owned());
            self.server.named_context(name)
        });
        let ends = self.ends.as_ref();
        if let Some(choice) = ends.and_then(|ends| Choice::claim(&self.server, ends)) {
            let _ = self.choice.set(choice);
        }
        let chosen = match self.choice.get() {
            Some(choice) => choice.context().ok()?,
            None => None,
        };
        let context = chosen.or(named).unwrap_or_else(|| self.default.clone());
        // The versions are those of the default context. rustls does not say
        // which one it chose, but OpenSSL lists TLS 1.3 ciphers only with 1.3.
        let offered = |it: &CipherSuite| u16::from(*it) >> 8 == 0x13;
        let tls13 = self.default.tls13 && hello.cipher_suites().iter().any(offered);
        let context = self.selected.get_or_init(|| context);
        let key = context.key_for(hello.signature_schemes(), tls13)?;
        Some(self.served.get_or_init(|| key).clone())
    }
}

/// Whether an `addContext` name covers `name`: a `*` anywhere stands for any
/// characters but a dot, or for none. The name is the client's, so the time is
/// bounded by the product of the lengths.
fn name_matches(pattern: &[u8], name: &[u8]) -> bool {
    let (mut at, mut read) = (0, 0);
    // Behind the last `*`: where the pattern goes on, and the end of what it took.
    let mut star = None;
    while read < name.len() {
        match (pattern.get(at), star) {
            (Some(b'*'), _) => {
                at += 1;
                star = Some((at, read));
            }
            (Some(expected), _) if expected.eq_ignore_ascii_case(&name[read]) => {
                at += 1;
                read += 1;
            }
            (_, Some((rest, taken))) if name[taken] != b'.' => {
                at = rest;
                read = taken + 1;
                star = Some((rest, read));
            }
            _ => return false,
        }
    }
    pattern[at..].iter().all(|it| *it == b'*')
}

fn leaf(key: &CertifiedKey) -> Vec<u8> {
    key.cert.first().map(|der| der.to_vec()).unwrap_or_default()
}

#[derive(Debug)]
struct NoCertificate;

impl ResolvesServerCert for NoCertificate {
    fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        None
    }
}

/// Asks for a certificate and takes any whose key the client holds;
/// [`Accepted::client`] judges it.
#[derive(Debug)]
struct AnyClient {
    mandatory: bool,
}

impl ClientCertVerifier for AnyClient {
    fn client_auth_mandatory(&self) -> bool {
        self.mandatory
    }

    /// None, which stands for any: the context that knows them is not selected
    /// when rustls asks.
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        permissive::verify_possession(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        permissive::verify_possession(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        permissive::offered_schemes()
    }
}

#[cfg(test)]
#[path = "server_tls_tests.rs"]
mod tests;
