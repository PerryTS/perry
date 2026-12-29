use super::*;

#[test]
fn test_layout_mask_overflow_fields_and_array_grow_transfer() {
    clear_marks();
    clear_mark_seeds();
    // #6812 spill: overflow writes now allocate GC memory (meta record +
    // spill buffer), so an automatic minor GC mid-build could move `obj`
    // out from under this test's raw pointers. The test asserts layout and
    // tracing, not move-resilience — pin the heap while building.
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();

    let child = crate::string::js_string_from_bytes(b"overflow-child".as_ptr(), 14) as *mut u8;
    let child_header = unsafe { header_from_user_ptr(child) };
    let obj = crate::object::js_object_alloc(0, 0);
    for i in 0..9 {
        let name = format!("k{i}");
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let value = if i == 8 {
            f64::from_bits(STRING_TAG | (child as u64 & POINTER_MASK))
        } else {
            i as f64
        };
        crate::object::js_object_set_field_by_name(obj, key, value);
    }

    // #6812 spill: the k8 pointer lives in the object-owned Array buffer,
    // which still keeps a pointer mask. With no spill, the owner's shape
    // selects every Any slot and the trace below is the correctness check.
    {
        let spill = crate::object::test_spill_buffer_addr(obj as usize);
        assert_ne!(spill, 0, "overflow write must have created a spill buffer");
        assert_eq!(test_layout_pointer_slot_count(spill, 9), None);
    }
    let valid_ptrs = build_valid_pointer_set();
    let mut worklist = Vec::new();
    unsafe {
        trace_object(obj as *mut u8, &valid_ptrs, &mut worklist);
        // #6812 spill: the overflow value is no longer owner-adjacent — the
        // chain is obj → meta record → spill buffer → child, so drain the
        // worklist exactly like production marking does instead of relying
        // on a single hop.
        while let Some(queued) = worklist.pop() {
            let user = (queued as *mut u8).add(crate::gc::GC_HEADER_SIZE);
            trace_object(user, &valid_ptrs, &mut worklist);
        }
    }
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(child_header)), 0);
    }

    // Use the first mask-bearing payload size. Smaller arrays deliberately
    // stay in the tag-checked `GC_LAYOUT_UNKNOWN` state, so they have no mask
    // for this grow/transfer test to exercise.
    let arr = crate::array::js_array_alloc_with_length(4);
    crate::array::js_array_set_f64(
        arr,
        0,
        f64::from_bits(STRING_TAG | (child as u64 & POINTER_MASK)),
    );
    let grown = crate::array::js_array_grow(arr, 128);
    assert_eq!(test_layout_pointer_slot_count(grown as usize, 4), None);

    let moved = crate::array::js_array_alloc_with_length(4);
    unsafe {
        model_relocation_header_copy(grown as usize, moved as usize);
        layout_transfer(grown as *mut u8, moved as *mut u8);
    }
    assert_eq!(test_layout_pointer_slot_count(moved as usize, 4), None);

    clear_marks();
    clear_mark_seeds();
}

