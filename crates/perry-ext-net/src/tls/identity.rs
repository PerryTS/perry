//! The certificates and keys of a SecureContext: `cert` with `key`, encrypted
//! or not, and `pfx`.

use std::sync::Arc;

use perry_x509::kdf_limits::{check_iterations, check_kdf};
use pkcs5::der::{Decode, Encode, Reader, SliceReader, asn1::OctetStringRef};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use rustls::sign::CertifiedKey;
use rustls::{SignatureAlgorithm, SignatureScheme};

use super::permissive;
use crate::server_tls::OptionError;

/// PEM texts without encryption.
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct Identity {
    /// A key for each type of `cert`.
    pub key: Vec<Vec<u8>>,
    /// Chains, of which the last of each type counts.
    pub cert: Vec<Vec<u8>>,
    /// The other certificates of each `pfx`, which Node trusts beside `ca`.
    pub issuers: Vec<Vec<u8>>,
}

/// OpenSSL's current certificate, the only one that Node takes of a context
/// which a name selects.
#[derive(Debug)]
pub(crate) enum Current {
    Nothing,
    OnlyCertificate,
    Pair(Arc<CertifiedKey>),
}

const PRIVATE_KEY: &str = "PRIVATE KEY";
const CERTIFICATE: &str = "CERTIFICATE";

impl Identity {
    /// What the `context` of a SecureContext holds.
    ///
    /// # Safety
    /// `context` is a live JS value.
    pub(crate) unsafe fn read(context: f64) -> Result<Self, OptionError> {
        let scope = perry_ffi::TransientRootScope::enter();
        let context = scope.root_nanbox(context);
        // SAFETY: every value read is used before the next allocation.
        let list = |name| unsafe {
            super::material_list(perry_ffi::runtime_get(context.get(), name)).unwrap_or_default()
        };
        let mut identity = Self {
            key: Vec::new(),
            cert: list(b"cert"),
            issuers: Vec::new(),
        };
        let passphrases = list(b"keyPassphrases");
        for (index, key) in list(b"key").into_iter().enumerate() {
            let passphrase = passphrases.get(index).map_or(&[][..], Vec::as_slice);
            identity.key.push(decrypted(key, passphrase)?);
        }
        let passphrases = list(b"pfxPassphrases");
        for (index, pfx) in list(b"pfx").into_iter().enumerate() {
            let passphrase = passphrases.get(index).map_or(&[][..], Vec::as_slice);
            identity.add_pfx(&from_hex(&pfx), &String::from_utf8_lossy(passphrase))?;
        }
        Ok(identity)
    }

    fn add_pfx(&mut self, der: &[u8], passphrase: &str) -> Result<(), OptionError> {
        let plain = |text: &str| ("", text.to_owned());
        let pfx = p12::PFX::parse(der).map_err(|_| plain("not enough data"))?;
        let refused = || plain("mac verify failure");
        let p12::ContentInfo::Data(contents) = &pfx.auth_safe else {
            return Err(plain("content type not data"));
        };
        let contents = decrypted_contents(contents, passphrase).ok_or_else(refused)?;
        let pfx = p12::PFX {
            auth_safe: p12::ContentInfo::Data(contents),
            ..pfx
        };
        let mut certificates = pfx.cert_x509_bags(passphrase).map_err(|_| refused())?;
        let keys = pfx_private_keys(&pfx, passphrase).ok_or_else(refused)?;
        let Some(key) = keys.into_iter().next() else {
            return Err(plain("Unable to load private key from PFX data"));
        };
        let key = pem(PRIVATE_KEY, &key);
        // The certificates come in any order; the first of a chain is the key's.
        let own = certificates.iter().position(|certificate| {
            let one = [pem(CERTIFICATE, certificate)];
            certified_keys(&one, std::slice::from_ref(&key)).is_ok_and(|(keys, _)| !keys.is_empty())
        });
        certificates.swap(
            0,
            own.ok_or_else(|| plain("Unable to load PFX certificate"))?,
        );
        let chain: Vec<_> = certificates.iter().map(|it| pem(CERTIFICATE, it)).collect();
        self.cert.push(chain.concat());
        self.issuers.extend(chain.into_iter().skip(1));
        self.key.push(key);
        Ok(())
    }
}

