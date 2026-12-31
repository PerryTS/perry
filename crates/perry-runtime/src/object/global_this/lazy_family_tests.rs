//! LAZYPROTO P1: builtin families born on first observation
//! (`BuiltinConstructorDeclaration::lazy`).
use super::*;

fn lazy_declarations() -> Vec<&'static BuiltinConstructorDeclaration> {
    GLOBAL_THIS_BUILTIN_CONSTRUCTORS
        .iter()
        .filter(|declaration| declaration.lazy)
        .collect()
}

/// `value`'s own string keys, through `Object.getOwnPropertyNames`.
fn own_names(value: f64) -> Vec<String> {
    let names = super::super::js_object_get_own_property_names(value);
    let array = crate::value::js_nanbox_get_pointer(names) as *const crate::array::ArrayHeader;
    (0..crate::array::js_array_length(array))
        .map(|index| {
            let key = crate::array::js_array_get_f64_unchecked(array, index);
            super::super::property_ops::set::key_to_rust_string(key).unwrap()
        })
        .collect()
}

fn constructor(declaration: &BuiltinConstructorDeclaration) -> f64 {
    js_get_global_this_builtin_value(declaration.name.as_ptr(), declaration.name.len())
}

/// Fixture 4: realm setup allocates and binds a lazy family's constructor
/// and births nothing else; the first ask for its prototype births it. The
/// core realm (phase A, what every program starts with) is checked before
/// anything completes it: phase B's eager rows link to their parents
/// (DOMException births Error). EventTarget is born at phase A through
/// Performance's parent link (lazy realm step 3 makes that link lazy).
#[test]
fn realm_population_does_not_birth_lazy_families() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            fetch_globals::core_realm_for_test();
            let lazy = lazy_declarations();
            assert!(!lazy.is_empty(), "Navigator is declared lazy");
            for declaration in &lazy {
                let ctor = crate::array::intrinsic_constructor_addr_if_bound(declaration.identity);
                if ctor == 0 {
                    // A phase-B family: bound when the realm completes.
                    continue;
                }
                if declaration.name == "EventTarget" {
                    continue;
                }
                assert_eq!(
                    crate::array::intrinsic_prototype_addr_if_bound(declaration.identity),
                    0,
                    "{} was born at realm setup",
                    declaration.name
                );
                // SAFETY: the realm's live constructor closure.
                assert!(
                    unsafe { crate::closure::props::bag_of(ctor) }.is_null(),
                    "{}: an unborn constructor has no bag",
                    declaration.name
                );
            }
            js_get_global_this();
            for declaration in &lazy {
                let ctor = crate::array::intrinsic_constructor_addr_if_bound(declaration.identity);
                assert_ne!(ctor, 0, "{}: setup binds the constructor", declaration.name);
                assert_eq!(
                    crate::value::js_nanbox_get_pointer(constructor(declaration)) as usize,
                    ctor,
                    "{}: globalThis binds the realm's constructor",
                    declaration.name
                );
                let proto = builtin_prototype_value(declaration.name);
                assert!(JSValue::from_bits(proto.to_bits()).is_pointer());
                assert_eq!(
                    crate::array::intrinsic_prototype_addr_if_bound(declaration.identity),
                    crate::value::js_nanbox_get_pointer(proto) as usize,
                    "{}: the first ask births the family",
                    declaration.name
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

extern "C" fn declared_static_fixture(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    value
}

/// Fixture 5: every `lazy` declaration can be born late. The presence of a
/// declared static answers without a birth, and only when the birth
/// installs it (the declared statics are own keys of the born constructor).
/// Listing the constructor's keys births it, so the listing is the born
/// constructor's: `length`, `name`, `prototype` and its statics.
#[test]
fn lazy_declarations_are_bornable_late() {
    let _lock = crate::gc::global_side_table_test_lock();
    // The provider installs the declared statics at the birth (the stdlib's
    // streams install, in miniature).
    crate::external_family::provide_from_for_tests(crate::fn_info!(
        declared_static_fixture, 1; with_declared(1)
    ));
    js_get_global_this();
    let mut mismatches = Vec::new();
    for declaration in lazy_declarations() {
        let ptr = crate::value::js_nanbox_get_pointer(constructor(declaration)) as usize;
        let unborn = crate::array::intrinsic_prototype_addr_if_bound(declaration.identity) == 0;
        for key in declaration.statics {
            assert!(
                crate::object::has_own_helpers::closure_own_key_present(ptr, key),
                "{}.{key}: a declared static is present",
                declaration.name
            );
            assert!(
                !unborn
                    || crate::array::intrinsic_prototype_addr_if_bound(declaration.identity) == 0,
                "{}.{key}: presence birthed it",
                declaration.name
            );
        }
        let listed = own_names(constructor(declaration));
        assert_ne!(
            crate::array::intrinsic_prototype_addr_if_bound(declaration.identity),
            0,
            "{}: listing its keys births it",
            declaration.name
        );
        for key in ["length", "name", "prototype"]
            .into_iter()
            .chain(declaration.statics.iter().copied())
        {
            if !listed.iter().any(|listed| listed == key) {
                mismatches.push(format!(
                    "{}: born lacks declared {key}: {listed:?}",
                    declaration.name
                ));
            }
        }
        if listed[..3] != ["length", "name", "prototype"] {
            mismatches.push(format!("{}: born order {listed:?}", declaration.name));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// A lazy constructor's declared statics are the realm source's: its own
/// keys there minus `length`, `name` and `prototype`, in that order.
#[test]
fn lazy_declared_statics_are_the_realm_sources() {
    let realm: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/realm-v1.json")))
            .expect("realm-v1.json");
    let declarations = realm["declarations"].as_array().expect("declarations");
    for declaration in lazy_declarations() {
        let source = declarations
            .iter()
            .find(|d| d["kind"] == "constructor" && d["name"] == declaration.name);
        let Some(source) = source else {
            // No realm source (Iterator): no declared statics.
            assert!(
                declaration.statics.is_empty(),
                "{}: statics without a source",
                declaration.name
            );
            continue;
        };
        let statics: Vec<&str> = source["own_key_order"]
            .as_array()
            .expect("own_key_order")
            .iter()
            .map(|key| key.as_str().expect("key"))
            .filter(|key| !matches!(*key, "length" | "name" | "prototype"))
            .collect();
        assert_eq!(
            statics, declaration.statics,
            "{}: declared statics differ from the realm source",
            declaration.name
        );
    }
}

/// The prototype's and the constructor's own keys, and the constructor's
/// `name`, after `first` births the family in a fresh realm (a new agent
/// thread).
fn keys_after_first_touch(first: fn(f64)) -> (Vec<String>, Vec<String>, String) {
    // The program-selected getters (`navigator` install) are part of the birth.
    crate::feature_hooks::js_runtime_install_navigator();
    std::thread::spawn(move || {
        js_get_global_this();
        let ctor = js_get_global_this_builtin_value(b"Navigator".as_ptr(), 9);
        first(ctor);
        let proto = builtin_prototype_value("Navigator");
        let key = crate::string::js_string_from_bytes(b"name".as_ptr(), 4);
        let name = js_object_get_field_by_name_f64(
            crate::value::js_nanbox_get_pointer(ctor) as *const ObjectHeader,
            key,
        );
        let name = super::super::property_ops::set::key_to_rust_string(name).unwrap();
        (own_names(proto), own_names(ctor), name)
    })
    .join()
    .unwrap()
}

/// Fixture 2: the family's keys are the declaration's whatever observation
/// births it: the intrinsic ask, a write to the constructor (its bag), an
/// instance, or the `prototype` read.
#[test]
fn lazy_family_keys_do_not_depend_on_the_first_touch() {
    let _lock = crate::gc::global_side_table_test_lock();
    let by_intrinsic = keys_after_first_touch(|_| {
        builtin_prototype_value("Navigator");
    });
    // A define of the constructor's own `name` before the birth (it needs the
    // bag): the birth comes first, so the define is not undone by it.
    let by_write = keys_after_first_touch(|ctor| {
        let ptr = crate::value::js_nanbox_get_pointer(ctor) as usize;
        let renamed = crate::string::js_string_from_bytes(b"Renamed".as_ptr(), 7);
        super::super::define_builtin_data_property(
            ptr as *mut ObjectHeader,
            crate::string::js_string_from_bytes(b"name".as_ptr(), 4),
            crate::value::js_nanbox_string(renamed as i64),
            "name".to_string(),
            super::super::PropertyAttrs::new(false, false, true),
        );
        let key = crate::string::js_string_from_bytes(b"x".as_ptr(), 1);
        js_object_set_field_by_name(ptr as *mut ObjectHeader, key, 1.0);
    });
    let by_instance = keys_after_first_touch(|_| {
        crate::navigator::js_navigator_object();
    });
    let by_read = keys_after_first_touch(|ctor| {
        crate::object::js_function_prototype_value_for_read(ctor);
    });
    assert_eq!(by_intrinsic.1, ["length", "name", "prototype"]);
    assert_eq!(by_write.1, ["length", "name", "prototype", "x"]);
    assert_eq!(by_intrinsic.2, "Navigator");
    assert_eq!(
        by_write.2, "Renamed",
        "the birth undid a define made before it"
    );
    for (order, keys) in [
        ("write", &by_write),
        ("instance", &by_instance),
        ("read", &by_read),
    ] {
        assert_eq!(
            keys.0, by_intrinsic.0,
            "prototype keys, first touch {order}"
        );
        if order != "write" {
            assert_eq!(
                keys.1, by_intrinsic.1,
                "constructor keys, first touch {order}"
            );
            assert_eq!(
                keys.2, by_intrinsic.2,
                "constructor name, first touch {order}"
            );
        }
    }
    assert_eq!(
        by_intrinsic.0,
        [
            "constructor",
            "hardwareConcurrency",
            "locks",
            "language",
            "languages",
            "userAgent",
            "platform"
        ]
    );
}

/// Fixture 3 (runtime half): enumerating the global object births no lazy
/// family; reading `Navigator.prototype` through the global does.
#[test]
fn global_enumeration_does_not_birth_lazy_families() {
    let _lock = crate::gc::global_side_table_test_lock();
    let global = js_get_global_this();
    let names = own_names(global);
    assert!(names.iter().any(|name| name == "Navigator"));
    let navigator = crate::object::BuiltinConstructorIdentity::Navigator;
    assert_eq!(
        crate::array::intrinsic_prototype_addr_if_bound(navigator),
        0
    );
    let ctor = js_get_global_this_builtin_value(b"Navigator".as_ptr(), 9);
    let key = crate::string::js_string_from_bytes(b"prototype".as_ptr(), 9);
    let proto = js_object_get_field_by_name_f64(
        crate::value::js_nanbox_get_pointer(ctor) as *const ObjectHeader,
        key,
    );
    assert_ne!(
        crate::array::intrinsic_prototype_addr_if_bound(navigator),
        0
    );
    assert_eq!(
        crate::value::js_nanbox_get_pointer(proto) as usize,
        crate::array::intrinsic_prototype_addr_if_bound(navigator)
    );
}

/// LAZYPROTO P2 batch B2: the families declared lazy, by name. Pinned here so
/// that a family forced back to eager fails this test instead of silently
/// costing its setup again.
const B2_LAZY: &[&str] = &[
    "TextEncoder",
    "TextDecoder",
    "TextEncoderStream",
    "TextDecoderStream",
    "CompressionStream",
    "DecompressionStream",
    "WritableStream",
    "TransformStream",
    "URLPattern",
    "MessageEvent",
    "CustomEvent",
    "FormData",
    "Blob",
    "File",
    "Headers",
    "Request",
    "MessageChannel",
    "MessagePort",
    "BroadcastChannel",
    "Crypto",
    "CryptoKey",
    "Storage",
    "DisposableStack",
    "AsyncDisposableStack",
    "SuppressedError",
    "ReadableByteStreamController",
    "ReadableStreamBYOBReader",
    "ReadableStreamBYOBRequest",
    "WritableStreamDefaultController",
    "WritableStreamDefaultWriter",
    "TransformStreamDefaultController",
];

/// RSTREAM A2: every Web Streams family, the byte-stream, writable and
/// transform ones included, is an external family: its members are the streams provider's,
/// so no stream code is linked into a program that never reaches one.
#[test]
fn readable_stream_families_are_external() {
    for name in [
        "ReadableStream",
        "ReadableStreamDefaultController",
        "ReadableStreamDefaultReader",
        "ReadableByteStreamController",
        "ReadableStreamBYOBReader",
        "ReadableStreamBYOBRequest",
        "WritableStream",
        "WritableStreamDefaultController",
        "WritableStreamDefaultWriter",
        "TransformStream",
        "TransformStreamDefaultController",
    ] {
        let declaration = crate::object::BuiltinConstructorIdentity::for_name(name)
            .unwrap_or_else(|| panic!("{name} is not a builtin constructor"))
            .declaration();
        assert!(
            declaration.lazy && declaration.external,
            "{name}: lazy external"
        );
    }
}

#[test]
fn b2_families_are_lazy_and_unborn_after_setup() {
    let _lock = crate::gc::global_side_table_test_lock();
    js_get_global_this();
    for name in B2_LAZY {
        let identity = crate::object::BuiltinConstructorIdentity::for_name(name)
            .unwrap_or_else(|| panic!("{name} is not a builtin constructor"));
        assert!(identity.declaration().lazy, "{name} is not declared lazy");
        assert_eq!(
            crate::array::intrinsic_prototype_addr_if_bound(identity),
            0,
            "{name} was born at realm setup"
        );
        assert_ne!(
            crate::array::intrinsic_constructor_addr_if_bound(identity),
            0,
            "{name}: setup binds the constructor"
        );
    }
}

/// `length` of an unborn constructor reads as the birth installs it.
#[test]
fn unborn_lazy_constructor_length_is_the_spec_length() {
    let _lock = crate::gc::global_side_table_test_lock();
    js_get_global_this();
    let read_length = |name: &str| {
        let ctor = js_get_global_this_builtin_value(name.as_ptr(), name.len());
        let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
        js_object_get_field_by_name_f64(
            crate::value::js_nanbox_get_pointer(ctor) as *const ObjectHeader,
            key,
        )
    };
    for name in B2_LAZY {
        let identity = crate::object::BuiltinConstructorIdentity::for_name(name).unwrap();
        let unborn = read_length(name);
        assert_eq!(
            crate::array::intrinsic_prototype_addr_if_bound(identity),
            0,
            "{name}: reading length birthed it"
        );
        builtin_prototype_value(name);
        let born = read_length(name);
        assert_eq!(
            unborn.to_bits(),
            born.to_bits(),
            "{name}: length changed at birth"
        );
        if let Some(spec) = crate::object::builtin_constructor_spec_length(name) {
            assert_eq!(born, spec as f64, "{name}: declared length");
        }
    }
}

/// The areas behind `localStorage` / `sessionStorage` are made by the first
/// read of the global (Node's accessors), and that read births `Storage`.
#[test]
fn storage_areas_are_made_by_their_getters() {
    let _lock = crate::gc::global_side_table_test_lock();
    js_get_global_this();
    let storage = crate::object::BuiltinConstructorIdentity::Storage;
    assert_eq!(
        crate::object::LOCAL_STORAGE_PTR.load(std::sync::atomic::Ordering::Acquire),
        0
    );
    assert_eq!(
        crate::object::SESSION_STORAGE_PTR.load(std::sync::atomic::Ordering::Acquire),
        0
    );
    assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(storage), 0);
    crate::web_storage::test_read_storage_globals();
    let proto = crate::array::intrinsic_prototype_addr_if_bound(storage);
    assert_ne!(proto, 0, "the first read of the global births Storage");
    for slot in [
        crate::object::LOCAL_STORAGE_PTR.erase(),
        crate::object::SESSION_STORAGE_PTR.erase(),
    ] {
        let area = slot.load(std::sync::atomic::Ordering::Acquire) as usize;
        assert_ne!(area, 0, "the getter made the area");
        assert_eq!(
            crate::object::prototype_chain::object_static_prototype(area),
            Some(crate::value::js_nanbox_pointer(proto as i64).to_bits()),
            "the area inherits Storage.prototype"
        );
    }
}

/// A lazy interface child links to its parent in its own birth: the same two
/// links the population makes for an eager child.
#[test]
fn lazy_interface_children_link_to_their_parent_in_their_birth() {
    let _lock = crate::gc::global_side_table_test_lock();
    js_get_global_this();
    for (child, parent) in [
        ("CustomEvent", "Event"),
        ("MessageEvent", "Event"),
        ("BroadcastChannel", "EventTarget"),
    ] {
        let child_id = crate::object::BuiltinConstructorIdentity::for_name(child).unwrap();
        let parent_id = crate::object::BuiltinConstructorIdentity::for_name(parent).unwrap();
        assert_eq!(
            crate::array::intrinsic_prototype_addr_if_bound(child_id),
            0,
            "{child}"
        );
        let proto = crate::value::js_nanbox_get_pointer(builtin_prototype_value(child)) as usize;
        let parent_proto = crate::array::intrinsic_prototype_addr_if_bound(parent_id);
        assert_eq!(
            crate::object::prototype_chain::object_static_prototype(proto),
            Some(crate::value::js_nanbox_pointer(parent_proto as i64).to_bits()),
            "{child}.prototype inherits {parent}.prototype"
        );
        let ctor = crate::array::intrinsic_constructor_addr_if_bound(child_id);
        let parent_ctor = crate::array::intrinsic_constructor_addr_if_bound(parent_id);
        assert_eq!(
            crate::closure::closure_static_prototype(ctor),
            Some(crate::value::js_nanbox_pointer(parent_ctor as i64).to_bits()),
            "{child} inherits the {parent} constructor"
        );
    }
}

/// `Object.getPrototypeOf` of an unborn lazy interface child births it, so it
/// answers the parent constructor the birth links.
#[test]
fn unborn_lazy_child_constructor_reports_its_parent() {
    let _lock = crate::gc::global_side_table_test_lock();
    js_get_global_this();
    for (child, parent) in [("CustomEvent", "Event"), ("MessageEvent", "Event")] {
        let child_id = crate::object::BuiltinConstructorIdentity::for_name(child).unwrap();
        assert_eq!(
            crate::array::intrinsic_prototype_addr_if_bound(child_id),
            0,
            "{child} is unborn"
        );
        let ctor = js_get_global_this_builtin_value(child.as_ptr(), child.len());
        let parent_ctor = js_get_global_this_builtin_value(parent.as_ptr(), parent.len());
        assert_eq!(
            crate::object::js_object_get_prototype_of(ctor).to_bits(),
            parent_ctor.to_bits(),
            "Object.getPrototypeOf({child}) === {parent}"
        );
    }
}

/// An unborn lazy interface child's `__proto__` and its parent's statics read
/// through the link its birth makes, as `Object.getPrototypeOf` does.
#[test]
fn unborn_lazy_child_reads_reach_its_parent() {
    let _lock = crate::gc::global_side_table_test_lock();
    js_get_global_this();
    let read = |name: &str, key: &str| {
        let ctor = js_get_global_this_builtin_value(name.as_ptr(), name.len());
        js_object_get_field_by_name_f64(
            crate::value::js_nanbox_get_pointer(ctor) as *const ObjectHeader,
            crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32),
        )
    };
    let event = js_get_global_this_builtin_value("Event".as_ptr(), 5);
    assert_eq!(
        read("CustomEvent", "AT_TARGET"),
        2.0,
        "CustomEvent.AT_TARGET"
    );
    assert_eq!(
        read("MessageEvent", "__proto__").to_bits(),
        event.to_bits(),
        "MessageEvent.__proto__ === Event"
    );
}

/// Two-phase realm, stage 1: the "realm complete" predicate is false on a
/// thread without a realm and true once `js_get_global_this` returned (the
/// two phases run back to back); the complete entry returns the one global.
#[test]
fn realm_is_complete_once_the_global_is_handed_out() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        assert!(!fetch_globals::realm_is_complete());
        assert!(!global_this_is_materialized());
        let first = js_get_global_this();
        assert!(fetch_globals::realm_is_complete());
        assert!(global_this_is_materialized());
        assert_eq!(first.to_bits(), js_get_global_this().to_bits());
        assert!(is_thread_realm_global(
            crate::value::js_nanbox_get_pointer(first) as *mut ObjectHeader
        ));
    })
    .join()
    .unwrap();
}

