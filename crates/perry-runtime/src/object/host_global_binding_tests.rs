//! The global environment's binding object provider (`perry_host_global_object_install_v1`):
//! identifier resolution reads and writes it, `globalThis` stays the outer value.
use super::*;
use crate::value::{js_nanbox_string, JSValue, TAG_UNDEFINED};
use std::cell::Cell;

/// The fake realm's binding object lives on this thread's ordinary global
/// under this key, so the collector keeps it (and moves it) like any value;
/// the provider re-reads it on every call.
const SLOT: &[u8] = b"__pcl2_binding_object";
thread_local! { static ENTERED: Cell<bool> = const { Cell::new(true) }; }

extern "C" fn provider() -> HostObjectResult {
    if !ENTERED.with(|e| e.get()) {
        return HostObjectResult {
            status: 1,
            reserved: 0,
            bits: TAG_UNDEFINED,
        };
    }
    let global = JSValue::from_bits(crate::object::js_get_global_this().to_bits());
    let binding = unsafe { crate::object::native_get::try_data_get_bytes(global, SLOT) }
        .expect("fake binding object installed");
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits: binding.bits(),
    }
}

extern "C" fn other_provider() -> HostObjectResult {
    HostObjectResult {
        status: 1,
        reserved: 0,
        bits: TAG_UNDEFINED,
    }
}

fn name(text: &str) -> f64 {
    js_nanbox_string(crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32) as i64)
}

fn object_ptr(value: f64) -> *mut crate::object::ObjectHeader {
    crate::value::js_nanbox_get_pointer(value) as *mut crate::object::ObjectHeader
}

fn set(object: f64, key: &str, value: f64) {
    let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::object::js_object_set_field_by_name(object_ptr(object), key, value);
}

fn get(object: f64, key: &str) -> f64 {
    crate::value::js_dyn_index_get(object, name(key))
}

fn binding() -> f64 {
    crate::object::js_get_global_binding_object()
}

fn global() -> f64 {
    crate::object::js_get_global_this()
}

/// The thrown value is a ReferenceError naming `missing`.
fn assert_reference_error(thrown: f64, missing: &str) {
    let message = get(thrown, "message");
    let text = crate::string::with_string_value_bytes(message, |b| b.to_vec()).unwrap_or_default();
    assert_eq!(text, format!("{missing} is not defined").into_bytes());
    let reference_error = get(get(global(), "ReferenceError"), "prototype");
    assert_eq!(
        crate::object::js_object_get_prototype_of(thrown).to_bits(),
        reference_error.to_bits()
    );
}

fn install_fake_realm() {
    let object = crate::object::js_object_alloc(0, 0);
    set(
        global(),
        std::str::from_utf8(SLOT).unwrap(),
        crate::value::js_nanbox_pointer(object as i64),
    );
    assert!(perry_host_global_object_install_v1(Some(provider)));
    // A realms binding object owns the realms builtins (HTML: the inner
    // Window); runtime intrinsic lookups by name (`%ReferenceError.prototype%`
    // for a thrown ReferenceError) now read it, so the fake carries the one
    // these tests throw.
    set(binding(), "ReferenceError", get(global(), "ReferenceError"));
}

#[test]
fn without_a_provider_the_binding_object_is_global_this() {
    assert_eq!(binding().to_bits(), global().to_bits());
    assert!(!perry_host_global_object_install_v1(None));
}

#[test]
fn install_is_once_per_thread_and_idempotent() {
    install_fake_realm();
    assert!(perry_host_global_object_install_v1(Some(provider)));
    assert!(!perry_host_global_object_install_v1(Some(other_provider)));
}

