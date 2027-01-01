pub(crate) use super::digest_kind::RsaDigestKind;
use super::digest_kind::with_digest;
use super::ec_sign::{EcPublicKey, EcSigningKey, parse_ec_public_key_pem};
use super::ecdh_curve::{EcdhCurve, throw_invalid_curve};
use super::key_encoding::{der_input_pem, der_labels, throw_invalid};
use super::key_material::{PrivateKeyMaterial, PublicKeyMaterial};
use super::pem_encryption::{KeyEncryption, dek_info};
use super::unsupported_key::{names_public_key, pkcs8_type, public_key_block, public_key_refusal};
pub(super) use crate::common::handle::{Handle, get_handle_mut};
pub(super) use aes::{Aes128, Aes192, Aes256};
pub(super) use cbc::{
    Decryptor, Encryptor,
    cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7},
};
pub(super) use hkdf::Hkdf;
pub(super) use md5::{Digest as Md5Digest, Md5};
pub(super) use num_bigint::BigUint as RsaBigUint;
pub(super) use p256::elliptic_curve::sec1::ToSec1Point;
pub(super) use perry_codec::base64::Engine as _;
pub(super) use perry_runtime::{
    JSValue, ObjectHeader, StringHeader, js_object_alloc, js_object_get_field_by_name,
    js_object_set_field_by_name, js_string_from_bytes,
};
pub(super) use rand::{Rng, RngExt};
pub(super) use rsa::Oaep;
pub(super) use rsa::pkcs1v15::{Pkcs1v15Sign, Signature as RsaPkcs1v15Signature};
pub(super) use rsa::pss::{
    Signature as RsaPssSignature, SigningKey as RsaPssSigningKey,
    VerifyingKey as RsaPssVerifyingKey,
};
pub(super) use rsa::signature::{RandomizedSigner, SignatureEncoding, Verifier};
pub(super) use rsa::traits::{PrivateKeyParts, PublicKeyParts};
pub(super) use rsa::{BoxedUint, PrivateKey as RsaPrivateKey, PublicKey as RsaPublicKey};
pub(super) use sha1::Sha1;
pub(super) use sha2::{Digest as Sha256Digest, Sha224, Sha256, Sha384, Sha512, Sha512_256};
// SHAKE128/256 moved out of `sha3`'s root into the separate `shake` crate
// as of sha3 0.12 (RustCrypto/hashes#869).
use perry_runtime::key_object::AsymmetricKey;
pub(super) use shake::{ExtendableOutput, Shake128, Shake256, XofReader};
pub(crate) use zeroize::Zeroizing;

#[cfg(test)]
pub(super) fn b2c_sabotage(fault: &str) -> bool {
    std::env::var("PERRY_B2C_SABOTAGE").ok().as_deref() == Some(fault)
}

/// The UTF-8 bytes of a string argument, a lone surrogate as U+FFFD.
pub(super) unsafe fn string_from_header(ptr: *const StringHeader) -> Option<Vec<u8>> {
    crate::common::map_string_header_bytes(ptr, |text| {
        decode_string_bytes_with_tag(text, EncodingTag::Utf8)
    })
}

/// Copy a byte value through the scoped API, or read a crypto string argument
/// as it is stored: a caller that knows its encoding decodes it. Any other
/// value throws, as an empty copy would be used like the bytes of an argument.
pub(super) unsafe fn bytes_from_ptr(ptr: i64) -> Vec<u8> {
    argument_from_ptr(ptr, "data", <[u8]>::to_vec)
}

/// [`bytes_from_ptr`] of an argument that names something: empty when it is
/// absent, which its caller refuses like any unknown name.
pub(super) unsafe fn name_bytes_from_ptr(ptr: i64) -> Vec<u8> {
    if is_absent(ptr) {
        return Vec::new();
    }
    argument_from_ptr(ptr, "name", <[u8]>::to_vec)
}

/// Whether the argument `ptr` is `null`, `undefined` or no reference at all.
pub(super) fn is_absent(ptr: i64) -> bool {
    (ptr as usize) < 0x1000
}

/// [`bytes_from_ptr`] for an argument without an encoding: a string is UTF-8,
/// where a lone surrogate is U+FFFD.
pub(super) unsafe fn utf8_bytes_from_ptr(ptr: i64) -> Vec<u8> {
    argument_from_ptr(ptr, "data", |text| {
        decode_string_bytes_with_tag(text, EncodingTag::Utf8)
    })
}

unsafe fn argument_from_ptr(
    ptr: i64,
    name: &str,
    read_text: impl FnOnce(&[u8]) -> Vec<u8>,
) -> Vec<u8> {
    let addr = ptr as usize;
    if is_absent(ptr) {
        throw_not_bytes(f64::from_bits(JSValue::undefined().bits()), name);
    }
    let value = f64::from_bits(JSValue::pointer(addr as *const u8).bits());
    if perry_runtime::buffer::is_registered_buffer(addr)
        || perry_runtime::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some()
    {
        let data = perry_runtime::buffer::bytes::no_gc(|scope| {
            perry_runtime::buffer::bytes::bytes(value, scope).map(<[u8]>::to_vec)
        })
        .unwrap_or_else(|_| throw_not_bytes(value, name));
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
    if !perry_runtime::string::is_string_argument(addr) {
        throw_not_bytes(value, name);
    }
    let hdr = ptr as *const StringHeader;
    let len = (*hdr).byte_len as usize;
    let data = (hdr as *const u8).add(std::mem::size_of::<StringHeader>());
    read_text(std::slice::from_raw_parts(data, len))
}

/// [`utf8_bytes_from_ptr`] for an argument that carries key material: the native
/// copy is cleared when it drops.
pub(super) unsafe fn secret_bytes_from_ptr(ptr: i64) -> Zeroizing<Vec<u8>> {
    if !is_absent(ptr) {
        let value = JSValue::pointer(ptr as *const u8).bits();
        if let Some(key) = secret_key_material(f64::from_bits(value)) {
            return key;
        }
    }
    Zeroizing::new(argument_from_ptr(ptr, "key", |text| {
        decode_string_bytes_with_tag(text, EncodingTag::Utf8)
    }))
}

/// The bytes of a secret `KeyObject` or `CryptoKey`; `None` for any other value.
fn secret_key_material(value: f64) -> Option<Zeroizing<Vec<u8>>> {
    const SECRET: u8 = 1;
    perry_runtime::key_object::secret_key_bytes(value).or_else(|| {
        perry_runtime::crypto_key::crypto_key_meta(value)
            .filter(|meta| meta.kind == SECRET)
            .and_then(|_| perry_runtime::crypto_key::crypto_key(value))
            .map(|key| key.bytes)
    })
}

/// Runs `work` on a copied key, and drops the key also when `work` throws: a
/// throw skips destructors.
pub(crate) fn with_key<K, R>(key: K, work: impl FnOnce(&K) -> R) -> R {
    use perry_runtime::exception::{catch_thrown, rethrow_caught};
    let result = catch_thrown(|| work(&key));
    drop(key);
    result.unwrap_or_else(|thrown| rethrow_caught(thrown))
}

/// [`encoded_argument_bytes`] of an argument that may be a secret key.
pub(super) unsafe fn key_argument_bytes(
    value: f64,
    tag: Option<EncodingTag>,
) -> Zeroizing<Vec<u8>> {
    secret_key_material(value).unwrap_or_else(|| encoded_argument_bytes(value, tag))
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

pub(crate) fn parse_rsa_private_key_pem(pem: &str) -> Option<RsaPrivateKey> {
    use rsa::pkcs1::DecodeRsaPrivateKey;
    use rsa::pkcs8::DecodePrivateKey;

    RsaPrivateKey::from_pkcs8_pem(pem)
        .or_else(|_| RsaPrivateKey::from_pkcs1_pem(pem))
        .ok()
}

pub(super) const PRIVATE_KEY_LABEL: &str = "PRIVATE KEY";
pub(super) const ENCRYPTED_PRIVATE_KEY_LABEL: &str = "ENCRYPTED PRIVATE KEY";

/// The PKCS#8 PEM inside an `ENCRYPTED PRIVATE KEY` PEM.
fn decrypt_private_pem(pem: &str, passphrase: &[u8]) -> Result<String, KeyRefusal> {
    use pkcs8::der::pem;
    let (_, der) = pem::decode_vec(pem.as_bytes()).map_err(|_| BAD_DECRYPT)?;
    decrypt_private_der(&der, passphrase)
}

/// The PKCS#8 PEM inside encrypted PKCS#8 DER, whose key derivation has
/// OpenSSL's limits.
pub(super) fn decrypt_private_der(der: &[u8], passphrase: &[u8]) -> Result<String, KeyRefusal> {
    use pkcs8::der::pem;
    let key = rsa::pkcs8::EncryptedPrivateKeyInfoRef::try_from(der).map_err(|_| BAD_DECRYPT)?;
    if let Some(pbes2) = key.encryption_algorithm.pbes2() {
        perry_x509::kdf_limits::check_kdf(&pbes2.kdf)?;
    }
    let key = key.decrypt(passphrase).map_err(|_| BAD_DECRYPT)?;
    pem::encode_string(PRIVATE_KEY_LABEL, pem::LineEnding::LF, key.as_bytes())
        .map_err(|_| BAD_DECRYPT)
}

/// What an encoding option bag encrypts a private key with, `None` when it asks
/// for no encryption. Any other request throws as node's
/// `parseKeyEncoding` does. `options_name` is node's spelling of the bag;
/// `check_type` runs once a cipher is named, and throws for a type that has no
/// encrypted form.
pub(super) unsafe fn key_encryption(
    encoding_bits: u64,
    options_name: &str,
    check_type: impl FnOnce(),
) -> Option<KeyEncryption> {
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
    check_type();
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
    // The passphrase is gone before the throw, which skips destructors.
    let encryption = KeyEncryption::new(&cipher, Zeroizing::new(passphrase));
    if encryption.is_none() {
        drop(cipher);
        perry_runtime::fs::validate::throw_error_with_code(
            "Unknown cipher",
            "ERR_CRYPTO_UNKNOWN_CIPHER",
        );
    }
    encryption
}

pub(super) fn throw_jwk_encryption() -> ! {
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
        .to_public_key_pem(pkcs8::LineEnding::LF)
        .ok()
        .or_else(|| public_key.to_pkcs1_pem(pkcs8::LineEnding::LF).ok())
        .map(|pem| pem.to_string())
}

pub(crate) use crate::webcrypto::pq::{
    PqAlgorithm, pq_decapsulate, pq_encapsulate, pq_private_key_from_pem, pq_private_pem,
    pq_public_key_from_pem, pq_public_pem, pq_sign, pq_verify,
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
    let secret =
        perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.to_bytes());
    let public = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(key.verifying_key().to_bytes());
    format!("{ED25519_PRIVATE_PREFIX}{secret}.{public}")
}

pub(crate) fn ed25519_public_surrogate(key: &ed25519_dalek::VerifyingKey) -> String {
    let public =
        perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.to_bytes());
    format!("{ED25519_PUBLIC_PREFIX}{public}")
}

