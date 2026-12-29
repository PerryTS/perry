//! The ECDSA verifications that ring lacks and OpenSSL has: every hash with a
//! P-521 key, and SHA-512 with the smaller curves.

use turnloop_tls::rustls::pki_types::{
    AlgorithmIdentifier, InvalidSignature, SignatureVerificationAlgorithm, alg_id,
};

/// Checks (key, digest, signature); `None` refuses.
type Verify = fn(&[u8], &[u8], &[u8]) -> Option<()>;

#[derive(Debug)]
pub(crate) struct Ecdsa {
    key: AlgorithmIdentifier,
    signature: AlgorithmIdentifier,
    hash: &'static ring::digest::Algorithm,
    verify: Verify,
}

macro_rules! curve {
    ($name:ident) => {
        fn $name(key: &[u8], digest: &[u8], signature: &[u8]) -> Option<()> {
            use $name::ecdsa::{Signature, VerifyingKey, signature::hazmat::PrehashVerifier};
            let key = VerifyingKey::from_sec1_bytes(key).ok()?;
            let signature = Signature::from_der(signature).ok()?;
            key.verify_prehash(digest, &signature).ok()
        }
    };
}
curve!(p256);
curve!(p384);
curve!(p521);

macro_rules! algorithm {
    ($name:ident, $key:ident, $signature:ident, $hash:ident, $verify:ident) => {
        pub(crate) static $name: &dyn SignatureVerificationAlgorithm = &Ecdsa {
            key: alg_id::$key,
            signature: alg_id::$signature,
            hash: &ring::digest::$hash,
            verify: $verify,
        };
    };
}
algorithm!(P256_SHA512, ECDSA_P256, ECDSA_SHA512, SHA512, p256);
algorithm!(P384_SHA512, ECDSA_P384, ECDSA_SHA512, SHA512, p384);
algorithm!(P521_SHA256, ECDSA_P521, ECDSA_SHA256, SHA256, p521);
algorithm!(P521_SHA384, ECDSA_P521, ECDSA_SHA384, SHA384, p521);
algorithm!(P521_SHA512, ECDSA_P521, ECDSA_SHA512, SHA512, p521);

impl SignatureVerificationAlgorithm for Ecdsa {
    fn verify_signature(
        &self,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), InvalidSignature> {
        let digest = ring::digest::digest(self.hash, message);
        (self.verify)(public_key, digest.as_ref(), signature).ok_or(InvalidSignature)
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        self.key
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        self.signature
    }
}

#[cfg(test)]
mod tests;
