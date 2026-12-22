use super::ec_sign::{
    parse_ec_public_key_pem, parse_ec_signing_key_pem, EcPublicKey, EcSigningKey,
};
use super::ecdh_curve::EcdhCurve;
pub(super) use crate::common::handle::{get_handle_mut, register_handle, Handle};
pub(super) use aes::{Aes128, Aes192, Aes256};
pub(super) use cbc::{
    cipher::{
        block_padding::{NoPadding, Pkcs7},
        BlockModeDecrypt, BlockModeEncrypt, KeyIvInit,
    },
    Decryptor, Encryptor,
};
pub(super) use ecb::cipher::{
    block_padding::{NoPadding as EcbNoPadding, Pkcs7 as EcbPkcs7},
    KeyInit as EcbKeyInit,
};
pub(super) use hkdf::Hkdf;
pub(super) use md5::{Digest as Md5Digest, Md5};
pub(super) use num_bigint::BigUint as RsaBigUint;
pub(super) use p256::ecdsa::SigningKey as P256EcdsaSigningKey;
pub(super) use p256::elliptic_curve::sec1::ToSec1Point;
pub(super) use perry_base64::Engine as _;
pub(super) use perry_runtime::{
    js_object_alloc, js_object_get_field_by_name, js_object_set_field_by_name,
    js_string_from_bytes, JSValue, ObjectHeader, StringHeader,
};
pub(super) use rand::{Rng, RngExt};
pub(super) use rsa::pkcs1v15::{Pkcs1v15Sign, Signature as RsaPkcs1v15Signature};
pub(super) use rsa::pss::{
    Signature as RsaPssSignature, SigningKey as RsaPssSigningKey,
    VerifyingKey as RsaPssVerifyingKey,
};
pub(super) use rsa::sha2::{Sha256 as RsaSha256, Sha384 as RsaSha384, Sha512 as RsaSha512};
pub(super) use rsa::signature::{RandomizedSigner, SignatureEncoding, Verifier};
pub(super) use rsa::traits::{PrivateKeyParts, PublicKeyParts};
pub(super) use rsa::Oaep;
pub(super) use rsa::{BoxedUint, PrivateKey as RsaPrivateKey, PublicKey as RsaPublicKey};
pub(super) use sha1::Sha1;
pub(super) use sha2::{Digest as Sha256Digest, Sha224, Sha256, Sha384, Sha512, Sha512_256};
// SHAKE128/256 moved out of `sha3`'s root into the separate `shake` crate
// as of sha3 0.12 (RustCrypto/hashes#869).
pub(super) use shake::{ExtendableOutput, Shake128, Shake256, XofReader};
pub(crate) use zeroize::Zeroizing;

#[cfg(test)]
pub(super) fn b2c_sabotage(fault: &str) -> bool {
    std::env::var("PERRY_B2C_SABOTAGE").ok().as_deref() == Some(fault)
}

pub(super) use crate::common::bytes_from_header as string_from_header;

/// Copy a byte value through the scoped API, or read a crypto string argument.
pub(super) unsafe fn bytes_from_ptr(ptr: i64) -> Vec<u8> {
    let addr = ptr as usize;
    if addr < 0x1000 {
        return Vec::new();
    }
    if perry_runtime::buffer::is_registered_buffer(addr)
        || perry_runtime::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some()
    {
        let data = perry_runtime::buffer::bytes::no_gc(|scope| {
            perry_runtime::buffer::bytes::bytes(
                f64::from_bits(JSValue::pointer(addr as *const u8).bits()),
                scope,
            )
            .map(<[u8]>::to_vec)
            .unwrap_or_default()
        });
        #[cfg(test)]
        let data = if b2c_sabotage("crypto_borrow") && !data.is_empty() {
            let mut data = data;
            data[0] ^= 0xff;
            data
        } else {
            data
        };
        return data;
    }
    // Fall back to StringHeader layout — the common case for literal
    // strings passed to crypto functions.
    let hdr = ptr as *const StringHeader;
    let len = (*hdr).byte_len as usize;
    let data = (hdr as *const u8).add(std::mem::size_of::<StringHeader>());
    std::slice::from_raw_parts(data, len).to_vec()
}

/// [`bytes_from_ptr`] for an argument that carries key material: the native
/// copy is cleared when it drops.
pub(super) unsafe fn secret_bytes_from_ptr(ptr: i64) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(bytes_from_ptr(ptr))
}

/// Allocate a new Buffer, copy `bytes` into it, return the registered pointer.
pub(super) unsafe fn alloc_buffer_from_slice(
    bytes: &[u8],
) -> *mut perry_runtime::buffer::BufferHeader {
    #[cfg(test)]
    let bytes = if b2c_sabotage("crypto_output") && !bytes.is_empty() {
        &bytes[..bytes.len() - 1]
    } else {
        bytes
    };
    JSValue::from_bits(
        perry_runtime::buffer::bytes::from_slice(
            perry_runtime::buffer::bytes::Brand::Buffer,
            bytes,
        )
        .to_bits(),
    )
    .as_pointer::<perry_runtime::buffer::BufferHeader>()
    .cast_mut()
}

#[derive(Clone, Copy)]
pub(crate) enum RsaDigestKind {
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
}

/// DER `DigestInfo` prefix for SHA-1 in an RSASSA-PKCS1-v1_5 signature. The
/// `sha1` build the RSA helpers use has no `AssociatedOid`, so
/// `Pkcs1v15Sign::new::<Sha1>()` is unavailable; spell the prefix out.
const SHA1_DIGEST_INFO_PREFIX: [u8; 15] = [
    0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14,
];

impl RsaDigestKind {
    /// The message digest Node's `createSign(alg)` / `crypto.sign(alg, …)`
    /// signs over.
    pub(crate) fn digest(self, data: &[u8]) -> Vec<u8> {
        use rsa::sha2::Digest as _;
        match self {
            RsaDigestKind::Sha1 => Sha1::digest(data).to_vec(),
            RsaDigestKind::Sha224 => rsa::sha2::Sha224::digest(data).to_vec(),
            RsaDigestKind::Sha256 => RsaSha256::digest(data).to_vec(),
            RsaDigestKind::Sha384 => RsaSha384::digest(data).to_vec(),
            RsaDigestKind::Sha512 => RsaSha512::digest(data).to_vec(),
        }
    }

    fn output_len(self) -> usize {
        match self {
            RsaDigestKind::Sha1 => 20,
            RsaDigestKind::Sha224 => 28,
            RsaDigestKind::Sha256 => 32,
            RsaDigestKind::Sha384 => 48,
            RsaDigestKind::Sha512 => 64,
        }
    }

    fn pkcs1v15_scheme(self) -> Pkcs1v15Sign {
        match self {
            RsaDigestKind::Sha1 => Pkcs1v15Sign {
                hash_len: Some(20),
                prefix: SHA1_DIGEST_INFO_PREFIX.to_vec().into_boxed_slice(),
            },
            RsaDigestKind::Sha224 => Pkcs1v15Sign::new::<rsa::sha2::Sha224>(),
            RsaDigestKind::Sha256 => Pkcs1v15Sign::new::<RsaSha256>(),
            RsaDigestKind::Sha384 => Pkcs1v15Sign::new::<RsaSha384>(),
            RsaDigestKind::Sha512 => Pkcs1v15Sign::new::<RsaSha512>(),
        }
    }
}

pub(super) fn normalize_sign_algorithm(algorithm: &[u8]) -> Option<RsaDigestKind> {
    let alg = std::str::from_utf8(algorithm)
        .unwrap_or("")
        .to_ascii_lowercase();
    match alg.as_str() {
        // Node's `getHashes()` spellings, case-insensitive (#11447 follow-up:
        // SHA-1 and SHA-224 returned `undefined` from `createSign`).
        "rsa-sha1" | "rsa-sha1-2" | "sha1" | "sha1withrsaencryption" => Some(RsaDigestKind::Sha1),
        "rsa-sha224" | "sha224" | "sha224withrsaencryption" => Some(RsaDigestKind::Sha224),
        "rsa-sha256" | "sha256" | "sha256withrsaencryption" => Some(RsaDigestKind::Sha256),
        "rsa-sha384" | "sha384" | "sha384withrsaencryption" => Some(RsaDigestKind::Sha384),
        "rsa-sha512" | "sha512" | "sha512withrsaencryption" => Some(RsaDigestKind::Sha512),
        _ => None,
    }
}