pub(crate) fn parse_ed25519_private_surrogate(value: &str) -> Option<ed25519_dalek::SigningKey> {
    let rest = value.strip_prefix(ED25519_PRIVATE_PREFIX)?;
    let secret_b64 = rest.split('.').next()?;
    let secret = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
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
    let public = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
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
    let der = Zeroizing::new(der);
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
    let encoded = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(secret);
    format!("{X25519_PRIVATE_PREFIX}{encoded}")
}

pub(crate) fn x25519_public_surrogate(public: &[u8; 32]) -> String {
    let encoded = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(public);
    format!("{X25519_PUBLIC_PREFIX}{encoded}")
}

pub(crate) fn parse_x25519_private_surrogate(value: &str) -> Option<[u8; 32]> {
    let rest = value.strip_prefix(X25519_PRIVATE_PREFIX)?;
    let secret = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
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
    let public = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(rest.as_bytes())
        .ok()?;
    public.as_slice().try_into().ok()
}

/// Buffer-style string encoding tag, matching `js_buffer_from_string` /
/// `js_buffer_to_string`. Used by `crypto.createSecretKey(str, enc)`
/// (#2954) and `cipher.update(str, inputEnc, outputEnc)` / `cipher.final(enc)`
/// (#3381) so crypto reuses the exact same Node-compatible string decoding /
/// encoding rules as `Buffer`.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub(super) enum EncodingTag {
    Utf8 = 0,
    Hex = 1,
    Base64 = 2,
    Base64Url = 3,
    Latin1 = 4,
    Ascii = 5,
    Utf16Le = 6,
}

/// Map a lowercase encoding name to its Buffer tag, or `None` for an unknown
/// name. Node throws `TypeError [ERR_UNKNOWN_ENCODING]` for unknown names.
pub(super) fn encoding_tag_from_name(name: &str) -> Option<EncodingTag> {
    Some(match name {
        "utf8" | "utf-8" => EncodingTag::Utf8,
        "hex" => EncodingTag::Hex,
        "base64" => EncodingTag::Base64,
        "base64url" => EncodingTag::Base64Url,
        "latin1" | "binary" => EncodingTag::Latin1,
        "ascii" => EncodingTag::Ascii,
        "utf16le" | "utf-16le" | "ucs2" | "ucs-2" => EncodingTag::Utf16Le,
        _ => return None,
    })
}

/// Throw Node's `TypeError [ERR_UNKNOWN_ENCODING]: Unknown encoding: <name>`.
pub(super) unsafe fn throw_unknown_encoding(name: &[u8]) -> ! {
    let message = [b"Unknown encoding: ", name].concat();
    let msg =
        perry_runtime::string::js_string_from_wtf8_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::node_submodules::register_error_code_pub(msg, "ERR_UNKNOWN_ENCODING");
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(msg))
}

/// Decode `str_bytes` (a JS string's stored bytes) into raw bytes per `tag`, as
/// Node's `Buffer.from(string, encoding)`.
pub(super) fn decode_string_bytes_with_tag(str_bytes: &[u8], tag: EncodingTag) -> Vec<u8> {
    perry_runtime::buffer::string_bytes_in_encoding(str_bytes, tag as i32).into_owned()
}

/// node's `getStringOption(options, "encoding")`: `undefined` when absent.
/// Reading an option can run a getter, so a caller roots what it holds.
pub(super) unsafe fn encoding_option(options: f64) -> f64 {
    let Some(encoding) = object_field_bits(options.to_bits(), b"encoding") else {
        return f64::from_bits(JSValue::undefined().bits());
    };
    let encoding = f64::from_bits(encoding);
    perry_runtime::validators::validate_string(encoding, "options.encoding");
    encoding
}

/// node's `getUIntOption(options, name)`.
pub(super) unsafe fn uint_option(options: f64, name: &str) -> Option<usize> {
    let value = JSValue::from_bits(object_field_bits(options.to_bits(), name.as_bytes())?);
    Some(int_option(value, &format!("options.{name}"), 0.0..=u32::MAX as f64) as usize)
}

/// The encoding of a string argument. As in Node's `Buffer.from`, anything but a
/// non-empty string is UTF-8.
pub(super) unsafe fn string_argument_encoding(
    value: f64,
) -> Result<EncodingTag, super::ecdh::EcdhError> {
    let Some(name) = name_bytes(value) else {
        return Ok(EncodingTag::Utf8);
    };
    if name.is_empty() || name == b"buffer" {
        return Ok(EncodingTag::Utf8);
    }
    std::str::from_utf8(&name)
        .ok()
        .and_then(|name| encoding_tag_from_name(&name.to_ascii_lowercase()))
        .ok_or(super::ecdh::EcdhError::Encoding(value))
}

