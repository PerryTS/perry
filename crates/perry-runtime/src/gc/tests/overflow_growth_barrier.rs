//! An overflow table that grows copies its entries into a fresh table. A
//! young fresh table owes the copied words no remembered-set entry, but an
//! active incremental mark must still shade every copied child, and every
//! entry must survive the collections that follow.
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
    let copied = values_of_owner(texts.len());
    {
        let valid = build_valid_pointer_set();
        let _barrier = IncrementalMarkBarrierTestGuard::new(&valid);
        grow(texts.len(), &mut texts);
        assert_ne!(overflow::table(owner()), before, "the table grew");
        drain_incremental_mark_barrier_seeds(&valid);
        for (i, v) in copied.iter().enumerate() {
            if crate::arena::pointer_in_nursery((v & POINTER_MASK) as usize) {
                assert_marked_user_ptr((v & POINTER_MASK) as usize, &format!("copied child {i}"));
            }
        }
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
fn a_table_grown_by_insert_during_a_mark_shades_and_keeps_every_entry() {
    unsafe { grow_during_mark(false, grow_by_insert) }
}

#[test]
fn a_table_grown_by_append_during_a_mark_shades_and_keeps_every_entry() {
    unsafe { grow_during_mark(false, grow_by_append) }
}

#[test]
fn an_old_owner_table_grown_during_a_mark_keeps_every_entry() {
    unsafe { grow_during_mark(true, grow_by_append) }
}