pub(crate) fn parse_rsa_private_key_pem(pem: &str) -> Option<RsaPrivateKey> {
    use rsa::pkcs1::DecodeRsaPrivateKey;
    use rsa::pkcs8::DecodePrivateKey;

    RsaPrivateKey::from_pkcs8_pem(pem)
        .or_else(|_| RsaPrivateKey::from_pkcs1_pem(pem))
        .ok()
}

const PRIVATE_KEY_LABEL: &str = "PRIVATE KEY";
const ENCRYPTED_PRIVATE_KEY_LABEL: &str = "ENCRYPTED PRIVATE KEY";

/// The PKCS#8 PEM inside an `ENCRYPTED PRIVATE KEY` PEM, or `None` when the
/// passphrase does not open it.
fn decrypt_private_pem(pem: &str, passphrase: &[u8]) -> Option<String> {
    use pkcs8::der::pem;
    let (_, der) = pem::decode_vec(pem.as_bytes()).ok()?;
    let key = rsa::pkcs8::EncryptedPrivateKeyInfoRef::try_from(der.as_slice())
        .ok()?
        .decrypt(passphrase)
        .ok()?;
    pem::encode_string(PRIVATE_KEY_LABEL, pem::LineEnding::LF, key.as_bytes()).ok()
}

/// The passphrase an encoding option bag encrypts a private key with, `None`
/// when it asks for no encryption. Any other request throws as node's
/// `parseKeyEncoding` does. `options_name` is node's spelling of the bag.
unsafe fn encryption_passphrase(encoding_bits: u64, options_name: &str) -> Option<Vec<u8>> {
    use perry_runtime::validators::throw_invalid_arg_value;
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let encoding = scope.root_nanbox_f64(f64::from_bits(encoding_bits));
    let field = |name: &[u8]| object_field_value(encoding.get_nanbox_f64().to_bits(), name);
    let refuse = |name: &str, reason: &str, value: JSValue| -> ! {
        let received = super::mac::inspected(f64::from_bits(value.bits()));
        throw_invalid_arg_value(&format!("{options_name}.{name}"), reason, &received)
    };
    let cipher_value = field(b"cipher");
    if cipher_value.is_undefined() || cipher_value.is_null() {
        if field(b"passphrase").is_undefined() {
            return None;
        }
        refuse(
            "cipher",
            "is required when a passphrase is specified",
            cipher_value,
        );
    }
    if !cipher_value.is_any_string() {
        refuse("cipher", "is invalid", cipher_value);
    }
    let cipher = string_from_jsvalue(cipher_value.bits()).unwrap_or_default();
    let value = field(b"passphrase");
    let passphrase = if value.is_any_string() {
        bytes_from_value_bits(value.bits())
    } else {
        super::mac::buffer_source_bytes(f64::from_bits(value.bits()))
    };
    let Some(passphrase) = passphrase else {
        refuse("passphrase", "is invalid", value);
    };
    if !cipher.eq_ignore_ascii_case("aes-256-cbc") {
        perry_runtime::fs::validate::throw_error_with_code(
            "Unknown cipher",
            "ERR_CRYPTO_UNKNOWN_CIPHER",
        );
    }
    Some(passphrase)
}

fn throw_jwk_encryption() -> ! {
    perry_runtime::fs::validate::throw_error_with_code(
        "The selected key encoding jwk does not support encryption.",
        "ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS",
    )
}

/// node's check of `privateKey.export({ format: "jwk" })`: only `passphrase`
/// counts as an encryption request.
pub(crate) unsafe fn refuse_jwk_export_encryption(options_bits: u64) {
    if !object_field_value(options_bits, b"passphrase").is_undefined() {
        throw_jwk_encryption();
    }
}