/// How to decode `value`, an argument that comes with an `encoding`: `None`
/// when it is no string, as the encoding applies to a string only. An unknown
/// one throws, so this runs before the caller copies a secret.
pub(super) unsafe fn string_encoding(value: f64, encoding: f64) -> Option<EncodingTag> {
    if !JSValue::from_bits(value.to_bits()).is_any_string() {
        return None;
    }
    match string_argument_encoding(encoding) {
        Ok(tag) => Some(tag),
        Err(error) => error.throw(),
    }
}

/// The bytes of an argument whose [`string_encoding`] is `tag`.
pub(super) unsafe fn encoded_argument_bytes(
    value: f64,
    tag: Option<EncodingTag>,
) -> Zeroizing<Vec<u8>> {
    let Some(text) = js_string_bytes(value.to_bits()).map(Zeroizing::new) else {
        return Zeroizing::new(argument_bytes(value));
    };
    match tag {
        Some(tag) => Zeroizing::new(decode_string_bytes_with_tag(&text, tag)),
        None => text,
    }
}

/// Encode raw `bytes` into a JS string per `tag`, reusing the runtime's
/// `Buffer#toString(encoding)` codec. Returns a NaN-boxed STRING_TAG value.
pub(super) unsafe fn encode_bytes_with_tag(bytes: &[u8], tag: EncodingTag) -> f64 {
    let buf = alloc_buffer_from_slice(bytes);
    if buf.is_null() {
        return f64::from_bits(JSValue::undefined().bits());
    }
    let s = perry_runtime::buffer::js_buffer_to_string(buf as *const _, tag as i32);
    nanbox_str(s)
}

/// If `arg` is a JS string, return its encoding tag (throwing on unknown
/// names). Returns `None` when the arg is absent or not a string (the
/// Buffer-input / Buffer-output overload). `Some(None)` is impossible —
/// unknown names throw, matching Node.
pub(super) unsafe fn encoding_tag_from_arg(arg: Option<f64>) -> Option<EncodingTag> {
    let v = arg?;
    let name = name_bytes(v)?;
    let tag = std::str::from_utf8(&name)
        .ok()
        .and_then(|name| encoding_tag_from_name(&name.to_ascii_lowercase()));
    Some(tag.unwrap_or_else(|| throw_unknown_encoding(&name)))
}

pub(super) fn js_bool(b: bool) -> f64 {
    f64::from_bits(JSValue::bool(b).bits())
}

pub(super) fn js_is_function(value: f64) -> bool {
    !perry_runtime::closure::extract_closure_ptr(value).is_null()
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

/// An asymmetric KeyObject of the key `text`, the PEM or surrogate of a key of
/// type `asym_type`; 0 is a type Perry cannot use. The only place that makes one.
pub(crate) fn new_key_object(text: &str, kind: KeyKind, asym_type: u8) -> f64 {
    crate::crypto::install_at_birth();
    perry_runtime::key_object::new_key_object(AsymmetricKey {
        text: Zeroizing::new(text.to_owned()),
        private: matches!(kind, KeyKind::Private),
        asym_type,
    })
}

/// What an asymmetric KeyObject holds.
pub(crate) struct KeyObject {
    pub(crate) text: Zeroizing<String>,
    pub(crate) kind: KeyKind,
    pub(crate) asym_type: u8,
}

/// The key of an asymmetric KeyObject, `None` for every other value. The only
/// place that reads one.
pub(crate) fn key_object(value: f64) -> Option<KeyObject> {
    let AsymmetricKey {
        text,
        private,
        asym_type,
    } = perry_runtime::key_object::asymmetric_key(value)?;
    let kind = if private {
        KeyKind::Private
    } else {
        KeyKind::Public
    };
    Some(KeyObject {
        text,
        kind,
        asym_type,
    })
}

/// What a KeyObject or a CryptoKey is the key of.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HeldKey {
    Secret,
    Public,
    Private,
}

/// The kind of the key of a KeyObject or a CryptoKey, `None` for every other
/// value.
fn held_key(value: f64) -> Option<HeldKey> {
    use perry_runtime::{crypto_key, key_object};
    if key_object::is_secret_key(value) {
        return Some(HeldKey::Secret);
    }
    let kind = key_object::asymmetric_key_meta(value).map(|(kind, _)| kind);
    let kind = kind.or_else(|| {
        let kind = crypto_key::crypto_key_meta(value)?.kind;
        Some(match kind {
            2 => 2,
            3 => 1,
            _ => 0,
        })
    })?;
    Some(match kind {
        0 => HeldKey::Secret,
        1 => HeldKey::Public,
        _ => HeldKey::Private,
    })
}

/// The text of the asymmetric key of a KeyObject or a CryptoKey.
fn held_key_text(value: f64) -> Result<Option<Zeroizing<String>>, KeyRefusal> {
    let key = key_object(value).or_else(|| crate::webcrypto::crypto_key_object(value));
    key.map(|key| Some(key.text)).ok_or(UNSUPPORTED_KEY)
}

#[derive(Clone, Copy)]
pub(crate) enum KeyKind {
    Private,
    Public,
}

pub(super) fn classify_private_key_surrogate(pem: &str) -> Option<u8> {
    PrivateKeyMaterial::parse(pem).map(|key| key.asym_type())
}

pub(super) fn classify_public_key_surrogate(pem: &str) -> Option<u8> {
    PublicKeyMaterial::parse(pem).map(|key| key.asym_type())
}

pub(super) unsafe fn string_from_jsvalue(bits: u64) -> Option<String> {
    String::from_utf8(name_bytes(f64::from_bits(bits))?).ok()
}

/// The stored bytes of a string that names something, such as an encoding.
pub(super) unsafe fn name_bytes(value: f64) -> Option<Vec<u8>> {
    js_string_bytes(value.to_bits())
}

/// The bytes of a string argument `name` that arrives as a pointer. A KeyObject
/// or a buffer is refused.
pub(super) unsafe fn name_argument(ptr: i64, name: &str) -> Vec<u8> {
    let addr = ptr as usize;
    if !is_absent(ptr) {
        let value = if perry_runtime::buffer::is_registered_buffer(addr)
            || !perry_runtime::string::is_string_argument(addr)
        {
            JSValue::pointer(ptr as *const u8)
        } else {
            JSValue::string_ptr(ptr as *mut StringHeader)
        };
        perry_runtime::validators::validate_string(f64::from_bits(value.bits()), name);
    }
    name_bytes_from_ptr(ptr)
}

