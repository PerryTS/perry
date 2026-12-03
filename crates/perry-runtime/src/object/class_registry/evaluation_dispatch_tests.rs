//! Dispatch between evaluations of one class expression: every evaluation
//! owns its prototype and its members, whichever evaluation names the other.

fn register(cid: u32, name: &[u8]) {
    {
        let mut guard = crate::object::REGISTERED_CLASS_IDS.write().unwrap();
        guard
            .get_or_insert_with(crate::fast_hash::new_ptr_hash_set)
            .insert(cid);
    }
    unsafe {
        crate::object::js_register_class_name(cid, name.as_ptr(), name.len() as u32);
        crate::object::js_register_class_length(cid, 0);
    }
}

fn evaluation(cid: u32) -> f64 {
    let class =
        crate::object::field_get_set::js_class_evaluation_object(cid, 6, 0, std::ptr::null());
    crate::value::js_nanbox_pointer(class)
}

fn prototype_of_class_object(class: f64) -> f64 {
    let object = crate::value::js_nanbox_get_pointer(class) as *const crate::ObjectHeader;
    let proto = unsafe { crate::object::field_get_set::class_object_prototype_value(object) };
    f64::from_bits(proto.bits())
}

/// `Reflect.construct(first, [], later)`: the instance inherits
/// `later.prototype`, not the prototype the shared template id names.
#[test]
fn construct_through_a_later_evaluation_inherits_its_prototype() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let cid = 0x6F40;
    register(cid, b"Expr");
    let first = crate::object::class_value::class_value(cid);
    let later = evaluation(cid);
    let result = unsafe {
        crate::object::js_new_function_construct_with_new_target(first, std::ptr::null(), 0, later)
    };
    let proto = crate::object::js_object_get_prototype_of(result);
    assert_eq!(proto.to_bits(), prototype_of_class_object(later).to_bits());
}
