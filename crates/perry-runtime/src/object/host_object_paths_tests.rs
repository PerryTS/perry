//! Host objects on every property path: the ordinary fast paths (the store
//! and read probes, the keyed store, the settled read) decline a NativeHost
//! receiver or prototype by its shape kind, and the hooked entries reach the
//! host. A host [[Set]] rejection follows the entry's strictness; a host key
//! list that is no list of unique keys is a TypeError.
use crate::object::host_objects::HostObjectResult;
use crate::value::{POINTER_MASK, POINTER_TAG, TAG_FALSE, TAG_HOLE, TAG_TRUE};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

fn on_big_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

unsafe fn atom(name: &str) -> (u64, u64) {
    let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
    let key = crate::string::js_string_pool_atom(name.as_ptr(), name.len() as u32, hash, 0);
    (crate::JSValue::string_ptr(key).bits(), hash)
}

fn key_ptr(bits: u64) -> *const crate::StringHeader {
    (bits & POINTER_MASK) as *const crate::StringHeader
}

fn biased(obj: *const crate::object::ObjectHeader) -> i64 {
    (obj as usize).wrapping_sub(perry_abi::RECEIVER_HANDLE_FLOOR) as i64
}

fn is_type_error(thrown: f64) -> bool {
    unsafe {
        let error = (thrown.to_bits() & POINTER_MASK) as *mut crate::error::ErrorHeader;
        let name = crate::error::js_error_get_name(error);
        !name.is_null()
            && std::slice::from_raw_parts(
                crate::string::string_data(name),
                (*name).byte_len as usize,
            ) == b"TypeError"
    }
}

/// An ordinary object holding `key` in its list, moved to the NativeHost
/// kind (no host heap: only the kind speaks for it). A NativeHost object never
/// has an overflow table: its own keys are the host's.
unsafe fn host_kind_object(key: u64) -> *mut crate::object::ObjectHeader {
    let obj = crate::object::js_object_alloc(0, 2);
    crate::object::mark_object_plain_ordinary(obj);
    crate::object::js_object_set_field_by_name(obj, key_ptr(key), 3.0);
    assert_ne!(
        crate::object::shapes_native_host::transition_object_shape_to_native_host(obj).0,
        0
    );
    let shape = crate::object::shapes::object_shape_descriptor(obj).unwrap();
    assert_eq!(
        shape.object_kind,
        crate::object::shapes::ShapeObjectKind::NativeHost
    );
    assert!(crate::object::overflow::table(obj).is_null());
    obj
}

/// The chain proof (`chain_glue`) keeps a NativeHost prototype a boundary: its
/// node, if it has one, is exotic, so no desc answers for its keys and the walk
/// starts at it (with a list-only host object, and with an overflow).
#[test]
fn the_chain_proof_declines_a_native_host_prototype() {
    on_big_stack(|| unsafe {
        crate::gc::initialize_runtime_fixture();
        let _no_move = crate::gc::GcSuppressScope::new();
        let dir = crate::object::layout_probe::test_dir();
        for with_overflow in [false] {
            let (key, hash) = atom(if with_overflow {
                "hostChainOverflowKey"
            } else {
                "hostChainListKey"
            });
            let host = if with_overflow {
                host_kind_object(key)
            } else {
                let obj = crate::object::js_object_alloc(0, 2);
                crate::object::mark_object_plain_ordinary(obj);
                crate::object::js_object_set_field_by_name(obj, key_ptr(key), 3.0);
                assert_ne!(
                    crate::object::shapes_native_host::transition_object_shape_to_native_host(obj)
                        .0,
                    0
                );
                obj
            };
            let receiver = crate::object::js_object_alloc(0, 4);
            crate::object::mark_object_plain_ordinary(receiver);
            crate::object::js_object_set_prototype_of(
                crate::value::js_nanbox_pointer(receiver as i64),
                crate::value::js_nanbox_pointer(host as i64),
            );
            if let Some((exotic, ..)) =
                crate::object::layout_probe::chain_glue::test_node_view(host)
            {
                assert!(
                    exotic,
                    "a NativeHost node is a boundary (overflow {with_overflow})"
                );
            }
            assert_eq!(
                crate::object::layout_probe::perry_probe_get(dir, biased(receiver), key, hash)
                    .to_bits(),
                TAG_HOLE
            );
            assert_eq!(
                crate::object::layout_probe::perry_probe_set(
                    dir,
                    POINTER_TAG | receiver as u64,
                    key,
                    hash,
                    9.0
                ),
                0
            );
        }
    });
}

