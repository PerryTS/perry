//! Arrays born on a native host heap: an Array born while the thread's one
//! published realm has bound the thread realm's `%Array.prototype%` row has
//! that row as its default `[[Prototype]]`, so it is born on the default chain
//! (no `GC_ARRAY_CUSTOM_PROTO`) and takes the same fast paths as an array off
//! host. Before publication, after withdrawal and when the realm published no
//! Array exotic, a birth keeps the bit and resolves through its creation realm.
//!
//! Every test runs in its own child process on a fresh thread with the test
//! host heap: publication, the prototype-index facts and the realm cells are
//! per thread or per process and must start unset.
use super::iterator_method::{array_iterator_method, IteratorMethod};
use super::*;
use crate::object::builtin_proto::{BuiltinProto, FAMILIES};
use crate::object::global_this::host_core_intrinsics as hci;
use crate::object::host_objects::HostObjectResult;
use crate::value::{POINTER_MASK, TAG_NULL, TAG_UNDEFINED};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy)]
struct Realm {
    object_proto: u64,
    function_proto: u64,
    array_proto: u64,
    array_iterator_proto: u64,
}

crate::perry_thread_local! {
    static REALMS: RefCell<Vec<Realm>> = const { RefCell::new(Vec::new()) };
}

/// Calls into the test host's creation-realm provider.
static PROVIDER_CALLS: AtomicUsize = AtomicUsize::new(0);

fn provider_calls() -> usize {
    PROVIDER_CALLS.load(Ordering::SeqCst)
}

extern "C" fn provider(payload: u64, kind: u32) -> HostObjectResult {
    PROVIDER_CALLS.fetch_add(1, Ordering::SeqCst);
    let realm = crate::gc::test_creation_realm(payload as usize) as usize;
    let bits = REALMS.with(|realms| {
        match (
            realm
                .checked_sub(1)
                .and_then(|i| realms.borrow().get(i).copied()),
            kind,
        ) {
            (Some(r), 0) => r.object_proto,
            (Some(r), 1) => r.function_proto,
            (Some(r), 2) => r.array_proto,
            (Some(r), 10) => r.array_iterator_proto,
            _ => TAG_UNDEFINED,
        }
    });
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits,
    }
}

fn boxed<T>(raw: *mut T) -> u64 {
    crate::value::js_nanbox_pointer(raw as i64).to_bits()
}
fn raw(value: u64) -> *mut ArrayHeader {
    (value & POINTER_MASK) as *mut ArrayHeader
}
fn ordinary(parent: u64) -> u64 {
    let obj = crate::object::js_object_alloc(0, 0);
    crate::object::prototype_chain::object_set_static_prototype(obj as usize, parent);
    boxed(obj)
}

/// Build test realm `index` (1-based) as a host does: its %Object.prototype%,
/// %Function.prototype% and %Array.prototype% (an Array exotic), then %Object%
/// and %Array% through the core factory, which populates the Array methods
/// (`@@iterator` included) on %Array.prototype%, and %ArrayIteratorPrototype%
/// through the iterator initializer.
fn build_realm(index: u32, scope: &crate::gc::RuntimeHandleScope) -> Realm {
    crate::gc::enter_test_realm(index);
    let object_proto = scope.root_nanbox_u64(ordinary(TAG_NULL));
    let function_proto = scope.root_nanbox_u64(ordinary(object_proto.get_nanbox_u64()));
    let array_raw = js_array_alloc(0);
    crate::object::prototype_chain::object_set_static_prototype(
        array_raw as usize,
        object_proto.get_nanbox_u64(),
    );
    let array_proto = scope.root_nanbox_u64(boxed(array_raw));
    let iterator_proto = scope.root_nanbox_u64(ordinary(object_proto.get_nanbox_u64()));
    let array_iterator_proto = scope.root_nanbox_u64(ordinary(iterator_proto.get_nanbox_u64()));
    for (family, proto, parent) in [
        (0, &iterator_proto, &object_proto),
        (1, &array_iterator_proto, &iterator_proto),
    ] {
        let made = crate::object::global_this::host_collection_intrinsics::perry_host_collection_iterator_initialize_v1(
            family,
            proto.get_nanbox_u64(),
            parent.get_nanbox_u64(),
            function_proto.get_nanbox_u64(),
        );
        assert_eq!(made.status, 0, "realm {index} iterator prototype {family}");
    }
    let realm = Realm {
        object_proto: object_proto.get_nanbox_u64(),
        function_proto: function_proto.get_nanbox_u64(),
        array_proto: array_proto.get_nanbox_u64(),
        array_iterator_proto: array_iterator_proto.get_nanbox_u64(),
    };
    REALMS.with(|realms| realms.borrow_mut().push(realm));
    for kind in [0, 1] {
        let made = hci::perry_host_core_constructor_new_v1(
            kind,
            realm.object_proto,
            realm.function_proto,
            realm.array_proto,
        );
        assert_eq!(made.status, 0, "realm {index} core constructor {kind}");
        let _ = scope.root_nanbox_u64(made.bits);
    }
    realm
}