#[test]
fn identifier_reads_resolve_on_the_binding_object() {
    install_fake_realm();
    let b = binding();
    assert_ne!(b.to_bits(), global().to_bits());
    set(b, "pcl2Only", 7.0);
    set(global(), "pcl2Outer", 9.0);
    assert_eq!(
        crate::error::js_global_get_or_throw_unresolved(name("pcl2Only")),
        7.0
    );
    assert_eq!(crate::error::js_global_get_optional(name("pcl2Only")), 7.0);
    let bytes = b"pcl2Only";
    assert_eq!(
        crate::object::js_get_global_this_builtin_value(bytes.as_ptr(), bytes.len()),
        7.0
    );
    // A name only the outer value owns is not a global binding here.
    assert_eq!(
        crate::error::js_global_get_optional(name("pcl2Outer")).to_bits(),
        TAG_UNDEFINED
    );
    let outer = crate::exception::catch_js_throw(|| {
        crate::error::js_global_get_or_throw_unresolved(name("pcl2Outer"))
    });
    // `globalThis` itself still names the outer value.
    assert_eq!(get(global(), "pcl2Outer"), 9.0);
    assert_eq!(get(global(), "pcl2Only").to_bits(), TAG_UNDEFINED);
    assert_reference_error(
        outer.expect_err("outer-only name is unresolvable"),
        "pcl2Outer",
    );
}

#[test]
fn absent_names_throw_reference_error_on_the_binding_object() {
    install_fake_realm();
    let thrown = crate::exception::catch_js_throw(|| {
        crate::error::js_global_get_or_throw_unresolved(name("pcl2Absent"))
    })
    .expect_err("absent global must throw");
    assert_reference_error(thrown, "pcl2Absent");
    assert_eq!(
        crate::error::js_global_get_optional(name("pcl2Absent")).to_bits(),
        TAG_UNDEFINED
    );
    // A binding present with value `undefined` is resolvable.
    set(binding(), "pcl2Undef", f64::from_bits(TAG_UNDEFINED));
    assert_eq!(
        crate::error::js_global_get_or_throw_unresolved(name("pcl2Undef")).to_bits(),
        TAG_UNDEFINED
    );
}

#[test]
fn global_assignment_writes_the_binding_object() {
    install_fake_realm();
    set(binding(), "pcl2Counter", 1.0);
    assert_eq!(
        crate::error::js_global_assign_existing_or_throw(name("pcl2Counter"), 2.0),
        2.0
    );
    assert_eq!(get(binding(), "pcl2Counter"), 2.0);
    assert_eq!(get(global(), "pcl2Counter").to_bits(), TAG_UNDEFINED);
    // ++pcl2Counter (prefix) and pcl2Counter++ (postfix).
    let t = f64::from_bits(crate::value::TAG_TRUE);
    let f = f64::from_bits(crate::value::TAG_FALSE);
    assert_eq!(
        crate::error::js_global_update(name("pcl2Counter"), t, t),
        3.0
    );
    assert_eq!(
        crate::error::js_global_update(name("pcl2Counter"), t, f),
        3.0
    );
    assert_eq!(get(binding(), "pcl2Counter"), 4.0);
    assert_eq!(get(global(), "pcl2Counter").to_bits(), TAG_UNDEFINED);
    // Strict assignment to a name the binding object lacks: ReferenceError, nothing created.
    let thrown = crate::exception::catch_js_throw(|| {
        crate::error::js_global_assign_existing_or_throw(name("pcl2Missing"), 5.0)
    })
    .expect_err("strict assignment to an absent global must throw");
    assert_reference_error(thrown, "pcl2Missing");
    assert_eq!(
        crate::error::js_global_get_optional(name("pcl2Missing")).to_bits(),
        TAG_UNDEFINED
    );
}

