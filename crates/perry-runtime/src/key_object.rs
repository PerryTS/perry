//! The `KeyObject`s of `node:crypto`: ordinary objects whose native payload
//! holds the key (`native_payload.rs`). perry-stdlib makes and reads them; the
//! key never becomes a JavaScript value here, except where a program exports it.
use crate::closure::{ClosureHeader, JsThis, FN_BUILTIN};
use crate::native_payload::{self, NativePayloadFamily, PayloadPrototype};
use crate::object::ObjectHeader;
use crate::value::{js_nanbox_pointer, JSValue};
use zeroize::Zeroizing;

/// What an asymmetric `KeyObject` holds.
#[derive(Clone)]
pub struct AsymmetricKey {
    /// The PEM of the key, or perry-stdlib's surrogate of it.
    pub text: Zeroizing<String>,
    pub private: bool,
    /// 1 rsa, 2 ec (P-256), 3 ed25519, 4 x25519, 5 ec (P-384), 6 ec (P-521),
    /// 7/8/9 ML-KEM-512/768/1024, 10/11/12 ML-DSA-44/65/87, 13 ec (secp256k1).
    pub asym_type: u8,
}

/// Without the text: a debug print can end up in a log.
impl std::fmt::Debug for AsymmetricKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsymmetricKey").finish_non_exhaustive()
    }
}

/// What a secret `KeyObject` holds.
#[derive(Clone)]
pub struct SecretKey {
    pub bytes: Zeroizing<Vec<u8>>,
}

/// A key on its way to another thread, or into a clone.
#[derive(Clone)]
pub(crate) enum KeyCopy {
    Asymmetric(AsymmetricKey),
    Secret(SecretKey),
    Crypto(crate::crypto_key::CryptoKey),
}

/// Without the key, as for [`AsymmetricKey`].
impl std::fmt::Debug for KeyCopy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyCopy").finish_non_exhaustive()
    }
}

macro_rules! family {
    ($name:ident, $class_id:ident, $class:literal, $install:ident) => {
        static $name: NativePayloadFamily = NativePayloadFamily {
            class_id: crate::native_class_ids::$class_id,
            links_owner: false,
            name: $class,
            constructor_export: Some(("crypto", concat!("#", $class))),
            constructor_length: 1,
            install_prototype: $install,
        };
    };
}
family!(
    PUBLIC_KEY,
    CRYPTO_PUBLIC_KEY,
    "PublicKeyObject",
    install_key_prototype
);
family!(
    PRIVATE_KEY,
    CRYPTO_PRIVATE_KEY,
    "PrivateKeyObject",
    install_key_prototype
);
family!(
    SECRET_KEY,
    CRYPTO_SECRET_KEY,
    "SecretKeyObject",
    install_secret_prototype
);

static THREAD_CODEC: crate::thread_hook_slots::KeyThreadCodec =
    crate::thread_hook_slots::KeyThreadCodec {
        read: copy_for_thread,
        build: from_copy,
    };

/// Called before the first key is made.
pub(crate) fn arm_thread_codec() {
    crate::thread_hook_slots::arm_key_thread_codec(&THREAD_CODEC);
}

fn copy_for_thread(value: f64) -> Option<KeyCopy> {
    if let Some(key) = asymmetric_key(value) {
        return Some(KeyCopy::Asymmetric(key));
    }
    if let Some(bytes) = secret_key_bytes(value) {
        return Some(KeyCopy::Secret(SecretKey { bytes }));
    }
    crate::crypto_key::crypto_key(value).map(KeyCopy::Crypto)
}

fn from_copy(key: KeyCopy) -> f64 {
    match key {
        KeyCopy::Asymmetric(key) => new_key_object(key),
        KeyCopy::Secret(key) => new_secret_key(key.bytes),
        KeyCopy::Crypto(key) => crate::crypto_key::new_crypto_key(key),
    }
}

/// An asymmetric `KeyObject` that holds `key`.
pub fn new_key_object(key: AsymmetricKey) -> f64 {
    let family = if key.private {
        &PRIVATE_KEY
    } else {
        &PUBLIC_KEY
    };
    arm_thread_codec();
    let bytes = key.text.capacity();
    native_payload::alloc(family, key, bytes, &[])
}

