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
fn json_construction_wide_record_is_traced_in_place_and_keeps_sparse_children() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    let source = format!(
        "{{{}}}",
        (0..super::json_key_lifetime::fields_born_old())
            .map(|i| {
                let value = if i % 509 == 0 || i == super::json_key_lifetime::fields_born_old() - 1
                {
                    format!(r#"{{"child":{i}}}"#)
                } else {
                    i.to_string()
                };
                format!(r#""key{i}":{value}"#)
            })
            .collect::<Vec<_>>()
            .join(",")
    );
    let scope = RuntimeHandleScope::new();
    unsafe {
        let value = parse(&source);
        let record = value.as_pointer::<u8>() as usize;
        assert!(
            crate::arena::pointer_in_nursery(record) && crate::arena::is_large_storage(record),
            "a wide record's storage is young large storage"
        );
        let root = scope.root_nanbox_u64(value.bits());
        // The generic indexed getter has a pre-existing 10,000-slot guard.
        // Verify the final physical slot directly after proving its bounds.
        let last_child = |value: crate::JSValue| {
            assert_eq!(
                crate::object::object_live_slot_count(value.as_pointer()),
                super::json_key_lifetime::fields_born_old() as u32
            );
            let slots = value
                .as_pointer::<u8>()
                .add(std::mem::size_of::<crate::ObjectHeader>())
                .cast::<crate::JSValue>();
            (*slots.add(super::json_key_lifetime::fields_born_old() - 1)).bits()
        };
        let last_before = last_child(value);
        assert!(crate::JSValue::from_bits(last_before).is_pointer());
        gc_collect_minor();
        gc_collect_minor();
        assert_eq!(
            cell_generation(record),
            Some(crate::pheap::Gen::Old),
            "old after two young collections"
        );
        let live = crate::JSValue::from_bits(root.get_nanbox_u64());
        assert_eq!(
            live.as_pointer::<u8>() as usize,
            record,
            "promoted at its address"
        );
        assert!(crate::arena::pointer_in_old_gen(record));
        let last_after = last_child(live);
        assert!(
            crate::gc::kept_in_place(last_before, last_after),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(
            output(live),
            serde_json::from_str::<serde_json::Value>(&source).unwrap()
        );
    }
}

#[test]
fn json_construction_fifty_thousand_records_are_traced_in_place() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    let source = format!(
        "[{}]",
        (0..50_000)
            .map(|i| format!(r#"{{"id":{i},"text":"child value {i}","values":[{i},true,null]}}"#))
            .collect::<Vec<_>>()
            .join(",")
    );
    let scope = RuntimeHandleScope::new();
    unsafe {
        let before = gc_collection_count();
        let value = parse(&source);
        assert_eq!(
            gc_collection_count(),
            before,
            "construction must not collect"
        );
        let root = scope.root_nanbox_u64(value.bits());
        let child_before = crate::array::js_array_get(value.as_pointer(), 23_456).bits();
        let records = value.as_pointer::<u8>() as usize;
        assert!(
            crate::arena::pointer_in_nursery(records) && crate::arena::is_large_storage(records),
            "the record array is young large storage"
        );
        gc_collect_minor();
        assert!(gc_collection_count() > before);
        let live = crate::JSValue::from_bits(root.get_nanbox_u64());
        let child_after = crate::array::js_array_get(live.as_pointer(), 23_456).bits();
        assert!(
            crate::gc::kept_in_place(child_before, child_after),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(
            output(live),
            serde_json::from_str::<serde_json::Value>(&source).unwrap()
        );
    }
}

#[test]
fn json_construction_retaining_one_child_does_not_retain_its_batch() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    let scope = RuntimeHandleScope::new();
    unsafe {
        let source = format!(
            "[{}]",
            (0..1_000)
                .map(|i| format!(r#"{{"id":{i},"name":"retained child {i}"}}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        let value = parse(&source);
        let child = crate::array::js_array_get(value.as_pointer(), 417);
        let sibling = crate::array::js_array_get(value.as_pointer(), 416);
        let sibling = (sibling.bits() & POINTER_MASK) as usize;
        assert!(
            cell_generation(sibling).is_some(),
            "premise: the sibling is a cell"
        );
        let root = scope.root_nanbox_u64(child.bits());
        // No root for the parent array or any sibling.
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert!(
            crate::gc::kept_in_place(root.get_nanbox_u64(), child.bits()),
            "the retained child is reached"
        );
        assert_eq!(
            cell_generation(sibling),
            None,
            "retaining one child must not retain its batch"
        );
        assert_eq!(
            output(crate::JSValue::from_bits(root.get_nanbox_u64())),
            serde_json::json!({"id":417,"name":"retained child 417"})
        );
    }
}

#[test]
fn json_construction_growth_mixed_layouts_and_errors_leave_a_walkable_heap() {
    crate::pheap::scan::test_force_scan();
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
