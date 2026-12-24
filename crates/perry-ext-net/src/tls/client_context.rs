//! What a client takes from its secure context, for `tls.connect`, `https` and
//! `http2.connect` alike.

use std::sync::Arc;

use rustls::client::danger::ServerCertVerifier;

use perry_ffi::JsValue;

/// The options that a `secureContext` decides alone when a connection has one.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct ClientContext {
    /// PEM texts; `None` trusts the default roots.
    pub ca: Option<Vec<Vec<u8>>>,
    pub cert: Vec<u8>,
    pub key: Vec<u8>,
    /// Bit 0 is TLS 1.2 and bit 1 TLS 1.3; zero allows both, `TLS_VERSIONS_NONE` neither.
    pub version_mask: i32,
    pub allow_partial_trust_chain: Option<bool>,
}

unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
    fn js_tls_create_secure_context(options: f64) -> f64;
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
            let bytes = |name| super::value_bytes(field(name)).unwrap_or_default();
            let partial = field(b"allowPartialTrustChain");
            let partial = (partial.to_bits() != JsValue::UNDEFINED.bits())
                .then(|| js_is_truthy(partial) != 0);
            Self {
                ca: super::trusted_ca(Some(field(b"ca"))),
                cert: bytes(b"cert"),
                key: bytes(b"key"),
                version_mask: super::context_versions(context.get(), "_server_method"),
                allow_partial_trust_chain: partial,
            }
        }
    }

    /// The versions of a client that names none.
    pub fn default_versions() -> i32 {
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
        let provider = rustls::crypto::ring::default_provider();
        let builder = rustls::ClientConfig::builder_with_provider(provider.into())
            .with_protocol_versions(&versions)
            .map_err(|error| format!("tls protocol versions: {error}"))?
            .dangerous()
            .with_custom_certificate_verifier(verifier);
        match self.identity() {
            Some((certs, key)) => builder
                .with_client_auth_cert(certs, key)
                .map_err(|error| format!("tls client certificate: {error}")),
            None => Ok(builder.with_no_client_auth()),
        }
    }

    fn identity(
        &self,
    ) -> Option<(
        Vec<rustls::pki_types::CertificateDer<'static>>,
        rustls::pki_types::PrivateKeyDer<'static>,
    )> {
        let certs: Vec<_> = rustls_pemfile::certs(&mut self.cert.as_slice())
            .flatten()
            .collect();
        if certs.is_empty() {
            return None;
        }
        let key = rustls_pemfile::private_key(&mut self.key.as_slice());
        Some((certs, key.ok().flatten()?))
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
        let pem = "-----BEGIN CERTIFICATE-----";
        let yes = f64::from_bits(JsValue::TRUE.bits());
        let connection = |context: f64| {
            let context = scope.root_nanbox(context);
            let ca = scope.root_nanbox(text(pem));
            let version = scope.root_nanbox(text("TLSv1.2"));
            unsafe {
                ClientContext::read(object(&[
                    (b"ca", ca.get()),
                    (b"cert", ca.get()),
                    (b"key", ca.get()),
                    (b"maxVersion", version.get()),
                    (b"allowPartialTrustChain", yes),
                    (b"secureContext", context.get()),
                ]))
            }
        };
        let own = ClientContext {
            ca: Some(vec![pem.into()]),
            cert: pem.into(),
            key: pem.into(),
            version_mask: 0b01,
            allow_partial_trust_chain: Some(true),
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
