use super::*;

fn hex32(text: &str) -> [u8; 32] {
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect();
    bytes.try_into().unwrap()
}

// RFC 9180 A.1.1, DHKEM(X25519, HKDF-SHA256); node 26 `decapsulate` gives
// the same shared secret for skRm and enc.
const SK_R: &str = "4612c550263fc8ad58375df3f557aac531d26850903e55a9f23f21d8534e8ac8";
const PK_R: &str = "3948cfe0ad1ddb695d780e59077195da6c56506b027329794ab02bca80815c4d";
const SK_E: &str = "52c4a758a802cd8b936eceea314432798d5baf2d7e9235dc084ab1b9cfa2f736";
const ENC: &str = "37fda3567bdbd628e88668c3c8d7e97d1d1253b6d4ea6d44c150f741f1bf4431";
const SHARED: &str = "fe0e18c9f024ce43799ae393c7e8fe8fce9d218875e8227b0187c04e7d2ea1fc";

unsafe fn string_value(text: &str) -> f64 {
    nanbox_str(js_string_from_bytes(text.as_ptr(), text.len() as u32))
}

unsafe fn buffer_value(bytes: &[u8]) -> f64 {
    f64::from_bits(JSValue::pointer(alloc_buffer_from_slice(bytes) as *const u8).bits())
}

#[test]
fn dhkem_derivation_matches_rfc_9180_vector() {
    let secret = x25519_dalek::StaticSecret::from(hex32(SK_E));
    let dh = secret.diffie_hellman(&x25519_dalek::PublicKey::from(hex32(PK_R)));
    let shared = Dhkem::X25519.shared_secret(dh.as_bytes(), &hex32(ENC), &hex32(PK_R));
    assert_eq!(*shared, hex32(SHARED));
}

#[test]
fn decapsulate_returns_the_dhkem_shared_secret() {
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let key = scope.root_nanbox_f64(string_value(&x25519_private_surrogate(&hex32(SK_R))));
        let ciphertext = scope.root_nanbox_f64(buffer_value(&hex32(ENC)));
        let shared = js_crypto_decapsulate(key.get_nanbox_f64(), ciphertext.get_nanbox_f64());
        assert_eq!(bytes_from_ptr(shared as i64), hex32(SHARED));
    }
}

#[test]
fn encapsulate_shared_key_matches_decapsulate() {
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let private = scope.root_nanbox_f64(string_value(&x25519_private_surrogate(&hex32(SK_R))));
        let public = scope.root_nanbox_f64(string_value(&x25519_public_surrogate(&hex32(PK_R))));
        let result = js_crypto_encapsulate(public.get_nanbox_f64());
        let result =
            scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(result as *const u8).bits()));
        let field = |name: &[u8]| {
            let bits = object_field_bits(result.get_nanbox_f64().to_bits(), name).unwrap();
            bytes_from_ptr((bits & 0x0000_FFFF_FFFF_FFFF) as i64)
        };
        let (shared, enc) = (field(b"sharedKey"), field(b"ciphertext"));
        let enc: [u8; 32] = enc.try_into().unwrap();
        let ephemeral_dh = x25519_dalek::StaticSecret::from(hex32(SK_R))
            .diffie_hellman(&x25519_dalek::PublicKey::from(enc));
        assert_ne!(
            shared,
            ephemeral_dh.as_bytes(),
            "raw X25519 output, not DHKEM"
        );
        let ciphertext = scope.root_nanbox_f64(buffer_value(&enc));
        let decapsulated =
            js_crypto_decapsulate(private.get_nanbox_f64(), ciphertext.get_nanbox_f64());
        assert_eq!(bytes_from_ptr(decapsulated as i64), shared);
    }
}

use std::cell::{Cell, RefCell};
thread_local! {
    static CALLS: Cell<u32> = const { Cell::new(0) };
    static ERR_CODE: RefCell<Option<String>> = const { RefCell::new(None) };
    static VALUE_IS_POINTER: Cell<bool> = const { Cell::new(false) };
}

extern "C" fn record_callback(
    _closure: *const perry_runtime::ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    err: f64,
    value: f64,
) -> f64 {
    CALLS.with(|calls| calls.set(calls.get() + 1));
    let err = JSValue::from_bits(err.to_bits());
    let code = err.is_pointer().then(|| unsafe {
        let name = js_string_from_bytes(b"code".as_ptr(), 4);
        let code =
            perry_runtime::js_object_get_field_by_name(err.as_pointer::<ObjectHeader>(), name);
        string_from_jsvalue(code.bits()).unwrap_or_default()
    });
    ERR_CODE.with(|slot| *slot.borrow_mut() = code);
    VALUE_IS_POINTER.with(|slot| slot.set(JSValue::from_bits(value.to_bits()).is_pointer()));
    f64::from_bits(JSValue::undefined().bits())
}

/// The test body runs as its own agent, so its timer store and event loop
/// are not shared with concurrently running tests and retire with it.
struct OwnAgent(perry_runtime::agent::AgentId);

impl OwnAgent {
    fn enter() -> Self {
        let agent = perry_runtime::agent::enter_worker_agent();
        perry_runtime::feature_hooks::js_runtime_install_turnloop();
        perry_runtime::feature_hooks::js_runtime_install_async_hooks();
        CALLS.with(|calls| calls.set(0));
        ERR_CODE.with(|slot| *slot.borrow_mut() = None);
        VALUE_IS_POINTER.with(|slot| slot.set(false));
        Self(agent)
    }
}

