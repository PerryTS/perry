use super::*;
use crate::closure::js_closure_alloc;

/// The singleton-cache keys: each seed and its snapshot below name the same info.
static TEST_NO_CAPTURE_SINGLETON_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(test_no_capture_singleton_func as crate::fn_info!(@ty 0));
static TEST_CAPTURED_SINGLETON_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(test_captured_singleton_func as crate::fn_info!(@ty 0));

#[test]
fn test_map_set_foreach_runtime_handles_survive_callback_copied_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let callback = js_closure_alloc(crate::fn_info!(test_foreach_force_minor_gc, 2), 0);
    let callback_scope = RuntimeHandleScope::new();
    let callback_handle =
        callback_scope.root_nanbox_f64(f64::from_bits(ptr_bits(callback as usize)));

    let map = crate::map::js_map_alloc(4);
    crate::map::js_map_set(map, 1.0, test_string_value(b"map-foreach-a"));
    crate::map::js_map_set(map, 2.0, test_string_value(b"map-foreach-b"));
    TEST_FOREACH_FORCE_MINOR_VISITS.with(|visits| visits.set(0));
    let before_map = gc_collection_count();
    crate::map::js_map_foreach(
        map,
        callback_handle.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert!(
        gc_collection_count() > before_map,
        "Map.forEach callback should force copied-minor GC during JS re-entry"
    );
    assert_eq!(
        TEST_FOREACH_FORCE_MINOR_VISITS.with(|visits| visits.get()),
        2
    );

    let set = crate::set::js_set_alloc(4);
    crate::set::js_set_add(set, test_string_value(b"set-foreach-a"));
    crate::set::js_set_add(set, test_string_value(b"set-foreach-b"));
    TEST_FOREACH_FORCE_MINOR_VISITS.with(|visits| visits.set(0));
    let before_set = gc_collection_count();
    crate::set::js_set_foreach(
        set,
        callback_handle.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert!(
        gc_collection_count() > before_set,
        "Set.forEach callback should force copied-minor GC during JS re-entry"
    );
    assert_eq!(
        TEST_FOREACH_FORCE_MINOR_VISITS.with(|visits| visits.get()),
        2
    );
}

#[test]
fn test_json_reviver_runtime_handles_survive_copied_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    // The object model's production scanners (the copying-nursery guard takes
    // the thread's registry away). The parse mints shapes over young keys
    // arrays; without these a copied minor leaves their shape-table families
    // under the from-space address, and once the nursery reuses that address
    // the post-minor prune retires the LIVE object's shape. Which address is
    // reused depends only on allocation sizes, so the gap stayed latent until
    // a cell size changed. Registered before the first minor of the test.
    gc_register_mutable_root_scanner(crate::object::scan_object_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_transition_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);

    let input = br#"{"a":[{"b":"c"}],"d":1}"#;
    let setup_scope = RuntimeHandleScope::new();
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let text_handle = setup_scope.root_string_ptr(text);
    let reviver = js_closure_alloc(crate::fn_info!(test_reviver_force_minor_gc, 2), 0);
    let reviver_handle = setup_scope.root_raw_const_ptr(reviver);

    let before = gc_collection_count();
    let parsed = unsafe {
        crate::json::js_json_parse_with_reviver(
            text_handle.get_raw_const_ptr::<crate::StringHeader>(),
            reviver_handle.get_raw_const_ptr::<crate::closure::ClosureHeader>() as i64,
        )
    };
    assert!(
        gc_collection_count() > before,
        "reviver callback should force copied-minor GC during traversal"
    );

    let scope = RuntimeHandleScope::new();
    let parsed_handle = scope.root_nanbox_u64(parsed.bits());
    let output = unsafe {
        crate::json::js_json_stringify(f64::from_bits(parsed_handle.get_nanbox_u64()), 0)
    };
    unsafe {
        assert_string_bytes(output, br#"{"a":[{"b":"c"}],"d":1}"#);
    }
}

unsafe fn test_alloc_lazy_json_array(input: &[u8]) -> *mut crate::json_tape::LazyArrayHeader {
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let tape = crate::json_tape::build_tape(input).unwrap();
    let len = crate::json_tape::count_array_length(&tape.entries, 0);
    crate::json_tape::alloc_lazy_array(&tape.entries, 0, len, text)
}

/// #7478 cache-merge semantics under the reparse producer.
///
/// The reparse rebuilds EVERY element from the blob's source text, so the
/// only thing keeping a handed-out element alive is the patch loop that
/// stores the sparse cache back over the fresh slots. That element may have
/// been MUTATED through the reference user code holds (`parsed[2].id = 99`),
/// and the blob still says `0` — a reparse that forgets the patch silently
/// reverts the mutation and hands back a different object for the same index.
/// Both are asserted here: the value (`99`) and the identity (same JSValue).
#[test]
fn test_json_tape_reparse_materialize_preserves_a_mutated_cache_entry() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let input = br#"[{"id":0},{"id":1},{"id":2},{"id":3}]"#;
    let hdr = unsafe { test_alloc_lazy_json_array(input) };
    let scope = RuntimeHandleScope::new();
    let hdr_handle = scope.root_raw_mut_ptr(hdr);

    // Hand element 2 out (caching it), then mutate it — `parsed[2].id = 99`.
    // Every step allocates, so the header comes back out of `across_mut`
    // rather than being carried across the call.
    // The refreshed header from this first pairing is discarded on purpose:
    // the mutation below allocates too, so the pairing after it is the one
    // that supplies the pointer `force_materialize_lazy` is called with.
    let (cached, _) = hdr_handle.across_mut::<crate::json_tape::LazyArrayHeader, _>(|| unsafe {
        crate::json_tape::lazy_get(hdr, 2)
    });
    let cached_handle = scope.root_nanbox_u64(cached.bits());
    let (_, hdr) = hdr_handle.across_mut::<crate::json_tape::LazyArrayHeader, _>(|| {
        let key = crate::string::js_string_from_bytes(b"id".as_ptr(), 2);
        // Re-derive the receiver AFTER the key allocation, not before it.
        let obj = (cached_handle.get_nanbox_u64() & POINTER_MASK) as *mut crate::ObjectHeader;
        crate::object::js_object_set_field_by_name(obj, key, 99.0);
    });

    let before_reparses = crate::json_tape::reparse_materializations();
    let arr = unsafe { crate::json_tape::force_materialize_lazy(hdr) };
    assert_eq!(
        crate::json_tape::reparse_materializations(),
        before_reparses + 1,
        "1-of-4 cached must batch-materialize via the reparse"
    );
    assert_eq!(
        crate::array::js_array_get(arr, 2).bits(),
        cached_handle.get_nanbox_u64(),
        "the reparse must patch the handed-out element back, not a fresh copy"
    );

    let arr_handle = scope.root_nanbox_u64(ptr_bits(arr as usize));
    let output =
        unsafe { crate::json::js_json_stringify(f64::from_bits(arr_handle.get_nanbox_u64()), 0) };
    unsafe {
        assert_string_bytes(output, br#"[{"id":0},{"id":1},{"id":99},{"id":3}]"#);
    }
}

#[test]
fn test_microtask_dispatch_handles_survive_callback_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(promise_mutable_root_scanner);

    let scope = RuntimeHandleScope::new();
    let value = test_string_value(b"microtask");
    let source = crate::promise::js_promise_resolved(value);
    let source_handle = scope.root_raw_mut_ptr(source);
    let callback = js_closure_alloc(crate::fn_info!(test_promise_identity_force_minor_gc, 1), 0);
    let callback_handle = scope.root_raw_const_ptr(callback);
    let next = crate::promise::js_promise_then(
        source_handle.get_raw_mut_ptr::<crate::promise::Promise>(),
        callback_handle.get_raw_const_ptr::<crate::closure::ClosureHeader>(),
        std::ptr::null(),
    );
    let next_handle = scope.root_raw_mut_ptr(next);

    let before = gc_collection_count();
    drain_promise_microtasks_for_test();
    assert!(
        gc_collection_count() > before,
        "promise callback should force copied-minor GC after task pop"
    );

    unsafe {
        let next = next_handle.get_raw_mut_ptr::<crate::promise::Promise>();
        assert_eq!((*next).state, crate::promise::PromiseState::Fulfilled);
        let value_bits = (*next).value.to_bits();
        assert_eq!(value_bits & TAG_MASK, STRING_TAG);
        let value_ptr = (value_bits & POINTER_MASK) as *const crate::StringHeader;
        assert_string_bytes(value_ptr, b"microtask");
    }
}

