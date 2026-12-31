//! What `webcrypto` holds across an allocation, checked by moving the heap at
//! each string of `new_string` and each new CryptoKey. Its other allocations
//! (objects, arrays, promises) do not collect here.
use super::*;
use std::cell::Cell;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static COLLECTIONS: Cell<usize> = const { Cell::new(0) };
}

/// Called by the module's string and CryptoKey allocators with what they
/// return. When armed, runs a moving collection that keeps only that cell
/// alive on their behalf, so any other address a caller holds raw goes stale.
pub(super) fn collect_after<T>(cell: *mut T) -> *mut T {
    if !ARMED.get() {
        return cell;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let cell = scope.root_raw_mut_ptr(cell);
    perry_runtime::gc::js_gc_collect();
    COLLECTIONS.set(COLLECTIONS.get() + 1);
    cell.get_raw_mut_ptr()
}

fn with_moving_collections(check: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        crate::test_runtime::initialize();
        let previous = perry_runtime::gc::js_gc_force_evacuation_test_override(1);
        perry_runtime::gc::js_gc_write_barriers_emitted(1);
        struct Restore(i32);
        impl Drop for Restore {
            fn drop(&mut self) {
                ARMED.set(false);
                perry_runtime::gc::js_gc_write_barriers_emitted(0);
                perry_runtime::gc::js_gc_force_evacuation_test_override(self.0);
            }
        }
        let _restore = Restore(previous);
        check();
        assert!(COLLECTIONS.get() > 0, "no allocation collected");
    })
    .join()
    .unwrap();
}

/// Runs `call` with a collection at each call of [`collect_after`].
fn armed<R>(call: impl FnOnce() -> R) -> R {
    ARMED.set(true);
    let result = call();
    ARMED.set(false);
    result
}

type Scope = perry_runtime::gc::RuntimeHandleScope;
type Handle<'a> = perry_runtime::gc::RuntimeHandle<'a>;

/// Longer than an inline string, so the collector moves it.
const LABEL: &str = "a string that lives in the heap";

fn string<'a>(scope: &'a Scope, text: &str) -> Handle<'a> {
    scope.root_nanbox_u64(JSValue::string_ptr(new_string(text.as_bytes())).bits())
}

fn object<'a>(scope: &'a Scope, members: &[(&str, Handle<'_>)]) -> Handle<'a> {
    let object = scope.root_raw_mut_ptr(js_object_alloc(0, members.len() as u32));
    for (name, value) in members {
        let name = new_string(name.as_bytes());
        js_object_set_field_by_name(object.get_raw_mut_ptr(), name, value.get_nanbox_f64());
    }
    scope.root_nanbox_u64(JSValue::pointer(object.get_raw_mut_ptr::<u8>()).bits())
}

fn number<'a>(scope: &'a Scope, value: f64) -> Handle<'a> {
    scope.root_nanbox_f64(value)
}

fn strings<'a>(scope: &'a Scope, items: &[&str]) -> Handle<'a> {
    let array = unsafe { crate::crypto::util::string_array(items) };
    scope.root_nanbox_u64(JSValue::pointer(array as *const u8).bits())
}

/// The settled value of `promise`, checked to be fulfilled or rejected.
fn settled<'a>(scope: &'a Scope, promise: *mut Promise, fulfilled: bool) -> Handle<'a> {
    let state = perry_runtime::promise::js_promise_state(promise);
    assert_eq!(state, if fulfilled { 1 } else { 2 }, "promise state");
    if fulfilled {
        scope.root_nanbox_f64(perry_runtime::promise::js_promise_result(promise))
    } else {
        scope.root_nanbox_f64(perry_runtime::promise::js_promise_reason(promise))
    }
}

fn member_text(value: &Handle<'_>, name: &str) -> Option<String> {
    let field = unsafe { object_field_value(value.get_nanbox_u64(), name.as_bytes()) };
    unsafe { string_from_jsvalue(field.bits()) }
}

#[track_caller]
fn assert_key(value: u64, algo: KeyAlgo, kind: KeyKind) -> Vec<u8> {
    let material = lookup_crypto_key(strip_ptr(value)).expect("a CryptoKey");
    assert!(material.algo == algo && material.kind == kind, "{algo:?}");
    crypto_key_bytes(value).to_vec()
}