#[test]
fn test_trace_array_uses_pointer_layout_mask() {
    clear_marks();
    clear_mark_seeds();

    let numeric = crate::array::js_array_alloc_with_length(3);
    crate::array::js_array_set_f64(numeric, 0, 1.0);
    crate::array::js_array_set_f64(numeric, 1, 2.0);
    crate::array::js_array_set_f64(numeric, 2, 3.0);
    assert_eq!(test_layout_pointer_slot_count(numeric as usize, 3), Some(0));
    assert_eq!(test_heap_child_slot_count(numeric as *mut u8), 0);

    let valid_ptrs = build_valid_pointer_set();
    assert!(try_mark_value(
        POINTER_TAG | (numeric as u64 & POINTER_MASK),
        &valid_ptrs
    ));
    test_reset_trace_slot_reads();
    trace_marked_objects::<{ cfg!(test) }>(&valid_ptrs);
    assert_eq!(test_trace_slot_reads(), 0);
    clear_marks();
    clear_mark_seeds();

    let child = crate::string::js_string_from_bytes(b"array-child".as_ptr(), 11) as *mut u8;
    let child_header = unsafe { header_from_user_ptr(child) };
    let mixed = crate::array::js_array_alloc_with_length(4);
    crate::array::js_array_set_f64(mixed, 0, 1.0);
    crate::array::js_array_set_f64(
        mixed,
        1,
        f64::from_bits(STRING_TAG | (child as u64 & POINTER_MASK)),
    );
    crate::array::js_array_set_f64(mixed, 2, 3.0);
    crate::array::js_array_set_f64(mixed, 3, 4.0);
    assert_eq!(test_layout_pointer_slot_count(mixed as usize, 4), None);

    let valid_ptrs = build_valid_pointer_set();
    assert!(try_mark_value(
        POINTER_TAG | (mixed as u64 & POINTER_MASK),
        &valid_ptrs
    ));
    test_reset_trace_slot_reads();
    trace_marked_objects::<{ cfg!(test) }>(&valid_ptrs);
    assert_eq!(test_trace_slot_reads(), 4);
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(child_header)), 0);
    }

    clear_marks();
    clear_mark_seeds();
}

fn trace_array_root(arr: *mut crate::array::ArrayHeader) {
    clear_marks();
    clear_mark_seeds();

    let valid_ptrs = build_valid_pointer_set();
    // The array itself is the one seed: a page mark is not cleared by hand, so
    // it is queued directly instead of through `try_mark_value`.
    push_mark_seed(unsafe { header_from_user_ptr(arr as *const u8) as *mut GcHeader });
    test_reset_trace_slot_reads();
    trace_marked_objects::<{ cfg!(test) }>(&valid_ptrs);
}

fn assert_array_root_trace_reads(arr: *mut crate::array::ArrayHeader, expected_reads: usize) {
    trace_array_root(arr);
    assert_eq!(test_trace_slot_reads(), expected_reads);
}

fn assert_numeric_array_trace_free(arr: *mut crate::array::ArrayHeader, len: usize) {
    assert_eq!(test_layout_pointer_slot_count(arr as usize, len), Some(0));
    assert_eq!(test_heap_child_slot_count(arr as *mut u8), 0);
    assert_array_root_trace_reads(arr, 0);
}

#[test]
fn test_array_numeric_producers_stay_pointer_free() {
    clear_marks();
    clear_mark_seeds();

    let values = [1.0, 2.5, 3.0, 4.25];
    let from_f64 = crate::array::js_array_from_f64(values.as_ptr(), values.len() as u32);
    assert_numeric_array_trace_free(from_f64, values.len());

    let keys_src = crate::array::js_array_alloc_with_length(4);
    for i in 0..4 {
        crate::array::js_array_set_f64(keys_src, i, (i + 10) as f64);
    }
    let keys = crate::array::js_array_keys(keys_src);
    assert_numeric_array_trace_free(keys, 4);

    let filled = crate::array::js_array_alloc_with_length(4);
    crate::array::js_array_fill(filled, 42.0);
    assert_numeric_array_trace_free(filled, 4);

    let cloned = crate::array::js_array_clone(filled);
    assert_numeric_array_trace_free(cloned, 4);

    let concat_dest = crate::array::js_array_alloc(0);
    let concatenated = crate::array::js_array_concat(concat_dest, filled);
    assert_numeric_array_trace_free(concatenated, 4);

    crate::array::js_array_copy_within(concatenated, 1.0, 0.0, 0, 0.0);
    assert_numeric_array_trace_free(concatenated, 4);

    clear_marks();
    clear_mark_seeds();
}

