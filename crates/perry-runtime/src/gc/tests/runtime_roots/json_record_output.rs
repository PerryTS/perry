use super::*;

thread_local! { static GETTER_CALLS: Cell<u32> = const { Cell::new(0) }; }

extern "C" fn array_getter_collects(
    _closure: *const crate::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    GETTER_CALLS.with(|c| c.set(c.get() + 1));
    crate::gc::gc_collect_minor();
    17.0
}

#[test]
fn json_record_output_rederives_children_after_cold_prototype_collection() {
    assert_record_children_move(true, false);
}

#[test]
fn json_record_output_rederives_children_after_final_string_allocation() {
    assert_record_children_move(false, false);
}

#[test]
fn json_escaped_record_output_rederives_children_after_cold_prototype_collection() {
    assert_record_children_move(true, true);
}

#[test]
fn json_escaped_record_output_rederives_children_after_final_string_allocation() {
    assert_record_children_move(false, true);
}

fn assert_record_children_move(cold: bool, escaped: bool) {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    let _guard = CopyingNurseryTestGuard::new(0);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    crate::gc::register_realm_prototype_scanners_for_tests();
    crate::object::js_get_global_this_builtin_value(b"Object".as_ptr(), 6);
    let text: &[u8] = if escaped {
        br#"{"i\nd":42,"name":"user_\"42","email":"user_42\u0000@example.com","active":false,"score":63,"tags":["tag_\nalpha","tag_\\bravo"]}"#
    } else {
        br#"{"id":42,"name":"user_42","email":"user_42@example.com","active":false,"score":63,"tags":["tag_alpha","tag_bravo"]}"#
    };
    let source = crate::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let value = unsafe { crate::json::test_json_parse_direct(source) };
    let scope = RuntimeHandleScope::new();
    let input = scope.root_nanbox_u64(value.bits());
    let children = || {
        let obj =
            crate::JSValue::from_bits(input.get_nanbox_u64()).as_pointer::<crate::ObjectHeader>();
        let arr = crate::object::js_object_get_field(obj, 5).as_pointer::<crate::ArrayHeader>();
        let string = crate::array::js_array_get(arr, 0).as_string_ptr();
        (obj as usize, arr as usize, string as usize)
    };
    if cold {
        crate::json::CACHED_OBJECT_PROTO_BITS.with(|c| c.set(0));
        crate::json::OBJECT_PROTO_TOJSON_STATE.with(|c| c.set(0));
    } else {
        unsafe {
            assert!(crate::json::to_json_definitely_absent(
                children().0 as *const u8
            ));
            // Four calls publish the native key-prefix plan and admit the
            // repeated-output entry. The triggered allocation below must
            // remain safe when that entry needs no managed input afterward.
            assert!(
                crate::json::test_json_stringify_record_output(input.get_nanbox_u64()).is_some()
            );
            assert!(
                crate::json::test_json_stringify_record_output(input.get_nanbox_u64()).is_some()
            );
            assert!(
                crate::json::test_json_stringify_record_output(input.get_nanbox_u64()).is_some()
            );
            assert!(
                crate::json::test_json_stringify_record_output(input.get_nanbox_u64()).is_some()
            );
        }
    }
    let before_ptrs = children();
    force_next_general_arena_alloc_slow();
    triggers.make_arena_trigger_due();
    let before = gc_collection_count();
    let result = unsafe { crate::json::test_json_stringify_record_output(input.get_nanbox_u64()) }
        .expect("the direct record output path must execute");
    let output = scope.root_nanbox_u64(result.bits());
    assert!(
        gc_collection_count() > before,
        "the allocation must collect inside the emitter"
    );
    let after_ptrs = children();
    assert!(
        crate::gc::kept_in_place(after_ptrs.0, before_ptrs.0),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(after_ptrs.1, before_ptrs.1),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(after_ptrs.2, before_ptrs.2),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let header = crate::JSValue::from_bits(output.get_nanbox_u64()).as_string_ptr();
    assert_eq!(
        unsafe {
            std::slice::from_raw_parts(
                crate::string::string_data(header),
                (*header).byte_len as usize,
            )
        },
        text
    );
    crate::json::CACHED_OBJECT_PROTO_BITS.with(|c| c.set(0));
    crate::json::OBJECT_PROTO_TOJSON_STATE.with(|c| c.set(0));
}
