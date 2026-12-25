//! #11286: the handle dispatch-extension tables must hold every registrant.
//!
//! A fifth registrant must not evict the fourth. Five crates
//! register a method extension (perry-ext-http's server and client halves,
//! perry-ext-net, perry-ext-ws, perry-ext-nodemailer), so a program linking
//! all of them must keep their dynamic dispatch whatever the first-use order.

use super::*;
use std::sync::atomic::AtomicU64;

/// Handle ids no other runtime test or real registry hands out, so these
/// test-only extensions decline everything else and stay inert in the
/// process-global tables after the test finishes.
const BASE: i64 = 0x0011_2860_0000;
/// More registrants than the old fixed capacity (4), with headroom.
const N: i64 = 9;

unsafe extern "C" fn method_ext<const K: i64>(
    handle: i64,
    _name_ptr: *const u8,
    _name_len: usize,
    _args_ptr: *const f64,
    _args_len: usize,
    out: *mut f64,
) -> i32 {
    if handle != BASE + K {
        return 0;
    }
    *out = (100 + K) as f64;
    1
}

unsafe extern "C" fn property_ext<const K: i64>(
    handle: i64,
    _name_ptr: *const u8,
    _name_len: usize,
    out: *mut f64,
) -> i32 {
    if handle != BASE + K {
        return 0;
    }
    *out = (200 + K) as f64;
    1
}

per_test_global! {
    // Per test thread, so no sibling test can observe or disturb it.
    static SET_HITS: [AtomicU64; N as usize] = [const { AtomicU64::new(0) }; N as usize];
}

unsafe extern "C" fn property_set_ext<const K: i64>(
    handle: i64,
    _name_ptr: *const u8,
    _name_len: usize,
    value: f64,
) -> i32 {
    if handle != BASE + K {
        return 0;
    }
    SET_HITS[K as usize].store(value.to_bits(), Ordering::Release);
    1
}

macro_rules! for_each_k {
    ($m:ident: $t:ty) => {{
        let fns: [$t; N as usize] = [
            $m::<0>, $m::<1>, $m::<2>, $m::<3>, $m::<4>, $m::<5>, $m::<6>, $m::<7>, $m::<8>,
        ];
        fns
    }};
}

#[test]
fn extension_table_keeps_every_registrant_in_order() {
    let table = ExtensionTable::new();
    assert!(table.is_empty());
    assert!(table.snapshot().is_empty());
    let fns: Vec<*mut ()> = for_each_k!(method_ext: HandleMethodDispatchExtensionFn)
        .iter()
        .map(|&f| f as *mut ())
        .collect();
    for &f in &fns {
        table.register(f);
    }
    // Re-registering is idempotent and never displaces anything.
    table.register(fns[0]);
    table.register(fns[N as usize - 1]);
    table.register(ptr::null_mut());
    assert_eq!(
        table.snapshot(),
        fns,
        "registration order is dispatch order"
    );
    assert!(!table.is_empty());
}

#[test]
fn global_tables_dispatch_to_more_than_four_extensions() {
    let methods = for_each_k!(method_ext: HandleMethodDispatchExtensionFn);
    let props = for_each_k!(property_ext: HandlePropertyDispatchExtensionFn);
    let sets = for_each_k!(property_set_ext: HandlePropertySetDispatchExtensionFn);
    for k in 0..N as usize {
        unsafe {
            js_register_handle_method_dispatch_extension(methods[k]);
            js_register_handle_property_dispatch_extension(props[k]);
            js_register_handle_property_set_dispatch_extension(sets[k]);
        }
    }
    let method = handle_method_dispatch().expect("method extensions registered");
    let property = handle_property_dispatch().expect("property extensions registered");
    let set = handle_property_set_dispatch().expect("property-set extensions registered");
    let name = b"probe";
    for k in 0..N {
        let handle = BASE + k;
        // Every registrant must answer for its own handle.
        let v = unsafe { method(handle, name.as_ptr(), name.len(), ptr::null(), 0) };
        assert_eq!(v, (100 + k) as f64, "method extension #{k} lost");
        let v = unsafe { property(handle, name.as_ptr(), name.len()) };
        assert_eq!(v, (200 + k) as f64, "property extension #{k} lost");
        let value = (300 + k) as f64;
        unsafe { set(handle, name.as_ptr(), name.len(), value) };
        assert_eq!(
            SET_HITS[k as usize].load(Ordering::Acquire),
            value.to_bits(),
            "property-set extension #{k} lost"
        );
    }
}

