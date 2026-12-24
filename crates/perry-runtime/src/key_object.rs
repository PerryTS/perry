//! The asymmetric `KeyObject`s of `node:crypto`: ordinary objects whose native
//! payload holds the key (`native_payload.rs`). perry-stdlib makes and reads
//! them; the text never becomes a JavaScript value here.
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

macro_rules! family {
    ($name:ident, $class_id:ident, $class:literal) => {
        static $name: NativePayloadFamily = NativePayloadFamily {
            class_id: crate::native_class_ids::$class_id,
            links_owner: false,
            name: $class,
            constructor_export: Some(("crypto", concat!("#", $class))),
            constructor_length: 1,
            install_prototype: install_key_prototype,
        };
    };
}
family!(PUBLIC_KEY, CRYPTO_PUBLIC_KEY, "PublicKeyObject");
family!(PRIVATE_KEY, CRYPTO_PRIVATE_KEY, "PrivateKeyObject");

static THREAD_CODEC: crate::thread_hook_slots::KeyThreadCodec =
    crate::thread_hook_slots::KeyThreadCodec {
        read: asymmetric_key,
        build: new_key_object,
    };

/// A `KeyObject` that holds `key`.
pub fn new_key_object(key: AsymmetricKey) -> f64 {
    let family = if key.private {
        &PRIVATE_KEY
    } else {
        &PUBLIC_KEY
    };
    crate::thread_hook_slots::arm_key_thread_codec(&THREAD_CODEC);
    let bytes = key.text.capacity();
    native_payload::alloc(family, key, bytes, &[])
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
    asymmetric_key_meta(value).is_some() || is_secret(value)
}

fn is_secret(value: f64) -> bool {
    crate::buffer::is_secret_key(crate::value::addr_class::object_ref_addr(value))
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
    string(match asymmetric_key_meta(receiver(this)) {
        Some((1, _)) => "public",
        Some(_) => "private",
        None => "secret",
    })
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
    let format = unsafe {
        crate::object::buffer_dispatch::buffer_secret_export_format(options.get_nanbox_f64())
    };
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
    if is_secret(key) {
        return secret_method(key, "toCryptoKey", &args[1..]);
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
    if is_secret(key) {
        return secret_method(key, "equals", &[other]);
    }
    let same = same_asymmetric_key(key, other) == Some(true);
    f64::from_bits(JSValue::bool(same).bits())
}

/// A secret `KeyObject` is a byte cell, whose methods are found by name.
fn secret_method(key: f64, name: &str, args: &[f64]) -> f64 {
    unsafe {
        crate::object::js_native_call_method(
            key,
            name.as_ptr().cast(),
            name.len(),
            args.as_ptr(),
            args.len(),
        )
    }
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

#[cfg(test)]
mod tests {
    use super::*;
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
    fn a_copy_for_another_thread_does_not_print_its_text() {
        let key = AsymmetricKey {
            text: Zeroizing::new("text".to_owned()),
            private: true,
            asym_type: 1,
        };
        assert_eq!(format!("{key:?}"), "AsymmetricKey { .. }");
    }
}