/// Throws when `privateKeyEncoding` asks to encrypt a key whose format is not
/// `pem`, the only one this module encrypts. Node returns such a JWK in the
/// clear; this refuses it.
pub(super) unsafe fn refuse_unencryptable_keygen(options: f64) {
    let Some(encoding) = object_field_bits(options.to_bits(), b"privateKeyEncoding") else {
        return;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let encoding = scope.root_nanbox_f64(f64::from_bits(encoding));
    let bits = || encoding.get_nanbox_f64().to_bits();
    let format = object_field_string(bits(), b"format").unwrap_or_default();
    if format.eq_ignore_ascii_case("pem")
        || encryption_passphrase(bits(), "options.privateKeyEncoding").is_none()
    {
        return;
    }
    if format.eq_ignore_ascii_case("jwk") {
        throw_jwk_encryption();
    }
    perry_runtime::fs::validate::throw_error_with_code(
        "Encrypting a generated private key requires format 'pem'",
        "ERR_CRYPTO_UNSUPPORTED_OPERATION",
    )
}

/// A private key's PKCS#8 `pem` as an encoding option bag asks for it:
/// encrypted when the bag names a `cipher`, never in the clear instead.
pub(crate) unsafe fn private_pem_for_encoding(
    pem: String,
    encoding_bits: u64,
    options_name: &str,
) -> String {
    use pkcs8::der::pem;
    let Some(passphrase) = encryption_passphrase(encoding_bits, options_name) else {
        return pem;
    };
    pem::decode_vec(pem.as_bytes())
        .ok()
        .filter(|(label, _)| *label == PRIVATE_KEY_LABEL)
        .and_then(|(_, der)| {
            rsa::pkcs8::PrivateKeyInfoRef::try_from(der.as_slice())
                .ok()?
                .encrypt(passphrase)
                .ok()
        })
        .and_then(|encrypted| {
            pem::encode_string(
                ENCRYPTED_PRIVATE_KEY_LABEL,
                pem::LineEnding::LF,
                encrypted.as_bytes(),
            )
            .ok()
        })
        .unwrap_or_else(|| {
            perry_runtime::fs::validate::throw_error_with_code(
                "The private key cannot be encrypted",
                "ERR_CRYPTO_UNSUPPORTED_OPERATION",
            )
        })
}

pub(crate) fn parse_rsa_public_key_pem(pem: &str) -> Option<RsaPublicKey> {
    let (label, der) = rsa::pkcs8::Document::from_pem(pem).ok()?;
    match label {
        "PUBLIC KEY" => rsa_public_key_from_spki_der(der.as_bytes()),
        "RSA PUBLIC KEY" => rsa_public_key_from_pkcs1_der(der.as_bytes()),
        _ => parse_rsa_private_key_pem(pem).map(RsaPublicKey::from),
    }
}

/// OpenSSL's limit on the modulus of a public key operation. The `rsa` crate's
/// decoders stop at 8192 bits.
const RSA_MAX_PUBLIC_MODULUS_BITS: usize = 16384;

/// Longest signature a key within that limit produces; `Signature::try_from`
/// stops at the `rsa` crate's 8192-bit default.
pub(crate) const RSA_MAX_SIGNATURE_LEN: usize = RSA_MAX_PUBLIC_MODULUS_BITS / 8;

/// `rsa` integers are fixed-width; JWK, DH and prime arithmetic use `RsaBigUint`.
pub(crate) fn rsa_to_boxed(v: &RsaBigUint) -> BoxedUint {
    BoxedUint::from_be_slice_vartime(&v.to_bytes_be())
}

pub(crate) fn rsa_from_boxed(v: &BoxedUint) -> RsaBigUint {
    RsaBigUint::from_bytes_be(&v.to_be_bytes())
}

pub(crate) fn rsa_n(key: &impl PublicKeyParts) -> RsaBigUint {
    rsa_from_boxed(key.n().as_ref())
}

pub(crate) fn rsa_e(key: &impl PublicKeyParts) -> RsaBigUint {
    rsa_from_boxed(key.e())
}

/// Node accepts RSA moduli below 1024 bits, which `PublicKey::new` and the `rsa`
/// public-key decoders refuse, so every public key is built through this
/// size-limited constructor.
pub(crate) fn rsa_public_key(n: RsaBigUint, e: RsaBigUint) -> Option<RsaPublicKey> {
    RsaPublicKey::new_with_size_limits(
        rsa_to_boxed(&n),
        rsa_to_boxed(&e),
        1..=RSA_MAX_PUBLIC_MODULUS_BITS,
    )
    .ok()
}

/// Private key from JWK-style components. `from_components` applies no minimum
/// modulus size, so keys below 1024 bits load.
pub(crate) fn rsa_private_key_from_components(
    n: &RsaBigUint,
    e: &RsaBigUint,
    d: &RsaBigUint,
    primes: &[&RsaBigUint],
) -> Option<RsaPrivateKey> {
    RsaPrivateKey::from_components(
        rsa_to_boxed(n),
        rsa_to_boxed(e),
        rsa_to_boxed(d),
        primes.iter().map(|p| rsa_to_boxed(p)).collect(),
    )
    .ok()
}

pub(crate) fn rsa_public_key_from_spki_der(der: &[u8]) -> Option<RsaPublicKey> {
    let spki = rsa::pkcs8::SubjectPublicKeyInfoRef::try_from(der).ok()?;
    if spki.algorithm != rsa::pkcs1::ALGORITHM_ID {
        return None;
    }
    rsa_public_key_from_pkcs1_der(spki.subject_public_key.as_bytes()?)
}

fn rsa_public_key_from_pkcs1_der(der: &[u8]) -> Option<RsaPublicKey> {
    let key = rsa::pkcs1::RsaPublicKeyRef::try_from(der).ok()?;
    rsa_public_key(
        RsaBigUint::from_bytes_be(key.modulus.as_bytes()),
        RsaBigUint::from_bytes_be(key.public_exponent.as_bytes()),
    )
}

pub(super) fn rsa_public_key_to_pem(public_key: &RsaPublicKey) -> Option<String> {
    use rsa::pkcs1::EncodeRsaPublicKey;
    use rsa::pkcs8::EncodePublicKey;

    public_key
        .to_public_key_pem(Default::default())
        .ok()
        .or_else(|| public_key.to_pkcs1_pem(Default::default()).ok())
        .map(|pem| pem.to_string())
}

pub(crate) fn parse_p256_signing_key_pem(pem: &str) -> Option<P256EcdsaSigningKey> {
    use p256::pkcs8::DecodePrivateKey;

    P256EcdsaSigningKey::from_pkcs8_pem(pem).ok()
}

pub(crate) fn parse_p256_verifying_key_pem(pem: &str) -> Option<p256::ecdsa::VerifyingKey> {
    use p256::pkcs8::{DecodePrivateKey, DecodePublicKey};

    p256::ecdsa::VerifyingKey::from_public_key_pem(pem)
        .ok()
        .or_else(|| {
            P256EcdsaSigningKey::from_pkcs8_pem(pem)
                .ok()
                .map(|key| *key.verifying_key())
        })
}

pub(crate) use crate::webcrypto::pq::{
    pq_decapsulate, pq_encapsulate, pq_private_key_from_pem, pq_public_key_from_pem, pq_public_pem,
    pq_sign, pq_verify, PqAlgorithm,
};

pub(super) const ED25519_PRIVATE_PREFIX: &str = "PERRY-ED25519-PRIVATE:";
pub(super) const ED25519_PUBLIC_PREFIX: &str = "PERRY-ED25519-PUBLIC:";
pub(super) const X25519_PRIVATE_PREFIX: &str = "PERRY-X25519-PRIVATE:";
pub(super) const X25519_PUBLIC_PREFIX: &str = "PERRY-X25519-PUBLIC:";

/// `pub(crate)` (not `pub(super)`): the WebCrypto bridge builds the very same
/// surrogate strings when `KeyObject.from()` converts an asymmetric CryptoKey
/// back into a KeyObject (#6302), and both sides must agree byte-for-byte or
/// the `parse_*_surrogate` readers below reject the result.
pub(crate) fn ed25519_private_surrogate(key: &ed25519_dalek::SigningKey) -> String {
    let secret = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.to_bytes());
    let public = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(key.verifying_key().to_bytes());
    format!("{ED25519_PRIVATE_PREFIX}{secret}.{public}")
}

pub(crate) fn ed25519_public_surrogate(key: &ed25519_dalek::VerifyingKey) -> String {
    let public = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.to_bytes());
    format!("{ED25519_PUBLIC_PREFIX}{public}")
}

pub(crate) fn parse_ed25519_private_surrogate(value: &str) -> Option<ed25519_dalek::SigningKey> {
    let rest = value.strip_prefix(ED25519_PRIVATE_PREFIX)?;
    let secret_b64 = rest.split('.').next()?;
    let secret = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(secret_b64.as_bytes())
        .ok()?;
    let secret: [u8; 32] = secret.as_slice().try_into().ok()?;
    Some(ed25519_dalek::SigningKey::from_bytes(&secret))
}

pub(crate) fn parse_ed25519_public_surrogate(value: &str) -> Option<ed25519_dalek::VerifyingKey> {
    if let Some(private) = parse_ed25519_private_surrogate(value) {
        return Some(private.verifying_key());
    }
    let rest = value.strip_prefix(ED25519_PUBLIC_PREFIX)?;
    let public = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(rest.as_bytes())
        .ok()?;
    let public: [u8; 32] = public.as_slice().try_into().ok()?;
    ed25519_dalek::VerifyingKey::from_bytes(&public).ok()
}