#[test]
fn test_promise_iter_result_raw_f64_slot_is_not_scanned_as_root() {
    let nursery_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let valid_ptrs = build_valid_pointer_set();

    let raw_pointer_like = f64::from_bits(POINTER_TAG | (nursery_user as u64 & POINTER_MASK));
    crate::promise::js_iter_result_set_f64(raw_pointer_like, 0);

    let mut visitor = RuntimeRootVisitor::for_mark(&valid_ptrs);
    crate::promise::scan_iter_result_root_mut(&mut visitor);

    unsafe {
        assert_eq!(
            u8::from(crate::gc::mark_state::is_marked(
                header_from_user_ptr(nursery_user) as *mut GcHeader
            )),
            0,
            "raw f64 iter-result slots must not be scanned as GC roots"
        );
    }
    assert_eq!(
        crate::promise::js_iter_result_get_value().to_bits(),
        raw_pointer_like.to_bits()
    );
    assert_eq!(
        crate::promise::js_iter_result_get_value_f64().to_bits(),
        raw_pointer_like.to_bits()
    );
    crate::promise::js_iter_result_set(0.0, 0);
}

#[test]
fn test_promise_iter_result_raw_i32_slot_is_not_scanned_as_root() {
    let nursery_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let stale_pointer_like = f64::from_bits(POINTER_TAG | (nursery_user as u64 & POINTER_MASK));
    crate::promise::js_iter_result_set(stale_pointer_like, 0);
    crate::promise::js_iter_result_set_i32(-17, 0);

    let mut marked = Vec::new();
    crate::promise::scan_iter_result_root(&mut |value| marked.push(value.to_bits()));

    assert!(
        marked.is_empty(),
        "raw i32 iter-result slots must not scan stale pointer-shaped JSValue bits"
    );
    assert_eq!(
        crate::promise::js_iter_result_get_value().to_bits(),
        (-17.0f64).to_bits()
    );
    assert_eq!(crate::promise::js_iter_result_get_value_i32(), -17);
    assert_eq!(crate::promise::js_iter_result_get_value_f64(), -17.0);
    crate::promise::js_iter_result_set(0.0, 0);
}

