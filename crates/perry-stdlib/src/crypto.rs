//! Crypto module
//!
//! Native implementation of Node.js crypto module functions.
//!
//! The implementation is split into real Rust submodules so each algorithm
//! family has its own namespace and compilation unit while preserving the
//! public `crypto` module ABI expected by generated runtime bindings.
//!
//! `util` declares shared imports, helpers, and private types that are
//! re-exported only inside this module for sibling shards.
mod certificate;
mod cipher;
mod cipher_modes;
mod dh;
mod dh_groups;
mod dh_math;
mod dh_params;
mod dh_stateless;
mod digest_kind;
pub(crate) mod ec_sign;
mod ecdh;
mod ecdh_curve;
mod ed25519ctx;
mod handles;
mod hash;
mod hash_chain;
mod hash_handles;
mod kdf;
pub(crate) mod key_encoding;
mod key_material;
mod keys;
mod mac;
mod pem_encryption;
mod pkcs12;
mod prime;
mod random;
mod rsa_cipher;
pub(crate) mod rsa_keygen;
pub(crate) mod rsa_pss;
mod sign;
pub(crate) mod unsupported_key;
pub(crate) mod util;
mod uuid;
mod wide_digest;
mod x509;
mod x509_pem;

// Private imports keep sibling modules able to share `pub(super)` helpers.
use self::{
    cipher::*, cipher_modes::*, ec_sign::*, ecdh_curve::*, kdf::*, key_encoding::*,
    key_material::*, keys::*, random::*, rsa_keygen::*, unsupported_key::*, util::*, x509::*,
};

// Public re-exports preserve the parent module surface for FFI entry points.
pub(crate) use self::{certificate::*, dh_stateless::*, prime::*, sign::*};
pub use self::{
    cipher::*, dh::*, ecdh::*, handles::*, hash_chain::*, hash_handles::*, kdf::*, random::*,
    x509::*,
};

#[cfg(test)]
mod argument_reader_tests;
#[cfg(test)]
mod bytes_contract_tests;
#[cfg(test)]
mod zeroize_tests;

/// A crypto value whose methods or properties the runtime dispatches through
/// perry-stdlib's crypto install (a Sign/Verify/ECDH/DiffieHellman/X509
/// handle, a KeyObject, a CryptoKey) installs it at its birth. The install is
/// then linked exactly when a member that can create such a value is, and the
/// generated installer names it only for a program that may resolve crypto
/// members by name (perry `stdlib_installs::member_installer_callees`).
#[inline]
pub(crate) fn install_at_birth() {
    crate::common::feature_hooks::js_stdlib_install_crypto();
}