/// An Ed25519 / X25519 key in its standard PEM form — a PKCS#8 `PRIVATE KEY`
/// or an SPKI `PUBLIC KEY`, as `openssl` and node write them — re-encoded as
/// the surrogate string Perry's KeyObjects hold for those curves, and whether
/// it is the private one. `None` for any other key.
pub(super) fn curve25519_surrogate_from_pem(pem: &str) -> Option<(String, bool)> {
    use pkcs8::der::Decode;
    const ED25519: pkcs8::ObjectIdentifier = pkcs8::ObjectIdentifier::new_unwrap("1.3.101.112");
    const X25519: pkcs8::ObjectIdentifier = pkcs8::ObjectIdentifier::new_unwrap("1.3.101.110");
    let (label, der) = pkcs8::der::pem::decode_vec(pem.trim().as_bytes()).ok()?;
    match label {
        "PRIVATE KEY" => {
            let info = pkcs8::PrivateKeyInfoRef::from_der(&der).ok()?;
            // `CurvePrivateKey ::= OCTET STRING` inside the PKCS#8 octets.
            let secret =
                <&pkcs8::der::asn1::OctetStringRef>::from_der(info.private_key.as_bytes()).ok()?;
            let secret: [u8; 32] = secret.as_bytes().try_into().ok()?;
            if info.algorithm.oid == ED25519 {
                Some((
                    ed25519_private_surrogate(&ed25519_dalek::SigningKey::from_bytes(&secret)),
                    true,
                ))
            } else if info.algorithm.oid == X25519 {
                Some((x25519_private_surrogate(&secret), true))
            } else {
                None
            }
        }
        "PUBLIC KEY" => {
            let spki = pkcs8::SubjectPublicKeyInfoRef::from_der(&der).ok()?;
            let public: [u8; 32] = spki.subject_public_key.as_bytes()?.try_into().ok()?;
            if spki.algorithm.oid == ED25519 {
                let key = ed25519_dalek::VerifyingKey::from_bytes(&public).ok()?;
                Some((ed25519_public_surrogate(&key), false))
            } else if spki.algorithm.oid == X25519 {
                Some((x25519_public_surrogate(&public), false))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The inverse of `curve25519_surrogate_from_pem`: an Ed25519 / X25519
/// surrogate as the PEM node's `export()` writes, a PKCS#8 `PRIVATE KEY` for a
/// private surrogate and an SPKI `PUBLIC KEY` for a public one.
pub(crate) fn curve25519_pem_from_surrogate(value: &str) -> Option<String> {
    // The fixed DER prefixes of a 32-byte Ed25519 (OID 1.3.101.112) or X25519
    // (1.3.101.110) key: SPKI `SEQ { SEQ { OID }, BIT STRING }` and PKCS#8
    // `SEQ { INTEGER 0, SEQ { OID }, OCTET STRING { OCTET STRING } }`.
    const SPKI: [u8; 12] = [
        0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x00, 0x03, 0x21, 0x00,
    ];
    const PKCS8: [u8; 16] = [
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x00, 0x04, 0x22, 0x04,
        0x20,
    ];
    const SPKI_OID_LAST: usize = 8;
    const PKCS8_OID_LAST: usize = 11;
    let (oid_last, private, key): (u8, bool, [u8; 32]) =
        if value.starts_with(ED25519_PRIVATE_PREFIX) {
            (
                112,
                true,
                parse_ed25519_private_surrogate(value)?.to_bytes(),
            )
        } else if value.starts_with(ED25519_PUBLIC_PREFIX) {
            (
                112,
                false,
                parse_ed25519_public_surrogate(value)?.to_bytes(),
            )
        } else if value.starts_with(X25519_PRIVATE_PREFIX) {
            (110, true, parse_x25519_private_surrogate(value)?)
        } else if value.starts_with(X25519_PUBLIC_PREFIX) {
            (110, false, parse_x25519_public_surrogate(value)?)
        } else {
            return None;
        };
    let (mut der, label) = if private {
        let mut der = PKCS8.to_vec();
        der[PKCS8_OID_LAST] = oid_last;
        (der, PRIVATE_KEY_LABEL)
    } else {
        let mut der = SPKI.to_vec();
        der[SPKI_OID_LAST] = oid_last;
        (der, "PUBLIC KEY")
    };
    der.extend_from_slice(&key);
    pkcs8::der::pem::encode_string(label, pkcs8::der::pem::LineEnding::LF, &der).ok()
}

pub(crate) fn x25519_private_surrogate(secret: &[u8; 32]) -> String {
    let encoded = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret);
    format!("{X25519_PRIVATE_PREFIX}{encoded}")
}

pub(crate) fn x25519_public_surrogate(public: &[u8; 32]) -> String {
    let encoded = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public);
    format!("{X25519_PUBLIC_PREFIX}{encoded}")
}

pub(crate) fn parse_x25519_private_surrogate(value: &str) -> Option<[u8; 32]> {
    let rest = value.strip_prefix(X25519_PRIVATE_PREFIX)?;
    let secret = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(rest.as_bytes())
        .ok()?;
    secret.as_slice().try_into().ok()
}

pub(crate) fn parse_x25519_public_surrogate(value: &str) -> Option<[u8; 32]> {
    if let Some(secret) = parse_x25519_private_surrogate(value) {
        let secret = x25519_dalek::StaticSecret::from(secret);
        let public = x25519_dalek::PublicKey::from(&secret);
        return Some(public.to_bytes());
    }
    let rest = value.strip_prefix(X25519_PUBLIC_PREFIX)?;
    let public = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(rest.as_bytes())
        .ok()?;
    public.as_slice().try_into().ok()
}

/// Buffer-style string encoding tag, matching `js_buffer_from_string` /
/// `js_buffer_to_string`:
/// 0 = utf8, 1 = hex, 2 = base64, 3 = base64url, 4 = latin1/binary,
/// 5 = ascii, 6 = utf16le/ucs2. Used by `crypto.createSecretKey(str, enc)`
/// (#2954) and `cipher.update(str, inputEnc, outputEnc)` / `cipher.final(enc)`
/// (#3381) so crypto reuses the exact same Node-compatible string decoding /
/// encoding rules as `Buffer`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct EncodingTag(pub i32);

/// Map a lowercase encoding name to its Buffer tag, or `None` for an unknown
/// name. Node throws `TypeError [ERR_UNKNOWN_ENCODING]` for unknown names.
pub(super) fn encoding_tag_from_name(name: &str) -> Option<EncodingTag> {
    let tag = match name {
        "utf8" | "utf-8" => 0,
        "hex" => 1,
        "base64" => 2,
        "base64url" => 3,
        "latin1" | "binary" => 4,
        "ascii" => 5,
        "utf16le" | "utf-16le" | "ucs2" | "ucs-2" => 6,
        _ => return None,
    };
    Some(EncodingTag(tag))
}

/// Throw Node's `TypeError [ERR_UNKNOWN_ENCODING]: Unknown encoding: <name>`.
pub(super) unsafe fn throw_unknown_encoding(name: &str) -> ! {
    let message = format!("Unknown encoding: {name}");
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::node_submodules::register_error_code_pub(msg, "ERR_UNKNOWN_ENCODING");
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(msg))
}

/// Decode `str_bytes` (a JS string's stored bytes) into raw bytes per `tag`, as
/// Node's `Buffer.from(string, encoding)`: hex and base64 are lenient, latin1
/// and ascii keep the low byte of each UTF-16 code unit, and a lone surrogate
/// is U+FFFD in UTF-8.
pub(super) fn decode_string_bytes_with_tag(str_bytes: &[u8], tag: EncodingTag) -> Vec<u8> {
    let units = || perry_runtime::punycode::decode_wtf8_to_utf16_units(str_bytes);
    match tag.0 {
        1 => perry_runtime::buffer::decode_hex(str_bytes),
        2 | 3 => perry_runtime::buffer::decode_base64(str_bytes),
        4 | 5 => units().iter().map(|&unit| unit as u8).collect(),
        6 => units().iter().flat_map(|unit| unit.to_le_bytes()).collect(),
        _ if std::str::from_utf8(str_bytes).is_err() => {
            String::from_utf16_lossy(&units()).into_bytes()
        }
        _ => str_bytes.to_vec(),
    }
}

/// Encode raw `bytes` into a JS string per `tag`, reusing the runtime's
/// `Buffer#toString(encoding)` codec. Returns a NaN-boxed STRING_TAG value.
pub(super) unsafe fn encode_bytes_with_tag(bytes: &[u8], tag: EncodingTag) -> f64 {
    let buf = alloc_buffer_from_slice(bytes);
    if buf.is_null() {
        return f64::from_bits(JSValue::undefined().bits());
    }
    let s = perry_runtime::buffer::js_buffer_to_string(buf as *const _, tag.0);
    nanbox_str(s)
}

/// If `arg` is a JS string, return its encoding tag (throwing on unknown
/// names). Returns `None` when the arg is absent or not a string (the
/// Buffer-input / Buffer-output overload). `Some(None)` is impossible —
/// unknown names throw, matching Node.
pub(super) unsafe fn encoding_tag_from_arg(arg: Option<f64>) -> Option<EncodingTag> {
    let v = arg?;
    let s = string_from_jsvalue(v.to_bits())?;
    let lower = s.to_ascii_lowercase();
    match encoding_tag_from_name(&lower) {
        Some(tag) => Some(tag),
        None => throw_unknown_encoding(&s),
    }
}

pub(super) fn js_bool(b: bool) -> f64 {
    f64::from_bits(JSValue::bool(b).bits())
}

pub(super) fn js_is_function(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_pointer()
        && perry_runtime::closure::is_closure_ptr((js.bits() & 0x0000_FFFF_FFFF_FFFF) as usize)
}

pub(super) fn js_truthy(v: f64) -> bool {
    let js = JSValue::from_bits(v.to_bits());
    if js.is_bool() {
        return js.as_bool();
    }
    if js.is_undefined() || js.is_null() {
        return false;
    }
    if js.is_number() {
        return v != 0.0 && !v.is_nan();
    }
    true
}

pub(super) fn nanbox_str(ptr: *mut StringHeader) -> f64 {
    f64::from_bits(0x7FFF_0000_0000_0000u64 | (ptr as u64 & 0x0000_FFFF_FFFF_FFFF))
}

pub(super) unsafe fn mark_keyobject_string(ptr: *mut StringHeader, kind: KeyKind, asym_type: u8) {
    if ptr.is_null() {
        return;
    }
    let kind_id = match kind {
        KeyKind::Public => 1,
        KeyKind::Private => 2,
    };
    crate::crypto::install_at_birth();
    perry_runtime::string::mark_as_asymmetric_key(ptr, kind_id, asym_type);
}

#[derive(Clone, Copy)]
pub(super) enum KeyKind {
    Private,
    Public,
}

pub(super) fn classify_private_key_surrogate(pem: &str) -> Option<u8> {
    if parse_rsa_private_key_pem(pem).is_some() {
        Some(1)
    } else if let Some(key) = parse_ec_signing_key_pem(pem) {
        Some(key.asym_type())
    } else if parse_ed25519_private_surrogate(pem).is_some() {
        Some(3)
    } else if parse_x25519_private_surrogate(pem).is_some() {
        Some(4)
    } else {
        pq_private_key_from_pem(pem).map(|(algorithm, _)| algorithm.asym_type())
    }
}

pub(super) fn classify_public_key_surrogate(pem: &str) -> Option<u8> {
    if parse_rsa_public_key_pem(pem).is_some() {
        Some(1)
    } else if let Some(key) = parse_ec_public_key_pem(pem) {
        Some(key.asym_type())
    } else if parse_ed25519_public_surrogate(pem).is_some() {
        Some(3)
    } else if parse_x25519_public_surrogate(pem).is_some() {
        Some(4)
    } else {
        pq_public_key_from_pem(pem).map(|(algorithm, _)| algorithm.asym_type())
    }
}

pub(super) unsafe fn string_from_jsvalue(bits: u64) -> Option<String> {
    String::from_utf8(js_string_bytes(bits)?).ok()
}

/// The stored bytes of a string value: UTF-8, except that a lone surrogate
/// keeps its own three bytes. `None` for any other value.
pub(super) unsafe fn js_string_bytes(bits: u64) -> Option<Vec<u8>> {
    let top16 = (bits >> 48) as u16;
    if top16 == 0x7FF9 {
        let v = JSValue::from_bits(bits);
        let mut buf = [0u8; perry_runtime::value::SHORT_STRING_MAX_LEN];
        let n = v.short_string_to_buf(&mut buf);
        return Some(buf[..n].to_vec());
    }
    if top16 != 0x7FFF {
        return None;
    }
    let raw = (bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader;
    if (raw as usize) < 0x1000 {
        return None;
    }
    let len = (*raw).byte_len as usize;
    let data = (raw as *const u8).add(std::mem::size_of::<StringHeader>());
    Some(std::slice::from_raw_parts(data, len).to_vec())
}

/// `obj[name]`, `undefined` when `obj_bits` is not an object.
pub(super) unsafe fn object_field_value(obj_bits: u64, name: &[u8]) -> JSValue {
    if (obj_bits >> 48) as u16 != 0x7FFD {
        return JSValue::undefined();
    }
    let obj_ptr = (obj_bits & 0x0000_FFFF_FFFF_FFFF) as *const ObjectHeader;
    if (obj_ptr as usize) < 0x1000 {
        return JSValue::undefined();
    }
    let key_ptr = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    js_object_get_field_by_name(obj_ptr, key_ptr)
}

/// `obj[name]`, `None` for `undefined`, `null` and booleans.
pub(super) unsafe fn object_field_bits(obj_bits: u64, name: &[u8]) -> Option<u64> {
    let bits = object_field_value(obj_bits, name).bits();
    if (bits >> 48) as u16 == 0x7FFC {
        None
    } else {
        Some(bits)
    }
}

pub(super) unsafe fn object_field_string(obj_bits: u64, name: &[u8]) -> Option<String> {
    string_from_jsvalue(object_field_bits(obj_bits, name)?)
}

/// The bytes of a NaN-boxed value: a string of either form (heap or inline),
/// else the Buffer / typed array / string header its pointer names. A value
/// is never masked straight into [`bytes_from_ptr`]: an inline (SSO) string's
/// low bits are its characters, not an address.
pub(super) unsafe fn bytes_from_value_bits(bits: u64) -> Option<Vec<u8>> {
    if let Some(s) = string_from_jsvalue(bits) {
        return Some(s.into_bytes());
    }
    let ptr = bits & 0x0000_FFFF_FFFF_FFFF;
    if ptr < 0x1000 {
        return None;
    }
    Some(bytes_from_ptr(ptr as i64))
}

pub(super) unsafe fn object_field_bytes(obj_bits: u64, name: &[u8]) -> Option<Vec<u8>> {
    bytes_from_value_bits(object_field_bits(obj_bits, name)?)
}

pub(crate) fn b64u_decode_uint(s: &str) -> Option<RsaBigUint> {
    let bytes = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s.as_bytes())
        .ok()?;
    Some(RsaBigUint::from_bytes_be(&bytes))
}

pub(crate) fn b64u_uint(value: &RsaBigUint) -> String {
    perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_bytes_be())
}