#[test]
fn test_promise_iter_result_raw_i1_slot_is_not_scanned_as_root() {
    let nursery_user = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let stale_pointer_like = f64::from_bits(POINTER_TAG | (nursery_user as u64 & POINTER_MASK));
    crate::promise::js_iter_result_set(stale_pointer_like, 0);
    crate::promise::js_iter_result_set_i1(1, 0);

    let mut marked = Vec::new();
    crate::promise::scan_iter_result_root(&mut |value| marked.push(value.to_bits()));

    assert!(
        marked.is_empty(),
        "raw i1 iter-result slots must not scan stale pointer-shaped JSValue bits"
    );
    assert_eq!(
        crate::promise::js_iter_result_get_value().to_bits(),
        crate::value::TAG_TRUE
    );
    assert_eq!(crate::promise::js_iter_result_get_value_i1(), 1);
    crate::promise::js_iter_result_set(0.0, 0);
}

fn clear_runtime_callback_roots_for_test() {
    #[cfg(feature = "full")]
    crate::plugin::test_clear_plugin_roots();
    crate::geisterhand_registry::test_clear_geisterhand_roots();
    crate::ui_text_registry::test_clear_ui_text_registry_roots();
    crate::native_payload::reset_payload_prototypes_for_tests();
}

static RUNTIME_CALLBACK_ROOT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct RuntimeCallbackRootGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
    _plugin_lock: std::sync::MutexGuard<'static, ()>,
}

