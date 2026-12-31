//! Cache eviction must release ownership, including the backing key storage.
use super::*;

/// Field count whose storage exceeds the birth-generation ceiling that governs
/// a JSON-constructed object, so this fixture is born OLD whatever that
/// constant is.
///
/// #10123: hardcoding a width silently pinned these tests to
/// `LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES == 128 KB`. When the JSON
/// construction path gained a higher young-birth ceiling the fixture turned
/// young and the tests failed on their PREMISE (`pointer_in_old_gen`) rather
/// than on anything they were written to check. Derived, the old-gen path stays
/// covered at any ceiling.
pub(super) fn fields_born_old() -> usize {
    (crate::gc::LARGE_OBJECT_STORAGE_YOUNG_BIRTH_CEILING_BYTES
        / std::mem::size_of::<crate::value::JSValue>())
        + 1024
}

fn wide_source() -> String {
    format!(
        "{{{}}}",
        (0..fields_born_old())
            .map(|i| format!("\"field_{i}\":{i}"))
            .collect::<Vec<_>>()
            .join(",")
    )
}

unsafe fn parse(source: &str) -> crate::JSValue {
    let text = crate::js_string_from_bytes(source.as_ptr(), source.len() as u32);
    crate::json::js_json_parse_result(text).unwrap()
}

unsafe fn assert_output(value: crate::JSValue, source: &str) {
    let output = crate::json::js_json_stringify(f64::from_bits(value.bits()), 0);
    let bytes = std::slice::from_raw_parts(
        crate::string::string_data(output),
        (*output).byte_len as usize,
    );
    assert_eq!(bytes, source.as_bytes());
}

fn collect_full() {
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
}

#[test]
fn json_discarded_wide_keys_release_storage_after_cache_eviction() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    let source = wide_source();
    collect_full();
    let baseline = crate::arena::arena_live_allocated_bytes();
    let permanent = crate::arena::longlived_in_use_bytes();
    for _ in 0..3 {
        unsafe {
            let value = parse(&source);
            assert_eq!(
                crate::object::object_live_slot_count(value.as_pointer()),
                fields_born_old() as u32
            );
        }
        assert_eq!(
            crate::json::PARSE_KEY_CACHE.with(|cache| cache.borrow().len()),
            0,
            "wide-only keys belong to the object-local duplicate index"
        );
        assert_eq!(
            crate::arena::longlived_in_use_bytes(),
            permanent,
            "discardable keys and their ordered array must not enter permanent storage"
        );
        let allocated = crate::arena::arena_live_allocated_bytes();
        assert!(
            allocated > baseline + 2_000_000,
            "exercise a substantial graph"
        );
        collect_full();
        collect_full();
        let remaining = crate::arena::arena_live_allocated_bytes();
        assert!(
            remaining <= baseline + 65_536,
            "wide-only keys must be collectible with their discarded object: baseline={baseline}, remaining={remaining}"
        );
    }
}

#[test]
fn json_cached_strings_move_in_a_stationary_canonical_backing() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    let source = "{\"moving_property\":17,\"日本語\":42}";
    let scope = RuntimeHandleScope::new();
    unsafe {
        let value = parse(source);
        let root = scope.root_nanbox_u64(value.bits());
        let keys_before = crate::object::object_keys(value.as_pointer()).arr();
        let key_before = crate::json::cached_parse_key_ptr(b"moving_property");
        gc_collect_minor();
        let live = crate::JSValue::from_bits(root.get_nanbox_u64());
        let keys_after = crate::object::object_keys(live.as_pointer()).arr();
        let key_after = crate::json::cached_parse_key_ptr(b"moving_property");
        assert!(crate::arena::pointer_in_old_gen(keys_before as usize));
        assert_eq!(
            keys_before, keys_after,
            "canonical key backings stay stationary while their keys move"
        );
        assert_ne!(
            key_before, key_after,
            "the cached key string must actually move"
        );
        assert_eq!(
            crate::array::js_array_get(keys_after, 0).as_string_ptr(),
            key_after
        );
        assert_output(live, source);
        let again = parse(source);
        assert_eq!(
            crate::object::object_keys(again.as_pointer()).arr(),
            keys_after
        );
        assert_output(again, source);
    }
}

