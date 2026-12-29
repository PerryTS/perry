use super::*;

// Real handle scopes exist only where the collector does not scan the stack.
#[cfg(target_arch = "wasm32")]
#[test]
fn test_transient_runtime_handle_slots_mark_and_rewrite() {
    clear_marks();
    clear_mark_seeds();

    let nanbox_f64_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let nanbox_u64_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let raw_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let raw_string_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_STRING);
    let heap_word_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let valid_ptrs = build_valid_pointer_set();

    let scope = RuntimeHandleScope::new();
    let nanbox_f64 = scope.root_nanbox_f64(f64::from_bits(ptr_bits(nanbox_f64_user as usize)));
    let nanbox_u64 = scope.root_nanbox_u64(string_bits(nanbox_u64_user as usize));
    let raw = scope.root_raw_mut_ptr(raw_user);
    let raw_string = scope.root_string_ptr(raw_string_user as *const crate::StringHeader);
    let heap_word = scope.root_raw_mut_ptr(heap_word_user);

    let mut marker = RuntimeRootVisitor::for_mark(&valid_ptrs);
    scan_runtime_handle_roots_mut(&mut marker);
    unsafe {
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(nanbox_f64_user)) & GC_FLAG_MARKED,
            0
        );
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(nanbox_u64_user)) & GC_FLAG_MARKED,
            0
        );
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(raw_user)) & GC_FLAG_MARKED,
            0
        );
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(raw_string_user)) & GC_FLAG_MARKED,
            0
        );
        assert_ne!(
            crate::gc::mark_state::flags(header_from_user_ptr(heap_word_user)) & GC_FLAG_MARKED,
            0
        );
    }

    assert_eq!(
        nanbox_f64.get_nanbox_f64().to_bits(),
        ptr_bits(nanbox_f64_user as usize)
    );
    assert_eq!(
        nanbox_u64.get_nanbox_u64(),
        string_bits(nanbox_u64_user as usize)
    );
    assert_eq!(raw.get_raw_mut_ptr::<u8>(), raw_user);
    assert_eq!(
        raw_string.get_raw_const_ptr::<crate::StringHeader>() as *mut u8,
        raw_string_user
    );
    heap_word.with_mut_ptr(|ptr: *mut u8| assert_eq!(ptr, heap_word_user));
}

// Real handle scopes exist only where the collector does not scan the stack.
#[cfg(target_arch = "wasm32")]
#[test]
fn test_transient_runtime_handle_scope_drop_removes_roots() {
    clear_marks();
    clear_mark_seeds();

    let user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let header = unsafe { header_from_user_ptr(user) as *mut GcHeader };
    let valid_ptrs = build_valid_pointer_set();

    {
        let scope = RuntimeHandleScope::new();
        let _handle = scope.root_nanbox_u64(ptr_bits(user as usize));
        assert!(RuntimeHandleScope::active_len_for_tests() > 0);
    }
    assert_eq!(RuntimeHandleScope::active_len_for_tests(), 0);

    let mut marker = RuntimeRootVisitor::for_mark(&valid_ptrs);
    scan_runtime_handle_roots_mut(&mut marker);
    unsafe {
        assert_eq!(
            u8::from(crate::gc::mark_state::is_marked(header)),
            0,
            "dropped handle scopes must not retain transient roots"
        );
    }
}

#[test]
fn test_transient_runtime_handle_string_concat_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let left_bytes = vec![b'a'; 600_000];
    let right_bytes = vec![b'b'; 600_000];
    let left = crate::string::js_string_from_bytes(left_bytes.as_ptr(), left_bytes.len() as u32);
    let right = crate::string::js_string_from_bytes(right_bytes.as_ptr(), right_bytes.len() as u32);

    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    let result = crate::string::js_string_concat(left, right);

    let result_scope = RuntimeHandleScope::new();
    let result_root = result_scope.root_string_ptr(result);
    drain_scheduled_minor_gc(before, "concat allocation");
    let result = result_root.get_raw_const_ptr::<crate::StringHeader>();
    unsafe {
        assert!(
            crate::gc::kept_in_place(left, left),
            "the collection must have reached the left operand at its address"
        );
        assert!(
            crate::gc::kept_in_place(right, right),
            "the collection must have reached the right operand at its address"
        );
        assert_eq!((*result).byte_len, 1_200_000);
        let data = (result as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        assert_eq!(*data, b'a');
        assert_eq!(*data.add(599_999), b'a');
        assert_eq!(*data.add(600_000), b'b');
        assert_eq!(*data.add(1_199_999), b'b');
    }
}