/// A secret `KeyObject` that holds `bytes`.
pub fn new_secret_key(bytes: Zeroizing<Vec<u8>>) -> f64 {
    arm_thread_codec();
    let size = bytes.capacity();
    native_payload::alloc(&SECRET_KEY, SecretKey { bytes }, size, &[])
}

/// The key of a secret `KeyObject`; `None` for every other value.
///
/// # Safety
/// As for [`borrow`].
unsafe fn borrow_secret<'a>(value: f64) -> Option<&'a SecretKey> {
    let key = native_payload::payload_mut::<SecretKey>(value, &SECRET_KEY).ok()?;
    Some(key)
}

/// A copy of the bytes of a secret `KeyObject`; `None` for every other value.
pub fn secret_key_bytes(value: f64) -> Option<Zeroizing<Vec<u8>>> {
    unsafe { borrow_secret(value) }.map(|key| key.bytes.clone())
}

/// Whether `value` is a secret `KeyObject`.
pub fn is_secret_key(value: f64) -> bool {
    unsafe { borrow_secret(value) }.is_some()
}

/// The key of an asymmetric `KeyObject`; `None` for every other value.
///
/// # Safety
/// The caller neither allocates a value nor calls JavaScript while it holds the
/// reference.
unsafe fn borrow<'a>(value: f64) -> Option<&'a AsymmetricKey> {
    let object = native_payload::any_object(value)?;
    let family = match (*object).class_id {
        crate::native_class_ids::CRYPTO_PUBLIC_KEY => &PUBLIC_KEY,
        crate::native_class_ids::CRYPTO_PRIVATE_KEY => &PRIVATE_KEY,
        _ => return None,
    };
    let key = native_payload::payload_mut::<AsymmetricKey>(value, family).ok()?;
    Some(key)
}

/// A copy of the key an asymmetric `KeyObject` holds; `None` for every other
/// value.
pub fn asymmetric_key(value: f64) -> Option<AsymmetricKey> {
    unsafe { borrow(value) }.cloned()
}

/// The kind (1 public, 2 private) and the key type of an asymmetric
/// `KeyObject`; `None` for every other value.
pub fn asymmetric_key_meta(value: f64) -> Option<(u8, u8)> {
    let key = unsafe { borrow(value) }?;
    Some((1 + u8::from(key.private), key.asym_type))
}

/// Whether two asymmetric `KeyObject`s hold one key; `None` when one is no such
/// object.
pub(crate) fn same_asymmetric_key(left: f64, right: f64) -> Option<bool> {
    if left.to_bits() == right.to_bits() {
        return asymmetric_key_meta(left).map(|_| true);
    }
    let (left, right) = unsafe { (borrow(left)?, borrow(right)?) };
    Some(left.private == right.private && *left.text == *right.text)
}

/// Whether `value` is a `KeyObject`.
pub(crate) fn is_key_object(value: f64) -> bool {
    asymmetric_key_meta(value).is_some() || is_secret_key(value)
}

/// Whether two `KeyObject`s hold one key.
pub(crate) fn same_key(left: f64, right: f64) -> bool {
    if let Some(same) = same_asymmetric_key(left, right) {
        return same;
    }
    if left.to_bits() == right.to_bits() {
        return is_secret_key(left);
    }
    match unsafe { (borrow_secret(left), borrow_secret(right)) } {
        (Some(left), Some(right)) => *left.bytes == *right.bytes,
        _ => false,
    }
}

/// The `type` of a `KeyObject`; `None` for every other value.
pub(crate) fn key_type(value: f64) -> Option<&'static str> {
    match asymmetric_key_meta(value) {
        Some((1, _)) => Some("public"),
        Some(_) => Some("private"),
        None => is_secret_key(value).then_some("secret"),
    }
}

/// The name of the class of a `KeyObject`; `None` for every other value.
pub(crate) fn class_name(value: f64) -> Option<&'static str> {
    key_type(value).map(|kind| match kind {
        "public" => PUBLIC_KEY.name,
        "private" => PRIVATE_KEY.name,
        _ => SECRET_KEY.name,
    })
}