#[test]
fn ordinary_fast_paths_decline_a_native_host_receiver() {
    on_big_stack(|| unsafe {
        crate::gc::initialize_runtime_fixture();
        let _no_move = crate::gc::GcSuppressScope::new();
        let dir = crate::object::layout_probe::test_dir();
        let (key, hash) = atom("hostKindReceiverKey");
        let host = host_kind_object(key);
        let bits = POINTER_TAG | host as u64;
        // perry_probe_get / the compiled read sites.
        assert_eq!(
            crate::object::layout_probe::perry_probe_get(dir, biased(host), key, hash).to_bits(),
            TAG_HOLE
        );
        // perry_store_or_put's probe: no store, the hooked [[Set]] decides.
        assert_eq!(
            crate::object::layout_probe::perry_probe_set(dir, bits, key, hash, 9.0),
            0
        );
        // The keyed store (js_put_value_set_dynamic, js_dyn_index_set_strict).
        assert!(matches!(
            crate::object::layout_probe::probe_store_keyed(bits, key, 9.0),
            crate::object::layout_probe::KeyedStore::Complete(_)
                | crate::object::layout_probe::KeyedStore::Unresolved
        ));
        // `in` / hasOwnProperty.
        assert_eq!(crate::object::layout_probe::probe_has(bits, key, false), -1);
        assert_eq!(crate::object::layout_probe::probe_has(bits, key, true), -1);
        // try_settled_get_by_name (js_object_get_field_by_name's data read).
        assert!(crate::object::native_get::try_settled_get_by_name(host, key_ptr(key)).is_none());
    });
}

#[test]
fn ordinary_fast_paths_decline_a_native_host_prototype() {
    on_big_stack(|| unsafe {
        crate::gc::initialize_runtime_fixture();
        let _no_move = crate::gc::GcSuppressScope::new();
        let dir = crate::object::layout_probe::test_dir();
        let (key, hash) = atom("hostKindProtoKey");
        let host = host_kind_object(key);
        let receiver = crate::object::js_object_alloc(0, 4);
        crate::object::mark_object_plain_ordinary(receiver);
        crate::object::js_object_set_prototype_of(
            crate::value::js_nanbox_pointer(receiver as i64),
            crate::value::js_nanbox_pointer(host as i64),
        );
        let bits = POINTER_TAG | receiver as u64;
        assert_eq!(
            crate::object::layout_probe::perry_probe_get(dir, biased(receiver), key, hash)
                .to_bits(),
            TAG_HOLE
        );
        // The add's chain walk: the host prototype's overflow holds the key as
        // plain writable data, but its [[Set]] is the host's, so the probe
        // makes no add.
        assert_eq!(
            crate::object::layout_probe::perry_probe_set(dir, bits, key, hash, 9.0),
            0
        );
        assert!(matches!(
            crate::object::layout_probe::probe_store_keyed(bits, key, 9.0),
            crate::object::layout_probe::KeyedStore::Complete(_)
                | crate::object::layout_probe::KeyedStore::Unresolved
        ));
        assert!(!crate::object::obj_value_has_own_key(
            f64::from_bits(bits),
            f64::from_bits(key)
        ));
        assert!(
            crate::object::native_get::try_settled_get_by_name(receiver, key_ptr(key)).is_none()
        );
    });
}