pub(super) unsafe fn jwk_uint_field(obj_bits: u64, name: &[u8]) -> Option<RsaBigUint> {
    b64u_decode_uint(&object_field_string(obj_bits, name)?)
}

pub(crate) unsafe fn set_object_string_field(obj: *mut ObjectHeader, name: &[u8], value: &str) {
    #[cfg(test)]
    let passed = obj as usize;
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let key = scope.root_raw_mut_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32));
    let val = scope.root_nanbox_f64(nanbox_str(js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    )));
    js_object_set_field_by_name(
        obj.get_raw_mut_ptr::<ObjectHeader>(),
        key.get_raw_mut_ptr(),
        val.get_nanbox_f64(),
    );
    #[cfg(test)]
    jwk_rooting_tests::after_member_write(passed, || {
        obj.get_raw_mut_ptr::<ObjectHeader>() as usize
    });
}

pub(crate) unsafe fn set_object_value_field(obj: *mut ObjectHeader, name: &[u8], value: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_raw_mut_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32));
    js_object_set_field_by_name(
        obj.get_raw_mut_ptr::<ObjectHeader>(),
        key.get_raw_mut_ptr(),
        value.get_nanbox_f64(),
    );
}

pub(super) fn nanbox_pointer(ptr: *mut ObjectHeader) -> f64 {
    f64::from_bits(JSValue::pointer(ptr as *const u8).bits())
}

