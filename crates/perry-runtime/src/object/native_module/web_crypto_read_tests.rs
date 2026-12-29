//! Which reads of the Web Crypto namespace skip the lookup by name (#17617).
use super::*;

unsafe fn namespace() -> *mut ObjectHeader {
    (crate::object::webcrypto_namespace().to_bits() & crate::value::POINTER_MASK) as *mut _
}

fn key(name: &[u8]) -> *const crate::StringHeader {
    crate::string::intern_ascii_literal(name)
}

/// The complete read of a site that missed.
unsafe fn read(name: &[u8]) -> u64 {
    crate::object::field_get_set::ic_miss::get_field_miss(namespace(), key(name)).to_bits()
}

unsafe fn skips(name: &[u8]) -> bool {
    matches!(
        web_crypto_read(namespace(), key(name)),
        WebCryptoRead::Method(_)
    )
}

unsafe fn reports(name: &[u8]) -> bool {
    matches!(
        web_crypto_read(namespace(), key(name)),
        WebCryptoRead::Unread(..)
    )
}

#[test]
fn only_an_override_of_the_member_itself_ends_the_short_read() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    unsafe {
        assert!(reports(b"randomUUID"));
        let method = read(b"randomUUID");
        assert!(skips(b"randomUUID"));
        assert_eq!(read(b"randomUUID"), method);
        // Another module, and the other member of the same namespace.
        native_namespace_prop_override_store("fs", "foo", 1.0);
        native_namespace_prop_override_store("crypto.webcrypto", "getRandomValues", 2.0);
        assert!(skips(b"randomUUID"));
        // The overridden member takes the complete read and reports nothing.
        assert!(!skips(b"getRandomValues") && !reports(b"getRandomValues"));
        assert_eq!(read(b"getRandomValues"), 2.0f64.to_bits());
        native_namespace_prop_override_store("crypto.webcrypto", "randomUUID", 3.0);
        assert!(!skips(b"randomUUID") && !reports(b"randomUUID"));
        assert_eq!(read(b"randomUUID"), 3.0f64.to_bits());
    }
}

#[test]
fn a_member_that_answers_something_else_is_noted_once() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    crate::gc::initialize_runtime_fixture();
    unsafe {
        let obj = namespace();
        assert!(reports(b"getRandomValues"));
        note_web_crypto_read(obj, 1, "getRandomValues", 5.0f64.to_bits());
        assert!(!skips(b"getRandomValues") && !reports(b"getRandomValues"));
    }
}