#[test]
fn no_entered_realm_falls_back_to_global_this_exactly() {
    install_fake_realm();
    set(binding(), "pcl2Inner", 1.0);
    set(global(), "pcl2Fallback", 5.0);
    ENTERED.with(|e| e.set(false));
    assert_eq!(binding().to_bits(), global().to_bits());
    assert_eq!(
        crate::error::js_global_get_or_throw_unresolved(name("pcl2Fallback")),
        5.0
    );
    assert_eq!(
        crate::error::js_global_assign_existing_or_throw(name("pcl2Fallback"), 6.0),
        6.0
    );
    assert_eq!(get(global(), "pcl2Fallback"), 6.0);
    let thrown = crate::exception::catch_js_throw(|| {
        crate::error::js_global_get_or_throw_unresolved(name("pcl2Inner"))
    })
    .expect_err("the binding object is not consulted without a realm");
    assert_reference_error(thrown, "pcl2Inner");
    // Builtins resolve on globalThis again.
    let array = b"Array";
    let ctor = crate::object::js_get_global_this_builtin_value(array.as_ptr(), array.len());
    assert_eq!(ctor.to_bits(), get(global(), "Array").to_bits());
    ENTERED.with(|e| e.set(true));
    assert_eq!(crate::error::js_global_get_optional(name("pcl2Inner")), 1.0);
}

/// A compiled static global read site's key: the property atom and its hash.
fn site_key(text: &str) -> (u64, u64) {
    let hash = crate::object::key_bytes_hash(text.as_ptr(), text.len());
    let atom = crate::string::js_string_pool_atom(text.as_ptr(), text.len() as u32, hash, 0);
    (JSValue::string_ptr(atom).bits(), hash)
}

fn probe(text: &str) -> u64 {
    let (key, hash) = site_key(text);
    unsafe { super::js_global_binding_probe(key, hash) }.to_bits()
}

#[test]
fn a_static_read_probes_the_binding_objects_own_layout() {
    install_fake_realm();
    set(binding(), "pcl2Math", 3.0);
    set(global(), "pcl2OuterOnly", 4.0);
    assert_eq!(f64::from_bits(probe("pcl2Math")), 3.0);
    // A name only the outer value owns, and an absent name: not decided here.
    assert_eq!(probe("pcl2OuterOnly"), crate::value::TAG_HOLE);
    assert_eq!(probe("pcl2Nowhere"), crate::value::TAG_HOLE);
    // A binding present with value `undefined` is found, not absent.
    set(binding(), "pcl2Undefined", f64::from_bits(TAG_UNDEFINED));
    assert_eq!(probe("pcl2Undefined"), TAG_UNDEFINED);
}

#[test]
fn a_host_that_replaces_a_global_is_read_after_each_replacement() {
    install_fake_realm();
    let first = crate::object::js_object_alloc(0, 0);
    let second = crate::object::js_object_alloc(0, 0);
    let first = crate::value::js_nanbox_pointer(first as i64);
    let second = crate::value::js_nanbox_pointer(second as i64);
    set(binding(), "console", first);
    assert_eq!(probe("console"), first.to_bits());
    set(binding(), "console", second);
    assert_eq!(probe("console"), second.to_bits());
    // Another key added after the read changes the layout; the read still holds.
    set(binding(), "pcl2Later", 1.0);
    assert_eq!(probe("console"), second.to_bits());
}

#[test]
fn an_accessor_with_a_getter_is_left_to_the_outer_read() {
    extern "C" fn getter(
        _c: *const crate::closure::ClosureHeader,
        _this: crate::closure::JsThis,
    ) -> f64 {
        11.0
    }
    install_fake_realm();
    let closure = crate::closure::js_closure_alloc(crate::fn_info!(getter, 0), 0);
    crate::object::js_object_define_getter(
        binding(),
        name("pcl2Document"),
        crate::value::js_nanbox_pointer(closure as i64),
    );
    assert_eq!(probe("pcl2Document"), crate::value::TAG_HOLE);
}

#[test]
fn without_an_entered_realm_the_probe_decides_nothing() {
    install_fake_realm();
    set(binding(), "pcl2Entered", 2.0);
    ENTERED.with(|e| e.set(false));
    assert_eq!(probe("pcl2Entered"), crate::value::TAG_HOLE);
    ENTERED.with(|e| e.set(true));
    assert_eq!(f64::from_bits(probe("pcl2Entered")), 2.0);
}
