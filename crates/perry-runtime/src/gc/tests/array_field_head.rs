//! The head of a grown Array, stored back into the field of an old object
//! (`object::array_field_head`): each kind of slot the field can be in
//! remembers its holder, so a copying minor keeps the young head and rewrites
//! the slot.

use super::super::*;
use super::support::*;
use crate::object::array_field_head::{js_array_field_head_store, js_own_data_or_undefined};
use crate::object::{ObjectHeader, js_object_alloc, js_object_set_field_by_name};
use crate::string::intern_ascii_literal;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Slot {
    /// A key of a plain object, in its inline storage.
    Plain,
    /// A key an object with a deleted key keeps in its overflow.
    Overflow,
    /// A declared key of a class family object.
    Declared,
    /// A key a constructor may add to a class family object.
    Late,
    /// A private field.
    Private,
}

const CID: u32 = 62_551;

/// A fresh holder whose field of kind `slot` holds `value`; its shadow slot is
/// 0. Returns the field's key text.
unsafe fn holder_with(slot: Slot, value: f64) -> *const crate::StringHeader {
    let mut key = intern_ascii_literal(b"items");
    let object: *mut ObjectHeader = match slot {
        Slot::Plain => js_object_alloc(0, 4),
        Slot::Overflow => {
            let object = js_object_alloc(0, 4);
            let other = intern_ascii_literal(b"other");
            js_object_set_field_by_name(object, other, 1.0);
            js_object_set_field_by_name(object, key, value);
            assert_eq!(crate::object::js_object_delete_field(object, other), 1);
            object
        }
        Slot::Declared | Slot::Late => {
            let (object, [late, declared]) =
                crate::object::runtime_layouts::hole_tests::class_family_object();
            key = if slot == Slot::Late { late } else { declared };
            object
        }
        Slot::Private => {
            let object = js_object_alloc(CID, 0);
            let field = intern_ascii_literal(b"#items");
            crate::object::js_private_field_add(
                f64::from_bits(ptr_bits(object as usize)),
                CID,
                crate::value::js_nanbox_string(field as i64),
                value,
            );
            key = intern_ascii_literal(b"#<perry:private-value:62551:#items>");
            object
        }
    };
    js_shadow_slot_set(0, ptr_bits(object as usize));
    if slot != Slot::Private {
        js_object_set_field_by_name(object, key, value);
    }
    key
}

/// Which slot `holder` keeps the public `key` in, as the store decides it.
unsafe fn in_layout_slot(holder: usize, key: *const crate::StringHeader) -> bool {
    crate::object::layout_desc::family_overwrite_slot(
        holder as *const ObjectHeader,
        crate::regex::string_as_bytes(key),
    )
    .is_some()
}

/// The holder is old, its field is then assigned a young Array, and the head
/// of that Array's growth is stored back.
unsafe fn an_old_holder_keeps_the_young_head(slot: Slot) {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let key = holder_with(slot, 1.0);
    // The key text is rooted by nothing but the intern table.
    let text = crate::regex::string_as_bytes(key).to_vec();
    promote_young_space_for_tests();
    let key = intern_ascii_literal(&text);
    let boxed_key = crate::value::js_nanbox_string(key as i64);

    let holder_bits = js_shadow_slot_get(0);
    let holder = (holder_bits & POINTER_MASK) as usize;
    assert_eq!(
        crate::arena::classify_heap_generation(holder),
        crate::arena::HeapGeneration::Old,
        "premise: an old holder"
    );
    let old = crate::array::js_array_alloc(0);
    js_object_set_field_by_name(
        holder as *mut ObjectHeader,
        key,
        f64::from_bits(ptr_bits(old as usize)),
    );
    assert_eq!(
        in_layout_slot(holder, key),
        matches!(slot, Slot::Declared | Slot::Late),
        "premise: the slot's kind"
    );
    assert_eq!(
        crate::object::overflow::has_overflow(holder as *const ObjectHeader),
        slot == Slot::Overflow,
        "premise: the slot's kind"
    );
    let holder_value = f64::from_bits(holder_bits);
    let read = || js_own_data_or_undefined(holder_value, boxed_key).to_bits();
    assert_eq!(read(), ptr_bits(old as usize), "premise: the assignment");

    let mut head = old;
    for i in 0..64 {
        head = crate::array::js_array_push_f64(head, f64::from(i));
    }
    assert_ne!(head, old, "premise: the Array grew");
    assert!(
        crate::arena::pointer_in_nursery(head as usize),
        "premise: a young head"
    );
    let head_bits = ptr_bits(head as usize);
    assert_eq!(
        cell_generation(head as usize),
        Some(crate::pheap::Gen::New),
        "premise: no collection has reached the head"
    );
    js_array_field_head_store(holder_value, boxed_key, f64::from_bits(head_bits));
    assert_eq!(read(), head_bits, "the store");

    // The stack scan is off for this collection: the old holder's record is
    // the only thing that names the young head.
    let scan = ConservativeScanDisabledGuard::new();
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    drop(scan);
    assert_eq!(js_shadow_slot_get(0), holder_bits, "the holder stays");
    assert_eq!(read(), head_bits, "the head keeps its address");
    assert!(
        collection_reached(head as usize),
        "the store remembers the old holder: the young collection reached the head through it"
    );
    let after = head.cast_const();
    assert_eq!(crate::array::js_array_length(after), 64);
    assert_eq!(crate::array::js_array_get_f64(after, 63), 63.0);
    js_shadow_slot_set(0, 0);
}

#[test]
fn an_old_plain_object_keeps_the_young_head() {
    unsafe { an_old_holder_keeps_the_young_head(Slot::Plain) }
}

#[test]
fn an_old_overflow_keeps_the_young_head() {
    unsafe { an_old_holder_keeps_the_young_head(Slot::Overflow) }
}

#[test]
fn an_old_instance_keeps_the_young_head_of_a_declared_key() {
    unsafe { an_old_holder_keeps_the_young_head(Slot::Declared) }
}

#[test]
fn an_old_instance_keeps_the_young_head_of_a_late_key() {
    unsafe { an_old_holder_keeps_the_young_head(Slot::Late) }
}

#[test]
fn an_old_instance_keeps_the_young_head_of_a_private_field() {
    unsafe { an_old_holder_keeps_the_young_head(Slot::Private) }
}
