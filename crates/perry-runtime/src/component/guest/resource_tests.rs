use super::*;

#[path = "resource_cleanup_tests.rs"]
mod cleanup_tests;
#[path = "resource_loan_tests.rs"]
mod loan_tests;
#[path = "resource_scope_tests.rs"]
mod scope_tests;

struct Registry<'a> {
    global: crate::gc::RuntimeHandle<'a>,
    previous: crate::gc::RuntimeHandle<'a>,
}
impl<'a> Registry<'a> {
    fn new(scope: &'a RuntimeHandleScope) -> Self {
        let global = scope.root_nanbox_f64(crate::object::js_get_global_this());
        let previous = scope.root_nanbox_f64(super::super::maybe_registry());
        let registry = scope.root_nanbox_f64(context::publish(serde_json::json!({}), undefined()));
        unsafe {
            bag::store(
                object_pointer(global.get_nanbox_f64()).unwrap() as usize,
                bag::COMPONENT_GUEST,
                registry.get_nanbox_f64(),
            );
        }
        Self { global, previous }
    }
}
impl Drop for Registry<'_> {
    fn drop(&mut self) {
        unsafe {
            bag::store(
                object_pointer(self.global.get_nanbox_f64()).unwrap() as usize,
                bag::COMPONENT_GUEST,
                self.previous.get_nanbox_f64(),
            );
        }
    }
}
fn owned(frame: &mut Frame, ty: u32, handle: u32) -> u32 {
    let value = wrap(ty, handle, 0, true, undefined(), undefined());
    frame.add(value)
}

#[test]
fn duplicate_transfer_fails_without_consuming_the_first_owner() {
    let scope = RuntimeHandleScope::new();
    let _registry = Registry::new(&scope);
    let resource = scope.root_nanbox_f64(undefined());
    let mut frame = Frame::allocate_guest_frame();
    let slot = owned(&mut frame, 4, 11);
    assert_eq!(frame.guard(|f| lower(f, slot, 4, true, false)), 11);
    // A second reference can come from a different argument or nested list.
    let alias = frame.add(frame.get(slot));
    frame.guard(|f| lower(f, alias, 4, true, false));
    assert!(frame.error().is_some());
    frame.guard(commit);
    assert_eq!(get(data(frame.get(slot)), STATE), OWNED);
    // Abandoning the failed call does not consume ownership either.
    resource.set_nanbox_f64(frame.get(slot));
    drop(frame);
    let mut retry = Frame::allocate_guest_frame();
    let slot = retry.add(resource.get_nanbox_f64());
    assert_eq!(retry.guard(|f| lower(f, slot, 4, true, false)), 11);
    retry.guard(commit);
    assert!(retry.error().is_none());
    assert_eq!(get(data(retry.get(slot)), STATE), TRANSFERRED);
    retry.guard(|f| lower(f, slot, 4, true, false));
    assert!(retry.error().is_some());
}

#[test]
fn own_and_borrow_aliases_are_rejected_in_either_argument_order() {
    let scope = RuntimeHandleScope::new();
    let _registry = Registry::new(&scope);
    for own_first in [false, true] {
        let mut frame = Frame::allocate_guest_frame();
        let slot = owned(&mut frame, 4, 7);
        let borrowed = wrap(4, 7, 0, false, undefined(), frame.get(slot));
        let borrowed = frame.add(borrowed);
        if own_first {
            frame.guard(|f| lower(f, slot, 4, true, false));
            frame.guard(|f| lower(f, borrowed, 4, false, false));
        } else {
            frame.guard(|f| lower(f, borrowed, 4, false, false));
            frame.guard(|f| lower(f, slot, 4, true, false));
        }
        assert!(frame.error().is_some());
        assert_eq!(get(data(frame.get(slot)), STATE), OWNED);
    }
}

#[test]
fn escaped_borrow_expires_and_owned_lift_survives_frame_exit() {
    let scope = RuntimeHandleScope::new();
    let _registry = Registry::new(&scope);
    let borrowed = scope.root_nanbox_f64(undefined());
    let owned = scope.root_nanbox_f64(undefined());
    let mut frame = Frame::allocate_guest_frame();
    let lifetime = frame.lifetime();
    borrowed.set_nanbox_f64(wrap(4, 7, 0, false, lifetime, undefined()));
    owned.set_nanbox_f64(wrap(4, 8, 0, true, undefined(), undefined()));
    live(borrowed.get_nanbox_f64());
    drop(frame);
    assert!(crate::exception::catch_js_throw(|| live(borrowed.get_nanbox_f64())).is_err());
    assert_eq!(get(live(owned.get_nanbox_f64()), HANDLE), 8.0);
}

#[test]
fn all_transfers_are_revalidated_before_any_owner_is_consumed() {
    let scope = RuntimeHandleScope::new();
    let _registry = Registry::new(&scope);
    let mut frame = Frame::allocate_guest_frame();
    let a = owned(&mut frame, 4, 7);
    let b = owned(&mut frame, 4, 8);
    frame.guard(|f| lower(f, a, 4, true, false));
    frame.guard(|f| lower(f, b, 4, true, false));
    // Model a later argument getter disposing an earlier staged resource.
    set(data(frame.get(b)), STATE, DISPOSED);
    frame.guard(commit);
    assert!(frame.error().is_some());
    assert_eq!(get(data(frame.get(a)), STATE), OWNED);
}

#[test]
fn private_capabilities_reject_forgery_wrong_types_and_cross_instance_use() {
    let scope = RuntimeHandleScope::new();
    let _registry = Registry::new(&scope);
    let mut frame = Frame::allocate_guest_frame();
    let slot = owned(&mut frame, 4, 7);
    frame.guard(|f| lower(f, slot, 5, true, false));
    assert!(frame.error().is_some());
    assert_eq!(get(data(frame.get(slot)), STATE), OWNED);
    let forged = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::object::js_object_alloc(0, 0) as i64,
    ));
    set_field(forged.get_nanbox_f64(), b"handle", 7.0);
    set_field(forged.get_nanbox_f64(), b"type", 4.0);
    assert!(crate::exception::catch_js_throw(|| live(forged.get_nanbox_f64())).is_err());
    let _other = Registry::new(&scope);
    assert!(crate::exception::catch_js_throw(|| live(frame.get(slot))).is_err());
}

per_test_global! {
    static DROPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
}
extern "C-unwind" fn payload_drop(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    payload: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let payload = scope.root_nanbox_f64(payload);
    crate::gc::gc_collect_minor();
    assert_eq!(
        string(field(payload.get_nanbox_f64(), b"label")),
        "rooted payload 🌍"
    );
    DROPS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    undefined()
}
extern "C-unwind" fn payload_drop_throw(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    crate::gc::gc_collect_minor();
    DROPS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    crate::exception::test_throw(value.get_nanbox_f64())
}

unsafe extern "C" fn fake_resource(
    pointer: *mut c_void,
    ty: u32,
    operation: u32,
    value: u32,
) -> u32 {
    if operation == 0 {
        return value + 1000;
    }
    payload::perry_component_frame_resource_destroy(pointer, ty, value - 1000);
    0
}
unsafe extern "C" fn no_import(_: *mut c_void, _: u32, _: u32, _: u32) -> u32 {
    0
}