/// A new object with `fields` as its string members, in order. Every member
/// allocates and an allocation can move the object, so it stays rooted until
/// it is returned (#17157).
pub(crate) unsafe fn string_fields_object(fields: &[(&[u8], &str)]) -> Option<*mut ObjectHeader> {
    let obj = js_object_alloc(0, fields.len() as u32);
    if obj.is_null() {
        return None;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    for (name, value) in fields {
        set_object_string_field(obj.get_raw_mut_ptr(), name, value);
    }
    Some(obj.get_raw_mut_ptr())
}

pub(crate) unsafe fn rsa_public_jwk_object(public_key: &RsaPublicKey) -> Option<*mut ObjectHeader> {
    let n = b64u_uint(&rsa_n(public_key));
    let e = b64u_uint(&rsa_e(public_key));
    string_fields_object(&[(b"kty", "RSA"), (b"n", &n), (b"e", &e)])
}

/// The private members of an RSA JWK, as `RsaBigUint` so they encode without
/// leading zeros.
pub(crate) struct RsaPrivateJwkParts {
    pub(crate) d: RsaBigUint,
    pub(crate) p: RsaBigUint,
    pub(crate) q: RsaBigUint,
    pub(crate) dp: RsaBigUint,
    pub(crate) dq: RsaBigUint,
    pub(crate) qi: RsaBigUint,
}

pub(crate) fn rsa_private_jwk_parts(private_key: &RsaPrivateKey) -> Option<RsaPrivateJwkParts> {
    let primes = private_key.primes();
    if primes.len() < 2 {
        return None;
    }
    let p = rsa_from_boxed(primes[0].as_ref());
    let q = rsa_from_boxed(primes[1].as_ref());
    let d = rsa_from_boxed(private_key.d());
    let one = RsaBigUint::from(1u8);
    let dp = private_key
        .dp()
        .map(rsa_from_boxed)
        .unwrap_or_else(|| &d % (&p - &one));
    let dq = private_key
        .dq()
        .map(rsa_from_boxed)
        .unwrap_or_else(|| &d % (&q - &one));
    let qi = rsa_from_boxed(&private_key.qinv()?.retrieve());
    Some(RsaPrivateJwkParts {
        d,
        p,
        q,
        dp,
        dq,
        qi,
    })
}

pub(crate) unsafe fn rsa_private_jwk_object(
    private_key: &RsaPrivateKey,
) -> Option<*mut ObjectHeader> {
    let parts = rsa_private_jwk_parts(private_key)?;
    let n = b64u_uint(&rsa_n(private_key));
    let e = b64u_uint(&rsa_e(private_key));
    let d = b64u_uint(&parts.d);
    let p = b64u_uint(&parts.p);
    let q = b64u_uint(&parts.q);
    let dp = b64u_uint(&parts.dp);
    let dq = b64u_uint(&parts.dq);
    let qi = b64u_uint(&parts.qi);
    string_fields_object(&[
        (b"kty", "RSA"),
        (b"n", &n),
        (b"e", &e),
        (b"d", &d),
        (b"p", &p),
        (b"q", &q),
        (b"dp", &dp),
        (b"dq", &dq),
        (b"qi", &qi),
    ])
}

pub(crate) unsafe fn ec_public_jwk_object(key: &EcPublicKey) -> Option<*mut ObjectHeader> {
    ec_jwk_object(key, None)
}

pub(crate) unsafe fn ec_private_jwk_object(key: &EcSigningKey) -> Option<*mut ObjectHeader> {
    ec_jwk_object(&key.public_key(), Some(&key.scalar()))
}

/// node's EC JWK member order: `kty`, `x`, `y`, `crv`, then `d` for a private
/// key.
unsafe fn ec_jwk_object(
    public_key: &EcPublicKey,
    secret: Option<&[u8]>,
) -> Option<*mut ObjectHeader> {
    let (crv, point) = public_key.crv_and_point();
    let (x, y) = point.get(1..)?.split_at(point.len() / 2);
    let b64u = |bytes: &[u8]| perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let (x, y) = (b64u(x), b64u(y));
    let d = secret.map(b64u);
    let public: [(&[u8], &str); 4] = [(b"kty", "EC"), (b"x", &x), (b"y", &y), (b"crv", crv)];
    let mut fields = public.to_vec();
    if let Some(d) = &d {
        fields.push((b"d", d));
    }
    string_fields_object(&fields)
}

pub(super) unsafe fn jwk_rsa_private_to_pem(jwk_bits: u64) -> Option<String> {
    use rsa::pkcs8::EncodePrivateKey;
    let kty = object_field_string(jwk_bits, b"kty")?;
    if kty != "RSA" {
        return None;
    }
    let n = jwk_uint_field(jwk_bits, b"n")?;
    let e = jwk_uint_field(jwk_bits, b"e")?;
    let d = jwk_uint_field(jwk_bits, b"d")?;
    let p = jwk_uint_field(jwk_bits, b"p")?;
    let q = jwk_uint_field(jwk_bits, b"q")?;
    let key = rsa_private_key_from_components(&n, &e, &d, &[&p, &q])?;
    key.to_pkcs8_pem(Default::default())
        .ok()
        .map(|pem| pem.to_string())
}

pub(super) unsafe fn jwk_rsa_public_to_pem(jwk_bits: u64) -> Option<String> {
    let kty = object_field_string(jwk_bits, b"kty")?;
    if kty != "RSA" {
        return None;
    }
    let n = jwk_uint_field(jwk_bits, b"n")?;
    let e = jwk_uint_field(jwk_bits, b"e")?;
    let key = rsa_public_key(n, e)?;
    rsa_public_key_to_pem(&key)
}

/// The curve of an EC JWK, `None` for any other key type or curve.
unsafe fn jwk_ec_curve(jwk_bits: u64) -> Option<EcdhCurve> {
    if object_field_string(jwk_bits, b"kty")? != "EC" {
        return None;
    }
    EcdhCurve::from_nist_name(&object_field_string(jwk_bits, b"crv")?)
}

pub(super) unsafe fn jwk_ec_private_to_pem(jwk_bits: u64) -> Option<String> {
    let curve = jwk_ec_curve(jwk_bits)?;
    let d = object_field_string(jwk_bits, b"d")?;
    let bytes = Zeroizing::new(
        perry_base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(d.as_bytes())
            .ok()?,
    );
    EcSigningKey::from_scalar(curve, &bytes)?.to_private_key_pem()
}

pub(super) unsafe fn jwk_ec_public_to_pem(jwk_bits: u64) -> Option<String> {
    let curve = jwk_ec_curve(jwk_bits)?;
    let mut sec1 = vec![0x04];
    for name in [&b"x"[..], b"y"] {
        let coordinate = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(object_field_string(jwk_bits, name)?.as_bytes())
            .ok()?;
        if coordinate.len() != curve.width() {
            return None;
        }
        sec1.extend_from_slice(&coordinate);
    }
    EcPublicKey::from_point(curve, &sec1)?.to_public_key_pem()
}

/// Owned UTF-8 text of secret bytes; invalid UTF-8 is cleared before it drops.
pub(super) fn secret_utf8(bytes: Vec<u8>) -> Option<Zeroizing<String>> {
    String::from_utf8(bytes)
        .map_err(|error| Zeroizing::new(error.into_bytes()))
        .ok()
        .map(Zeroizing::new)
}

/// The Curve25519 surrogate PEM of an Ed25519/X25519 key, or `pem` itself.
fn private_pem_or_surrogate(pem: Zeroizing<String>) -> Zeroizing<String> {
    match curve25519_surrogate_from_pem(&pem) {
        Some((surrogate, _)) => Zeroizing::new(surrogate),
        None => pem,
    }
}

/// An OKP JWK, whose `kty` the caller has read, as the surrogate Perry's
/// KeyObjects hold for an Ed25519 / X25519 key: the private one from `d` when
/// `private`, else the public one from `x`. `None` for Ed448 / X448, which
/// Perry has no KeyObject for. Any other malformed JWK throws node's
/// `ERR_CRYPTO_INVALID_JWK`; a `d` must match `x`, also for a public key.
unsafe fn jwk_okp_surrogate(jwk_bits: u64, private: bool) -> Option<Zeroizing<String>> {
    let surrogate = {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let jwk = scope.root_nanbox_f64(f64::from_bits(jwk_bits));
        // Each member is read once, in node's order.
        let read = |name: &[u8]| object_field_value(jwk.get_nanbox_f64().to_bits(), name);
        let crv = string_from_jsvalue(read(b"crv").bits());
        let x = string_from_jsvalue(read(b"x").bits()).unwrap_or_default();
        let d = Some(read(b"d")).filter(|d| !d.is_undefined());
        let d = d.map(|d| Zeroizing::new(string_from_jsvalue(d.bits()).unwrap_or_default()));
        if matches!(crv.as_deref(), Some("Ed448" | "X448")) {
            return None;
        }
        okp_surrogate(crv.as_deref(), &x, d.as_ref().map(|d| d.as_str()), private)
    };
    // The throw skips destructors, so no key bytes are owned here.
    Some(surrogate.unwrap_or_else(|message| {
        perry_runtime::fs::validate::throw_type_error_with_code(message, "ERR_CRYPTO_INVALID_JWK")
    }))
}

/// The surrogate of the OKP members, or the message of node's error.
fn okp_surrogate(
    crv: Option<&str>,
    x: &str,
    d: Option<&str>,
    private: bool,
) -> Result<Zeroizing<String>, &'static str> {
    const INVALID: &str = "Invalid JWK OKP key";
    let bytes = |text: &str| -> Result<Zeroizing<[u8; 32]>, &'static str> {
        let bytes = Zeroizing::new(perry_runtime::buffer::decode_base64(text.as_bytes()));
        let bytes = bytes.as_slice().try_into().map_err(|_| INVALID)?;
        Ok(Zeroizing::new(bytes))
    };
    let ed25519 = match crv {
        Some("Ed25519") => true,
        Some("X25519") => false,
        _ => return Err(INVALID),
    };
    let x = bytes(x)?;
    let secret = match d {
        None if private => return Err("JWK does not contain private key material"),
        None => None,
        Some(d) => {
            let d = bytes(d)?;
            let (public, secret) = if ed25519 {
                let key = ed25519_dalek::SigningKey::from_bytes(&d);
                let public = key.verifying_key().to_bytes();
                (public, ed25519_private_surrogate(&key))
            } else {
                let key = x25519_dalek::StaticSecret::from(*d);
                let public = x25519_dalek::PublicKey::from(&key).to_bytes();
                (public, x25519_private_surrogate(&d))
            };
            let secret = Zeroizing::new(secret);
            if public != *x {
                return Err(INVALID);
            }
            Some(secret)
        }
    };
    if let Some(secret) = secret.filter(|_| private) {
        return Ok(secret);
    }
    Ok(Zeroizing::new(if ed25519 {
        let key = ed25519_dalek::VerifyingKey::from_bytes(&x).map_err(|_| INVALID)?;
        ed25519_public_surrogate(&key)
    } else {
        x25519_public_surrogate(&x)
    }))
}