fn string(text: &str) -> f64 {
    f64::from_bits(JSValue::string_ptr(crate::string::js_string_from_str(text)).bits())
}

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// The receiver of a method or getter of `KeyObject.prototype`.
fn receiver(this: JsThis) -> f64 {
    let value = this.as_f64();
    if !is_key_object(value) {
        crate::fs::validate::throw_type_error_with_code(
            "Value of \"this\" must be of type KeyObject",
            "ERR_INVALID_THIS",
        );
    }
    value
}

/// The receiver of a member only asymmetric keys have.
fn asymmetric_receiver(this: JsThis) -> (f64, u8, u8) {
    let value = receiver(this);
    let Some((kind, asym_type)) = asymmetric_key_meta(value) else {
        crate::fs::validate::throw_type_error_with_code(
            "Value of \"this\" must be of type AsymmetricKeyObject",
            "ERR_INVALID_THIS",
        );
    };
    (value, kind, asym_type)
}

extern "C" fn type_getter(_: *const ClosureHeader, this: JsThis) -> f64 {
    key_type(receiver(this)).map_or_else(undefined, string)
}

extern "C" fn asymmetric_key_type_getter(_: *const ClosureHeader, this: JsThis) -> f64 {
    string(match asymmetric_receiver(this).2 {
        1 => "rsa",
        2 | 5 | 6 | 13 => "ec",
        3 => "ed25519",
        4 => "x25519",
        7 => "ml-kem-512",
        8 => "ml-kem-768",
        9 => "ml-kem-1024",
        10 => "ml-dsa-44",
        11 => "ml-dsa-65",
        12 => "ml-dsa-87",
        _ => return undefined(),
    })
}

extern "C" fn asymmetric_key_details_getter(_: *const ClosureHeader, this: JsThis) -> f64 {
    let curve = match asymmetric_receiver(this).2 {
        2 => "prime256v1",
        5 => "secp384r1",
        6 => "secp521r1",
        13 => "secp256k1",
        _ => "",
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let details = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 1));
    if !curve.is_empty() {
        let name = scope.root_string_ptr(crate::string::js_string_from_str("namedCurve"));
        let curve = scope.root_nanbox_f64(string(curve));
        details.with_mut_ptr(|details| {
            name.with_const_ptr(|name| {
                crate::object::js_object_set_field_by_name(details, name, curve.get_nanbox_f64())
            })
        });
    }
    details.with_mut_ptr(|details: *mut ObjectHeader| js_nanbox_pointer(details as i64))
}

/// Runs the operation `name` of perry-stdlib's key encoders.
fn dispatch(name: &str, args: &[f64]) -> f64 {
    let run = crate::value::JS_NATIVE_WEBCRYPTO_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
    if run.is_null() {
        return undefined();
    }
    let run: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
        unsafe { std::mem::transmute(run) };
    unsafe { run(name.as_ptr(), name.len(), args.as_ptr(), args.len()) }
}

extern "C" fn export(_: *const ClosureHeader, this: JsThis, options: f64) -> f64 {
    let (key, ..) = asymmetric_receiver(this);
    let scope = crate::gc::RuntimeHandleScope::new();
    let (key, options) = (scope.root_nanbox_f64(key), scope.root_nanbox_f64(options));
    // Reading the format can run a getter.
    let format = field_string(options.get_nanbox_f64(), "format");
    let format = format.map(|format| format.to_ascii_lowercase());
    let name = if format.as_deref() == Some("jwk") {
        "keyObjectExportJwk"
    } else {
        "keyObjectExportPem"
    };
    dispatch(name, &[key.get_nanbox_f64(), options.get_nanbox_f64()])
}

extern "C" fn to_crypto_key(
    _: *const ClosureHeader,
    this: JsThis,
    algorithm: f64,
    extractable: f64,
    usages: f64,
) -> f64 {
    let key = receiver(this);
    let args = [key, algorithm, extractable, usages];
    if is_secret_key(key) {
        return secret_to_crypto_key(key, algorithm);
    }
    dispatch("keyObjectToCryptoKey", &args)
}

extern "C" fn equals(_: *const ClosureHeader, this: JsThis, other: f64) -> f64 {
    let key = receiver(this);
    if !is_key_object(other) {
        crate::validators::throw_invalid_arg_type(
            "otherKeyObject",
            "an instance of KeyObject",
            other,
        );
    }
    f64::from_bits(JSValue::bool(same_key(key, other)).bits())
}