#[test]
fn test_dynamic_string_add_roots_left_string_across_rhs_coercion_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let left = crate::string::js_string_from_bytes(b"dyn-left-".as_ptr(), 9);
    let left_value = f64::from_bits(string_bits(left as usize));
    let left_scope = RuntimeHandleScope::new();
    let left_root = left_scope.root_string_ptr(left);

    force_next_general_arena_alloc_slow();
    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    let result = unsafe {
        crate::value::js_dynamic_string_or_number_add(
            left_value,
            f64::from_bits(crate::value::TAG_UNDEFINED),
        )
    };

    let result_root = left_scope.root_nanbox_f64(result);
    drain_scheduled_minor_gc(before, "rhs ToString allocation");
    unsafe {
        assert_string_bytes(
            left_root.get_raw_const_ptr::<crate::StringHeader>(),
            b"dyn-left-",
        );
    }

    assert!(
        crate::gc::kept_in_place(left_root.get_raw_const_ptr::<crate::StringHeader>(), left),
        "the collection must have reached the left string at its address"
    );
    let result_value = crate::value::JSValue::from_bits(result_root.get_nanbox_u64());
    assert!(result_value.is_string());
    unsafe {
        assert_string_bytes(result_value.as_string_ptr(), b"dyn-left-undefined");
    }
}

#[test]
fn test_dynamic_bigint_add_roots_both_bigint_across_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    // #2908: a BigInt operator now requires BOTH operands to be BigInt
    // (`1n + 1` throws TypeError instead of coercing). This test exercises
    // the same GC-rooting guarantee — the left BigInt must survive a minor
    // GC scheduled by the right operand's allocation — but with a second
    // BigInt operand so the dynamic add takes the (now only legal) BigInt
    // path instead of the removed mixed-coercion path.
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let cases: [(&str, unsafe extern "C" fn(f64, f64) -> f64); 2] = [
        ("dynamic add", crate::value::js_dynamic_add),
        (
            "dynamic string-or-number add",
            crate::value::js_dynamic_string_or_number_add,
        ),
    ];

    for (name, op) in cases {
        let left = crate::bigint::js_bigint_from_i64(41);
        let left_value = crate::value::js_nanbox_bigint(left as i64);
        assert!(crate::arena::pointer_in_nursery(left as usize));
        let left_scope = RuntimeHandleScope::new();
        let left_root = left_scope.root_bigint_ptr(left as *const crate::bigint::BigIntHeader);

        let right = crate::bigint::js_bigint_from_i64(1);
        let right_value = crate::value::js_nanbox_bigint(right as i64);

        force_next_general_arena_alloc_slow();
        arm_birth_collection(&trigger_guard);
        let before = gc_collection_count();
        let result = unsafe { op(left_value, right_value) };
        let result_root = left_scope.root_nanbox_f64(result);
        drain_scheduled_minor_gc(before, &format!("{name} both BigInt across GC"));

        let rooted_left = left_root.get_raw_const_ptr::<crate::bigint::BigIntHeader>();
        assert!(
            crate::gc::kept_in_place(rooted_left, left),
            "the collection must have reached the left operand at its address"
        );
        // The add reads both operands before its result is born, so the
        // right one may be dead at that collection: the sum below, computed
        // with freed cells poisoned, is what says it was not read too late.
        assert_eq!(crate::bigint::js_bigint_to_f64(rooted_left), 41.0);

        let result_value = crate::value::JSValue::from_bits(result_root.get_nanbox_u64());
        assert!(result_value.is_bigint(), "{name} should return a BigInt");
        assert_eq!(
            crate::bigint::js_bigint_to_f64(result_value.as_bigint_ptr()),
            42.0
        );
    }
}