// A test-only host heap (as gc/external_finalize_tests.rs): zeroed, never freed.
#[repr(C)]
struct HostGc {
    version: u32,
    size: u32,
    allocate: unsafe extern "C" fn(usize, usize, u8) -> *mut u8,
    reallocate: unsafe extern "C" fn(*mut u8, usize) -> *mut u8,
    collect: unsafe extern "C" fn() -> u64,
    owns_payload: unsafe extern "C" fn(usize) -> u32,
}
unsafe extern "C" {
    fn perry_gc_set_host(table: *const HostGc) -> u32;
}
thread_local! {
    static OWNED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    static GETS: Cell<u32> = const { Cell::new(0) };
    static SETS: Cell<u32> = const { Cell::new(0) };
    static ACCEPT: Cell<bool> = const { Cell::new(true) };
    static KEYS: Cell<u8> = const { Cell::new(0) };
    static HASES: Cell<u32> = const { Cell::new(0) };
    static HAS_ANSWER: Cell<bool> = const { Cell::new(true) };
}
unsafe extern "C" fn allocate(size: usize, align: usize, _kind: u8) -> *mut u8 {
    let align = align.max(crate::gc::GC_HEADER_SIZE).max(16);
    let layout = std::alloc::Layout::from_size_align(size + align, align).unwrap();
    let base = std::alloc::alloc_zeroed(layout);
    assert!(!base.is_null());
    let payload = base.add(align);
    OWNED.with(|owned| owned.borrow_mut().insert(payload as usize));
    payload
}
unsafe extern "C" fn reallocate(_: *mut u8, _: usize) -> *mut u8 {
    unreachable!("no relocation in this test")
}
unsafe extern "C" fn collect() -> u64 {
    0
}
unsafe extern "C" fn owns(addr: usize) -> u32 {
    OWNED.with(|owned| u32::from(owned.borrow().contains(&addr)))
}
fn returned(bits: u64) -> HostObjectResult {
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits,
    }
}
extern "C" fn host_get(_: u64, _: u64, _: u64) -> HostObjectResult {
    GETS.with(|n| n.set(n.get() + 1));
    returned(7.0f64.to_bits())
}
extern "C" fn host_set(_: u64, _: u64, _: u64, _: u64) -> HostObjectResult {
    SETS.with(|n| n.set(n.get() + 1));
    returned(if ACCEPT.with(Cell::get) {
        TAG_TRUE
    } else {
        TAG_FALSE
    })
}
extern "C" fn host_has(_: u64, _: u64) -> HostObjectResult {
    HASES.with(|n| n.set(n.get() + 1));
    returned(if HAS_ANSWER.with(Cell::get) {
        TAG_TRUE
    } else {
        TAG_FALSE
    })
}
extern "C" fn host_own_keys(_: u64) -> HostObjectResult {
    let string = |text: &[u8]| {
        crate::value::STRING_TAG
            | crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32) as u64
    };
    match KEYS.with(Cell::get) {
        // A duplicate key.
        0 => {
            let mut list = crate::array::js_array_alloc(2);
            for _ in 0..2 {
                list = crate::array::js_array_push_f64(list, f64::from_bits(string(b"k")));
            }
            returned(POINTER_TAG | list as u64)
        }
        // No list at all.
        1 => returned(5.0f64.to_bits()),
        3 => {
            let symbol = crate::symbol::well_known_symbol("iterator");
            let list = crate::array::js_array_alloc(2);
            let list = crate::array::js_array_push_f64(list, f64::from_bits(string(b"key")));
            let list = crate::array::js_array_push_f64(
                list,
                crate::value::js_nanbox_pointer(symbol as i64),
            );
            returned(POINTER_TAG | list as u64)
        }
        // The peer throws its own reason.
        _ => HostObjectResult {
            status: 1,
            reserved: 0,
            bits: 42.0f64.to_bits(),
        },
    }
}

