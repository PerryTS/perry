//! The `CryptoKey`s of Web Crypto: ordinary objects whose native payload holds
//! the key (`native_payload.rs`), and the values of their getters. perry-stdlib
//! makes and reads them.
use crate::native_payload::{self, NativePayloadFamily};
use crate::object::{ObjectHeader, js_object_alloc, js_object_set_field_by_name};
use crate::value::JSValue;
use zeroize::Zeroizing;

/// What a program can see of a `CryptoKey`. The numbers are perry-stdlib's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CryptoKeyMeta {
    pub algo: u8,
    pub hash: u8,
    /// 1 secret, 2 private, 3 public.
    pub kind: u8,
    pub extractable: bool,
    /// The `CRYPTO_USAGE_*` bits.
    pub usages: u32,
    /// The length in bits, or 0 for that of the bytes.
    pub bit_length: u32,
}

/// What a `CryptoKey` holds.
#[derive(Clone)]
pub struct CryptoKey {
    pub bytes: Zeroizing<Vec<u8>>,
    pub meta: CryptoKeyMeta,
}
/// Zeroizes and frees its own bytes.
impl crate::native_payload::Payload for CryptoKey {
    const RELEASE: crate::native_payload::ReleaseKind = crate::native_payload::ReleaseKind::Leaf;
}

/// Without the bytes: a debug print can end up in a log.
impl std::fmt::Debug for CryptoKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CryptoKey").finish_non_exhaustive()
    }
}

static CRYPTO_KEY: NativePayloadFamily = NativePayloadFamily {
    class_id: crate::native_class_ids::CRYPTO_KEY,
    links_owner: false,
    name: "CryptoKey",
    constructor_export: None,
    constructor_length: 0,
    // The prototype of the global constructor has its members.
    install_prototype: |_| {},
};

/// Makes `CryptoKey.prototype` the prototype of the family.
fn adopt_global_prototype() {
    if !native_payload::adopted_prototype(CRYPTO_KEY.class_id).is_null() {
        return;
    }
    let _no_move = crate::gc::GcSuppressScope::new();
    let prototype = crate::object::builtin_prototype_value("CryptoKey");
    if let Some(prototype) = native_payload::any_object(prototype) {
        native_payload::adopt_prototype(&CRYPTO_KEY, prototype);
    }
}

/// A `CryptoKey` that holds `key`.
pub fn new_crypto_key(key: CryptoKey) -> f64 {
    adopt_global_prototype();
    crate::key_object::arm_thread_codec();
    let bytes = key.bytes.capacity();
    native_payload::alloc(&CRYPTO_KEY, key, bytes, &[])
}

/// The key of a `CryptoKey`; `None` for every other value.
///
/// # Safety
/// The caller neither allocates a value nor calls JavaScript while it holds the
/// reference.
unsafe fn borrow<'a>(value: f64) -> Option<&'a CryptoKey> {
    let key = native_payload::payload_mut::<CryptoKey>(value, &CRYPTO_KEY).ok()?;
    Some(key)
}

/// A copy of what a `CryptoKey` holds; `None` for every other value.
pub fn crypto_key(value: f64) -> Option<CryptoKey> {
    unsafe { borrow(value) }.cloned()
}

/// What a program can see of a `CryptoKey`; `None` for every other value.
pub fn crypto_key_meta(value: f64) -> Option<CryptoKeyMeta> {
    unsafe { borrow(value) }.map(|key| key.meta)
}

/// Whether two `CryptoKey`s hold one key for the same use.
pub(crate) fn same_crypto_key(left: f64, right: f64) -> bool {
    if left.to_bits() == right.to_bits() {
        return crypto_key_meta(left).is_some();
    }
    match unsafe { (borrow(left), borrow(right)) } {
        (Some(left), Some(right)) => left.meta == right.meta && *left.bytes == *right.bytes,
        _ => false,
    }
}

const CRYPTO_USAGE_ENCRYPT: u32 = 1 << 0;
const CRYPTO_USAGE_DECRYPT: u32 = 1 << 1;
const CRYPTO_USAGE_SIGN: u32 = 1 << 2;
const CRYPTO_USAGE_VERIFY: u32 = 1 << 3;
const CRYPTO_USAGE_DERIVE_KEY: u32 = 1 << 4;
const CRYPTO_USAGE_DERIVE_BITS: u32 = 1 << 5;
const CRYPTO_USAGE_WRAP_KEY: u32 = 1 << 6;
const CRYPTO_USAGE_UNWRAP_KEY: u32 = 1 << 7;
const CRYPTO_USAGE_ENCAPSULATE_BITS: u32 = 1 << 8;
const CRYPTO_USAGE_DECAPSULATE_BITS: u32 = 1 << 9;
const CRYPTO_USAGE_ENCAPSULATE_KEY: u32 = 1 << 10;
const CRYPTO_USAGE_DECAPSULATE_KEY: u32 = 1 << 11;

