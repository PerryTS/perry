//! Client-side TLS options for `https.request` / `https.get` (#4906).
//!
//! Node's https client accepts a family of TLS options on the request
//! (or agent) options object. Before this module the perry-ext-http
//! client always used the default verifier, so connecting to a
//! server that presents a self-signed / test-CA certificate failed the
//! handshake outright (`received fatal alert: UnknownCA`). Node's own
//! https tests stand up servers with the `test/fixtures/keys` test
//! certs and connect with one of:
//!
//! - `rejectUnauthorized: false` — don't fail the handshake on an
//!   untrusted cert (also driven by `NODE_TLS_REJECT_UNAUTHORIZED=0`).
//! - `ca: pem | Buffer | (pem|Buffer)[]` — trust the supplied CA(s).
//! - `checkServerIdentity: fn` — override hostname verification.
//!
//! This module parses those options off the request's options object and
//! folds them into the rustls `ClientConfig` the client transport's TLS
//! session runs (`client_turnloop::tls`).
//!
//! ## Honored faithfully
//!
//! `rejectUnauthorized: false` / `NODE_TLS_REJECT_UNAUTHORIZED=0` accept any
//! certificate chain (signatures still verified); explicit `ca` entries replace
//! the public root set, matching Node/OpenSSL's trust-store semantics.
//!
//! ## Compatibility layer
//!
//! - `checkServerIdentity` is a JS callback that can't run inside the
//!   rustls handshake. We disable the backend hostname check, and the socket
//!   invokes the callback once the handshake is done and the chain verified,
//!   before anything of the request leaves.
//! - The certificate rules where Node and webpki differ live in
//!   `perry_ext_net::NodeVerifier`, which `tls.connect` shares.

use perry_ext_net::{ClientContext, NodeVerifier};
use perry_ffi::JsValue;
use rustls::client::danger::ServerCertVerifier;

static INTERNAL_HTTPS_SERVERS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<u16, InternalHttpsServer>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

#[derive(Clone)]
struct InternalHttpsServer {
    forward_token: String,
    certificate_cn: Option<String>,
}