/// Installs the test host heap and the peer, then makes one host object.
unsafe fn host_object() -> u64 {
    crate::gc::initialize_runtime_fixture();
    let _ = crate::object::js_object_alloc(0, 0);
    let _ = crate::object::js_get_global_this_builtin_value(b"Object".as_ptr(), 6);
    crate::string::reset_native_program_atom_directory();
    std::env::set_var("PERRY_EXPERIMENTAL_EXTERNAL_GC_FOUNDATION", "1");
    let table = HostGc {
        version: 2,
        size: std::mem::size_of::<HostGc>() as u32,
        allocate,
        reallocate,
        collect,
        owns_payload: owns,
    };
    assert_eq!(perry_gc_set_host(&table), 1);
    assert!(crate::object::host_objects::perry_host_object_install_get_v2(Some(host_get)));
    assert!(crate::object::host_mutation::perry_host_object_install_set_v1(Some(host_set)));
    assert!(crate::object::host_mutation::perry_host_object_install_has_v1(Some(host_has)));
    assert!(
        crate::object::host_objects::perry_host_object_install_own_keys_v1(Some(host_own_keys))
    );
    let host = crate::object::host_objects::perry_host_object_new_v1();
    assert_eq!(owns((host & POINTER_MASK) as usize), 1);
    assert!(crate::object::host_objects::perry_host_object_is_v1(host));
    host
}

#[test]
fn compiled_entries_reach_the_host_for_a_host_object() {
    on_big_stack(|| unsafe {
        let host = host_object();
        let obj = (host & POINTER_MASK) as *const crate::object::ObjectHeader;
        let dir = crate::object::layout_probe::test_dir();
        let (key, hash) = atom("hostHookedKey");
        // The static-key store site's out-of-line call.
        assert_eq!(
            crate::object::layout_probe::perry_store_or_put(dir, host, key, hash, 5.0, 1),
            5.0
        );
        assert_eq!(SETS.with(Cell::get), 1);
        // The computed store.
        let stored = crate::value::js_dyn_index_set_strict(
            f64::from_bits(host),
            f64::from_bits(key),
            6.0,
            1,
        );
        assert_eq!(stored, 6.0);
        assert_eq!(SETS.with(Cell::get), 2);
        // The named read: the settled data read declines, the host answers.
        assert!(crate::object::native_get::try_settled_get_by_name(obj, key_ptr(key)).is_none());
        assert_eq!(
            crate::object::layout_probe::perry_probe_get(dir, biased(obj), key, hash).to_bits(),
            TAG_HOLE
        );
        assert_eq!(
            crate::object::js_object_get_field_by_name_f64(obj, key_ptr(key)),
            7.0
        );
        assert_eq!(GETS.with(Cell::get), 1);
    });
}

/// The computed read and the site-miss read reach the host's Get from the
/// receiver classification (the data probe and the key-kind arms decline a
/// NativeHost receiver), with no host check at the head of either entry.
#[test]
fn computed_and_site_miss_reads_reach_the_host_by_classification() {
    on_big_stack(|| unsafe {
        let host = host_object();
        let obj = (host & POINTER_MASK) as *const crate::object::ObjectHeader;
        let value = f64::from_bits(host);
        let (key, _) = atom("hostComputedKey");
        let before = GETS.with(Cell::get);
        // A string key.
        assert_eq!(
            crate::value::js_dyn_index_get(value, f64::from_bits(key)),
            7.0
        );
        assert_eq!(GETS.with(Cell::get), before + 1);
        // An integer key.
        assert_eq!(crate::value::js_dyn_index_get(value, 3.0), 7.0);
        assert_eq!(GETS.with(Cell::get), before + 2);
        // A Symbol key.
        let symbol = crate::symbol::js_symbol_new(f64::from_bits(key));
        assert_eq!(crate::value::js_dyn_index_get(value, symbol), 7.0);
        assert_eq!(GETS.with(Cell::get), before + 3);
        // The generic read a compiled site reaches after its probes decline.
        let missed =
            crate::object::field_get_set::get_field_by_name_after_site_miss(obj, key_ptr(key));
        assert_eq!(f64::from_bits(missed.bits()), 7.0);
        assert_eq!(GETS.with(Cell::get), before + 4);
    });
}

