//! The `ciphers`, `sigalgs` and `ecdhCurve` of a SecureContext, applied to
//! rustls. Their names are read once, by the runtime.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::sign::{CertifiedKey, Signer, SigningKey};
use rustls::{DigitallySignedStruct, SignatureAlgorithm, SignatureScheme};

/// Code points in order of preference; `None` leaves the default ones.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct Algorithms {
    pub ciphers: Option<Vec<u16>>,
    pub schemes: Option<Vec<u16>>,
    pub groups: Option<Vec<u16>>,
}

impl Algorithms {
    /// Those of the `context` of a SecureContext.
    ///
    /// # Safety
    /// `context` is a live JS value.
    pub(crate) unsafe fn read(context: f64) -> Self {
        let scope = perry_ffi::TransientRootScope::enter();
        let context = scope.root_nanbox(context);
        // SAFETY: each value read is used before the next allocation.
        let codes = |name| unsafe {
            let list = perry_ffi::runtime_get(context.get(), name);
            let list = crate::jsvalue_to_owned_string(list)?;
            let codes = list.split(',').map(|code| u16::from_str_radix(code, 16));
            codes.collect::<Result<Vec<_>, _>>().ok()
        };
        Self {
            ciphers: codes(b"cipherSuites"),
            schemes: codes(b"signatureSchemes"),
            groups: codes(b"keyExchangeGroups"),
        }
    }