/// Ends at the first pair that is not hexadecimal, as `Buffer.from` does.
pub(crate) fn from_hex(text: &[u8]) -> Vec<u8> {
    let digit = |it: u8| (it as char).to_digit(16).map(|it| it as u8);
    let pairs = text.as_chunks::<2>().0.iter();
    pairs
        .map_while(|it| Some(digit(it[0])? << 4 | digit(it[1])?))
        .collect()
}

fn pem(label: &str, der: &[u8]) -> Vec<u8> {
    use perry_codec::base64::Engine;
    let text = perry_codec::base64::engine::general_purpose::STANDARD.encode(der);
    format!("-----BEGIN {label}-----\n{text}\n-----END {label}-----\n").into_bytes()
}

/// The PEM text of a key, decrypted when it is an encrypted PKCS#8.
fn decrypted(key: Vec<u8>, passphrase: &[u8]) -> Result<Vec<u8>, OptionError> {
    const BEGIN: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----";
    let text = String::from_utf8_lossy(&key);
    if text.contains("Proc-Type: 4,ENCRYPTED") {
        return Err((
            "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
            "Perry does not support a TLS key in the old encrypted format; \
             \"openssl pkcs8 -topk8\" converts it"
                .into(),
        ));
    }
    let Some((_, rest)) = text.split_once(BEGIN) else {
        return Ok(key);
    };
    let unsupported = || {
        (
            "ERR_OSSL_UNSUPPORTED",
            "error:1E08010C:DECODER routines::unsupported".to_owned(),
        )
    };
    use perry_codec::base64::Engine;
    let body: String = rest
        .split("-----")
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    let der = perry_codec::base64::engine::general_purpose::STANDARD.decode(body);
    let der = der.map_err(|_| unsupported())?;
    // EncryptedPrivateKeyInfo: the algorithm and the encrypted octets.
    let parsed = SliceReader::new(&der).and_then(|mut reader| {
        reader.sequence(|reader| {
            let scheme = pkcs5::EncryptionScheme::decode(reader)?;
            Ok::<_, pkcs5::der::Error>((scheme, <&OctetStringRef>::decode(reader)?.as_bytes()))
        })
    });
    let (scheme, data) = parsed.map_err(|_| unsupported())?;
    if let Some(pbes2) = scheme.pbes2() {
        check_kdf(&pbes2.kdf).map_err(|(message, code)| (code, message.to_owned()))?;
    }
    match scheme.decrypt(passphrase, data) {
        Ok(der) => Ok(pem(PRIVATE_KEY, &der)),
        Err(pkcs5::Error::DecryptFailed) => Err((
            "ERR_OSSL_BAD_DECRYPT",
            "error:1C800064:Provider routines::bad decrypt".into(),
        )),
        Err(_) => Err(unsupported()),
    }
}

/// What `algorithm` encrypts in a PKCS#12 file. `None` for a wrong passphrase, a
/// derivation out of OpenSSL's limits, and an algorithm that is not known.
fn decrypted_part(
    algorithm: &p12::AlgorithmIdentifier,
    data: &[u8],
    passphrase: &str,
) -> Option<Vec<u8>> {
    use p12::AlgorithmIdentifier::*;
    match algorithm {
        PbeWithSHAAnd3KeyTripleDESCBC(it) | PbewithSHAAnd40BitRC2CBC(it) => {
            check_iterations(it.iterations).ok()?;
            let units = passphrase.encode_utf16().chain([0]);
            let password: Vec<u8> = units.flat_map(u16::to_be_bytes).collect();
            algorithm.decrypt_pbe(data, &password)
        }
        OtherAlg(it) if it.algorithm_type.to_string() == "1.2.840.113549.1.5.13" => {
            let parameters = pkcs5::pbes2::Parameters::from_der(it.params.as_deref()?).ok()?;
            check_kdf(&parameters.kdf).ok()?;
            parameters.decrypt(passphrase.as_bytes(), data).ok()
        }
        _ => None,
    }
}

