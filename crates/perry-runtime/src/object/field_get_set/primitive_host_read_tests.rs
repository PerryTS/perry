//! A Number or Boolean base on a native host reads the host realm's wrapper
//! prototype (ECMA-262 GetValue: ToObject, the primitive stays the receiver).
//! The runtime realm's lazy %Number% / %Boolean% is never asked: under a host
//! global it is not populated, so it names no prototype, and asking it threw
//! `Reflect.get called on non-object` for `(3).editorTypeId` (M13 PerryCode
//! workbench module init).
//!
//! Every test runs in its own child process on a fresh thread with the test
//! host heap: the host providers are installed once per process.
use crate::object::host_objects::HostObjectResult;
use crate::value::{JSValue, TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED};
use std::cell::Cell;

const STRING: u32 = 25;
const NUMBER: u32 = 29;
const BOOLEAN: u32 = 56;

crate::perry_thread_local! {
    static HOST_GLOBAL: Cell<u64> = const { Cell::new(TAG_UNDEFINED) };
    /// %String.prototype%, %Number.prototype%, %Boolean.prototype% of the host realm.
    static PROTOS: Cell<[u64; 3]> = const { Cell::new([TAG_UNDEFINED; 3]) };
}

fn key(name: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

extern "C" fn host_get_undefined(_: u64, _: u64, _: u64) -> HostObjectResult {
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits: TAG_UNDEFINED,
    }
}

extern "C" fn host_global() -> HostObjectResult {
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits: HOST_GLOBAL.with(Cell::get),
    }
}

/// The host's current-realm intrinsic provider.
extern "C" fn current(family: u32) -> HostObjectResult {
    let protos = PROTOS.with(Cell::get);
    let bits = match family {
        STRING => protos[0],
        NUMBER => protos[1],
        BOOLEAN => protos[2],
        _ => TAG_UNDEFINED,
    };
    HostObjectResult {
        status: 0,
        reserved: 0,
        bits,
    }
}

fn run_child(name: &str) -> bool {
    const CHILD: &str = "PERRY_PRIMGET_CHILD";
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

/// A host prototype: an ordinary object off the null chain whose `tag` is `tag`.
fn host_prototype(tag: f64) -> u64 {
    let obj = crate::object::js_object_alloc(0, 0);
    crate::object::prototype_chain::object_set_static_prototype(obj as usize, TAG_NULL);
    crate::object::js_object_set_field_by_name(obj, key("tag"), tag);
    crate::value::js_nanbox_pointer(obj as i64).to_bits()
}

/// `(3).editorTypeId`, `(0.5).editorTypeId`, `true.editorTypeId` and
/// `false.editorTypeId` are `undefined`; `(3).tag` and `true.tag` come from
/// the host realm's %Number.prototype% and %Boolean.prototype%.
#[test]
fn a_primitive_base_on_a_host_reads_the_host_realm_prototype() {
    if run_child(
        "object::field_get_set::primitive_host_read_tests::a_primitive_base_on_a_host_reads_the_host_realm_prototype",
    ) {
        return;
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            crate::gc::install_test_host();
            let _ = crate::object::ensure_object_intrinsics();
            let scope = crate::gc::RuntimeHandleScope::new();
            // The host's global is `globalThis`, as in Feather: the runtime
            // realm is never populated.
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
            let string = scope.root_nanbox_u64(host_prototype(1.0));
            let number = scope.root_nanbox_u64(host_prototype(2.0));
            let boolean = scope.root_nanbox_u64(host_prototype(3.0));
            PROTOS.with(|p| {
                p.set([
                    string.get_nanbox_u64(),
                    number.get_nanbox_u64(),
                    boolean.get_nanbox_u64(),
                ])
            });
            assert!(
                crate::object::global_this::host_string_intrinsics::perry_host_current_string_intrinsic_install_v1(
                    current
                )
            );
            let read = |base: u64, name: &str| {
                super::js_object_get_field_nonptr(base as i64, key(name), 0).to_bits()
            };
            for base in [
                3.0f64.to_bits(),
                0.5f64.to_bits(),
                TAG_TRUE,
                TAG_FALSE,
            ] {
                assert!(
                    JSValue::from_bits(read(base, "editorTypeId")).is_undefined(),
                    "{base:#x}.editorTypeId"
                );
            }
            assert_eq!(f64::from_bits(read(3.0f64.to_bits(), "tag")), 2.0, "(3).tag");
            assert_eq!(f64::from_bits(read(TAG_TRUE, "tag")), 3.0, "true.tag");
        })
        .unwrap()
        .join()
        .unwrap();
}
