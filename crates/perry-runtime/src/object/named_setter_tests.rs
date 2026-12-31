//! A store on `process.env` or a `Storage` area reaches the host through every
//! direct store path, for a key that the mirror holds already.

use super::*;
use crate::object::layout_probe::{perry_probe_set, probe_store_keyed};
use crate::value::js_nanbox_string;

fn atom(name: &str) -> (f64, u64) {
    let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
    let key = crate::string::js_string_pool_atom(name.as_ptr(), name.len() as u32, hash, 0);
    (js_nanbox_string(key as i64), hash)
}

fn text(value: &str) -> f64 {
    js_nanbox_string(crate::string::js_string_from_bytes(value.as_ptr(), value.len() as u32) as i64)
}

/// Every store of `(target, key, hash, value)` that a compiled program or the
/// runtime makes without the by-name setter in front.
#[allow(clippy::type_complexity)]
const STORES: &[(&str, unsafe fn(f64, f64, u64, f64))] = &[
    ("named site", |target, key, hash, value| unsafe {
        let dir = crate::object::shapes::ordinary_dir_addr();
        crate::object::layout_probe::perry_store_or_put(
            dir,
            target.to_bits(),
            key.to_bits(),
            hash,
            value,
            1,
        );
    }),
    ("keyed site", |target, key, _, value| unsafe {
        let dir = crate::object::shapes::ordinary_dir_addr();
        crate::proxy::js_put_value_set_dynamic(dir, target, key, value, 1);
    }),
    ("PutValue", |target, key, _, value| {
        crate::proxy::js_put_value_set(target, key, value, target, 1);
    }),
    ("property key", |target, key, _, value| unsafe {
        crate::object::js_object_set_property_key(target, key, value);
    }),
    ("by name", |target, key, _, value| {
        crate::object::js_object_set_field_by_name(
            (target.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader,
            (key.to_bits() & crate::value::POINTER_MASK) as *const crate::StringHeader,
            value,
        );
    }),
];

/// `read` is the host's record of the key.
fn every_store_reaches_the_host(target: f64, name: &str, read: impl Fn() -> Option<String>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let (key, hash) = atom(name);
    let key = scope.root_nanbox_f64(key);
    for (path, store) in STORES {
        for round in 0..3 {
            let want = format!("{path} {round}");
            let value = scope.root_nanbox_f64(text(&want));
            unsafe {
                store(
                    target.get_nanbox_f64(),
                    key.get_nanbox_f64(),
                    hash,
                    value.get_nanbox_f64(),
                )
            };
            assert_eq!(
                read().as_deref(),
                Some(want.as_str()),
                "{path}, store {round}"
            );
        }
        // The mirror holds the key now: a leaf that stores by the layout alone
        // must decline it, for a heap value and for a Number.
        let dir = crate::object::shapes::ordinary_dir_addr();
        for value in [text("mirror"), 7.0] {
            unsafe {
                assert_eq!(
                    perry_probe_set(
                        dir,
                        target.get_nanbox_u64(),
                        key.get_nanbox_u64(),
                        hash,
                        value
                    ),
                    0,
                    "the store probe wrote the mirror after {path}"
                );
                assert!(!matches!(
                    probe_store_keyed(target.get_nanbox_u64(), key.get_nanbox_u64(), value),
                    crate::object::layout_probe::KeyedStore::Stored
                        | crate::object::layout_probe::KeyedStore::Append(..)
                ));
            }
        }
        let object = (target.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut ObjectHeader;
        let name = (key.get_nanbox_u64() & crate::value::POINTER_MASK) as *const _;
        assert_eq!(
            crate::object::js_object_set_field_by_name_transition_fast(object, name, 7.0),
            0
        );
        assert!(!unsafe { crate::object::shape_store::try_own_store(object, name, 7.0) });
        assert_eq!(read(), Some(format!("{path} 2")));
    }
}

#[test]
fn a_store_on_process_env_reaches_the_environment() {
    let name = "PERRY_NAMED_SETTER_STORE";
    every_store_reaches_the_host(crate::process::js_process_env(), name, || {
        std::env::var(name).ok()
    });
    unsafe { std::env::remove_var(name) };
}

#[test]
fn a_store_on_local_storage_reaches_the_area() {
    let area = crate::web_storage::local_storage_global_value();
    every_store_reaches_the_host(area, "namedSetterStore", || {
        crate::web_storage::test_local_item("namedSetterStore")
    });
}

/// A String wrapper has the same read flag and no host: its named stores are
/// ordinary ones.
#[test]
fn a_string_wrapper_has_no_host_setter() {
    let wrapper = crate::builtins::js_boxed_string_new(text("abc"), 1);
    let object = (wrapper.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader;
    assert!(unsafe {
        crate::object::proto_validity::object_is_exotic_read_receiver(object as usize)
    });
    assert!(!unsafe { object_takes_store(object) });
}

/// A write of the mirror that throws (a frozen object) leaves no flag set: the
/// next store still reaches its host. A throw runs no Rust drop.
#[test]
fn a_mirror_write_that_throws_ends_the_mirror_write() {
    // On a thread of its own: its frozen objects are of this test only.
    std::thread::spawn(store_after_a_mirror_write_that_throws)
        .join()
        .unwrap();
}

fn store_after_a_mirror_write_that_throws() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let put = |target: f64, name: &str, value: &str| {
        let key = scope.root_nanbox_f64(atom(name).0);
        let value = text(value);
        crate::exception::catch_js_throw(|| {
            crate::proxy::js_put_value_set(target, key.get_nanbox_f64(), value, target, 1)
        })
    };
    let frozen = |target: f64| crate::object::js_object_freeze(target);

    let local = scope.root_nanbox_f64(crate::web_storage::local_storage_global_value());
    let session = scope.root_nanbox_f64(crate::web_storage::session_storage_global_value());
    frozen(local.get_nanbox_f64());
    // The area itself takes the item, and is not left borrowed.
    for value in ["a", "b"] {
        assert!(put(local.get_nanbox_f64(), "frozenArea", value).is_err());
        let item = crate::web_storage::test_local_item("frozenArea");
        assert_eq!(item.as_deref(), Some(value));
    }
    assert!(object_takes_store_value(session.get_nanbox_f64()));
    assert!(object_takes_store_value(local.get_nanbox_f64()));

    let env = scope.root_nanbox_f64(crate::process::js_process_env());
    frozen(env.get_nanbox_f64());
    let name = "PERRY_NAMED_SETTER_FROZEN";
    for value in ["a", "b"] {
        assert!(put(env.get_nanbox_f64(), name, value).is_err());
        assert_eq!(std::env::var(name).as_deref(), Ok(value));
    }
    unsafe { std::env::remove_var(name) };
}

fn object_takes_store_value(value: f64) -> bool {
    unsafe {
        object_takes_store((value.to_bits() & crate::value::POINTER_MASK) as *const ObjectHeader)
    }
}
