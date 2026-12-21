use super::*;
use crate::native_class_ids as ids;
use crate::object::property_ops::{
    call_with_this_and_args, is_constructor_function, key_to_rust_string,
};

const NEW_ERROR: &str = "Statements can only be constructed by the db.prepare() method";

extern "C" fn read(_: *const ClosureHeader, this: JsThis) -> f64 {
    require_brand(this, &FAMILY);
    17.0
}

fn function(name: &str) -> f64 {
    ordinary_function(
        name,
        crate::fn_info!(read, 0; with_declared(0), with_flags(closure::FN_STRICT)),
        0,
    )
}

static FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: ids::BS3_STATEMENT,
    name: "Statement",
    constructor_export: None,
    constructor_length: 0,
    links_owner: false,
    install_prototype: |p| p.data("get", function("get"), true, true, true),
};

fn key(s: &str) -> f64 {
    js_nanbox_string(crate::string::js_string_from_str(s) as i64)
}

fn get(obj: f64, name: &str) -> f64 {
    unsafe { object::js_object_get_property_key(obj, key(name)) }
}

fn descriptor(obj: f64, name: &str) -> f64 {
    object::js_object_get_own_property_descriptor(obj, key(name))
}

fn text(value: f64) -> String {
    key_to_rust_string(value).unwrap()
}

fn keys(obj: f64) -> Vec<String> {
    let names = object::js_object_get_own_property_names(obj);
    let array = crate::value::js_nanbox_get_pointer(names) as *const crate::ArrayHeader;
    (0..crate::array::js_array_length(array))
        .map(|i| text(f64::from_bits(crate::array::js_array_get(array, i).bits())))
        .collect()
}

fn expect_type_error(f: impl FnOnce() -> f64, message: &str) {
    let error = crate::exception::catch_js_throw(f).unwrap_err();
    assert_eq!(text(get(error, "name")), "TypeError");
    assert_eq!(text(get(error, "message")), message);
}

fn construct(f: f64) -> f64 {
    unsafe { object::js_new_function_construct(f, std::ptr::null(), 0) }
}

#[test]
fn private_families_have_disjoint_brands_and_prototype_slots() {
    let mut slots = std::collections::HashSet::new();
    for id in [
        ids::BS3_DATABASE,
        ids::BS3_CORE,
        ids::BS3_STATEMENT,
        ids::BS3_STATEMENT_ITERATOR,
        ids::SQLITE_DATABASE_SYNC,
        ids::SQLITE_STATEMENT_SYNC,
        ids::SQLITE_STATEMENT_ITERATOR,
        ids::ASYNC_RESOURCE_LEGACY,
        ids::ASYNC_LOCAL_STORAGE_LEGACY,
    ] {
        assert!(ids::is_native_payload_class_id(id));
        assert!(ids::is_native_backed_class_id(id));
        assert!(slots.insert(slot_index(id)));
    }
}

#[test]
fn private_constructor_distinguishes_call_from_construct() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let proto = private_prototype(&FAMILY, NEW_ERROR);
    let ctor = get(proto, "constructor");
    assert_eq!(text(get(ctor, "name")), "Statement");
    assert_eq!(get(ctor, "length"), 0.0);
    assert_eq!(get(ctor, "prototype").to_bits(), proto.to_bits());
    assert_eq!(text(get(descriptor(ctor, "prototype"), "writable")), "true");
    assert_eq!(keys(proto), ["get", "constructor"]);
    expect_type_error(
        || call_with_this_and_args(ctor, undefined(), &[]),
        "Class constructors cannot be invoked without 'new'",
    );
    expect_type_error(|| construct(ctor), NEW_ERROR);
    closure::closure_set_dynamic_prop(
        crate::value::js_nanbox_get_pointer(ctor) as usize,
        "prototype",
        3.0,
    );
    assert_eq!(get(ctor, "prototype"), 3.0);
    assert_eq!(prototype(&FAMILY).to_bits(), proto.to_bits());
}

#[test]
fn zero_length_method_is_constructable_and_checks_the_payload() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let proto = private_prototype(&FAMILY, NEW_ERROR);
    let method = get(proto, "get");
    assert_eq!(get(method, "length"), 0.0);
    assert_eq!(text(get(method, "name")), "get");
    assert!(is_constructor_function(method));
    assert_eq!(
        text(get(descriptor(method, "prototype"), "writable")),
        "true"
    );
    let real = alloc_with_descriptors(&FAMILY, (), 0, &[]);
    assert_eq!(call_with_this_and_args(method, real, &[]), 17.0);
    let forged = js_nanbox_pointer(object::js_object_alloc(0, 0) as i64);
    object::js_object_set_prototype_of(forged, proto);
    for receiver in [undefined(), forged] {
        expect_type_error(
            || call_with_this_and_args(method, receiver, &[]),
            "Illegal invocation",
        );
    }
    expect_type_error(|| construct(method), "Illegal invocation");
}

#[test]
fn ordinary_getters_are_configurable_in_declaration_order() {
    let _no_move = crate::gc::GcSuppressScope::new();
    private_prototype(&FAMILY, NEW_ERROR);
    let scope = RuntimeHandleScope::new();
    let properties =
        ["name", "open", "inTransaction", "readonly", "memory"].map(|name| BirthProperty::Getter {
            name,
            get: scope.root_nanbox_f64(function(name)),
            enumerable: false,
            configurable: true,
        });
    let obj = alloc_with_descriptors(&FAMILY, (), 0, &properties);
    assert_eq!(
        keys(obj),
        ["name", "open", "inTransaction", "readonly", "memory"]
    );
    for property in properties {
        let BirthProperty::Getter {
            name, get: getter, ..
        } = property
        else {
            unreachable!()
        };
        let desc = descriptor(obj, name);
        assert_eq!(text(get(desc, "configurable")), "true");
        assert_eq!(text(get(desc, "enumerable")), "false");
        assert_eq!(get(desc, "set").to_bits(), undefined().to_bits());
        assert_eq!(get(desc, "get").to_bits(), getter.get_nanbox_u64());
        assert!(is_constructor_function(getter.get_nanbox_f64()));
        assert_eq!(get(obj, name), 17.0);
    }
}

#[test]
fn frozen_slots_precede_a_fresh_getter_on_every_birth() {
    let _no_move = crate::gc::GcSuppressScope::new();
    private_prototype(&FAMILY, NEW_ERROR);
    let make = |data| {
        let scope = RuntimeHandleScope::new();
        alloc_with_descriptors(
            &FAMILY,
            (),
            0,
            &[
                BirthProperty::Frozen("reader", scope.root_nanbox_f64(data)),
                BirthProperty::Frozen("database", scope.root_nanbox_f64(key("db"))),
                BirthProperty::Getter {
                    name: "busy",
                    get: scope.root_nanbox_f64(function("")),
                    enumerable: true,
                    configurable: false,
                },
            ],
        )
    };
    let first = make(1.0);
    let second = make(2.0);
    for (obj, data) in [(first, 1.0), (second, 2.0)] {
        assert_eq!(keys(obj), ["reader", "database", "busy"]);
        let desc = descriptor(obj, "reader");
        assert_eq!(get(desc, "value"), data);
        assert_eq!(text(get(desc, "writable")), "false");
        assert_eq!(text(get(desc, "enumerable")), "true");
        assert_eq!(text(get(desc, "configurable")), "false");
        assert_eq!(text(get(obj, "database")), "db");
        assert_eq!(get(obj, "busy"), 17.0);
    }
    assert_ne!(
        get(descriptor(first, "busy"), "get").to_bits(),
        get(descriptor(second, "busy"), "get").to_bits()
    );
}