unsafe extern "C" fn one_member_ext(
    handle: i64,
    name_ptr: *const u8,
    name_len: usize,
    out: *mut f64,
) -> i32 {
    if handle != BASE + N || std::slice::from_raw_parts(name_ptr, name_len) != b"extra" {
        return 0;
    }
    *out = 1.0;
    1
}

unsafe extern "C" fn always_missing(_: i64, _: *const u8, _: usize) -> i32 {
    1
}

#[test]
fn a_member_an_extension_gives_is_not_missing() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe { js_register_handle_property_dispatch_extension(one_member_ext) };
    let before = HANDLE_METHOD_MISSING_PTR.swap(always_missing as *mut (), Ordering::AcqRel);
    let lacks = |name| unsafe { handle_lacks_method(BASE + N, name) };
    let (extra, nope) = (lacks("extra"), lacks("nope"));
    HANDLE_METHOD_MISSING_PTR.store(before, Ordering::Release);
    assert!(!extra, "the extension gives it");
    assert!(nope);
}

per_test_global! {
    // The name the probe was asked for after the call, empty when it was not.
    static ASKED: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
}

unsafe extern "C" fn collecting_ext(
    handle: i64,
    _: *const u8,
    _: usize,
    _: *const f64,
    _: usize,
    out: *mut f64,
) -> i32 {
    if handle == BASE + N + 2 {
        *out = f64::from_bits(TAG_UNDEFINED);
        return 1;
    }
    if handle != BASE + N + 1 {
        return 0;
    }
    crate::gc::gc_collect_minor();
    *out = f64::from_bits(perry_abi::HANDLE_METHOD_NOT_RUN);
    1
}

unsafe extern "C" fn records_the_name(_: i64, name_ptr: *const u8, name_len: usize) -> i32 {
    *ASKED.lock().unwrap() = std::slice::from_raw_parts(name_ptr, name_len).to_vec();
    0
}

/// The name of a call can be the bytes of a heap string that nothing else
/// holds, and the method can collect: the question asked after the call is
/// about the same name (#17631).
#[test]
fn a_name_read_from_a_heap_string_survives_the_method() {
    use crate::object::native_call_method::{class_holder::MethodKey, handle_methods};
    const NAME: &str = "aMethodNameBuiltAtRunTime";
    // The nursery guard already holds the global side-table lock.
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuate = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
    let _poison =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    unsafe { js_register_handle_method_dispatch_extension(collecting_ext) };
    let before = HANDLE_METHOD_MISSING_PTR.swap(records_the_name as *mut (), Ordering::AcqRel);
    let result = unsafe {
        let string = crate::string::js_string_from_bytes(NAME.as_ptr(), NAME.len() as u32);
        let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(
            crate::string::string_data(string),
            NAME.len(),
        ));
        handle_methods::dispatch_handle_native_method(
            (BASE + N + 1) as usize,
            f64::from_bits(TAG_UNDEFINED),
            name,
            Some(&MethodKey::bytes(name.as_bytes())),
            ptr::null(),
            0,
        )
    };
    assert_eq!(result.to_bits(), TAG_UNDEFINED);
    let asked = std::mem::take(&mut *ASKED.lock().unwrap());
    assert_eq!(std::str::from_utf8(&asked), Ok(NAME));

    // A method that ran and returned `undefined` is not looked up.
    let result = unsafe {
        handle_methods::dispatch_handle_native_method(
            (BASE + N + 2) as usize,
            f64::from_bits(TAG_UNDEFINED),
            NAME,
            Some(&MethodKey::bytes(NAME.as_bytes())),
            ptr::null(),
            0,
        )
    };
    HANDLE_METHOD_MISSING_PTR.store(before, Ordering::Release);
    assert_eq!(result.to_bits(), TAG_UNDEFINED);
    assert!(ASKED.lock().unwrap().is_empty());
}
