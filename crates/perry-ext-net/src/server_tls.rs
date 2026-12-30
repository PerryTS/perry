//! The TLS side of `tls.createServer`, `https.createServer` and
//! `http2.createSecureServer`: which options they honour, and what the
//! certificate of a client is worth.
//!
//! As in Node, any certificate completes the handshake and is judged after it,
//! against the context its SNI selected. So the answer is the same for a
//! resumed session, which sends no certificate: it is judged again, never
//! remembered. When `SNICallback` answers a context with another `ca` than
//! before, the session is not resumed and the client proves itself again.

use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use rustls::pki_types::{CertificateDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use rustls::{
    CipherSuite, DigitallySignedStruct, ServerConfig, SignatureAlgorithm, SignatureScheme,
};

use crate::tls::identity::{Current, Identity, certified_keys, from_hex};
use crate::tls::{self, Algorithms, NodeVerifier, PeerIssuers, permissive};
use tickets::Tickets;

mod asking;
mod tickets;
pub use asking::{Asked, Asking, Question, Selected, ask_name, ask_protocol, name_answer};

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
    /// PEM texts of a `pfx`, trusted as well.
    pub issuers: Vec<Vec<u8>>,
    /// Bit 0 is TLS 1.2 and bit 1 TLS 1.3; zero allows both, `TLS_VERSIONS_NONE` neither.
    pub version_mask: i32,
    pub request_cert: bool,
    /// `rejectUnauthorized: false`.
    pub accept_unauthorized: bool,
    /// The first option given that would restrict clients and is not supported.
    pub unsupported: Option<&'static str>,
    pub alpn: Vec<Vec<u8>>,
    /// The program has an `SNICallback`, asked about the name of every client.
    pub asks_name: bool,
    /// It has an `ALPNCallback`, which chooses instead of `alpn`.
    pub asks_protocol: bool,
    pub algorithms: Algorithms,
    /// `honorCipherOrder: false`.
    pub client_cipher_order: bool,
    /// `SSL_OP_NO_TICKET`: as in Node, no session is resumed.
    pub no_tickets: bool,
    /// `None` makes random ones.
    pub ticket_keys: Option<[u8; 48]>,
    /// Seconds, never zero; `None` is OpenSSL's five minutes.
    pub session_timeout: Option<u32>,
    /// Milliseconds; `None` is Node's 120 seconds.
    pub handshake_timeout: Option<f64>,
}

/// `options.handshakeTimeout`; throws what Node throws for one of a wrong type.
fn handshake_timeout(value: f64) -> Option<f64> {
    // SAFETY: it takes any live JS value.
    if !unsafe { is_truthy(value) } {
        return None;
    }
    if !perry_ffi::JsValue::from_bits(value.to_bits()).is_number() {
        throw_received(
            "The \"options.handshakeTimeout\" property must be of type number.",
            value,
        );
    }
    Some(value)
}

/// Throws Node's error for the live `value` of a wrong type.
pub(crate) fn throw_received(expected: &str, value: f64) -> ! {
    unsafe extern "C" {
        fn js_runtime_describe_received(value: f64) -> f64;
    }
    // SAFETY: the text is copied before the next allocation.
    let received = unsafe { crate::jsvalue_to_owned_string(js_runtime_describe_received(value)) };
    perry_ffi::throw_with_code(
        &format!("{expected} Received {}", received.unwrap_or_default()),
        "ERR_INVALID_ARG_TYPE",
        perry_ffi::ErrorKind::TypeError,
    )
}

/// Whether the program gave an `options.SNICallback`; throws what Node throws
/// for one that is no function.
///
/// # Safety
/// `value` is a live JS value.
unsafe fn asks_name(value: f64) -> bool {
    // SAFETY: the caller's contract; the callee reads the value only.
    unsafe {
        if !is_truthy(value) {
            return false;
        }
        // A class is a function as well.
        if js_value_typeof_tag(value) != 5 {
            throw_received(
                "The \"options.SNICallback\" property must be of type function.",
                value,
            );
        }
    }
    true
}

/// Whether an `ALPNCallback` counts.
///
/// # Safety
/// `value` is a live JS value.
pub unsafe fn is_function(value: f64) -> bool {
    // SAFETY: the caller's contract.
    unsafe { js_value_typeof_tag(value) == 5 }
}

