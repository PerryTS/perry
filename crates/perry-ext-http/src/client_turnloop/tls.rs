//! `https:` for this lane: the rustls configuration a request's Node TLS
//! options describe, and the session that runs it above the turnloop handle.
//!
//! The configuration is `tls_client::TlsOptions::client_config` — the same
//! verifier stack (Node CA semantics, the Common-Name fallback, the exact-leaf
//! self-signed trust case, `rejectUnauthorized: false`, PKCS#12 client
//! identities) reqwest was handed through `use_preconfigured_tls`, now handed
//! to [`perry_tls_session::TlsSession`] instead. Nothing about *what* is
//! verified changes; only who drives the records.
//!
//! # Configs are cached, and that is load-bearing
//!
//! rustls resumes a session only under the verifier and client identity that
//! made it, compared by address, so a fresh config per request would silently
//! disable resumption. Configs are therefore memoized per option identity for
//! the life of the process. The sessions themselves belong to the request's
//! Agent ([`TlsPlan::with_resumption`]).
//!
//! # ALPN
//!
//! Only `ALPNProtocols` from the request or its Agent is offered. Without it
//! Node's `https` client sends no ALPN extension: this lane speaks HTTP/1.1, so
//! offering `h2` would let a server pick a protocol it cannot run.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use perry_ext_net::NodeVerifier;
use rustls::pki_types::ServerName;

use crate::tls_client::TlsOptions;

/// Everything needed to open a session, decided on the JS thread at dispatch.
#[derive(Clone)]
pub(crate) struct TlsPlan {
    pub(super) config: Arc<rustls::ClientConfig>,
    pub(super) server_name: ServerName<'static>,
    pub(super) metadata: perry_ext_net::native_transport::ClientTlsMetadata,
}

impl TlsPlan {
    /// Resume from, and save to, `store` instead of the shared config's own.
    pub(super) fn with_resumption(mut self, store: rustls::client::Resumption) -> Self {
        let mut config = (*self.config).clone();
        config.resumption = store;
        self.config = Arc::new(config);
        self
    }

    /// The host `checkServerIdentity` is asked about: the `servername`, or the
    /// URL host when it is empty.
    pub(super) fn verified_host(&self) -> String {
        Some(&self.metadata.servername)
            .filter(|name| !name.is_empty())
            .cloned()
            .unwrap_or_else(|| self.server_name.to_str().into_owned())
    }
}

/// A config and the verifier of a rejecting request, which also decides
/// `socket.authorized` when the config accepts any chain.
type Config = (Arc<rustls::ClientConfig>, Arc<NodeVerifier>);

fn configs() -> &'static Mutex<HashMap<u64, Config>> {
    static CONFIGS: OnceLock<Mutex<HashMap<u64, Config>>> = OnceLock::new();
    CONFIGS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The identity a config is cached under. Two option sets that build the same
/// verifier share one config (and one resumption store); anything that could
/// change verification or the client identity separates them.
pub(super) fn identity(options: &TlsOptions) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let environment = perry_ffi::node_tls_client_environment();
    if options.needs_custom_client() {
        // An option that asks for the default builds the same verifier as
        // leaving it unset, so it must not split the store.
        let mut canonical = options.clone();
        canonical.reject_unauthorized = Some(!options.accept_invalid_certs());
        // protocol_versions treats an unspecified mask as both supported versions.
        if canonical.context.version_mask == 0 {
            canonical.context.version_mask = 0b11;
        }
        // The verifier only knows whether there is a callback, whose address
        // changes when the collector moves it.
        canonical.check_server_identity_callback =
            i64::from(canonical.check_server_identity_callback != 0);
        canonical.hash(&mut hasher);
        environment.ca_pems().hash(&mut hasher);
    } else {
        // Every request with no TLS customization shares one config, the way
        // they all shared reqwest's pooled default client.
        0u8.hash(&mut hasher);
    }
    hasher.finish()
}

