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

extern "C" fn method_body(_this: f64) -> f64 {
    0.0
}

/// A computed symbol member another evaluation named lives on that
/// evaluation's prototype: a sibling class object is no instance of its own
/// template and does not read it.
#[test]
fn a_sibling_class_object_does_not_read_an_instance_symbol_member() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let cid = 0x6F41;
    register(cid, b"Expr");
    let member = super::declarations::test_method_member(
        method_body as *const () as usize,
        0,
        false,
        false,
        0,
    );
    super::declarations::test_declare_computed_member(cid, 7, member);
    let first = crate::object::class_value::class_value(cid);
    let sym = unsafe { crate::symbol::js_symbol_new_empty() };
    unsafe {
        super::js_register_class_computed_method(
            cid as i64,
            sym,
            method_body as *const () as usize as i64,
            0,
            0,
            0,
            7,
            0,
            first,
        );
    }
    let sibling = evaluation(cid);
    let read = unsafe { crate::symbol::js_object_get_symbol_property(sibling, sym) };
    assert_eq!(read.to_bits(), crate::value::TAG_UNDEFINED);
}

/// A frame entered at the first evaluation's own class value names that
/// evaluation, even when the receiver is an instance a later evaluation of the
/// template built: the method's captures are the first evaluation's.
#[test]
fn a_first_evaluation_frame_wins_over_the_receivers_later_evaluation() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let cid = 0x6F42;
    register(cid, b"Expr");
    let first = crate::object::class_constructor_ref_value(cid);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    unsafe { crate::object::js_class_env_evaluate(cid, first, undefined) };
    let later = evaluation(cid);
    let instance = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(cid, 0) as i64);
    let instance = unsafe { crate::object::js_class_env_stamp(instance, cid, later) };
    assert_eq!(
        crate::object::js_class_env_current(instance, cid).to_bits(),
        later.to_bits(),
        "without a frame the receiver's evaluation answers",
    );
    crate::object::private_lexical_brand_push(first);
    let current = crate::object::js_class_env_current(instance, cid);
    crate::object::private_lexical_brand_pop();
    assert_eq!(current.to_bits(), first.to_bits());
}

/// Only a frame names the first evaluation by the template's class value. A
/// static dispatch that found an inherited static on the template still runs
/// in the receiver's evaluation: `class B extends make("b") {}` then
/// `B.tagv()` reads `"b"`, not the first evaluation's capture.
#[test]
fn a_static_dispatch_naming_the_template_keeps_the_receivers_evaluation() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let cid = 0x6F43;
    register(cid, b"Expr");
    let first = crate::object::class_constructor_ref_value(cid);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    unsafe { crate::object::js_class_env_evaluate(cid, first, undefined) };
    let later = evaluation(cid);
    unsafe { crate::object::js_class_env_evaluate(cid, later, undefined) };
    crate::object::static_private_owner_push(first);
    let current = crate::object::js_class_env_current(later, cid);
    crate::object::static_private_owner_pop();
    assert_eq!(current.to_bits(), later.to_bits());
}

extern "C" fn home_method(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    0.0
}

/// A method whose home is the template's own class, entered on an instance a
/// later evaluation built, runs in the first evaluation: its lexical brand is
/// the template's class value, not the receiver's evaluation.
#[test]
fn entering_a_first_evaluation_method_on_a_later_instance_brands_the_first() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let cid = 0x6F44;
    register(cid, b"Expr");
    let first = crate::object::class_constructor_ref_value(cid);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    unsafe { crate::object::js_class_env_evaluate(cid, first, undefined) };
    let later = evaluation(cid);
    let instance = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(cid, 0) as i64);
    let instance = unsafe { crate::object::js_class_env_stamp(instance, cid, later) };
    let info = crate::fn_info!(home_method, 0);
    let callee = crate::closure::js_closure_alloc(info, 1);
    crate::closure::js_closure_set_capture_f64(
        callee,
        0,
        crate::object::class_method_home_word(cid),
    );
    let depth = crate::object::this_binding::js_class_method_entry_enter_home(
        cid,
        instance.to_bits(),
        callee as i64,
    );
    let brand = crate::object::current_private_lexical_brand_value(cid);
    crate::object::this_binding::js_class_method_entry_leave(depth);
    assert_eq!(brand.map(f64::to_bits), Some(first.to_bits()));
}

fn named_get(value: f64, name: &[u8]) -> f64 {
    let key = crate::string::canonical_key(name) as *const crate::StringHeader;
    let object = crate::value::js_nanbox_get_pointer(value) as *const crate::ObjectHeader;
    f64::from_bits(crate::object::js_object_get_field_by_name(object, key).bits())
}

/// A class object of a class without heritage inherits from
/// `%Function.prototype%` (ECMA-262 15.7.14 step 8): every read reaches it,
/// `constructor` is `Function`, and the template's instance members are no
/// members of the class.
#[test]
fn a_class_object_reads_through_function_prototype() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let cid = 0x6F43;
    register(cid, b"Expr");
    let class = evaluation(cid);
    let proto = crate::object::builtin_prototype_value("Function");
    assert_eq!(
        crate::object::js_object_get_prototype_of(class).to_bits(),
        proto.to_bits()
    );
    for name in [&b"call"[..], b"apply", b"bind", b"toString", b"constructor"] {
        let inherited = named_get(class, name);
        assert!(crate::object::value_is_callable(inherited), "{name:?}");
        assert_eq!(
            inherited.to_bits(),
            named_get(proto, name).to_bits(),
            "{name:?}"
        );
    }
    assert_eq!(
        named_get(class, b"missing").to_bits(),
        crate::value::TAG_UNDEFINED
    );
    let has_instance = crate::symbol::well_known_symbol("hasInstance");
    let has_instance =
        f64::from_bits(crate::value::JSValue::pointer(has_instance as *const u8).bits());
    let read = unsafe { crate::symbol::js_object_get_symbol_property(class, has_instance) };
    assert!(crate::object::value_is_callable(read));
}