#[test]
fn test_bigint_method_add_roots_receiver_across_rhs_number_coercion_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let receiver = crate::bigint::js_bigint_from_i64(41);
    let receiver_value = crate::value::js_nanbox_bigint(receiver as i64);
    assert!(crate::arena::pointer_in_nursery(receiver as usize));
    let receiver_scope = RuntimeHandleScope::new();
    let receiver_root =
        receiver_scope.root_bigint_ptr(receiver as *const crate::bigint::BigIntHeader);
    let args = [1.0_f64];

    force_next_general_arena_alloc_slow();
    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    let result = unsafe {
        crate::object::js_native_call_method(
            receiver_value,
            b"add".as_ptr() as *const i8,
            3,
            args.as_ptr(),
            args.len(),
        )
    };

    let result_root = receiver_scope.root_nanbox_f64(result);
    drain_scheduled_minor_gc(before, "BigInt method RHS number coercion");
    let rooted_receiver = receiver_root.get_raw_const_ptr::<crate::bigint::BigIntHeader>();
    assert!(
        crate::gc::kept_in_place(rooted_receiver, receiver),
        "the collection must have reached the receiver at its address"
    );
    assert_eq!(crate::bigint::js_bigint_to_f64(rooted_receiver), 41.0);

    let result_value = crate::value::JSValue::from_bits(result_root.get_nanbox_u64());
    assert!(
        result_value.is_bigint(),
        "BigInt add method should return BigInt"
    );
    assert_eq!(
        crate::bigint::js_bigint_to_f64(result_value.as_bigint_ptr()),
        42.0
    );
}

#[test]
fn test_string_method_split_roots_receiver_across_separator_materialization_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    register_runtime_handle_root_scanner_for_tests();

    let receiver = crate::string::js_string_from_bytes(b"a,b,c".as_ptr(), 5);
    let receiver_value = f64::from_bits(string_bits(receiver as usize));
    assert!(crate::arena::pointer_in_nursery(receiver as usize));
    let receiver_scope = RuntimeHandleScope::new();
    let receiver_root = receiver_scope.root_string_ptr(receiver);
    let sep = crate::value::JSValue::try_short_string(b",").unwrap();
    let args = [f64::from_bits(sep.bits())];

    force_next_general_arena_alloc_slow();
    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    let result = unsafe {
        crate::object::js_native_call_method(
            receiver_value,
            b"split".as_ptr() as *const i8,
            5,
            args.as_ptr(),
            args.len(),
        )
    };

    let result_root = receiver_scope.root_nanbox_f64(result);
    drain_scheduled_minor_gc(before, "split separator materialization");
    let rooted_receiver = receiver_root.get_raw_const_ptr::<crate::StringHeader>();
    unsafe {
        assert!(
            crate::gc::kept_in_place(rooted_receiver, receiver),
            "the collection must have reached the receiver at its address"
        );
        assert_string_bytes(rooted_receiver, b"a,b,c");
        let arr = (result_root.get_nanbox_u64() & POINTER_MASK) as *const crate::array::ArrayHeader;
        assert_eq!(crate::array::js_array_length(arr), 3);
        let expected: [&[u8]; 3] = [b"a", b"b", b"c"];
        for (i, expected) in expected.iter().enumerate() {
            let value = crate::array::js_array_get(arr, i as u32);
            assert!(value.is_string(), "split element {i} should be a string");
            assert_string_bytes(value.as_string_ptr(), expected);
        }
    }
}