/// Build (or fetch) the config for `options` and pair it with the name the
/// handshake verifies and, unless suppressed, sends as SNI.
pub(crate) fn plan(options: &TlsOptions, url_host: &str) -> Result<TlsPlan, String> {
    let key = identity(options);
    let cached = configs()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .cloned();
    let (config, verifier) = match cached {
        Some(cached) => cached,
        None => {
            let verifier = Arc::new(options.node_verifier());
            let mut built = options.client_config(verifier.clone())?;
            // `servername: ''` is Node's way of sending no SNI at all.
            if options.servername.as_deref() == Some("") {
                built.enable_sni = false;
            }
            let built = (Arc::new(built), verifier);
            configs()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(key)
                .or_insert(built)
                .clone()
        }
    };
    // Node sends `servername` as SNI and verifies against it; an empty one
    // means "no SNI", so the URL host is what is verified.
    let name = options
        .servername
        .as_deref()
        .filter(|name| !name.is_empty())
        .unwrap_or(url_host);
    let server_name = ServerName::try_from(name.to_string())
        .map_err(|_| format!("ERR_TLS_CERT_ALTNAME_INVALID: invalid servername {name:?}"))?;
    Ok(TlsPlan {
        config,
        server_name,
        metadata: perry_ext_net::native_transport::ClientTlsMetadata {
            servername: options
                .servername
                .clone()
                .unwrap_or_else(|| name.to_string()),
            verify: !options.accept_invalid_certs(),
            verifier,
            certificate_pem: options.context.certificate_pem().to_vec(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_without_tls_options_share_one_config() {
        let a = TlsOptions::default();
        let b = TlsOptions {
            reject_unauthorized: Some(true),
            ..TlsOptions::default()
        };
        // Both are "no customization": one resumption store, as with reqwest's
        // single pooled client. (Holds whether or not the host environment
        // sets `SSL_CERT_FILE` / `NODE_EXTRA_CA_CERTS`, which makes every
        // request "custom" but still identical.)
        assert_eq!(identity(&a), identity(&b));
        let custom = TlsOptions {
            reject_unauthorized: Some(false),
            ..TlsOptions::default()
        };
        assert_ne!(identity(&a), identity(&custom));
    }

    /// The identity also decides which idle connection a request may take.
    #[test]
    fn a_config_made_under_other_versions_is_not_shared() {
        let with = |version_mask| TlsOptions {
            context: perry_ext_net::ClientContext {
                version_mask,
                ..Default::default()
            },
            ..TlsOptions::default()
        };
        assert_eq!(identity(&with(0b11)), identity(&TlsOptions::default()));
        assert_ne!(identity(&with(0b01)), identity(&with(0b11)));
        assert_ne!(identity(&with(0b01)), identity(&with(0b10)));

        // A server name forces the custom config path even without a CA bundle.
        let custom = |mask| TlsOptions {
            servername: Some("example.org".into()),
            ..with(mask)
        };
        assert_eq!(identity(&custom(0)), identity(&custom(0b11)));
        assert_ne!(identity(&custom(0b01)), identity(&custom(0b10)));
        assert_ne!(
            identity(&custom(0)),
            identity(&custom(perry_ffi::TLS_VERSIONS_NONE))
        );
    }

    #[test]
    fn a_moved_identity_callback_keeps_its_config() {
        let with = |callback, from_agent| {
            identity(&TlsOptions {
                check_server_identity_callback: callback,
                check_server_identity_from_agent: from_agent,
                ..TlsOptions::default()
            })
        };
        assert_eq!(with(0x1000, true), with(0x2000, true));
        // A connection its own request's callback accepted is not one the
        // Agent's callback, or no callback, accepted.
        assert_ne!(with(0x1000, true), with(0x1000, false));
        assert_ne!(with(0x1000, false), with(0, false));
    }

    #[test]
    fn a_plan_is_memoized_so_session_resumption_survives() {
        let options = TlsOptions {
            reject_unauthorized: Some(false),
            ..TlsOptions::default()
        };
        let first = plan(&options, "localhost").expect("plan builds");
        let second = plan(&options, "localhost").expect("plan builds");
        assert!(Arc::ptr_eq(&first.config, &second.config));
        assert!(
            first.config.alpn_protocols.is_empty(),
            "Node offers no ALPN"
        );
    }

    #[test]
    fn an_empty_servername_disables_sni_but_verifies_the_url_host() {
        let options = TlsOptions {
            reject_unauthorized: Some(false),
            servername: Some(String::new()),
            ..TlsOptions::default()
        };
        let plan = plan(&options, "localhost").expect("plan builds");
        assert!(!plan.config.enable_sni);
        assert_eq!(plan.server_name.to_str(), "localhost");
    }
}