/// The parts of a PKCS#12 file with each encrypted one in its plain form, so
/// that `p12`, which reads them next, derives no key.
fn decrypted_contents(contents: &[u8], passphrase: &str) -> Option<Vec<u8>> {
    use p12::ContentInfo;
    let mut plain = Vec::new();
    for content in Vec::<pkcs5::der::Any>::from_der(contents).ok()? {
        plain.push(match ContentInfo::from_der(&content.to_der().ok()?).ok()? {
            ContentInfo::EncryptedData(it) => {
                let info = it.encrypted_content_info;
                let algorithm = &info.content_encryption_algorithm;
                let data = decrypted_part(algorithm, &info.encrypted_content, passphrase)?;
                pkcs5::der::Any::from_der(&ContentInfo::Data(data).to_der()).ok()?
            }
            _ => content,
        });
    }
    plain.to_der().ok()
}

/// `None` for a wrong passphrase, and for a key out of the limits.
fn pfx_private_keys(pfx: &p12::PFX, passphrase: &str) -> Option<Vec<Vec<u8>>> {
    let bags = pfx.bags(passphrase).ok()?;
    bags.iter()
        .filter_map(|bag| match &bag.bag {
            p12::SafeBagKind::Pkcs8ShroudedKeyBag(it) => Some(it),
            _ => None,
        })
        .map(|it| decrypted_part(&it.encryption_algorithm, &it.encrypted_data, passphrase))
        .collect()
}