#[test]
// A one-unit pattern and replacement are immediates and the native replace
// output no longer materializes either, so a short fixture reaches no
// allocation point at all. The receiver and result are long enough to be heap
// strings: the result allocation is what the armed trigger fires on, with the
// receiver only reachable through its handle.
fn test_string_method_replace_roots_receiver_across_result_allocation_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    register_runtime_handle_root_scanner_for_tests();

    let receiver = crate::string::js_string_from_bytes(b"aaaaaaaa-aaaaaaaa".as_ptr(), 17);
    let receiver_value = f64::from_bits(string_bits(receiver as usize));
    assert!(crate::arena::pointer_in_nursery(receiver as usize));
    let receiver_scope = RuntimeHandleScope::new();
    let receiver_root = receiver_scope.root_string_ptr(receiver);
    let pattern = crate::value::JSValue::try_short_string(b"-").unwrap();
    let replacement = crate::value::JSValue::try_short_string(b":").unwrap();
    let args = [
        f64::from_bits(pattern.bits()),
        f64::from_bits(replacement.bits()),
    ];

    force_next_general_arena_alloc_slow();
    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    let result = unsafe {
        crate::object::js_native_call_method(
            receiver_value,
            b"replace".as_ptr() as *const i8,
            7,
            args.as_ptr(),
            args.len(),
        )
    };

    let result_root = receiver_scope.root_nanbox_f64(result);
    drain_scheduled_minor_gc(before, "replace result allocation");
    let rooted_receiver = receiver_root.get_raw_const_ptr::<crate::StringHeader>();
    unsafe {
        assert!(
            crate::gc::kept_in_place(rooted_receiver, receiver),
            "the collection must have reached the receiver at its address"
        );
        assert_string_bytes(rooted_receiver, b"aaaaaaaa-aaaaaaaa");
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let (data, len) =
            crate::string::str_bytes_from_jsvalue(result_root.get_nanbox_f64(), &mut scratch)
                .expect("replace should return a string");
        assert_eq!(
            std::slice::from_raw_parts(data, len as usize),
            b"aaaaaaaa:aaaaaaaa"
        );
    }
}

#[test]
fn test_transient_runtime_handle_array_push_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    // A full young source whose young growth target is refused: the push asks
    // the trigger while it alone holds the source and the value. (The target
    // of an old source is born old without collecting.)
    let arr = crate::array::js_array_alloc_with_length(16);
    assert_eq!(unsafe { ((*arr).length, (*arr).capacity) }, (16, 16));
    let value = crate::string::js_string_from_bytes(b"array-payload".as_ptr(), 13);
    let value_bits = string_bits(value as usize);

    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    let grown = crate::array::js_array_push_f64(arr, f64::from_bits(value_bits));

    let grown_scope = RuntimeHandleScope::new();
    let grown_root = grown_scope.root_raw_mut_ptr(grown);
    drain_scheduled_minor_gc(before, "array grow");
    let grown = grown_root.get_raw_const_ptr::<crate::array::ArrayHeader>();
    unsafe {
        assert_eq!((*grown).length, 17);
        let elements =
            crate::array::array_elements_ptr(grown as *const crate::ArrayHeader) as *const u64;
        let stored = *elements.add(16);
        assert_eq!(stored & TAG_MASK, STRING_TAG);
        let stored_ptr = (stored & POINTER_MASK) as *const crate::StringHeader;
        assert!(
            crate::gc::kept_in_place(value, value),
            "the collection must have reached the pushed string at its address"
        );
        assert_string_bytes(stored_ptr, b"array-payload");
    }
}