impl RuntimeCallbackRootGuard {
    fn new() -> Self {
        let lock = RUNTIME_CALLBACK_ROOT_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let plugin_lock = crate::plugin::PLUGIN_REGISTRY_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_runtime_callback_roots_for_test();
        Self {
            _lock: lock,
            _plugin_lock: plugin_lock,
        }
    }
}

impl Drop for RuntimeCallbackRootGuard {
    fn drop(&mut self) {
        clear_runtime_callback_roots_for_test();
    }
}

fn assert_moved_callable_closure(bits: u64, original: usize) {
    let rewritten = assert_moved_closure_ptr(bits, original);
    assert_eq!(
        crate::closure::js_closure_call0(
            rewritten as *const crate::closure::ClosureHeader,
            crate::closure::plain_call_receiver()
        ),
        0.0
    );
}

fn assert_moved_closure_ptr(bits: u64, original: usize) -> usize {
    assert_eq!(bits & TAG_MASK, POINTER_TAG);
    let rewritten = (bits & POINTER_MASK) as usize;
    assert_ne!(
        rewritten, original,
        "runtime callback root should be rewritten after copied-minor GC"
    );
    assert!(crate::arena::pointer_in_nursery(rewritten));
    rewritten
}

// ---------------------------------------------------------------------------
// 2026-07-09 GC audit, wave 1: raw-pointer windows across user callbacks.
// Each test forces a COPIED (moving) minor GC from inside the user callback —
// a helper that reads through pre-move raw pointers or unrooted Rust buffers would
// publish from-space addresses.
// ---------------------------------------------------------------------------

fn string_value_content(value: f64) -> String {
    let bits = value.to_bits();
    assert_eq!(
        bits & TAG_MASK,
        STRING_TAG,
        "expected a live string value, got bits {bits:#x}"
    );
    crate::string::string_as_str((bits & POINTER_MASK) as *const crate::StringHeader).to_string()
}

thread_local! {
    static SORT_COPIED_OBJECTS: Cell<usize> = const { Cell::new(0) };
}

extern "C" fn test_sort_comparator_force_minor_gc(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let a_handle = scope.root_nanbox_f64(a);
    let b_handle = scope.root_nanbox_f64(b);
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    SORT_COPIED_OBJECTS.with(|count| {
        count.set(
            count.get()
                + trace.copying_nursery.copied_objects
                + trace.copying_nursery.promoted_objects,
        );
    });
    let a_str = string_value_content(a_handle.get_nanbox_f64());
    let b_str = string_value_content(b_handle.get_nanbox_f64());
    match a_str.cmp(&b_str) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    }
}

extern "C" fn test_tojson_force_minor_gc(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let _ = crate::gc::gc_collect_minor();
    test_string_value(b"tojson-out")
}

fn json_test_object_with_gc_forcing_tojson(scope: &RuntimeHandleScope) -> f64 {
    let to_json = js_closure_alloc(crate::fn_info!(test_tojson_force_minor_gc, 0), 0);
    let to_json_handle = scope.root_raw_mut_ptr(to_json);
    let nested = crate::object::js_object_alloc(0, 1);
    let nested_handle = scope.root_raw_mut_ptr(nested);
    let key = crate::string::js_string_from_bytes(b"toJSON".as_ptr(), 6);
    crate::object::js_object_set_field_by_name(
        nested_handle.get_raw_mut_ptr::<crate::ObjectHeader>(),
        key,
        f64::from_bits(ptr_bits(to_json_handle.get_raw_mut_ptr::<u8>() as usize)),
    );
    f64::from_bits(ptr_bits(nested_handle.get_raw_mut_ptr::<u8>() as usize))
}

fn set_string_field(
    scope: &RuntimeHandleScope,
    obj_handle: &crate::gc::RuntimeHandle<'_>,
    key: &[u8],
    value: &[u8],
) {
    let value_handle = scope.root_nanbox_f64(test_string_value(value));
    let key_ptr = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::object::js_object_set_field_by_name(
        obj_handle.get_raw_mut_ptr::<crate::ObjectHeader>(),
        key_ptr,
        value_handle.get_nanbox_f64(),
    );
}

