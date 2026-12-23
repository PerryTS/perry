use super::*;

pub struct SignHandle {
    pub(super) alg: RsaDigestKind,
    pub(super) data: std::sync::Mutex<Vec<u8>>,
    /// #2963 — set once `.sign()` has run terminally. Node invalidates the
    /// handle after the first `sign`; subsequent `update`/`sign` calls throw
    /// `Error [ERR_CRYPTO_INVALID_STATE]: Not initialised`.
    pub(super) finalized: std::sync::atomic::AtomicBool,
}

pub struct VerifyHandle {
    pub(super) alg: RsaDigestKind,
    pub(super) data: std::sync::Mutex<Vec<u8>>,
    /// #2963 — set once `.verify()` has run terminally (see `SignHandle`).
    pub(super) finalized: std::sync::atomic::AtomicBool,
}

pub struct EcdhHandle {
    pub(super) curve: super::ecdh_curve::EcdhCurve,
    pub(super) keys: std::sync::Mutex<EcdhKeys>,
}

/// `setPublicKey` can leave a public point that is not the private key's.
#[derive(Default)]
pub(super) struct EcdhKeys {
    /// A valid scalar at the curve's width.
    pub(super) private: Option<Zeroizing<Vec<u8>>>,
    /// An uncompressed point.
    pub(super) public: Option<Vec<u8>>,
}

pub struct DiffieHellmanHandle {
    pub(super) prime: Vec<u8>,
    pub(super) generator: Vec<u8>,
    /// A `DiffieHellmanGroup`, which has no key setters.
    pub(super) is_group: bool,
    pub(super) verify_error: std::sync::OnceLock<u32>,
    pub(super) keys: std::sync::Mutex<DhKeys>,
}

/// Integers without leading zeros, so zero is empty.
#[derive(Default)]
pub(super) struct DhKeys {
    pub(super) private: Option<Zeroizing<Vec<u8>>>,
    pub(super) public: Option<Vec<u8>>,
}

// ───────────────────────────────────────────────────────────────────
// #1367: node:crypto X509Certificate. `new X509Certificate(pem|der)`
// parses the cert and exposes Node's read-only properties. Parsing uses
// RustCrypto's `x509-cert` (the der/spki/const-oid already in the lock).
// ───────────────────────────────────────────────────────────────────
