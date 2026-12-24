//! What a client takes from its secure context, for `tls.connect`, `https` and
//! `http2.connect` alike.

use std::sync::Arc;

use rustls::client::danger::ServerCertVerifier;

use perry_ffi::JsValue;

use super::algorithms::Algorithms;
use super::identity::{certified_keys, ClientKeys, Identity};
use crate::server_tls::{throw_option_error, OptionError};

/// The options that a `secureContext` decides alone when a connection has one.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct ClientContext {
    /// PEM texts; `None` trusts the default roots.
    pub ca: Option<Vec<Vec<u8>>>,
    pub identity: Identity,
    pub algorithms: Algorithms,
    /// Bit 0 is TLS 1.2 and bit 1 TLS 1.3; zero allows both, `TLS_VERSIONS_NONE` neither.
    pub version_mask: i32,
    pub allow_partial_trust_chain: Option<bool>,
}

unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
    fn js_tls_create_secure_context(options: f64) -> f64;
    fn js_tls_defaults_are_changed() -> i32;
    fn js_runtime_describe_received(value: f64) -> f64;
}

fn unsupported(option: &str) -> ! {
    throw_option_error((
        "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
        format!("Perry does not support the \"{option}\" option of a TLS client"),
    ))
}

/// A `pskCallback` throws: without it the server could not be told to use one.
unsafe fn refuse_psk(options: f64) {
    // SAFETY: the value is described before the next allocation.
    unsafe {
        let Some(callback) = crate::get_object_value_field(options, "pskCallback") else {
            return;
        };
        if js_is_truthy(callback) == 0 {
            return;
        }
        if crate::payload_socket::is_callback(callback) {
            unsupported("pskCallback");
        }
        let received = crate::jsvalue_to_owned_string(js_runtime_describe_received(callback));
        perry_ffi::throw_with_code(
            &format!(
                "The \"pskCallback\" argument must be of type function. Received {}",
                received.unwrap_or_default()
            ),
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        );
    }
}

impl ClientContext {
    /// The context of a connection with these options: the given one, or one
    /// made of them. Throws what `tls.createSecureContext` throws, and for a given
    /// one that is no context: its missing `ca` would trust the default roots.
    ///
    /// # Safety
    /// `options` is a live JS value.
    pub unsafe fn read(options: f64) -> Self {
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(options);
        // SAFETY: every value read is used before the next allocation.
        unsafe {
            refuse_psk(options.get());
            let context = match Self::given(options.get()) {
                Some(context) => context,
                None => js_tls_create_secure_context(options.get()),
            };
            let context = scope.root_nanbox(perry_ffi::runtime_get(context, b"context"));
            // Every context that `createSecureContext` made has its versions.
            let made = crate::get_object_value_field(context.get(), "versionMask")
                .is_some_and(|mask| JsValue::from_bits(mask.to_bits()).is_number());
            if !made {
                perry_ffi::throw_with_code(
                    "context must be a SecureContext",
                    "ERR_TLS_INVALID_CONTEXT",
                    perry_ffi::ErrorKind::TypeError,
                );
            }
            let field = |name| perry_ffi::runtime_get(context.get(), name);
            // Without its list a revoked certificate would pass.
            if !super::is_empty_material(field(b"crl")) {
                unsupported("crl");
            }
            let identity = Identity::read(context.get()).and_then(|identity| {
                certified_keys(&identity.cert, &identity.key)?;
                Ok(identity)
            });
            let partial = field(b"allowPartialTrustChain");
            let partial = (partial.to_bits() != JsValue::UNDEFINED.bits())
                .then(|| js_is_truthy(partial) != 0);
            Self {
                ca: super::trusted_ca(Some(field(b"ca"))),
                identity: identity.unwrap_or_else(|error| throw_option_error(error)),
                algorithms: Algorithms::read(context.get()),
                version_mask: super::context_versions(context.get(), "_server_method"),
                allow_partial_trust_chain: partial,
            }
        }
    }

    /// The context of an `https` request that names no certificate: only a
    /// `ca`, or a default that the program changed, needs a SecureContext. The
    /// `ca` of an agent replaces it, so with `agent_ca` nothing reads it.
    ///
    /// # Safety
    /// `options` is a live JS value, or what stands for no options.
    pub unsafe fn of_request(options: f64, agent_ca: bool) -> Self {
        let given = JsValue::from_bits(options.to_bits()).is_pointer();
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(match given {
            true => options,
            false => f64::from_bits(JsValue::UNDEFINED.bits()),
        });
        // SAFETY: each value read is used before the next allocation.
        unsafe {
            let field = |name| crate::get_object_value_field(options.get(), name);
            let ca = given && !agent_ca && field("ca").is_some_and(|ca| js_is_truthy(ca) != 0);
            if ca || js_tls_defaults_are_changed() != 0 {
                return Self::read(options.get());
            }
            let partial = given.then(|| field("allowPartialTrustChain")).flatten();
            Self {
                version_mask: Self::default_versions(),
                allow_partial_trust_chain: partial
                    .filter(|it| it.to_bits() != JsValue::UNDEFINED.bits())
                    .map(|it| js_is_truthy(it) != 0),
                ..Self::default()
            }
        }
    }

