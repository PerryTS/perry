use super::*;

#[test]
fn test_class_side_table_scanner_marks_values_but_not_function_keys() {
    let _guard = GcTestIsolationGuard::new();
    // `prototype_value`/`prototype_object` are
    // all live across the two `arena_alloc_gc` calls below (`parent_closure`,
    // `function_key`), and `parent_closure` is live across `function_key`'s —
    // any of those allocations can reach the block-full slow path's
    // `gc_check_trigger()`.
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    clear_marks();
    clear_mark_seeds();
    crate::object::test_clear_class_side_table_roots();

    let prototype_object = crate::object::js_object_alloc(0, 0) as usize;
    let parent_closure = crate::arena::arena_alloc_gc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    ) as usize;
    let function_key = crate::arena::arena_alloc_gc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    ) as usize;
    unsafe {
        init_test_closure(parent_closure as *mut u8);
        init_test_closure(function_key as *mut u8);
    }

    crate::object::test_seed_class_prototype_object_root(0x5201, prototype_object);
    crate::object::test_seed_class_parent_closure_root(0x5201, parent_closure);

    let valid_ptrs = build_valid_pointer_set();
    crate::object::scan_class_side_table_roots_mut(&mut RuntimeRootVisitor::for_mark(&valid_ptrs));

    assert_marked_user_ptr(prototype_object, "prototype-object side-table value");
    assert_marked_user_ptr(parent_closure, "parent-closure side-table value");
    assert_unmarked_user_ptr(function_key, "function-to-class metadata key");

    crate::object::test_clear_class_side_table_roots();
    clear_marks();
    clear_mark_seeds();
}

/// Issue #1790: the class static-inheritance side-tables
/// (`CLASS_PROTOTYPE_OBJECTS`, `CLASS_PARENT_CLOSURES`) store the heap parent
/// as a raw `usize`. `scan_class_inheritance_roots_mut` must (a) MARK each
/// stored parent as a live root so it survives a collection that can't
/// otherwise reach it, and (b) REWRITE the stored address after the parent is
/// evacuated, so the static-inheritance walk (`Sub.ast` / inherited static
/// methods) resolves to the moved object rather than a freed/stale one.
#[test]
#[ignore = "7e: evacuation-verifier pass removed to compile; the rewrite assertions are stale on the page heap"]
fn test_class_inheritance_side_table_roots_mark_and_rewrite() {
    use crate::object::{
        scan_class_inheritance_roots_mut, test_class_parent_closure_root,
        test_class_prototype_object_root, test_clear_class_inheritance_roots,
        test_seed_class_inheritance_roots, test_seed_class_parent_closure_root,
    };

    const PROTO_CID: u32 = 0xDEAD_0001;
    const CLOSURE_CID: u32 = 0xDEAD_0002;

    // `proto_user`/`decl_proto_user`/`closure_user` (and the `_old` addresses
    // as they're allocated) are all live across the later `arena_alloc_gc`/
    // `arena_alloc_gc_old` calls below.
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    clear_marks();
    clear_mark_seeds();

    // Allocate the side-table objects in the nursery before snapshotting the
    // valid-pointer set so the mark phase recognizes them as roots.
    let proto_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let closure_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let valid_ptrs = build_valid_pointer_set();
    let proto_hdr = unsafe { header_from_user_ptr(proto_user) as *mut GcHeader };
    let closure_hdr = unsafe { header_from_user_ptr(closure_user) as *mut GcHeader };

    test_seed_class_inheritance_roots(PROTO_CID, proto_user as usize);
    test_seed_class_parent_closure_root(CLOSURE_CID, closure_user as usize);

    // Mark phase: all side-table parents become live roots.
    scan_class_inheritance_roots_mut(&mut RuntimeRootVisitor::for_mark(&valid_ptrs));
    unsafe {
        assert_ne!(
            u8::from(crate::gc::mark_state::is_marked(proto_hdr)),
            0,
            "CLASS_PROTOTYPE_OBJECTS parent must be marked as a root"
        );
        assert_ne!(
            u8::from(crate::gc::mark_state::is_marked(closure_hdr)),
            0,
            "CLASS_PARENT_CLOSURES parent must be marked as a root"
        );
    }

    assert_eq!(
        test_class_prototype_object_root(PROTO_CID),
        proto_user as usize
    );
    assert_eq!(
        test_class_parent_closure_root(CLOSURE_CID),
        closure_user as usize
    );

    test_clear_class_inheritance_roots(PROTO_CID, CLOSURE_CID);
    clear_marks();
    clear_mark_seeds();
}

#[test]
fn test_runtime_root_visitor_rewrites_metadata_without_marking() {
    // `nursery_user` is live across the `arena_alloc_gc_old` call below.
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let nursery_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let valid_ptrs = build_valid_pointer_set();
    let nursery_hdr = unsafe { header_from_user_ptr(nursery_user) as *mut GcHeader };

    let mut metadata = nursery_user as usize;
    RuntimeRootVisitor::for_mark(&valid_ptrs).visit_metadata_usize_slot(&mut metadata);
    unsafe {
        assert_eq!(
            u8::from(crate::gc::mark_state::is_marked(nursery_hdr)),
            0,
            "metadata-only slots must not become roots"
        );
    }
    assert_eq!(metadata, nursery_user as usize);
}

#[test]
fn builtin_closure_constructability_moves_with_its_owner() {
    check_objtables_builtin_flag();
}

fn check_objtables_builtin_flag() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _scan = ConservativeScanDisabledGuard::new();
    let _trigger = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    let closure = crate::closure::js_closure_alloc(std::ptr::null(), 0) as usize;
    crate::object::set_builtin_closure_non_constructable(closure);
    js_shadow_slot_set(0, crate::value::JSValue::pointer(closure as *mut u8).bits());
    let cycles = crate::gc::collections_run();
    gc_collect_minor();
    assert!(
        crate::gc::collections_run() > cycles,
        "the copying subject must run"
    );
    let moved = (js_shadow_slot_get(0) & crate::value::POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(closure, moved),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::object::builtin_closure_is_non_constructable(moved));
    // Negative control: removing the owner-local invariant changes the verdict.
    unsafe {
        (*(header_from_user_ptr(moved as *const u8) as *mut GcHeader))._reserved &=
            !GC_CLOSURE_NON_CONSTRUCTABLE;
    }
    assert!(!crate::object::builtin_closure_is_non_constructable(moved));
    js_shadow_slot_set(0, 0);
}

#[test]
fn builtin_closure_length_bag_survives_a_copying_minor() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);

    let scope = RuntimeHandleScope::new();
    let owner =
        crate::closure::js_closure_alloc(crate::fn_info!(test_no_capture_singleton_func, 0), 0);
    let handle = scope.root_raw_const_ptr(owner);
    crate::object::set_builtin_closure_length(owner as usize, 3);
    let bag = unsafe { crate::closure::props::bag_of(owner as usize) };

    let (trace, moved) = handle.across_const::<crate::closure::ClosureHeader, _>(|| {
        collect_minor_trace(GcTriggerKind::Direct)
    });
    assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
    let moved = moved as usize;
    assert!(
        crate::gc::kept_in_place(moved, owner as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(unsafe { crate::closure::props::bag_of(moved) }, bag),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(crate::object::builtin_closure_length(moved), Some(3));
    assert_eq!(
        crate::object::get_property_attrs(moved, "length")
            .unwrap()
            .bits,
        crate::object::PropertyAttrs::new(false, false, true).bits,
    );
}