#[test]
fn generated_pairs_survive_a_moving_collection() {
    with_moving_collections(|| {
        for (name, curve, usage, algo) in [
            ("Ed25519", None, "sign", KeyAlgo::Ed25519),
            ("Ed448", None, "sign", KeyAlgo::Ed448),
            ("X25519", None, "deriveBits", KeyAlgo::X25519),
            ("X448", None, "deriveBits", KeyAlgo::X448),
            ("ECDSA", Some("P-256"), "sign", KeyAlgo::EcdsaP256),
            ("ECDH", Some("P-384"), "deriveBits", KeyAlgo::EcdhP384),
            ("ML-KEM-512", None, "decapsulateBits", KeyAlgo::MlKem512),
            ("ML-DSA-44", None, "sign", KeyAlgo::MlDsa44),
        ] {
            let scope = Scope::new();
            let mut members = vec![("name", string(&scope, name))];
            if let Some(curve) = curve {
                members.push(("namedCurve", string(&scope, curve)));
            }
            let algorithm = object(&scope, &members);
            let usages = strings(&scope, &[usage]);
            let promise = armed(|| unsafe {
                js_webcrypto_generate_key(
                    algorithm.get_nanbox_f64(),
                    f64::from_bits(TAG_TRUE),
                    usages.get_nanbox_f64(),
                )
            });
            let pair = settled(&scope, promise, true);
            let key = |name: &[u8]| unsafe {
                scope.root_nanbox_u64(object_field_value(pair.get_nanbox_u64(), name).bits())
            };
            let (public, private) = (key(b"publicKey"), key(b"privateKey"));
            let private = assert_key(private.get_nanbox_u64(), algo, KeyKind::Private);
            let public = assert_key(public.get_nanbox_u64(), algo, KeyKind::Public);
            let expected = public_key::public_key_material(algo, &private);
            assert_eq!(expected.as_deref(), Some(&public[..]), "{name}");
        }
    });
}

#[test]
fn a_generated_rsa_pair_and_its_parameters_survive_a_moving_collection() {
    with_moving_collections(|| {
        let scope = Scope::new();
        let exponent = unsafe { alloc_uint8array_from_slice(&[1, 0, 1]) };
        let exponent = scope.root_nanbox_u64(JSValue::pointer(exponent as *const u8).bits());
        let members = [
            ("name", string(&scope, "RSASSA-PKCS1-v1_5")),
            ("modulusLength", number(&scope, 1024.0)),
            ("publicExponent", exponent),
            ("hash", string(&scope, "SHA-384")),
        ];
        let algorithm = object(&scope, &members);
        let usages = strings(&scope, &["sign", "verify"]);
        let promise = armed(|| unsafe {
            js_webcrypto_generate_key(
                algorithm.get_nanbox_f64(),
                f64::from_bits(TAG_TRUE),
                usages.get_nanbox_f64(),
            )
        });
        let pair = settled(&scope, promise, true);
        for (name, kind) in [
            (&b"publicKey"[..], KeyKind::Public),
            (b"privateKey", KeyKind::Private),
        ] {
            let key = unsafe { object_field_value(pair.get_nanbox_u64(), name) };
            assert_key(key.bits(), KeyAlgo::RsassaPkcs1, kind);
            let material = lookup_crypto_key(strip_ptr(key.bits())).unwrap();
            assert!(material.hash == HashAlgo::Sha384);
        }
    });
}

#[test]
fn a_generated_secret_key_reads_its_algorithm_after_a_move() {
    with_moving_collections(|| {
        for (name, hash, length, algo, bytes) in [
            ("HMAC", Some("SHA-512"), Some(256.0), KeyAlgo::Hmac, 32),
            ("AES-GCM", None, Some(192.0), KeyAlgo::AesGcm, 24),
            ("KMAC128", None, Some(256.0), KeyAlgo::Kmac128, 32),
        ] {
            let scope = Scope::new();
            let mut members = vec![("name", string(&scope, name))];
            if let Some(hash) = hash {
                let hash = object(&scope, &[("name", string(&scope, hash))]);
                members.push(("hash", hash));
            }
            if let Some(length) = length {
                members.push(("length", number(&scope, length)));
            }
            let algorithm = object(&scope, &members);
            let usage = if algo == KeyAlgo::AesGcm {
                "encrypt"
            } else {
                "sign"
            };
            let usages = strings(&scope, &[usage]);
            let promise = armed(|| unsafe {
                js_webcrypto_generate_key(
                    algorithm.get_nanbox_f64(),
                    f64::from_bits(TAG_TRUE),
                    usages.get_nanbox_f64(),
                )
            });
            let key = settled(&scope, promise, true);
            let material = assert_key(key.get_nanbox_u64(), algo, KeyKind::Secret);
            assert_eq!(material.len(), bytes, "{name}");
        }
    });
}

