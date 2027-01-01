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

/// Run `test` on a thread of its own, which has its own host objects.
fn apart(test: fn()) {
    std::thread::spawn(test).join().unwrap();
}

/// A storage area takes the store when its mirror is frozen (node refuses the
/// freeze), and the next ones, of the other area too. `process.env` refuses the
/// freeze and takes them.
#[test]
fn a_frozen_mirror_stops_no_store() {
    apart(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let put = |target: f64, name: &str, value: &str| {
            let key = scope.root_nanbox_f64(atom(name).0);
            let value = text(value);
            let target = scope.root_nanbox_f64(target);
            crate::exception::catch_js_throw(|| {
                crate::proxy::js_put_value_set(
                    target.get_nanbox_f64(),
                    key.get_nanbox_f64(),
                    value,
                    target.get_nanbox_f64(),
                    1,
                )
            })
        };
        let local = scope.root_nanbox_f64(crate::web_storage::local_storage_global_value());
        let session = scope.root_nanbox_f64(crate::web_storage::session_storage_global_value());
        crate::object::js_object_freeze(local.get_nanbox_f64());
        for value in ["a", "b"] {
            assert!(put(local.get_nanbox_f64(), "frozenArea", value).is_ok());
            let item = crate::web_storage::test_local_item("frozenArea");
            assert_eq!(item.as_deref(), Some(value));
        }
        for area in [&local, &session] {
            let object = area.get_nanbox_u64() & crate::value::POINTER_MASK;
            assert!(unsafe { object_takes_store(object as *const ObjectHeader) });
        }

        let env = scope.root_nanbox_f64(crate::process::js_process_env());
        let frozen = crate::exception::catch_js_throw(|| {
            crate::object::js_object_freeze(env.get_nanbox_f64())
        });
        assert!(frozen.is_err());
        let name = "PERRY_NAMED_SETTER_FROZEN";
        for value in ["a", "b"] {
            assert!(put(env.get_nanbox_f64(), name, value).is_ok());
            assert_eq!(std::env::var(name).as_deref(), Ok(value));
        }
        unsafe { std::env::remove_var(name) };
    });
}

thread_local! {
    static SETTER_CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

extern "C" fn counting_setter(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    _: f64,
) -> f64 {
    SETTER_CALLS.with(|calls| calls.set(calls.get() + 1));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `target` inherits a setter for `name`: every store and a definition reach
/// the host, and none of them runs it.
fn no_inherited_setter_runs(target: f64, name: &str, read: impl Fn() -> Option<String>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let (key, hash) = atom(name);
    let key = scope.root_nanbox_f64(key);
    let proto = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::object::js_object_alloc(0, 4) as i64,
    ));
    let setter = crate::closure::js_closure_alloc(crate::fn_info!(counting_setter, 1), 0);
    crate::object::js_object_define_accessor(
        proto.get_nanbox_f64(),
        key.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_UNDEFINED),
        crate::value::js_nanbox_pointer(setter as i64),
    );
    crate::object::js_object_set_prototype_of(target.get_nanbox_f64(), proto.get_nanbox_f64());
    // The setter is one that an ordinary heir would run.
    let heir = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::object::js_object_alloc(0, 4) as i64,
    ));
    crate::object::js_object_set_prototype_of(heir.get_nanbox_f64(), proto.get_nanbox_f64());
    let (to, name_value) = (heir.get_nanbox_f64(), key.get_nanbox_f64());
    crate::proxy::js_put_value_set(to, name_value, 1.0, to, 1);
    assert_eq!(SETTER_CALLS.with(|calls| calls.replace(0)), 1);

    let check = |path: &str, want: &str| {
        assert_eq!(read().as_deref(), Some(want), "{path}");
        assert_eq!(SETTER_CALLS.with(|calls| calls.get()), 0, "{path}");
        let object = (target.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut ObjectHeader;
        let name = (key.get_nanbox_u64() & crate::value::POINTER_MASK) as *const _;
        // The next store meets a name that the mirror does not hold.
        assert_ne!(crate::object::js_object_delete_field(object, name), 0);
    };
    for (path, store) in STORES {
        let value = text(path);
        unsafe { store(target.get_nanbox_f64(), key.get_nanbox_f64(), hash, value) };
        check(path, path);
    }
    let value = text("defined");
    let (to, name_value) = (target.get_nanbox_f64(), key.get_nanbox_f64());
    assert!(crate::object::property_ops::create_data_property(
        to, name_value, value
    ));
    check("define", "defined");
}

#[test]
fn a_store_on_process_env_runs_no_inherited_setter() {
    apart(|| {
        let name = "PERRY_NAMED_SETTER_INHERITED";
        no_inherited_setter_runs(crate::process::js_process_env(), name, || {
            std::env::var(name).ok()
        });
    });
}

#[test]
fn a_store_on_local_storage_runs_no_inherited_setter() {
    apart(|| {
        let area = crate::web_storage::local_storage_global_value();
        no_inherited_setter_runs(area, "inheritedSetter", || {
            crate::web_storage::test_local_item("inheritedSetter")
        });
    });
}
