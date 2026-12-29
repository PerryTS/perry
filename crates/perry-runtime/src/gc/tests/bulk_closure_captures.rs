//! Bulk capture births must refresh raw boxes and tagged pointers when the
//! allocation itself moves them, and retain their shared identities afterwards.
use super::support::*;
use crate::codegen_abi::LayoutWord;
use crate::gc::*;

extern "C" fn captured_body(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

static BODY: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
    captured_body as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
);

#[test]
fn small_birth_preserves_body_shape_flags_and_fresh_identity() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let cell = crate::r#box::js_box_alloc_bits(17.0f64.to_bits() as i64);
    let captures = [ptr_bits(cell as usize), crate::value::TAG_UNDEFINED];
    let count = crate::closure::CAPTURES_THIS_FLAG | crate::closure::NO_THIS_REBIND_FLAG | 2;
    let expected_shape = crate::closure::shape::birth_shape_for_body(&BODY);
    let first = crate::closure::js_closure_alloc_small(
        &BODY,
        (u64::from(expected_shape.0) << 32) | u64::from(count),
        captures[0],
        captures[1],
        0,
    );
    let second = crate::closure::js_closure_alloc_small(
        &BODY,
        (u64::from(expected_shape.0) << 32) | u64::from(count),
        captures[0],
        captures[1],
        0,
    );
    assert_ne!(
        first, second,
        "each evaluation has its own function identity"
    );
    for closure in [first, second] {
        unsafe {
            assert_eq!(
                (*closure).info,
                &BODY as *const crate::closure::JsFunctionInfo
            );
            assert_eq!((*closure).shape_id, expected_shape);
            assert_eq!((*closure).capture_count, count);
            let slots = crate::closure::closure_capture_slots_mut(closure);
            assert_eq!(*slots, ptr_bits(cell as usize), "box identity stays shared");
            assert_eq!(*slots.add(1), captures[1]);
            let header = header_from_user_ptr(closure as *const u8);
            assert_ne!((*header).gc_flags & GC_FLAG_ARENA, 0);
            assert_eq!(
                (*header)._reserved & GC_LAYOUT_STATE_MASK,
                GC_LAYOUT_UNKNOWN,
                "non-collecting boxed birth retains the nursery scan policy"
            );
        }
    }
}

