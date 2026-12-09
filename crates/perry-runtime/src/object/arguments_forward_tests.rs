use super::arguments::{arguments_birth_from_bundle, arguments_object_alloc_general};
use super::*;

fn key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

/// The birth rule: the meta record exists from birth and its birth word
/// names the length and the layout the object was born with.
unsafe fn assert_birth_record(args: *const ObjectHeader, len: u32) {
    let (born_len, born_word) =
        test_arguments_birth_word(args).expect("birth installs the meta record");
    assert_eq!(born_len, len, "the birth word carries the length");
    assert_ne!(born_word, 0, "the birth word carries the birth layout");
}

fn born(values: &[f64], mapped: u32) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let values = scope.root_nanbox_f64_slice(values);
    arguments_object_alloc_rooted(
        &values,
        f64::from_bits(crate::value::TAG_UNDEFINED),
        false,
        mapped,
    )
}

#[test]
fn born_arguments_forward_slots_and_shape_mutation_control() {
    let _guard = crate::gc::global_side_table_test_lock();
    crate::object::js_get_global_this();
    let args = born(&[3.0, 4.0], 0);
    unsafe {
        assert_birth_record(args, 2);
        assert_eq!(
            test_arguments_birth_word(args).unwrap().1,
            (*args).shape_word()
        );
        assert_eq!(arguments_object_born_slice(args).unwrap(), &[3.0, 4.0]);
        assert_eq!(arguments_object_get_index(args, 1), Some(4.0));
        let prototype = js_object_get_prototype_of(crate::value::js_nanbox_pointer(args as i64));
        assert_ne!(
            prototype.to_bits(),
            crate::value::js_nanbox_pointer(args as i64).to_bits()
        );
        let object = crate::object::builtin_prototype_value("Object");
        assert_eq!(prototype.to_bits(), object.to_bits());
        let inherited = js_object_get_field_by_name(args, key("toString"));
        assert!(crate::closure::is_closure_ptr(
            crate::value::js_nanbox_get_pointer(f64::from_bits(inherited.bits())) as usize
        ));
        assert_eq!(
            js_arguments_length_value(crate::value::js_nanbox_pointer(args as i64)),
            2.0
        );
        // Negative control: an indexed delete revokes the exact birth proof.
        assert_eq!(js_object_delete_field(args, key("1")), 1);
        assert!(arguments_object_born_slice(args).is_none());
        let values = arguments_object_to_vec(args).unwrap();
        assert_eq!(values[0], 3.0);
        assert_eq!(values[1].to_bits(), crate::value::TAG_UNDEFINED);
    }
}

#[test]
fn birth_shape_proves_indices_beyond_the_arity_cache() {
    let _guard = crate::gc::global_side_table_test_lock();
    crate::object::js_get_global_this();
    let values: Vec<_> = (0..65).map(|i| i as f64).collect();
    let args = born(&values, 0);
    unsafe {
        assert_birth_record(args, 65);
        assert_eq!(
            test_arguments_birth_word(args).unwrap().1,
            (*args).shape_word()
        );
        assert_eq!(
            arguments_object_born_slice(args).unwrap(),
            values.as_slice()
        );
        assert_eq!(arguments_object_get_index(args, 64), Some(64.0));
    }
}

#[test]
fn mapped_aliases_and_length_values_are_not_raw_forwarded() {
    let _guard = crate::gc::global_side_table_test_lock();
    crate::object::js_get_global_this();
    let args = born(&[1.0, 2.0], 1);
    let cell = crate::r#box::js_box_alloc(9.0);
    js_arguments_object_map_index(args, 0, cell);
    unsafe {
        assert_birth_record(args, 2);
        assert!(arguments_object_born_slice(args).is_none());
        assert_eq!(arguments_object_to_vec(args).unwrap(), vec![9.0, 2.0]);
        crate::r#box::js_box_set(cell, 12.0);
        assert_eq!(arguments_object_get_index(args, 0), Some(12.0));
        js_object_set_field_by_name(
            args,
            key("length"),
            crate::value::js_nanbox_string(key("1") as i64),
        );
        assert_eq!(arguments_object_to_vec(args).unwrap(), vec![12.0]);
        assert_eq!(arguments_object_length(args), 1);
    }
}

