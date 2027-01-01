//! The key a key argument holds, and what it can do.
use super::rsa_pss::{self, ASYM_RSA_PSS, PssKey};
use super::*;

pub(super) const UNSUPPORTED_OPERATION: KeyRefusal = (
    "Unsupported crypto operation",
    "ERR_CRYPTO_UNSUPPORTED_OPERATION",
);
pub(super) const NOT_FOR_THIS_KEY: KeyRefusal = (
    "error:03000096:digital envelope routines::operation not supported for this keytype",
    "ERR_OSSL_EVP_OPERATION_NOT_SUPPORTED_FOR_THIS_KEYTYPE",
);
pub(super) const TOO_LARGE_FOR_KEY: KeyRefusal = (
    "error:0200006E:rsa routines::data too large for key size",
    "ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_KEY_SIZE",
);
pub(super) const CONTEXT_UNSUPPORTED: KeyRefusal = (
    "Context parameter is unsupported",
    "ERR_CRYPTO_OPERATION_FAILED",
);
const DIGEST_TOO_BIG: KeyRefusal = (
    "error:02000070:rsa routines::digest too big for rsa key",
    "ERR_OSSL_RSA_DIGEST_TOO_BIG_FOR_RSA_KEY",
);

pub(super) enum PrivateKeyMaterial {
    Rsa(RsaPrivateKey),
    RsaPss(PssKey<RsaPrivateKey>),
    Ec(EcSigningKey),
    Ed25519(ed25519_dalek::SigningKey),
    X25519(Zeroizing<[u8; 32]>),
    Pq(PqAlgorithm, Zeroizing<Vec<u8>>),
}

pub(super) enum PublicKeyMaterial {
    Rsa(RsaPublicKey),
    RsaPss(PssKey<RsaPublicKey>),
    Ec(EcPublicKey),
    Ed25519(ed25519_dalek::VerifyingKey),
    X25519([u8; 32]),
    Pq(PqAlgorithm, Vec<u8>),
}

/// The refusal of `createSign` / `createVerify` for a key that is neither RSA
/// nor EC: one that signs the message itself, or one that does not sign.
fn no_prehash(signs: bool) -> KeyRefusal {
    if signs {
        UNSUPPORTED_OPERATION
    } else {
        NOT_FOR_THIS_KEY
    }
}

impl PrivateKeyMaterial {
    pub(super) fn parse(pem: &str) -> Option<Self> {
        if let Some(key) = parse_ed25519_private_surrogate(pem) {
            Some(Self::Ed25519(key))
        } else if let Some(key) = parse_x25519_private_surrogate(pem) {
            Some(Self::X25519(Zeroizing::new(key)))
        } else if let Some((algorithm, der)) = pq_private_key_from_pem(pem) {
            Some(Self::Pq(algorithm, der))
        } else if let Some(key) = parse_ec_signing_key_pem(pem) {
            Some(Self::Ec(key))
        } else if let Some(key) = rsa_pss::parse_private(pem) {
            Some(Self::RsaPss(key))
        } else {
            parse_rsa_private_key_pem(pem).map(Self::Rsa)
        }
    }

    /// The private key of a key argument. As
    /// [`crypto_key_input_to_private_pem`], it can run getters and throw, and
    /// it throws for a value that holds no private key that Perry can use.
    pub(super) unsafe fn from_argument(value: f64, arg: KeyArg) -> Self {
        let key = {
            let pem = crypto_key_input_to_private_pem(value, arg);
            Self::parse(&pem).ok_or_else(|| key_refusal(&pem))
        };
        key.unwrap_or_else(|refusal| throw_key_refusal(refusal))
    }

    pub(super) fn asym_type(&self) -> u8 {
        match self {
            Self::Rsa(_) => 1,
            Self::RsaPss(_) => ASYM_RSA_PSS,
            Self::Ec(key) => key.asym_type(),
            Self::Ed25519(_) => 3,
            Self::X25519(_) => 4,
            Self::Pq(algorithm, _) => algorithm.asym_type(),
        }
    }

    /// Whether the key signs with a context string.
    pub(super) fn takes_context(&self) -> bool {
        match self {
            Self::Ed25519(_) => true,
            Self::Pq(algorithm, _) => algorithm.is_signature(),
            _ => false,
        }
    }

    /// Whether the key signs at all.
    pub(super) fn signs(&self) -> bool {
        match self {
            Self::X25519(_) => false,
            Self::Pq(algorithm, _) => algorithm.is_signature(),
            _ => true,
        }
    }