#[test]
fn test_transient_runtime_handle_object_set_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let obj = crate::object::js_object_alloc(0, 2);
    js_shadow_slot_set(0, ptr_bits(obj as usize));
    // Canonical key metadata is stationary old storage now. Fill the
    // inline slots first so the tested Set crosses its real allocating
    // overflow window, with owner/key/value in transient custody.
    for (name, value) in [(b"seed-a".as_slice(), 1.0), (b"seed-b".as_slice(), 2.0)] {
        crate::object::js_object_set_field_by_name(obj, crate::string::canonical_key(name), value);
    }
    assert_eq!(unsafe { crate::object::object_keys(obj).count() }, 2);
    let key = crate::string::js_string_from_bytes(
        b"transient-unseeded-name".as_ptr(),
        b"transient-unseeded-name".len() as u32,
    );
    let value = crate::string::js_string_from_bytes(b"object-payload".as_ptr(), 14);
    force_next_general_arena_alloc_slow();

    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    crate::object::js_object_set_field_by_name(
        obj,
        key,
        f64::from_bits(string_bits(value as usize)),
    );

    drain_scheduled_minor_gc(before, "property spill allocation");
    let obj_after = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::object::ObjectHeader;
    unsafe {
        assert!(
            crate::gc::kept_in_place(obj_after, obj),
            "the collection must have reached the object at its address"
        );
        assert!(
            crate::gc::kept_in_place(value, value),
            "the collection must have reached the stored value at its address"
        );
        assert!(
            crate::gc::kept_in_place(key, key),
            "the collection must have reached the stored key at its address"
        );
        assert!(!crate::object::object_keys(obj_after).arr().is_null());
        let keys = crate::object::object_keys(obj_after);
        let slot = crate::object::keys_find_property_slot_by_bytes(
            keys,
            keys.count(),
            b"transient-unseeded-name",
        )
        .expect("the collected Set retains its new key");
        let stored_value = crate::object::js_object_get_field(obj_after, slot).bits();
        assert_eq!(stored_value & TAG_MASK, STRING_TAG);
        let stored_value_ptr = (stored_value & POINTER_MASK) as *const crate::StringHeader;
        assert_string_bytes(stored_value_ptr, b"object-payload");

        let key_value = keys.get(slot).bits();
        assert_eq!(key_value & TAG_MASK, STRING_TAG);
        let stored_key_ptr = (key_value & POINTER_MASK) as *const crate::StringHeader;
        assert_string_bytes(stored_key_ptr, b"transient-unseeded-name");
    }
}