/// `JSON.stringify` of an object whose MIDDLE field is a nested object with a
/// GC-forcing `toJSON`: after the callback moves the parent, the remaining
/// fields must be read through the re-derived keys/field buffers (the pre-fix
/// code hoisted `keys_elements`/`fields_ptr` once, before any user code).
#[test]
fn test_json_stringify_object_rederives_fields_after_tojson_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let obj = crate::object::js_object_alloc(0, 3);
    let obj_handle = scope.root_raw_mut_ptr(obj);
    set_string_field(&scope, &obj_handle, b"a", b"first");
    let nested_value = json_test_object_with_gc_forcing_tojson(&scope);
    let nested_handle = scope.root_nanbox_f64(nested_value);
    {
        let key_ptr = crate::string::js_string_from_bytes(b"b".as_ptr(), 1);
        crate::object::js_object_set_field_by_name(
            obj_handle.get_raw_mut_ptr::<crate::ObjectHeader>(),
            key_ptr,
            nested_handle.get_nanbox_f64(),
        );
    }
    set_string_field(&scope, &obj_handle, b"c", b"last");

    let before = gc_collection_count();
    let out = unsafe {
        crate::json::js_json_stringify(
            f64::from_bits(ptr_bits(obj_handle.get_raw_mut_ptr::<u8>() as usize)),
            0,
        )
    };
    assert!(
        gc_collection_count() > before,
        "nested toJSON should force a copied-minor GC mid-stringify"
    );
    unsafe {
        assert_string_bytes(out, br#"{"a":"first","b":"tojson-out","c":"last"}"#);
    }
}

/// `JSON.stringify` of an array whose MIDDLE element serializes through a
/// GC-forcing `toJSON`: the elements after it must be read through the
/// re-derived element base (the pre-fix code hoisted `elements` once).
#[test]
fn test_json_stringify_array_rederives_elements_after_tojson_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let arr = crate::array::js_array_alloc(3);
    let arr_handle = scope.root_raw_mut_ptr(arr);
    let first = scope.root_nanbox_f64(test_string_value(b"head"));
    let nested = scope.root_nanbox_f64(json_test_object_with_gc_forcing_tojson(&scope));
    let last = scope.root_nanbox_f64(test_string_value(b"tail"));
    for value in [&first, &nested, &last] {
        let arr = crate::array::js_array_push(
            arr_handle.get_raw_mut_ptr::<crate::array::ArrayHeader>(),
            crate::JSValue::from_bits(value.get_nanbox_f64().to_bits()),
        );
        arr_handle.set_raw_mut_ptr(arr);
    }

    let before = gc_collection_count();
    let out = unsafe {
        crate::json::js_json_stringify(
            f64::from_bits(ptr_bits(arr_handle.get_raw_mut_ptr::<u8>() as usize)),
            0,
        )
    };
    assert!(
        gc_collection_count() > before,
        "element toJSON should force a copied-minor GC mid-stringify"
    );
    unsafe {
        assert_string_bytes(out, br#"["head","tojson-out","tail"]"#);
    }
}

extern "C" fn test_replacer_force_minor_gc(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    matched: f64,
    _offset: f64,
    _whole: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let matched_handle = scope.root_nanbox_f64(matched);
    let _ = crate::gc::gc_collect_minor();
    // The matched argument must still be a live string after the collection.
    let _ = string_value_content(matched_handle.get_nanbox_f64());
    test_string_value(b"<R>")
}

