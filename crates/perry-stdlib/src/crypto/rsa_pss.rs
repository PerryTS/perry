//! Keys of the type `rsa-pss`: an RSA key whose algorithm names the digests and
//! the least salt of its signatures. Its text is the PKCS#8 or SPKI PEM.
use super::*;
use perry_runtime::fs::validate::throw_type_error_with_code;
use pkcs8::der::pem;

/// The `asymmetric_key_meta` type id.
pub(crate) const ASYM_RSA_PSS: u8 = 14;

const PSS_OID: &[u8] = b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x0a";
const RSA_ALGORITHM: &[u8] = b"\x30\x0d\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01\x05\x00";
const MGF1_OID: &[u8] = b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x08";
/// The salt of a key that names parameters, but not this one.
const DEFAULT_SALT: usize = 20;

const ILLEGAL_PADDING: KeyRefusal = (
    "error:1C8000A5:Provider routines::illegal or unsupported padding mode",
    "ERR_OSSL_ILLEGAL_OR_UNSUPPORTED_PADDING_MODE",
);
const DIGEST_NOT_ALLOWED: KeyRefusal = (
    "error:1C8000AE:Provider routines::digest not allowed",
    "ERR_OSSL_DIGEST_NOT_ALLOWED",
);
const SALT_TOO_SMALL: KeyRefusal = (
    "error:1C8000AC:Provider routines::pss saltlen too small",
    "ERR_OSSL_PSS_SALTLEN_TOO_SMALL",
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PssParams {
    pub(crate) digest: RsaDigestKind,
    pub(crate) mask: RsaDigestKind,
    pub(crate) salt: usize,
}

/// An `rsa-pss` key; one without parameters signs as its caller asks.
pub(crate) struct PssKey<K> {
    pub(crate) key: K,
    pub(crate) params: Option<PssParams>,
}

impl PssParams {
    /// The parameters in the SEQUENCE `der`. `None` for a digest that Perry
    /// does not sign with.
    fn read(der: &[u8]) -> Option<Self> {
        let mut fields = only(der, SEQUENCE)?;
        let mut field = |tag| (fields.first() == Some(&tag)).then(|| take(&mut fields, tag));
        let digest_of = |algorithm: &[u8]| {
            let mut algorithm = only(algorithm, SEQUENCE)?;
            RsaDigestKind::of_oid(take(&mut algorithm, OID)?)
        };
        let digest = match field(0xa0) {
            Some(digest) => digest_of(digest?)?,
            None => RsaDigestKind::Sha1,
        };
        let mask = match field(0xa1) {
            Some(mask) => {
                let mut mask = only(mask?, SEQUENCE)?;
                next(&mut mask).filter(|oid| oid.encoded == MGF1_OID)?;
                digest_of(mask)?
            }
            None => RsaDigestKind::Sha1,
        };
        let salt = match field(0xa2) {
            Some(salt) => {
                let salt = only(salt?, INTEGER)?;
                if salt.is_empty() || salt.len() > 4 || salt[0] >= 0x80 {
                    return None;
                }
                salt.iter().fold(0, |sum, &b| (sum << 8) | usize::from(b))
            }
            None => DEFAULT_SALT,
        };
        Some(Self { digest, mask, salt })
    }

    /// The SEQUENCE of the parameters that are no defaults.
    fn encoded(&self) -> Vec<u8> {
        let algorithm = |digest: RsaDigestKind| {
            let oid = encode(OID, &[&digest.oid()]);
            encode(SEQUENCE, &[&oid, &[0x05, 0]])
        };
        let mut fields = Vec::new();
        if self.digest != RsaDigestKind::Sha1 {
            fields.extend_from_slice(&encode(0xa0, &[&algorithm(self.digest)]));
        }
        if self.mask != RsaDigestKind::Sha1 {
            let mask = encode(SEQUENCE, &[MGF1_OID, &algorithm(self.mask)]);
            fields.extend_from_slice(&encode(0xa1, &[&mask]));
        }
        if self.salt != DEFAULT_SALT {
            let salt = (self.salt as u32).to_be_bytes();
            let zeros = salt.iter().take(3).take_while(|&&byte| byte == 0).count();
            let sign: &[u8] = if salt[zeros] >= 0x80 { &[0] } else { &[] };
            let salt = encode(INTEGER, &[sign, &salt[zeros..]]);
            fields.extend_from_slice(&encode(0xa2, &[&salt]));
        }
        encode(SEQUENCE, &[&fields]).to_vec()
    }

    /// The parameters that the options of `generateKeyPair` ask for.
    pub(super) unsafe fn from_options(options: &perry_runtime::gc::RuntimeHandle) -> Option<Self> {
        let read = |name: &[u8]| {
            let value = object_field_value(options.get_nanbox_f64().to_bits(), name);
            (!value.is_undefined()).then(|| f64::from_bits(value.bits()))
        };
        let digest = |name: &str| {
            let value = read(name.as_bytes())?;
            perry_runtime::validators::validate_string(value, &format!("options.{name}"));
            let text = js_string_bytes(value.to_bits()).unwrap_or_default();
            Some(RsaDigestKind::named(&text).unwrap_or_else(|| {
                let message = format!("Invalid digest: {}", String::from_utf8_lossy(&text));
                drop(text);
                throw_type_error_with_code(&message, "ERR_CRYPTO_INVALID_DIGEST")
            }))
        };
        for (old, new) in [
            (&b"hash"[..], "options.hash"),
            (b"mgf1Hash", "options.mgf1Hash"),
        ] {
            if let Some(value) = read(old) {
                perry_runtime::validators::throw_invalid_arg_value(
                    new,
                    "is no longer supported",
                    &super::mac::inspected(value),
                );
            }
        }
        let salt = read(b"saltLength").map(|value| {
            perry_runtime::validators::validate_int32(value, "options.saltLength", 0, i32::MAX)
        });
        let (digest, mask) = (digest("hashAlgorithm"), digest("mgf1HashAlgorithm"));
        if digest.is_none() && mask.is_none() && salt.is_none() {
            return None;
        }
        let kind = digest.unwrap_or(RsaDigestKind::Sha1);
        Some(Self {
            digest: kind,
            mask: mask.unwrap_or(kind),
            salt: match salt {
                Some(salt) => salt as usize,
                None => digest.map_or(DEFAULT_SALT, RsaDigestKind::output_len),
            },
        })
    }
}

/// `pem` with `algorithm` as its AlgorithmIdentifier, and the one it had. A
/// PKCS#8 key has its version before it.
fn replace_algorithm(pem: &str, algorithm: &[u8]) -> Option<(Zeroizing<String>, Vec<u8>)> {
    let (label, der) = pem::decode_vec(pem.as_bytes()).ok()?;
    let der = Zeroizing::new(der);
    let mut fields = only(&der, SEQUENCE)?;
    let version = match label {
        "PUBLIC KEY" => &[][..],
        PRIVATE_KEY_LABEL => next(&mut fields)?.encoded,
        _ => return None,
    };
    let old = next(&mut fields).filter(|old| old.tag == SEQUENCE)?;
    let der = encode(SEQUENCE, &[version, algorithm, fields]);
    let pem = pem::encode_string(label, pem::LineEnding::LF, &der).ok()?;
    Some((Zeroizing::new(pem), old.encoded.to_vec()))
}

/// The PEM of the RSA key `pem` as an `rsa-pss` key.
pub(super) fn pss_pem(pem: &str, params: Option<&PssParams>) -> Option<Zeroizing<String>> {
    let params = params.map(PssParams::encoded).unwrap_or_default();
    let algorithm = encode(SEQUENCE, &[PSS_OID, &params]);
    replace_algorithm(pem, &algorithm).map(|(pem, _)| pem)
}

/// The key that `parse` reads from the RSA form of the `rsa-pss` key `pem`.
fn parse_pss<K>(pem: &str, parse: impl FnOnce(&str) -> Option<K>) -> Option<PssKey<K>> {
    let (rsa, algorithm) = replace_algorithm(pem, RSA_ALGORITHM)?;
    let params = only(&algorithm, SEQUENCE)?.strip_prefix(PSS_OID)?;
    let params = match params {
        [] => None,
        params => Some(PssParams::read(params)?),
    };
    Some(PssKey {
        key: parse(&rsa)?,
        params,
    })
}

pub(super) fn parse_private(pem: &str) -> Option<PssKey<RsaPrivateKey>> {
    parse_pss(pem, parse_rsa_private_key_pem)
}

/// The public key of a public or a private one.
pub(crate) fn parse_public(pem: &str) -> Option<PssKey<RsaPublicKey>> {
    parse_pss(pem, parse_rsa_public_key_pem)
}

/// The text of the public key of the `rsa-pss` key `pem`.
pub(super) fn public_pem(pem: &str) -> Option<String> {
    let PssKey { key, params } = parse_public(pem)?;
    pss_pem(&rsa_public_key_to_pem(&key)?, params.as_ref()).map(|pem| pem.to_string())
}

impl<K: PublicKeyParts> PssKey<K> {
    /// The salt length to sign or verify with, as OpenSSL checks it against the
    /// key. `Ok(None)` is the one of `options`.
    fn salt_len(
        &self,
        alg: RsaDigestKind,
        options: &KeyOptions,
        signs: bool,
    ) -> Result<Option<usize>, KeyRefusal> {
        let most = longest_salt(alg, &self.key);
        if let Some(params) = &self.params {
            if longest_salt(params.digest, &self.key).is_none_or(|most| most < params.salt) {
                return Err(INVALID_SALT_LEN);
            }
            if params.digest != alg {
                return Err(DIGEST_NOT_ALLOWED);
            }
        }
        if options.padding.is_some_and(|padding| padding != 6) {
            return Err(ILLEGAL_PADDING);
        }
        // With a padding and no length, node asks for the automatic one.
        let asked = options
            .salt_len
            .or(options.rsa_pss.then_some(SALT_LEN_AUTO));
        let Some(params) = &self.params else {
            let own = most.filter(|_| signs && asked.is_none());
            return Ok(own.map(|most| most.min(alg.output_len())));
        };
        if params.mask != alg {
            // The `rsa` crate makes the mask with the digest of the message.
            return Err(UNSUPPORTED_OPERATION);
        }
        match asked {
            None => Ok(Some(params.salt)),
            Some(SALT_LEN_AUTO | SALT_LEN_AUTO_DIGEST_MAX) if signs => Err(INVALID_SALT_LEN),
            Some(SALT_LEN_DIGEST) if alg.output_len() < params.salt => Err(SALT_TOO_SMALL),
            Some(SALT_LEN_MAX) => Ok(most),
            Some(length) if (0..params.salt as i64).contains(&i64::from(length)) => {
                Err(SALT_TOO_SMALL)
            }
            Some(_) => Ok(None),
        }
    }
}

impl PssKey<RsaPrivateKey> {
    pub(super) fn sign(
        self,
        alg: RsaDigestKind,
        data: &[u8],
        options: &KeyOptions,
    ) -> Result<Vec<u8>, KeyRefusal> {
        let salt_len = match self.salt_len(alg, options, true)? {
            Some(length) => length,
            None => options.signed_salt_len(alg, &self.key)?,
        };
        sign_rsa_pss_data(alg, self.key, data, salt_len).ok_or(TOO_LARGE_FOR_KEY)
    }
}

impl PssKey<RsaPublicKey> {
    pub(super) fn verify(
        self,
        alg: RsaDigestKind,
        data: &[u8],
        signature: &[u8],
        options: &KeyOptions,
    ) -> Result<bool, KeyRefusal> {
        let salt_len = match self.salt_len(alg, options, false)? {
            Some(length) => Some(length),
            None => options.verified_salt_len(alg, &self.key)?,
        };
        Ok(verify_pss_signature(
            alg, self.key, data, signature, salt_len,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_are_encoded_as_openssl_encodes_them() {
        use RsaDigestKind::{Sha1, Sha256, Sha512};
        for (digest, mask, salt, der) in [
            (Sha1, Sha1, 20, "3000"),
            (
                Sha256,
                Sha256,
                32,
                "3034a00f300d06096086480165030402010500a11c301a06092a864886f70d010108300d0609608\
                 6480165030402010500a203020120",
            ),
            (
                Sha256,
                Sha256,
                300,
                "3035a00f300d06096086480165030402010500a11c301a06092a864886f70d010108300d0609608\
                 6480165030402010500a2040202012c",
            ),
            (
                Sha1,
                Sha512,
                20,
                "301ea11c301a06092a864886f70d010108300d06096086480165030402030500",
            ),
        ] {
            let params = PssParams { digest, mask, salt };
            let encoded = params.encoded();
            assert_eq!(perry_codec::hex::encode(&encoded), der);
            assert_eq!(PssParams::read(&encoded), Some(params));
        }
        let salt = |salt| PssParams {
            digest: Sha1,
            mask: Sha1,
            salt,
        };
        for length in [0, 127, 128, 255, 256, 65535, i32::MAX as usize] {
            let params = salt(length);
            assert_eq!(PssParams::read(&params.encoded()), Some(params));
        }
        assert_eq!(
            PssParams::read(&[0x30, 0x05, 0xa2, 0x03, 0x02, 0x01, 0xff]),
            None
        );
    }

    #[test]
    fn a_private_key_names_its_public_one() {
        let key = generate_rsa_key(512, 65537).unwrap();
        let rsa = rsa::pkcs8::EncodePrivateKey::to_pkcs8_pem(&key, Default::default()).unwrap();
        let params = PssParams {
            digest: RsaDigestKind::Sha256,
            mask: RsaDigestKind::Sha256,
            salt: 10,
        };
        for params in [None, Some(params)] {
            let private = pss_pem(&rsa, params.as_ref()).unwrap();
            let read = parse_private(&private).unwrap();
            assert!(read.key == key && read.params == params);
            let public = public_pem(&private).unwrap();
            assert!(public.starts_with("-----BEGIN PUBLIC KEY-----"));
            let read = parse_public(&public).unwrap();
            assert!(read.key == RsaPublicKey::from(&key) && read.params == params);
            assert_eq!(public_pem(&public).unwrap(), public);
        }
        assert!(parse_private(&rsa).is_none());
    }
}