#[test]
fn test_array_mixed_bulk_producers_preserve_pointer_layout() {
    // Counts exact trace reads: keep this thread unseeded (see test_support).
    crate::test_support::opt_out_of_thread_bootstrap();
    // Iterator result arrays allocate their named-property layout. Register
    // its static descriptor explicitly: this fixture suppresses the ordinary
    // state bootstrap and must also work as the first test in a process.
    crate::object::layout_desc::seed_static_atoms();
    crate::object::layout_desc::register_static_layouts();
    clear_marks();
    clear_mark_seeds();

    let child = crate::string::js_string_from_bytes(b"bulk-child".as_ptr(), 10) as *mut u8;
    let child_header = unsafe { header_from_user_ptr(child) };
    let child_box = f64::from_bits(STRING_TAG | (child as u64 & POINTER_MASK));

    let src = crate::array::js_array_alloc_with_length(4);
    crate::array::js_array_set_f64(src, 0, 1.0);
    crate::array::js_array_set_f64(src, 1, child_box);
    crate::array::js_array_set_f64(src, 2, 2.0);
    crate::array::js_array_set_f64(src, 3, 3.0);

    let cloned = crate::array::js_array_clone(src);
    assert_eq!(test_layout_pointer_slot_count(cloned as usize, 4), None);
    assert_array_root_trace_reads(cloned, 4);
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(child_header)), 0);
    }
    clear_marks();
    clear_mark_seeds();

    // A roomy destination retains the append-time mask proof. Request that
    // capacity explicitly instead of depending on the empty-array minimum.
    let concatenated = crate::array::js_array_concat(crate::array::js_array_alloc(8), src);
    assert_eq!(
        test_layout_pointer_slot_count(concatenated as usize, 4),
        None
    );
    assert_array_root_trace_reads(concatenated, 4);
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(child_header)), 0);
    }
    clear_marks();
    clear_mark_seeds();

    // A small destination settles on the tag scan while its mixed prefix is
    // built. It must still trace the pointer, even without a per-object mask.
    let small = crate::array::js_array_concat(crate::array::js_array_alloc_literal(0), src);
    assert_eq!(test_layout_pointer_slot_count(small as usize, 4), None);
    assert_array_root_trace_reads(small, 4);
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(child_header)), 0);
    }
    clear_marks();
    clear_mark_seeds();

    let set = crate::set::js_set_alloc(4);
    let set = crate::set::js_set_add(set, child_box);
    let set_arr = crate::set::js_set_to_array(set);
    // A one-element result carries no mask: over a single slot a mask selects
    // exactly what the tracer's tag check already selects, so it is pure
    // side-table cost and `layout_note_slot` declines it. What this test is
    // actually about — that the bulk producer leaves a layout the tracer can
    // follow to the child — is asserted below, unchanged: one slot read, child
    // marked.
    assert_eq!(test_layout_pointer_slot_count(set_arr as usize, 1), None);
    // The result owns one element and its named-layout edge. The named
    // layout also traces its declared key/symbol graph; those descriptor
    // edges are separate from this array's payload-layout assertion.
    assert_eq!(test_heap_child_slot_count(set_arr.cast()), 2);
    trace_array_root(set_arr);
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(child_header)), 0);
    }
    clear_marks();
    clear_mark_seeds();

    let map = crate::map::js_map_alloc(4);
    let map = crate::map::js_map_set(map, 7.0, child_box);
    let entries = crate::map::js_map_entries(map);
    // One entry, so the outer array is single-slot and carries no mask for the
    // same reason as the set above; the two-slot pair it holds also stays in
    // the tag-checked scan regime. Both are traced either way, which is what
    // the reads assertion and the child's mark bit below check.
    assert_eq!(test_layout_pointer_slot_count(entries as usize, 1), None);
    let pair_box = crate::array::js_array_get_f64(entries, 0);
    let pair = (pair_box.to_bits() & POINTER_MASK) as *mut crate::array::ArrayHeader;
    assert_eq!(test_layout_pointer_slot_count(pair as usize, 2), None);
    assert_eq!(test_heap_child_slot_count(entries.cast()), 2);
    assert_eq!(test_heap_child_slot_count(pair.cast()), 2);
    trace_array_root(entries);
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(child_header)), 0);
    }
    clear_marks();
    clear_mark_seeds();

    // A mixed payload stays tag-scanned after its last pointer is overwritten.
    let overwritten = crate::array::js_array_alloc_with_length(4);
    crate::array::js_array_set_f64(overwritten, 0, child_box);
    assert_eq!(
        test_layout_pointer_slot_count(overwritten as usize, 4),
        None
    );
    crate::array::js_array_set_f64(overwritten, 0, 99.0);
    assert_eq!(
        test_layout_pointer_slot_count(overwritten as usize, 4),
        None
    );
    assert_array_root_trace_reads(overwritten, 4);

    clear_marks();
    clear_mark_seeds();
}

