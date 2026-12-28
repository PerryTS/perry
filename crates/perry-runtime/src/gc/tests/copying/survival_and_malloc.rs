use super::*;

#[test]
fn test_copying_minor_resets_eden_wholesale() {
    let _guard = CopyingNurseryTestGuard::new(1);
    for _ in 0..128 {
        let _ = young_leaf();
    }
    let live = young_leaf();
    js_shadow_slot_set(0, ptr_bits(live));

    let _ = gc_collect_minor();
    let snapshot = crate::arena::arena_telemetry_snapshot();
    let live_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;

    assert_eq!(snapshot.arena.in_use_bytes, 0);
    assert!(crate::arena::pointer_in_nursery(live_after));
}

/// Set a user property on a RegExp through the production `[[Set]]` path, so
/// the entry is the one a program's `re.tag = v` would create.
fn set_regexp_expando(addr: usize, key: &str, value: crate::value::JSValue) {
    assert!(crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(addr as i64)).is_some());
    let key = crate::string::intern_ascii_literal(key.as_bytes());
    crate::object::js_object_set_field_by_name(
        addr as *mut crate::ObjectHeader,
        key,
        f64::from_bits(value.bits()),
    );
}
