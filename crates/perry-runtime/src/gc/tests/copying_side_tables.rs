//! Copying-GC minor-collection rewrites for the SIDE TABLES (class metadata,
//! symbol registries) — split out of `copying.rs`, which had crossed the
//! 2000-line size gate. Same fixtures and guards as its sibling.

use super::super::*;
use super::support::*;

#[test]
fn test_copying_minor_rewrites_class_side_table_values() {
    let _guard = CopyingNurseryTestGuard::new(1);
    crate::object::test_clear_class_side_table_roots();
    gc_register_mutable_root_scanner(crate::object::scan_class_side_table_roots_mut);

    let value = young_leaf();
    let prototype_object = crate::object::js_object_alloc(0, 0) as usize;
    let decl_prototype_object = crate::object::js_object_alloc(0, 0) as usize;
    let parent_closure = crate::arena::arena_alloc_gc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    ) as usize;
    let key = crate::arena::arena_alloc_gc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    ) as usize;
    unsafe {
        init_test_closure(parent_closure as *mut u8);
        init_test_closure(key as *mut u8);
    }
    js_shadow_slot_set(0, ptr_bits(key));

    crate::object::test_seed_class_dynamic_prop_root(0x5401, "dyn", string_bits(value));

    crate::object::test_seed_class_prototype_method_value_root(0x5401, "bound", string_bits(value));
    crate::object::test_seed_class_prototype_object_root(0x5401, prototype_object);
    crate::object::test_seed_class_decl_prototype_object_root(0x5401, decl_prototype_object);
    crate::object::test_seed_class_parent_closure_root(0x5401, parent_closure);

    let twin = young_leaf();
    let _ = gc_collect_minor();

    let dynamic_bits = crate::object::test_class_dynamic_prop_root_bits(0x5401, "dyn");

    let cached_bits = crate::object::test_class_prototype_method_value_root_bits(0x5401, "bound");
    let prototype_object_after = crate::object::test_class_prototype_object_root_addr(0x5401);
    let decl_prototype_object_after =
        crate::object::test_class_decl_prototype_object_root_addr(0x5401);
    let parent_closure_after = crate::object::test_class_parent_closure_root_addr(0x5401);
    let value_after = (dynamic_bits & POINTER_MASK) as usize;
    let key_after_bits = js_shadow_slot_get(0);

    assert_eq!(dynamic_bits & TAG_MASK, STRING_TAG);
    assert_eq!(cached_bits, dynamic_bits);
    assert!(
        crate::gc::kept_in_place(value_after, value),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(value_after));
    assert!(
        crate::gc::kept_in_place(prototype_object_after, prototype_object),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(prototype_object_after));
    assert!(crate::object::is_registered_class_prototype_object(
        prototype_object_after
    ));
    assert_eq!(
        cell_generation(twin),
        None,
        "the same collection frees an unrooted twin"
    );
    assert!(
        crate::gc::kept_in_place(decl_prototype_object_after, decl_prototype_object),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(
        decl_prototype_object_after
    ));
    assert!(
        crate::gc::kept_in_place(parent_closure_after, parent_closure),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(parent_closure_after));
    assert!(
        crate::gc::kept_in_place(key_after_bits, ptr_bits(key)),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
}

#[test]
fn test_function_owned_prototype_registration_survives_a_move() {
    let _guard = CopyingNurseryTestGuard::new(1);
    crate::object::test_clear_class_side_table_roots();
    gc_register_mutable_root_scanner(crate::object::scan_class_side_table_roots_mut);

    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    let func = crate::arena::arena_alloc_gc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    ) as usize;
    unsafe { init_test_closure(func as *mut u8) };
    js_shadow_slot_set(0, ptr_bits(func));
    let before = young_leaf();
    let _ = unsafe {
        crate::object::js_register_function_prototype_method(
            f64::from_bits(ptr_bits(func)),
            b"before".as_ptr(),
            6,
            f64::from_bits(string_bits(before)),
        )
    };

    let _ = gc_collect_minor();

    let func_after_bits = js_shadow_slot_get(0);
    assert!(
        crate::gc::kept_in_place(func_after_bits, ptr_bits(func)),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(
        (func_after_bits & POINTER_MASK) as usize
    ));

    let after = young_leaf();
    let _ = unsafe {
        crate::object::js_register_function_prototype_method(
            f64::from_bits(func_after_bits),
            b"after".as_ptr(),
            5,
            f64::from_bits(string_bits(after)),
        )
    };

    let stored = unsafe {
        crate::object::js_get_function_prototype_method(
            f64::from_bits(func_after_bits),
            b"before".as_ptr(),
            6,
        )
    };
    assert_eq!(stored.to_bits() & TAG_MASK, STRING_TAG);
    assert!(
        crate::gc::kept_in_place(stored.to_bits() & POINTER_MASK, before as u64),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
}