#[test]
fn escaping_arguments_thread_copy_keeps_data_without_private_identity() {
    let _guard = crate::gc::global_side_table_test_lock();
    crate::object::js_get_global_this();
    let args = born(&[3.0, 4.0], 0);
    unsafe {
        let data = crate::thread::serialize_nanbox_for_thread(
            crate::value::js_nanbox_pointer(args as i64).to_bits(),
        );
        let copied = crate::thread::deserialize_nanbox_on_current_thread(&data);
        let copied = (copied & crate::value::POINTER_MASK) as *const ObjectHeader;
        assert_eq!((*copied).class_id, 0);
        assert!(!is_arguments_object(copied));
        assert_eq!(js_object_get_field_by_name_f64(copied, key("0")), 3.0);
        assert_eq!(js_object_get_field_by_name_f64(copied, key("1")), 4.0);
    }
}

fn born_strict(values: &[f64]) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let values = scope.root_nanbox_f64_slice(values);
    arguments_object_alloc_rooted(
        &values,
        f64::from_bits(crate::value::TAG_UNDEFINED),
        true,
        0,
    )
}

/// R-ARGS-WORD: each kind is born on its constant word, and that word alone
/// names the kind: the sloppy object takes a parameter cell, the strict one
/// never does.
#[test]
fn the_birth_word_names_the_kind() {
    let _guard = crate::gc::global_side_table_test_lock();
    crate::object::js_get_global_this();
    let sloppy = born(&[1.0, 2.0], 1);
    let strict = born_strict(&[1.0, 2.0]);
    unsafe {
        assert_eq!(
            (*sloppy).parent_class_id,
            crate::object::runtime_layouts::ARGUMENTS::WORD
        );
        assert_eq!(
            (*strict).parent_class_id,
            crate::object::runtime_layouts::ARGUMENTS_STRICT::WORD
        );
    }
    js_arguments_object_map_index(sloppy, 0, crate::r#box::js_box_alloc(9.0));
    js_arguments_object_map_index(strict, 0, crate::r#box::js_box_alloc(9.0));
    unsafe {
        assert_eq!(arguments_object_get_index(sloppy, 0), Some(9.0));
        assert_eq!(
            arguments_object_get_index(strict, 0),
            Some(1.0),
            "a strict arguments object is never mapped"
        );
    }
}

/// An added key installs the overflow, whose shadow bit takes the object off
/// its birth word: the born answers decline and the general reads answer.
#[test]
fn an_added_key_leaves_the_birth_word() {
    let _guard = crate::gc::global_side_table_test_lock();
    crate::object::js_get_global_this();
    let args = born(&[3.0, 4.0], 0);
    unsafe {
        assert_eq!(arguments_born_length(args), Some(2.0));
        js_object_set_field_by_name(args, key("k"), 1.0);
        assert_ne!(
            (*args).parent_class_id,
            crate::object::runtime_layouts::ARGUMENTS::WORD
        );
        assert_eq!(arguments_born_length(args), None);
        assert!(arguments_object_born_slice(args).is_none());
        assert_eq!(
            js_arguments_length_value(crate::value::js_nanbox_pointer(args as i64)),
            2.0
        );
        assert_eq!(arguments_object_get_index(args, 1), Some(4.0));
    }
}

/// The words a birth fixes: the GcHeader (type, reserved facts, size), the
/// ObjectHeader and every slot. The birth colour bits are the arena's.
unsafe fn birth_image(obj: *const ObjectHeader, len: u32) -> Vec<u64> {
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    let mut words = vec![
        u64::from((*gc).obj_type),
        u64::from((*gc)._reserved),
        u64::from((*gc).size),
        u64::from((*obj).class_id),
        u64::from((*obj).parent_class_id),
        (*obj).meta as u64,
    ];
    let fields = crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj.cast_mut()));
    words.extend((0..3 + len as usize).map(|i| *fields.add(i)));
    words
}