#[test]
fn encapsulated_keys_survive_a_moving_collection() {
    with_moving_collections(|| {
        let scope = Scope::new();
        let algorithm = object(&scope, &[("name", string(&scope, "ML-KEM-768"))]);
        let usages = strings(&scope, &["encapsulateKey", "decapsulateKey"]);
        let pair = unsafe {
            js_webcrypto_generate_key(
                algorithm.get_nanbox_f64(),
                f64::from_bits(TAG_TRUE),
                usages.get_nanbox_f64(),
            )
        };
        let pair = settled(&scope, pair, true);
        let field = |object: &Handle<'_>, name: &[u8]| unsafe {
            scope.root_nanbox_u64(object_field_value(object.get_nanbox_u64(), name).bits())
        };
        let hash = object(&scope, &[("name", string(&scope, "SHA-256"))]);
        let shared_algorithm = object(&scope, &[("name", string(&scope, "HMAC")), ("hash", hash)]);
        let shared_usages = strings(&scope, &["sign"]);
        // The caller's own argument buffer is not a root: `call` rebuilds it.
        let call = |operation: unsafe fn(*const f64, usize) -> *mut Promise,
                    args: &[&Handle<'_>]| {
            let args: Vec<f64> = args.iter().map(|arg| arg.get_nanbox_f64()).collect();
            let promise = armed(|| unsafe { operation(args.as_ptr(), args.len()) });
            settled(&scope, promise, true)
        };
        let extractable = scope.root_nanbox_u64(TAG_TRUE);
        let (public, private) = (field(&pair, b"publicKey"), field(&pair, b"privateKey"));
        let sealed = call(
            js_webcrypto_encapsulate_key,
            &[
                &algorithm,
                &public,
                &shared_algorithm,
                &extractable,
                &shared_usages,
            ],
        );
        let ciphertext = field(&sealed, b"ciphertext");
        let shared = field(&sealed, b"sharedKey");
        let shared = assert_key(shared.get_nanbox_u64(), KeyAlgo::Hmac, KeyKind::Secret);
        let opened = call(
            js_webcrypto_decapsulate_key,
            &[
                &algorithm,
                &private,
                &ciphertext,
                &shared_algorithm,
                &extractable,
                &shared_usages,
            ],
        );
        let opened = assert_key(opened.get_nanbox_u64(), KeyAlgo::Hmac, KeyKind::Secret);
        assert_eq!(opened, shared);
    });
}

#[test]
fn a_dom_exception_keeps_its_name_and_message_across_a_moving_collection() {
    with_moving_collections(|| {
        let scope = Scope::new();
        let promise = armed(|| unsafe { reject_with_dom_exception("NotSupportedError", LABEL) });
        let reason = settled(&scope, promise, false);
        assert_eq!(
            member_text(&reason, "name").as_deref(),
            Some("NotSupportedError")
        );
        assert_eq!(member_text(&reason, "message").as_deref(), Some(LABEL));

        // A receiver that is no KeyObject still reaches the shared thrower.
        let algorithm = object(&scope, &[("name", string(&scope, LABEL))]);
        let key = unsafe { crate::crypto::js_crypto_generate_key_pair_sync_ed25519(undefined()) };
        let key = scope.root_nanbox_u64(JSValue::pointer(key as *const u8).bits());
        let key = unsafe { object_field_value(key.get_nanbox_u64(), b"publicKey") };
        let key = scope.root_nanbox_u64(key.bits());
        let usages = strings(&scope, &["verify"]);
        ARMED.set(true);
        let error = perry_runtime::exception::catch_js_throw(|| unsafe {
            to_crypto_key::js_webcrypto_key_object_to_crypto_key(
                key.get_nanbox_f64(),
                algorithm.get_nanbox_f64(),
                f64::from_bits(TAG_TRUE),
                usages.get_nanbox_f64(),
            )
        });
        ARMED.set(false);
        let error = scope.root_nanbox_f64(error.expect_err("an unknown algorithm throws"));
        assert_eq!(
            member_text(&error, "name").as_deref(),
            Some("NotSupportedError")
        );
    });
}

fn undefined() -> f64 {
    f64::from_bits(JSValue::undefined().bits())
}