/// R-V: a realm populated later on the same thread (a `vm` context) births
/// its families into its own global; it never writes the thread realm's
/// [[Intrinsics]] entries. The thread realm's unborn families keep their own
/// prototype: `C.prototype` and the intrinsic agree, and are not the vm's.
#[test]
fn vm_context_before_lazy_family_keeps_thread_intrinsics() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        js_get_global_this();
        let scope = crate::gc::RuntimeHandleScope::new();
        let vm_global = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        vm_global.with_mut_ptr::<ObjectHeader, _>(|global| {
            crate::object::populate_global_this_builtins(global)
        });
        let member = |target: f64, key: &str| {
            js_object_get_field_by_name_f64(
                crate::value::js_nanbox_get_pointer(target) as *const ObjectHeader,
                crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32),
            )
        };
        let names = lazy_declarations()
            .into_iter()
            .filter(|declaration| !declaration.no_prototype && !declaration.external)
            .map(|declaration| declaration.name)
            // `Iterator.prototype` is the thread's one %IteratorPrototype%
            // in every realm (shared before LAZY2; a vm realm of its own is
            // step 5).
            .filter(|name| *name != "Iterator")
            .chain(["TypeError", "Map"]);
        for name in names {
            let vm_ctor = vm_global.with_mut_ptr::<ObjectHeader, _>(|global| {
                member(crate::value::js_nanbox_pointer(global as i64), name)
            });
            let vm_proto = member(vm_ctor, "prototype");
            let ctor = js_get_global_this_builtin_value(name.as_ptr(), name.len());
            assert_ne!(
                ctor.to_bits(),
                vm_ctor.to_bits(),
                "{name}: the vm realm has its own constructor"
            );
            let proto = member(ctor, "prototype");
            assert!(
                JSValue::from_bits(proto.to_bits()).is_pointer(),
                "{name}.prototype of the thread realm is an object"
            );
            assert_ne!(
                proto.to_bits(),
                vm_proto.to_bits(),
                "{name}: the thread realm's prototype is not the vm's"
            );
            assert_eq!(
                builtin_prototype_value(name).to_bits(),
                proto.to_bits(),
                "{name}: the thread intrinsic is the thread constructor's prototype"
            );
        }
    })
    .join()
    .unwrap();
}

