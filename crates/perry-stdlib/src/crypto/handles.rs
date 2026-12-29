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

/// The prototype a program reads from the node:crypto class `export`.
fn class_prototype(export: extern "C" fn(i32) -> f64) -> f64 {
    unsafe extern "C" {
        fn js_nm_install_crypto();
    }
    // A named import can create an object without installing the module's
    // constructors, which give a prototype its parent.
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| unsafe { js_nm_install_crypto() });
    perry_runtime::object::constructor_prototype_value(export(0))
}

fn is_handle_of<T: Send + Sync + 'static>(handle: i64) -> bool {
    crate::common::with_handle::<T, _, _>(handle, |_| ()).is_some()
}

/// The prototype of an `X509Certificate` handle.
pub unsafe fn certificate_prototype(handle: i64) -> Option<f64> {
    is_handle_of::<X509Handle>(handle)
        .then(|| class_prototype(perry_runtime::object::x509_certificate_export_value))
}

/// The prototype of a signing or key agreement handle. A program calls their
/// methods in loops, so a method call does not ask for it.
pub unsafe fn handle_prototype(handle: i64) -> Option<f64> {
    use perry_runtime::object as exports;
    let export = if is_handle_of::<SignHandle>(handle) {
        exports::sign_export_value
    } else if is_handle_of::<VerifyHandle>(handle) {
        exports::verify_export_value
    } else if is_handle_of::<EcdhHandle>(handle) {
        exports::ecdh_export_value
    } else if crate::common::with_handle(handle, |dh: &DiffieHellmanHandle| dh.is_group)? {
        exports::diffie_hellman_group_export_value
    } else {
        exports::diffie_hellman_export_value
    };
    Some(class_prototype(export))
}

// ───────────────────────────────────────────────────────────────────
// #1367: node:crypto X509Certificate. `new X509Certificate(pem|der)`
// parses the cert and exposes Node's read-only properties. Parsing uses
// RustCrypto's `x509-cert` (the der/spki/const-oid already in the lock).
// ───────────────────────────────────────────────────────────────────
