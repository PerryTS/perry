use super::*;

fn old_array_key() -> f64 {
    let arr = crate::arena::arena_alloc_gc_old(
        std::mem::size_of::<crate::array::ArrayHeader>(),
        std::mem::align_of::<crate::array::ArrayHeader>(),
        GC_TYPE_ARRAY,
    ) as *mut crate::array::ArrayHeader;
    unsafe {
        (*arr).length = 0;
        (*arr).capacity = 0;
    }
    f64::from_bits(ptr_bits(arr as usize))
}

#[test]
fn set_key_identity_moves_with_the_key_metadata() {
    check_owned_key_identity();
}

fn check_owned_key_identity() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let set = crate::set::js_set_alloc(16);
    for i in 0..9 {
        crate::set::js_set_add(set, i as f64);
    }
    let owner = crate::object::js_object_alloc(0, 0);
    crate::set::js_set_add(set, f64::from_bits(ptr_bits(owner as usize)));
    let identity = unsafe { crate::set::test_key_identity(owner as usize) }.unwrap();
    js_shadow_slot_set(0, ptr_bits(set as usize));
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    let set = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::set::SetHeader;
    let key = crate::set::js_set_value_at(set, 9);
    let moved = (key.to_bits() & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(moved, owner as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        unsafe { crate::set::test_key_identity(moved) },
        Some(identity)
    );
    assert_eq!(crate::set::js_set_has(set, key), 1);
    let fresh = crate::object::js_object_alloc(0, 0) as usize;
    assert!(unsafe { crate::set::test_key_identity(fresh) }.is_none());
}
