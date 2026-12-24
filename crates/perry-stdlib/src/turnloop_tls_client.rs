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

use perry_tls_session::client::SharedConfig;
pub(crate) use perry_tls_session::{server_name, TlsClientSession};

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
    static CONFIG: SharedConfig = SharedConfig::new();
    CONFIG
        .get(&[b"http/1.1"], perry_ffi::replaced_default_ca, || {
            let environment = perry_ffi::node_tls_client_environment();
            (
                environment.ca_pems(),
                !environment.accepts_invalid_certificates(),
            )
        })
        .ok()
}