unsafe fn jwk_is_okp(jwk_bits: u64) -> bool {
    object_field_string(jwk_bits, b"kty").as_deref() == Some("OKP")
}

/// The private key of a JWK of any supported type. Each reader allocates, so
/// the JWK is read back from its root before the next.
unsafe fn jwk_private_pem(jwk_bits: u64) -> Option<Zeroizing<String>> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let jwk = scope.root_nanbox_f64(f64::from_bits(jwk_bits));
    let bits = || jwk.get_nanbox_f64().to_bits();
    if jwk_is_okp(bits()) {
        return jwk_okp_surrogate(bits(), true);
    }
    jwk_rsa_private_to_pem(bits())
        .or_else(|| jwk_ec_private_to_pem(bits()))
        .map(Zeroizing::new)
}

/// [`jwk_private_pem`] for the public key, which a private JWK also names.
unsafe fn jwk_public_pem(jwk_bits: u64) -> Option<String> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let jwk = scope.root_nanbox_f64(f64::from_bits(jwk_bits));
    let bits = || jwk.get_nanbox_f64().to_bits();
    if jwk_is_okp(bits()) {
        return jwk_okp_surrogate(bits(), false).map(|key| key.to_string());
    }
    if object_field_string(bits(), b"d").is_some() {
        if let Some(private_pem) = jwk_rsa_private_to_pem(bits()) {
            return parse_rsa_private_key_pem(&private_pem)
                .and_then(|k| rsa_public_key_to_pem(&RsaPublicKey::from(&k)));
        }
        if let Some(private_pem) = jwk_ec_private_to_pem(bits()) {
            return parse_ec_public_key_pem(&private_pem)?.to_public_key_pem();
        }
    }
    jwk_rsa_public_to_pem(bits()).or_else(|| jwk_ec_public_to_pem(bits()))
}

pub(super) unsafe fn crypto_key_input_to_private_pem(value_bits: u64) -> Option<Zeroizing<String>> {
    let format = object_field_string(value_bits, b"format");
    if let Some(key_bits) = object_field_bits(value_bits, b"key") {
        if matches!(format.as_deref(), Some(f) if f.eq_ignore_ascii_case("jwk")) {
            return jwk_private_pem(key_bits);
        }
        let format_is_pem = format
            .as_deref()
            .map_or(true, |f| f.eq_ignore_ascii_case("pem"));
        if format_is_pem {
            if let Some(passphrase) = object_field_bytes(value_bits, b"passphrase") {
                let passphrase = Zeroizing::new(passphrase);
                let pem = secret_utf8(bytes_from_value_bits(key_bits)?)?;
                if pem.contains(ENCRYPTED_PRIVATE_KEY_LABEL) {
                    let pem = decrypt_private_pem(&pem, &passphrase).map(Zeroizing::new)?;
                    return Some(private_pem_or_surrogate(pem));
                }
            }
        }
        return crypto_key_input_to_private_pem(key_bits);
    }
    if matches!(format.as_deref(), Some(f) if f.eq_ignore_ascii_case("jwk")) {
        return jwk_private_pem(value_bits);
    }
    let pem = secret_utf8(bytes_from_value_bits(value_bits)?)?;
    Some(private_pem_or_surrogate(pem))
}

pub(super) unsafe fn crypto_key_input_to_public_pem(value_bits: u64) -> Option<String> {
    let format = object_field_string(value_bits, b"format");
    if let Some(key_bits) = object_field_bits(value_bits, b"key") {
        if matches!(format.as_deref(), Some(f) if f.eq_ignore_ascii_case("jwk")) {
            return jwk_public_pem(key_bits);
        }
        return crypto_key_input_to_public_pem(key_bits);
    }
    if matches!(format.as_deref(), Some(f) if f.eq_ignore_ascii_case("jwk")) {
        return jwk_public_pem(value_bits);
    }
    let pem = String::from_utf8(bytes_from_value_bits(value_bits)?).ok()?;
    let pem = curve25519_surrogate_from_pem(&pem).map_or(pem, |(surrogate, _)| surrogate);
    if let Some(v) = parse_ec_public_key_pem(&pem) {
        return v.to_public_key_pem();
    }
    if let Some(v) = parse_ed25519_public_surrogate(&pem) {
        return Some(ed25519_public_surrogate(&v));
    }
    if let Some(v) = parse_x25519_public_surrogate(&pem) {
        return Some(x25519_public_surrogate(&v));
    }
    // ML-KEM / ML-DSA: a private key yields its public key, as node does.
    if let Some((_, public_der)) = pq_public_key_from_pem(&pem) {
        return Some(pq_public_pem(&public_der));
    }
    parse_rsa_public_key_pem(&pem).and_then(|key| rsa_public_key_to_pem(&key))
}

pub(super) unsafe fn key_input_uses_ieee_p1363(value_bits: u64) -> bool {
    matches!(
        object_field_string(value_bits, b"dsaEncoding").as_deref(),
        Some(enc) if enc.eq_ignore_ascii_case("ieee-p1363")
    )
}

pub(super) unsafe fn key_input_uses_rsa_pss(value_bits: u64) -> bool {
    matches!(object_field_bits(value_bits, b"padding"), Some(v) if f64::from_bits(v) as i32 == 6)
}

pub(super) unsafe fn key_input_pss_salt_len(value_bits: u64, alg: RsaDigestKind) -> usize {
    if let Some(v) = object_field_bits(value_bits, b"saltLength") {
        let n = f64::from_bits(v) as i32;
        if n > 0 {
            return n as usize;
        }
    }
    alg.output_len()
}

pub(super) unsafe fn keygen_encoding_wants_jwk(options_bits: u64, field: &[u8]) -> bool {
    let Some(encoding_bits) = object_field_bits(options_bits, field) else {
        return false;
    };
    matches!(
        object_field_string(encoding_bits, b"format").as_deref(),
        Some(format) if format.eq_ignore_ascii_case("jwk")
    )
}