/// `key in host` asks the host's [[HasProperty]], as `Reflect.has` and the
/// `with` lookup do: the probe declines a NativeHost record by its kind
/// (the own-slot leaf and the presence walk for an atom, the full probe for
/// a key the leaf resolves nothing for), and the complete operation asks the
/// host. A plain object whose [[Prototype]] is a host object asks the host
/// at that hop.
#[test]
fn the_in_operator_asks_the_host_has() {
    on_big_stack(|| unsafe {
        let host = host_object();
        let value = f64::from_bits(host);
        let (key, _) = atom("hostHookedKey");
        let key = f64::from_bits(key);
        let index = f64::from_bits(
            crate::value::STRING_TAG | crate::string::js_string_from_bytes(b"0".as_ptr(), 1) as u64,
        );
        let asked = || HASES.with(Cell::get);
        // Reflect.has's entry.
        assert_eq!(
            crate::object::js_object_has_property(value, key).to_bits(),
            TAG_TRUE
        );
        assert_eq!(asked(), 1);
        // The leaf's miss: the presence walk for an atom.
        assert_eq!(
            crate::object::js_in_operator(value, key).to_bits(),
            TAG_TRUE
        );
        assert_eq!(asked(), 2);
        // A key the leaf resolves nothing for: the full probe.
        assert_eq!(
            crate::object::js_in_operator(value, index).to_bits(),
            TAG_TRUE
        );
        assert_eq!(asked(), 3);
        assert_eq!(
            crate::object::js_in_operator(value, 0.0).to_bits(),
            TAG_TRUE
        );
        assert_eq!(asked(), 4);
        // A Symbol key: the walk's own arms take string keys only.
        let symbol =
            crate::value::js_nanbox_pointer(crate::symbol::well_known_symbol("iterator") as i64);
        assert_eq!(
            crate::object::js_in_operator(value, symbol).to_bits(),
            TAG_TRUE
        );
        assert_eq!(asked(), 5);
        // The host's absence is the answer too.
        HAS_ANSWER.with(|a| a.set(false));
        assert_eq!(
            crate::object::js_in_operator(value, key).to_bits(),
            TAG_FALSE
        );
        assert_eq!(asked(), 6);
        HAS_ANSWER.with(|a| a.set(true));
        // A plain object on the host: its own miss asks the host at the hop.
        let child = crate::object::js_object_create(value);
        assert_eq!(
            crate::object::js_in_operator(child, key).to_bits(),
            TAG_TRUE
        );
        assert_eq!(asked(), 7);
        assert_eq!(
            crate::object::js_in_operator(child, index).to_bits(),
            TAG_TRUE
        );
        assert_eq!(asked(), 8);
        assert_eq!(
            crate::object::property_ops::reflect::js_reflect_has(child, key).to_bits(),
            TAG_TRUE
        );
        assert_eq!(asked(), 9);
        HAS_ANSWER.with(|a| a.set(false));
        assert_eq!(
            crate::object::js_in_operator(child, key).to_bits(),
            TAG_FALSE
        );
        assert_eq!(asked(), 10);
        // A `with` binding lookup on the host.
        HAS_ANSWER.with(|a| a.set(true));
        assert_ne!(
            crate::object::with_env::js_with_has_binding(value, key_ptr(key.to_bits())),
            0
        );
        assert_eq!(asked(), 11);
    });
}

/// Overflow creation is refused for a NativeHost object, so the computed read
/// never meets a host object's ordinary backing.
#[test]
#[should_panic(expected = "overflow table was requested for a NativeHost object")]
fn overflow_creation_is_refused_for_a_native_host_object() {
    on_big_stack(|| unsafe {
        crate::gc::initialize_runtime_fixture();
        let _no_move = crate::gc::GcSuppressScope::new();
        let (key, _) = atom("hostNoOverflowKey");
        let obj = host_kind_object(key);
        crate::object::overflow::ensure(obj);
    });
}