/// The stored bytes of a string value: UTF-8, except that a lone surrogate
/// keeps its own three bytes. `None` for any other value.
pub(super) unsafe fn js_string_bytes(bits: u64) -> Option<Vec<u8>> {
    let bits = perry_runtime::value::flat_string_bits(bits);
    if perry_runtime::value::is_short_string_bits(bits) {
        let v = JSValue::from_bits(bits);
        let mut buf = [0u8; perry_runtime::value::SHORT_STRING_MAX_LEN];
        let n = v.short_string_to_buf(&mut buf);
        return Some(buf[..n].to_vec());
    }
    if !perry_runtime::value::is_heap_string_bits(bits) {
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
pub(crate) unsafe fn object_field_value(obj_bits: u64, name: &[u8]) -> JSValue {
    if (obj_bits >> 48) as u16 != 0x7FFD {
        return JSValue::undefined();
    }
    let obj_ptr = (obj_bits & 0x0000_FFFF_FFFF_FFFF) as *const ObjectHeader;
    if (obj_ptr as usize) < 0x1000 {
        return JSValue::undefined();
    }
    // Creating the name can move the object.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_const_ptr(obj_ptr);
    let key_ptr = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    js_object_get_field_by_name(obj.get_raw_const_ptr(), key_ptr)
}

/// `obj[name]`, `None` for `undefined` and `null`.
pub(super) unsafe fn object_field_bits(obj_bits: u64, name: &[u8]) -> Option<u64> {
    let value = object_field_value(obj_bits, name);
    (!value.is_undefined() && !value.is_null()).then(|| value.bits())
}

/// The option `field`, which node checks with `validateUint32` as `name`.
pub(super) unsafe fn uint32_option(options: f64, field: &[u8], name: &str) -> Option<u32> {
    let value = object_field_value(options.to_bits(), field);
    (!value.is_undefined())
        .then(|| perry_runtime::validators::validate_uint32(f64::from_bits(value.bits()), name))
}

/// node's `getIntOption` / `getUIntOption`: `value` unless it is no integer in
/// `range`.
pub(super) unsafe fn int_option(
    value: JSValue,
    name: &str,
    range: std::ops::RangeInclusive<f64>,
) -> f64 {
    if value.is_number() {
        let number = value.as_number();
        if number.fract() == 0.0 && range.contains(&number) {
            return number;
        }
    }
    let received = super::mac::inspected(f64::from_bits(value.bits()));
    perry_runtime::validators::throw_invalid_arg_value(name, "is invalid", &received)
}

#[cfg(test)]
pub(super) unsafe fn object_field_string(obj_bits: u64, name: &[u8]) -> Option<String> {
    string_from_jsvalue(object_field_bits(obj_bits, name)?)
}

/// The UTF-8 bytes of a string of either form (heap or inline), or those of a Buffer,
/// typed array, DataView or ArrayBuffer; `None` for every other value.
pub(super) unsafe fn bytes_from_value_bits(bits: u64) -> Option<Vec<u8>> {
    match js_string_bytes(bits).map(Zeroizing::new) {
        Some(text) => Some(decode_string_bytes_with_tag(&text, EncodingTag::Utf8)),
        None => {
            let value = f64::from_bits(bits);
            perry_runtime::key_object::secret_key_bytes(value)
                .map(|key| key.to_vec())
                .or_else(|| super::mac::buffer_source_bytes(value))
        }
    }
}

/// Whether [`bytes_from_value_bits`] reads `value`.
pub(super) unsafe fn is_byte_source(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_any_string()
        || perry_runtime::key_object::is_secret_key(value)
        || js.is_pointer()
            && perry_runtime::buffer::bytes::no_gc(|scope| {
                perry_runtime::buffer::bytes::bytes(value, scope).is_ok()
            })
}

pub(super) unsafe fn throw_not_bytes(value: f64, name: &str) -> ! {
    perry_runtime::validators::throw_invalid_arg_type(
        name,
        "of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView",
        value,
    )
}

/// Rejects an argument `name` that holds no bytes. It copies nothing: a throw
/// skips destructors, so a caller checks every argument before it owns any.
pub(super) unsafe fn check_bytes_argument(value: f64, name: &str) {
    if !is_byte_source(value) || perry_runtime::validators::is_key(value) {
        throw_not_bytes(value, name);
    }
}

/// [`bytes_from_value_bits`] of a checked argument; one that was not checked
/// throws here.
pub(super) unsafe fn argument_bytes(value: f64) -> Vec<u8> {
    bytes_from_value_bits(value.to_bits()).unwrap_or_else(|| throw_not_bytes(value, "data"))
}

pub(crate) fn b64u_uint(value: &RsaBigUint) -> String {
    perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.to_bytes_be())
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
    let b64u =
        |bytes: &[u8]| perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let (x, y) = (b64u(x), b64u(y));
    let d = secret.map(b64u);
    let public: [(&[u8], &str); 4] = [(b"kty", "EC"), (b"x", &x), (b"y", &y), (b"crv", crv)];
    let mut fields = public.to_vec();
    if let Some(d) = &d {
        fields.push((b"d", d));
    }
    string_fields_object(&fields)
}

/// A JWK, rooted across the reads of its members: each one can run a getter,
/// which can collect or throw.
struct Jwk<'s> {
    scope: &'s perry_runtime::gc::RuntimeHandleScope,
    object: perry_runtime::gc::RuntimeHandle<'s>,
}

/// A member that has been read.
struct JwkMember<'s>(perry_runtime::gc::RuntimeHandle<'s>);

impl<'s> Jwk<'s> {
    /// The members, each read once and in order, before any is copied: a throw
    /// skips destructors, so no key text is owned while a getter runs.
    unsafe fn read<const N: usize>(&self, names: [&[u8]; N]) -> [JwkMember<'s>; N] {
        names.map(|name| {
            let member = object_field_value(self.object.get_nanbox_f64().to_bits(), name);
            JwkMember(self.scope.root_nanbox_f64(f64::from_bits(member.bits())))
        })
    }
}

impl JwkMember<'_> {
    unsafe fn text(&self) -> Option<Zeroizing<String>> {
        string_from_jsvalue(self.0.get_nanbox_f64().to_bits()).map(Zeroizing::new)
    }

    /// The number of an RSA member, in any base64 that `Buffer.from()` reads.
    unsafe fn uint(&self) -> Option<RsaBigUint> {
        let text = Zeroizing::new(name_bytes(self.0.get_nanbox_f64())?);
        let bytes = Zeroizing::new(perry_runtime::buffer::decode_base64(&text));
        Some(RsaBigUint::from_bytes_be(&bytes))
    }

    /// The text of the private `d`: `None` when absent, empty when not a string.
    unsafe fn secret(&self) -> Option<Zeroizing<String>> {
        let absent = JSValue::from_bits(self.0.get_nanbox_f64().to_bits()).is_undefined();
        (!absent).then(|| self.text().unwrap_or_default())
    }
}

/// The PEM of an RSA JWK, or the message of node's error. With a `d`, the
/// private part must be whole and belong to `n`, also for a public key.
unsafe fn jwk_rsa_pem(jwk: &Jwk, private: bool) -> Result<String, KeyRefusal> {
    use rsa::pkcs8::EncodePrivateKey;
    let absent =
        |member: &JwkMember| JSValue::from_bits(member.0.get_nanbox_f64().to_bits()).is_undefined();
    let number = |member: &JwkMember| member.uint().ok_or(INVALID_RSA_JWK);
    let [n, e, d, oth] = jwk.read([b"n", b"e", b"d", b"oth"]);
    let secret = (!absent(&d)).then(|| jwk.read([b"p", b"q", b"dp", b"dq", b"qi"]));
    let (n, e) = (number(&n)?, number(&e)?);
    if !absent(&oth) {
        return Err(INVALID_RSA_JWK);
    }
    let Some([p, q, dp, dq, qi]) = secret else {
        if private {
            return Err((NO_PRIVATE_MATERIAL, INVALID_JWK_CODE));
        }
        return jwk_rsa_public_pem(n, e);
    };
    let (d, p, q) = (number(&d)?, number(&p)?, number(&q)?);
    let crt = [number(&dp)?, number(&dq)?, number(&qi)?];
    if &p * &q != n {
        return Err(INVALID_RSA_JWK);
    }
    if crt.iter().chain([&d]).any(|part| part.bits() > n.bits()) {
        return Err((
            "Unable to create key pointer",
            "ERR_CRYPTO_OPERATION_FAILED",
        ));
    }
    if !private {
        return jwk_rsa_public_pem(n, e);
    }
    rsa_private_key_from_components(&n, &e, &d, &[&p, &q])
        .and_then(|key| key.to_pkcs8_pem(pkcs8::LineEnding::LF).ok())
        .map(|pem| pem.to_string())
        .ok_or(INVALID_RSA_JWK)
}

fn jwk_rsa_public_pem(n: RsaBigUint, e: RsaBigUint) -> Result<String, KeyRefusal> {
    rsa_public_key(n, e)
        .and_then(|key| rsa_public_key_to_pem(&key))
        .ok_or(INVALID_RSA_JWK)
}

const INVALID_RSA_JWK: KeyRefusal = ("Invalid JWK RSA key", INVALID_JWK_CODE);
const NO_PRIVATE_MATERIAL: &str = "JWK does not contain private key material";
const INVALID_JWK_CODE: &str = "ERR_CRYPTO_INVALID_JWK";
const INVALID_EC_JWK: &str = "Invalid JWK EC key";

fn throw_invalid_jwk(message: &str) -> ! {
    perry_runtime::fs::validate::throw_type_error_with_code(message, INVALID_JWK_CODE)
}

