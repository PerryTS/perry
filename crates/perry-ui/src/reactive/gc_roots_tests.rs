//! A value only perry-ui holds survives a full collection once the scanner is
//! registered. Each `WeakRef` probe lives in the runtime's own state registry,
//! so the probe outlives the collection whatever perry-ui roots.

use super::*;
use crate::ensure_gc_scanner_registered;
use perry_ffi::alloc_string;

const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;

unsafe extern "C" {
    fn js_gc_collect();
    fn js_gc_stats(collections: *mut u64, freed: *mut u64, pause_us: *mut u64);
    fn js_weakref_new(target: f64) -> *mut std::ffi::c_void;
    fn js_weakref_deref(weakref: f64) -> f64;
    fn js_state_init(id: f64, initial: f64);
    fn js_state_get(id: f64) -> f64;
}

fn string_value(text: &str) -> f64 {
    f64::from_bits(STRING_TAG | alloc_string(text).as_raw() as u64)
}

fn array(items: &[f64]) -> f64 {
    let mut arr = unsafe { perry_ffi::js_array_alloc(items.len() as u32) };
    for item in items {
        arr =
            unsafe { perry_ffi::js_array_push(arr, perry_ffi::JsValue::from_bits(item.to_bits())) };
    }
    f64::from_bits(POINTER_TAG | arr as u64)
}

fn collections() -> u64 {
    let mut count = 0;
    unsafe { js_gc_stats(&mut count, std::ptr::null_mut(), std::ptr::null_mut()) };
    count
}

/// Allocates an array, lets `hold` keep it (or not), and parks a weak probe of
/// it in the runtime registry under `probe`.
#[inline(never)]
fn allocate(probe: &str, hold: impl FnOnce(f64)) {
    let target = array(&[1.0, 2.0, 3.0]);
    hold(target);
    let weak = f64::from_bits(POINTER_TAG | unsafe { js_weakref_new(target) } as u64);
    unsafe { js_state_init(string_value(probe), weak) };
}

fn probe_is_live(probe: &str) -> bool {
    let weak = unsafe { js_state_get(string_value(probe)) };
    unsafe { js_weakref_deref(weak) }.to_bits() != perry_ffi::JsValue::UNDEFINED.bits()
}

#[test]
fn a_value_only_perry_ui_holds_survives_a_collection() {
    ensure_gc_scanner_registered();
    let mut held = 0;
    allocate("held", |value| held = state_create(value));
    allocate("control", |_| {});
    let before = collections();
    unsafe { js_gc_collect() };
    unsafe { js_gc_collect() };
    assert!(collections() >= before + 2, "the collections did not run");
    assert!(
        !probe_is_live("control"),
        "an unheld array outlived the collection"
    );
    assert!(
        probe_is_live("held"),
        "perry-ui's state value was collected"
    );
    let value = state_get(held);
    let array =
        perry_ffi::JsValue::from_bits(value.to_bits()).as_pointer::<perry_ffi::ArrayHeader>();
    assert_eq!(unsafe { perry_ffi::js_array_length(array) }, 3);
}

/// Each thread has a heap and a scanner list of its own.
#[test]
fn each_thread_registers_its_own_scanner() {
    ensure_gc_scanner_registered();
    std::thread::spawn(a_value_only_perry_ui_holds_survives_a_collection)
        .join()
        .expect("the second thread finishes");
}

/// Asserts, on a fresh thread where nothing has registered a scanner, that a
/// value only `hold` keeps survives a collection.
pub(crate) fn survives(hold: fn(f64)) {
    std::thread::spawn(move || {
        allocate("held", hold);
        allocate("control", |_| {});
        let before = collections();
        unsafe { js_gc_collect() };
        unsafe { js_gc_collect() };
        assert!(collections() >= before + 2, "the collections did not run");
        assert!(!probe_is_live("control"), "the control was not collected");
        assert!(probe_is_live("held"), "the value was collected");
    })
    .join()
    .expect("the value perry-ui keeps survives");
}

/// A program makes its states and key handlers before it opens a window, and
/// no backend has registered the scanner then.
#[test]
fn a_state_made_before_the_window_survives() {
    survives(|value| {
        state_create(value);
    });
}

#[test]
fn a_key_down_handler_set_before_the_window_survives() {
    survives(|value| crate::key_dispatch::set_on_key_down(7, value));
}

#[test]
fn a_key_up_handler_set_before_the_window_survives() {
    survives(|value| crate::key_dispatch::set_on_key_up(7, value));
}