    /// The versions of a client that names none.
    fn default_versions() -> i32 {
        let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
        // SAFETY: undefined is a live JS value.
        unsafe { super::context_versions(undefined, "_server_method") }
    }

    /// `options.secureContext`; a falsy one is absent.
    ///
    /// # Safety
    /// `options` is a live JS value.
    pub unsafe fn given(options: f64) -> Option<f64> {
        // SAFETY: the value is tested before the next allocation.
        unsafe {
            crate::get_object_value_field(options, "secureContext")
                .filter(|context| js_is_truthy(*context) != 0)
        }
    }

    /// The one place where the options of a client become a TLS configuration.
    pub fn config(
        &self,
        verifier: Arc<dyn ServerCertVerifier>,
    ) -> Result<rustls::ClientConfig, String> {
        let versions = super::protocol_versions(self.version_mask);
        if versions.is_empty() {
            return Err("ERR_SSL_NO_PROTOCOLS_AVAILABLE: no protocols available".into());
        }
        let provider = self.algorithms.provider(&versions);
        let mut config = rustls::ClientConfig::builder_with_provider(provider.into())
            .with_protocol_versions(&versions)
            .map_err(|_| "ERR_SSL_NO_CIPHERS_AVAILABLE: no ciphers available")?
            .dangerous()
            .with_custom_certificate_verifier(self.algorithms.limit_verifier(verifier))
            .with_no_client_auth();
        let failed = |(code, text): OptionError| format!("{code}: {text}");
        let (keys, _) = certified_keys(&self.identity.cert, &self.identity.key).map_err(failed)?;
        if !keys.is_empty() {
            let keys = ClientKeys(self.algorithms.limit_keys(keys));
            config.client_auth_cert_resolver = Arc::new(keys);
        }
        Ok(config)
    }

    /// The PEM text of the certificate a server can ask for.
    pub fn certificate_pem(&self) -> &[u8] {
        self.identity.cert.last().map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(fields: &[(&'static [u8], f64)]) -> f64 {
        let scope = perry_ffi::TransientRootScope::enter();
        let fields: Vec<_> = fields
            .iter()
            .map(|(name, value)| (*name, scope.root_nanbox(*value)))
            .collect();
        let object = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        for (name, value) in fields {
            unsafe { perry_ffi::runtime_set(object.get(), name, value.get()) };
        }
        object.get()
    }

    fn text(value: &str) -> f64 {
        crate::payload_events::string(value)
    }

    #[test]
    fn a_given_context_decides_alone() {
        let scope = perry_ffi::TransientRootScope::enter();
        let context =
            |options: f64| scope.root_nanbox(unsafe { js_tls_create_secure_context(options) });
        let pem =
            include_str!("../../../../tests/parity/node-suite/tls/fixtures/localhost-cert.pem");
        let key =
            include_str!("../../../../tests/parity/node-suite/tls/fixtures/localhost-key.pem");
        let yes = f64::from_bits(JsValue::TRUE.bits());
        let connection = |context: f64| {
            let context = scope.root_nanbox(context);
            let ca = scope.root_nanbox(text(pem));
            let key = scope.root_nanbox(text(key));
            let version = scope.root_nanbox(text("TLSv1.2"));
            unsafe {
                ClientContext::read(object(&[
                    (b"ca", ca.get()),
                    (b"cert", ca.get()),
                    (b"key", key.get()),
                    (b"maxVersion", version.get()),
                    (b"allowPartialTrustChain", yes),
                    (b"secureContext", context.get()),
                ]))
            }
        };
        let own = ClientContext {
            ca: Some(vec![pem.into()]),
            identity: Identity {
                cert: vec![pem.into()],
                key: vec![key.into()],
                ..Identity::default()
            },
            version_mask: 0b01,
            allow_partial_trust_chain: Some(true),
            ..ClientContext::default()
        };
        let both = ClientContext {
            version_mask: 0b11,
            ..ClientContext::default()
        };
        let newest = ClientContext {
            version_mask: 0b10,
            ..ClientContext::default()
        };
        assert_eq!(connection(f64::from_bits(JsValue::NULL.bits())), own);
        assert_eq!(connection(context(object(&[])).get()), both);
        let version = scope.root_nanbox(text("TLSv1.3"));
        let limited = context(object(&[(b"minVersion", version.get())]));
        assert_eq!(connection(limited.get()), newest);
    }

    #[test]
    fn a_context_without_a_version_makes_no_configuration() {
        let context = ClientContext {
            version_mask: perry_ffi::TLS_VERSIONS_NONE,
            ..ClientContext::default()
        };
        let error = context.config(Arc::new(crate::AcceptAnyChain)).unwrap_err();
        assert!(error.starts_with("ERR_SSL_NO_PROTOCOLS_AVAILABLE:"));
    }
}