/// The value of the getter `name` of the `CryptoKey` `key`.
pub(crate) unsafe fn crypto_key_property_value(key: f64, name: &[u8]) -> Option<JSValue> {
    let meta = crypto_key_meta(key)?;
    let CryptoKeyMeta {
        kind,
        extractable,
        usages,
        ..
    } = meta;
    match name {
        b"algorithm" => Some(kept_value(key, name, |key| {
            crypto_key_algorithm_value(key, meta)
        })),
        b"extractable" => Some(JSValue::bool(extractable)),
        b"type" => Some(string_value(match kind {
            2 => "private",
            3 => "public",
            _ => "secret",
        })),
        b"usages" => Some(kept_value(key, name, |_| crypto_key_usages_value(usages))),
        _ => None,
    }
}

/// The object that the getter `name` of `key` gives: `make` runs at the first
/// read, and every later one gives the same object.
unsafe fn kept_value(key: f64, name: &[u8], make: impl FnOnce(f64) -> JSValue) -> JSValue {
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(key);
    let state = native_payload::js_state(key.get_nanbox_f64(), &CRYPTO_KEY, true);
    let state = scope.root_nanbox_f64(state);
    let name_string = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let object = JSValue::from_bits(state.get_nanbox_u64());
    if object.is_pointer() {
        let object = object.as_pointer::<ObjectHeader>();
        let kept = crate::object::js_object_get_field_by_name(object, name_string);
        if kept.is_pointer() {
            return kept;
        }
    }
    let value = scope.root_nanbox_f64(f64::from_bits(make(key.get_nanbox_f64()).bits()));
    if JSValue::from_bits(state.get_nanbox_u64()).is_pointer() {
        set_value_field(
            &scope,
            &state,
            name,
            JSValue::from_bits(value.get_nanbox_u64()),
        );
    }
    JSValue::from_bits(value.get_nanbox_u64())
}

unsafe fn crypto_key_algorithm_value(key: f64, meta: CryptoKeyMeta) -> JSValue {
    let CryptoKeyMeta {
        algo,
        hash,
        bit_length,
        ..
    } = meta;
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(key);
    let obj = js_object_alloc(0, 4);
    if obj.is_null() {
        return JSValue::undefined();
    }
    let obj = scope.root_nanbox_u64(JSValue::pointer(obj as *const u8).bits());
    set_string_field(&scope, &obj, b"name", crypto_key_algorithm_name(algo));
    if crypto_key_algorithm_is_rsa(algo) {
        set_rsa_key_fields(&key, &obj);
    }
    if crypto_key_algorithm_has_length(algo) {
        let bits = if bit_length != 0 {
            bit_length as f64
        } else {
            borrow(key.get_nanbox_f64()).map_or(0.0, |key| key.bytes.len() as f64 * 8.0)
        };
        set_value_field(&scope, &obj, b"length", JSValue::number(bits));
    }
    if crypto_key_algorithm_has_hash(algo) {
        let hash_obj = js_object_alloc(0, 1);
        if !hash_obj.is_null() {
            let hash_obj = scope.root_nanbox_u64(JSValue::pointer(hash_obj as *const u8).bits());
            set_string_field(&scope, &hash_obj, b"name", crypto_key_hash_name(hash));
            let hash_value = JSValue::from_bits(hash_obj.get_nanbox_u64());
            set_value_field(&scope, &obj, b"hash", hash_value);
        }
    }
    if let Some(curve) = crypto_key_named_curve(algo) {
        set_string_field(&scope, &obj, b"namedCurve", curve);
    }
    JSValue::from_bits(obj.get_nanbox_u64())
}

/// Adds `modulusLength` and `publicExponent`. They are encoded in the key's DER,
/// and the decoder lives in perry-stdlib.
unsafe fn set_rsa_key_fields(
    key: &crate::gc::RuntimeHandle<'_>,
    algorithm: &crate::gc::RuntimeHandle<'_>,
) {
    let ptr = crate::value::JS_NATIVE_WEBCRYPTO_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
    if ptr.is_null() {
        return;
    }
    let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
        std::mem::transmute(ptr);
    let args = [key.get_nanbox_f64(), algorithm.get_nanbox_f64()];
    let method = "setRsaKeyAlgorithmFields";
    dispatch(method.as_ptr(), method.len(), args.as_ptr(), args.len());
}

