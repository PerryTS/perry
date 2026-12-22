//! An overflow table that grows copies its entries into a fresh table. A
//! young fresh table owes the copied words no remembered-set entry. During a
//! mark the fresh table is born in the cycle (never traced), so the dropped
//! table, which holds every copied child, must be SATB-logged; every entry
//! must survive the collections that follow.
use super::support::*;
use crate::gc::*;
use crate::object::overflow;

unsafe fn key(i: usize) -> *const crate::StringHeader {
    let text = format!("ogb_key_{i}");
    crate::string::property_atom(crate::string::js_string_from_bytes(
        text.as_ptr(),
        text.len() as u32,
    ))
}

unsafe fn text_of(bits: u64) -> Vec<u8> {
    let s = (bits & POINTER_MASK) as *const crate::StringHeader;
    std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize).to_vec()
}

unsafe fn owner() -> *mut crate::ObjectHeader {
    (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::ObjectHeader
}

/// Adds young string values until the owner's table is full; answers each
/// value's text.
unsafe fn fill_to_capacity(texts: &mut Vec<Vec<u8>>) {
    loop {
        let t = overflow::table(owner());
        if !t.is_null() && (*t).length == (*t).capacity {
            return;
        }
        let child = young_leaf();
        texts.push(text_of(string_bits(child)));
        overflow::insert(owner(), key(texts.len() - 1), string_bits(child), 0);
    }
}

unsafe fn values_of_owner(n: usize) -> Vec<u64> {
    let obj = owner();
    let t = overflow::table(obj);
    (0..n)
        .map(|i| {
            let k = crate::JSValue::string_ptr(key(i) as *mut _).bits();
            let slot = overflow::find(t, k).unwrap_or_else(|| panic!("key {i} kept"));
            overflow::get(obj, slot).unwrap_or_else(|| panic!("value {i} kept"))
        })
        .collect()
}

unsafe fn assert_entries_intact(texts: &[Vec<u8>]) {
    for (i, v) in values_of_owner(texts.len()).into_iter().enumerate() {
        assert_eq!(text_of(v), texts[i], "entry {i} keeps its value");
    }
}

/// Grows the full table of the owner by one entry, through `grow`, during an
/// incremental mark that began after the existing entries were stored, then
/// checks that every copied child is shaded and that every entry survives a
/// minor and a full collection.
unsafe fn grow_during_mark(promote_first: bool, grow: unsafe fn(usize, &mut Vec<Vec<u8>>)) {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    clear_marks();
    js_shadow_slot_set(
        0,
        ptr_bits(crate::object::js_object_alloc_plain(0) as usize),
    );
    let mut texts = Vec::new();
    if promote_first {
        overflow::insert(owner(), key(0), string_bits(young_leaf()), 0);
        texts.push(text_of(values_of_owner(1)[0]));
        // Survives minors until tenured (the tenuring ladder decides how many).
        for _ in 0..16 {
            if crate::arena::pointer_in_old_gen(owner() as usize) {
                break;
            }
            let _ = collect_minor_trace(GcTriggerKind::Direct);
        }
        assert!(crate::arena::pointer_in_old_gen(owner() as usize));
    }
    fill_to_capacity(&mut texts);
    let before = overflow::table(owner());
    {
        let valid = build_valid_pointer_set();
        let _barrier = IncrementalMarkBarrierTestGuard::new(&valid);
        grow(texts.len(), &mut texts);
        assert_ne!(overflow::table(owner()), before, "the table grew");
        assert!(
            crate::gc::barrier::satb::satb_logged_for_tests()
                .iter()
                .any(|w| (w & POINTER_MASK) as usize == before as usize),
            "growth must log the dropped table"
        );
    }
    clear_marks();
    assert_entries_intact(&texts);
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    assert_entries_intact(&texts);
    js_gc_collect();
    assert_entries_intact(&texts);
    js_shadow_slot_set(0, 0);
}

unsafe fn grow_by_insert(i: usize, texts: &mut Vec<Vec<u8>>) {
    let child = young_leaf();
    texts.push(text_of(string_bits(child)));
    overflow::insert(owner(), key(i), string_bits(child), 0);
}

unsafe fn grow_by_append(i: usize, texts: &mut Vec<Vec<u8>>) {
    let child = young_leaf();
    texts.push(text_of(string_bits(child)));
    let k = key(i);
    let stored = overflow::grow_append_plain(
        owner(),
        crate::JSValue::string_ptr(k as *mut _).bits(),
        crate::string::property_atom_hash(k),
        f64::from_bits(string_bits(child)),
    );
    assert_eq!(text_of(stored.to_bits()), texts[i]);
}

#[test]
fn a_table_grown_by_insert_during_a_mark_logs_and_keeps_every_entry() {
    unsafe { grow_during_mark(false, grow_by_insert) }
}

#[test]
fn a_table_grown_by_append_during_a_mark_logs_and_keeps_every_entry() {
    unsafe { grow_during_mark(false, grow_by_append) }
}

#[test]
fn an_old_owner_table_grown_during_a_mark_keeps_every_entry() {
    unsafe { grow_during_mark(true, grow_by_append) }
}

/// A delete tombstones its entry: the key and value words it drops are the
/// only words through which a marking cycle may hold them, so both are logged
/// before the overwrite.
#[test]
fn a_delete_during_a_mark_logs_the_dropped_key_and_value() {
    unsafe {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        register_runtime_handle_root_scanner_for_tests();
        clear_marks();
        js_shadow_slot_set(
            0,
            ptr_bits(crate::object::js_object_alloc_plain(0) as usize),
        );
        let mut texts = Vec::new();
        fill_to_capacity(&mut texts);
        let k = crate::JSValue::string_ptr(key(0) as *mut _).bits();
        let value = values_of_owner(1)[0];
        let t = overflow::table(owner());
        assert!(overflow::find(t, k).is_some(), "the entry is overflow-only");
        {
            let valid = build_valid_pointer_set();
            let _barrier = IncrementalMarkBarrierTestGuard::new(&valid);
            assert_eq!(overflow::delete_present_key_bits(owner(), k), Some(true));
            let logged = crate::gc::barrier::satb::satb_logged_for_tests();
            assert!(logged.contains(&value), "the dropped value is logged");
            assert!(logged.contains(&k), "the dropped key is logged");
        }
        clear_marks();
        js_shadow_slot_set(0, 0);
    }
}