/// The curve of an EC JWK. An unsupported curve throws, and so does a missing
/// one.
unsafe fn jwk_ec_curve(jwk: &Jwk) -> EcdhCurve {
    let [crv] = jwk.read([b"crv"]);
    let curve = crv.text().map(|crv| EcdhCurve::from_jwk_name(&crv));
    match curve {
        Some(Some(curve)) => curve,
        Some(None) => throw_invalid_curve(),
        None => throw_invalid_jwk(INVALID_EC_JWK),
    }
}

/// The key of an EC JWK. A malformed one throws node's
/// `ERR_CRYPTO_INVALID_JWK`; a `d` must match the point, also for a public key.
unsafe fn jwk_ec_pem(jwk: &Jwk, private: bool) -> Zeroizing<String> {
    let curve = jwk_ec_curve(jwk);
    let members = jwk.read([b"x", b"y", b"d"]);
    let pem = {
        let [x, y, d] = &members;
        let (x, y, d) = (x.text(), y.text(), d.secret());
        let [x, y, d] = [&x, &y, &d].map(|member| member.as_ref().map(|text| text.as_str()));
        ec_jwk_pem(curve, x, y, d, private)
    };
    // The throw skips destructors, so no key bytes are owned here.
    pem.unwrap_or_else(|message| throw_invalid_jwk(message))
}

/// The PEM of the EC members, or the message of node's error.
fn ec_jwk_pem(
    curve: EcdhCurve,
    x: Option<&str>,
    y: Option<&str>,
    d: Option<&str>,
    private: bool,
) -> Result<Zeroizing<String>, &'static str> {
    // Node reads each member as an integer, whatever zeros lead it.
    let integer = |text: &str| -> Option<Zeroizing<Vec<u8>>> {
        let bytes = Zeroizing::new(perry_runtime::buffer::decode_base64(text.as_bytes()));
        let start = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len());
        let digits = &bytes[start..];
        let mut padded = Zeroizing::new(vec![0; curve.width().checked_sub(digits.len())?]);
        padded.reserve_exact(digits.len());
        padded.extend_from_slice(digits);
        Some(padded)
    };
    let point = |x: &str, y: &str| {
        let point = [&[0x04], integer(x)?.as_slice(), integer(y)?.as_slice()].concat();
        EcPublicKey::from_point(curve, &point)
    };
    let public = x.zip(y).and_then(|(x, y)| point(x, y));
    let public = public.ok_or(INVALID_EC_JWK)?;
    let secret = match d {
        None if private => return Err(NO_PRIVATE_MATERIAL),
        None => None,
        Some(d) => {
            let key = integer(d).and_then(|d| EcSigningKey::from_scalar(curve, &d));
            let key = key.ok_or(INVALID_EC_JWK)?;
            if key.public_key().crv_and_point() != public.crv_and_point() {
                return Err(INVALID_EC_JWK);
            }
            Some(key)
        }
    };
    let pem = match secret.filter(|_| private) {
        Some(key) => key.to_private_key_pem(),
        None => public.to_public_key_pem(),
    };
    pem.map(Zeroizing::new).ok_or(INVALID_EC_JWK)
}

/// The text of a key file. In bytes that are no UTF-8, such as a Latin-1 name
/// before the key, `?` stands for each byte that is not ASCII; no key has one.
/// The bytes are changed in place, so that no copy of a key is left.
pub(super) fn secret_text(bytes: Vec<u8>) -> Zeroizing<String> {
    let text = String::from_utf8(bytes).unwrap_or_else(|error| {
        let mut bytes = error.into_bytes();
        let start = if bytes.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        };
        for byte in &mut bytes[start..] {
            if !byte.is_ascii() {
                *byte = b'?';
            }
        }
        String::from_utf8(bytes).unwrap_or_default()
    });
    Zeroizing::new(text)
}

/// The Curve25519 surrogate PEM of an Ed25519/X25519 key, or `pem` itself.
pub(super) fn private_pem_or_surrogate(pem: Zeroizing<String>) -> Zeroizing<String> {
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
unsafe fn jwk_okp_surrogate(jwk: &Jwk, private: bool) -> Option<Zeroizing<String>> {
    let surrogate = {
        let [crv, x, d] = jwk.read([b"crv", b"x", b"d"]);
        let (crv, x, d) = (crv.text(), x.text().unwrap_or_default(), d.secret());
        let crv = crv.as_ref().map(|crv| crv.as_str());
        if matches!(crv, Some("Ed448" | "X448")) {
            return None;
        }
        okp_surrogate(crv, &x, d.as_ref().map(|d| d.as_str()), private)
    };
    // The throw skips destructors, so no key bytes are owned here.
    Some(surrogate.unwrap_or_else(|message| throw_invalid_jwk(message)))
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
        None if private => return Err(NO_PRIVATE_MATERIAL),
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

/// The ML-KEM or ML-DSA key of an AKP JWK, whose `kty` the caller has read. A
/// malformed one throws node's `ERR_CRYPTO_INVALID_JWK`; a `priv` must match
/// `pub`, also for a public key.
unsafe fn jwk_akp_pem(jwk: &Jwk, private: bool) -> Zeroizing<String> {
    let pem = {
        let [alg, public, secret] = jwk.read([b"alg", b"pub", b"priv"]);
        let (alg, public, secret) = (alg.text(), public.text(), secret.secret());
        let [alg, public, secret] =
            [&alg, &public, &secret].map(|member| member.as_ref().map(|text| text.as_str()));
        akp_jwk_pem(alg, public, secret, private)
    };
    // The throw skips destructors, so no key bytes are owned here.
    pem.unwrap_or_else(|message| throw_invalid_jwk(message))
}

/// The PEM of the AKP members, or the message of node's error.
fn akp_jwk_pem(
    alg: Option<&str>,
    public: Option<&str>,
    secret: Option<&str>,
    private: bool,
) -> Result<Zeroizing<String>, &'static str> {
    const INVALID: &str = "Invalid JWK AKP key";
    let algorithm = alg.and_then(PqAlgorithm::from_jwk_name);
    let algorithm = algorithm.ok_or("Unsupported JWK AKP \"alg\"")?;
    let bytes = |text: &str| Zeroizing::new(perry_runtime::buffer::decode_base64(text.as_bytes()));
    let public = bytes(public.ok_or(INVALID)?);
    let secret = secret.map(bytes);
    let secret = secret.as_ref().map(|seed| seed.as_slice());
    let (public, secret) = algorithm.pem_of_raw(&public, secret).ok_or(INVALID)?;
    if private {
        secret.ok_or(NO_PRIVATE_MATERIAL)
    } else {
        Ok(Zeroizing::new(public))
    }
}

/// The key of a JWK of any supported type: the private one when `private`,
/// else the public one, which a private JWK also names.
unsafe fn jwk_pem(jwk: f64, private: bool) -> Option<Zeroizing<String>> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let jwk = Jwk {
        scope: &scope,
        object: scope.root_nanbox_f64(jwk),
    };
    let [kty] = jwk.read([b"kty"]);
    let is = |name: &str| kty.text().is_some_and(|kty| *kty == name);
    if is("OKP") {
        return jwk_okp_surrogate(&jwk, private);
    }
    if is("EC") {
        return Some(jwk_ec_pem(&jwk, private));
    }
    if is("AKP") {
        return Some(jwk_akp_pem(&jwk, private));
    }
    if !is("RSA") {
        let kty = kty.text()?;
        throw_invalid_jwk(&format!("{} is not a supported JWK key type", *kty))
    }
    let pem = jwk_rsa_pem(&jwk, private);
    Some(Zeroizing::new(pem.unwrap_or_else(
        |refusal| match refusal {
            (message, INVALID_JWK_CODE) => throw_invalid_jwk(message),
            _ => throw_key_refusal(refusal),
        },
    )))
}

/// A key argument, as node's errors name it.
#[derive(Clone, Copy)]
pub(super) struct KeyArg {
    pub(super) name: &'static str,
    /// What it accepts besides text and bytes.
    kinds: &'static str,
    /// Whether the call makes a KeyObject: it takes none, but for a private one
    /// to make the public one of.
    creates: bool,
}