fn crypto_key_algorithm_name(algo: u8) -> &'static str {
    match algo {
        1 => "HMAC",
        2 => "AES-GCM",
        3 => "AES-KW",
        4 => "AES-CBC",
        5 => "AES-CTR",
        6 => "HKDF",
        7 => "PBKDF2",
        8 => "ECDSA",
        9 => "ECDH",
        10 => "Ed25519",
        11 => "X25519",
        12 => "RSASSA-PKCS1-v1_5",
        13 => "RSA-OAEP",
        14 => "RSA-PSS",
        15 | 17 => "ECDSA",
        16 | 18 => "ECDH",
        19 => "Argon2d",
        20 => "Argon2i",
        21 => "Argon2id",
        22 => "ChaCha20-Poly1305",
        23 => "KMAC128",
        24 => "KMAC256",
        25 => "AES-OCB",
        26 => "X448",
        27 => "Ed448",
        30 => "ML-KEM-512",
        31 => "ML-KEM-768",
        32 => "ML-KEM-1024",
        33 => "ML-DSA-44",
        34 => "ML-DSA-65",
        35 => "ML-DSA-87",
        _ => "",
    }
}

fn crypto_key_hash_name(hash: u8) -> &'static str {
    match hash {
        1 => "SHA-1",
        3 => "SHA-384",
        4 => "SHA-512",
        _ => "SHA-256",
    }
}

fn crypto_key_algorithm_is_rsa(algo: u8) -> bool {
    matches!(algo, 12..=14)
}

fn crypto_key_algorithm_has_hash(algo: u8) -> bool {
    algo == 1 || crypto_key_algorithm_is_rsa(algo)
}

fn crypto_key_algorithm_has_length(algo: u8) -> bool {
    matches!(algo, 1 | 2 | 3 | 4 | 5 | 21 | 23 | 24 | 25)
}

fn crypto_key_named_curve(algo: u8) -> Option<&'static str> {
    match algo {
        8 | 9 => Some("P-256"),
        15 | 16 => Some("P-384"),
        17 | 18 => Some("P-521"),
        _ => None,
    }
}

unsafe fn crypto_key_usages_value(usages: u32) -> JSValue {
    let entries = [
        (CRYPTO_USAGE_ENCRYPT, "encrypt"),
        (CRYPTO_USAGE_DECRYPT, "decrypt"),
        (CRYPTO_USAGE_SIGN, "sign"),
        (CRYPTO_USAGE_VERIFY, "verify"),
        (CRYPTO_USAGE_DERIVE_KEY, "deriveKey"),
        (CRYPTO_USAGE_DERIVE_BITS, "deriveBits"),
        (CRYPTO_USAGE_WRAP_KEY, "wrapKey"),
        (CRYPTO_USAGE_UNWRAP_KEY, "unwrapKey"),
        (CRYPTO_USAGE_ENCAPSULATE_BITS, "encapsulateBits"),
        (CRYPTO_USAGE_DECAPSULATE_BITS, "decapsulateBits"),
        (CRYPTO_USAGE_ENCAPSULATE_KEY, "encapsulateKey"),
        (CRYPTO_USAGE_DECAPSULATE_KEY, "decapsulateKey"),
    ];
    let count = entries.iter().filter(|(bit, _)| usages & *bit != 0).count();
    let mut arr = crate::array::js_array_alloc(count as u32);
    for (bit, name) in entries {
        if usages & bit == 0 {
            continue;
        }
        let s = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        arr = crate::array::js_array_push(arr, JSValue::string_ptr(s));
    }
    JSValue::array_ptr(arr)
}

unsafe fn set_string_field(
    scope: &crate::gc::RuntimeHandleScope,
    obj: &crate::gc::RuntimeHandle<'_>,
    key: &[u8],
    value: &str,
) {
    let value = string_value(value);
    set_value_field(scope, obj, key, value);
}

unsafe fn set_value_field(
    scope: &crate::gc::RuntimeHandleScope,
    obj: &crate::gc::RuntimeHandle<'_>,
    key: &[u8],
    value: JSValue,
) {
    let value = scope.root_nanbox_f64(f64::from_bits(value.bits()));
    let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let obj = JSValue::from_bits(obj.get_nanbox_u64()).as_pointer::<ObjectHeader>();
    js_object_set_field_by_name(obj.cast_mut(), key, value.get_nanbox_f64());
}

unsafe fn string_value(value: &str) -> JSValue {
    let s = crate::string::js_string_from_bytes(value.as_ptr(), value.len() as u32);
    JSValue::string_ptr(s)
}