/// Publish `realm`; `with_array` false is a realm whose publication carries
/// no %Array.prototype% word (Feather's worker realms today).
fn publish(realm: Realm, with_array: bool) {
    let mut words = [0u64; FAMILIES];
    words[BuiltinProto::Object as usize] = realm.object_proto;
    if with_array {
        words[BuiltinProto::Array as usize] = realm.array_proto;
    }
    assert_eq!(
        unsafe {
            crate::object::builtin_proto_host::perry_host_realm_publish_pristine_v1(
                words.as_ptr(),
                FAMILIES as u32,
            )
        },
        1
    );
}

fn run_child(name: &str) -> bool {
    const CHILD: &str = "PERRY_HOSTARR_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            name,
            "--include-ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .status()
        .unwrap();
    assert!(status.success(), "child test failed");
    true
}

/// Run `body` in a child process on a fresh thread whose heap is the test host's.
fn on_host(name: &str, body: fn(&crate::gc::RuntimeHandleScope)) {
    if run_child(&format!("array::host_born_tests::{name}")) {
        return;
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            crate::gc::install_test_host();
            assert!(hci::perry_host_default_prototype_install_v1(provider));
            let _ = crate::object::ensure_object_intrinsics();
            let scope = crate::gc::RuntimeHandleScope::new();
            body(&scope);
        })
        .unwrap()
        .join()
        .unwrap();
}

fn custom_proto_bit(value: u64) -> bool {
    (unsafe { array_object_flags_resolved(raw(value)) } & crate::gc::GC_ARRAY_CUSTOM_PROTO) != 0
}
fn set_custom_proto_bit(value: u64, on: bool) {
    unsafe {
        let header = crate::gc::header_from_trusted_user_ptr(raw(value) as *const u8).cast_mut();
        if on {
            (*header)._reserved |= crate::gc::GC_ARRAY_CUSTOM_PROTO;
        } else {
            (*header)._reserved &= !crate::gc::GC_ARRAY_CUSTOM_PROTO;
        }
    }
}