impl KeyArg {
    pub(super) const CREATE_PRIVATE: Self = Self {
        name: "key",
        kinds: "or URL",
        creates: true,
    };
    pub(super) const CREATE_PUBLIC: Self = Self {
        creates: true,
        ..Self::PUBLIC
    };
    pub(super) const PRIVATE: Self = Self {
        name: "key",
        kinds: "KeyObject, CryptoKey, or URL",
        creates: false,
    };
    pub(super) const PUBLIC: Self = Self {
        name: "key",
        kinds: "KeyObject, or CryptoKey",
        creates: false,
    };

    pub(super) const fn named(self, name: &'static str) -> Self {
        Self { name, ..self }
    }

    /// Throws for a value that holds no key; `member` is `.key` when it came
    /// from an options object.
    pub(super) unsafe fn refuse(self, member: &str, value: f64) -> ! {
        let kinds = self.kinds;
        perry_runtime::validators::throw_invalid_arg_type(
            &format!("{}{member}", self.name),
            &format!(
                "of type string or an instance of ArrayBuffer, Buffer, TypedArray, DataView, \
                 {kinds}"
            ),
            value,
        )
    }
}

/// Throws a `TypeError` without a `code`, as the engine does.
pub(super) unsafe fn throw_type_error(message: &str) -> ! {
    let message = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(message))
}

/// The message and code of a key OpenSSL refuses.
pub(super) type KeyRefusal = (&'static str, &'static str);

pub(super) const UNSUPPORTED_KEY: KeyRefusal = (
    "error:1E08010C:DECODER routines::unsupported",
    "ERR_OSSL_UNSUPPORTED",
);
pub(super) const BAD_DECRYPT: KeyRefusal = (
    "error:1C800064:Provider routines::bad decrypt",
    "ERR_OSSL_BAD_DECRYPT",
);
const PEM_WITH_OTHER_HEADERS: KeyRefusal = (
    "error:0480006B:PEM routines::not proc type",
    "ERR_OSSL_PEM_NOT_PROC_TYPE",
);
/// `PEM_BUFSIZE`, the longest passphrase that opens a key.
pub(super) const MAX_PASSPHRASE: usize = 1024;
const PEM_WITHOUT_PASSPHRASE: KeyRefusal = (
    "error:07880109:common libcrypto routines::interrupted or cancelled",
    "ERR_OSSL_CRYPTO_INTERRUPTED_OR_CANCELLED",
);

pub(crate) fn throw_key_refusal((message, code): KeyRefusal) -> ! {
    perry_runtime::fs::validate::throw_error_with_code(message, code)
}

/// The first private key block of `text` whose content is a SEQUENCE, as every
/// kind of private key is, encoded again. OpenSSL reads a key between other
/// blocks and text, and base64 in lines of any length; the parsers want one
/// clean block. `Ok(None)` when there is no such block, as for a surrogate.
fn private_key_block(
    text: &str,
    passphrase: Option<&[u8]>,
) -> Result<Option<Zeroizing<String>>, KeyRefusal> {
    let mut lines = text.strip_prefix('\u{FEFF}').unwrap_or(text).lines();
    while let Some(line) = lines.next() {
        let label = pem_line_label(line, "-----BEGIN ");
        let Some(label) = label.filter(|label| label.ends_with(PRIVATE_KEY_LABEL)) else {
            continue;
        };
        let block = lines.clone().take_while(|line| !line.starts_with("-----"));
        let end = lines.nth(block.clone().count());
        if end.and_then(|line| pem_line_label(line, "-----END ")) != Some(label) {
            return Err(UNSUPPORTED_KEY);
        }
        // A later key is another one: a block that cannot be opened ends the search.
        let der = match pem_block_data(block.clone()) {
            None => None,
            Some(data) => match dek_info(block.clone().take_while(|line| !line.trim().is_empty()))?
            {
                None => plain_block_der(block, data)?,
                Some(info) => {
                    let passphrase = passphrase.ok_or(PEM_WITHOUT_PASSPHRASE)?;
                    let der = info.decrypt(data, passphrase).ok_or(BAD_DECRYPT)?;
                    if der.first() != Some(&0x30) {
                        return Err(UNSUPPORTED_KEY);
                    }
                    Some(der)
                }
            },
        };
        if let Some(der) = der {
            // OpenSSL also reads PKCS#8 under the name of the kind of key it has.
            let label = match (label, pkcs8_type(&der)) {
                ("RSA PRIVATE KEY", Some("rsa")) | ("EC PRIVATE KEY", Some("ec")) => {
                    PRIVATE_KEY_LABEL
                }
                _ => label,
            };
            let pem = pkcs8::der::pem::encode_string(label, pkcs8::der::pem::LineEnding::LF, &der);
            return Ok(pem.ok().map(Zeroizing::new));
        }
    }
    Ok(None)
}

/// The bytes of the first readable block of `text` with `wanted` as its label.
pub(super) fn pem_block(text: &str, wanted: &str) -> Option<Zeroizing<Vec<u8>>> {
    let mut lines = text.strip_prefix('\u{FEFF}').unwrap_or(text).lines();
    while let Some(line) = lines.next() {
        if pem_line_label(line, "-----BEGIN ") != Some(wanted) {
            continue;
        }
        let block = lines.clone().take_while(|line| !line.starts_with("-----"));
        let end = lines.clone().nth(block.clone().count());
        if end.and_then(|line| pem_line_label(line, "-----END ")) == Some(wanted)
            && let Some(data) = pem_block_data(block.clone())
            && plain_block_der(block, data.clone()).is_ok()
        {
            return Some(data);
        }
    }
    None
}

/// The label of the first or last line of a PEM block.
fn pem_line_label<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let label = line
        .trim_end()
        .strip_prefix(prefix)?
        .strip_suffix("-----")?;
    (!label.contains("-----")).then_some(label)
}

/// The bytes of the lines between the first and the last of a PEM block. Headers
/// end at an empty line; the lines after it have 64 characters, and only the
/// last can have fewer.
fn pem_block_data<'a>(block: impl Iterator<Item = &'a str> + Clone) -> Option<Zeroizing<Vec<u8>>> {
    let headers = block.clone().position(|line| line.trim().is_empty());
    let data = block.clone().skip(headers.map_or(0, |headers| headers + 1));
    let mut base64 = Zeroizing::new(String::with_capacity(data.clone().map(str::len).sum()));
    let mut width = 64;
    for line in data {
        let after_full_line = width == 64;
        width = line.trim_end().len();
        if width == 0 || (headers.is_some() && (!after_full_line || width > 64)) {
            return None;
        }
        base64.extend(line.split_ascii_whitespace());
    }
    // Also wiped when the end of the text is no base64.
    let mut der = Zeroizing::new(Vec::new());
    let decoded = perry_codec::base64::engine::general_purpose::STANDARD
        .decode_vec(base64.as_bytes(), &mut der)
        .is_ok_and(|()| !der.is_empty());
    decoded.then_some(der)
}

/// The DER in `der`, the bytes of a PEM block that is not encrypted. As OpenSSL, it refuses a block
/// with more than 10 characters of headers once its base64 is read, so no later
/// block is used.
fn plain_block_der<'a>(
    block: impl Iterator<Item = &'a str> + Clone,
    der: Zeroizing<Vec<u8>>,
) -> Result<Option<Zeroizing<Vec<u8>>>, KeyRefusal> {
    let headers = block.clone().position(|line| line.trim().is_empty());
    let headers = block.take(headers.unwrap_or(0));
    if headers.map(|line| line.trim_end().len() + 1).sum::<usize>() > 10 {
        return Err(PEM_WITH_OTHER_HEADERS);
    }
    Ok((der.first() == Some(&0x30)).then_some(der))
}

