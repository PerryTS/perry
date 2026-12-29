use super::*;

#[test]
fn handle_stack_growth_preserves_every_moving_root_including_last() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let capacity_before = RuntimeHandleScope::capacity_for_tests();
    let count = capacity_before + 257;
    let mut roots = Vec::new();
    for i in 0..count {
        let text = format!("moving handle payload number {i}");
        let ptr = crate::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        // A list of one: it has an entry on the handle stack on every target.
        let mut list = crate::gc::RootedSlice::new();
        list.push(match i % 3 {
            0 => scope.root_string_ptr(ptr),
            1 => scope.root_nanbox_u64(string_bits(ptr as usize)),
            _ => scope.root_raw_const_ptr(ptr),
        });
        roots.push(list);
    }
    assert!(RuntimeHandleScope::capacity_for_tests() > capacity_before);
    let address = |i: usize, root: &RuntimeHandle<'_>| match i % 3 {
        0 => root.with_const_ptr(|ptr: *const crate::StringHeader| ptr as usize),
        1 => (root.get_nanbox_u64() & POINTER_MASK) as usize,
        _ => root.with_const_ptr(|ptr: *const crate::StringHeader| ptr as usize),
    };
    let before: Vec<_> = roots
        .iter()
        .enumerate()
        .map(|(i, list)| address(i, &list[0]))
        .collect();
    gc_collect_minor();
    for (i, root) in roots.iter().enumerate() {
        let after = address(i, &root[0]);
        assert!(
            crate::gc::kept_in_place(before[i], after),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        unsafe {
            assert_string_bytes(
                after as *const crate::StringHeader,
                format!("moving handle payload number {i}").as_bytes(),
            );
        }
    }
    // Grow again while these relocated handles remain live, then collect again.
    let capacity = RuntimeHandleScope::capacity_for_tests();
    let _grown: Vec<_> = (0..=capacity)
        .map(|i| scope.root_nanbox_f64_slice(&[i as f64]))
        .collect();
    assert!(RuntimeHandleScope::capacity_for_tests() > capacity);
    gc_collect_minor();
    for (i, root) in roots.iter().enumerate() {
        unsafe {
            assert_string_bytes(
                address(i, &root[0]) as *const crate::StringHeader,
                format!("moving handle payload number {i}").as_bytes(),
            );
        }
    }
}

#[test]
fn handle_stack_real_throw_restores_live_outer_scope_and_ffi_roots() {
    unsafe extern "C" {
        fn js_ffi_root_scope_enter() -> usize;
        fn js_ffi_root_push_nanbox(bits: u64) -> usize;
    }
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let ptr = crate::js_string_from_bytes(b"outer root across caught throw".as_ptr(), 30);
    let root = scope.root_string_ptr(ptr);
    let base = RuntimeHandleScope::active_len_for_tests();
    let result: Result<(), f64> = crate::exception::catch_js_throw(|| {
        let inner = RuntimeHandleScope::new();
        for i in 0..257 {
            let _ = inner.root_nanbox_f64(i as f64);
        }
        unsafe {
            let _ffi_base = js_ffi_root_scope_enter();
            js_ffi_root_push_nanbox(42.0f64.to_bits());
        }
        assert!(RuntimeHandleScope::active_len_for_tests() > base);
        crate::exception::test_throw(17.0);
    });
    assert_eq!(result, Err(17.0));
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), base);
    gc_collect_minor();
    root.with_const_ptr(|after: *const crate::StringHeader| {
        assert!(
 crate::gc::kept_in_place(ptr, after.cast_mut()),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
        unsafe { assert_string_bytes(after, b"outer root across caught throw") };
    });
    let tail = scope.root_nanbox_f64_slice(&[23.0]);
    assert_eq!(tail[0].get_nanbox_f64(), 23.0);
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), base + 1);
}

// Real handle scopes exist only where the collector does not scan the stack.
#[cfg(target_arch = "wasm32")]
#[test]
fn handle_stack_budgeted_scan_resumes_after_growth_and_truncation() {
    let _guard = GcTestIsolationGuard::new();
    let scope = RuntimeHandleScope::new();
    let _first = scope.root_nanbox_f64(1.0);
    let inner = RuntimeHandleScope::new();
    let _second = inner.root_nanbox_f64(2.0);
    let mut seen = Vec::new();
    let mut record = |value| seen.push(value);
    let mut visitor = RuntimeRootVisitor::for_copy(&mut record);
    let mut state = new_runtime_handle_root_scan_state();
    let mut budget = 1;
    assert!(!scan_runtime_handle_roots_mut_step(
        &mut visitor,
        state.as_mut(),
        &mut budget
    ));
    assert_eq!(budget, 0);
    drop(inner);
    let count = RuntimeHandleScope::capacity_for_tests() + 1;
    for i in 0..count {
        let _ = scope.root_nanbox_f64((i + 3) as f64);
    }
    let mut budget = count + 1;
    assert!(scan_runtime_handle_roots_mut_step(
        &mut visitor,
        state.as_mut(),
        &mut budget
    ));
    assert_eq!(budget, 1);
    assert_eq!(seen.len(), count + 1);
    assert_eq!(seen[0], 1.0);
    assert_eq!(*seen.last().unwrap(), (count + 2) as f64);
    assert!(!seen.contains(&2.0));
}