/// A generated key as `generateKeyPairSync` returns it: the PEM text itself
/// for a `format: "pem"` encoding, a KeyObject when the key has no encoding.
/// Reading the encoding can run a getter, so a caller roots what it holds.
pub(super) unsafe fn keygen_key_string(
    key: &str,
    options_bits: u64,
    kind: KeyKind,
    asym_type: u8,
) -> *mut StringHeader {
    let field: &[u8] = match kind {
        KeyKind::Public => b"publicKeyEncoding",
        KeyKind::Private => b"privateKeyEncoding",
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let encoding = object_field_bits(options_bits, field)
        .map(|bits| scope.root_nanbox_f64(f64::from_bits(bits)));
    let encoding = encoding.filter(|encoding| {
        object_field_string(encoding.get_nanbox_f64().to_bits(), b"format")
            .is_some_and(|format| format.eq_ignore_ascii_case("pem"))
    });
    let Some(encoding) = encoding else {
        let ptr = js_string_from_bytes(key.as_ptr(), key.len() as u32);
        mark_keyobject_string(ptr, kind, asym_type);
        return ptr;
    };
    let mut pem = curve25519_pem_from_surrogate(key).unwrap_or_else(|| key.to_string());
    if matches!(kind, KeyKind::Private) {
        pem = private_pem_for_encoding(
            pem,
            encoding.get_nanbox_f64().to_bits(),
            "options.privateKeyEncoding",
        );
    }
    js_string_from_bytes(pem.as_ptr(), pem.len() as u32)
}

/// `{ publicKey, privateKey }` for generated key text, each key encoded as
/// `options` asks.
pub(super) unsafe fn keygen_pair_object(
    public: &str,
    private: &str,
    options: f64,
    asym_type: u8,
) -> *mut ObjectHeader {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    refuse_unencryptable_keygen(options.get_nanbox_f64());
    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 2));
    for (name, key, kind) in [
        (&b"publicKey"[..], public, KeyKind::Public),
        (&b"privateKey"[..], private, KeyKind::Private),
    ] {
        let value = keygen_key_string(key, options.get_nanbox_f64().to_bits(), kind, asym_type);
        set_object_value_field(obj.get_raw_mut_ptr(), name, nanbox_str(value));
    }
    obj.get_raw_mut_ptr()
}

pub(super) fn sign_rsa_data(
    alg: RsaDigestKind,
    private_key: RsaPrivateKey,
    data: &[u8],
) -> Vec<u8> {
    // Deterministic PKCS#1 v1.5 over the prehash: byte-identical to
    // `SigningKey::<D>::sign`, and it covers SHA-1 without `AssociatedOid`.
    private_key
        .sign(alg.pkcs1v15_scheme(), &alg.digest(data))
        .unwrap_or_default()
}

pub(super) fn sign_rsa_pss_data(
    alg: RsaDigestKind,
    private_key: RsaPrivateKey,
    data: &[u8],
    salt_len: usize,
) -> Vec<u8> {
    fn sign<D>(private_key: RsaPrivateKey, data: &[u8], salt_len: usize) -> Vec<u8>
    where
        D: rsa::sha2::Digest + rsa::sha2::digest::FixedOutputReset,
    {
        let mut rng = rand::rngs::SysRng;
        RsaPssSigningKey::<D>::new_with_salt_len(private_key, salt_len)
            .try_sign_with_rng(&mut rng, data)
            .map(|signature| signature.to_bytes().to_vec())
            .unwrap_or_default()
    }
    match alg {
        RsaDigestKind::Sha1 => sign::<Sha1>(private_key, data, salt_len),
        RsaDigestKind::Sha224 => sign::<rsa::sha2::Sha224>(private_key, data, salt_len),
        RsaDigestKind::Sha256 => sign::<RsaSha256>(private_key, data, salt_len),
        RsaDigestKind::Sha384 => sign::<RsaSha384>(private_key, data, salt_len),
        RsaDigestKind::Sha512 => sign::<RsaSha512>(private_key, data, salt_len),
    }
}

pub(super) fn verify_rsa_data(
    alg: RsaDigestKind,
    public_key: RsaPublicKey,
    data: &[u8],
    signature: &RsaPkcs1v15Signature,
) -> bool {
    public_key
        .verify(
            alg.pkcs1v15_scheme(),
            &alg.digest(data),
            &signature.to_bytes(),
        )
        .is_ok()
}

pub(super) fn verify_rsa_pss_data(
    alg: RsaDigestKind,
    public_key: RsaPublicKey,
    data: &[u8],
    signature: &RsaPssSignature,
    salt_len: usize,
) -> bool {
    fn verify<D>(
        public_key: RsaPublicKey,
        data: &[u8],
        signature: &RsaPssSignature,
        salt_len: usize,
    ) -> bool
    where
        D: rsa::sha2::Digest + rsa::sha2::digest::FixedOutputReset,
    {
        RsaPssVerifyingKey::<D>::new_with_salt_len(public_key, salt_len)
            .verify(data, signature)
            .is_ok()
    }
    match alg {
        RsaDigestKind::Sha1 => verify::<Sha1>(public_key, data, signature, salt_len),
        RsaDigestKind::Sha224 => verify::<rsa::sha2::Sha224>(public_key, data, signature, salt_len),
        RsaDigestKind::Sha256 => verify::<RsaSha256>(public_key, data, signature, salt_len),
        RsaDigestKind::Sha384 => verify::<RsaSha384>(public_key, data, signature, salt_len),
        RsaDigestKind::Sha512 => verify::<RsaSha512>(public_key, data, signature, salt_len),
    }
}

pub(super) fn rsa_public_unpad_pkcs1_type1(
    public_key: &RsaPublicKey,
    encrypted: &[u8],
) -> Option<Vec<u8>> {
    let sig = RsaBigUint::from_bytes_be(encrypted);
    let n = rsa_n(public_key);
    if sig >= n || encrypted.len() != public_key.size() {
        return None;
    }
    let m = sig.modpow(&rsa_e(public_key), &n);
    let mut em = m.to_bytes_be();
    if em.len() > public_key.size() {
        return None;
    }
    if em.len() < public_key.size() {
        let mut padded = vec![0u8; public_key.size() - em.len()];
        padded.extend_from_slice(&em);
        em = padded;
    }
    if em.len() < 11 || em[0] != 0 || em[1] != 1 {
        return None;
    }
    let mut idx = 2;
    while idx < em.len() && em[idx] == 0xff {
        idx += 1;
    }
    if idx < 10 || idx >= em.len() || em[idx] != 0 {
        return None;
    }
    Some(em[idx + 1..].to_vec())
}

pub(crate) unsafe fn string_array(items: &[&str]) -> *mut perry_runtime::array::ArrayHeader {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(perry_runtime::js_array_alloc(items.len() as u32));
    for item in items {
        let s = js_string_from_bytes(item.as_ptr(), item.len() as u32);
        let grown = perry_runtime::js_array_push(arr.get_raw_mut_ptr(), JSValue::string_ptr(s));
        arr.set_raw_mut_ptr(grown);
    }
    arr.get_raw_mut_ptr()
}

#[cfg(test)]
#[path = "jwk_rooting_tests.rs"]
pub(crate) mod jwk_rooting_tests;

#[cfg(test)]
mod string_decoding_tests {
    use super::*;

    #[test]
    fn strings_decode_by_utf16_code_unit() {
        // U+E9, U+20AC, U+1F600 (D83D DE00) and a lone D83D as stored.
        let text = ["\u{e9}\u{20ac}\u{1f600}".as_bytes(), &[0xed, 0xa0, 0xbd]].concat();
        let decode = |tag| decode_string_bytes_with_tag(&text, EncodingTag(tag));
        for one_byte in [4, 5] {
            assert_eq!(decode(one_byte), [0xe9, 0xac, 0x3d, 0x00, 0x3d]);
        }
        assert_eq!(
            decode(6),
            [0xe9, 0, 0xac, 0x20, 0x3d, 0xd8, 0x00, 0xde, 0x3d, 0xd8]
        );
        assert_eq!(decode(0), "\u{e9}\u{20ac}\u{1f600}\u{fffd}".as_bytes());
    }
}
