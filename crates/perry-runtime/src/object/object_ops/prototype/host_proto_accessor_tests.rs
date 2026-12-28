//! A host realm's %Object.prototype% carries `__proto__` as the Annex B
//! accessor (ECMA-262 B.2.2.1: `{ get, set, enumerable: false, configurable:
//! true }`), as the runtime's own does: a literal born in that realm enumerates
//! only its own keys in for-in, and `literal["__proto__"]` runs the getter. A
//! program accessor defined on a host-built prototype is an accessor for
//! for-in, keyed get and `in` too.
use crate::value::{POINTER_MASK, TAG_FALSE, TAG_TRUE, TAG_UNDEFINED};

fn key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}
fn key_value(name: &str) -> f64 {
    crate::value::js_nanbox_string(key(name) as i64)
}
fn boxed(raw: *mut crate::ObjectHeader) -> u64 {
    crate::value::js_nanbox_pointer(raw as i64).to_bits()
}
/// `Reflect.get(target, name)`.
fn get(target: u64, name: &str) -> u64 {
    crate::proxy::js_reflect_get_with_explicit_receiver(
        f64::from_bits(target),
        key_value(name),
        f64::from_bits(target),
    )
    .to_bits()
}
/// `target[name]` through the named read.
fn get_by_name(target: u64, name: &str) -> u64 {
    crate::object::js_object_get_field_by_name(
        (target & POINTER_MASK) as *const crate::ObjectHeader,
        key(name),
    )
    .bits()
}
fn has(target: u64, name: &str) -> bool {
    crate::object::js_object_has_property(f64::from_bits(target), key_value(name)).to_bits()
        == TAG_TRUE
}
fn proto_of(value: u64) -> u64 {
    crate::object::js_object_get_prototype_of(f64::from_bits(value)).to_bits()
}
fn strings(array: *const crate::array::ArrayHeader) -> Vec<String> {
    let count = crate::array::js_array_length(array);
    (0..count)
        .map(|i| {
            let v = crate::array::js_array_get_f64(array, i);
            let s = crate::value::js_nanbox_get_pointer(v) as *const crate::StringHeader;
            let bytes = unsafe {
                std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize)
            };
            String::from_utf8_lossy(bytes).into_owned()
        })
        .collect()
}
/// The keys `for (k in value)` visits.
fn for_in_keys(value: u64) -> Vec<String> {
    strings(crate::object::js_for_in_keys_value(f64::from_bits(value)))
}
fn object_keys(value: u64) -> Vec<String> {
    strings(crate::object::js_object_keys(
        (value & POINTER_MASK) as *const crate::ObjectHeader,
    ))
}
/// A literal `{ foo: 1, bar: 2 }` of the entered realm.
fn literal() -> u64 {
    let raw = crate::object::js_object_alloc(0, 2);
    crate::object::js_object_set_field_by_name(raw, key("foo"), 1.0);
    crate::object::js_object_set_field_by_name(raw, key("bar"), 2.0);
    boxed(raw)
}

#[cfg(feature = "native-host-objects")]
extern "C" fn getter_42(
    _closure: *const crate::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    42.0
}
#[cfg(feature = "native-host-objects")]
extern "C" fn setter_noop(
    _closure: *const crate::ClosureHeader,
    _this: crate::closure::JsThis,
    _v: f64,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

/// `Object.defineProperty(target, name, { get, set, enumerable, configurable: true })`.
#[cfg(feature = "native-host-objects")]
fn define_accessor(target: u64, name: &str, enumerable: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_u64(target);
    let get = scope
        .root_nanbox_u64(boxed(
            crate::closure::js_closure_alloc(crate::fn_info!(getter_42, 0), 0) as *mut _,
        ));
    let set = scope
        .root_nanbox_u64(boxed(
            crate::closure::js_closure_alloc(crate::fn_info!(setter_noop, 1), 0) as *mut _,
        ));
    let bag = scope.root_nanbox_u64(boxed(crate::object::js_object_alloc(0, 4)));
    for (field, bits) in [
        ("get", get.get_nanbox_u64()),
        ("set", set.get_nanbox_u64()),
        ("enumerable", if enumerable { TAG_TRUE } else { TAG_FALSE }),
        ("configurable", TAG_TRUE),
    ] {
        crate::object::js_object_set_field_by_name(
            (bag.get_nanbox_u64() & POINTER_MASK) as *mut crate::ObjectHeader,
            key(field),
            f64::from_bits(bits),
        );
    }
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        key_value(name),
        bag.get_nanbox_f64(),
    );
}