#[test]
fn large_malloc_bulk_boxed_birth_preserves_young_captures() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let cell = crate::r#box::js_box_alloc_bits(17.0f64.to_bits() as i64);
    let mut captures = vec![crate::value::TAG_UNDEFINED; LARGE_OBJECT_THRESHOLD_BYTES / 8 + 64];
    captures[0] = ptr_bits(cell as usize);
    let closure = crate::closure::js_closure_alloc_init_boxed(
        std::ptr::null(),
        captures.len() as u32,
        captures.as_ptr(),
    );
    unsafe {
        assert_eq!(
            (*header_from_user_ptr(closure as *const u8)).gc_flags & GC_FLAG_ARENA,
            0,
            "this fixture must exercise the malloc fallback"
        );
    }
    assert!(malloc_user_ptr_tracked(closure as *mut u8));
    js_shadow_slot_set(0, ptr_bits(closure as usize));
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let current = (crate::closure::js_closure_get_capture_bits(closure, 0) & POINTER_MASK)
        as *mut crate::r#box::Box;
    assert!(
        crate::gc::kept_in_place(cell, current),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(crate::r#box::js_box_get(current), 17.0);
}

#[test]
fn old_arena_bulk_capture_install_remembers_young_box() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let cell = crate::r#box::js_box_alloc_bits(17.0f64.to_bits() as i64);
    let closure = crate::arena::arena_alloc_gc_old_born_tenured(
        crate::closure::closure_payload_size(1),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    ) as *mut crate::closure::ClosureHeader;
    unsafe {
        (*closure).capture_count = 1;
        (*closure).shape_id = LayoutWord(0);
        (*closure).info = super::support::test_closure_info();
        // GC_STORE_AUDIT(INIT): fresh test closure, null props edge.
        (*closure).props = std::ptr::null_mut();
        layout_init_pointer_free(closure as *mut u8);
        assert_ne!(
            (*header_from_user_ptr(closure as *const u8)).gc_flags & GC_FLAG_TENURED,
            0
        );
        crate::closure::closure_install_boxed_captures(closure, &[ptr_bits(cell as usize)]);
    }
    assert!(
        crate::pheap::remset_len() > 0,
        "old birth must remember the young box"
    );
    js_shadow_slot_set(0, ptr_bits(closure as usize));
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let current = (crate::closure::js_closure_get_capture_bits(closure, 0) & POINTER_MASK)
        as *mut crate::r#box::Box;
    assert!(
        crate::gc::kept_in_place(cell, current),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(crate::r#box::js_box_get(current), 17.0);
}

#[test]
fn small_birth_survives_collection_inside_allocation() {
    birth_survives_collection_inside_allocation(true);
}

#[test]
fn larger_fixed_birth_survives_collection_inside_allocation() {
    birth_survives_collection_inside_allocation(false);
}

fn birth_survives_collection_inside_allocation(small: bool) {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let child = young_leaf();
    let cell = crate::r#box::js_box_alloc_bits(string_bits(child) as i64);
    let flags = crate::closure::CAPTURES_THIS_FLAG | crate::closure::NO_THIS_REBIND_FLAG;
    let captures = [
        ptr_bits(cell as usize),
        string_bits(child),
        42.0f64.to_bits(),
        crate::value::TAG_UNDEFINED,
        19.0f64.to_bits(),
    ];
    let count = if small { 3 } else { captures.len() as u32 };
    super::runtime_roots::force_next_general_arena_alloc_slow();
    crate::gc::testing::poison();
    arm_birth_collection(&triggers);

    let header =
        (u64::from(crate::codegen_abi::FUNCTION_LAYOUT_WORD) << 32) | u64::from(flags | count);
    let closure = if small {
        crate::closure::js_closure_alloc_small(
            std::ptr::null(),
            header,
            captures[0],
            captures[1],
            captures[2],
        )
    } else {
        crate::closure::js_closure_alloc_fixed(std::ptr::null(), header, captures.as_ptr())
    };
    // Inspect the installed words before a getter or another collection can
    // follow forwarding pointers and conceal a missing post-allocation reload.
    let installed = unsafe {
        std::slice::from_raw_parts(crate::closure::closure_capture_slots_mut(closure), 3)
    };
    assert!(
        crate::gc::kept_in_place(installed[0], captures[0]),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(installed[1], captures[1]),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(installed[2], captures[2], "numeric bits must stay exact");
    assert_eq!(
        captures[0],
        ptr_bits(cell as usize),
        "input buffer is not a mutable root"
    );
    assert_eq!(captures[1], string_bits(child));
    js_shadow_slot_set(0, ptr_bits(closure as usize));
    let moved_cell = (crate::closure::js_closure_get_capture_bits(closure, 0) & POINTER_MASK)
        as *mut crate::r#box::Box;
    let moved_child = crate::closure::js_closure_get_capture_bits(closure, 1) & POINTER_MASK;
    assert!(
        crate::gc::kept_in_place(moved_cell, cell),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(moved_child as usize, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        crate::r#box::js_box_get_bits(moved_cell) as u64,
        string_bits(moved_child as usize)
    );
    unsafe {
        assert_eq!((*closure).capture_count, flags | count);
        assert_eq!(
            (*header_from_user_ptr(closure as *const u8))._reserved & GC_LAYOUT_STATE_MASK,
            GC_LAYOUT_UNKNOWN,
            "boxed birth retains its capture policy in the header"
        );
    }

    let second_captures = [ptr_bits(moved_cell as usize)];
    let second = crate::closure::js_closure_alloc_small(
        std::ptr::null(),
        (u64::from(crate::codegen_abi::FUNCTION_LAYOUT_WORD) << 32) | 1,
        second_captures[0],
        0,
        0,
    );
    assert_ne!(
        (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::closure::ClosureHeader,
        second,
        "closure evaluations retain fresh identity"
    );
    let scope = RuntimeHandleScope::new();
    let second_root = scope.root_raw_mut_ptr(second);
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let first = (js_shadow_slot_get(0) & POINTER_MASK) as *const crate::closure::ClosureHeader;
    let second = second_root.get_raw_mut_ptr::<crate::closure::ClosureHeader>();
    let first_cell = (crate::closure::js_closure_get_capture_bits(first, 0) & POINTER_MASK)
        as *mut crate::r#box::Box;
    assert_eq!(
        first_cell as i64,
        (crate::closure::js_closure_get_capture_bits(second, 0) & POINTER_MASK) as i64
    );
    crate::r#box::js_box_set(first_cell, 99.0);
    assert_eq!(crate::r#box::js_box_get(first_cell), 99.0);
}

#[test]
fn plain_bulk_birth_refreshes_tagged_captures_inside_allocation() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let child = young_leaf();
    let captures = [string_bits(child), crate::value::TAG_UNDEFINED];
    super::runtime_roots::force_next_general_arena_alloc_slow();
    crate::gc::testing::poison();
    arm_birth_collection(&triggers);
    let closure = crate::closure::js_closure_alloc_init(std::ptr::null(), 2, captures.as_ptr());
    let installed = unsafe { *crate::closure::closure_capture_slots_mut(closure) };
    assert!(
        crate::gc::kept_in_place(installed, captures[0]),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let current = crate::closure::js_closure_get_capture_bits(closure, 0) & POINTER_MASK;
    assert!(
        crate::gc::kept_in_place(current as usize, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(build_valid_pointer_set().contains(&(current as usize)));
    assert_eq!(
        crate::closure::js_closure_get_capture_bits(closure, 1),
        captures[1]
    );
}

static OWN2_BODY: crate::closure::JsFunctionInfo = {
    let mut info = crate::closure::JsFunctionInfo::of(
        captured_body as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
    );
    info.own_slots = 2;
    info
};

/// A body's own slots follow its captures and are traced with them: a moving
/// minor rewrites a young value held in an own slot exactly as one held in a
/// capture.
#[test]
fn own_slots_after_captures_are_traced_and_rewritten_by_a_moving_minor() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let cap = crate::r#box::js_box_alloc_bits(5.0f64.to_bits() as i64);
    let own_a = crate::r#box::js_box_alloc_bits(17.0f64.to_bits() as i64);
    let own_b = crate::r#box::js_box_alloc_bits(29.0f64.to_bits() as i64);
    let closure = crate::arena::arena_alloc_gc_old_born_tenured(
        crate::closure::closure_payload_size(1 + 2),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    ) as *mut crate::closure::ClosureHeader;
    let boxes = [cap, own_a, own_b];
    unsafe {
        (*closure).capture_count = 1;
        (*closure).shape_id = LayoutWord(0);
        (*closure).info = &OWN2_BODY;
        // GC_STORE_AUDIT(INIT): fresh test closure, null props edge.
        (*closure).props = std::ptr::null_mut();
        layout_init_pointer_free(closure as *mut u8);
        let slots = crate::closure::closure_capture_slots_mut(closure);
        for (i, cell) in boxes.iter().enumerate() {
            // GC_STORE_AUDIT(INIT): fresh test closure slot, then barriers below.
            std::ptr::write(slots.add(i), ptr_bits(*cell as usize));
        }
        crate::closure::rebuild_closure_layout_and_barriers(closure, 3);
    }
    js_shadow_slot_set(0, ptr_bits(closure as usize));
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    let slots = unsafe { crate::closure::closure_capture_slots_mut(closure) };
    for (i, (cell, want)) in boxes.iter().zip([5.0, 17.0, 29.0]).enumerate() {
        let current = unsafe { (*slots.add(i) & POINTER_MASK) as *mut crate::r#box::Box };
        assert!(
            crate::gc::kept_in_place(*cell, current),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(crate::r#box::js_box_get(current), want, "slot {i}");
    }
}

/// The child-slot enumeration that a full collection marks through lists a
/// function's own slots after its captures: a value held only in an own slot
/// is a child edge of the function. Function prototypes are born old, so a
/// moving minor never relocates one and only this enumeration keeps a
/// prototype held in its function's `prototype` slot alive (k-fix
/// kp_f28_gc_proto_major; sabotage `+ 0 * own_slots` drops the count to 1).
#[test]
fn own_slots_after_captures_are_child_edges_of_the_full_mark() {
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let boxes = [5.0f64, 17.0, 29.0].map(|v| crate::r#box::js_box_alloc_bits(v.to_bits() as i64));
    let closure = crate::arena::arena_alloc_gc_old_born_tenured(
        crate::closure::closure_payload_size(1 + 2),
        std::mem::align_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    ) as *mut crate::closure::ClosureHeader;
    unsafe {
        (*closure).capture_count = 1;
        (*closure).shape_id = LayoutWord(0);
        (*closure).info = &OWN2_BODY;
        // GC_STORE_AUDIT(INIT): fresh test closure, null props edge.
        (*closure).props = std::ptr::null_mut();
        layout_init_pointer_free(closure as *mut u8);
        let slots = crate::closure::closure_capture_slots_mut(closure);
        for (i, cell) in boxes.iter().enumerate() {
            // GC_STORE_AUDIT(INIT): fresh test closure slot, then barriers below.
            std::ptr::write(slots.add(i), ptr_bits(*cell as usize));
        }
        crate::closure::rebuild_closure_layout_and_barriers(closure, 3);
    }
    assert_eq!(
        test_heap_child_slot_count(closure as *mut u8),
        3,
        "the capture and both own slots are child edges"
    );
}
