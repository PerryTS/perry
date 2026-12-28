use super::*;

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
