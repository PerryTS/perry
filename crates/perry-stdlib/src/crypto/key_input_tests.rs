//! A key argument survives a getter that collects while its options are read.
use super::*;
use crate::crypto::x509::string_value;
use perry_runtime::closure::ClosureHeader;
use perry_runtime::gc::RuntimeHandleScope;
use std::cell::Cell;

thread_local! {
    static COLLECTIONS: Cell<usize> = const { Cell::new(0) };
}

/// Collects, moving every survivor, and returns the closure's one capture.
extern "C" fn collecting_getter(
    closure: *const ClosureHeader,
    _this: perry_runtime::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = perry_runtime::closure::js_closure_get_capture_f64(closure, 0);
    let value = scope.root_nanbox_f64(value);
    perry_runtime::gc::js_gc_collect();
    COLLECTIONS.with(|collections| collections.set(collections.get() + 1));
    value.get_nanbox_f64()
}

/// An object whose every member is read through [`collecting_getter`].
unsafe fn object_of_getters(members: &[(&str, f64)]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let mut held = perry_runtime::gc::RootedSlice::new();
    let members: Vec<_> = members
        .iter()
        .map(|&(name, value)| (name, scope.root_nanbox_f64(value).held(&mut held)))
        .collect();
    let object = scope.root_nanbox_f64(nanbox_pointer(js_object_alloc(0, 0)));
    for (name, value) in &members {
        let getter = perry_runtime::closure::js_closure_alloc(
            perry_runtime::fn_info!(collecting_getter, 0),
            1,
        );
        perry_runtime::closure::js_closure_set_capture_f64(getter, 0, value.get_nanbox_f64());
        let getter = scope.root_nanbox_f64(perry_runtime::js_nanbox_pointer(getter as i64));
        let name = string_value(name.as_bytes());
        perry_runtime::object::js_object_define_accessor(
            object.get_nanbox_f64(),
            name,
            getter.get_nanbox_f64(),
            undefined,
        );
    }
    object.get_nanbox_f64()
}

/// Runs `body` on its own mutator, where every collection moves the heap.
fn with_moving_heap(body: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        perry_runtime::gc::gc_init();
        perry_runtime::gc::testing::poison();
        perry_runtime::gc::js_gc_write_barriers_emitted(1);
        body();
        assert!(COLLECTIONS.with(Cell::get) > 0, "no getter collected");
        perry_runtime::gc::js_gc_write_barriers_emitted(0);
    })
    .join()
    .unwrap();
}

/// `{ key: <JWK>, format: "jwk" }` with a getter behind every member.
unsafe fn jwk_input(members: &[(&str, &str)]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let mut held = perry_runtime::gc::RootedSlice::new();
    let members: Vec<_> = members
        .iter()
        .map(|&(name, text)| {
            let value = scope.root_nanbox_f64(string_value(text.as_bytes()));
            (name, value.held(&mut held))
        })
        .collect();
    let members: Vec<_> = members
        .iter()
        .map(|(name, value)| (*name, value.get_nanbox_f64()))
        .collect();
    let jwk = scope.root_nanbox_f64(object_of_getters(&members));
    let format = string_value(b"jwk");
    object_of_getters(&[("key", jwk.get_nanbox_f64()), ("format", format)])
}

#[test]
fn a_jwk_is_read_through_getters_that_collect() {
    with_moving_heap(|| unsafe {
        let b64u = |bytes: &[u8]| {
            perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
        };
        let key = EcSigningKey::from_scalar(EcdhCurve::P256, &[7; 32]).unwrap();
        let (_, point) = key.public_key().crv_and_point();
        let (x, y, d) = (b64u(&point[1..33]), b64u(&point[33..]), b64u(&[7; 32]));
        let members = [
            ("kty", "EC"),
            ("crv", "P-256"),
            ("x", &x),
            ("y", &y),
            ("d", &d),
        ];
        let pem = crypto_key_input_to_private_pem(jwk_input(&members), KeyArg::PRIVATE);
        assert_eq!(Some(&*pem), key.to_private_key_pem().as_ref());

        let key = crate::crypto::rsa_keygen::generate_rsa_key(1024, 65537).unwrap();
        let parts = rsa_private_jwk_parts(&key).unwrap();
        let public = [rsa_n(&key), rsa_e(&key)];
        let [n, e] = public.each_ref().map(b64u_uint);
        let secret = [parts.d, parts.p, parts.q, parts.dp, parts.dq, parts.qi];
        let [d, p, q, dp, dq, qi] = secret.each_ref().map(b64u_uint);
        let members = [
            ("kty", "RSA"),
            ("n", &n),
            ("e", &e),
            ("d", &d),
            ("p", &p),
            ("q", &q),
            ("dp", &dp),
            ("dq", &dq),
            ("qi", &qi),
        ];
        let pem = crypto_key_input_to_private_pem(jwk_input(&members), KeyArg::PRIVATE);
        assert_eq!(
            rsa_n(&parse_rsa_private_key_pem(&pem).unwrap()),
            rsa_n(&key)
        );
    });
}

/// `sign` reads `dsaEncoding` from the options after it has read the key.
#[test]
fn sign_options_are_read_after_a_collection() {
    with_moving_heap(|| unsafe {
        let key = EcSigningKey::from_scalar(EcdhCurve::P256, &[7; 32]).unwrap();
        let scope = RuntimeHandleScope::new();
        let pem = key.to_private_key_pem().unwrap();
        let pem = scope.root_nanbox_f64(string_value(pem.as_bytes()));
        let algorithm = scope.root_nanbox_f64(string_value(b"sha256"));
        let data = scope.root_nanbox_f64(string_value(b"message"));
        let encoding = string_value(b"ieee-p1363");
        let options =
            object_of_getters(&[("key", pem.get_nanbox_f64()), ("dsaEncoding", encoding)]);
        let signature = crate::crypto::js_crypto_sign_rsa_sha256(
            algorithm.get_nanbox_f64(),
            data.get_nanbox_f64(),
            options,
        );
        let signature = bytes_from_ptr(signature as i64);
        assert_eq!(signature.len(), 64, "the P1363 form was asked for");
    });
}

/// The key and the IV survive a getter of `authTagLength` that collects.
#[test]
fn cipher_arguments_survive_an_option_getter() {
    with_moving_heap(|| unsafe {
        let undefined = f64::from_bits(JSValue::undefined().bits());
        let ciphertext = |options: f64| {
            let scope = RuntimeHandleScope::new();
            let options = scope.root_nanbox_f64(options);
            let buffer = |byte, len| {
                nanbox_pointer(alloc_buffer_from_slice(&vec![byte; len]) as *mut ObjectHeader)
            };
            let key = scope.root_nanbox_f64(buffer(1, 32));
            let iv = scope.root_nanbox_f64(buffer(2, 12));
            let algorithm = scope.root_nanbox_f64(string_value(b"aes-256-gcm"));
            let cipher = scope.root_nanbox_f64(crate::crypto::js_crypto_create_cipheriv(
                algorithm.get_nanbox_f64(),
                key.get_nanbox_f64(),
                iv.get_nanbox_f64(),
                options.get_nanbox_f64(),
            ));
            let text = string_value(b"message");
            let output =
                crate::crypto::cipher::dispatch_cipher(cipher.get_nanbox_f64(), "update", &[text]);
            argument_bytes(output)
        };
        let expected = ciphertext(undefined);
        assert_eq!(expected.len(), 7);
        let options = object_of_getters(&[("authTagLength", 12.0)]);
        assert_eq!(ciphertext(options), expected);
    });
}