impl Drop for OwnAgent {
    fn drop(&mut self) {
        perry_runtime::agent::retire_agent(self.0);
    }
}

fn record_callback_value() -> f64 {
    let closure = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(record_callback, 2; with_declared(2)),
        0,
    );
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

/// Runs the event loop until nothing is pending, bounded so a lost callback
/// fails the assertion that follows instead of hanging.
fn drain_event_loop() {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while perry_runtime::timer::js_callback_timer_has_pending() != 0
        && std::time::Instant::now() < deadline
    {
        perry_runtime::turnloop_pool::turn(10);
        perry_runtime::timer::js_callback_timer_tick();
    }
}

/// Node: the call returns, then the callback runs once with `(err, undefined)`.
fn assert_one_deferred_failure(call: impl FnOnce(f64)) {
    let _agent = OwnAgent::enter();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(record_callback_value());
    let returned = perry_runtime::exception::catch_js_throw(|| call(callback.get_nanbox_f64()));
    assert!(returned.is_ok(), "the async form must not throw");
    assert_eq!(
        CALLS.with(Cell::get),
        0,
        "callback ran before the call returned"
    );
    drain_event_loop();
    assert_eq!(CALLS.with(Cell::get), 1);
    assert_eq!(
        ERR_CODE.with(|slot| slot.borrow().clone()).as_deref(),
        Some("ERR_CRYPTO_OPERATION_FAILED")
    );
    assert!(!VALUE_IS_POINTER.with(Cell::get));
}

#[test]
fn decapsulate_async_passes_a_low_order_failure_to_the_callback() {
    assert_one_deferred_failure(|callback| unsafe {
        let key = string_value(&x25519_private_surrogate(&hex32(SK_R)));
        let ciphertext = buffer_value(&[0; 32]);
        js_crypto_decapsulate_async(key, ciphertext, callback);
    });
}

#[test]
fn decapsulate_async_passes_a_short_ciphertext_failure_to_the_callback() {
    assert_one_deferred_failure(|callback| unsafe {
        let key = string_value(&x25519_private_surrogate(&hex32(SK_R)));
        let ciphertext = buffer_value(&[1; 5]);
        js_crypto_decapsulate_async(key, ciphertext, callback);
    });
}

#[test]
fn encapsulate_async_passes_a_low_order_failure_to_the_callback() {
    assert_one_deferred_failure(|callback| unsafe {
        let key = string_value(&x25519_public_surrogate(&[0; 32]));
        js_crypto_encapsulate_async(key, callback);
    });
}

/// An ML-KEM-512 key node 26 generated; node's `decapsulate` fails on a
/// 5-byte ciphertext with `ERR_CRYPTO_OPERATION_FAILED`.
const ML_KEM_512_PRIVATE_PEM: &str = "-----BEGIN PRIVATE KEY-----
MFQCAQAwCwYJYIZIAWUDBAQBBEKAQP38mo7Al8WUM9qDoA7+QxTXD+CPPaQvgpEV
eLPFN5/v4txHJ4e1ql/KyCmycv80mfFP0CxHnfPkEzdW4+KlAI0=
-----END PRIVATE KEY-----
";

/// node fails an Ed25519 key, which no KEM accepts, with
/// `ERR_CRYPTO_OPERATION_FAILED` instead of returning an empty result.
const ED25519_PRIVATE_PEM: &str = "-----BEGIN PRIVATE KEY-----
MC4CAQAwBQYDK2VwBCIEILlu1yH8BuFN4k7CfED6aYrLAdvbFJZIXr6cUAFpgkC9
-----END PRIVATE KEY-----
";
const ED25519_PUBLIC_PEM: &str = "-----BEGIN PUBLIC KEY-----
MCowBQYDK2VwAyEAKYA0xiww4lLjc+tQwtFp8vsgzlBlOJHRooGpZyO27tc=
-----END PUBLIC KEY-----
";

#[test]
fn encapsulate_async_passes_a_non_kem_key_failure_to_the_callback() {
    assert_one_deferred_failure(|callback| unsafe {
        js_crypto_encapsulate_async(string_value(ED25519_PUBLIC_PEM), callback);
    });
}

#[test]
fn decapsulate_async_passes_a_non_kem_key_failure_to_the_callback() {
    assert_one_deferred_failure(|callback| unsafe {
        let ciphertext = buffer_value(&[9; 32]);
        js_crypto_decapsulate_async(string_value(ED25519_PRIVATE_PEM), ciphertext, callback);
    });
}

#[test]
fn ml_kem_decapsulate_async_passes_a_failure_to_the_callback() {
    assert_one_deferred_failure(|callback| unsafe {
        let ciphertext = buffer_value(&[1; 5]);
        js_crypto_decapsulate_async(string_value(ML_KEM_512_PRIVATE_PEM), ciphertext, callback);
    });
}

#[test]
fn encapsulate_async_delivers_the_result_after_returning() {
    let _agent = OwnAgent::enter();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(record_callback_value());
    unsafe {
        let key = string_value(&x25519_public_surrogate(&hex32(PK_R)));
        js_crypto_encapsulate_async(key, callback.get_nanbox_f64());
    }
    assert_eq!(
        CALLS.with(Cell::get),
        0,
        "callback ran before the call returned"
    );
    drain_event_loop();
    assert_eq!(CALLS.with(Cell::get), 1);
    assert_eq!(ERR_CODE.with(|slot| slot.borrow().clone()), None);
    assert!(VALUE_IS_POINTER.with(Cell::get));
}
