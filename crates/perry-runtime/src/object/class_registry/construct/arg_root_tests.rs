//! A runtime `new` of a class reference or a class-expression value roots the
//! caller's arguments at its entry. The birth allocation (and a Proxy
//! newTarget's `prototype` get) sit between the entry and the constructor
//! replay, so the replay must get each argument where it is after them, not
//! where the caller's buffer says it was.
//!
//! Each case arms the named collection point after the birth, then checks the
//! constructor received the post-collection address. The sabotage run turns
//! the entry's root view back into the raw buffer: it must be wrong.

use super::*;
use crate::gc::RuntimeHandleScope;
use std::cell::RefCell;

crate::perry_thread_local! {
    static SEEN: RefCell<Vec<u64>> = RefCell::new(Vec::new());
}

fn seen() -> Vec<u64> {
    SEEN.with(|seen| std::mem::take(&mut *seen.borrow_mut()))
}

extern "C" fn record_constructor_args(_this: f64, a0: f64, a1: f64) -> f64 {
    SEEN.with(|seen| seen.borrow_mut().extend([a0.to_bits(), a1.to_bits()]));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

struct MovingGc {
    _nursery: crate::gc::CopyingNurseryTestGuard,
    _triggers: crate::gc::GcTriggerThresholdTestGuard,
    _evacuate: crate::gc::knob_overrides::ForcedEvacuationTestGuard,
    _poison: crate::arena::ProtectionModeGuard,
}

fn moving_gc() -> MovingGc {
    let guards = MovingGc {
        _nursery: crate::gc::CopyingNurseryTestGuard::new(0),
        _triggers: crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers(),
        _evacuate: crate::gc::knob_overrides::ForcedEvacuationTestGuard::on(),
        _poison: crate::arena::ProtectionModeGuard::set(
            crate::arena::FromSpaceProtection::PoisonOnly,
        ),
    };
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    guards
}

fn heap_string(bytes: &[u8]) -> f64 {
    let s = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    crate::value::js_nanbox_string(s as i64)
}

/// `construct(args)` with a collection point armed at `site`: the bits the
/// constructor got for its first argument, and that argument's bits after.
fn run(site: &'static str, sabotage: bool, construct: impl Fn(&[f64])) -> (Vec<u64>, u64) {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();
    let first = scope.root_nanbox_f64(heap_string(b"a constructor argument on the heap"));
    let before = first.get_nanbox_f64().to_bits();
    let args = [first.get_nanbox_f64(), 7.0];
    let _ = seen();
    crate::gc::arm_collection_point(site);
    {
        let _raw = sabotage.then(crate::gc::RawArgsSabotage::on);
        construct(&args);
    }
    let after = first.get_nanbox_f64().to_bits();
    assert_ne!(after, before, "premise: the argument moved");
    (seen(), after)
}

fn check(site: &'static str, construct: impl Fn(&[f64])) {
    let (got, now) = run(site, false, &construct);
    assert_eq!(got, vec![now, 7.0f64.to_bits()], "{site}");
    let (got, now) = run(site, true, &construct);
    assert_eq!(got.len(), 2, "{site}: the sabotaged replay ran");
    assert_ne!(got[0], now, "{site}: the raw buffer must be stale here");
}

#[test]
fn class_ref_construct_replays_with_the_arguments_after_the_birth() {
    let cid: u32 = 0x6f41;
    let code = record_constructor_args as *const () as usize;
    unsafe {
        crate::object::class_constructors::js_register_class_constructor(
            cid as i64,
            code as i64,
            2,
            0,
        )
    };
    check("construct.class_ref.birth", |args| unsafe {
        construct_registered_class_ref_entry(
            cid,
            cid,
            f64::from_bits(crate::value::TAG_UNDEFINED),
            args.as_ptr(),
            args.len(),
            Some((code, 2, 0)),
        );
    });
}

#[test]
fn class_object_construct_replays_with_the_arguments_after_the_birth() {
    let cid: u32 = 0x6f42;
    let code = record_constructor_args as *const () as usize;
    unsafe {
        crate::object::class_constructors::js_register_class_constructor(
            cid as i64,
            code as i64,
            2,
            0,
        )
    };
    check("construct.class_object.birth", |args| {
        let scope = RuntimeHandleScope::new();
        let class = scope.root_raw_mut_ptr(crate::object::js_object_alloc(cid, 0));
        let class =
            class.with_mut_ptr::<ObjectHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64));
        let class = scope.root_nanbox_f64(class);
        unsafe {
            construct_class_object_entry(
                class.get_nanbox_f64(),
                args.as_ptr(),
                args.len(),
                class.get_nanbox_f64(),
                Some((code, 2, 0)),
                None,
            );
        }
    });
}