    /// The signature of `alg`'s digest of `data`.
    pub(super) fn sign_digest(
        self,
        alg: RsaDigestKind,
        data: &[u8],
        options: &KeyOptions,
    ) -> Result<Vec<u8>, KeyRefusal> {
        match self {
            Self::Ec(key) => key
                .sign(alg, data, options.ieee_p1363)
                .ok_or(UNSUPPORTED_OPERATION),
            Self::Rsa(key) if options.rsa_pss => {
                let salt_len = options.signed_salt_len(alg, &key)?;
                sign_rsa_pss_data(alg, key, data, salt_len).ok_or(TOO_LARGE_FOR_KEY)
            }
            Self::RsaPss(key) => key.sign(alg, data, options),
            Self::Rsa(key) => sign_rsa_data(alg, key, data).ok_or(DIGEST_TOO_BIG),
            key => Err(no_prehash(key.signs())),
        }
    }
}

impl PublicKeyMaterial {
    pub(super) fn parse(pem: &str) -> Option<Self> {
        if let Some(key) = parse_ed25519_public_surrogate(pem) {
            Some(Self::Ed25519(key))
        } else if let Some(key) = parse_x25519_public_surrogate(pem) {
            Some(Self::X25519(key))
        } else if let Some((algorithm, der)) = pq_public_key_from_pem(pem) {
            Some(Self::Pq(algorithm, der))
        } else if let Some(key) = parse_ec_public_key_pem(pem) {
            Some(Self::Ec(key))
        } else if let Some(key) = rsa_pss::parse_public(pem) {
            Some(Self::RsaPss(key))
        } else {
            parse_rsa_public_key_pem(pem).map(Self::Rsa)
        }
    }

    /// [`PrivateKeyMaterial::from_argument`] for the public key, which a
    /// private one also names.
    pub(super) unsafe fn from_argument(value: f64, arg: KeyArg) -> Self {
        Self::from_argument_after(value, arg, || ())
    }

    /// [`Self::from_argument`] with the `check` of [`key_input_pem_after`].
    pub(super) unsafe fn from_argument_after(
        value: f64,
        arg: KeyArg,
        check: impl FnOnce(),
    ) -> Self {
        let key = Self::parse(&crypto_key_input_to_public_pem_after(value, arg, check));
        key.unwrap_or_else(|| throw_key_refusal(UNSUPPORTED_KEY))
    }

    pub(super) fn asym_type(&self) -> u8 {
        match self {
            Self::Rsa(_) => 1,
            Self::RsaPss(_) => ASYM_RSA_PSS,
            Self::Ec(key) => key.asym_type(),
            Self::Ed25519(_) => 3,
            Self::X25519(_) => 4,
            Self::Pq(algorithm, _) => algorithm.asym_type(),
        }
    }

    /// Whether the key signs with a context string.
    pub(super) fn takes_context(&self) -> bool {
        match self {
            Self::Ed25519(_) => true,
            Self::Pq(algorithm, _) => algorithm.is_signature(),
            _ => false,
        }
    }

    /// Whether the key verifies signatures at all.
    pub(super) fn verifies(&self) -> bool {
        match self {
            Self::X25519(_) => false,
            Self::Pq(algorithm, _) => algorithm.is_signature(),
            _ => true,
        }
    }

    /// Whether `signature` signs `alg`'s digest of `data`.
    pub(super) fn verify_digest(
        self,
        alg: RsaDigestKind,
        data: &[u8],
        signature: &[u8],
        options: &KeyOptions,
    ) -> Result<bool, KeyRefusal> {
        match self {
            Self::Ec(key) => Ok(key.verify(alg, data, signature, options.ieee_p1363)),
            Self::Rsa(key) if options.rsa_pss => {
                let salt_len = options.verified_salt_len(alg, &key)?;
                Ok(verify_pss_signature(alg, key, data, signature, salt_len))
            }
            Self::RsaPss(key) => key.verify(alg, data, signature, options),
            Self::Rsa(key) => Ok(RsaPkcs1v15Signature::from_bytes_with_max_len(
                signature,
                RSA_MAX_SIGNATURE_LEN,
            )
            .is_ok_and(|signature| verify_rsa_data(alg, key, data, &signature))),
            key => Err(no_prehash(key.verifies())),
        }
    }
}

/// Whether `signature` is the PSS signature of `alg`'s digest of `data`, with
/// this many bytes of salt or, without a number, with any.
pub(super) fn verify_pss_signature(
    alg: RsaDigestKind,
    key: RsaPublicKey,
    data: &[u8],
    signature: &[u8],
    salt_len: Option<usize>,
) -> bool {
    salt_len <= longest_salt(alg, &key)
        && RsaPssSignature::from_bytes_with_max_len(signature, RSA_MAX_SIGNATURE_LEN)
            .is_ok_and(|signature| verify_rsa_pss_data(alg, key, data, &signature, salt_len))
}