/// R-ARGS-BIRTH: a birth from the call's plain dense bundle on the young bump
/// arm is word for word the general birth of the same bundle, for both kinds;
/// a holey bundle is no plain bundle and takes the general birth.
#[test]
fn the_young_birth_is_the_general_birth() {
    let _guard = crate::gc::global_side_table_test_lock();
    crate::object::js_get_global_this();
    let scope = crate::gc::RuntimeHandleScope::new();
    let values = [1.5, 2.5, 3.5];
    let bundle = scope.root_raw_mut_ptr(crate::array::js_array_from_f64(values.as_ptr(), 3));
    let callee = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
        crate::fn_info!(young_birth_callee, 0),
        0,
    ) as i64);
    let callee = scope.root_nanbox_f64(callee);
    for strict in [false, true] {
        // The general birth installs the kind's layout and builds the strict pair.
        let raw =
            || crate::value::js_nanbox_pointer(bundle.get_raw_mut_ptr::<ArrayHeader>() as i64);
        let general = arguments_object_alloc_general(raw(), callee.get_nanbox_f64(), strict, 0);
        let general = scope.root_raw_mut_ptr(general);
        let young = unsafe { arguments_birth_from_bundle(raw(), callee.get_nanbox_f64(), strict) }
            .expect("a plain dense bundle is born on the young arm");
        unsafe {
            assert!(!crate::arena::pointer_in_old_gen(young as usize));
            // `length` and `callee` are not plain data keys: the birth facts say so.
            let young_gc = crate::gc::header_from_trusted_user_ptr(young.cast());
            assert_ne!(
                (*young_gc)._reserved & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS,
                0,
                "strict={strict}"
            );
            assert_eq!(
                birth_image(young, 3),
                birth_image(general.get_raw_mut_ptr::<ObjectHeader>(), 3),
                "strict={strict}"
            );
        }
    }
    let holey = crate::array::js_array_alloc(2);
    let holey = crate::array::js_array_push_f64(holey, 1.0);
    let holey = crate::array::js_array_push_f64(holey, 2.0);
    unsafe {
        *(crate::array::array_elements_ptr(holey) as *mut u64) = crate::value::TAG_HOLE;
        assert!(
            arguments_birth_from_bundle(
                crate::value::js_nanbox_pointer(holey as i64),
                callee.get_nanbox_f64(),
                false
            )
            .is_none(),
            "a hole is read through [[Get]] by the general birth"
        );
    }
}

extern "C" fn young_birth_callee(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[test]
fn the_declared_birth_facts_are_the_descriptor_facts() {
    use crate::object::runtime_layouts::{ARGUMENTS, ARGUMENTS_STRICT};
    unsafe {
        assert_eq!(
            ARGUMENTS::BIRTH_FACTS,
            crate::object::layout_desc::layout_birth_facts(&*ARGUMENTS::desc())
        );
        assert_eq!(
            ARGUMENTS_STRICT::BIRTH_FACTS,
            crate::object::layout_desc::layout_birth_facts(&*ARGUMENTS_STRICT::desc())
        );
    }
    let descriptors = crate::gc::OBJ_FLAG_PLAIN_ORDINARY | crate::gc::OBJ_FLAG_HAS_DESCRIPTORS;
    assert_eq!(ARGUMENTS::BIRTH_FACTS, descriptors);
    assert_eq!(ARGUMENTS_STRICT::BIRTH_FACTS, descriptors);
}

#[test]
fn a_born_plain_element_reads_in_line() {
    let _guard = crate::gc::global_side_table_test_lock();
    crate::object::js_get_global_this();
    let pointer = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    let args = born(&[1.5, pointer, f64::NAN], 0);
    unsafe {
        let size = (*crate::gc::header_from_trusted_user_ptr(args.cast())).size;
        assert_eq!(arguments_born_plain_element(args, size, 0), Some(1.5));
        // A pointer may be a parameter cell: the complete read answers it.
        assert_eq!(arguments_born_plain_element(args, size, 1), None);
        assert!(arguments_born_plain_element(args, size, 2).is_some_and(f64::is_nan));
        assert_eq!(arguments_born_plain_element(args, size, 3), None);
        js_object_set_field_by_name(args, key("k"), 1.0);
        assert_eq!(arguments_born_plain_element(args, size, 0), None);
        assert_eq!(arguments_object_get_index(args, 0), Some(1.5));
    }
}