#[test]
fn json_retained_wide_object_keeps_evicted_keys_through_minor_and_full_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    let source = wide_source();
    let scope = RuntimeHandleScope::new();
    unsafe {
        let value = parse(&source);
        let root = scope.root_nanbox_u64(value.bits());
        let keys = crate::object::object_keys(value.as_pointer()).arr();
        assert!(crate::arena::pointer_in_old_gen(keys as usize));
        let last_idx = (fields_born_old() - 1) as u32;
        let last_before = crate::array::js_array_get(keys, last_idx).bits();
        gc_collect_minor();
        let live = crate::JSValue::from_bits(root.get_nanbox_u64());
        let keys = crate::object::object_keys(live.as_pointer()).arr();
        assert_ne!(
            last_before,
            crate::array::js_array_get(keys, last_idx).bits()
        );
        assert_output(live, &source);
        collect_full();
        assert_output(crate::JSValue::from_bits(root.get_nanbox_u64()), &source);
    }
}

#[test]
fn json_typed_hint_reads_cached_keys_after_the_entry_collection() {
    for field_count in [1, 0, 2] {
        crate::gc::policy::force_tiny_parse_pressure_due_for_test();
        let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
        let _guard = CopyingNurseryTestGuard::new(0);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _evacuation = ForcedEvacuationTestGuard::on();
        let _protection =
            crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::ProtectPages);
        register_runtime_handle_root_scanner_for_tests();
        gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
        let scope = RuntimeHandleScope::new();
        let source = "[{\"moving_property\":17}]";
        let input = scope.root_string_ptr(crate::js_string_from_bytes(
            source.as_ptr(),
            source.len() as u32,
        ));
        let key_before = crate::json::cached_parse_key_ptr(b"moving_property");
        crate::gc::policy::GC_SUPPRESSED_TINY_PARSE_COLLECTION_PENDING.with(|c| c.set(true));
        let before = gc_collection_count();
        unsafe {
            let value = input.with_const_ptr(|input| {
                crate::json::js_json_parse_typed_array(
                    input,
                    c"moving_property".as_ptr().cast(),
                    16,
                    field_count,
                )
            });
            assert!(gc_collection_count() > before);
            assert_ne!(
                key_before,
                crate::json::cached_parse_key_ptr(b"moving_property")
            );
            assert_output(value, source);
        }
    }
}

const LONG_NAMES: usize = 64;

/// Bytes still allocated after `make` built short-lived objects from
/// `LONG_NAMES` different names of 8 KB, `release` ran, and two collections.
fn kept_by_long_names(make: impl Fn(&str), release: impl Fn()) -> usize {
    collect_full();
    let baseline = crate::arena::arena_live_allocated_bytes();
    for i in 0..LONG_NAMES {
        make(&format!("k{i}_{}", "n".repeat(8 * 1024)));
    }
    release();
    collect_full();
    collect_full();
    crate::arena::arena_live_allocated_bytes().saturating_sub(baseline)
}

/// Each cache is asked alone: the others are cleared
/// before the collections.
#[test]
fn long_names_are_released_with_their_objects() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(json_parse_mutable_root_scanner);
    gc_register_mutable_root_scanner(crate::object::scan_transition_cache_roots_mut);
    let clear_keys = || {
        crate::json::PARSE_KEY_CACHE.with(|cache| cache.borrow_mut().clear());
        crate::json::clear_parse_key_ring();
    };
    let clear_shapes = || crate::json::PARSE_SHAPE_CACHE.with(|cache| cache.borrow_mut().clear());
    let parse_one = |name: &str| unsafe {
        parse(&format!("{{\"{name}\":1}}"));
    };
    let from_entries = |name: &str| unsafe {
        let entries = parse(&format!("[[\"{name}\",1]]"));
        crate::object::js_object_from_entries(f64::from_bits(entries.bits()));
    };
    let permanent = crate::arena::longlived_in_use_bytes();
    for (cache, kept) in [
        ("parse keys", kept_by_long_names(parse_one, clear_shapes)),
        ("parse shapes", kept_by_long_names(parse_one, clear_keys)),
        ("transitions", kept_by_long_names(from_entries, || ())),
    ] {
        assert!(
            kept <= 65_536,
            "{cache}: {kept} bytes of {LONG_NAMES} names of 8 KB are kept"
        );
    }
    assert!(crate::arena::longlived_in_use_bytes() <= permanent + 65_536);
}