/// Every check of `__proto__` and of the program accessors over one realm's
/// %Object.prototype% `proto` and a literal born in it; returns the failures.
/// `inherited`: the enumerable keys the realm's %Object.prototype% already has.
fn check_realm(stage: &str, proto: u64, inherited: &[&str], failures: &mut Vec<String>) {
    let own_then_inherited: Vec<String> = ["foo", "bar"]
        .iter()
        .chain(inherited)
        .map(|k| k.to_string())
        .collect();
    let scope = crate::gc::RuntimeHandleScope::new();
    let lit = scope.root_nanbox_u64(literal());
    let lit_bits = lit.get_nanbox_u64();
    let mut expect = |what: &str, ok: bool| {
        if !ok {
            failures.push(format!("{stage}: {what}"));
        }
    };
    expect(
        "literal links to the realm %Object.prototype%",
        proto_of(lit_bits) == proto,
    );
    let keys = for_in_keys(lit_bits);
    expect(
        &format!("for-in visits own keys and enumerable inherited ones, got {keys:?}"),
        keys == own_then_inherited,
    );
    expect(
        "literal[\"__proto__\"] (Reflect.get) runs the getter",
        get(lit_bits, "__proto__") == proto,
    );
    expect(
        "literal.__proto__ (named read) runs the getter",
        get_by_name(lit_bits, "__proto__") == proto,
    );
    expect("\"__proto__\" in literal", has(lit_bits, "__proto__"));
    expect("hasOwnProperty literal __proto__ is false", {
        let own = crate::object::js_object_get_own_property_descriptor(
            f64::from_bits(lit_bits),
            key_value("__proto__"),
        );
        own.to_bits() == TAG_UNDEFINED
    });
    let desc = scope.root_nanbox_f64(crate::object::js_object_get_own_property_descriptor(
        f64::from_bits(proto),
        key_value("__proto__"),
    ));
    let desc_bits = desc.get_nanbox_u64();
    expect(
        "%Object.prototype% owns __proto__",
        desc_bits != TAG_UNDEFINED,
    );
    if desc_bits != TAG_UNDEFINED {
        expect(
            "__proto__ is not enumerable",
            get(desc_bits, "enumerable") == TAG_FALSE,
        );
        expect(
            "__proto__ is configurable",
            get(desc_bits, "configurable") == TAG_TRUE,
        );
        expect(
            "__proto__ has no value field",
            get(desc_bits, "value") == TAG_UNDEFINED && !has(desc_bits, "value"),
        );
        let getter = get(desc_bits, "get");
        expect(
            "__proto__ getter is a function",
            crate::closure::is_closure_ptr((getter & POINTER_MASK) as usize),
        );
        expect("__proto__ setter is a function", {
            let setter = get(desc_bits, "set");
            crate::closure::is_closure_ptr((setter & POINTER_MASK) as usize)
        });
    }
    let proto_keys = object_keys(proto);
    expect(
        &format!("Object.keys(%Object.prototype%) is empty, got {proto_keys:?}"),
        !proto_keys.iter().any(|k| k == "__proto__"),
    );
    // `literal.__proto__ = other` runs the setter.
    let other = scope.root_nanbox_u64(boxed(crate::object::js_object_alloc(0, 0)));
    let target = scope.root_nanbox_u64(literal());
    crate::object::js_object_set_field_by_name(
        (target.get_nanbox_u64() & POINTER_MASK) as *mut crate::ObjectHeader,
        key("__proto__"),
        other.get_nanbox_f64(),
    );
    expect(
        "literal.__proto__ = other sets the prototype",
        proto_of(target.get_nanbox_u64()) == other.get_nanbox_u64(),
    );
    expect(
        "literal.__proto__ = other adds no own key",
        object_keys(target.get_nanbox_u64()) == ["foo", "bar"],
    );
}

/// Program accessors on the realm's %Object.prototype%, one hidden and one
/// enumerable, before the realm is published.
#[cfg(feature = "native-host-objects")]
fn check_program_accessors(stage: &str, proto: u64, failures: &mut Vec<String>) {
    define_accessor(proto, "hiddenAcc", false);
    define_accessor(proto, "shownAcc", true);
    let scope = crate::gc::RuntimeHandleScope::new();
    let lit = scope.root_nanbox_u64(literal());
    let lit_bits = lit.get_nanbox_u64();
    let mut expect = |what: &str, ok: bool| {
        if !ok {
            failures.push(format!("{stage}: {what}"));
        }
    };
    let keys = for_in_keys(lit_bits);
    expect(
        &format!("for-in skips the hidden accessor and visits the shown one, got {keys:?}"),
        keys == ["foo", "bar", "shownAcc"],
    );
    for name in ["hiddenAcc", "shownAcc"] {
        expect(
            &format!("literal[{name}] (Reflect.get) runs the getter"),
            get(lit_bits, name) == 42f64.to_bits(),
        );
        expect(
            &format!("literal.{name} (named read) runs the getter"),
            get_by_name(lit_bits, name) == 42f64.to_bits(),
        );
        expect(&format!("{name} in literal"), has(lit_bits, name));
    }
    let proto_keys = object_keys(proto);
    expect(
        &format!("Object.keys(%Object.prototype%) = [shownAcc], got {proto_keys:?}"),
        proto_keys == ["shownAcc"],
    );
}