thread_local! {
    static SPILL_HOOK_FIRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Force one copying minor at the spill allocation window, once.
fn spill_force_minor_gc_hook(_obj_ptr: usize) {
    if SPILL_HOOK_FIRED.with(|fired| fired.replace(true)) {
        return;
    }
    let _ = crate::gc::gc_collect_minor();
}

struct SpillSafepointHookGuard {
    previous: Option<crate::object::SpillSafepointHook>,
}

impl SpillSafepointHookGuard {
    fn new() -> Self {
        SPILL_HOOK_FIRED.with(|fired| fired.set(false));
        let previous =
            crate::object::test_set_spill_safepoint_hook(Some(spill_force_minor_gc_hook));
        Self { previous }
    }

    fn assert_fired(&self) {
        assert!(
            SPILL_HOOK_FIRED.with(|fired| fired.get()),
            "the spill allocation window was never entered — this test proves nothing"
        );
    }
}

impl Drop for SpillSafepointHookGuard {
    fn drop(&mut self) {
        crate::object::test_set_spill_safepoint_hook(self.previous);
        SPILL_HOOK_FIRED.with(|fired| fired.set(false));
    }
}

/// #7538: the value handed to the spill (overflow) store must survive a
/// copying minor landing on the spill's OWN allocations.
///
/// `spill_set_slow` rooted the owner but took the value as plain `u64` bits.
/// `object_meta_ensure` and the buffer `js_array_alloc_with_length` are both
/// collection points, so an evacuating minor at either one moved the value and
/// left the parameter naming the from-space copy — which the function then
/// published into the overflow slot, AFTER the collector had finished
/// rewriting live references. Nothing corrected it and no verifier could see
/// it: the target is alive, merely relocated, so
/// `PERRY_GC_VERIFY_EVACUATION` (which only reports forwarded-but-unrewritten
/// slots reachable through a traced descriptor) walked straight past it.
///
/// The observable end of that in #7538 was `JSON.stringify` emitting
/// `{"field0":…,"field1":…}` for one record in a parsed array: the stale
/// pointer still read back plausible field VALUES out of retired from-space,
/// but its `keys_array` named a keys array that had itself been recycled.
///
/// The address assertion is the load-bearing one. `assert_string_bytes` alone
/// passes against the unfixed code, because from-space still holds the old
/// bytes — which is exactly why this shipped silently.
#[test]
fn test_transient_runtime_handle_object_overflow_set_gc() {
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    // `js_object_alloc(0, 0)` is what `json_tape`'s element-wise materializer
    // uses, so every key past `INLINE_SLOT_FLOOR` parks in overflow storage.
    let obj = crate::object::js_object_alloc(0, 0);
    js_shadow_slot_set(0, ptr_bits(obj as usize));
    let obj_now = || (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::object::ObjectHeader;

    // Fill the inline region so the next key overflows.
    for i in 0..crate::object::INLINE_SLOT_FLOOR {
        let name = format!("k{i}");
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(obj_now(), key, i as f64);
    }
    let overflow_index = crate::object::INLINE_SLOT_FLOOR;

    let value = crate::string::js_string_from_bytes(b"overflow-payload".as_ptr(), 16);
    js_shadow_slot_set(1, string_bits(value as usize));
    let overflow_key = crate::string::js_string_from_bytes(b"spilled".as_ptr(), 7);

    let hook = SpillSafepointHookGuard::new();
    crate::object::js_object_set_field_by_name(
        obj_now(),
        overflow_key,
        f64::from_bits(js_shadow_slot_get(1)),
    );
    hook.assert_fired();

    let value_after = (js_shadow_slot_get(1) & POINTER_MASK) as *const crate::StringHeader;
    assert!(
        crate::gc::kept_in_place(value_after as usize, value as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );

    let stored = crate::object::overflow_get(obj_now() as usize, overflow_index)
        .expect("the overflow slot must hold the stored value");
    assert_eq!(stored & TAG_MASK, STRING_TAG);
    assert_eq!(
        (stored & POINTER_MASK) as usize,
        value_after as usize,
        "the overflow store must publish the POST-collection address"
    );
    unsafe {
        assert_string_bytes(
            (stored & POINTER_MASK) as *const crate::StringHeader,
            b"overflow-payload",
        );
    }
}

/// #11550: the first store into a spill slot past the buffer's `length` must
/// set that slot's GC mask bit, whatever bits the uninitialized tail held.
///
/// `js_array_alloc_with_length` fills only the requested prefix; the rounded-up
/// physical tail keeps whatever the arena memory last held, and the in-capacity
/// spill store writes there. `spill_store_slot` read those leftover bits as the
/// slot's old value. Pointer-shaped leftovers (a dead array's string pointers,
/// a stale header address) made the store look like a pointer-over-pointer
/// overwrite, which `layout_note_slot_aware` answers without touching the slot
/// mask, so the collector never visited the slot. A copying minor then left the
/// object naming the value's from-space copy (qs `parse`, #11550).
///
/// The test reproduces that buffer state exactly — high-water mark below the
/// physical capacity, pointer bits planted in the first tail slot — stores a
/// string there through the ordinary by-name setter, and runs one copying
/// minor. The value is also held in a shadow slot so the minor provably moves
/// it; the spill slot must then name the SAME post-collection address.
#[test]
fn test_spill_store_past_length_ignores_tail_garbage_11550() {
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(3);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let obj = crate::object::js_object_alloc(0, 0);
    js_shadow_slot_set(0, ptr_bits(obj as usize));
    let obj_now = || (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::object::ObjectHeader;

    // Fill the inline region, then one spill key so the buffer exists.
    for i in 0..=crate::object::INLINE_SLOT_FLOOR {
        let name = format!("k{i}");
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(obj_now(), key, i as f64);
    }
    let tail_index = crate::object::INLINE_SLOT_FLOOR + 1;
    let garbage = crate::string::js_string_from_bytes(b"dead-neighbour".as_ptr(), 14);
    unsafe {
        let meta = (*obj_now()).meta;
        assert!(
            !meta.is_null(),
            "the spill key must have created a meta record"
        );
        let spill = (*meta).spill as *mut crate::array::ArrayHeader;
        assert!(
            !spill.is_null(),
            "the spill key must have created a spill buffer"
        );
        assert!(
            ((*spill).capacity as usize) > tail_index,
            "the next key must take the in-capacity spill store"
        );
        // The allocator's state: high-water mark just past the last written
        // key, and leftover pointer bits in the uninitialized tail.
        (*spill).length = tail_index as u32;
        let elements = crate::array::array_elements_ptr(spill) as *mut u64;
        elements
            .add(tail_index)
            .write(string_bits(garbage as usize));
    }

    let value = crate::string::js_string_from_bytes(b"tail-payload".as_ptr(), 12);
    js_shadow_slot_set(1, string_bits(value as usize));
    let key = crate::string::js_string_from_bytes(b"tail".as_ptr(), 4);
    crate::object::js_object_set_field_by_name(
        obj_now(),
        key,
        f64::from_bits(js_shadow_slot_get(1)),
    );
    assert_eq!(
        crate::object::overflow_get(obj_now() as usize, tail_index),
        Some(js_shadow_slot_get(1)),
        "the key must have landed in the planted tail slot"
    );

    let _ = crate::gc::gc_collect_minor();

    let value_after = (js_shadow_slot_get(1) & POINTER_MASK) as *const crate::StringHeader;
    assert!(
        crate::gc::kept_in_place(value_after as usize, value as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let stored = crate::object::overflow_get(obj_now() as usize, tail_index)
        .expect("the spill slot must still hold the stored value");
    assert_eq!(
        (stored & POINTER_MASK) as usize,
        value_after as usize,
        "the collector must visit and rewrite the spill slot (its mask bit was never set)"
    );
    unsafe {
        assert_string_bytes(
            (stored & POINTER_MASK) as *const crate::StringHeader,
            b"tail-payload",
        );
    }
}

#[test]
fn test_transient_runtime_handle_closure_captures_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    extern "C" fn captured_func(
        _closure: *const crate::closure::ClosureHeader,
        _this: crate::closure::JsThis,
    ) -> f64 {
        0.0
    }

    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    crate::closure::test_clear_singleton_closure_caches();

    let captured = crate::string::js_string_from_bytes(b"closure-payload".as_ptr(), 15);
    let captures = [string_bits(captured as usize)];

    force_next_general_arena_alloc_slow();
    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    let info = crate::fn_info!(captured_func, 0);
    let closure =
        crate::closure::js_closure_alloc_with_captures_singleton(info, 1, captures.as_ptr());

    let closure_scope = RuntimeHandleScope::new();
    let closure_root = closure_scope.root_raw_mut_ptr(closure);
    drain_scheduled_minor_gc(before, "closure arena allocation");
    let closure = closure_root.get_raw_const_ptr::<crate::closure::ClosureHeader>();
    unsafe {
        let capture_slot = (closure as *const u8)
            .add(std::mem::size_of::<crate::closure::ClosureHeader>())
            as *const u64;
        let stored = *capture_slot;
        assert_eq!(stored & TAG_MASK, STRING_TAG);
        let stored_ptr = (stored & POINTER_MASK) as *const crate::StringHeader;
        assert!(
            crate::gc::kept_in_place(stored_ptr, captured),
            "the collection must have reached the captured string at its address"
        );
        assert_string_bytes(stored_ptr, b"closure-payload");
    }

    let entries = crate::closure::test_captured_singleton_closure_cache_entries(info);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].0.len(), 1);
    assert_eq!(entries[0].0[0] & TAG_MASK, STRING_TAG);
    let cached_capture = (entries[0].0[0] & POINTER_MASK) as *const crate::StringHeader;
    unsafe {
        assert_string_bytes(cached_capture, b"closure-payload");
    }
    crate::closure::test_clear_singleton_closure_caches();
}