/// A host array of `values`; `None` is a hole.
fn array_of(values: &[Option<f64>]) -> u64 {
    let mut arr = js_array_alloc(values.len() as u32);
    if values.iter().all(Option::is_some) {
        for value in values {
            arr = js_array_push_f64(arr, value.unwrap());
        }
        return boxed(arr);
    }
    js_array_set_length(arr, values.len() as f64);
    for (i, value) in values.iter().enumerate() {
        if let Some(v) = value {
            js_array_set_f64(arr, i as u32, *v);
        }
    }
    boxed(arr)
}
fn elements(value: u64) -> Vec<u64> {
    let arr = raw(value);
    (0..js_array_length(arr))
        .map(|i| js_array_get_f64(arr, i).to_bits())
        .collect()
}
fn numbers(values: &[f64]) -> Vec<u64> {
    values.iter().map(|v| v.to_bits()).collect()
}
fn spread(value: u64) -> Vec<u64> {
    elements(boxed(js_array_clone_for_spread(f64::from_bits(value))))
}
fn for_of(value: u64) -> Vec<u64> {
    elements(js_for_of_to_array(f64::from_bits(value)).to_bits())
}
fn array_from(value: u64) -> Vec<u64> {
    elements(boxed(js_array_from_value(f64::from_bits(value))))
}
fn proto_of(value: u64) -> u64 {
    crate::object::js_object_get_prototype_of(f64::from_bits(value)).to_bits()
}

extern "C" fn identity(
    _c: *const crate::ClosureHeader,
    _this: crate::closure::JsThis,
    v: f64,
) -> f64 {
    v
}
fn identity_fn() -> *const crate::ClosureHeader {
    crate::closure::js_closure_alloc(crate::fn_info!(identity, 1), 0)
}
fn mapped(value: u64) -> Vec<u64> {
    elements(boxed(js_array_map(raw(value), identity_fn())))
}

#[derive(Debug, PartialEq, Eq)]
enum Iter {
    Intrinsic,
    Data,
    Getter,
    Generic,
}
fn iterator_class(value: u64) -> Iter {
    match unsafe { array_iterator_method(raw(value), array_prototype_addr_if_resolved()) } {
        IteratorMethod::Intrinsic => Iter::Intrinsic,
        IteratorMethod::Data(_) => Iter::Data,
        IteratorMethod::Getter(_) => Iter::Getter,
        IteratorMethod::Generic => Iter::Generic,
    }
}
/// The paths a default-chain array takes: not exotic for iteration, the
/// intrinsic `@@iterator`, and the index fast path.
fn on_default_paths(value: u64) -> bool {
    let reserved = unsafe { array_object_flags_resolved(raw(value)) };
    !array_iteration_is_exotic(raw(value))
        && iterator_class(value) == Iter::Intrinsic
        && !array_index_fast_path_invalid_for(reserved)
}

fn thrown(result: Result<(), f64>) -> Result<(), String> {
    result.map_err(|thrown| {
        let err = crate::value::js_nanbox_get_pointer(thrown) as *const crate::error::ErrorHeader;
        let message = unsafe { (*err).message };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                crate::string::string_data(message),
                (*message).byte_len as usize,
            )
        };
        String::from_utf8_lossy(bytes).into_owned()
    })
}
fn iterator_symbol() -> f64 {
    crate::value::js_nanbox_pointer(crate::symbol::well_known_symbol("iterator") as i64)
}

// ---------------------------------------------------------------- semantics