/// The copied key of a receiver of a member only secret keys have.
fn secret_receiver(this: JsThis) -> Zeroizing<Vec<u8>> {
    secret_key_bytes(receiver(this)).unwrap_or_else(|| {
        crate::fs::validate::throw_type_error_with_code(
            "Value of \"this\" must be of type SecretKeyObject",
            "ERR_INVALID_THIS",
        )
    })
}

extern "C" fn symmetric_key_size_getter(_: *const ClosureHeader, this: JsThis) -> f64 {
    secret_receiver(this).len() as f64
}

extern "C" fn secret_export(_: *const ClosureHeader, this: JsThis, options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(receiver(this));
    let mut jwk = false;
    if options.to_bits() != crate::value::TAG_UNDEFINED {
        crate::validators::validate_object(options, "options");
        let format = field(options, "format");
        let is = |name: &[u8]| {
            crate::string::with_string_value_bytes(format, |text| text == name) == Some(true)
        };
        jwk = is(b"jwk");
        if !jwk && !is(b"buffer") && format.to_bits() != crate::value::TAG_UNDEFINED {
            crate::validators::throw_invalid_arg_value_inspected(
                "options.format",
                "must be one of: undefined, 'buffer', 'jwk'",
                format,
            );
        }
    }
    // Reading the options can move the key.
    let bytes = secret_receiver(JsThis::from_f64(key.get_nanbox_f64()));
    if !jwk {
        return crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, &bytes);
    }
    use perry_base64::Engine as _;
    let encoded = perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&bytes);
    let encoded = Zeroizing::new(encoded);
    let jwk = scope.root_nanbox_f64(js_nanbox_pointer(
        crate::object::js_object_alloc(0, 2) as i64
    ));
    for (name, text) in [("kty", "oct"), ("k", encoded.as_str())] {
        let text = scope.root_nanbox_f64(string(text));
        let name = crate::string::js_string_from_str(name);
        let object = crate::value::js_nanbox_get_pointer(jwk.get_nanbox_f64()) as *mut ObjectHeader;
        crate::object::js_object_set_field_by_name(object, name, text.get_nanbox_f64());
    }
    jwk.get_nanbox_f64()
}

