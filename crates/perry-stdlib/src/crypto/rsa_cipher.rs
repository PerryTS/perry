//! `publicEncrypt`, `privateDecrypt`, `privateEncrypt` and `publicDecrypt` with
//! the padding and digests their options name.
use super::*;
use rsa::pkcs1v15::Pkcs1v15Encrypt;
use rsa::sha2::digest::{
    FixedOutput, FixedOutputReset, HashMarker, Output, OutputSizeUser, Reset, Update, consts::U4,
    typenum::Unsigned,
};
use rsa::sha2::{
    Digest, Sha224 as RsaSha224, Sha512_224 as RsaSha512_224, Sha512_256 as RsaSha512_256,
};

pub(super) const PKCS1: i32 = 1;
const NO_PADDING: i32 = 3;
pub(super) const OAEP: i32 = 4;

const INVALID_DIGEST: KeyRefusal = ("Invalid digest used", "ERR_OSSL_EVP_INVALID_DIGEST");
const UNKNOWN_PADDING: KeyRefusal = (
    "error:02000076:rsa routines::unknown padding type",
    "ERR_OSSL_RSA_UNKNOWN_PADDING_TYPE",
);
const ILLEGAL_PADDING: KeyRefusal = (
    "error:1C8000A5:Provider routines::illegal or unsupported padding mode",
    "ERR_OSSL_ILLEGAL_OR_UNSUPPORTED_PADDING_MODE",
);
const TOO_SMALL_FOR_KEY: KeyRefusal = (
    "error:0200007A:rsa routines::data too small for key size",
    "ERR_OSSL_RSA_DATA_TOO_SMALL_FOR_KEY_SIZE",
);
const TOO_SMALL: KeyRefusal = (
    "error:0200006F:rsa routines::data too small",
    "ERR_OSSL_RSA_DATA_TOO_SMALL",
);
const LONGER_THAN_MODULUS: KeyRefusal = (
    "error:0200006C:rsa routines::data greater than mod len",
    "ERR_OSSL_RSA_DATA_GREATER_THAN_MOD_LEN",
);
const TOO_LARGE_FOR_MODULUS: KeyRefusal = (
    "error:02000084:rsa routines::data too large for modulus",
    "ERR_OSSL_RSA_DATA_TOO_LARGE_FOR_MODULUS",
);
const OAEP_DECODING: KeyRefusal = (
    "error:02000079:rsa routines::oaep decoding error",
    "ERR_OSSL_RSA_OAEP_DECODING_ERROR",
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum OaepDigest {
    Rsa(RsaDigestKind),
    Sha512_224,
    Sha512_256,
    Md5,
    Ripemd160,
}

const SHA1: OaepDigest = OaepDigest::Rsa(RsaDigestKind::Sha1);

impl OaepDigest {
    fn named(name: &[u8]) -> Result<Self, KeyRefusal> {
        let name = String::from_utf8_lossy(name).to_ascii_lowercase();
        // `known` is a name of Perry's own, which no program may give.
        match (kdf::digest_name(&name), name.as_str()) {
            (Some("md5"), _) => Ok(Self::Md5),
            (Some("sha512256"), _) => Ok(Self::Sha512_256),
            (_, "sha512-224" | "sha2-512/224" | "sha-512/224" | "rsa-sha512/224") => {
                Ok(Self::Sha512_224)
            }
            (_, "ripemd160" | "ripemd" | "rmd160" | "rsa-ripemd160") => Ok(Self::Ripemd160),
            (known, name) => normalize_sign_algorithm(known.unwrap_or(name).as_bytes())
                .map(Self::Rsa)
                .ok_or(INVALID_DIGEST),
        }
    }
}

/// `$body` with `$type` as the digest that `$digest` names.
macro_rules! with_digest {
    ($digest:expr, $type:ident => $body:expr) => {
        match $digest {
            OaepDigest::Rsa(RsaDigestKind::Sha1) => {
                type $type = Sha1;
                $body
            }
            OaepDigest::Rsa(RsaDigestKind::Sha224) => {
                type $type = RsaSha224;
                $body
            }
            OaepDigest::Rsa(RsaDigestKind::Sha256) => {
                type $type = RsaSha256;
                $body
            }
            OaepDigest::Rsa(RsaDigestKind::Sha384) => {
                type $type = RsaSha384;
                $body
            }
            OaepDigest::Rsa(RsaDigestKind::Sha512) => {
                type $type = RsaSha512;
                $body
            }
            OaepDigest::Sha512_224 => {
                type $type = RsaSha512_224;
                $body
            }
            OaepDigest::Sha512_256 => {
                type $type = RsaSha512_256;
                $body
            }
            OaepDigest::Md5 => {
                type $type = Md5;
                $body
            }
            OaepDigest::Ripemd160 => {
                type $type = ripemd::Ripemd160;
                $body
            }
        }
    };
}

/// The digest of the OAEP mask, named at run time: a type for each pair of
/// digests would add 230 KB to a program. The `rsa` crate hashes the seed and a
/// counter from 0 up, and takes an output of a fixed size. This one is four
/// bytes, which divides the size of every digest here, so the counter is turned
/// into the one of the block that holds them.
struct MaskDigest {
    digest: OaepDigest,
    input: Vec<u8>,
    block: Vec<u8>,
}

impl MaskDigest {
    fn new(digest: OaepDigest) -> Self {
        Self {
            digest,
            input: Vec::new(),
            block: Vec::new(),
        }
    }
}

/// `Digest` asks for it; the padding is built with `MaskDigest::new`.
impl Default for MaskDigest {
    fn default() -> Self {
        Self::new(SHA1)
    }
}

impl HashMarker for MaskDigest {}

impl OutputSizeUser for MaskDigest {
    type OutputSize = U4;
}

impl Update for MaskDigest {
    fn update(&mut self, data: &[u8]) {
        self.input.extend_from_slice(data);
    }
}

impl Reset for MaskDigest {
    fn reset(&mut self) {
        self.input.clear();
    }
}

impl FixedOutput for MaskDigest {
    fn finalize_into(mut self, out: &mut Output<Self>) {
        FixedOutputReset::finalize_into_reset(&mut self, out);
    }
}

impl FixedOutputReset for MaskDigest {
    fn finalize_into_reset(&mut self, out: &mut Output<Self>) {
        let (_, counter) = self
            .input
            .split_last_chunk_mut::<4>()
            .expect("MGF1 hashes a counter");
        let start = u32::from_be_bytes(*counter) as usize * U4::USIZE;
        // No block yet: the counter is 0.
        let size = self.block.len().max(1);
        if start.is_multiple_of(size) {
            *counter = ((start / size) as u32).to_be_bytes();
            self.block = with_digest!(self.digest, D => D::digest(&self.input).to_vec());
        }
        let rest = &self.block[start % self.block.len()..];
        out.copy_from_slice(&rest[..U4::USIZE]);
        self.input.clear();
    }
}

fn oaep<D: Digest>(mask: OaepDigest, label: &[u8]) -> Oaep<D, MaskDigest> {
    Oaep {
        digest: D::new(),
        mgf_digest: MaskDigest::new(mask),
        label: Some(label.into()),
    }
}

/// The options of an RSA transform, checked.
pub(super) struct RsaOptions {
    padding: i32,
    hash: Option<Vec<u8>>,
    mask_hash: Option<Vec<u8>>,
    label: Zeroizing<Vec<u8>>,
}

impl RsaOptions {
    /// The digest of OAEP and of its mask.
    fn digests(&self) -> Result<(OaepDigest, OaepDigest), KeyRefusal> {
        let named = |name: &Option<Vec<u8>>| name.as_deref().map(OaepDigest::named).transpose();
        let hash = named(&self.hash)?.unwrap_or(SHA1);
        Ok((hash, named(&self.mask_hash)?.unwrap_or(hash)))
    }
}

/// `value` as node reads `padding`: a falsy one is `default`.
fn padding_number(value: f64, default: i32) -> i32 {
    if !js_truthy(value) {
        return default;
    }
    let number = perry_runtime::builtins::js_number_coerce(value).trunc();
    if number.is_finite() {
        number.rem_euclid(4_294_967_296.0) as u32 as i32
    } else {
        0
    }
}

/// The key text, the bytes of `buffer` and the options of an RSA transform. As
/// in Node, every type is checked before the key is parsed.
pub(super) unsafe fn rsa_arguments(
    key: f64,
    buffer: f64,
    arg: KeyArg,
    private: bool,
    default_padding: i32,
) -> (Zeroizing<String>, Zeroizing<Vec<u8>>, RsaOptions) {
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(key);
    let buffer = scope.root_nanbox_f64(buffer);
    let [padding, hash, mask_hash, encoding, label] =
        std::array::from_fn(|_| scope.root_nanbox_f64(undefined));
    let mut padding_value = default_padding;
    let mut buffer_encoding = None;
    let mut label_encoding = None;
    let pem = key_input_pem_after(key.get_nanbox_f64(), arg, private, || {
        if !is_byte_source(key.get_nanbox_f64()) {
            for (option, name) in [
                (&padding, "padding"),
                (&hash, "oaepHash"),
                (&mask_hash, "mgf1Hash"),
                (&encoding, "encoding"),
                (&label, "oaepLabel"),
            ] {
                let bits = key.get_nanbox_f64().to_bits();
                option.set_nanbox_f64(f64::from_bits(
                    object_field_value(bits, name.as_bytes()).bits(),
                ));
            }
        }
        for (digest, name) in [(&hash, "key.oaepHash"), (&mask_hash, "key.mgf1Hash")] {
            let digest = digest.get_nanbox_f64();
            if !JSValue::from_bits(digest.to_bits()).is_undefined() {
                perry_runtime::validators::validate_string(digest, name);
            }
        }
        if !JSValue::from_bits(label.get_nanbox_f64().to_bits()).is_undefined() {
            check_bytes_argument(label.get_nanbox_f64(), "key.oaepLabel");
            label_encoding = string_encoding(label.get_nanbox_f64(), encoding.get_nanbox_f64());
        }
        check_bytes_argument(buffer.get_nanbox_f64(), "buffer");
        buffer_encoding = string_encoding(buffer.get_nanbox_f64(), encoding.get_nanbox_f64());
        padding_value = padding_number(padding.get_nanbox_f64(), default_padding);
    });
    let label = label.get_nanbox_f64();
    let options = RsaOptions {
        padding: padding_value,
        hash: name_bytes(hash.get_nanbox_f64()),
        mask_hash: name_bytes(mask_hash.get_nanbox_f64()),
        label: if JSValue::from_bits(label.to_bits()).is_undefined() {
            Zeroizing::default()
        } else {
            encoded_argument_bytes(label, label_encoding)
        },
    };
    let buffer = encoded_argument_bytes(buffer.get_nanbox_f64(), buffer_encoding);
    (pem, buffer, options)
}

/// `bytes` with zeros before it, as long as the modulus of a key.
fn left_padded(bytes: &[u8], size: usize) -> Zeroizing<Vec<u8>> {
    let start = bytes.iter().position(|byte| *byte != 0);
    let bytes = &bytes[start.unwrap_or(bytes.len())..];
    let mut padded = Zeroizing::new(vec![0; size]);
    padded[size - bytes.len()..].copy_from_slice(bytes);
    padded
}

/// Refuses data that is no number below the modulus of `key`.
fn check_modulus(key: &impl PublicKeyParts, data: &[u8]) -> Result<(), KeyRefusal> {
    if RsaBigUint::from_bytes_be(data) >= rsa_n(key) {
        return Err(TOO_LARGE_FOR_MODULUS);
    }
    Ok(())
}

/// Without padding, the data to encrypt is as long as the modulus.
fn check_unpadded(key: &impl PublicKeyParts, data: &[u8]) -> Result<(), KeyRefusal> {
    match data.len().cmp(&key.size()) {
        std::cmp::Ordering::Less => Err(TOO_SMALL_FOR_KEY),
        std::cmp::Ordering::Greater => Err(TOO_LARGE_FOR_KEY),
        std::cmp::Ordering::Equal => check_modulus(key, data),
    }
}

fn public_operation(key: &RsaPublicKey, data: &[u8]) -> Zeroizing<Vec<u8>> {
    let result = RsaBigUint::from_bytes_be(data).modpow(&rsa_e(key), &rsa_n(key));
    left_padded(&result.to_bytes_be(), key.size())
}

fn private_operation(key: &RsaPrivateKey, data: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let data = BoxedUint::from_be_slice(data, key.n_bits_precision()).ok()?;
    let mut rng = rand::rngs::SysRng;
    let result = rsa::hazmat::rsa_decrypt_and_check(key, Some(&mut rng), &data).ok()?;
    let bytes = Zeroizing::new(result.to_be_bytes().into_vec());
    Some(Zeroizing::new(bytes[bytes.len() - key.size()..].to_vec()))
}

pub(super) fn public_encrypt(
    key: &RsaPublicKey,
    data: &[u8],
    options: &RsaOptions,
) -> Result<Vec<u8>, KeyRefusal> {
    let (hash, mask) = options.digests()?;
    let encrypted = match options.padding {
        PKCS1 => key.encrypt(&mut rand::rngs::SysRng, Pkcs1v15Encrypt, data),
        OAEP => with_digest!(hash, D => {
            key.encrypt(&mut rand::rngs::SysRng, oaep::<D>(mask, &options.label), data)
        }),
        NO_PADDING => {
            check_unpadded(key, data)?;
            return Ok(public_operation(key, data).to_vec());
        }
        _ => return Err(UNKNOWN_PADDING),
    };
    encrypted.map_err(|_| TOO_LARGE_FOR_KEY)
}

pub(super) fn private_decrypt(
    key: &RsaPrivateKey,
    data: &[u8],
    options: &RsaOptions,
) -> Result<Vec<u8>, KeyRefusal> {
    let (hash, mask) = options.digests()?;
    if !matches!(options.padding, PKCS1 | NO_PADDING | OAEP) {
        return Err(UNKNOWN_PADDING);
    }
    if data.is_empty() {
        return Err(TOO_SMALL);
    }
    if data.len() > key.size() {
        return Err(LONGER_THAN_MODULUS);
    }
    check_modulus(key, data)?;
    let data = left_padded(data, key.size());
    match options.padding {
        // Wrong padding gives a message made from the key and the data, not an
        // error: an error would let a caller decrypt without the key.
        PKCS1 => key
            .decrypt_blinded(&mut rand::rngs::SysRng, Pkcs1v15Encrypt, &data)
            .map_err(|_| UNSUPPORTED_OPERATION),
        OAEP => with_digest!(hash, D => {
            key.decrypt_blinded(&mut rand::rngs::SysRng, oaep::<D>(mask, &options.label), &data)
        })
        .map_err(|_| OAEP_DECODING),
        _ => private_operation(key, &data)
            .map(|bytes| bytes.to_vec())
            .ok_or(UNSUPPORTED_OPERATION),
    }
}

pub(super) fn private_encrypt(
    key: &RsaPrivateKey,
    data: &[u8],
    options: &RsaOptions,
) -> Result<Vec<u8>, KeyRefusal> {
    options.digests()?;
    match options.padding {
        // The type-1 block of an unprefixed signature.
        PKCS1 => key
            .sign(Pkcs1v15Sign::new_unprefixed(), data)
            .map_err(|_| TOO_LARGE_FOR_KEY),
        NO_PADDING => {
            check_unpadded(key, data)?;
            private_operation(key, data)
                .map(|bytes| bytes.to_vec())
                .ok_or(UNSUPPORTED_OPERATION)
        }
        _ => Err(ILLEGAL_PADDING),
    }
}

pub(super) fn public_decrypt(
    key: &RsaPublicKey,
    data: &[u8],
    options: &RsaOptions,
) -> Result<Vec<u8>, KeyRefusal> {
    options.digests()?;
    if !matches!(options.padding, PKCS1 | NO_PADDING) {
        return Err(ILLEGAL_PADDING);
    }
    if data.len() > key.size() {
        return Err(LONGER_THAN_MODULUS);
    }
    check_modulus(key, data)?;
    let block = public_operation(key, data);
    if options.padding == NO_PADDING {
        return Ok(block.to_vec());
    }
    type_1_message(&block).map(<[u8]>::to_vec)
}

/// The message in a type-1 block: 00 01, at least eight FF, 00, the message.
fn type_1_message(block: &[u8]) -> Result<&[u8], KeyRefusal> {
    let [0, kind, rest @ ..] = block else {
        return Err((
            "error:0200008A:rsa routines::invalid padding",
            "ERR_OSSL_RSA_INVALID_PADDING",
        ));
    };
    if *kind != 1 {
        return Err((
            "error:0200006A:rsa routines::block type is not 01",
            "ERR_OSSL_RSA_BLOCK_TYPE_IS_NOT_01",
        ));
    }
    match rest.iter().position(|byte| *byte != 0xff) {
        None => Err((
            "error:02000071:rsa routines::null before block missing",
            "ERR_OSSL_RSA_NULL_BEFORE_BLOCK_MISSING",
        )),
        Some(end) if rest[end] != 0 => Err((
            "error:02000066:rsa routines::bad fixed header decrypt",
            "ERR_OSSL_RSA_BAD_FIXED_HEADER_DECRYPT",
        )),
        Some(end) if end < 8 => Err((
            "error:02000067:rsa routines::bad pad byte count",
            "ERR_OSSL_RSA_BAD_PAD_BYTE_COUNT",
        )),
        Some(end) => Ok(&rest[end + 1..]),
    }
}