/// Births before publication keep the bit; births in the published realm are
/// on the default chain, read their realm's `%Array.prototype%`, take the fast
/// paths with no call into the host, and stay there through growth.
#[test]
fn an_array_born_in_the_published_realm_is_on_the_default_chain() {
    on_host(
        "an_array_born_in_the_published_realm_is_on_the_default_chain",
        |scope| {
            let realm = build_realm(1, scope);
            assert!(
                custom_proto_bit(realm.array_proto),
                "%Array.prototype% itself is born before publication"
            );
            let early = scope.root_nanbox_u64(array_of(&[Some(1.0), None, Some(3.0)]));
            assert!(
                custom_proto_bit(early.get_nanbox_u64()),
                "born under construction: keeps the bit"
            );
            publish(realm, true);
            assert_eq!(
                array_prototype_addr_if_resolved() as u64,
                realm.array_proto & POINTER_MASK
            );

            let arr = scope.root_nanbox_u64(array_of(&[Some(1.0), None, Some(3.0)]));
            let a = arr.get_nanbox_u64();
            assert!(
                !custom_proto_bit(a),
                "born in the published realm: default chain"
            );
            assert!(on_default_paths(a));
            assert_eq!(proto_of(a), realm.array_proto);
            let undef = TAG_UNDEFINED;
            let expect = vec![1f64.to_bits(), undef, 3f64.to_bits()];
            let before = provider_calls();
            assert_eq!(spread(a), expect);
            assert_eq!(for_of(a), expect);
            assert_eq!(array_from(a), expect);
            assert_eq!(js_array_indexOf_f64(raw(a), 3.0), 2);
            let dense = scope.root_nanbox_u64(array_of(&[Some(1.0), Some(2.0), Some(3.0)]));
            assert_eq!(mapped(dense.get_nanbox_u64()), numbers(&[1.0, 2.0, 3.0]));
            assert_eq!(
                provider_calls() - before,
                0,
                "no host call on the fast paths"
            );

            // The early array keeps its creation-realm resolution and stays exact.
            let e = early.get_nanbox_u64();
            assert!(custom_proto_bit(e));
            assert_eq!(spread(e), expect);
            assert_eq!(proto_of(e), realm.array_proto);

            // Growth carries the header facts: still on the default chain.
            let mut grown = raw(a);
            for i in 0..200 {
                grown = js_array_push_f64(grown, i as f64);
            }
            assert!(!custom_proto_bit(boxed(grown)));
            assert_eq!(js_array_length(grown), 203);
            // An early array grown after publication keeps its bit.
            let mut grown = raw(e);
            for i in 0..200 {
                grown = js_array_push_f64(grown, i as f64);
            }
            assert!(custom_proto_bit(boxed(grown)));
        },
    );
}

/// Feather today: the published realm carries `%Object.prototype%` but no
/// `%Array.prototype%` word. The Array row is not the realm's, so its arrays
/// keep the bit and resolve through the creation realm.
#[test]
fn a_publication_without_an_array_word_keeps_the_bit() {
    on_host(
        "a_publication_without_an_array_word_keeps_the_bit",
        |scope| {
            let realm = build_realm(1, scope);
            publish(realm, false);
            let a = scope
                .root_nanbox_u64(array_of(&[Some(1.0), None, Some(3.0)]))
                .get_nanbox_u64();
            assert!(
                custom_proto_bit(a),
                "the Array row is not bound: keep the bit"
            );
            assert_eq!(proto_of(a), realm.array_proto);
            assert_eq!(
                spread(a),
                vec![1f64.to_bits(), TAG_UNDEFINED, 3f64.to_bits()]
            );
        },
    );
}

/// DEC 250 on the published `%Array.prototype%`: a program index add and a
/// program `@@iterator` write are refused before anything changes, so the fast
/// paths stay exact (a hole reads `undefined`, spread uses the intrinsic).
#[test]
fn a_refused_write_to_the_realm_array_prototype_keeps_the_fast_path_exact() {
    on_host(
        "a_refused_write_to_the_realm_array_prototype_keeps_the_fast_path_exact",
        |scope| {
            let realm = build_realm(1, scope);
            publish(realm, true);
            let a = scope
                .root_nanbox_u64(array_of(&[Some(1.0), None, Some(3.0)]))
                .get_nanbox_u64();
            let index_add = thrown(crate::exception::catch_js_throw(|| {
                js_array_set_f64_extend(raw(realm.array_proto), 1, 7.0);
            }));
            assert!(
                index_add.is_err(),
                "program index add on %Array.prototype% is refused"
            );
            let patch = thrown(crate::exception::catch_js_throw(|| {
                unsafe {
                    crate::symbol::js_object_set_symbol_property(
                        f64::from_bits(realm.array_proto),
                        iterator_symbol(),
                        1.0,
                    )
                };
            }));
            assert!(
                patch.is_err(),
                "program @@iterator write on %Array.prototype% is refused"
            );
            assert!(on_default_paths(a), "refused writes change no fact");
            assert_eq!(js_array_get_f64(raw(a), 1).to_bits(), TAG_UNDEFINED);
            assert_eq!(
                spread(a),
                vec![1f64.to_bits(), TAG_UNDEFINED, 3f64.to_bits()]
            );
            assert_eq!(
                for_of(a),
                vec![1f64.to_bits(), TAG_UNDEFINED, 3f64.to_bits()]
            );
        },
    );
}

