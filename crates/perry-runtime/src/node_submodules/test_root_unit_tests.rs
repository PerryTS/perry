//! What the root scan of `node:test` must name, and that it can run inside every allocation.

use super::*;

/// The accessor of `mock.method(o, k, { getter })` leaves its object: until the restore only the
/// record names it.
#[test]
fn the_scan_names_every_value_of_an_accessor_record() {
    std::thread::spawn(|| {
        crate::gc::gc_init();
        let cell = || boxed_ptr(js_object_alloc(0, 0));
        let [target, original_value, get, set] = [cell(), cell(), cell(), cell()];
        let undefined = undefined_value();
        create_mock_function(
            undefined,
            undefined,
            None,
            MockRestoreTarget::ObjectAccessor {
                target,
                property: "k".to_string(),
                original_accessor: Some(crate::object::AccessorDescriptor {
                    get: get.to_bits(),
                    set: set.to_bits(),
                }),
                original_attrs: None,
                original_value,
            },
        );
        let mut seen = Vec::new();
        let mut record = |value: f64| seen.push(value.to_bits());
        scan_test_module_roots_mut(&mut crate::gc::RuntimeRootVisitor::for_copy(&mut record));
        for (name, value) in [
            ("target", target),
            ("original value", original_value),
            ("getter", get),
            ("setter", set),
        ] {
            assert!(
                seen.contains(&value.to_bits()),
                "the scan missed the {name}"
            );
        }
    })
    .join()
    .unwrap();
}

/// The scan borrows the table, so nothing may allocate inside a borrow of it.
#[test]
fn a_collection_inside_a_call_or_a_reset_finds_the_table_free() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            crate::gc::gc_init();
            crate::pheap::scan::test_force_scan();
            let scope = crate::gc::RuntimeHandleScope::new();
            let undefined = undefined_value();
            let mock = scope.root_nanbox_f64(create_mock_function(
                undefined,
                undefined,
                None,
                MockRestoreTarget::None,
            ));
            let closure = || raw_ptr_from_value(mock.get_nanbox_f64()) as *const ClosureHeader;
            let receiver = crate::closure::plain_call_receiver;
            let count = || mock_context_call_count(closure(), receiver());
            crate::pheap::scan::test_every_birth_collects(true);
            crate::closure::js_closure_call0(closure(), receiver());
            let called = count();
            mock_context_reset_calls(closure(), receiver());
            let reset = count();
            crate::pheap::scan::test_every_birth_collects(false);
            assert_eq!((called, reset), (1.0, 0.0));
        })
        .unwrap()
        .join()
        .unwrap();
}