/// The text of a PEM key, decrypted when it is encrypted. Of a `private` key,
/// only its block, and of an encrypted one that stands for its public key.
fn open_pem(
    text: Vec<u8>,
    passphrase: Option<Zeroizing<Vec<u8>>>,
    private: bool,
) -> Result<Option<Zeroizing<String>>, KeyRefusal> {
    let pem = secret_text(text);
    // OpenSSL asks for a passphrase that fits its buffer.
    let passphrase = passphrase.filter(|bytes| bytes.len() <= MAX_PASSPHRASE);
    let encrypted = || pem.contains("\nProc-Type:") && public_key_block(&pem).is_none();
    let block = if private || encrypted() {
        private_key_block(&pem, passphrase.as_ref().map(|bytes| bytes.as_slice()))?
    } else {
        None
    };
    let pem = block.unwrap_or(pem);
    if !pem.contains(ENCRYPTED_PRIVATE_KEY_LABEL) {
        return Ok(Some(pem));
    }
    let passphrase = passphrase.ok_or(PEM_WITHOUT_PASSPHRASE)?;
    let pem = decrypt_private_pem(&pem, &passphrase)?;
    Ok(Some(Zeroizing::new(pem)))
}

/// Refuses a KeyObject or CryptoKey of a kind the argument does not take: a
/// secret one, or a public one where a private key is needed.
unsafe fn check_key_object(value: f64, arg: KeyArg, private: bool) {
    let held = held_key(value);
    let (secret, public) = (held == Some(HeldKey::Secret), held == Some(HeldKey::Public));
    if arg.creates && private && held.is_some() {
        arg.refuse("", value);
    }
    let message = match (secret, private) {
        (true, false) if arg.creates => "Invalid key object type secret, expected private.",
        (false, false) if arg.creates && public => {
            "Invalid key object type public, expected private."
        }
        (true, true) => "Invalid key object type secret, expected private.",
        (true, false) => "Invalid key object type secret, expected private or public.",
        (false, true) if public => "Invalid key object type public, expected private.",
        _ => return,
    };
    perry_runtime::fs::validate::throw_type_error_with_code(
        message,
        "ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE",
    )
}

/// The PEM text or surrogate of a key argument: text or bytes, or an object
/// that holds them, or a JWK, in `key`. A value that is no key throws, with
/// nothing of it left in memory; a throw skips destructors, so a caller that
/// owns bytes traps it.
pub(super) unsafe fn key_input_pem(value: f64, arg: KeyArg, private: bool) -> Zeroizing<String> {
    key_input_pem_after(value, arg, private, || ())
}

/// [`key_input_pem`] that runs `check` once the types of the key and its options
/// are checked, and before any of the key is copied or parsed. `check` can throw
/// but not allocate otherwise.
pub(super) unsafe fn key_input_pem_after(
    value: f64,
    arg: KeyArg,
    private: bool,
    check: impl FnOnce(),
) -> Zeroizing<String> {
    check_key_object(value, arg, private);
    let pem = if held_key(value).is_some() {
        check();
        held_key_text(value)
    } else if is_byte_source(value) {
        check();
        open_pem(argument_bytes(value), None, private)
    } else {
        key_options_pem(value, arg, private, check)
    };
    match pem {
        Ok(Some(pem)) => pem,
        Ok(None) => throw_key_refusal(UNSUPPORTED_KEY),
        Err(refusal) => throw_key_refusal(refusal),
    }
}

