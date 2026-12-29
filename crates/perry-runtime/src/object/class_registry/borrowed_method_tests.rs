//! The evaluation a borrowed method names, and the frame an accessor body gets.

use super::borrowed_method::*;
use super::declarations::{ClassDeclaration, js_register_class_declaration};
use super::evaluation_heritage::{active_class_evaluation_value, push_active_class_evaluation};
use std::sync::atomic::Ordering;

const CAPTURES: u32 = 2;

fn declare(cid: u32) {
    let decl: &'static ClassDeclaration = Box::leak(Box::new(ClassDeclaration {
        flags: super::declarations::CLASS_DECL_INSTANCE_CAPTURES,
        ..ClassDeclaration::native(&[])
    }));
    let values = [10.0, 11.0];
    unsafe {
        js_register_class_declaration(cid, decl);
        crate::object::class_constructors::js_class_register_capture_values(
            cid,
            values.as_ptr(),
            CAPTURES as usize,
        );
    }
}

fn armed() -> u32 {
    PERRY_BORROWED_METHOD_ARMED.load(Ordering::Relaxed)
}

fn first_evaluation(cid: u32) -> f64 {
    crate::object::class_constructor_ref_value(cid)
}

fn instance(cid: u32) -> f64 {
    crate::value::js_nanbox_pointer(crate::object::js_object_alloc(cid, 0) as i64)
}

#[test]
fn a_foreign_receiver_reads_the_method_evaluation_once() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let cid = 0x6F60;
    declare(cid);
    let foreign = instance(cid + 1);
    arm_borrowed_method(cid, Some(first_evaluation(cid)), foreign);
    assert_eq!(armed(), 1);
    assert_eq!(js_borrowed_method_reads(cid, foreign), 1);
    assert_eq!(js_borrowed_method_reads(cid, instance(cid)), 0);
    assert_eq!(js_borrowed_method_reads(cid + 1, foreign), 0);
    assert_eq!(js_borrowed_method_capture(cid, 0), 10.0);
    assert_eq!(js_borrowed_method_reads(cid, foreign), 1);
    assert_eq!(js_borrowed_method_capture(cid, 1), 11.0);
    assert_eq!(js_borrowed_method_reads(cid, foreign), 0);
    assert_eq!(armed(), 0);
}

#[test]
fn an_instance_of_the_method_evaluation_reads_its_own_fields() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let cid = 0x6F62;
    declare(cid);
    arm_borrowed_method(cid, Some(first_evaluation(cid)), instance(cid));
    assert_eq!(armed(), 0);
}

/// The receiver is young when the call names it, and its body can collect
/// before the last read.
#[test]
fn the_named_receiver_follows_a_collection() {
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    crate::gc::gc_register_mutable_root_scanner(scan_borrowed_method_roots_mut);
    let cid = 0x6F63;
    declare(cid);
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(instance(cid + 1));
    arm_borrowed_method(cid, Some(first_evaluation(cid)), receiver.get_nanbox_f64());
    let before = receiver.get_nanbox_f64().to_bits();
    crate::gc::gc_collect_minor();
    let after = receiver.get_nanbox_f64();
    assert!(
        crate::gc::kept_in_place(before, after.to_bits()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(js_borrowed_method_reads(cid, after), 1);
}

/// An accessor that runs while a constructor of its class is active reads
/// `super` from its own evaluation, and leaves no frame behind.
#[test]
fn an_accessor_body_hides_the_evaluation_under_construction() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let cid = 0x6F64;
    declare(cid);
    let class = |_| {
        let object =
            crate::object::field_get_set::js_class_evaluation_object(cid, 6, 0, std::ptr::null());
        crate::value::js_nanbox_pointer(object)
    };
    let (own, outer) = (class(0), class(1));
    let active = || active_class_evaluation_value(cid);
    let _outer = push_active_class_evaluation(outer);
    let this = instance(cid);
    let seen = call_at_home(own, 0, this, |_| {
        assert_eq!(active().map(f64::to_bits), Some(own.to_bits()));
        let brand = crate::object::current_private_lexical_brand_value(cid);
        assert_eq!(brand.map(f64::to_bits), Some(own.to_bits()));
        7.0
    });
    assert_eq!(seen, 7.0);
    let home = crate::object::class_method_home_word(cid);
    call_at_home(home, 0, this, |_| {
        assert!(
            active().is_none(),
            "the first evaluation has no class object"
        );
        0.0
    });
    assert_eq!(active().map(f64::to_bits), Some(outer.to_bits()));
}