    /// Without the ciphers of other versions: a peer reads the versions off them.
    pub(crate) fn provider(
        &self,
        versions: &[&'static rustls::SupportedProtocolVersion],
    ) -> CryptoProvider {
        let mut provider = rustls::crypto::ring::default_provider();
        if let Some(ciphers) = &self.ciphers {
            provider.cipher_suites =
                chosen(&provider.cipher_suites, ciphers, |it| it.suite().into());
        }
        let usable = |it: &rustls::SupportedCipherSuite| versions.contains(&it.version());
        provider.cipher_suites.retain(usable);
        if let Some(groups) = &self.groups {
            provider.kx_groups = chosen(&provider.kx_groups, groups, |it| it.name().into());
        }
        provider
    }

    /// Those of a server: its order counts, so without `ciphers` it is Node's.
    pub(crate) fn of_server(mut self) -> Self {
        const DEFAULT: [u16; 9] = [
            0x1302, 0x1303, 0x1301, 0xC02F, 0xC02B, 0xC030, 0xC02C, 0xCCA8, 0xCCA9,
        ];
        self.ciphers.get_or_insert_with(|| DEFAULT.to_vec());
        self
    }

    /// `offered`, without what `sigalgs` leaves out and in its order.
    pub(crate) fn allowed(&self, offered: Vec<SignatureScheme>) -> Vec<SignatureScheme> {
        match &self.schemes {
            Some(schemes) => chosen(&offered, schemes, |it| (*it).into()),
            None => offered,
        }
    }

    /// Refuses a signature that `sigalgs` leaves out: the peer chose it all the same.
    pub(crate) fn check(&self, signed: &DigitallySignedStruct) -> Result<(), rustls::Error> {
        match &self.schemes {
            Some(schemes) if !schemes.contains(&signed.scheme.into()) => {
                Err(rustls::PeerMisbehaved::SignedHandshakeWithUnadvertisedSigScheme.into())
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn limit_verifier(
        &self,
        verifier: Arc<dyn ServerCertVerifier>,
    ) -> Arc<dyn ServerCertVerifier> {
        match self.schemes {
            Some(_) => Arc::new(LimitedVerifier {
                verifier,
                algorithms: self.clone(),
            }),
            None => verifier,
        }
    }

    /// The same keys, which sign with nothing that `sigalgs` leaves out.
    pub(crate) fn limit_keys(&self, keys: Vec<Arc<CertifiedKey>>) -> Vec<Arc<CertifiedKey>> {
        keys.into_iter().map(|it| self.limit_key(it)).collect()
    }

    pub(crate) fn limit_key(&self, given: Arc<CertifiedKey>) -> Arc<CertifiedKey> {
        let Some(schemes) = &self.schemes else {
            return given;
        };
        let key = LimitedKey {
            key: given.key.clone(),
            schemes: schemes.iter().map(|it| (*it).into()).collect(),
        };
        Arc::new(CertifiedKey::new(given.cert.clone(), Arc::new(key)))
    }
}

fn chosen<T: Clone>(all: &[T], codes: &[u16], code_of: impl Fn(&T) -> u16) -> Vec<T> {
    let find = |code: &u16| all.iter().find(|it| code_of(it) == *code).cloned();
    codes.iter().filter_map(find).collect()
}

#[derive(Debug)]
struct LimitedKey {
    key: Arc<dyn SigningKey>,
    schemes: Vec<SignatureScheme>,
}

impl SigningKey for LimitedKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        let mut allowed = self.schemes.clone();
        allowed.retain(|it| offered.contains(it));
        // The key has an order of its own, so it is asked for one at a time.
        allowed
            .iter()
            .find_map(|it| self.key.choose_scheme(std::slice::from_ref(it)))
    }

    fn public_key(&self) -> Option<rustls::pki_types::SubjectPublicKeyInfoDer<'_>> {
        self.key.public_key()
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        self.key.algorithm()
    }
}

#[derive(Debug)]
struct LimitedVerifier {
    verifier: Arc<dyn ServerCertVerifier>,
    algorithms: Algorithms,
}

impl ServerCertVerifier for LimitedVerifier {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        self.verifier
            .verify_server_cert(leaf, intermediates, name, ocsp, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        leaf: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.algorithms.check(signed)?;
        self.verifier.verify_tls12_signature(message, leaf, signed)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        leaf: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.algorithms.check(signed)?;
        self.verifier.verify_tls13_signature(message, leaf, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms
            .allowed(self.verifier.supported_verify_schemes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_offers_and_signs_only_what_the_options_allow() {
        let algorithms = Algorithms {
            ciphers: Some(vec![0xC02F, 0x1303]),
            schemes: Some(vec![0x0805, 0x0401]),
            groups: Some(vec![24]),
        };
        let provider = algorithms.provider(rustls::ALL_VERSIONS);
        let codes = |provider: &CryptoProvider| -> Vec<u16> {
            let suites = provider.cipher_suites.iter();
            suites.map(|it| it.suite().into()).collect()
        };
        assert_eq!(codes(&provider), [0xC02F, 0x1303]);
        let older = algorithms.provider(&[&rustls::version::TLS12]);
        assert_eq!(codes(&older), [0xC02F]);
        assert_eq!(provider.kx_groups.len(), 1);

        let offered = vec![
            SignatureScheme::RSA_PKCS1_SHA256,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PSS_SHA384,
        ];
        let allowed = [
            SignatureScheme::RSA_PSS_SHA384,
            SignatureScheme::RSA_PKCS1_SHA256,
        ];
        assert_eq!(algorithms.allowed(offered.clone()), allowed);

        let read = |name| {
            let folder = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/parity/node-suite/tls/fixtures/"
            );
            vec![std::fs::read(format!("{folder}{name}")).unwrap()]
        };
        let keys = super::super::identity::certified_keys(
            &read("localhost-cert.pem"),
            &read("localhost-key.pem"),
        );
        let keys = algorithms.limit_keys(keys.unwrap().0);
        let signs = |offered: &[SignatureScheme]| {
            let signer = keys[0].key.choose_scheme(offered);
            signer.map(|it| it.scheme())
        };
        assert_eq!(signs(&offered), Some(SignatureScheme::RSA_PSS_SHA384));
        assert_eq!(signs(&[SignatureScheme::RSA_PSS_SHA256]), None);
    }

    /// The peer picks the scheme, so what was offered does not bind it.
    #[test]
    fn a_signature_that_was_not_offered_is_refused() {
        use rustls::internal::msgs::codec::{Codec, Reader};
        let signed = |scheme: u16| {
            let mut bytes = scheme.to_be_bytes().to_vec();
            bytes.extend([0, 1, 7]);
            DigitallySignedStruct::read(&mut Reader::init(&bytes)).unwrap()
        };
        let limited = Algorithms {
            schemes: Some(vec![0x0804]),
            ..Algorithms::default()
        };
        assert!(limited.check(&signed(0x0804)).is_ok());
        assert!(limited.check(&signed(0x0401)).is_err());
        assert!(Algorithms::default().check(&signed(0x0401)).is_ok());
    }
}