crate::perry_thread_local! {
    static HOST_GLOBAL: std::cell::Cell<u64> = const { std::cell::Cell::new(TAG_UNDEFINED) };
}

/// The host global's getter: it has no property.
extern "C" fn host_get_undefined(_: u64, _: u64, _: u64) -> HostObjectResult {
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits: TAG_UNDEFINED,
    }
}

/// The host's `globalThis` provider (`perry_host_global_install_v1`).
extern "C" fn host_global() -> HostObjectResult {
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits: HOST_GLOBAL.with(std::cell::Cell::get),
    }
}

/// A `for…of` over a fresh literal under a reachable `@@iterator` write
/// (`js_array_record_literal_needs_iterator`, facts 1) answers from the
/// prototype an array born now inherits: the published realm's row when it
/// is bound, else the creation realm's chain, which only the iterator
/// protocol follows. The runtime realm's lazy `%Array%` is never asked: on a
/// host it is not the realm's, and asking it read a null prototype (M12
/// PerryCode workbench module init, SIGSEGV at 0xfffffffffffffffa).
#[test]
fn a_fresh_literal_answers_from_the_prototype_it_is_born_with() {
    on_host(
        "a_fresh_literal_answers_from_the_prototype_it_is_born_with",
        |scope| {
            let needs = |facts| unsafe { super::js_array_record_literal_needs_iterator(facts) };
            assert_eq!(needs(0), 0, "no reachable write: the builtin walk");
            let realm = build_realm(1, scope);
            // The host's global is `globalThis`, as in Feather: the runtime
            // realm is never populated, so its lazy %Array% has no constructor
            // to be born from and names no prototype.
            assert!(
                crate::object::host_objects::perry_host_object_install_get_v2(Some(
                    host_get_undefined
                ))
            );
            let global =
                scope.root_nanbox_u64(crate::object::host_objects::perry_host_object_new_v1());
            HOST_GLOBAL.with(|g| g.set(global.get_nanbox_u64()));
            assert!(crate::object::host_global::perry_host_global_install_v1(
                Some(host_global)
            ));
            assert_eq!(
                needs(1),
                1,
                "realm under construction: creation realm chain"
            );
            publish(realm, true);
            let fresh = scope
                .root_nanbox_u64(array_of(&[Some(1.0), Some(2.0)]))
                .get_nanbox_u64();
            assert!(on_default_paths(fresh));
            assert_eq!(needs(1), 0, "the published row's intrinsic @@iterator");
        },
    );
}

/// Feather's realm publishes no `%Array.prototype%` word: a fresh literal is
/// born with the creation-realm bit, so the literal takes the protocol.
#[test]
fn a_fresh_literal_without_a_published_array_word_takes_the_protocol() {
    on_host(
        "a_fresh_literal_without_a_published_array_word_takes_the_protocol",
        |scope| {
            let realm = build_realm(1, scope);
            publish(realm, false);
            let fresh = scope
                .root_nanbox_u64(array_of(&[Some(1.0), Some(2.0)]))
                .get_nanbox_u64();
            assert!(custom_proto_bit(fresh));
            assert_eq!(iterator_class(fresh), Iter::Generic);
            assert_eq!(
                unsafe { super::js_array_record_literal_needs_iterator(1) },
                1
            );
        },
    );
}