/// LAZY2 step 1 (R-L2): every family but the roots is lazy; the roots
/// (`Object`, `Function`) are born at setup.
#[test]
fn every_family_but_the_roots_is_lazy() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        js_get_global_this();
        for declaration in GLOBAL_THIS_BUILTIN_CONSTRUCTORS {
            let root = matches!(declaration.name, "Object" | "Function");
            if root {
                assert!(!declaration.lazy, "{} is a root", declaration.name);
                let proto = if declaration.name == "Object" {
                    crate::array::object_prototype_addr()
                } else {
                    crate::array::intrinsic_prototype_addr_if_bound(declaration.identity)
                };
                assert_ne!(proto, 0, "{}: a root is born at setup", declaration.name);
            } else if declaration.no_prototype {
                // Born/unborn is read off the prototype cell, which a family
                // without a prototype never fills: Proxy is born at setup.
                assert!(!declaration.lazy, "{} has no prototype", declaration.name);
                assert!(!declaration.phase_b, "{} is phase A", declaration.name);
            } else if !declaration.phase_b {
                assert!(
                    declaration.lazy,
                    "{} (phase A) is not lazy",
                    declaration.name
                );
            } else {
                // Buffer is the agent's node:buffer constructor, not a
                // realm-allocated one: it stays a phase-B row.
                assert_eq!(declaration.name, "Buffer", "the only phase-B constructor");
            }
        }
    })
    .join()
    .unwrap();
}