unsafe fn key_options_pem(
    value: f64,
    arg: KeyArg,
    private: bool,
    check: impl FnOnce(),
) -> Result<Option<Zeroizing<String>>, KeyRefusal> {
    let argument = JSValue::from_bits(value.to_bits());
    if argument.is_null() {
        throw_type_error("Cannot destructure property 'key' of 'key' as it is null.");
    }
    if !argument.is_pointer() {
        arg.refuse("", value);
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let input = scope.root_nanbox_f64(value);
    // Every option is read before any key bytes exist: a getter can throw.
    let read = |name: &[u8]| {
        let option = object_field_value(input.get_nanbox_f64().to_bits(), name);
        scope.root_nanbox_f64(f64::from_bits(option.bits()))
    };
    let key = read(b"key");
    let encoding = read(b"encoding");
    let format = read(b"format");
    let given = key.get_nanbox_f64();
    if held_key(given).is_some_and(|held| held != HeldKey::Secret) {
        // Its encoding options are not read, as in node.
        check_key_object(given, arg, private);
        check();
        return held_key_text(key.get_nanbox_f64());
    }
    let format_name = name_bytes(format.get_nanbox_f64());
    if format_name.as_deref() == Some(b"jwk") {
        check_key_object(key.get_nanbox_f64(), arg, private);
        let name = format!("{}.key", arg.name);
        perry_runtime::validators::validate_object(key.get_nanbox_f64(), &name);
        check();
        return Ok(jwk_pem(key.get_nanbox_f64(), private));
    }
    let key_type = read(b"type");
    let passphrase = read(b"passphrase");
    check_key_object(key.get_nanbox_f64(), arg, private);
    if !is_byte_source(key.get_nanbox_f64()) {
        arg.refuse(".key", key.get_nanbox_f64());
    }
    let key_encoding = string_encoding(key.get_nanbox_f64(), encoding.get_nanbox_f64());
    let format = format.get_nanbox_f64();
    let is_der = match format_name.as_deref() {
        Some(b"der") => true,
        Some(b"pem") => false,
        None if JSValue::from_bits(format.to_bits()).is_undefined() => false,
        _ => throw_invalid(&format!("{}.format", arg.name), format),
    };
    let option = passphrase.get_nanbox_f64();
    let has_passphrase = !JSValue::from_bits(option.to_bits()).is_undefined();
    if has_passphrase && !is_byte_source(option) {
        throw_invalid(&format!("{}.passphrase", arg.name), option);
    }
    let passphrase_encoding = string_encoding(option, encoding.get_nanbox_f64());
    let der_labels = is_der.then(|| der_labels(key_type.get_nanbox_f64(), private, arg));
    // `check` can run getters, which can move both.
    check();
    let mut bytes = encoded_argument_bytes(key.get_nanbox_f64(), key_encoding);
    let passphrase = has_passphrase
        .then(|| encoded_argument_bytes(passphrase.get_nanbox_f64(), passphrase_encoding));
    if let Some(labels) = der_labels {
        return Ok(der_input_pem(bytes, labels, passphrase));
    }
    open_pem(std::mem::take(&mut *bytes), passphrase, private)
}

/// The PEM or surrogate of a private key argument. It can run getters and
/// throw: the caller roots what it uses after, and owns no bytes. The text of
/// no known key is returned as it is; [`PrivateKeyMaterial`] refuses it.
pub(super) unsafe fn crypto_key_input_to_private_pem(value: f64, arg: KeyArg) -> Zeroizing<String> {
    private_pem_or_surrogate(key_input_pem(value, arg, true))
}

/// [`crypto_key_input_to_private_pem`] for the public key, which a private one
/// also names.
pub(super) unsafe fn crypto_key_input_to_public_pem(value: f64, arg: KeyArg) -> String {
    crypto_key_input_to_public_pem_after(value, arg, || ())
}

/// [`crypto_key_input_to_public_pem`] with the `check` of [`key_input_pem_after`].
pub(super) unsafe fn crypto_key_input_to_public_pem_after(
    value: f64,
    arg: KeyArg,
    check: impl FnOnce(),
) -> String {
    let public = {
        let pem = key_input_pem_after(value, arg, false, check);
        public_pem_from_text(&pem).ok_or_else(|| public_key_refusal(&pem))
    };
    public.unwrap_or_else(|refusal| throw_key_refusal(refusal))
}

/// The public key of a public or private key's text.
pub(super) fn public_pem_from_text(pem: &str) -> Option<String> {
    let block = public_key_block(pem).map(Zeroizing::new).or_else(|| {
        // A private key stands for its public one when the text names no other.
        let private = !names_public_key(pem);
        private
            .then(|| private_key_block(pem, None).ok()?)
            .flatten()
    });
    let pem = block.as_ref().map_or(pem, |block| block.as_str());
    let surrogate = curve25519_surrogate_from_pem(pem).map(|(surrogate, _)| surrogate);
    let pem = surrogate.as_deref().unwrap_or(pem);
    if let Some(v) = parse_ec_public_key_pem(pem) {
        return v.to_public_key_pem();
    }
    if let Some(v) = parse_ed25519_public_surrogate(pem) {
        return Some(ed25519_public_surrogate(&v));
    }
    if let Some(v) = parse_x25519_public_surrogate(pem) {
        return Some(x25519_public_surrogate(&v));
    }
    // ML-KEM / ML-DSA: a private key yields its public key, as node does.
    if let Some((_, public_der)) = pq_public_key_from_pem(pem) {
        return Some(pq_public_pem(&public_der));
    }
    if let Some(public) = super::rsa_pss::public_pem(pem) {
        return Some(public);
    }
    parse_rsa_public_key_pem(pem).and_then(|key| rsa_public_key_to_pem(&key))
}

/// Rejects a falsy key of a signing call.
pub(super) fn check_sign_key(key: f64) {
    if perry_runtime::value::js_is_truthy(key) == 0 {
        throw_key_refusal(("No key provided to sign", "ERR_CRYPTO_SIGN_KEY_REQUIRED"));
    }
}

/// OpenSSL's `RSA_PSS_SALTLEN_*`.
pub(super) const SALT_LEN_DIGEST: i32 = -1;
pub(super) const SALT_LEN_AUTO: i32 = -2;
pub(super) const SALT_LEN_MAX: i32 = -3;
pub(super) const SALT_LEN_AUTO_DIGEST_MAX: i32 = -4;
pub(super) const INVALID_SALT_LEN: KeyRefusal = (
    "error:1C800070:Provider routines::invalid salt length",
    "ERR_OSSL_INVALID_SALT_LENGTH",
);

/// The bytes of salt that a PSS signature of `key` has room for. `None` when
/// the digest alone does not fit.
pub(super) fn longest_salt(alg: RsaDigestKind, key: &impl PublicKeyParts) -> Option<usize> {
    let encoded = (key.n().bit_width() as usize - 1).div_ceil(8);
    encoded.checked_sub(alg.output_len() + 2)
}

/// The signature options of a key argument. They are read before the key, so
/// that a getter that throws leaves no key text behind.
pub(super) struct KeyOptions {
    pub(super) ieee_p1363: bool,
    pub(super) rsa_pss: bool,
    pub(super) padding: Option<i32>,
    pub(super) salt_len: Option<i32>,
}

impl KeyOptions {
    pub(super) unsafe fn read(key: &perry_runtime::gc::RuntimeHandle) -> Self {
        let option = |name: &[u8]| object_field_value(key.get_nanbox_f64().to_bits(), name);
        let number = |field: &[u8], name| {
            let value = option(field);
            (!value.is_undefined())
                .then(|| int_option(value, name, i32::MIN as f64..=i32::MAX as f64))
        };
        let padding = number(b"padding", "options.padding").map(|padding| padding as i32);
        Self {
            rsa_pss: padding == Some(6),
            padding,
            salt_len: number(b"saltLength", "options.saltLength").map(|length| length as i32),
            ieee_p1363: {
                let encoding = f64::from_bits(option(b"dsaEncoding").bits());
                match name_bytes(encoding).as_deref() {
                    Some(b"ieee-p1363") => true,
                    Some(b"der") => false,
                    None if JSValue::from_bits(encoding.to_bits()).is_undefined() => false,
                    _ => perry_runtime::validators::throw_invalid_arg_value(
                        "options.dsaEncoding",
                        "is invalid",
                        &super::mac::inspected(encoding),
                    ),
                }
            },
        }
    }

    /// The bytes of salt of a new PSS signature. OpenSSL makes them as many as
    /// fit unless `saltLength` says otherwise.
    pub(super) fn signed_salt_len(
        &self,
        alg: RsaDigestKind,
        key: &RsaPrivateKey,
    ) -> Result<usize, KeyRefusal> {
        if self
            .salt_len
            .is_some_and(|length| length < SALT_LEN_AUTO_DIGEST_MAX)
        {
            return Err(INVALID_SALT_LEN);
        }
        let most = longest_salt(alg, key).ok_or(super::key_material::TOO_LARGE_FOR_KEY)?;
        let length = match self.salt_len {
            None | Some(SALT_LEN_AUTO | SALT_LEN_MAX) => most,
            Some(SALT_LEN_DIGEST) => alg.output_len(),
            Some(SALT_LEN_AUTO_DIGEST_MAX) => most.min(alg.output_len()),
            Some(length) => length as usize,
        };
        if length > most {
            return Err(super::key_material::TOO_LARGE_FOR_KEY);
        }
        Ok(length)
    }

    /// The bytes of salt that a PSS signature must have, or `None` for any
    /// number: the signature shows its own.
    pub(super) fn verified_salt_len(
        &self,
        alg: RsaDigestKind,
        key: &RsaPublicKey,
    ) -> Result<Option<usize>, KeyRefusal> {
        Ok(match self.salt_len {
            None | Some(SALT_LEN_AUTO | SALT_LEN_AUTO_DIGEST_MAX) => None,
            Some(SALT_LEN_DIGEST) => Some(alg.output_len()),
            Some(SALT_LEN_MAX) => longest_salt(alg, key),
            Some(length) => Some(usize::try_from(length).map_err(|_| INVALID_SALT_LEN)?),
        })
    }
}

pub(super) fn sign_rsa_data(
    alg: RsaDigestKind,
    private_key: RsaPrivateKey,
    data: &[u8],
) -> Option<Vec<u8>> {
    // Deterministic PKCS#1 v1.5 over the prehash: byte-identical to
    // `SigningKey::<D>::sign`, and it needs no `AssociatedOid`.
    private_key
        .sign(alg.pkcs1v15_scheme(), &alg.digest(data))
        .ok()
}

pub(super) fn sign_rsa_pss_data(
    alg: RsaDigestKind,
    private_key: RsaPrivateKey,
    data: &[u8],
    salt_len: usize,
) -> Option<Vec<u8>> {
    fn sign<D>(private_key: RsaPrivateKey, data: &[u8], salt_len: usize) -> Option<Vec<u8>>
    where
        D: rsa::sha2::Digest + rsa::sha2::digest::FixedOutputReset,
    {
        let mut rng = rand::rngs::SysRng;
        RsaPssSigningKey::<D>::new_with_salt_len(private_key, salt_len)
            .try_sign_with_rng(&mut rng, data)
            .ok()
            .map(|signature| signature.to_bytes().to_vec())
    }
    with_digest!(alg, D => sign::<D>(private_key, data, salt_len))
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
    salt_len: Option<usize>,
) -> bool {
    fn verify<D>(
        public_key: RsaPublicKey,
        data: &[u8],
        signature: &RsaPssSignature,
        salt_len: Option<usize>,
    ) -> bool
    where
        D: rsa::sha2::Digest + rsa::sha2::digest::FixedOutputReset,
    {
        let key = match salt_len {
            Some(length) => RsaPssVerifyingKey::<D>::new_with_salt_len(public_key, length),
            None => RsaPssVerifyingKey::<D>::new_with_auto_salt_len(public_key),
        };
        key.verify(data, signature).is_ok()
    }
    with_digest!(alg, D => verify::<D>(public_key, data, signature, salt_len))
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
        let decode = |tag| decode_string_bytes_with_tag(&text, tag);
        for one_byte in [EncodingTag::Latin1, EncodingTag::Ascii] {
            assert_eq!(decode(one_byte), [0xe9, 0xac, 0x3d, 0x00, 0x3d]);
        }
        assert_eq!(
            decode(EncodingTag::Utf16Le),
            [0xe9, 0, 0xac, 0x20, 0x3d, 0xd8, 0x00, 0xde, 0x3d, 0xd8]
        );
        assert_eq!(
            decode(EncodingTag::Utf8),
            "\u{e9}\u{20ac}\u{1f600}\u{fffd}".as_bytes()
        );
    }
}

#[cfg(test)]
#[path = "key_input_tests.rs"]
mod key_input_tests;

#[cfg(test)]
#[path = "key_kdf_limits_tests.rs"]
mod key_kdf_limits_tests;