/// An index the lock admits on the realm's `%Array.prototype%` (its own
/// definition) reaches the same funnel as off host: every default-chain array
/// leaves the raw loops, and a hole reads the inherited element.
#[test]
fn an_admitted_index_on_the_realm_array_prototype_sends_arrays_to_the_spec_path() {
    on_host(
        "an_admitted_index_on_the_realm_array_prototype_sends_arrays_to_the_spec_path",
        |scope| {
            let realm = build_realm(1, scope);
            publish(realm, true);
            let a = scope
                .root_nanbox_u64(array_of(&[Some(1.0), None, Some(3.0)]))
                .get_nanbox_u64();
            assert!(on_default_paths(a));
            crate::object::own_override::as_builtin_definition(|| {
                js_array_set_f64_extend(raw(realm.array_proto), 1, 7.0);
            });
            assert!(
                array_iteration_is_exotic(raw(a)),
                "the prototype now carries an index"
            );
            assert!(
                array_index_fast_path_invalid_for(0),
                "the inline index guards decline"
            );
            assert_eq!(js_array_get_f64(raw(a), 1), 7.0);
            let expect = numbers(&[1.0, 7.0, 3.0]);
            assert_eq!(spread(a), expect);
            assert_eq!(for_of(a), expect);
            assert_eq!(array_from(a), expect);
        },
    );
}

crate::perry_thread_local! {
    static PATCHED_CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
extern "C" fn patched_iterator(
    _c: *const crate::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    PATCHED_CALLS.with(|calls| calls.set(calls.get() + 1));
    array_values_iter(this.as_f64())
}

/// An `@@iterator` write the lock admits lands in the slot the fast path
/// reads from the bound row: the next spread calls it (the fork's third bug).
#[test]
fn an_admitted_iterator_patch_on_the_realm_array_prototype_is_called() {
    on_host(
        "an_admitted_iterator_patch_on_the_realm_array_prototype_is_called",
        |scope| {
            let realm = build_realm(1, scope);
            publish(realm, true);
            let a = scope
                .root_nanbox_u64(array_of(&[Some(1.0), Some(2.0)]))
                .get_nanbox_u64();
            assert_eq!(iterator_class(a), Iter::Intrinsic);
            let method = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
                crate::fn_info!(patched_iterator, 0),
                0,
            ) as i64);
            crate::object::own_override::as_builtin_definition(|| {
                unsafe {
                    crate::symbol::js_object_set_symbol_property(
                        f64::from_bits(realm.array_proto),
                        iterator_symbol(),
                        method,
                    )
                };
            });
            assert_ne!(
                iterator_class(a),
                Iter::Intrinsic,
                "the patched slot is not the intrinsic"
            );
            PATCHED_CALLS.with(|calls| calls.set(0));
            assert_eq!(spread(a), numbers(&[1.0, 2.0]));
            assert_eq!(
                PATCHED_CALLS.with(|calls| calls.get()),
                1,
                "spread called the patched @@iterator"
            );
        },
    );
}

/// `Object.setPrototypeOf` on a default-chain host array and a subclass
/// instance's prototype link both set that array's bit; other arrays stay on
/// the default chain.
#[test]
fn set_prototype_of_and_subclass_arrays_leave_the_default_chain() {
    on_host(
        "set_prototype_of_and_subclass_arrays_leave_the_default_chain",
        |scope| {
            let realm = build_realm(1, scope);
            publish(realm, true);
            let a = scope
                .root_nanbox_u64(array_of(&[Some(1.0), None, Some(3.0)]))
                .get_nanbox_u64();
            let other = scope
                .root_nanbox_u64(array_of(&[Some(1.0), None, Some(3.0)]))
                .get_nanbox_u64();
            let p = scope
                .root_nanbox_u64(array_of(&[None, Some(9.0)]))
                .get_nanbox_u64();
            assert!(!custom_proto_bit(a));
            crate::object::js_object_set_prototype_of(f64::from_bits(a), f64::from_bits(p));
            assert!(custom_proto_bit(a));
            assert_eq!(proto_of(a), p);
            assert_eq!(
                js_array_get_f64(raw(a), 1),
                9.0,
                "the hole reads the new prototype"
            );
            assert_eq!(spread(a), numbers(&[1.0, 9.0, 3.0]));
            assert!(
                on_default_paths(other),
                "only that array left the default chain"
            );

            // `class Sub extends Array`: the instance links Sub.prototype.
            let sub_proto = scope
                .root_nanbox_u64(ordinary(realm.array_proto))
                .get_nanbox_u64();
            let s = scope
                .root_nanbox_u64(array_of(&[Some(1.0), Some(2.0)]))
                .get_nanbox_u64();
            crate::object::prototype_chain::object_set_static_prototype(
                (s & POINTER_MASK) as usize,
                sub_proto,
            );
            assert!(custom_proto_bit(s));
            assert_eq!(proto_of(s), sub_proto);
            assert_eq!(spread(s), numbers(&[1.0, 2.0]));
            assert!(on_default_paths(other));
        },
    );
}