/// `String.prototype.replaceAll(pattern, fn)` where every replacer call
/// forces a copied minor GC: the subject's `&str` view must be re-derived
/// from the rooted handle for the between-match slices (the pre-fix code
/// cached `str_data` once and kept a live `match_indices` borrow across the
/// callbacks).
#[test]
fn test_string_replace_all_fn_rederives_subject_after_callback_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let callback = js_closure_alloc(crate::fn_info!(test_replacer_force_minor_gc, 3), 0);
    let callback_handle = scope.root_raw_mut_ptr(callback);
    let s = crate::string::js_string_from_bytes(b"one--two--three".as_ptr(), 15);
    let s_handle = scope.root_string_ptr(s);
    let pattern = crate::string::js_string_from_bytes(b"--".as_ptr(), 2);
    let pattern_handle = scope.root_string_ptr(pattern);

    let before = gc_collection_count();
    let out = crate::regex::js_string_replace_all_string_fn(
        s_handle.get_raw_const_ptr::<crate::StringHeader>(),
        pattern_handle.get_raw_const_ptr::<crate::StringHeader>(),
        f64::from_bits(ptr_bits(callback_handle.get_raw_mut_ptr::<u8>() as usize)),
    );
    assert!(
        gc_collection_count() > before,
        "replacer should force copied-minor GCs during replaceAll"
    );
    unsafe {
        assert_string_bytes(out, b"one<R>two<R>three");
    }
}

extern "C" fn test_bigint_comparator_force_minor_gc(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let a_handle = scope.root_nanbox_f64(a);
    let b_handle = scope.root_nanbox_f64(b);
    let _ = crate::gc::gc_collect_minor();
    let read = |value: f64| -> i64 {
        let bits = value.to_bits();
        let ptr = (bits & POINTER_MASK) as *const crate::bigint::BigIntHeader;
        let cleaned = crate::bigint::clean_bigint_ptr(ptr);
        assert!(!cleaned.is_null(), "comparator arg should be a live BigInt");
        unsafe { (*cleaned).limbs[0] as i64 }
    };
    let av = read(a_handle.get_nanbox_f64());
    let bv = read(b_handle.get_nanbox_f64());
    match av.cmp(&bv) {
        std::cmp::Ordering::Less => -1.0,
        std::cmp::Ordering::Equal => 0.0,
        std::cmp::Ordering::Greater => 1.0,
    }
}

/// `BigInt64Array.prototype.sort(comparator)` where every comparator call
/// forces a copied minor GC: the raw lanes are sorted through an owned Rust
/// buffer with two per-compare boxed (and rooted) BigInts — the pre-fix code
/// parked a `Vec<f64>` full of unrooted BigInt boxes across every call.
#[test]
fn test_bigint64_sort_comparator_boxes_survive_copied_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let comparator = js_closure_alloc(crate::fn_info!(test_bigint_comparator_force_minor_gc, 2), 0);
    let comparator_handle = scope.root_raw_const_ptr(comparator);

    let lanes: [i64; 6] = [42, -7, 1_000_000_000_007, 0, -900_000_000_001, 13];
    let ta = crate::typedarray::typed_array_alloc(crate::typedarray::KIND_BIGINT64, 6);
    unsafe {
        crate::buffer::bytes::no_gc(|scope| {
            let bytes =
                crate::buffer::bytes::bytes_mut(crate::value::js_nanbox_pointer(ta as i64), scope)
                    .unwrap();
            for (i, v) in lanes.iter().enumerate() {
                bytes[i * 8..i * 8 + 8].copy_from_slice(&v.to_ne_bytes());
            }
        });
    }

    let before = gc_collection_count();
    let sorted = crate::typedarray::js_typed_array_sort_with_comparator(
        ta,
        comparator_handle.get_raw_const_ptr::<crate::closure::ClosureHeader>(),
    );
    assert!(
        gc_collection_count() > before,
        "comparator should force copied-minor GCs during the BigInt64 sort"
    );
    unsafe {
        let lease =
            crate::buffer::bytes::ReadLease::new(crate::value::js_nanbox_pointer(sorted as i64))
                .unwrap();
        let base = lease.as_ptr() as *const i64;
        let mut expected = lanes;
        expected.sort_unstable();
        for (i, v) in expected.iter().enumerate() {
            assert_eq!(
                *base.add(i),
                *v,
                "lane {i} should hold the comparator-sorted value"
            );
        }
    }
}
