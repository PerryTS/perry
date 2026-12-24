//! Perry's outbound TLS client configuration, and the re-export of the session
//! state machine that uses it.
//!
//! The state machine itself lives in [`perry_tls_session`] — one copy, shared
//! with the CLI's blocking HTTP client (P11). What stays here is the one thing
//! that cannot: the configuration is read through
//! `perry_ffi::node_tls_client_environment()`, so that `node:https` and this
//! path answer the same way about `NODE_TLS_REJECT_UNAUTHORIZED`,
//! `SSL_CERT_FILE` and `NODE_EXTRA_CA_CERTS`.
//!
//! Callers inside perry-stdlib keep using `crate::turnloop_tls_client::…`;
//! the re-exports below make that path mean the shared crate's types.

pub(crate) use perry_tls_session::{server_name, TlsClientSession};

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The process-wide outbound TLS configuration, built from Node's TLS
/// environment (`NODE_TLS_REJECT_UNAUTHORIZED`, `SSL_CERT_FILE`,
/// `NODE_EXTRA_CA_CERTS`, resolved by `perry_ffi::node_tls_client_environment`
/// so `node:https` and this path answer the same way), and again each time
/// `tls.setDefaultCACertificates` replaces the roots.
///
/// `None` when rustls refused the configuration, which makes a `https:` or
/// `smtps:` submission DECLINE to its existing transport rather than fail.
///
/// Only `http/1.1` is advertised in ALPN. Perry's turnloop client speaks
/// HTTP/1.1 and nothing else, so a server can never select h2 here — see the
/// P6 report's "HTTP/2" section for why that is a decision rather than an
/// omission. SMTP ignores ALPN entirely.
pub(crate) fn client_config() -> Option<turnloop_tls::ClientConfig> {
    static CONFIG: Mutex<Option<(u64, Option<turnloop_tls::ClientConfig>)>> = Mutex::new(None);
    let mut built = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    let known = built.as_ref().map(|(version, _)| *version);
    let replaced = perry_ffi::replaced_default_ca(known);
    let version = replaced.as_ref().map_or(0, |(version, _)| *version);
    let current = built.take().filter(|(it, _)| *it == version);
    let (_, config) =
        built.insert(current.unwrap_or_else(|| (version, build_config(replaced.map(|it| it.1)))));
    config.clone()
}

/// `replaced` is the PEM text that stands for every other root.
fn build_config(replaced: Option<Vec<u8>>) -> Option<turnloop_tls::ClientConfig> {
    use perry_tls_session::client;
    let environment = perry_ffi::node_tls_client_environment();
    let mut extra_ca_pem = Vec::new();
    for pem in environment.ca_pems() {
        extra_ca_pem.extend_from_slice(pem);
        if !pem.ends_with(b"\n") {
            extra_ca_pem.push(b'\n');
        }
    }
    let options = turnloop_tls::ClientOptions {
        alpn: vec![b"http/1.1".to_vec()],
        ca: None,
        extra_ca_pem,
        reject_unauthorized: !environment.accepts_invalid_certificates(),
        enable_sni: true,
        // `None` = perry-tls-session's client provider (ring, no key loader).
        provider: None,
    };
    match replaced {
        Some(pem) => client::client_config_trusting(pem, options, unix_seconds()),
        None => client::client_config(options, unix_seconds()),
    }
    .ok()
}