/// A second realm: arrays born in the first while it was the only one keep
/// its default chain (their prototype is still the bound row); arrays born
/// after the withdrawal keep the bit and link their own realm.
#[test]
fn a_second_realm_keeps_born_arrays_and_new_births_carry_the_bit() {
    on_host(
        "a_second_realm_keeps_born_arrays_and_new_births_carry_the_bit",
        |scope| {
            let first = build_realm(1, scope);
            publish(first, true);
            let a = scope
                .root_nanbox_u64(array_of(&[Some(1.0), None, Some(3.0)]))
                .get_nanbox_u64();
            assert!(!custom_proto_bit(a));
            crate::object::builtin_proto_host::perry_host_realm_withdraw_pristine_v1();
            let second = build_realm(2, scope);
            let b = scope
                .root_nanbox_u64(array_of(&[Some(4.0), None]))
                .get_nanbox_u64();
            assert!(
                custom_proto_bit(b),
                "born after the withdrawal: keeps the bit"
            );
            assert_eq!(proto_of(b), second.array_proto);
            assert_eq!(spread(b), vec![4f64.to_bits(), TAG_UNDEFINED]);
            crate::gc::enter_test_realm(1);
            let c = scope
                .root_nanbox_u64(array_of(&[Some(5.0)]))
                .get_nanbox_u64();
            assert!(
                custom_proto_bit(c),
                "every birth after the withdrawal keeps the bit"
            );
            crate::gc::enter_test_realm(2);
            assert!(!custom_proto_bit(a));
            assert_eq!(
                proto_of(a),
                first.array_proto,
                "a realm-1 array keeps realm 1's chain"
            );
            assert_eq!(
                array_prototype_addr_if_resolved() as u64,
                first.array_proto & POINTER_MASK
            );
            assert_eq!(
                spread(a),
                vec![1f64.to_bits(), TAG_UNDEFINED, 3f64.to_bits()]
            );
        },
    );
}

/// Length changes: truncation and a length past the dense store (sparse) are
/// exact on a default-chain host array, as off host.
#[test]
fn length_changes_keep_iteration_exact() {
    on_host("length_changes_keep_iteration_exact", |scope| {
        let realm = build_realm(1, scope);
        publish(realm, true);
        let a = scope
            .root_nanbox_u64(array_of(&[Some(1.0), Some(2.0), Some(3.0), Some(4.0)]))
            .get_nanbox_u64();
        js_array_set_length(raw(a), 2.0);
        assert_eq!(spread(a), numbers(&[1.0, 2.0]));
        assert!(on_default_paths(a));
        js_array_set_length(raw(a), 100_000.0);
        let all = spread(a);
        assert_eq!(all.len(), 100_000);
        assert_eq!(&all[..3], &[1f64.to_bits(), 2f64.to_bits(), TAG_UNDEFINED]);
        assert!(all[2..].iter().all(|&v| v == TAG_UNDEFINED));
    });
}

// ------------------------------------------------------------- measurement

const BENCH_N: usize = 100_000;
const BENCH_ROUNDS: usize = 20;