/// Control: the runtime's own realm (no host).
#[test]
fn runtime_realm_literal_enumerates_own_keys_and_reads_proto_through_the_getter() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let (_, proto) = crate::object::ensure_object_intrinsics();
            let mut failures = Vec::new();
            check_realm("runtime realm", boxed(proto), &[], &mut failures);
            for f in &failures {
                eprintln!("PROTOENUM-FAIL {f}");
            }
            assert!(failures.is_empty(), "{} failures", failures.len());
        })
        .unwrap()
        .join()
        .unwrap();
}

#[cfg(feature = "native-host-objects")]
mod host {
    use super::*;
    use crate::object::host_objects::HostObjectResult;
    use crate::value::TAG_NULL;

    thread_local! {
        /// The test realm: (%Object.prototype%, %Function.prototype%, %Array.prototype%).
        static REALM: std::cell::Cell<(u64, u64, u64)> = const { std::cell::Cell::new((0, 0, 0)) };
    }

    extern "C" fn provider(_payload: u64, kind: u32) -> HostObjectResult {
        let (o, f, a) = REALM.with(|r| r.get());
        let bits = match kind {
            0 => o,
            1 => f,
            2 => a,
            _ => TAG_UNDEFINED,
        };
        HostObjectResult {
            status: 0,
            reserved: 0,
            bits,
        }
    }

    fn object(parent: u64) -> u64 {
        let raw = crate::object::js_object_alloc(0, 0);
        crate::object::prototype_chain::object_set_static_prototype(raw as usize, parent);
        boxed(raw)
    }

    fn run_child(name: &str) -> bool {
        const CHILD: &str = "PERRY_PROTOENUM_CHILD";
        if std::env::var_os(CHILD).is_some() {
            return false;
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--test-threads=1", "--nocapture"])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success(), "child test failed");
        true
    }

    /// The realm as Feather builds it (`NativeCorePrototypes::Create`): an
    /// ordinary null-proto %Object.prototype%, %Function.prototype%, an Array
    /// exotic %Array.prototype%, then %Object% through the core factory, which
    /// installs %Object.prototype%'s members. Then a literal of that realm,
    /// before and after the realm is published.
    #[test]
    fn host_realm_object_prototype_proto_is_a_hidden_accessor() {
        if run_child(
            "object::object_ops::prototype::host_proto_accessor_tests::host::host_realm_object_prototype_proto_is_a_hidden_accessor",
        ) {
            return;
        }
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| {
                use crate::object::builtin_proto::{BuiltinProto, FAMILIES};
                crate::gc::install_test_host();
                assert!(crate::object::global_this::host_core_intrinsics::perry_host_default_prototype_install_v1(provider));
                let _ = crate::object::ensure_object_intrinsics();
                crate::gc::enter_test_realm(1);
                let scope = crate::gc::RuntimeHandleScope::new();
                let object_proto = scope.root_nanbox_u64(object(TAG_NULL));
                let function_proto = scope.root_nanbox_u64(object(object_proto.get_nanbox_u64()));
                let array_raw = crate::array::js_array_alloc(0);
                crate::object::prototype_chain::object_set_static_prototype(array_raw as usize, object_proto.get_nanbox_u64());
                let array_proto = scope.root_nanbox_u64(crate::value::js_nanbox_pointer(array_raw as i64).to_bits());
                REALM.with(|r| r.set((object_proto.get_nanbox_u64(), function_proto.get_nanbox_u64(), array_proto.get_nanbox_u64())));
                let result = crate::object::global_this::host_core_intrinsics::perry_host_core_constructor_new_v1(
                    0,
                    object_proto.get_nanbox_u64(),
                    function_proto.get_nanbox_u64(),
                    array_proto.get_nanbox_u64(),
                );
                assert_eq!(result.status, 0, "%Object%");
                let _ctor = scope.root_nanbox_u64(result.bits);
                let proto = object_proto.get_nanbox_u64();
                let mut failures = Vec::new();
                check_realm("host realm under construction", proto, &[], &mut failures);
                check_program_accessors("host realm under construction", proto, &mut failures);

                let mut words = [0u64; FAMILIES];
                words[BuiltinProto::Object as usize] = proto;
                words[BuiltinProto::Array as usize] = array_proto.get_nanbox_u64();
                assert_eq!(
                    unsafe { crate::object::builtin_proto_host::perry_host_realm_publish_pristine_v1(words.as_ptr(), FAMILIES as u32) },
                    1
                );
                check_realm("host realm published", proto, &["shownAcc"], &mut failures);
                for f in &failures {
                    eprintln!("PROTOENUM-FAIL {f}");
                }
                assert!(failures.is_empty(), "{} failures", failures.len());
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
