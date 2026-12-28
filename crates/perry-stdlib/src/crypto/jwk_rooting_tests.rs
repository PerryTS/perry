use super::*;
use crate::crypto::ec_sign::{EcPublicKey, EcSigningKey};

use std::cell::RefCell;

thread_local! {
    /// Armed by [`members_survive_moving_collections`]: every member write
    /// records `(address passed to the write, address after a moving
    /// collection run right after it)`.
    static MEMBER_WRITES: RefCell<Option<Vec<(usize, usize)>>> = const { RefCell::new(None) };
}

/// Called by `set_object_string_field` after its write, with the object still
/// rooted there. When armed, runs a moving collection and records where the
/// object was handed in and where it is now. Once a write was handed a stale
/// address no further collection runs, so the test fails on its assertion
/// rather than by collecting with a root into from-space.
pub(super) fn after_member_write(passed: usize, current: impl Fn() -> usize) {
    let stale = MEMBER_WRITES.with(|writes| {
        writes.borrow().as_ref().map(|writes| {
            writes.windows(2).any(|pair| pair[1].0 != pair[0].1)
                || writes.last().is_some_and(|&(_, now)| now != passed)
        })
    });
    let Some(stale) = stale else {
        return;
    };
    if !stale {
        perry_runtime::gc::js_gc_collect();
    }
    let now = current();
    MEMBER_WRITES.with(|writes| {
        if let Some(writes) = writes.borrow_mut().as_mut() {
            writes.push((passed, now));
        }
    });
}

/// Builds one JWK with a forced moving collection after every member write.
/// Each write must be handed the address the object has after the previous
/// write's collection, and the builder must return the final one: a builder
/// that keeps a raw pointer hands every later write, and its caller, the
/// pre-move address. Then every member is read back.
pub(crate) fn members_survive_moving_collections(
    build: impl FnOnce() -> Option<*mut ObjectHeader> + Send + 'static,
    expected: Vec<(&'static [u8], String)>,
) {
    std::thread::spawn(move || {
        perry_runtime::gc::gc_init();
        let previous = perry_runtime::gc::js_gc_force_evacuation_test_override(1);
        perry_runtime::gc::js_gc_write_barriers_emitted(1);
        struct Restore(i32);
        impl Drop for Restore {
            fn drop(&mut self) {
                MEMBER_WRITES.with(|writes| writes.borrow_mut().take());
                perry_runtime::gc::js_gc_write_barriers_emitted(0);
                perry_runtime::gc::js_gc_force_evacuation_test_override(self.0);
            }
        }
        let _restore = Restore(previous);
        MEMBER_WRITES.with(|writes| *writes.borrow_mut() = Some(Vec::new()));
        let built = build();
        let writes = MEMBER_WRITES
            .with(|writes| writes.borrow_mut().take())
            .unwrap_or_default();
        let built = built.expect("the builder returns an object");

        assert_eq!(writes.len(), expected.len(), "one write per member");
        assert!(
            writes.iter().any(|(passed, now)| passed != now),
            "no collection moved the object, so the test exercised nothing"
        );
        for (index, pair) in writes.windows(2).enumerate() {
            assert_eq!(
                pair[1].0,
                pair[0].1,
                "member {} was written to the address the object had before it moved",
                String::from_utf8_lossy(expected[index + 1].0)
            );
        }
        assert_eq!(
            built as usize,
            writes.last().unwrap().1,
            "the builder returned the address the object had before it moved"
        );

        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let obj = scope.root_raw_mut_ptr(built);
        for (name, value) in &expected {
            let bits = nanbox_pointer(obj.get_raw_mut_ptr()).to_bits();
            let got = unsafe { object_field_string(bits, name) };
            assert_eq!(
                got.as_deref(),
                Some(value.as_str()),
                "member {}",
                String::from_utf8_lossy(name)
            );
        }
    })
    .join()
    .unwrap();
}

fn rsa_key() -> RsaPrivateKey {
    crate::crypto::rsa_keygen::generate_rsa_key(1024, 65537).expect("RSA keygen")
}

fn p256_key() -> p256::SecretKey {
    p256::SecretKey::from_slice(&[7u8; 32]).expect("a valid P-256 scalar")
}

fn p256_members(key: &p256::SecretKey) -> Vec<(&'static [u8], String)> {
    let point = key.public_key().to_sec1_point(false);
    let b64u =
        |bytes: &[u8]| perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    vec![
        (b"kty", "EC".into()),
        (b"x", b64u(&point.as_bytes()[1..33])),
        (b"y", b64u(&point.as_bytes()[33..65])),
        (b"crv", "P-256".into()),
    ]
}

#[test]
fn rsa_public_jwk_members_survive_a_moving_collection() {
    let public = RsaPublicKey::from(&rsa_key());
    let expected = vec![
        (b"kty" as &[u8], "RSA".to_string()),
        (b"n", b64u_uint(&rsa_n(&public))),
        (b"e", b64u_uint(&rsa_e(&public))),
    ];
    members_survive_moving_collections(move || unsafe { rsa_public_jwk_object(&public) }, expected);
}

#[test]
fn rsa_private_jwk_members_survive_a_moving_collection() {
    let key = rsa_key();
    let parts = rsa_private_jwk_parts(&key).expect("two primes");
    let expected = vec![
        (b"kty" as &[u8], "RSA".to_string()),
        (b"n", b64u_uint(&rsa_n(&key))),
        (b"e", b64u_uint(&rsa_e(&key))),
        (b"d", b64u_uint(&parts.d)),
        (b"p", b64u_uint(&parts.p)),
        (b"q", b64u_uint(&parts.q)),
        (b"dp", b64u_uint(&parts.dp)),
        (b"dq", b64u_uint(&parts.dq)),
        (b"qi", b64u_uint(&parts.qi)),
    ];
    members_survive_moving_collections(move || unsafe { rsa_private_jwk_object(&key) }, expected);
}

#[test]
fn p256_public_jwk_members_survive_a_moving_collection() {
    let public = EcPublicKey::P256(p256_key().public_key());
    let expected = p256_members(&p256_key());
    members_survive_moving_collections(move || unsafe { ec_public_jwk_object(&public) }, expected);
}

#[test]
fn p256_private_jwk_members_survive_a_moving_collection() {
    let key = p256_key();
    let mut expected = p256_members(&key);
    let d = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(key.to_bytes());
    expected.push((b"d", d));
    members_survive_moving_collections(
        move || unsafe { ec_private_jwk_object(&EcSigningKey::P256(key.clone())) },
        expected,
    );
}

#[test]
fn cipher_info_string_members_survive_a_moving_collection() {
    let expected = vec![
        (&b"name"[..], "aes-128-cbc".to_string()),
        (b"mode", "cbc".into()),
    ];
    let build = || unsafe {
        let name = js_string_from_bytes(b"aes-128-cbc".as_ptr(), 11);
        let undefined = f64::from_bits(JSValue::undefined().bits());
        let info = crate::crypto::js_crypto_get_cipher_info(nanbox_str(name), undefined);
        Some(perry_runtime::value::js_nanbox_get_pointer(info) as *mut ObjectHeader)
    };
    members_survive_moving_collections(build, expected);
}