fn new_internal_forward_token() -> String {
    use ring::rand::{SecureRandom, SystemRandom};

    let mut bytes = [0u8; 32];
    if SystemRandom::new().fill(&mut bytes).is_err() {
        return String::new();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn register_internal_https_server(port: u16, certificate_cn: Option<String>) {
    let token = new_internal_forward_token();
    if !token.is_empty() {
        INTERNAL_HTTPS_SERVERS.lock().unwrap().insert(
            port,
            InternalHttpsServer {
                forward_token: token,
                certificate_cn,
            },
        );
    }
}

pub(crate) fn unregister_internal_https_server(port: u16) {
    INTERNAL_HTTPS_SERVERS.lock().unwrap().remove(&port);
}

fn internal_https_server_for_url(url: &str) -> Option<InternalHttpsServer> {
    let url = url::Url::parse(url).ok()?;
    let host = url.host_str()?;
    let is_loopback = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback());
    if !is_loopback {
        return None;
    }
    INTERNAL_HTTPS_SERVERS
        .lock()
        .unwrap()
        .get(&url.port_or_known_default()?)
        .cloned()
}

pub(crate) fn internal_https_token_for_url(url: &str) -> Option<String> {
    internal_https_server_for_url(url).map(|server| server.forward_token)
}

pub(crate) fn internal_https_peer_certificate_cn_for_url(url: &str) -> Option<String> {
    internal_https_server_for_url(url).and_then(|server| server.certificate_cn)
}

/// Parsed client-side TLS options. `Default` is "no TLS customization",
/// in which case the caller keeps using the pooled default client.
#[derive(Clone, Default, Debug, Eq, Hash, PartialEq)]
pub(crate) struct TlsOptions {
    /// `options.rejectUnauthorized`. `None` = no such option, so that
    /// `NODE_TLS_REJECT_UNAUTHORIZED` decides.
    pub(crate) reject_unauthorized: Option<bool>,
    /// What the secure context decides. A request that names a version, a
    /// certificate or a context connects through `tls.connect`, unless a proxy
    /// is in between.
    pub(crate) context: ClientContext,
    /// Raw, GC-rooted `options.checkServerIdentity` closure pointer. Zero
    /// means the option was not supplied.
    pub(crate) check_server_identity_callback: i64,
    /// True when the callback came from Agent constructor defaults: a pooled
    /// connection or a resumed session it accepted needs no new verdict. An
    /// explicit per-request callback runs for every request.
    pub(crate) check_server_identity_from_agent: bool,
    /// Explicit TLS identity from `options.servername`: sent as SNI and used
    /// for the hostname decision, which the Node compatibility layer makes
    /// after certificate-chain validation.
    pub(crate) servername: Option<String>,
    /// Remaining HTTPS Agent identity fields. Some are OpenSSL-only and are
    /// not independently configurable through rustls, but they still
    /// have to partition the TLS session cache exactly like Node's Agent.
    pub(crate) session_identity: Vec<(String, String)>,
    /// `options.ALPNProtocols`, in preference order. An Agent's empty list
    /// replaces the request's.
    pub(crate) alpn_protocols: Option<Vec<Vec<u8>>>,
}

impl TlsOptions {
    /// Whether these options require a dedicated TLS config instead of the
    /// shared default. `NODE_TLS_REJECT_UNAUTHORIZED=0` alone counts (it
    /// disables verification process-wide).
    pub(crate) fn needs_custom_client(&self) -> bool {
        let environment = perry_ffi::node_tls_client_environment();
        self.accept_invalid_certs()
            || self.check_server_identity_callback != 0
            || self.servername.is_some()
            || self.context.ca.is_some()
            || self.alpn_protocols.is_some()
            || self.context.allow_partial_trust_chain == Some(true)
            || !self.context.identity.cert.is_empty()
            || self.context.algorithms != Default::default()
            || !matches!(self.context.version_mask, 0 | 0b11)
            || !environment.ca_pems().is_empty()
    }

    /// Resolve whether the cert chain should be accepted without
    /// verification. `rejectUnauthorized` decides, and without the option
    /// `NODE_TLS_REJECT_UNAUTHORIZED=0`. A `checkServerIdentity` callback
    /// replaces only hostname verification; the certificate chain must still
    /// validate.
    pub(crate) fn accept_invalid_certs(&self) -> bool {
        self.reject_unauthorized.map_or_else(
            || perry_ffi::node_tls_client_environment().accepts_invalid_certificates(),
            |reject| !reject,
        )
    }

    /// The rustls client config these options describe.
    ///
    /// One verifier stack covers every combination:
    /// an explicit `ca` replaces the public roots and environment CAs
    /// (`NODE_EXTRA_CA_CERTS`) extend them; `servername` selects the name the
    /// chain is verified against; a `checkServerIdentity` callback (run by the
    /// socket after the handshake) replaces only the hostname decision;
    /// `rejectUnauthorized: false` accepts any chain. Without any of them this is webpki's
    /// public roots with hostname verification — plus the Node Common-Name
    /// fallback for certificates that carry no Subject Alternative Name.
    ///
    /// `verifier` is this request's [`Self::node_verifier`].
    pub(crate) fn client_config(
        &self,
        verifier: std::sync::Arc<NodeVerifier>,
    ) -> Result<rustls::ClientConfig, String> {
        let verifier: std::sync::Arc<dyn ServerCertVerifier> = if self.accept_invalid_certs() {
            std::sync::Arc::new(perry_ext_net::AcceptAnyChain)
        } else {
            verifier
        };
        let mut config = self.context.config(verifier)?;
        config.alpn_protocols = self.alpn_protocols.clone().unwrap_or_default();
        Ok(config)
    }

    /// The verifier a rejecting request with these options runs.
    pub(crate) fn node_verifier(&self) -> NodeVerifier {
        let skip_hostname = self.check_server_identity_callback != 0;
        let issuers = &self.context.identity.issuers;
        if let Some(ca) = &self.context.ca {
            let ca = [&ca[..], issuers].concat();
            return NodeVerifier::new(rustls::RootCertStore::empty().into(), &ca, skip_hostname)
                .allow_partial_chain(self.context.allow_partial_trust_chain == Some(true));
        }
        let public = webpki_roots::TLS_SERVER_ROOTS.iter().cloned();
        let environment = perry_ffi::node_tls_client_environment();
        NodeVerifier::new(
            std::sync::Arc::new(public.collect()),
            &[environment.ca_pems(), issuers].concat(),
            skip_hostname,
        )
        .allow_partial_chain(self.context.allow_partial_trust_chain == Some(true))
    }
}

/// `options.rejectUnauthorized`; `undefined` counts too. Node copies the
/// options, so only an own enumerable property is one.
pub(crate) unsafe fn reject_unauthorized(options: f64) -> Option<bool> {
    unsafe extern "C" {
        fn js_object_property_is_enumerable(object: f64, key: f64) -> f64;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    if !perry_ffi::JsValue::from_bits(options.get().to_bits()).is_pointer() {
        return None;
    }
    let field = "rejectUnauthorized";
    let name = perry_ffi::alloc_string(field).as_raw();
    let name = perry_ffi::JsValue::from_string_ptr(name);
    let name = scope.root_nanbox(f64::from_bits(name.bits()));
    let copied = unsafe { js_object_property_is_enumerable(options.get(), name.get()) };
    if copied.to_bits() != perry_ffi::JsValue::TRUE.bits() {
        return None;
    }
    let options = perry_ffi::JsValue::from_bits(options.get().to_bits());
    let value = perry_ffi::object_field_by_name(options, field);
    Some(value.bits() != perry_ffi::JsValue::FALSE.bits())
}

/// Parse the client TLS options off a NaN-boxed request options object.
/// `ca` survives the JSON round-trip used by [`super::parse_options_object`].
/// `rejectUnauthorized` may be `undefined` and `checkServerIdentity` is a
/// function, which JSON drops: both are read off the NaN-boxed object.
///
/// # Safety
/// `opts_f64` must be a valid NaN-boxed JS value (any value is accepted;
/// non-objects yield default options).
pub(crate) unsafe fn parse_tls_options(opts_f64: f64) -> TlsOptions {
    unsafe {
        let mut tls = TlsOptions::default();
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(opts_f64);
        tls.reject_unauthorized = reject_unauthorized(options.get());

        if let Some(opts) = super::parse_options_object(options.get()) {
            tls.context.ca = opts.get("ca").and_then(explicit_ca);
            tls.context.allow_partial_trust_chain =
                opts.get("allowPartialTrustChain").map(is_truthy);
            tls.servername = opts
                .get("servername")
                .and_then(|v| v.as_str())
                .map(String::from);
            for field in [
                "cert",
                "clientCertEngine",
                "ciphers",
                "key",
                "pfx",
                "minVersion",
                "maxVersion",
                "secureProtocol",
                "crl",
                "honorCipherOrder",
                "ecdhCurve",
                "dhparam",
                "secureOptions",
                "sessionIdContext",
                "sigalgs",
                "privateKeyIdentifier",
                "privateKeyEngine",
            ] {
                if let Some(value) = opts.get(field) {
                    tls.session_identity.push((
                        field.to_string(),
                        serde_json::to_string(value).unwrap_or_default(),
                    ));
                }
            }
        }

        if JsValue::from_bits(options.get().to_bits()).is_pointer() {
            let alpn = perry_ffi::object_field_by_name(
                JsValue::from_bits(options.get().to_bits()),
                "ALPNProtocols",
            );
            if alpn.is_pointer() {
                tls.alpn_protocols = Some(perry_ext_net::parse_alpn(f64::from_bits(alpn.bits())));
            }
        }
        // Last: a raw address, and every other read can move what it names.
        tls.check_server_identity_callback = closure_field(options.get(), "checkServerIdentity");

        tls
    }
}

/// Layer the Agent's own TLS options over the request's: Node's
/// `Agent.addRequest` spreads `agent.options` last, so the Agent wins.
pub(crate) fn merge_defaults(agent: &TlsOptions, request: &mut TlsOptions) {
    if agent.reject_unauthorized.is_some() {
        request.reject_unauthorized = agent.reject_unauthorized;
    }
    if agent.context.ca.is_some() {
        request.context.ca = agent.context.ca.clone();
    }
    if agent.context.allow_partial_trust_chain.is_some() {
        request.context.allow_partial_trust_chain = agent.context.allow_partial_trust_chain;
    }
    if agent.check_server_identity_callback != 0 {
        request.check_server_identity_callback = agent.check_server_identity_callback;
        request.check_server_identity_from_agent = true;
    }
    if agent.servername.is_some() {
        request.servername = agent.servername.clone();
    }
    if agent.alpn_protocols.is_some() {
        request.alpn_protocols = agent.alpn_protocols.clone();
    }
    for (field, value) in &agent.session_identity {
        request.session_identity.retain(|(name, _)| name != field);
        request
            .session_identity
            .push((field.clone(), value.clone()));
    }
}

/// JavaScript's ToBoolean of an option that went through JSON.
fn is_truthy(value: &serde_json::Value) -> bool {
    use serde_json::Value;
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64() != Some(0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// Node reads a falsy `ca` as absent.
fn explicit_ca(ca: &serde_json::Value) -> Option<Vec<Vec<u8>>> {
    if !is_truthy(ca) {
        return None;
    }
    let mut pems = Vec::new();
    collect_pems(ca, &mut pems);
    Some(pems)
}

/// Flatten a JSON `ca` value (string PEM, Node `Buffer` shape, a raw
/// numeric byte array, or an array of any of those) into PEM byte blobs.
fn collect_pems(v: &serde_json::Value, out: &mut Vec<Vec<u8>>) {
    use serde_json::Value;
    match v {
        Value::String(s) => out.push(s.as_bytes().to_vec()),
        Value::Object(map) if map.get("type").and_then(|t| t.as_str()) == Some("Buffer") => {
            if let Some(data) = map.get("data").and_then(|d| d.as_array()) {
                out.push(numeric_array_to_bytes(data));
            }
        }
        Value::Array(arr) => {
            // A bare numeric array is one cert's raw bytes; an array of
            // strings / Buffers is a list of CAs.
            if !arr.is_empty() && arr.iter().all(|e| e.is_u64() || e.is_i64()) {
                out.push(numeric_array_to_bytes(arr));
            } else {
                for e in arr {
                    collect_pems(e, out);
                }
            }
        }
        _ => {}
    }
}

fn numeric_array_to_bytes(arr: &[serde_json::Value]) -> Vec<u8> {
    arr.iter()
        .filter_map(|n| n.as_u64().map(|u| u as u8))
        .collect()
}

/// Read a function-valued option without the JSON round-trip (which drops
/// functions). Mirrors the raw NaN-boxed field read in `agent.rs`.
unsafe fn closure_field(obj_f64: f64, field: &str) -> i64 {
    let value =
        perry_ffi::object_field_by_name(perry_ffi::JsValue::from_bits(obj_f64.to_bits()), field);
    crate::client_outgoing::callback_from_bits(value.bits() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_codec::base64::Engine;
    use serde_json::json;

    fn fixture(encoded: &str) -> Vec<u8> {
        let compact: String = encoded.split_whitespace().collect();
        perry_codec::base64::engine::general_purpose::STANDARD
            .decode(compact)
            .expect("checked-in TLS fixture is valid base64")
    }

    fn pems(v: serde_json::Value) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        collect_pems(&v, &mut out);
        out
    }

    #[test]
    fn collect_pems_string() {
        assert_eq!(
            pems(json!("-----BEGIN CERTIFICATE-----")),
            vec![b"-----BEGIN CERTIFICATE-----".to_vec()]
        );
    }

    #[test]
    fn collect_pems_buffer_shape() {
        // `JSON.stringify(Buffer.from("hi"))`.
        assert_eq!(
            pems(json!({"type": "Buffer", "data": [104, 105]})),
            vec![b"hi".to_vec()]
        );
    }

    #[test]
    fn collect_pems_array_of_strings() {
        // `ca: [pem1, pem2]` — each element is a separate CA.
        assert_eq!(pems(json!(["a", "b"])), vec![b"a".to_vec(), b"b".to_vec()]);
    }

    #[test]
    fn collect_pems_array_of_buffers() {
        assert_eq!(
            pems(json!([
                {"type": "Buffer", "data": [104]},
                {"type": "Buffer", "data": [105]}
            ])),
            vec![b"h".to_vec(), b"i".to_vec()]
        );
    }

    #[test]
    fn collect_pems_bare_numeric_array_is_one_cert() {
        // A raw numeric array (a single Buffer serialized as numbers) is
        // one cert, not a list of single-byte certs.
        assert_eq!(pems(json!([104, 105])), vec![b"hi".to_vec()]);
    }

    #[test]
    fn needs_custom_client_logic() {
        const CASE_ENV: &str = "PERRY_TLS_CLIENT_TEST_CASE";
        let Ok(case) = std::env::var(CASE_ENV) else {
            // CA files are cached on first use by perry-ffi. A fresh process
            // isolates both that cache and ambient TLS settings without
            // mutating the environment under parallel tests.
            use std::io::Write;
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let ca_path = std::env::temp_dir().join(format!(
                "perry-tls-client-{}-{nonce}.pem",
                std::process::id()
            ));
            let mut ca = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&ca_path)
                .unwrap();
            ca.write_all(&fixture(include_str!("../tests/fixtures/ca2-cert.pem.b64")))
                .unwrap();
            drop(ca);
            let mut results = Vec::new();
            for case in ["clean", "reject", "ssl_ca", "extra_ca"] {
                let mut command = std::process::Command::new(std::env::current_exe().unwrap());
                command
                    .args([
                        "--exact",
                        "tls_client::tests::needs_custom_client_logic",
                        "--nocapture",
                    ])
                    .env_remove("NODE_TLS_REJECT_UNAUTHORIZED")
                    .env_remove("SSL_CERT_FILE")
                    .env_remove("NODE_EXTRA_CA_CERTS")
                    .env(CASE_ENV, case);
                match case {
                    "reject" => {
                        command.env("NODE_TLS_REJECT_UNAUTHORIZED", "0");
                    }
                    "ssl_ca" => {
                        command.env("SSL_CERT_FILE", &ca_path);
                    }
                    "extra_ca" => {
                        command.env("NODE_EXTRA_CA_CERTS", &ca_path);
                    }
                    _ => {}
                }
                results.push((
                    case,
                    command.output().expect("run isolated TLS options test"),
                ));
            }
            std::fs::remove_file(ca_path).unwrap();
            for (case, output) in results {
                let stdout = String::from_utf8_lossy(&output.stdout);
                assert!(
                    output.status.success() && stdout.contains("test result: ok. 1 passed;"),
                    "TLS case {case} failed or did not run:\n{stdout}\n{}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            return;
        };

        let environment = perry_ffi::node_tls_client_environment();
        let defaults = TlsOptions::default();
        match case.as_str() {
            "reject" => {
                assert!(environment.accepts_invalid_certificates());
                assert!(defaults.needs_custom_client());
                assert!(defaults.accept_invalid_certs());
                let verified = TlsOptions {
                    reject_unauthorized: Some(true),
                    ..TlsOptions::default()
                };
                assert!(!verified.accept_invalid_certs());
                assert!(!verified.needs_custom_client());
                return;
            }
            "ssl_ca" | "extra_ca" => {
                assert_eq!(environment.ca_pems().len(), 1);
                assert!(defaults.needs_custom_client());
                // A custom trust store must never mean "skip verification".
                assert!(!environment.accepts_invalid_certificates());
                assert!(!defaults.accept_invalid_certs());
                return;
            }
            "clean" => {
                assert!(environment.ca_pems().is_empty());
                assert!(!environment.accepts_invalid_certificates());
            }
            other => panic!("unknown TLS test case: {other}"),
        }
        let mut t = TlsOptions::default();
        assert!(!t.needs_custom_client());
        t.reject_unauthorized = Some(true);
        assert!(!t.needs_custom_client());
        t.reject_unauthorized = Some(false);
        assert!(t.needs_custom_client());

        let t = TlsOptions {
            check_server_identity_callback: 1,
            ..Default::default()
        };
        assert!(t.needs_custom_client());
        assert!(!t.accept_invalid_certs());

        let mut t = TlsOptions::default();
        t.context.ca = Some(vec![b"pem".to_vec()]);
        assert!(t.needs_custom_client());
        // ca alone does NOT bypass verification — it replaces the trust roots.
        assert!(!t.accept_invalid_certs());

        let t = TlsOptions {
            servername: Some("agent1".to_string()),
            ..Default::default()
        };
        assert!(t.needs_custom_client());
        assert!(!t.accept_invalid_certs());
    }

    #[test]
    fn internal_server_metadata_is_loopback_scoped() {
        let port = 61_237;
        register_internal_https_server(port, Some("fixture.example".to_string()));
        assert!(internal_https_token_for_url(&format!("https://localhost:{port}/")).is_some());
        assert_eq!(
            internal_https_peer_certificate_cn_for_url(&format!("https://127.0.0.1:{port}/"))
                .as_deref(),
            Some("fixture.example")
        );
        assert!(internal_https_token_for_url(&format!("https://example.com:{port}/")).is_none());
        unregister_internal_https_server(port);
    }

    #[test]
    fn a_falsy_ca_keeps_the_default_roots() {
        for absent in [json!(null), json!(""), json!(false), json!(0), json!(0.0)] {
            assert_eq!(explicit_ca(&absent), None, "{absent}");
        }
        assert_eq!(explicit_ca(&json!([])), Some(Vec::new()));
        assert_eq!(explicit_ca(&json!("a")), Some(vec![b"a".to_vec()]));
    }

    #[test]
    fn the_agent_wins_over_the_request() {
        let options = |name: &str, callback, reject| TlsOptions {
            reject_unauthorized: Some(reject),
            context: ClientContext {
                ca: Some(vec![name.into()]),
                ..ClientContext::default()
            },
            check_server_identity_callback: callback,
            servername: Some(name.to_string()),
            session_identity: vec![("ciphers".to_string(), name.to_string())],
            ..TlsOptions::default()
        };
        let request = options("request", 1, false);
        let mut merged = request.clone();
        merge_defaults(&TlsOptions::default(), &mut merged);
        assert_eq!(merged, request);
        merge_defaults(&options("agent", 2, true), &mut merged);
        let expected = TlsOptions {
            check_server_identity_from_agent: true,
            ..options("agent", 2, true)
        };
        assert_eq!(merged, expected);
    }

    #[test]
    fn verifies_directly_trusted_version_1_certificate() {
        use rustls::pki_types::{CertificateDer, pem::PemObject};
        let endpoint = fixture(include_str!("../tests/fixtures/agent3-cert.pem.b64"));
        let endpoint = CertificateDer::from_pem_slice(&endpoint).unwrap();
        let ca2 = fixture(include_str!("../tests/fixtures/ca2-cert.pem.b64"));
        let verify = |ca: Vec<Vec<u8>>, name: &'static str| {
            let options = TlsOptions {
                context: ClientContext {
                    ca: Some(ca),
                    ..ClientContext::default()
                },
                ..TlsOptions::default()
            };
            options.node_verifier().verify_server_cert(
                &endpoint,
                &[],
                &name.try_into().unwrap(),
                &[],
                rustls::pki_types::UnixTime::now(),
            )
        };
        assert!(verify(vec![ca2.clone()], "agent3").is_ok());
        assert!(verify(vec![ca2], "example.com").is_err());
        assert!(verify(Vec::new(), "agent3").is_err());
    }
}