fn time(f: impl FnOnce()) -> u128 {
    let start = std::time::Instant::now();
    f();
    start.elapsed().as_nanos()
}

/// M1: the same host-born arrays, as born and with `GC_ARRAY_CUSTOM_PROTO`
/// flipped, over spread, for-of, Array.from, map, indexOf, index read/write
/// and push. Prints `HOSTARR-TSV op arm bit round ns` rows and one
/// `HOSTARR-PATH` row per arm (exotic, @@iterator class, index fast path, host
/// provider calls per op in round 0).
#[test]
#[ignore = "measurement: run with --ignored (M1)"]
fn m1_host_array_paths() {
    on_host("m1_host_array_paths", |scope| {
        let realm = build_realm(1, scope);
        publish(realm, true);
        let values: Vec<Option<f64>> = (0..BENCH_N).map(|i| Some(i as f64)).collect();
        for arm in ["born", "flipped"] {
            let src = scope.root_nanbox_u64(array_of(&values));
            let born_bit = custom_proto_bit(src.get_nanbox_u64());
            if arm == "flipped" {
                set_custom_proto_bit(src.get_nanbox_u64(), !born_bit);
            }
            let a = src.get_nanbox_u64();
            let bit = custom_proto_bit(a) as u8;
            let reserved = unsafe { array_object_flags_resolved(raw(a)) };
            let mut calls: Vec<(&str, usize)> = Vec::new();
            let f = identity_fn();
            let ops: [(&str, &dyn Fn()); 8] = [
                ("spread", &|| {
                    std::hint::black_box(js_array_clone_for_spread(f64::from_bits(a)));
                }),
                ("for_of", &|| {
                    let list = js_for_of_to_array(f64::from_bits(a)).to_bits();
                    let mut sum = 0.0;
                    for i in 0..js_array_length(raw(list)) {
                        sum += js_array_get_f64(raw(list), i);
                    }
                    std::hint::black_box(sum);
                }),
                ("array_from", &|| {
                    std::hint::black_box(js_array_from_value(f64::from_bits(a)));
                }),
                ("map", &|| {
                    std::hint::black_box(js_array_map(raw(a), f));
                }),
                ("index_of", &|| {
                    std::hint::black_box(js_array_indexOf_f64(raw(a), -1.0));
                }),
                ("index_read", &|| {
                    let mut sum = 0.0;
                    for i in 0..BENCH_N as u32 {
                        sum += js_array_get_f64(raw(a), i);
                    }
                    std::hint::black_box(sum);
                }),
                ("index_write", &|| {
                    for i in 0..BENCH_N as u32 {
                        js_array_set_f64(raw(a), i, i as f64);
                    }
                }),
                ("push", &|| {
                    let mut p = js_array_alloc(0);
                    let p_bit = custom_proto_bit(boxed(p));
                    if arm == "flipped" {
                        set_custom_proto_bit(boxed(p), !p_bit);
                    }
                    for i in 0..BENCH_N {
                        p = js_array_push_f64(p, i as f64);
                    }
                    std::hint::black_box(p);
                }),
            ];
            for (name, op) in ops.iter() {
                let before = provider_calls();
                op();
                calls.push((*name, provider_calls() - before));
                for round in 0..BENCH_ROUNDS {
                    let ns = time(|| op());
                    println!("HOSTARR-TSV\t{name}\t{arm}\t{bit}\t{round}\t{ns}");
                }
            }
            let calls: Vec<String> = calls.iter().map(|(n, c)| format!("{n}={c}")).collect();
            println!(
                "HOSTARR-PATH\t{arm}\tbit={bit}\texotic={}\titer={:?}\tindex_fast={}\tprovider_calls[{}]",
                array_iteration_is_exotic(raw(a)),
                iterator_class(a),
                !array_index_fast_path_invalid_for(reserved),
                calls.join(",")
            );
        }
    });
}
