//! `perry_class_registry_forget_range_v1`: a forgotten class-id range is
//! minted afresh (new class object, new prototype); other classes keep theirs.

use super::*;
use std::collections::HashMap;

extern "C" fn entry_a(
    _: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    1.0
}

extern "C" fn method_body(_this: f64) -> f64 {
    0.0
}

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
        let info = crate::fn_info!(entry_a, 0; with_flags(crate::codegen_abi::FN_PERMANENT_IMAGE))
            as *const crate::closure::JsFunctionInfo as usize;
        super::js_register_class_method_with_entry(
            cid as i64,
            b"m".as_ptr(),
            1,
            method_body as *const () as usize as i64,
            0,
            0,
            0,
            info as i64,
        );
    }
}

fn object_of(value: f64) -> *mut ObjectHeader {
    let v = crate::value::JSValue::from_bits(value.to_bits());
    assert!(v.is_pointer(), "a prototype object");
    v.as_pointer::<ObjectHeader>() as *mut ObjectHeader
}

fn identity_word(cid: u32) -> u64 {
    crate::object::shapes::identity_word_slot(
        crate::object::shapes::PROTO_ID_CLASS | u64::from(cid),
    )
    .map(|slot| unsafe { *slot })
    .unwrap_or(0)
}

#[test]
fn a_forgotten_class_range_is_minted_afresh() {
    // Two classes in the forgotten range, one just past it.
    let (a, b, kept) = (0x6F10, 0x6F11, 0x6F20);
    register(a, b"InRangeA");
    register(b, b"InRangeB");
    register(kept, b"Kept");

    let class_a = crate::object::class_value::class_value_ptr(a);
    let proto_a = object_of(class_decl_prototype_value(a));
    let proto_b = object_of(class_decl_prototype_value(b));
    let class_kept = crate::object::class_value::class_value_ptr(kept);
    let proto_kept = object_of(class_decl_prototype_value(kept));
    assert_eq!(class_decl_prototype_object(a), proto_a);
    assert_eq!(identity_word(a), crate::value::POINTER_TAG | proto_a as u64);
    // A capture snapshot and a parent value, as an evaluation registers them.
    unsafe {
        let caps = [crate::value::js_nanbox_pointer(proto_b as i64)];
        crate::object::js_class_register_capture_values(b, caps.as_ptr(), 1);
    }
    CLASS_DYNAMIC_PARENT_VALUE.with(|t| {
        t.write()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(a, crate::value::POINTER_TAG | proto_kept as u64);
    });
    let stamp_a = unsafe { crate::object::shapes::object_shape_stamp(proto_a) };

    let forgotten = perry_class_registry_forget_range_v1(0x6F10, 0x6F20);
    // Two class objects, one capture snapshot, one parent value.
    assert!(forgotten >= 4, "forgotten {forgotten}");

    // The range has no class object or prototype link, and its identity
    // word is the class's birth word again (R-CLASS-DECL-IMAGE): the unbuilt
    // holder of a declared class.
    assert!(crate::object::class_value::class_value_if_minted(a).is_none());
    assert!(crate::object::class_value::class_value_if_minted(b).is_none());
    assert!(class_decl_prototype_object(a).is_null());
    assert_eq!(identity_word(a), crate::value::TAG_UNDEFINED);
    assert!(stashed_dynamic_parent_value(a).is_none());
    assert_eq!(
        crate::object::js_class_capture_value(b, 0).to_bits(),
        crate::value::TAG_UNDEFINED
    );
    // The displaced prototype took a semantic transition: no site trusts it.
    assert_ne!(
        unsafe { crate::object::shapes::object_shape_stamp(proto_a) },
        stamp_a
    );

    // The next use mints both again, with fresh prototypes holding the
    // declared method.
    let class_a2 = crate::object::class_value::class_value_ptr(a);
    assert_ne!(class_a2, class_a);
    let proto_a2 = object_of(class_decl_prototype_value(a));
    assert_ne!(proto_a2, proto_a);
    assert_eq!(class_decl_prototype_object(a), proto_a2);
    assert_eq!(
        identity_word(a),
        crate::value::POINTER_TAG | proto_a2 as u64
    );
    assert_ne!(object_of(class_decl_prototype_value(b)), proto_b);

    // Outside the range nothing changed.
    assert_eq!(
        crate::object::class_value::class_value_ptr(kept),
        class_kept
    );
    assert_eq!(class_decl_prototype_object(kept), proto_kept);

    // An empty or inverted range forgets nothing.
    assert_eq!(perry_class_registry_forget_range_v1(0x6F20, 0x6F20), 0);
    assert_eq!(perry_class_registry_forget_range_v1(0x6F21, 0x6F20), 0);
}