/// R-BIRTH-COMPLETE: a family's birth seals its prototype and publishes its
/// agent slot, and notes its memo row: the identity reader answers for it
/// only from then on, and never births it.
#[test]
fn a_birth_seals_its_family_and_identity_reads_do_not_birth() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        js_get_global_this();
        let array = crate::object::BuiltinConstructorIdentity::Array;
        let map = crate::object::BuiltinConstructorIdentity::Map;
        // Identity questions on an unborn family answer "not it".
        assert_eq!(crate::array::array_prototype_addr_if_resolved(), 0);
        let arr = crate::array::js_array_alloc(0);
        crate::array::js_array_push_f64(arr, 1.0);
        assert_eq!(
            crate::array::intrinsic_prototype_addr_if_bound(array),
            0,
            "an index write births Array"
        );
        // A value question births it, once; the memo row follows the birth.
        let proto = crate::array::intrinsic_prototype_addr(array);
        assert_ne!(proto, 0);
        assert_eq!(crate::array::array_prototype_addr_if_resolved(), proto);
        for (identity, family) in [
            (array, crate::codegen_abi::BuiltinProto::Array),
            (map, crate::codegen_abi::BuiltinProto::Map),
        ] {
            let proto = crate::array::intrinsic_prototype_addr(identity);
            let published = crate::agent_ptrs::intrinsic_proto(family as usize);
            let expected = if identity == array {
                // Array.prototype is sealed through its property bag.
                unsafe {
                    crate::array::array_property_bag(proto as *const crate::array::ArrayHeader)
                        as usize
                }
            } else {
                proto
            };
            assert_eq!(
                published as usize, expected,
                "{family:?}: the birth publishes its agent slot"
            );
        }
    })
    .join()
    .unwrap();
}

/// A lazy error kind births `Error` first and links to it; `instanceof`
/// against an unborn builtin answers from its born family.
#[test]
fn error_kinds_birth_error_first_and_instanceof_answers_born() {
    let _lock = crate::gc::global_side_table_test_lock();
    // The core realm: phase B's DOMException would birth Error.
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            fetch_globals::core_realm_for_test();
            let error = crate::object::BuiltinConstructorIdentity::Error;
            let type_error = crate::object::BuiltinConstructorIdentity::TypeError;
            let set = crate::object::BuiltinConstructorIdentity::Set;
            // The realm cell, not a global read (that completes the realm).
            let set_ctor = crate::value::js_nanbox_pointer(
                crate::array::intrinsic_constructor_addr_if_bound(set) as i64,
            );
            let plain =
                crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
            // `instanceof` reads the constructor's @@hasInstance and
            // `prototype`: it births the family and answers from it.
            let answer = crate::object::js_instanceof_dynamic(plain, set_ctor);
            assert_eq!(answer.to_bits(), crate::value::TAG_FALSE);
            assert_ne!(crate::array::intrinsic_prototype_addr_if_bound(set), 0);
            assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(error), 0);
            let proto = crate::array::intrinsic_prototype_addr(type_error);
            let error_proto = crate::array::intrinsic_prototype_addr_if_bound(error);
            assert_ne!(error_proto, 0, "TypeError's birth births Error");
            assert_eq!(
                crate::object::prototype_chain::object_static_prototype(proto),
                Some(crate::value::js_nanbox_pointer(error_proto as i64).to_bits())
            );
            let ctor = crate::array::intrinsic_constructor_addr_if_bound(type_error);
            let error_ctor = crate::array::intrinsic_constructor_addr_if_bound(error);
            assert_eq!(
                crate::closure::closure_static_prototype(ctor),
                Some(crate::value::js_nanbox_pointer(error_ctor as i64).to_bits())
            );
            assert_eq!(ERROR_CONSTRUCTOR_PTR.with(|c| c.get()), error_ctor);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Q5: a RegExp is born on its family's cell (no private global slot), and
/// that births the family.
#[cfg(feature = "regex-engine")]
#[test]
fn regexp_reads_its_family_cell() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        js_get_global_this();
        let regexp = crate::object::BuiltinConstructorIdentity::RegExp;
        assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(regexp), 0);
        let proto = crate::regex::instance::intrinsic_prototype();
        assert_eq!(
            crate::value::js_nanbox_get_pointer(proto) as usize,
            crate::array::intrinsic_prototype_addr_if_bound(regexp)
        );
        assert_eq!(builtin_prototype_value("RegExp").to_bits(), proto.to_bits());
    })
    .join()
    .unwrap();
}

/// Soundness of an unborn constructor's own keys: a key outside its declared
/// statics (`Array.fromAsync`, `Map[Symbol.species]`) is read from the born
/// family, and a declared static's presence (`'from' in Array`) answers
/// without a birth.
#[test]
fn unborn_constructor_reads_beyond_the_declared_statics_birth() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        js_get_global_this();
        let identity = crate::object::BuiltinConstructorIdentity::for_name;
        let field = |ctor: f64, key: &str| {
            let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
            crate::object::js_object_get_field_by_name_f64(
                crate::value::js_nanbox_get_pointer(ctor) as *const ObjectHeader,
                key,
            )
        };
        let is_function = crate::collection_iter::is_callable;
        let array = identity("Array").unwrap();
        let array_ctor = js_get_global_this_builtin_value(b"Array".as_ptr(), 5);
        let from = crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
            b"from".as_ptr(),
            4,
        ) as i64);
        assert_eq!(
            crate::object::js_object_has_property(array_ctor, from).to_bits(),
            crate::value::TAG_TRUE
        );
        assert_eq!(
            crate::array::intrinsic_prototype_addr_if_bound(array),
            0,
            "'from' in Array births Array"
        );
        assert!(
            is_function(field(array_ctor, "fromAsync")),
            "Array.fromAsync"
        );
        assert_ne!(crate::array::intrinsic_prototype_addr_if_bound(array), 0);
        let map = identity("Map").unwrap();
        let map_ctor = js_get_global_this_builtin_value(b"Map".as_ptr(), 3);
        assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(map), 0);
        let species =
            crate::value::js_nanbox_pointer(crate::symbol::well_known_symbol("species") as i64);
        let value = unsafe { crate::symbol::js_object_get_symbol_property(map_ctor, species) };
        assert_eq!(
            value.to_bits(),
            map_ctor.to_bits(),
            "Map[Symbol.species] is Map"
        );
    })
    .join()
    .unwrap();
}

/// `%TypedArray%.prototype.toString` is `Array.prototype.toString`
/// (ECMA-262 §23.2.3.33) from the first observation of the typed-array
/// prototype, whether or not Array is born by then.
#[test]
fn typed_array_prototype_to_string_is_arrays_before_array_is_born() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        js_get_global_this();
        let array = crate::object::BuiltinConstructorIdentity::for_name("Array").unwrap();
        let get = |object: *const ObjectHeader, name: &str| {
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            crate::object::js_object_get_field_by_name_f64(object, key)
        };
        let (_, typed_array_proto) = ensure_typed_array_intrinsic();
        assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(array), 0);
        let typed = get(typed_array_proto, "toString");
        assert!(crate::collection_iter::is_callable(typed), "own toString");
        let array_ctor = js_get_global_this_builtin_value(b"Array".as_ptr(), 5);
        let array_proto = get(
            crate::value::js_nanbox_get_pointer(array_ctor) as *const ObjectHeader,
            "prototype",
        );
        let array_to_string = get(
            crate::value::js_nanbox_get_pointer(array_proto) as *const ObjectHeader,
            "toString",
        );
        assert_eq!(typed.to_bits(), array_to_string.to_bits());
    })
    .join()
    .unwrap();
}

/// `Iterator` declares no statics in the realm source, yet its birth installs
/// `Iterator.from`: the unborn constructor is a FunctionDictionary (no
/// compiled read site proves the key absent), and reading it births the
/// family and answers.
#[test]
fn unborn_iterator_constructor_answers_its_undeclared_statics() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        fetch_globals::core_realm_for_test();
        let iterator = crate::object::BuiltinConstructorIdentity::for_name("Iterator").unwrap();
        let ctor = js_get_global_this_builtin_value(b"Iterator".as_ptr(), 8);
        assert!(
            !unsafe {
                crate::closure::shape::closure_on_base_shape(crate::value::js_nanbox_get_pointer(
                    ctor,
                )
                    as *const crate::closure::ClosureHeader)
            },
            "no read site proves `from` absent on the unborn constructor"
        );
        let key = crate::string::js_string_from_bytes(b"from".as_ptr(), 4);
        let from = crate::object::js_object_get_field_by_name_f64(
            crate::value::js_nanbox_get_pointer(ctor) as *const ObjectHeader,
            key,
        );
        assert!(crate::collection_iter::is_callable(from), "Iterator.from");
        assert_ne!(crate::array::intrinsic_prototype_addr_if_bound(iterator), 0);
    })
    .join()
    .unwrap();
}