/// `length = 0` keeps an all-pointer array all-pointer (the state a declared
/// `[]` literal starts in) so a reused pool bucket's first push needs no
/// layout transition, while a numeric array keeps its raw-f64 claim.
#[test]
fn test_truncate_to_zero_keeps_the_layout_the_history_predicts() {
    clear_marks();
    clear_mark_seeds();

    // Pointer bucket: three heap strings, then emptied.
    let mut bucket = crate::array::js_array_alloc(4);
    for name in [&b"a-child"[..], &b"b-child"[..], &b"c-child"[..]] {
        let child =
            crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32) as *mut u8;
        let boxed = f64::from_bits(STRING_TAG | (child as u64 & POINTER_MASK));
        bucket = crate::array::js_array_push_f64(bucket, boxed);
    }
    let before = unsafe { crate::array::array_object_flags_resolved(bucket) };
    assert_eq!(
        before & (crate::gc::GC_LAYOUT_STATE_MASK | crate::gc::GC_LAYOUT_ALL_POINTERS),
        crate::gc::GC_LAYOUT_SIDE_MASK | crate::gc::GC_LAYOUT_ALL_POINTERS,
        "premise: three pointer pushes leave the bucket SIDE_MASK | ALL_POINTERS"
    );
    crate::array::js_array_set_length(bucket, 0.0);
    let after = unsafe { crate::array::array_object_flags_resolved(bucket) };
    assert_eq!(
        after & (crate::gc::GC_LAYOUT_STATE_MASK | crate::gc::GC_LAYOUT_ALL_POINTERS),
        crate::gc::GC_LAYOUT_SIDE_MASK | crate::gc::GC_LAYOUT_ALL_POINTERS,
        "an emptied all-pointer bucket must stay all-pointer for its next fill"
    );
    assert_eq!(
        after & crate::gc::GC_ARRAY_RAW_F64_LAYOUT,
        0,
        "and must not claim a raw-f64 layout it will never use"
    );
    // A non-pointer store into the emptied bucket still demotes the claim.
    bucket = crate::array::js_array_push_f64(bucket, 7.0);
    let demoted = unsafe { crate::array::array_object_flags_resolved(bucket) };
    assert_ne!(
        demoted & (crate::gc::GC_LAYOUT_STATE_MASK | crate::gc::GC_LAYOUT_ALL_POINTERS),
        crate::gc::GC_LAYOUT_SIDE_MASK | crate::gc::GC_LAYOUT_ALL_POINTERS,
        "a number pushed into the kept all-pointer state must leave it"
    );
    assert_eq!(
        test_layout_pointer_slot_count(bucket as usize, 1),
        None,
        "the demotion is to the conservative tag scan (UNKNOWN), the same state a \
         declared literal takes on its first non-pointer store"
    );

    // Numeric array: the raw-f64 claim survives truncation as before.
    let mut nums = crate::array::js_array_alloc(4);
    nums = crate::array::js_array_push_f64(nums, 1.0);
    nums = crate::array::js_array_push_f64(nums, 2.0);
    crate::array::js_array_set_length(nums, 0.0);
    let flags = unsafe { crate::array::array_object_flags_resolved(nums) };
    assert_eq!(
        flags & crate::gc::GC_LAYOUT_STATE_MASK,
        crate::gc::GC_LAYOUT_POINTER_FREE
    );
    assert_ne!(flags & crate::gc::GC_ARRAY_RAW_F64_LAYOUT, 0);

    clear_marks();
    clear_mark_seeds();
}