/// # Safety
/// `value` is a live JS value.
unsafe fn is_truthy(value: f64) -> bool {
    unsafe extern "C" {
        fn js_is_truthy(value: f64) -> i32;
    }
    // SAFETY: the caller's contract.
    unsafe { js_is_truthy(value) != 0 }
}

/// `SSL_OP_NO_TICKET` and `SSL_OP_CIPHER_SERVER_PREFERENCE` of OpenSSL.
const NO_TICKET: i64 = 1 << 14;
const CIPHER_SERVER_PREFERENCE: i64 = 1 << 22;

/// Whether `honorCipherOrder` leaves the choice of a cipher to the client.
unsafe fn client_cipher_order(option: f64) -> bool {
    let given = option.to_bits() != perry_ffi::JsValue::UNDEFINED.bits();
    given && !unsafe { is_truthy(option) }
}

unsafe extern "C" {
    fn js_value_typeof_tag(value: f64) -> u32;
    fn js_is_symbol(value: f64) -> i32;
    fn js_object_spread_fresh(prefix: f64, source: f64, tail: u32) -> f64;
    fn js_tls_create_secure_context(options: f64) -> f64;
    fn js_tls_is_secure_context(value: f64) -> bool;
    fn js_tls_secure_context_fields(value: f64) -> f64;
    fn js_tls_native_context(value: f64) -> f64;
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
    /// Reads all but `alpn`, each option once. Throws what Node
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
        if !unsafe { tls::is_empty_material(field(b"pskCallback")) } {
            throw_option_error((
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                "Perry does not support the \"pskCallback\" option of a TLS server".into(),
            ));
        }
        Self {
            request_cert: is(b"requestCert", perry_ffi::JsValue::TRUE),
            accept_unauthorized: is(b"rejectUnauthorized", perry_ffi::JsValue::FALSE),
            // SAFETY: it is read before the next allocation.
            asks_name: unsafe { asks_name(field(b"SNICallback")) },
            asks_protocol: unsafe { is_function(field(b"ALPNCallback")) },
            handshake_timeout: handshake_timeout(field(b"handshakeTimeout")),
            client_cipher_order: unsafe { client_cipher_order(field(b"honorCipherOrder")) }
                && context.client_cipher_order,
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
            let Identity { key, cert, issuers } =
                Identity::read(context.get()).unwrap_or_else(|error| throw_option_error(error));
            let number = |name| {
                let value = perry_ffi::JsValue::from_bits(field(name).to_bits());
                value.is_number().then(|| value.to_number())
            };
            let secure_options = number(b"secureOptions").unwrap_or(0.0) as i64;
            let ticket_keys = crate::jsvalue_to_owned_string(field(b"ticketKeys"));
            Self {
                key,
                cert,
                issuers,
                algorithms: Algorithms::read(context.get()),
                client_cipher_order: secure_options & CIPHER_SERVER_PREFERENCE == 0,
                no_tickets: secure_options & NO_TICKET != 0,
                ticket_keys: ticket_keys.and_then(|keys| from_hex(keys.as_bytes()).try_into().ok()),
                session_timeout: number(b"sessionTimeout")
                    .map(|seconds| seconds as u32)
                    .filter(|seconds| *seconds > 0),
                ca: tls::trusted_ca(Some(field(b"ca"))),
                version_mask: tls::context_versions(context.get(), "_client_method"),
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
    /// Those of the server's own context count for every client, as in OpenSSL.
    algorithms: Algorithms,
    /// As with `algorithms`, a context that a name selects changes nothing.
    tickets: Arc<Tickets>,
    /// Whom `clients` trusts, the same for contexts with the same `ca`.
    trusts: [u8; 32],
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
    asks_name: bool,
    /// What `SNICallback` answered so far, by the number of the context.
    selected: Mutex<Vec<(u64, Selected)>>,
    asks_protocol: bool,
    /// The last `ticketKeys` and `sessionTimeout` given as options, which
    /// `setSecureContext` keeps; `setTicketKeys` does not count.
    ticket_options: Mutex<(Option<[u8; 48]>, Option<u32>)>,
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
            asks_name: options.asks_name,
            selected: Mutex::default(),
            asks_protocol: options.asks_protocol,
            ticket_options: Mutex::new((options.ticket_keys, options.session_timeout)),
            // One of zero or less is none; the cap is that of a Node timer.
            handshake_timeout: Some(options.handshake_timeout.unwrap_or(120_000.0))
                .filter(|ms| *ms > 0.0)
                .map(|ms| Duration::from_millis(ms.clamp(1.0, f64::from(i32::MAX)) as u64)),
        }))
    }

    /// Whether an `ALPNCallback` chooses the protocol of every client.
    pub fn asks_protocol(&self) -> bool {
        self.asks_protocol
    }

    /// How long a client may take to complete the handshake.
    pub fn handshake_timeout(&self) -> Option<Duration> {
        self.handshake_timeout
    }

    /// `server.setSecureContext(options)`, for the connections after it.
    /// Without `ticketKeys`, now or in an earlier call, it makes new random ones,
    /// so no session of the old context is resumed.
    pub fn set_context(&self, mut options: ServerOptions) -> Result<(), OptionError> {
        let mut kept = self.ticket_options.lock().unwrap();
        options.ticket_keys = options.ticket_keys.or(kept.0);
        options.session_timeout = options.session_timeout.or(kept.1);
        let given = (options.ticket_keys, options.session_timeout);
        let context = self.context(options)?;
        *kept = given;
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
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(options);
        let context = unsafe {
            let order = perry_ffi::runtime_get(options.get(), b"honorCipherOrder");
            let client_order = client_cipher_order(order);
            let context = ServerOptions::of_context(js_tls_create_secure_context(options.get()));
            ServerOptions {
                client_cipher_order: client_order && context.client_cipher_order,
                ..context
            }
        };
        self.set_context(context)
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
        let options = ServerOptions {
            request_cert: self.request_cert,
            accept_unauthorized: self.accept_unauthorized,
            alpn: self.alpn.clone(),
            ..options
        };
        Context::new(&options)
    }

    fn tickets(&self) -> Arc<Tickets> {
        self.default.read().unwrap().tickets.clone()
    }

    /// The DER certificate a client that sends no name gets.
    pub fn certificate(&self) -> Vec<u8> {
        self.default.read().unwrap().certificate()
    }

    /// What one connection handshakes with. Ask [`Accepted::client`] before
    /// anything is read from it.
    pub fn accept(self: &Arc<Self>) -> (Arc<ServerConfig>, Arc<Accepted>) {
        let accepted = self.accepted();
        (accepted.config(), accepted)
    }

    /// A connection whose callbacks have to answer before [`Accepted::config`].
    pub fn accepted(self: &Arc<Self>) -> Arc<Accepted> {
        Arc::new(Accepted {
            server: self.clone(),
            default: self.default.read().unwrap().clone(),
            selected: OnceLock::new(),
            served: OnceLock::new(),
            requested_name: OnceLock::new(),
            tls13: OnceLock::new(),
            answer: OnceLock::new(),
            protocol: OnceLock::new(),
            key_cert: Mutex::default(),
        })
    }
}