#[test]
fn a_rejected_host_set_follows_the_entry_strictness() {
    on_big_stack(|| unsafe {
        let host = host_object();
        let target = f64::from_bits(host);
        let (key, hash) = atom("hostRejectKey");
        let name = f64::from_bits(key);
        ACCEPT.with(|a| a.set(false));
        let dir = crate::object::layout_probe::test_dir();
        // Sloppy: a failed [[Set]] is the assignment's value, silently.
        let sloppy = crate::exception::catch_js_throw(|| {
            crate::object::property_ops::put_value::js_put_value_set(target, name, 1.0, target, 0)
        });
        assert_eq!(sloppy, Ok(1.0));
        let sloppy = crate::exception::catch_js_throw(|| {
            crate::object::layout_probe::perry_store_or_put(dir, host, key, hash, 2.0, 0)
        });
        assert_eq!(sloppy, Ok(2.0));
        let sloppy = crate::exception::catch_js_throw(|| {
            crate::value::js_dyn_index_set_strict(target, name, 3.0, 0)
        });
        assert_eq!(sloppy, Ok(3.0));
        // Strict: TypeError.
        for strict in [
            crate::exception::catch_js_throw(|| {
                crate::object::property_ops::put_value::js_put_value_set(
                    target, name, 1.0, target, 1,
                )
            }),
            crate::exception::catch_js_throw(|| {
                crate::object::layout_probe::perry_store_or_put(dir, host, key, hash, 2.0, 1)
            }),
            crate::exception::catch_js_throw(|| {
                crate::value::js_dyn_index_set_strict(target, name, 3.0, 1)
            }),
        ] {
            assert!(strict.is_err_and(is_type_error));
        }
        // js_object_set_field_by_name is the strict [[Set]] entry for every
        // receiver: an ordinary frozen object's rejected write throws there too.
        let obj = (host & POINTER_MASK) as *mut crate::object::ObjectHeader;
        let named = crate::exception::catch_js_throw(|| {
            crate::object::js_object_set_field_by_name(obj, key_ptr(key), 4.0)
        });
        assert!(named.is_err_and(is_type_error));
        assert_eq!(SETS.with(Cell::get), 7);
    });
}

#[test]
fn a_host_key_list_error_is_a_type_error_not_a_panic() {
    on_big_stack(|| unsafe {
        let host = host_object();
        let obj = (host & POINTER_MASK) as *const crate::object::ObjectHeader;
        let value = f64::from_bits(host);
        KEYS.with(|k| k.set(0));
        let keys = crate::exception::catch_js_throw(|| crate::object::js_object_keys(obj) as usize);
        assert!(keys.is_err_and(is_type_error));
        let values = crate::exception::catch_js_throw(|| {
            crate::object::js_object_values_value(value) as usize
        });
        assert!(values.is_err_and(is_type_error));
        KEYS.with(|k| k.set(1));
        let entries =
            crate::exception::catch_js_throw(|| crate::object::js_object_entries(obj) as usize);
        assert!(entries.is_err_and(is_type_error));
        let reflect = crate::exception::catch_js_throw(|| {
            crate::object::host_objects::own_keys(value, 0).map(f64::to_bits)
        });
        assert!(reflect.is_err_and(is_type_error));
        KEYS.with(|k| k.set(2));
        let thrown =
            crate::exception::catch_js_throw(|| crate::object::js_object_values(obj) as usize);
        assert_eq!(thrown, Err(42.0));
    });
}

#[path = "host_function_source_tests.rs"]
mod function_source;
#[path = "host_leaf_tests.rs"]
mod host_leaf_tests;
#[cfg(feature = "intl-namespace")]
#[path = "host_intl_auth_tests.rs"]
mod intl_auth;
