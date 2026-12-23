//! The TLS side of `tls.createServer`, `https.createServer` and
//! `http2.createSecureServer`: which options they honour, and what the
//! certificate of a client is worth.
//!
//! As in Node, any certificate completes the handshake and is judged after it,
//! against the context its SNI selected. So the answer is the same for a
//! resumed session, which sends no certificate: it is judged again, never
//! remembered.

use std::sync::{Arc, OnceLock, RwLock};

use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{ClientHello, ProducesTickets, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{DigitallySignedStruct, ServerConfig, SignatureScheme};

use crate::tls::{self, permissive, NodeVerifier};

/// An option that cannot be used: Node's `err.code` and a text.
pub type OptionError = (&'static str, String);

/// The options that decide a handshake.
#[derive(Clone, Default)]
pub struct ServerOptions {
    pub key: Vec<u8>,
    pub cert: Vec<u8>,
    /// PEM texts; `None` trusts the default roots.
    pub ca: Option<Vec<Vec<u8>>>,
    /// Bit 0 is TLS 1.2 and bit 1 TLS 1.3; none set allows both.
    pub version_mask: i32,
    pub request_cert: bool,
    /// `rejectUnauthorized: false`.
    pub accept_unauthorized: bool,
    /// The first option given that would restrict clients and is not supported.
    pub unsupported: Option<&'static str>,
    pub alpn: Vec<Vec<u8>>,
    pub ticketer: Option<Arc<dyn ProducesTickets>>,
}

impl ServerOptions {
    /// Reads all but `alpn` and `ticketer`. Throws what Node throws for an
    /// option of a wrong type.
    ///
    /// # Safety
    /// `options` is a live, rooted JS value.
    pub unsafe fn read(options: f64) -> Self {
        unsafe extern "C" {
            fn js_tls_create_secure_context(options: f64) -> f64;
            fn js_tls_effective_version_mask(options: f64) -> i32;
        }
        if !perry_ffi::JsValue::from_bits(options.to_bits()).is_pointer() {
            return Self::default();
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(options);
        // An ordinary read, so that an inherited option or a getter counts.
        let field = |name| unsafe { perry_ffi::runtime_get(options.get(), name) };
        let is = |name, constant: perry_ffi::JsValue| field(name).to_bits() == constant.bits();
        // SAFETY: every value read is used before the next allocation.
        unsafe {
            js_tls_create_secure_context(options.get());
            let first = |name| tls::material_list(field(name)).and_then(|it| it.into_iter().next());
            let given = |name| !tls::is_empty_material(field(name));
            Self {
                key: first(b"key").unwrap_or_default(),
                cert: first(b"cert").unwrap_or_default(),
                ca: tls::trusted_ca(Some(field(b"ca"))),
                version_mask: js_tls_effective_version_mask(options.get()),
                request_cert: is(b"requestCert", perry_ffi::JsValue::TRUE),
                accept_unauthorized: is(b"rejectUnauthorized", perry_ffi::JsValue::FALSE),
                unsupported: match (given(b"crl"), given(b"SNICallback")) {
                    (true, _) => Some("crl"),
                    (_, true) => Some("SNICallback"),
                    _ => None,
                },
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
    key: Option<Arc<CertifiedKey>>,
    /// Set when the server asks clients for a certificate.
    clients: Option<Arc<NodeVerifier>>,
    config: Arc<ServerConfig>,
}

/// The configuration of one server, shared by its connections.
#[derive(Debug)]
pub struct ServerTls {
    default: RwLock<Arc<Context>>,
    /// `addContext`, oldest first.
    named: RwLock<Vec<(String, Arc<Context>)>>,
    request_cert: bool,
    accept_unauthorized: bool,
    alpn: Vec<Vec<u8>>,
    ticketer: Option<Arc<dyn ProducesTickets>>,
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
        }))
    }

    /// `server.setSecureContext(options)`, for the connections after it.
    pub fn set_context(&self, options: ServerOptions) -> Result<(), OptionError> {
        let context = self.context(options)?;
        *self.default.write().unwrap() = Arc::new(context);
        Ok(())
    }

    /// `server.addContext(name, options)`; the last one that matches wins.
    pub fn add_context(&self, name: String, options: ServerOptions) -> Result<(), OptionError> {
        let context = Arc::new(self.context(options)?);
        self.named.write().unwrap().push((name, context));
        Ok(())
    }

    /// `server.setSecureContext(options)` of a program; throws as Node does.
    ///
    /// # Safety
    /// `options` is a live JS value.
    pub unsafe fn set_context_value(&self, options: f64) {
        require_object(options, "options");
        self.set_context(unsafe { ServerOptions::read(options) })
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
        require_object(context, "context");
        self.add_context(name, unsafe { ServerOptions::read(context) })
            .unwrap_or_else(|error| throw_option_error(error));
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
        let default = self.default.read().unwrap().clone();
        let mut config = (*default.config).clone();
        let accepted = Arc::new(Accepted {
            server: self.clone(),
            default,
            selected: OnceLock::new(),
            requested_name: OnceLock::new(),
        });
        config.cert_resolver = accepted.clone();
        (Arc::new(config), accepted)
    }
}

impl ServerOptions {
    fn certified_key(&self) -> Result<Option<Arc<CertifiedKey>>, OptionError> {
        if self.key.is_empty() || self.cert.is_empty() {
            return Ok(None);
        }
        let key = rustls_pemfile::private_key(&mut self.key.as_slice());
        let Some(key) = key.ok().flatten() else {
            return Err(("ERR_OSSL_UNSUPPORTED", "Invalid private key".into()));
        };
        let invalid = |text: String| ("ERR_SSL_CTX_USE_CERTIFICATE_CHAIN", text);
        let chain: Vec<_> = rustls_pemfile::certs(&mut self.cert.as_slice())
            .flatten()
            .collect();
        if chain.is_empty() {
            return Err(invalid("empty certificate chain".into()));
        }
        // `with_single_cert` would refuse the version 1 certificates that Node
        // serves.
        let key = rustls::crypto::ring::default_provider()
            .key_provider
            .load_private_key(key)
            .map_err(|error| invalid(error.to_string()))?;
        let certified = CertifiedKey::new(chain, key);
        let mismatch = rustls::InconsistentKeys::KeyMismatch;
        if certified.keys_match() == Err(rustls::Error::InconsistentKeys(mismatch)) {
            return Err((
                "ERR_OSSL_X509_KEY_VALUES_MISMATCH",
                "error:05800074:x509 certificate routines::key values mismatch".into(),
            ));
        }
        Ok(Some(Arc::new(certified)))
    }
}

impl Context {
    fn new(options: &ServerOptions) -> Result<Self, OptionError> {
        if let Some(name) = options.unsupported.filter(|_| options.request_cert) {
            return Err((
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                format!("Perry does not support the \"{name}\" option of a server with requestCert: it would accept clients that Node refuses"),
            ));
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let builder = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&tls::protocol_versions(options.version_mask))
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
        Ok(Self {
            key: options.certified_key()?,
            clients: options
                .request_cert
                .then(|| Arc::new(NodeVerifier::of_clients(options.ca.as_deref()))),
            config: Arc::new(config),
        })
    }

    fn certificate(&self) -> Vec<u8> {
        let leaf = self.key.as_ref().and_then(|key| key.cert.first());
        leaf.map(|der| der.to_vec()).unwrap_or_default()
    }
}

/// One connection: its context, and what it makes of the client.
#[derive(Debug)]
pub struct Accepted {
    server: Arc<ServerTls>,
    default: Arc<Context>,
    selected: OnceLock<Arc<Context>>,
    requested_name: OnceLock<String>,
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
        let trust = self.selected.get().and_then(|it| it.clients.as_deref());
        let verdict = match trust {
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

    /// The certificate this connection was served, as DER.
    pub fn certificate(&self) -> Vec<u8> {
        self.selected
            .get()
            .map_or_else(Vec::new, |it| it.certificate())
    }

    /// The SNI host name the client asked for.
    pub fn requested_name(&self) -> Option<&str> {
        self.requested_name.get().map(String::as_str)
    }
}

/// rustls resolves on every ClientHello, a resuming one included.
impl ResolvesServerCert for Accepted {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let named = hello.server_name().and_then(|name| {
            let _ = self.requested_name.set(name.to_owned());
            let named = self.server.named.read().unwrap();
            let found = named.iter().rev().find(|(it, _)| name_matches(it, name));
            found.map(|(_, context)| context.clone())
        });
        let context = named.unwrap_or_else(|| self.default.clone());
        self.selected.get_or_init(|| context).key.clone()
    }
}

fn name_matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.trim_end_matches('.').to_ascii_lowercase();
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    match pattern.strip_prefix("*.") {
        Some(domain) => name.split_once('.').is_some_and(|(_, rest)| rest == domain),
        None => pattern == name,
    }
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