/// A realm populated on a thread before the thread's own realm births
/// EventTarget eagerly into its own global and declares the layout of its
/// own prototype; it writes nothing into the thread's entry. The thread's
/// own birth then declares the thread layout, so `new EventTarget()` in the
/// thread realm inherits from the thread's `EventTarget.prototype` (not the
/// other realm's, which the layout's identity word would also keep alive).
#[test]
fn realm_populated_before_the_thread_event_target_keeps_the_thread_layout() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::feature_hooks::js_runtime_install_event_target();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let id = crate::object::BuiltinConstructorIdentity::EventTarget;
            let scope = crate::gc::RuntimeHandleScope::new();
            let vm_global = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            vm_global.with_mut_ptr::<ObjectHeader, _>(|global| {
                crate::object::populate_global_this_builtins(global)
            });
            // Populating a realm on a thread that has none materializes the
            // thread's own realm partway (and births its EventTarget); the
            // other realm's EventTarget is born first either way.
            if crate::array::intrinsic_prototype_addr_if_bound(id) == 0 {
                assert_eq!(
                    crate::array::realm_instance_layout(id),
                    0,
                    "the other realm declared its EventTarget layout into the thread's entry"
                );
            }
            js_get_global_this();
            let proto = builtin_prototype_value("EventTarget");
            assert!(JSValue::from_bits(proto.to_bits()).is_pointer());
            let instance = crate::event_target::js_event_target_new();
            let inherited = crate::object::js_object_get_prototype_of(
                crate::value::js_nanbox_pointer(instance as i64),
            );
            assert_eq!(
                inherited.to_bits(),
                proto.to_bits(),
                "new EventTarget() in the thread realm inherits from the thread's EventTarget.prototype"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// A birth that unwinds (here: a throw after the constructor's statics are
/// installed, before anything is published) leaves the family unborn, not
/// half born: the next ask births it again, over the half-installed
/// constructor bag, and the result is a clean birth's family.
#[test]
fn a_birth_that_unwinds_births_again_on_the_next_ask() {
    let _lock = crate::gc::global_side_table_test_lock();
    let id = crate::object::BuiltinConstructorIdentity::Map;
    let names = |ctor: f64, proto: f64| (own_names(ctor), own_names(proto));
    let clean = std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            js_get_global_this();
            let ctor = js_get_global_this_builtin_value(b"Map".as_ptr(), 3);
            names(ctor, builtin_prototype_value("Map"))
        })
        .unwrap()
        .join()
        .unwrap();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            js_get_global_this();
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(id),
                0,
                "Map is unborn"
            );
            UNWIND_IN_BIRTH_FOR_TEST.with(|c| c.set(id as u8));
            let unwound =
                crate::exception::catch_js_throw(|| crate::array::intrinsic_prototype_addr(id));
            assert_eq!(unwound, Err(1.5), "the birth threw");
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(id),
                0,
                "an unwound birth publishes nothing"
            );
            assert!(
                !crate::gc::gc_is_suppressed(),
                "the birth's no-move window closed"
            );
            let proto = crate::array::intrinsic_prototype_addr(id);
            assert_ne!(proto, 0, "the next ask births the family");
            let ctor = js_get_global_this_builtin_value(b"Map".as_ptr(), 3);
            let key = crate::string::js_string_from_bytes(b"prototype".as_ptr(), 9);
            let own_proto = js_object_get_field_by_name_f64(
                crate::value::js_nanbox_get_pointer(ctor) as *const ObjectHeader,
                key,
            );
            assert_eq!(
                crate::value::js_nanbox_get_pointer(own_proto) as usize,
                proto,
                "Map.prototype is the born prototype"
            );
            assert_eq!(
                names(ctor, crate::value::js_nanbox_pointer(proto as i64)),
                clean,
                "the family born after an unwind has a clean birth's keys"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// The noters a birth reaches without its realm global write the thread's
/// entries only for a birth of the thread's realm: a `vm` realm's birth of a
/// family the thread has not born declares no layout into the thread's
/// entry and leaves its %Array.prototype.values% alone.
#[test]
fn another_realms_birth_writes_no_thread_entry() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            js_get_global_this();
            let id = crate::object::BuiltinConstructorIdentity::Map;
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(id),
                0,
                "Map is unborn"
            );
            assert!(
                crate::array::realm_array_values_unbuilt(),
                "Array is unborn"
            );
            let other = crate::object::js_object_alloc(0, 0) as usize;
            {
                let _vm = crate::array::RealmBirthScope::enter(false);
                assert!(
                    !crate::array::note_realm_instance_layout(id, other, 7),
                    "a vm realm's birth declared a layout into the thread's entry"
                );
                crate::array::note_realm_array_values(other);
                // A birth of the thread's realm nested in it writes again.
                let _thread = crate::array::RealmBirthScope::enter(true);
                assert!(crate::array::note_realm_instance_layout(
                    crate::object::BuiltinConstructorIdentity::Set,
                    other,
                    9
                ));
            }
            assert_eq!(crate::array::realm_instance_layout(id), 0);
            assert!(
                crate::array::realm_array_values_unbuilt(),
                "a vm realm's Array birth named its values function in the thread's cell"
            );
            assert_eq!(
                crate::array::realm_instance_layout(crate::object::BuiltinConstructorIdentity::Set),
                9
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

fn member(target: f64, key: &str) -> f64 {
    js_object_get_field_by_name_f64(
        crate::value::js_nanbox_get_pointer(target) as *const ObjectHeader,
        crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32),
    )
}

/// A descriptor's attributes as text: `writable`, `enumerable`,
/// `configurable` and the kind of `get` / `set` (with the getter's name).
fn descriptor_text(target: f64, key: f64) -> String {
    let desc = crate::object::js_object_get_own_property_descriptor(target, key);
    assert!(
        JSValue::from_bits(desc.to_bits()).is_pointer(),
        "the key is an own property"
    );
    let flag = |name: &str| {
        let value = member(desc, name);
        if value.to_bits() == crate::value::TAG_TRUE {
            "1"
        } else if value.to_bits() == crate::value::TAG_FALSE {
            "0"
        } else {
            "-"
        }
    };
    let accessor = |name: &str| {
        let value = member(desc, name);
        if JSValue::from_bits(value.to_bits()).is_pointer() {
            let fn_name = member(value, "name");
            format!(
                "fn:{}",
                super::super::property_ops::set::key_to_rust_string(fn_name).unwrap_or_default()
            )
        } else {
            "-".to_string()
        }
    };
    format!(
        "w{} e{} c{} get={} set={}",
        flag("writable"),
        flag("enumerable"),
        flag("configurable"),
        accessor("get"),
        accessor("set")
    )
}

fn key_value(key: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        key.as_ptr(),
        key.len() as u32,
    ) as i64)
}

fn species_key() -> f64 {
    crate::value::js_nanbox_pointer(crate::symbol::well_known_symbol("species") as i64)
}

/// A builtin constructor is born with the species getter `species_of` knows,
/// the first time (no layout is remembered) and again; another accessor in the
/// same slot is not it.
#[test]
fn species_of_a_builtin_constructor_is_told_from_a_replaced_one() {
    use crate::object::shaped_symbols::Species;
    let _lock = crate::gc::global_side_table_test_lock();
    let answers = std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| unsafe {
            js_get_global_this();
            let ctor = js_get_global_this_builtin_value(b"Promise".as_ptr(), 7);
            crate::array::intrinsic_prototype_addr(
                crate::object::BuiltinConstructorIdentity::Promise,
            );
            let addr = crate::value::js_nanbox_get_pointer(ctor) as usize;
            let symbol = crate::symbol::well_known_symbol("species") as usize;
            let ask = || crate::closure::props::fn_species(addr);
            let born = [ask(), ask()];
            let (get, _) = crate::object::shaped_symbols::accessor(addr, symbol).unwrap();
            crate::object::shaped_symbols::define_accessor(addr, symbol, 0, get);
            let replaced = ask();
            crate::object::shaped_symbols::define_accessor(addr, symbol, get, 0);
            (born, replaced, ask())
        })
        .unwrap()
        .join()
        .unwrap();
    let intrinsic = Species::Intrinsic;
    assert!(answers == ([intrinsic; 2], Species::Other, intrinsic));
}

