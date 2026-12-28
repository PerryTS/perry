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
