//! LAZYRESTORE: a lazy family on a native host is born in the thread's
//! runtime realm, once, and stays born across an image restart.
//!
//! Under a native host `globalThis` is the host's global, and the core entry
//! a two-phase program links (`js_get_global_core`) answers it. The runtime
//! realm (`THREAD_GLOBAL_THIS`, the realm whose setup bound every lazy
//! family's constructor) still exists. A birth that took the host's global as
//! its realm global was classified as another realm's (R-V) and recorded
//! nothing: the family was born again at every observation and its intrinsic
//! cells stayed 0. While a published host realm bound the thread's Array row
//! nobody noticed; after the image restart ended that realm the row resolved
//! through the runtime realm's entry, which was 0, so an array whose default
//! prototype is the row inherited nothing (PerryCode S7 reload: "value is
//! not a function" in workbench.js, "Reflect.apply target is not callable"
//! in the preload).
//!
//! Each test runs in its own child process on a fresh thread with the test
//! host heap: the host providers are installed once per process.
use crate::object::host_objects::HostObjectResult;
use crate::object::BuiltinConstructorIdentity as Id;
use crate::value::TAG_UNDEFINED;
use std::cell::Cell;

crate::perry_thread_local! {
    static HOST_GLOBAL: Cell<u64> = const { Cell::new(TAG_UNDEFINED) };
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

fn run_child(name: &str) -> bool {
    const CHILD: &str = "PERRY_LAZYRESTORE_CHILD";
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

/// The host as Feather runs it: the runtime realm's core exists (a two-phase
/// program), then the host's global is `globalThis`.
fn host_with_core_realm(scope: &crate::gc::RuntimeHandleScope) {
    crate::gc::install_test_host();
    let _ = crate::object::ensure_object_intrinsics();
    let _ = super::super::fetch_globals::core_realm_for_test();
    assert!(
        crate::object::host_objects::perry_host_object_install_get_v2(Some(host_get_undefined))
    );
    let global = scope.root_nanbox_u64(crate::object::host_objects::perry_host_object_new_v1());
    HOST_GLOBAL.with(|g| g.set(global.get_nanbox_u64()));
    assert!(crate::object::host_global::perry_host_global_install_v1(
        Some(host_global)
    ));
    assert!(crate::object::host_global::current().is_some());
}

/// The lazy families are born once, in the runtime realm, under a host
/// global; after the image restart (which ends the host realm and unbinds
/// the Array row) an array whose default prototype is the row still finds
/// `push`, and Reflect.apply's callable check holds for it.
#[test]
fn a_lazy_family_born_under_a_host_global_stays_born_across_restart() {
    if run_child(
        "object::global_this::populate::lazy_host_birth_tests::a_lazy_family_born_under_a_host_global_stays_born_across_restart",
    ) {
        return;
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let scope = crate::gc::RuntimeHandleScope::new();
            host_with_core_realm(&scope);
            let mut failures: Vec<String> = Vec::new();
            // The host publishes its realm (an Array exotic %Array.prototype%,
            // every other family withdrawn): the agent slots are its own.
            use crate::object::builtin_proto::{BuiltinProto, FAMILIES};
            let host_array = crate::array::js_array_alloc(0);
            let host_array = scope.root_nanbox_u64(
                crate::value::js_nanbox_pointer(host_array as i64).to_bits(),
            );
            let mut words = [0u64; FAMILIES];
            words[BuiltinProto::Array as usize] = host_array.get_nanbox_u64();
            let published = unsafe {
                crate::object::builtin_proto_host::perry_host_realm_publish_pristine_v1(
                    words.as_ptr(),
                    FAMILIES as u32,
                )
            };
            assert_eq!(published, 1);
            let slot = |family: BuiltinProto| crate::agent_ptrs::intrinsic_proto(family as usize) as usize;
            let host_slots = [slot(BuiltinProto::Array), slot(BuiltinProto::Map), slot(BuiltinProto::Date)];
            for (id, name) in [(Id::Array, "Array"), (Id::Map, "Map"), (Id::Date, "Date")] {
                let first = crate::array::intrinsic_prototype_addr(id);
                let second = crate::array::intrinsic_prototype_addr(id);
                if first == 0 {
                    failures.push(format!("{name}: no intrinsic prototype after its birth under the host global"));
                } else if first != second {
                    failures.push(format!("{name}: born again ({first:#x} then {second:#x})"));
                }
                if crate::array::intrinsic_constructor_addr_if_bound(id) == 0 {
                    failures.push(format!("{name}: constructor unbound"));
                }
            }
            let after_births = [slot(BuiltinProto::Array), slot(BuiltinProto::Map), slot(BuiltinProto::Date)];
            if after_births != host_slots {
                failures.push(format!("a runtime birth replaced the host realm's agent slots: {host_slots:x?} -> {after_births:x?}"));
            }
            let born_array = crate::array::intrinsic_prototype_addr(Id::Array);
            // An array whose default [[Prototype]] is the thread realm's Array
            // row (born while a published realm bound the row).
            let array = crate::array::js_array_alloc(0);
            unsafe {
                let header = (array as *mut u8).sub(crate::gc::GC_HEADER_SIZE)
                    as *mut crate::gc::GcHeader;
                (*header)._reserved &= !crate::gc::GC_ARRAY_CUSTOM_PROTO;
            }
            let array = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(array as i64));
            // The host's restore: the image restart ends the host realm.
            crate::image_restart::perry_image_restart_v1();
            let row = crate::array::array_prototype_addr();
            if row == 0 {
                failures.push("after restart: the Array row resolves to 0".to_string());
            } else if born_array != 0 && row != born_array {
                failures.push(format!("after restart: the Array row {row:#x} is not the born %Array.prototype% {born_array:#x}"));
            }
            // The next document's realm withdraws (Feather: a second realm on
            // the thread); a family born now leaves the patched slot alone.
            crate::object::builtin_proto_host::perry_host_realm_withdraw_pristine_v1();
            let withdrawn = slot(BuiltinProto::Set);
            if crate::array::intrinsic_prototype_addr(Id::Set) == 0 {
                failures.push("Set: no intrinsic prototype after its birth under the host global".to_string());
            }
            if slot(BuiltinProto::Set) != withdrawn {
                failures.push("a runtime birth replaced a withdrawn agent slot (Set)".to_string());
            }
            let after = crate::array::intrinsic_prototype_addr(Id::Array);
            if born_array != 0 && after != born_array {
                failures.push(format!("after restart: Array born again ({born_array:#x} then {after:#x})"));
            }
            let key = crate::value::js_nanbox_string(
                crate::string::js_string_from_bytes(b"push".as_ptr(), 4) as i64,
            );
            let push = crate::value::js_dyn_index_get(array.get_nanbox_f64(), key);
            if !crate::collection_iter::is_callable(push) {
                failures.push(format!("after restart: [].push is not callable ({:#x})", push.to_bits()));
            }
            let selected = crate::exception::catch_js_throw(|| unsafe {
                crate::object::builtin_proto::redirect_call(
                    array.get_nanbox_f64(),
                    b"push",
                    std::ptr::null(),
                    0,
                )
            });
            match selected {
                Ok(None) => {}
                Ok(Some(_)) => failures.push("after restart: [].push is not the builtin".to_string()),
                Err(thrown) => failures.push(format!("after restart: [].push() threw {:#x}", thrown.to_bits())),
            }
            for failure in &failures {
                eprintln!("LAZYRESTORE-FAIL {failure}");
            }
            assert!(failures.is_empty(), "{} failures", failures.len());
        })
        .unwrap()
        .join()
        .unwrap();
}