#[test]
fn a_member_read_follows_the_object_its_name_moved() {
    with_moving_collections(|| {
        let scope = Scope::new();
        let bytes = unsafe { alloc_uint8array_from_slice(&[7, 8]) };
        let bytes = scope.root_nanbox_u64(JSValue::pointer(bytes as *const u8).bits());
        let members = [
            ("name", string(&scope, LABEL)),
            ("iv", bytes),
            ("length", number(&scope, 128.0)),
        ];
        let algorithm = object(&scope, &members);
        let bits = || algorithm.get_nanbox_u64();
        let before = bits();
        unsafe {
            assert_eq!(armed(|| extract_algo_name(bits())).as_deref(), Some(LABEL));
            assert_ne!(bits(), before, "the collection moved the object");
            assert_eq!(
                armed(|| extract_hmac_or_hash(bits())).as_deref(),
                Some(LABEL)
            );
            assert_eq!(
                armed(|| object_field_string(bits(), b"name")).as_deref(),
                Some(LABEL)
            );
            assert_eq!(
                armed(|| object_field_bytes(bits(), b"iv")),
                Some(vec![7, 8])
            );
            assert_eq!(armed(|| object_field_number(bits(), b"length")), Some(128));
            assert!(armed(|| object_field_bits(bits(), b"iv")).is_some());
        }
        assert_eq!(member_text(&algorithm, "name").as_deref(), Some(LABEL));
    });
}

#[test]
fn encryption_reads_every_parameter_after_a_move() {
    with_moving_collections(|| {
        let scope = Scope::new();
        let bytes = |bytes: &[u8]| {
            let view = unsafe { alloc_uint8array_from_slice(bytes) };
            scope.root_nanbox_u64(JSValue::pointer(view as *const u8).bits())
        };
        let key = unsafe {
            new_crypto_key(
                &scope,
                &[3; 16],
                CryptoKeyMaterial::new(
                    KeyAlgo::AesGcm,
                    HashAlgo::Sha256,
                    KeyKind::Secret,
                    true,
                    USAGE_ENCRYPT,
                ),
            )
        };
        let members = [
            ("name", string(&scope, "AES-GCM")),
            ("iv", bytes(&[1; 12])),
            ("additionalData", bytes(b"bound")),
        ];
        let algorithm = object(&scope, &members);
        let data = bytes(b"plaintext");
        let promise = armed(|| unsafe {
            js_webcrypto_encrypt(
                algorithm.get_nanbox_f64(),
                key.get_nanbox_f64(),
                data.get_nanbox_f64(),
            )
        });
        let sealed = settled(&scope, promise, true);
        let sealed = unsafe { bytes_from_jsvalue(sealed.get_nanbox_u64()) };
        let expected = aes_gcm_encrypt(&[3; 16], &[1; 12], b"bound", b"plaintext").unwrap();
        assert_eq!(sealed, expected);
    });
}

/// A getter that moves the heap and returns a new string.
extern "C" fn sign_getter(
    _closure: *const perry_runtime::ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    f64::from_bits(JSValue::string_ptr(new_string(b"sign")).bits())
}

#[test]
fn a_usages_array_survives_the_getters_of_its_elements() {
    with_moving_collections(|| {
        let scope = Scope::new();
        let usages = strings(&scope, &["sign", "sign", "sign"]);
        for index in ["0", "1", "2"] {
            let key = string(&scope, index);
            let getter = perry_runtime::closure::js_closure_alloc(
                perry_runtime::fn_info!(sign_getter, 0),
                0,
            );
            perry_runtime::object::js_object_define_getter(
                usages.get_nanbox_f64(),
                key.get_nanbox_f64(),
                f64::from_bits(JSValue::pointer(getter as *const u8).bits()),
            );
        }
        let before = usages.get_nanbox_u64();
        let mut read = Vec::new();
        let result = armed(|| unsafe {
            super::public_key::string_sequence(before, "usages", |_, name| {
                read.push(name);
                Ok(())
            })
        });
        assert_ne!(usages.get_nanbox_u64(), before, "a getter moved the array");
        assert_eq!(result, Ok(()));
        assert_eq!(read, ["sign"; 3]);

        let jwk = object(&scope, &[("key_ops", usages)]);
        let request = jwk_limits::Request {
            algo: KeyAlgo::MlDsa44,
            hash: HashAlgo::Sha256,
            kind: KeyKind::Private,
            extractable: true,
            usages: USAGE_SIGN,
        };
        let mut limits = jwk_limits::Limits::default();
        let read = armed(|| unsafe { limits.read(&jwk, request, "jwk", "key_ops") });
        assert_eq!(read, Ok(()));
        assert_eq!(limits.key_ops, Some(vec!["sign".to_string(); 3]));
    });
}