#[test]
fn test_numeric_array_push_heap_value_transitions_and_traces() {
    clear_marks();
    clear_mark_seeds();

    let mut arr = crate::array::js_array_alloc(4);
    arr = crate::array::js_array_push_f64(arr, 1.0);
    arr = crate::array::js_array_push_f64(arr, 2.0);
    arr = crate::array::js_array_push_f64(arr, 3.0);
    assert_eq!(test_layout_pointer_slot_count(arr as usize, 3), Some(0));

    let child = crate::string::js_string_from_bytes(b"pushed-child".as_ptr(), 12) as *mut u8;
    let child_header = unsafe { header_from_user_ptr(child) };
    let child_box = f64::from_bits(STRING_TAG | (child as u64 & POINTER_MASK));
    let pushed = crate::array::js_array_push_f64(arr, child_box);

    assert_eq!(pushed, arr, "fixture should exercise the no-grow push path");
    assert_eq!(
        test_layout_pointer_slot_count(pushed as usize, 4),
        None,
        "heap writes into a numeric array must transition to a pointer-bearing layout"
    );

    let valid_ptrs = build_valid_pointer_set();
    assert!(try_mark_value(
        POINTER_TAG | (pushed as u64 & POINTER_MASK),
        &valid_ptrs
    ));
    test_reset_trace_slot_reads();
    trace_marked_objects::<{ cfg!(test) }>(&valid_ptrs);
    assert_eq!(test_trace_slot_reads(), 4);
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(child_header)), 0);
    }

    clear_marks();
    clear_mark_seeds();
}

#[test]
fn test_numeric_array_layout_metadata_matches_gc_scan_state() {
    clear_marks();
    clear_mark_seeds();

    let mut arr = crate::array::js_array_alloc(4);
    arr = crate::array::js_array_push_f64(arr, 1.0);
    arr = crate::array::js_array_push_f64(arr, 2.0);
    arr = crate::array::js_array_push_f64(arr, 3.0);

    assert_eq!(crate::array::js_array_is_numeric_f64_layout(arr), 1);
    assert_numeric_array_trace_free(arr, 3);

    let child = crate::string::js_string_from_bytes(b"layout-child".as_ptr(), 12) as *mut u8;
    let child_header = unsafe { header_from_user_ptr(child) };
    let child_box = f64::from_bits(STRING_TAG | (child as u64 & POINTER_MASK));
    arr = crate::array::js_array_push_f64(arr, child_box);

    assert_eq!(crate::array::js_array_is_numeric_f64_layout(arr), 0);
    assert_eq!(test_layout_pointer_slot_count(arr as usize, 4), None);

    clear_marks();
    clear_mark_seeds();
    let valid_ptrs = build_valid_pointer_set();
    assert!(!unsafe { crate::gc::mark_state::is_marked(child_header) });
    push_mark_seed(unsafe { header_from_user_ptr(arr as *const u8) as *mut GcHeader });
    test_reset_trace_slot_reads();
    trace_marked_objects::<{ cfg!(test) }>(&valid_ptrs);
    assert_eq!(test_trace_slot_reads(), 4);
    unsafe {
        assert_ne!(u8::from(crate::gc::mark_state::is_marked(child_header)), 0);
    }

    clear_marks();
    clear_mark_seeds();
}