/// `object[name]`; `undefined` when `object` is no object.
fn field(object: f64, name: &str) -> f64 {
    if !JSValue::from_bits(object.to_bits()).is_pointer() {
        return undefined();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let name = crate::string::js_string_from_str(name);
    let object =
        crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *const ObjectHeader;
    f64::from_bits(crate::object::js_object_get_field_by_name(object, name).bits())
}

fn string_of(value: f64) -> Option<String> {
    crate::string::with_string_value_bytes(value, |bytes| {
        std::str::from_utf8(bytes).ok().map(str::to_string)
    })
    .flatten()
}

fn field_string(object: f64, name: &str) -> Option<String> {
    string_of(field(object, name))
}

/// `secretKeyObject.toCryptoKey(algorithm)`: a new `CryptoKey` over a copy of
/// the key.
fn secret_to_crypto_key(key: f64, algorithm: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(key);
    let algorithm = scope.root_nanbox_f64(algorithm);
    let name = string_of(algorithm.get_nanbox_f64())
        .or_else(|| field_string(algorithm.get_nanbox_f64(), "name"))
        .unwrap_or_default();
    let upper = name.to_ascii_uppercase();
    let algo_id = match upper.as_str() {
        "HMAC" => 1,
        "AES-GCM" => 2,
        "AES-KW" => 3,
        "AES-CBC" => 4,
        "AES-CTR" => 5,
        "HKDF" => 6,
        "PBKDF2" => 7,
        "CHACHA20-POLY1305" => 15,
        "KMAC128" => 23,
        "KMAC256" => 24,
        "AES-OCB" => 25,
        _ => return undefined(),
    };
    let hash = scope.root_nanbox_f64(field(algorithm.get_nanbox_f64(), "hash"));
    let hash_name = string_of(hash.get_nanbox_f64())
        .or_else(|| field_string(hash.get_nanbox_f64(), "name"))
        .unwrap_or_else(|| "SHA-256".to_string());
    let hash_id = match hash_name.to_ascii_uppercase().replace('-', "").as_str() {
        "SHA1" => 1,
        "SHA256" => 2,
        "SHA384" => 3,
        "SHA512" => 4,
        _ => 2,
    };
    // Copied last: a getter of `algorithm` can throw.
    let Some(bytes) = secret_key_bytes(key.get_nanbox_f64()) else {
        return undefined();
    };
    crate::crypto_key::new_crypto_key(crate::crypto_key::CryptoKey {
        bytes,
        meta: crate::crypto_key::CryptoKeyMeta {
            algo: algo_id,
            hash: hash_id,
            kind: 1,
            extractable: true,
            usages: crate::crypto_key::default_usages(algo_id, 1),
            bit_length: 0,
        },
    })
}

macro_rules! builtin {
    ($body:path, $n:tt) => {
        crate::fn_info!($body, $n; with_declared($n), with_flags(FN_BUILTIN))
    };
}

/// The members of `KeyObject.prototype`.
pub(crate) fn install_base_prototype(proto: *mut ObjectHeader) {
    let _no_gc = crate::gc::GcSuppressScope::new();
    let mut proto_builder = PayloadPrototype::from_raw(proto);
    proto_builder.getter(
        "type",
        crate::fn_info!(#[realm("node:crypto.KeyObject.prototype.type.<get>")] export crate::key_object::type_getter, 0; with_declared(0), with_flags(FN_BUILTIN)),
    );
    proto_builder.method(
        "toCryptoKey",
        crate::fn_info!(#[realm("node:crypto.KeyObject.prototype.toCryptoKey")] export crate::key_object::to_crypto_key, 3; with_declared(3), with_flags(FN_BUILTIN)),
        3,
    );
    proto_builder.method(
        "equals",
        crate::fn_info!(#[realm("node:crypto.KeyObject.prototype.equals")] export crate::key_object::equals, 1; with_declared(1), with_flags(FN_BUILTIN)),
        1,
    );
    crate::object::global_this::set_intrinsic_to_string_tag(proto, "KeyObject");
}

/// The members of the prototype under both kinds of asymmetric key.
pub(crate) fn install_asymmetric_prototype(proto: *mut ObjectHeader) {
    let _no_gc = crate::gc::GcSuppressScope::new();
    let mut proto = PayloadPrototype::from_raw(proto);
    proto.getter("asymmetricKeyType", builtin!(asymmetric_key_type_getter, 0));
    proto.getter(
        "asymmetricKeyDetails",
        builtin!(asymmetric_key_details_getter, 0),
    );
}

fn install_key_prototype(proto: &mut PayloadPrototype) {
    proto.method("export", builtin!(export, 1), 1);
}

fn install_secret_prototype(proto: &mut PayloadPrototype) {
    proto.getter("symmetricKeySize", builtin!(symmetric_key_size_getter, 0));
    proto.method("export", builtin!(secret_export, 1), 1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto_key::{
        crypto_key, new_crypto_key, same_crypto_key, CryptoKey, CryptoKeyMeta,
    };
    use std::cell::Cell;

    std::thread_local! {
        static DROPPED: Cell<u32> = const { Cell::new(0) };
    }

    impl Drop for AsymmetricKey {
        fn drop(&mut self) {
            DROPPED.with(|count| count.set(count.get() + 1));
        }
    }

    fn key(text: &str, private: bool, asym_type: u8) -> f64 {
        new_key_object(AsymmetricKey {
            text: Zeroizing::new(text.to_owned()),
            private,
            asym_type,
        })
    }

    #[test]
    fn a_key_object_is_an_object_that_answers_its_kind_and_type() {
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let public = key("one", false, 3);
        let private = key("one", true, 12);
        assert!(JSValue::from_bits(public.to_bits()).is_pointer());
        assert_eq!(asymmetric_key_meta(public), Some((1, 3)));
        assert_eq!(asymmetric_key_meta(private), Some((2, 12)));
        assert_eq!(asymmetric_key(public).unwrap().text.as_str(), "one");
        assert_eq!(asymmetric_key_meta(string("one")), None);
        assert_eq!(asymmetric_key_meta(1.0), None);

        assert_eq!(same_asymmetric_key(public, public), Some(true));
        let text = string("one");
        assert_eq!(same_asymmetric_key(text, text), None);
        assert_eq!(
            same_asymmetric_key(public, key("one", false, 3)),
            Some(true)
        );
        assert_eq!(
            same_asymmetric_key(public, key("two", false, 3)),
            Some(false)
        );
        assert_eq!(same_asymmetric_key(public, private), Some(false));
        assert_eq!(same_asymmetric_key(public, string("one")), None);
    }

    /// A program that never names `crypto.KeyObject` finds its members too.
    #[test]
    fn a_key_object_has_the_members_of_the_base_prototype() {
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let public = key("one", false, 3);
        for name in [
            "equals",
            "toCryptoKey",
            "type",
            "asymmetricKeyType",
            "export",
        ] {
            let name = string(name);
            let member = unsafe { crate::object::js_object_get_property_key(public, name) };
            assert_ne!(member.to_bits(), crate::value::TAG_UNDEFINED);
        }
    }

    /// In a frame of its own, so that no register still names one of them.
    #[inline(never)]
    fn make_dead_keys(count: u32) {
        for _ in 0..count {
            key("dead", true, 1);
        }
    }

    #[test]
    fn a_dead_key_object_drops_its_key_once() {
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        crate::gc::register_runtime_handle_root_scanner_for_tests();
        let scope = crate::gc::RuntimeHandleScope::new();
        let held = scope.root_nanbox_f64(key("held", true, 1));
        make_dead_keys(8);
        let before = DROPPED.with(Cell::get);
        for _ in 0..3 {
            crate::gc::js_gc_collect();
        }
        assert_eq!(DROPPED.with(Cell::get) - before, 8);
        assert_eq!(asymmetric_key_meta(held.get_nanbox_f64()), Some((2, 1)));
    }

    #[test]
    fn a_message_that_is_never_received_drops_its_keys() {
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let value = key("sent", true, 1);
        let before = DROPPED.with(Cell::get);
        let message =
            unsafe { crate::thread::serialize_message(value.to_bits(), &[], None) }.unwrap();
        assert_eq!(DROPPED.with(Cell::get), before);
        drop(message);
        assert_eq!(DROPPED.with(Cell::get) - before, 1);
        assert_eq!(asymmetric_key(value).unwrap().text.as_str(), "sent");
    }

    #[test]
    fn a_secret_key_and_a_crypto_key_are_told_apart() {
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let secret = new_secret_key(Zeroizing::new(vec![1, 2]));
        let meta = CryptoKeyMeta {
            algo: 1,
            hash: 2,
            kind: 1,
            extractable: false,
            usages: 4,
            bit_length: 0,
        };
        let bytes = Zeroizing::new(vec![1, 2]);
        let crypto = new_crypto_key(CryptoKey { bytes, meta });
        assert_eq!(key_type(secret), Some("secret"));
        assert_eq!(key_type(crypto), None);
        assert!(crypto_key(secret).is_none());
        assert!(secret_key_bytes(crypto).is_none());
        assert!(!same_key(secret, crypto) && !same_crypto_key(secret, crypto));
        assert!(!same_key(
            secret,
            new_secret_key(Zeroizing::new(vec![1, 3]))
        ));

        for value in [secret, crypto] {
            let copy = from_copy(copy_for_thread(value).unwrap());
            assert_ne!(copy.to_bits(), value.to_bits());
            assert!(same_key(value, copy) || same_crypto_key(value, copy));
        }
        assert!(copy_for_thread(string("text")).is_none());
    }

    #[test]
    fn a_copy_for_another_thread_does_not_print_its_text() {
        let key = AsymmetricKey {
            text: Zeroizing::new("text".to_owned()),
            private: true,
            asym_type: 1,
        };
        assert_eq!(format!("{key:?}"), "AsymmetricKey { .. }");
        let key = KeyCopy::Secret(SecretKey {
            bytes: Zeroizing::new(vec![1]),
        });
        assert_eq!(format!("{key:?}"), "KeyCopy { .. }");
    }
}