impl ServerOptions {
    /// The DER certificate that `socket.setKeyCert(context)` changes to; `None`
    /// for a client, where it does nothing. Fails as in Node.
    pub fn key_cert(&self, server_side: bool) -> Result<Option<Vec<u8>>, OptionError> {
        match certified_keys(&self.cert, &self.key)?.1 {
            _ if !server_side => Ok(None),
            Current::Pair(key) => Ok(Some(leaf(&key))),
            Current::OnlyCertificate => Err((
                "ERR_SSL_PASSED_A_NULL_PARAMETER",
                "error:0A0C0102:SSL routines::passed a null parameter".into(),
            )),
            Current::Nothing => Err(("", "SetKeyCert".into())),
        }
    }
}

impl Context {
    fn new(options: &ServerOptions) -> Result<Self, OptionError> {
        if let Some(name) = options.unsupported.filter(|_| options.request_cert) {
            return Err((
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                format!(
                    "Perry does not support the \"{name}\" option of a server with requestCert: it would accept clients that Node refuses"
                ),
            ));
        }
        let versions = tls::protocol_versions(options.version_mask);
        if versions.is_empty() {
            return Err((
                "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
                "Perry serves TLS 1.2 and 1.3, and these options allow neither".into(),
            ));
        }
        let algorithms = options.algorithms.clone().of_server();
        let provider = Arc::new(algorithms.provider(&versions));
        let builder = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&versions)
            .map_err(|error| ("ERR_SSL_NO_PROTOCOLS_AVAILABLE", error.to_string()))?;
        let builder = if options.request_cert {
            builder.with_client_cert_verifier(Arc::new(AnyClient {
                mandatory: !options.accept_unauthorized,
                algorithms: algorithms.clone(),
            }))
        } else {
            builder.with_no_client_auth()
        };
        // Each connection resolves with its own `Accepted`.
        let mut config = builder.with_cert_resolver(Arc::new(NoCertificate));
        config.alpn_protocols = options.alpn.clone();
        config.ignore_client_order = !options.client_cipher_order;
        // The storage of rustls knows no `sessionTimeout`. Node has none either:
        // a TLS 1.2 client without tickets resumes nothing.
        config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
        let tickets = Tickets::new(options.ticket_keys, options.session_timeout.unwrap_or(300))
            .map_err(|error| ("ERR_CRYPTO_OPERATION_FAILED", error.to_string()))?;
        let tickets = Arc::new(tickets);
        if !options.no_tickets {
            config.ticketer = tickets.clone();
        }
        let (keys, current) = certified_keys(&options.cert, &options.key)?;
        Ok(Self {
            keys,
            current,
            tls13: versions.contains(&&rustls::version::TLS13),
            algorithms,
            tickets,
            trusts: tickets::digest_of(options.ca.as_deref(), &options.issuers),
            clients: options.request_cert.then(|| {
                let (built_in, ca) = tls::trust(options.ca.as_deref(), &options.issuers);
                Arc::new(NodeVerifier::of_clients(built_in, &ca))
            }),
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
    /// Whether the hello that was read ahead offers TLS 1.3.
    tls13: OnceLock<bool>,
    /// That of `SNICallback`, which also decides when it chose no context.
    answer: OnceLock<Option<Arc<Context>>>,
    /// That of `ALPNCallback`, empty for none.
    protocol: OnceLock<Vec<u8>>,
    /// The last `setKeyCert` of a callback.
    key_cert: Mutex<Option<Arc<Context>>>,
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
}

/// rustls resolves on every ClientHello, a resuming one included.
impl ResolvesServerCert for Accepted {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let mut named = None;
        if let Some(name) = hello.server_name() {
            let _ = self.requested_name.set(name.to_owned());
            named = match self.answer.get() {
                Some(answer) => answer.clone(),
                // `SNICallback` has to be asked first.
                None if self.server.asks_name => return None,
                None => self.server.named_context(name),
            };
        }
        // Nor does a protocol count that `ALPNCallback` did not choose.
        if self.server.asks_protocol && hello.alpn().is_some() && self.protocol.get().is_none() {
            return None;
        }
        let by_name = named.is_some();
        let context = named.unwrap_or_else(|| self.default.clone());
        // The versions are those of the default context.
        let offered = || self.default.tls13 && offers_tls13(&hello);
        let tls13 = self.tls13.get().copied().unwrap_or_else(offered);
        let context = self.selected.get_or_init(|| context);
        let algorithms = &self.default.algorithms;
        let schemes = algorithms.allowed(hello.signature_schemes().to_vec());
        // In TLS 1.3 the context of the name is chosen after the `setKeyCert`
        // of `ALPNCallback`, and in TLS 1.2 before it.
        let key_cert = self.key_cert.lock().unwrap().clone();
        let serving = key_cert.filter(|_| !(tls13 && by_name));
        let key = serving
            .as_ref()
            .unwrap_or(context)
            .key_for(&schemes, tls13)?;
        Some(algorithms.limit_key(self.served.get_or_init(|| key).clone()))
    }
}

/// rustls does not say which version it chose, but OpenSSL lists TLS 1.3 ciphers
/// only with 1.3.
fn offers_tls13(hello: &ClientHello<'_>) -> bool {
    let tls13 = |it: &CipherSuite| u16::from(*it) >> 8 == 0x13;
    hello.cipher_suites().iter().any(tls13)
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
    algorithms: Algorithms,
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
        self.algorithms.check(dss)?;
        permissive::verify_possession(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.algorithms.check(dss)?;
        permissive::verify_possession(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.allowed(permissive::offered_schemes())
    }
}

#[cfg(test)]
#[path = "server_tls_tests.rs"]
mod tests;
