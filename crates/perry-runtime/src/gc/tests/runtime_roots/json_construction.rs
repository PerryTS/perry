use super::*;

unsafe fn parse(source: &str) -> crate::JSValue {
    let text = crate::js_string_from_bytes(source.as_ptr(), source.len() as u32);
    crate::json::test_json_parse_direct(text)
}

unsafe fn output(value: crate::JSValue) -> serde_json::Value {
    let text = crate::json::js_json_stringify(f64::from_bits(value.bits()), 0);
    serde_json::from_slice(std::slice::from_raw_parts(
        crate::string::string_data(text),
        (*text).byte_len as usize,
    ))
    .unwrap()
}

#[test]
fn json_construction_during_incremental_marking_preserves_black_births() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    let source = r#"{"child":{"text":"black birth child"},"array":[1,"heap string",{}]}"#;
    let text = crate::js_string_from_bytes(source.as_ptr(), source.len() as u32);
    let scope = RuntimeHandleScope::new();
    let text = scope.root_raw_mut_ptr(text);
    let mut state = GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
    state.set_progress_kind(GcProgressKind::NormalIncremental);
    state.step(GcWorkBudget::bounded(1));
    // The snapshot (pointer set + root scan) is the first step's one pause.
    assert_eq!(state.phase(), GcCyclePhase::MarkPropagation);
    unsafe {
        {
            let _suppressed = crate::gc::GcSuppressScope::new();
            assert!(crate::arena::ConstructionBatch::new().is_none());
        }
        let value = text.with_mut_ptr(|text| crate::json::test_json_parse_direct(text));
        let root = scope.root_nanbox_u64(value.bits());
        assert_ne!(
            u8::from(crate::gc::mark_state::is_marked(header_from_user_ptr(
                value.as_pointer::<u8>()
            ))),
            0
        );
        for _ in 0..100_000 {
            if state.phase() == GcCyclePhase::Complete {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Complete);
        let _ = state.take_outcome().unwrap();
        assert_eq!(
            output(crate::JSValue::from_bits(root.get_nanbox_u64())),
            serde_json::from_str::<serde_json::Value>(source).unwrap()
        );
    }
}

#[test]
fn json_construction_growth_mixed_layouts_and_errors_leave_a_walkable_heap() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    // The isolation guard clears production's scanners. Live receivers rewrite
    // a shared shape's keys edge, and the family index must follow that move
    // before a later minor recycles the old keys address.
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    for item in [
        "17",
        "1e-310",
        "true",
        "null",
        r#""short""#,
        r#""heap Unicode 日本語 😀""#,
        r#"{"x":1,"x":2}"#,
        r#"[true,"heap string",null,3]"#,
    ] {
        for width in [0, 1, 8, 9, 17, 257] {
            let source = format!("[{}]", vec![item; width].join(","));
            let scope = RuntimeHandleScope::new();
            unsafe {
                let value = parse(&source);
                let root = scope.root_nanbox_u64(value.bits());
                gc_collect_minor();
                assert_eq!(
                    output(crate::JSValue::from_bits(root.get_nanbox_u64())),
                    serde_json::from_str::<serde_json::Value>(&source).unwrap(),
                    "{item}/{width}"
                );
            }
        }
    }
    for malformed in [
        r#"{"a":[1,2,{"b":"heap string"}],"c":[{"x":]}"#,
        r#"["heap string",{"x":1},[true,null],]"#,
    ] {
        unsafe {
            let text = crate::js_string_from_bytes(malformed.as_ptr(), malformed.len() as u32);
            assert!(crate::json::js_json_parse_result(text).is_err());
        }
        assert!(!crate::gc::gc_is_suppressed());
        gc_collect_minor();
        unsafe {
            assert_eq!(
                output(parse(r#"{"after":["still works",17]}"#)),
                serde_json::json!({"after":["still works",17]})
            );
        }
    }
}