/// As OpenSSL keeps them: a certificate of each type, and the keys that fit.
/// A key without a certificate of its type is ignored. The second result is
/// what the last key, or without keys the last certificate, points to.
pub(crate) fn certified_keys(
    certs: &[Vec<u8>],
    keys: &[Vec<u8>],
) -> Result<(Vec<Arc<CertifiedKey>>, Current), OptionError> {
    let invalid = |text: &str| ("ERR_SSL_CTX_USE_CERTIFICATE_CHAIN", text.to_owned());
    let mut chains = Vec::new();
    for pem in certs {
        let chain: Vec<_> = CertificateDer::pem_slice_iter(pem).flatten().collect();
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
    let mut pairs = Vec::new();
    for pem in keys {
        let Ok(key) = PrivateKeyDer::from_pem_slice(pem) else {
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
        pairs.push(Arc::new(certified));
        current = Current::Pair(pairs[pairs.len() - 1].clone());
    }
    pairs.sort_by_key(|it| match it.key.algorithm() {
        SignatureAlgorithm::ECDSA => 0,
        SignatureAlgorithm::RSA => 2,
        _ => 1,
    });
    Ok((pairs, current))
}
/// The client's side: the key that fits what the server verifies.
#[derive(Debug)]
pub(super) struct ClientKeys(pub Vec<Arc<CertifiedKey>>);

impl rustls::client::ResolvesClientCert for ClientKeys {
    fn resolve(
        &self,
        _root_hint_subjects: &[&[u8]],
        schemes: &[SignatureScheme],
    ) -> Option<Arc<CertifiedKey>> {
        let fits = |it: &&Arc<CertifiedKey>| it.key.choose_scheme(schemes).is_some();
        self.0.iter().find(fits).cloned()
    }

    fn has_certs(&self) -> bool {
        !self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_codec::base64::Engine;

    macro_rules! fixture {
        ($name:literal) => {
            include_bytes!(concat!(
                "../../../../tests/parity/node-suite/tls/fixtures/",
                $name
            ))
        };
    }

    fn agent(text: &str) -> Vec<u8> {
        let compact: String = text.split_whitespace().collect();
        let decoded = perry_codec::base64::engine::general_purpose::STANDARD.decode(compact);
        decoded.unwrap()
    }

    fn name(identity: &Identity) -> Option<String> {
        let (keys, _) = certified_keys(&identity.cert, &identity.key).unwrap();
        crate::certificate_common_name(&keys[0].cert[0])
    }

    #[test]
    fn a_pfx_gives_its_certificate_and_key() {
        // Two with the old encryption, and one with that of OpenSSL 3.
        for (pfx, passphrase, expected) in [
            (
                agent(include_str!("../../tests/fixtures/agent1.pfx.b64")),
                "sample",
                "agent1",
            ),
            (
                agent(include_str!("../../tests/fixtures/agent10.pfx.b64")),
                "sample",
                "agent10.example.com",
            ),
            (
                fixture!("client-identity.pfx").to_vec(),
                "secret",
                "localhost",
            ),
        ] {
            let mut identity = Identity::default();
            identity.add_pfx(&pfx, passphrase).unwrap();
            assert_eq!(name(&identity).as_deref(), Some(expected));
            let refused = Identity::default().add_pfx(&pfx, "other").unwrap_err();
            assert_eq!(refused.1, "mac verify failure", "{expected}");
        }
        let refused = Identity::default().add_pfx(b"text", "").unwrap_err();
        assert_eq!(refused.1, "not enough data");
    }

    /// An encrypted key with this derivation, whose content is no key.
    fn with_kdf(kdf: pkcs5::pbes2::Kdf) -> Vec<u8> {
        let mut parameters = pkcs5::pbes2::Parameters::generate_scrypt_aes256cbc(
            pkcs5::scrypt::Params::new(1, 1, 1).unwrap(),
            &[1; 8],
            [2; 16],
        )
        .unwrap();
        parameters.kdf = kdf;
        let mut content = pkcs5::EncryptionScheme::from(parameters).to_der().unwrap();
        content.extend(OctetStringRef::new(&[0; 16]).unwrap().to_der().unwrap());
        let der = [&[0x30, content.len() as u8], &content[..]].concat();
        assert!(content.len() < 128);
        pem("ENCRYPTED PRIVATE KEY", &der)
    }

    #[test]
    fn an_encrypted_key_has_openssls_limits() {
        use pkcs5::pbes2::{Kdf, Pbkdf2Params, ScryptParams};
        let scrypt = |n, r, p| {
            let numbers = pkcs5::scrypt::Params::new(1, 1, 1).unwrap();
            let mut it = ScryptParams::from_params_and_salt(numbers, &[1; 8]).unwrap();
            (it.cost_parameter, it.block_size, it.parallelization) = (n, r, p);
            Kdf::Scrypt(it)
        };
        let pbkdf2 = |count| {
            let mut it = Pbkdf2Params::hmac_sha256(1, &[1; 8]).unwrap();
            it.iteration_count = count;
            Kdf::Pbkdf2(it)
        };
        for (kdf, expected) in [
            (scrypt(0, 8, 1), "ERR_OSSL_EVP_ILLEGAL_SCRYPT_PARAMETERS"),
            (scrypt(3, 8, 1), "ERR_OSSL_EVP_ILLEGAL_SCRYPT_PARAMETERS"),
            (scrypt(1 << 20, 8, 1), "ERR_OSSL_EVP_MEMORY_LIMIT_EXCEEDED"),
            (scrypt(1 << 40, 8, 1), "ERR_OSSL_EVP_MEMORY_LIMIT_EXCEEDED"),
            (scrypt(2, 8, 1), "ERR_OSSL_BAD_DECRYPT"),
            (pbkdf2(0), "ERR_OSSL_INVALID_ITERATION_COUNT"),
            (pbkdf2(1), "ERR_OSSL_BAD_DECRYPT"),
        ] {
            assert_eq!(decrypted(with_kdf(kdf), b"s").unwrap_err().0, expected);
        }
    }

    #[test]
    fn a_pfx_has_openssls_limits() {
        let pfx = p12::PFX::new(b"cert", b"key", None, "s", "name").unwrap();
        let contents = pfx.auth_safe.data(b"").unwrap();
        assert!(decrypted_contents(&contents, "s").is_some());
        assert_eq!(pfx_private_keys(&pfx, "s").unwrap(), [b"key"]);
        for iterations in [0, 1 << 31, u64::MAX] {
            let algorithm =
                p12::AlgorithmIdentifier::PbeWithSHAAnd3KeyTripleDESCBC(p12::Pkcs12PbeParams {
                    salt: vec![1; 8],
                    iterations,
                });
            assert!(decrypted_part(&algorithm, &[0; 16], "s").is_none());
        }
    }

    #[test]
    fn an_encrypted_key_needs_its_passphrase() {
        let locked = fixture!("client-encrypted-key.pem").to_vec();
        let identity = Identity {
            key: vec![decrypted(locked.clone(), b"secret").unwrap()],
            cert: vec![fixture!("localhost-cert.pem").to_vec()],
            ..Identity::default()
        };
        assert_eq!(name(&identity).as_deref(), Some("localhost"));
        for wrong in [&b"other"[..], b""] {
            let (code, _) = decrypted(locked.clone(), wrong).unwrap_err();
            assert_eq!(code, "ERR_OSSL_BAD_DECRYPT");
        }
        let old = b"-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n".to_vec();
        let (code, _) = decrypted(old, b"secret").unwrap_err();
        assert_eq!(code, "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM");
    }

    #[test]
    fn a_pem_text_may_hold_other_blocks_and_words() {
        let block = |label: &str, der: &[u8]| {
            let text = perry_codec::base64::engine::general_purpose::STANDARD.encode(der);
            format!("words\n-----BEGIN {label}-----\r\n{text}\n-----END {label}-----\n")
                .into_bytes()
        };
        let cert = fixture!("localhost-cert.pem").as_slice();
        let pkcs8 = fixture!("localhost-key.pem").as_slice();
        let der = PrivateKeyDer::from_pem_slice(pkcs8).unwrap();
        // The headers of PKCS#8 before the PKCS#1 and the SEC1 key.
        let pkcs1 = block("RSA PRIVATE KEY", &der.secret_der()[26..]);
        let curve = &ring::signature::ECDSA_P256_SHA256_ASN1_SIGNING;
        let random = ring::rand::SystemRandom::new();
        let ecdsa = ring::signature::EcdsaKeyPair::generate_pkcs8(curve, &random).unwrap();
        let sec1 = block("EC PRIVATE KEY", &ecdsa.as_ref()[29..]);
        let unknown = block("ENCRYPTED PRIVATE KEY", b"other");

        let chain = [&unknown, cert, b"words\n", pkcs8, cert].concat();
        for key in [pkcs8, &pkcs1, &[&unknown, cert, &pkcs1, &sec1].concat()] {
            let (keys, _) = certified_keys(std::slice::from_ref(&chain), &[key.to_vec()]).unwrap();
            assert_eq!((keys.len(), keys[0].cert.len()), (1, 2));
        }
        // Read, and left out: no certificate is of its type.
        let (keys, _) = certified_keys(&[chain], &[sec1]).unwrap();
        assert!(keys.is_empty());

        let cut = |pem: &[u8]| pem[..pem.len() / 2].to_vec();
        for bad in [
            cut(pkcs8),
            block("PRIVATE KEY", b"")[..30].to_vec(),
            unknown,
            cert.to_vec(),
        ] {
            let (code, _) = certified_keys(&[cert.to_vec()], &[bad]).unwrap_err();
            assert_eq!(code, "ERR_OSSL_UNSUPPORTED");
        }
        // A certificate after a broken block still counts.
        let broken = [
            &b"-----BEGIN CERTIFICATE-----\n*\n-----END CERTIFICATE-----\n"[..],
            cert,
        ]
        .concat();
        assert_eq!(certified_keys(&[broken], &[]).unwrap().0.len(), 0);
        let (code, text) = certified_keys(&[cut(cert)], &[]).unwrap_err();
        assert_eq!(
            (code, text.as_str()),
            (
                "ERR_SSL_CTX_USE_CERTIFICATE_CHAIN",
                "empty certificate chain"
            )
        );
    }
}