/// GC review fixture 4: the descriptors of a family born again after an
/// unwound birth are a clean birth's: `prototype` is {writable: false,
/// enumerable: false, configurable: false} and names the born prototype;
/// `Map[Symbol.species]` is the same accessor (a getter named
/// `get [Symbol.species]`, no setter, configurable, not enumerable).
#[test]
fn a_family_born_after_an_unwind_has_a_clean_births_descriptors() {
    let _lock = crate::gc::global_side_table_test_lock();
    let descriptors = || {
        let ctor = js_get_global_this_builtin_value(b"Map".as_ptr(), 3);
        (
            descriptor_text(ctor, key_value("prototype")),
            descriptor_text(ctor, species_key()),
        )
    };
    let clean = std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            js_get_global_this();
            descriptors()
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(clean.0, "w0 e0 c0 get=- set=-");
    assert_eq!(clean.1, "w- e0 c1 get=fn:get [Symbol.species] set=-");
    let reborn = std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            js_get_global_this();
            let id = crate::object::BuiltinConstructorIdentity::Map;
            UNWIND_IN_BIRTH_FOR_TEST.with(|c| c.set(id as u8));
            let unwound =
                crate::exception::catch_js_throw(|| crate::array::intrinsic_prototype_addr(id));
            assert_eq!(unwound, Err(1.5));
            let proto = crate::array::intrinsic_prototype_addr(id);
            let ctor = js_get_global_this_builtin_value(b"Map".as_ptr(), 3);
            assert_eq!(
                crate::value::js_nanbox_get_pointer(member(ctor, "prototype")) as usize,
                proto
            );
            descriptors()
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(reborn, clean, "descriptors after the re-birth");
}

/// GC review fixture 1: a pointer-valued throw out of a birth survives the
/// collection the closing window owes. The birth throws a young object;
/// a forced-evacuation minor (from-space poisoned, evacuation verified)
/// runs after the window closes and before the value is thrown on. The
/// caught value is the moved object, and its field reads back.
#[test]
fn a_birth_throwing_a_young_object_keeps_it_across_a_moving_minor() {
    // `CopyingNurseryTestGuard` takes the crate-wide test lock itself.
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let _copying = crate::gc::CopyingNurseryTestGuard::new(0);
            let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let _evacuate = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
            let _verify = crate::gc::knob_overrides::VerifyEvacuationTestGuard::on();
            let _poison = crate::arena::ProtectionModeGuard::set(
                crate::arena::FromSpaceProtection::PoisonOnly,
            );
            // The verifiers run only in the diagnostic collector body, which a
            // program installs when compiled with PERRY_GC_VERIFY_EVACUATION
            // or PERRY_GC_DIAG; a unit test installs it here.
            crate::gc::diagnostic_hooks::install_collector();
            // The roots a linked program registers at start-up, which the
            // copying-nursery guard's scoped registry starts without.
            crate::gc::register_runtime_handle_root_scanner_for_tests();
            crate::gc::gc_register_mutable_root_scanner(
                crate::object::shapes::scan_shape_table_rekey_mut,
            );
            crate::gc::gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
            js_get_global_this();
            let id = crate::object::BuiltinConstructorIdentity::Map;
            assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(id), 0);
            let verified = crate::gc::evacuation_verify_cycles_for_test();
            UNWIND_IN_BIRTH_FOR_TEST.with(|c| c.set(id as u8));
            UNWIND_THROWS_OBJECT_FOR_TEST.with(|c| c.set(true));
            let caught =
                crate::exception::catch_js_throw(|| crate::array::intrinsic_prototype_addr(id))
                    .expect_err("the birth threw");
            let thrown = UNWIND_THROWN_BITS_FOR_TEST.with(|c| c.get());
            assert!(JSValue::from_bits(caught.to_bits()).is_pointer());
            assert_ne!(
                caught.to_bits(),
                thrown,
                "the minor between the throw and the rethrow moved the thrown object"
            );
            assert_eq!(
                member(caught, "tag"),
                42.0,
                "the caught value is the live object"
            );
            assert!(
                crate::gc::evacuation_verify_cycles_for_test() > verified,
                "the evacuation verifier ran on that minor"
            );
            assert!(!crate::gc::gc_is_suppressed());
            let proto = crate::array::intrinsic_prototype_addr(id);
            assert_ne!(proto, 0, "the next ask births the family");
        })
        .unwrap()
        .join()
        .unwrap();
}