#[test]
fn test_copying_minor_rewrites_symbol_side_table_roots_and_lookups() {
    let _guard = CopyingNurseryTestGuard::new(1);
    // Class symbols now belong to the pinned function's traced bag. Install
    // its production scanners, retaining every actual-relocation assertion.
    gc_register_mutable_root_scanner(crate::gc::scan_pinned_object_roots_mut);
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);

    // Array symbols and class symbols both live in owned holder slots.
    let owner = crate::array::js_array_alloc(0) as usize;
    let sym_key = unsafe { alloc_nursery_test_symbol() };
    let value = young_leaf();
    let static_sym_key = unsafe { alloc_nursery_test_symbol() };
    let static_value = young_leaf();
    js_shadow_slot_set(0, ptr_bits(owner));

    unsafe {
        crate::symbol::js_object_set_symbol_property(
            f64::from_bits(ptr_bits(owner)),
            f64::from_bits(ptr_bits(sym_key)),
            f64::from_bits(string_bits(value)),
        );
        crate::symbol::js_class_register_static_symbol(
            0x5402,
            f64::from_bits(ptr_bits(static_sym_key)),
            f64::from_bits(string_bits(static_value)),
        );
    }

    let static_owner = crate::object::class_value::class_value_ptr(0x5402) as usize;
    let array_bag = unsafe { crate::array::array_property_bag(owner as *const crate::ArrayHeader) };
    let static_bag = unsafe { crate::closure::props::bag_of(static_owner) };
    let twin = young_leaf();
    let _ = gc_collect_minor();
    assert!(
        crate::gc::kept_in_place(
            unsafe { crate::closure::props::bag_of(static_owner) },
            static_bag
        ),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );

    let owner_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let array_bag_after =
        unsafe { crate::array::array_property_bag(owner_after as *const crate::ArrayHeader) };
    assert!(
        crate::gc::kept_in_place(array_bag_after, array_bag),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let entries = unsafe { crate::object::shaped_symbols::entries(owner_after, false) };
    assert_eq!(entries.len(), 1);
    let (sym_key_after, value_bits_after) = entries[0];
    let value_after = (value_bits_after & POINTER_MASK) as usize;
    let static_entries = crate::symbol::test_class_static_symbol_roots_for_class(0x5402);
    assert_eq!(static_entries.len(), 1);
    let (static_sym_key_after, static_value_bits_after) = static_entries[0];
    let static_value_after = (static_value_bits_after & POINTER_MASK) as usize;

    assert!(
        crate::gc::kept_in_place(owner_after, owner),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(sym_key_after, sym_key),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(value_after, value),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(static_sym_key_after, static_sym_key),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(static_value_after, static_value),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(owner_after));
    assert!(crate::arena::pointer_in_nursery(sym_key_after));
    assert!(crate::arena::pointer_in_nursery(value_after));
    assert!(crate::arena::pointer_in_nursery(static_sym_key_after));
    assert!(crate::arena::pointer_in_nursery(static_value_after));
    assert!(crate::symbol::is_registered_symbol(sym_key_after));
    assert!(crate::symbol::is_registered_symbol(static_sym_key_after));
    assert_eq!(
        cell_generation(twin),
        None,
        "the same collection frees an unrooted twin"
    );

    let moved_owner = f64::from_bits(ptr_bits(owner_after));
    let moved_sym = f64::from_bits(ptr_bits(sym_key_after));
    let moved_static_sym = f64::from_bits(ptr_bits(static_sym_key_after));
    let class_ref = crate::object::class_value::class_value(0x5402);
    unsafe {
        assert_eq!(
            crate::symbol::js_object_get_symbol_property(moved_owner, moved_sym).to_bits(),
            value_bits_after
        );
        assert_eq!(
            crate::symbol::js_object_get_symbol_property(class_ref, moved_static_sym).to_bits(),
            static_value_bits_after
        );
    }
}

#[test]
fn test_copying_minor_rewrites_old_overflow_object_child_without_reentrant_borrow() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    // This focused fixture bypasses the normal runtime initialization that
    // registers the shape table's authoritative shared keys edge.
    crate::gc::gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);

    let (owner, _) = unsafe { alloc_old_test_object(8) };
    let owner_addr = owner as usize;
    assert!(crate::arena::pointer_in_old_gen(owner_addr));
    js_shadow_slot_set(0, ptr_bits(owner_addr));

    for i in 0..8 {
        let name = format!("k{i}");
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(owner, key, i as f64);
    }

    let child = crate::object::js_object_alloc(0, 0) as usize;
    let child_header = unsafe { header_from_user_ptr(child as *const u8) };
    unsafe {
        assert_eq!((*child_header).obj_type, GC_TYPE_OBJECT);
    }
    assert!(crate::arena::pointer_in_nursery(child));

    let overflow_key = crate::string::js_string_from_bytes(b"k8".as_ptr(), 2);
    crate::object::js_object_set_field_by_name(
        owner,
        overflow_key,
        f64::from_bits(ptr_bits(child)),
    );
    assert_eq!(
        crate::object::test_overflow_field_bits(owner_addr, 8) & POINTER_MASK,
        child as u64
    );
    assert!(
        crate::pheap::remset_len() > 0,
        "old overflow slot write must enter remembered metadata"
    );

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let owner_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let child_after =
        (crate::object::test_overflow_field_bits(owner_addr, 8) & POINTER_MASK) as usize;

    assert_young_collection(&trace);
    assert_eq!(owner_after, owner_addr);
    assert!(
        crate::gc::kept_in_place(child_after, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::arena::pointer_in_nursery(child_after));
    // The owner and its key-list backings record slots (bits), which the
    // minor visits without an owner scan; the rewritten child above is the check.
    assert!(
        trace.remembered_set.dirty_pages_scanned <= 2,
        "old owner page plus overflow Vec page should bound copied-minor scanning"
    );
    assert!(
        trace.remembered_set.dirty_slots_scanned <= 32,
        "overflow regression should scan only the dirty owner slots"
    );

    for _ in 0..3 {
        let _ = gc_collect_minor();
    }
    let promoted = (crate::object::test_overflow_field_bits(owner_addr, 8) & POINTER_MASK) as usize;
    assert!(crate::arena::pointer_in_old_gen(promoted));
    let stats = verify_old_to_young_edges_covered();
    assert_eq!(
        stats.checked_old_to_young_edges, 0,
        "old overflow edge should stop being old-to-young once the child promotes"
    );
    assert_eq!(stats.missing_edges, 0);
}