/// GC review fixture 2: Array's birth throws at its last step before
/// publication, after it named its prototype's holder in the identity word
/// of `INTRINSIC_SERIAL_ARRAY_PROTOTYPE`. The birth that follows names its
/// own holder there, and %Array.prototype.values% is the re-born one's.
#[test]
fn a_late_unwound_array_birth_names_the_reborn_holder() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            js_get_global_this();
            let id = crate::object::BuiltinConstructorIdentity::Array;
            let serial = crate::closure::shape::INTRINSIC_SERIAL_ARRAY_PROTOTYPE;
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(id),
                0,
                "Array is unborn"
            );
            assert_eq!(crate::object::shapes::identity_prototype_word(serial), 0);
            UNWIND_IN_BIRTH_FOR_TEST.with(|c| c.set(id as u8));
            UNWIND_LATE_FOR_TEST.with(|c| c.set(true));
            let unwound =
                crate::exception::catch_js_throw(|| crate::array::intrinsic_prototype_addr(id));
            assert_eq!(unwound, Err(1.5), "the birth threw late");
            assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(id), 0);
            assert!(crate::array::realm_array_values_unbuilt());
            assert!(!crate::gc::gc_is_suppressed());
            let proto = crate::array::intrinsic_prototype_addr(id);
            assert_ne!(proto, 0, "the next ask births Array");
            // SAFETY: the born %Array.prototype%.
            let holder = unsafe {
                crate::array::array_property_bag(proto as *const crate::array::ArrayHeader)
            };
            assert!(!holder.is_null());
            assert_eq!(
                crate::object::shapes::identity_prototype_word(serial),
                crate::value::js_nanbox_pointer(holder as i64).to_bits(),
                "the identity word names the re-born holder"
            );
            let values = member(crate::value::js_nanbox_pointer(proto as i64), "values");
            assert_eq!(
                crate::array::realm_array_values_addr(),
                crate::value::js_nanbox_get_pointer(values) as usize,
                "%Array.prototype.values% is the re-born one"
            );
            assert_eq!(
                crate::array::realm_instance_layout(id),
                0,
                "Array declares no instance layout"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// GC review fixture 2b: an EventTarget birth that throws late (its
/// instance layout declared) leaves the entry's layout to the re-birth,
/// whose layout names the re-born prototype.
#[test]
fn a_late_unwound_event_target_birth_declares_the_reborn_layout() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            js_get_global_this();
            let id = GLOBAL_THIS_BUILTIN_CONSTRUCTORS
                .iter()
                .filter(|d| {
                    d.lazy
                        && matches!(
                            d.name,
                            "AbortController" | "AbortSignal" | "Event" | "CustomEvent"
                        )
                })
                .map(|d| d.identity)
                .find(|&id| crate::array::intrinsic_prototype_addr_if_bound(id) == 0)
                .expect("an unborn family that declares its instance layout");
            UNWIND_IN_BIRTH_FOR_TEST.with(|c| c.set(id as u8));
            UNWIND_LATE_FOR_TEST.with(|c| c.set(true));
            let unwound =
                crate::exception::catch_js_throw(|| crate::array::intrinsic_prototype_addr(id));
            assert_eq!(unwound, Err(1.5));
            assert_eq!(crate::array::realm_instance_layout(id), 0);
            let proto = crate::array::intrinsic_prototype_addr(id);
            assert_ne!(proto, 0);
            let layout = crate::array::realm_instance_layout(id);
            assert_ne!(layout, 0, "the re-birth declares its layout");
            {
                assert_eq!(
                    crate::object::shapes::shape_prototype_word(crate::codegen_abi::LayoutWord(
                        layout
                    )),
                    crate::value::js_nanbox_pointer(proto as i64).to_bits(),
                    "the declared layout names the re-born prototype"
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

/// GC review fixture 3: the inner `Error` birth of a `TypeError` birth
/// throws. Both births unwind, the window is closed, and the next ask
/// births both, linked.
#[test]
fn a_throw_in_the_inner_error_birth_unwinds_both_births() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            // The core realm: phase B's DOMException would birth Error.
            fetch_globals::core_realm_for_test();
            let error = crate::object::BuiltinConstructorIdentity::Error;
            let type_error = crate::object::BuiltinConstructorIdentity::TypeError;
            assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(error), 0);
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(type_error),
                0
            );
            UNWIND_IN_BIRTH_FOR_TEST.with(|c| c.set(error as u8));
            let unwound = crate::exception::catch_js_throw(|| {
                crate::array::intrinsic_prototype_addr(type_error)
            });
            assert_eq!(unwound, Err(1.5));
            assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(error), 0);
            assert_eq!(
                crate::array::intrinsic_prototype_addr_if_bound(type_error),
                0
            );
            assert!(!crate::gc::gc_is_suppressed(), "both windows closed");
            assert!(!crate::object::own_override::in_builtin_definition());
            assert!(crate::array::birth_writes_thread_entries());
            let proto = crate::array::intrinsic_prototype_addr(type_error);
            assert_ne!(proto, 0, "TypeError is born again");
            let error_proto = crate::array::intrinsic_prototype_addr_if_bound(error);
            assert_ne!(error_proto, 0, "and Error with it");
            let parent = crate::object::js_object_get_prototype_of(
                crate::value::js_nanbox_pointer(proto as i64),
            );
            assert_eq!(
                crate::value::js_nanbox_get_pointer(parent) as usize,
                error_proto,
                "TypeError.prototype inherits from the born Error.prototype"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

/// GC review fixture 5: a throw out of a `vm` realm's eager population
/// leaves no guard open: GC is not suppressed, the builtin-definition flag
/// is clear and the thread's births write the thread's entries again.
#[test]
fn a_throw_out_of_a_vm_population_closes_its_guards() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            js_get_global_this();
            let scope = crate::gc::RuntimeHandleScope::new();
            let vm_global = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            UNWIND_IN_BIRTH_FOR_TEST
                .with(|c| c.set(crate::object::BuiltinConstructorIdentity::Map as u8));
            let unwound = crate::exception::catch_js_throw(|| {
                vm_global.with_mut_ptr::<ObjectHeader, _>(|global| {
                    crate::object::populate_global_this_builtins(global)
                })
            });
            assert_eq!(unwound, Err(1.5), "the population threw");
            assert!(
                !crate::gc::gc_is_suppressed(),
                "the population's window closed"
            );
            assert!(
                !crate::object::own_override::in_builtin_definition(),
                "the builtin-definition flag is clear"
            );
            assert!(
                crate::array::birth_writes_thread_entries(),
                "the foreign-realm birth flag is clear"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

// ---------------------------------------------------------------------------
// LAZY2 step 2: the phase-B families are born at first observation too.
// ---------------------------------------------------------------------------

/// The families step 2 made lazy (they were born eagerly in phase B).
const STEP2_FAMILIES: [&str; 24] = [
    "Date",
    "WeakMap",
    "WeakSet",
    "WeakRef",
    "FinalizationRegistry",
    "Uint8Array",
    "Int8Array",
    "Uint16Array",
    "Int16Array",
    "Uint32Array",
    "Int32Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "Uint8ClampedArray",
    "BigInt64Array",
    "BigUint64Array",
    "ArrayBuffer",
    "SharedArrayBuffer",
    "DataView",
    "AbortController",
    "AbortSignal",
    "Event",
    "DOMException",
];

fn identity_of(name: &str) -> crate::object::BuiltinConstructorIdentity {
    crate::object::BuiltinConstructorIdentity::for_name(name).unwrap()
}

/// Phase A binds every family (phase B keeps only the namespaces and
/// `Buffer`); a step-2 family's constructor is bound unborn, and `Proxy`
/// (no prototype) is born there.
#[test]
fn phase_a_binds_every_family_unborn() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            fetch_globals::core_realm_for_test();
            let phase_b: Vec<_> = GLOBAL_THIS_BUILTIN_CONSTRUCTORS
                .iter()
                .filter(|declaration| declaration.phase_b)
                .map(|declaration| declaration.name)
                .collect();
            assert_eq!(phase_b, ["Buffer"], "only Buffer is a phase-B family");
            for name in STEP2_FAMILIES.iter().chain(&[
                "CustomEvent",
                "MessageEvent",
                "CloseEvent",
                "ErrorEvent",
            ]) {
                let identity = identity_of(name);
                assert!(identity.declaration().lazy, "{name} is lazy");
                assert_ne!(
                    crate::array::intrinsic_constructor_addr_if_bound(identity),
                    0,
                    "{name}: phase A binds its constructor"
                );
                assert_eq!(
                    crate::array::intrinsic_prototype_addr_if_bound(identity),
                    0,
                    "{name}: phase A births nothing"
                );
            }
            assert_eq!(
                crate::object::TYPED_ARRAY_INTRINSIC_PTR.load(Ordering::Acquire),
                0,
                "%TypedArray% waits for the first typed-array birth"
            );
            let proxy = identity_of("Proxy");
            assert!(
                !proxy.declaration().lazy,
                "Proxy (no prototype) is born at setup"
            );
            assert_ne!(crate::array::intrinsic_constructor_addr_if_bound(proxy), 0);
            // Reading a step-2 family's prototype births it and nothing of
            // phase B: the realm stays core-only.
            let proto = builtin_prototype_value("WeakMap");
            assert!(JSValue::from_bits(proto.to_bits()).is_pointer());
            assert!(
                !fetch_globals::realm_is_complete(),
                "a family birth runs no phase B"
            );
            fetch_globals::end_two_phase_for_test();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// The first typed-array birth builds `%TypedArray%` and links its kind to
/// it, in either order with `Array`: `%TypedArray%.prototype.toString` is
/// `%Array.prototype.toString%` whichever family is born first.
#[test]
fn first_typed_array_birth_builds_the_typed_array_intrinsic() {
    let _lock = crate::gc::global_side_table_test_lock();
    for array_first in [false, true] {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(move || {
                // Phase A only: a complete realm mints Buffer, whose birth births Uint8Array.
                fetch_globals::core_realm_for_test();
                assert_eq!(crate::object::TYPED_ARRAY_INTRINSIC_PTR.load(Ordering::Acquire), 0);
                if array_first {
                    builtin_prototype_value("Array");
                }
                let kind = builtin_prototype_value("Uint32Array");
                let (ta_ctor, ta_proto) = super::typed_array::ensure_typed_array_intrinsic();
                let kind_proto = crate::value::js_nanbox_get_pointer(kind) as usize;
                assert_eq!(
                    crate::object::prototype_chain::object_static_prototype(kind_proto),
                    Some(crate::value::js_nanbox_pointer(ta_proto as i64).to_bits()),
                    "Uint32Array.prototype inherits from %TypedArray%.prototype (array first: {array_first})"
                );
                let ctor = js_get_global_this_builtin_value(b"Uint32Array".as_ptr(), 11);
                let parent = super::super::js_object_get_prototype_of(ctor);
                assert_eq!(
                    crate::value::js_nanbox_get_pointer(parent) as usize,
                    ta_ctor as usize,
                    "Object.getPrototypeOf(Uint32Array) is %TypedArray%"
                );
                let array_to_string = member(builtin_prototype_value("Array"), "toString");
                let ta_to_string =
                    member(crate::value::js_nanbox_pointer(ta_proto as i64), "toString");
                assert_eq!(
                    ta_to_string.to_bits(),
                    array_to_string.to_bits(),
                    "%TypedArray%.prototype.toString is %Array.prototype.toString% (array first: {array_first})"
                );
                // Buffer's parent reads Uint8Array's birth through the
                // agent's capture, which births it on demand.
                let uint8 = super::typed_array::typed_array_uint8_intrinsic_prototype_value();
                assert_eq!(uint8.to_bits(), builtin_prototype_value("Uint8Array").to_bits());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

/// `Date` is a constructor and a namespace: its declared statics answer
/// presence unborn; a static's value births the family and publishes its
/// namespace holder, sealed with it.
#[test]
fn date_statics_answer_presence_unborn_and_birth_on_read() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        js_get_global_this();
        let date = identity_of("Date");
        let ctor = js_get_global_this_builtin_value(b"Date".as_ptr(), 4);
        let ctor_ptr = crate::value::js_nanbox_get_pointer(ctor) as usize;
        assert!(identity_of("Date").declaration().statics.contains(&"now"));
        // SAFETY: the realm's live Date constructor.
        assert!(unsafe { is_unborn_lazy_constructor(ctor_ptr) });
        assert!(
            crate::closure::closure_has_own_dynamic_prop(ctor_ptr, "now"),
            "'now' in Date answers without a birth"
        );
        assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(date), 0);
        let family = crate::codegen_abi::builtin_namespace_family("Date").unwrap();
        let stand_in = crate::agent_ptrs::intrinsic_proto(family) as usize;
        let now = member(ctor, "now");
        assert!(
            JSValue::from_bits(now.to_bits()).is_pointer(),
            "Date.now is a function"
        );
        assert_ne!(
            crate::array::intrinsic_prototype_addr_if_bound(date),
            0,
            "reading Date.now births Date"
        );
        let holder = crate::agent_ptrs::intrinsic_proto(family) as usize;
        assert_ne!(
            holder, stand_in,
            "the birth publishes Date's namespace holder"
        );
        // SAFETY: the born Date constructor.
        assert_eq!(holder, unsafe { crate::closure::props::bag_of(ctor_ptr) }
            as usize);
    })
    .join()
    .unwrap();
}

/// The interface children of a step-2 parent birth it through the
/// materializing reader: `CustomEvent` births `Event`, `AbortSignal`
/// `EventTarget`, `DOMException` `Error`, each linked.
#[test]
fn step2_interface_children_birth_their_parent() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::spawn(|| {
        js_get_global_this();
        for (child, parent) in [
            ("CustomEvent", "Event"),
            ("AbortSignal", "EventTarget"),
            ("DOMException", "Error"),
        ] {
            let child_proto = builtin_prototype_value(child);
            let parent_proto = crate::array::intrinsic_prototype_addr_if_bound(identity_of(parent));
            assert_ne!(parent_proto, 0, "{child} births {parent}");
            assert_eq!(
                crate::object::prototype_chain::object_static_prototype(
                    crate::value::js_nanbox_get_pointer(child_proto) as usize
                ),
                Some(crate::value::js_nanbox_pointer(parent_proto as i64).to_bits()),
                "{child}.prototype inherits from {parent}.prototype"
            );
        }
    })
    .join()
    .unwrap();
}

/// A typed-array birth that unwinds (early: after `%TypedArray%` is built;
/// late: after the kind linked itself into it) is born again on the next
/// ask, linked, and the agent's `Uint8Array` capture names the re-born
/// prototype; the window closes.
#[test]
fn an_unwound_typed_array_birth_births_again_linked() {
    let _lock = crate::gc::global_side_table_test_lock();
    for late in [false, true] {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(move || {
                // Phase A only: a complete realm mints Buffer, whose birth births Uint8Array.
                fetch_globals::core_realm_for_test();
                let id = identity_of("Uint8Array");
                UNWIND_IN_BIRTH_FOR_TEST.with(|c| c.set(id as u8));
                UNWIND_LATE_FOR_TEST.with(|c| c.set(late));
                let unwound =
                    crate::exception::catch_js_throw(|| crate::array::intrinsic_prototype_addr(id));
                assert_eq!(unwound, Err(1.5), "the birth threw (late: {late})");
                assert_eq!(crate::array::intrinsic_prototype_addr_if_bound(id), 0);
                assert!(!crate::gc::gc_is_suppressed(), "the birth's window closed");
                let uint8 = super::typed_array::typed_array_uint8_intrinsic_prototype_value();
                let proto = crate::array::intrinsic_prototype_addr_if_bound(id);
                assert_ne!(proto, 0, "the capture reader births Uint8Array again");
                assert_eq!(
                    crate::value::js_nanbox_get_pointer(uint8) as usize,
                    proto,
                    "the capture names the re-born prototype (late: {late})"
                );
                let (_, ta_proto) = super::typed_array::ensure_typed_array_intrinsic();
                assert_eq!(
                    crate::object::prototype_chain::object_static_prototype(proto),
                    Some(crate::value::js_nanbox_pointer(ta_proto as i64).to_bits())
                );
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

/// R-V for the step-2 families: a `vm` realm populated before the thread's
/// typed arrays are born births its own eagerly and leaves the thread's
/// unborn; the thread's first birth then names the thread's prototype in
/// the agent's `Uint8Array` capture.
#[test]
fn vm_realm_before_thread_typed_arrays_keeps_them_unborn() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            // Phase A only: a complete realm mints Buffer, whose birth births Uint8Array.
            fetch_globals::core_realm_for_test();
            let scope = crate::gc::RuntimeHandleScope::new();
            let vm_global = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            vm_global.with_mut_ptr::<ObjectHeader, _>(|global| {
                crate::object::populate_global_this_builtins(global)
            });
            // A vm population completes the thread's realm (its phase B):
            // the thread's Buffer is minted there, and Buffer's birth links
            // it under the thread's Uint8Array. Nothing else is born.
            let thread_completed = fetch_globals::realm_is_complete();
            for name in STEP2_FAMILIES {
                if name == "Uint8Array" && thread_completed {
                    continue;
                }
                assert_eq!(
                    crate::array::intrinsic_prototype_addr_if_bound(identity_of(name)),
                    0,
                    "{name}: a vm population births nothing of the thread's (thread realm complete: {thread_completed})"
                );
            }
            let vm_uint8 = vm_global.with_mut_ptr::<ObjectHeader, _>(|global| {
                member(member(crate::value::js_nanbox_pointer(global as i64), "Uint8Array"), "prototype")
            });
            let uint8 = super::typed_array::typed_array_uint8_intrinsic_prototype_value();
            assert_ne!(uint8.to_bits(), vm_uint8.to_bits(), "the capture is the thread's");
            assert_eq!(uint8.to_bits(), builtin_prototype_value("Uint8Array").to_bits());
        })
        .unwrap()
        .join()
        .unwrap();
}

/// LAZYFIX1: a WeakMap / WeakSet born before its family. Its birth layout
/// names its [[Prototype]] through the CLASS identity word, which only the
/// family's birth writes; the instance's allocation births the family, so an
/// inherited `Object.prototype` member read off the first instance resolves
/// (an unwritten word read as no [[Prototype]]: `undefined`).
#[test]
fn branded_instance_births_its_family_first() {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            fetch_globals::core_realm_for_test();
            let families: [(
                crate::object::BuiltinConstructorIdentity,
                u32,
                extern "C" fn() -> *mut ObjectHeader,
            ); 2] = [
                (
                    crate::object::BuiltinConstructorIdentity::WeakMap,
                    crate::weakref::CLASS_ID_WEAKMAP,
                    crate::weakref::js_weakmap_new,
                ),
                (
                    crate::object::BuiltinConstructorIdentity::WeakSet,
                    crate::weakref::CLASS_ID_WEAKSET,
                    crate::weakref::js_weakset_new,
                ),
            ];
            for (identity, class, alloc) in families {
                let name = identity.declaration().name;
                assert_eq!(
                    crate::array::intrinsic_prototype_addr_if_bound(identity),
                    0,
                    "{name} is born at realm setup"
                );
                let proto_id = crate::object::shapes::PROTO_ID_CLASS | u64::from(class);
                assert_eq!(crate::object::shapes::identity_prototype_word(proto_id), 0);
                let scope = crate::gc::RuntimeHandleScope::new();
                let obj = scope.root_raw_mut_ptr(alloc());
                let proto = crate::array::intrinsic_prototype_addr_if_bound(identity);
                assert_ne!(proto, 0, "a {name} instance births its family");
                assert_eq!(
                    crate::object::shapes::identity_prototype_word(proto_id),
                    crate::value::js_nanbox_pointer(proto as i64).to_bits(),
                    "{name}: the birth writes the instance's identity word"
                );
                for member in [
                    "hasOwnProperty",
                    "valueOf",
                    "isPrototypeOf",
                    "propertyIsEnumerable",
                ] {
                    let key =
                        crate::string::js_string_from_bytes(member.as_ptr(), member.len() as u32);
                    let value = obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
                        crate::object::js_object_get_field_by_name_f64(obj, key)
                    });
                    assert!(
                        crate::object::property_ops::common::is_callable(value),
                        "{name} instance: inherited {member} is a function"
                    );
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
