//! Young collections that run while a marking cycle is open leave it its weak
//! tables and weak holders: the end judges every one of them, whether the marker
//! met it before the young collection, or it was born or promoted since.
use super::super::*;
use super::cmark_weak_asks::{
    A, B, KEEP, UNDEFINED, alive, end, fixture, grow_old, is_old, object, set_field, start, value,
};
use super::support::*;
use crate::pheap::cmark;
use crate::weakref::{js_weakmap_get, js_weakmap_new, js_weakmap_set, js_weakref_new};

/// The field of the object in `KEEP`: a third place that holds a cell.
fn hold(bits: u64) {
    set_field(js_shadow_slot_get(KEEP), bits);
}
fn get(key: f64) -> u64 {
    js_weakmap_get(value(A), key).to_bits()
}
/// An old map in `A` with two old pairs: the key in `B` is live, and nothing but
/// the map names the other one. Returns the live value, the dead key and its value.
fn old_map() -> [u64; 3] {
    js_shadow_slot_set(A, ptr_bits(js_weakmap_new() as usize));
    let pair = || {
        js_shadow_slot_set(B, object(1));
        let held = object(1);
        js_weakmap_set(value(A), value(B), f64::from_bits(held));
        (js_shadow_slot_get(B), held)
    };
    let (dead_key, dead_value) = pair();
    hold(dead_key);
    let (_, live_value) = pair();
    grow_old();
    hold(UNDEFINED);
    let cells = [live_value, dead_key, dead_value];
    assert!(cells.iter().all(|&cell| is_old(cell)), "SUBJECT: old pairs");
    cells
}

/// The marker has met the map and left it to the end when the young collections run.
#[test]
fn a_weak_map_the_marker_met_is_judged_after_young_collections() {
    let _fixture = fixture();
    let [live_value, dead_key, dead_value] = old_map();
    start(0);
    assert!(cmark::step_words(usize::MAX), "SUBJECT: dry, but open");
    grow_old();
    assert!(cmark::phase() == cmark::Phase::Marking, "SUBJECT: open");
    end();
    assert!(alive(live_value) && get(value(B)) == live_value);
    assert!(!alive(dead_key) && !alive(dead_value));
}

/// The map grows in the cycle: the pair of the dead old key moves to a table that is
/// born since, and that young collections promote.
#[test]
fn a_weak_table_born_in_the_cycle_is_judged_at_its_end() {
    let _fixture = fixture();
    let [live_value, dead_key, dead_value] = old_map();
    start(0);
    assert!(cmark::step_words(usize::MAX), "SUBJECT: dry, but open");
    let young_key = object(1);
    hold(young_key);
    let young_key = f64::from_bits(young_key);
    let young_value = object(1);
    js_weakmap_set(value(A), young_key, f64::from_bits(young_value));
    for _ in 0..64 {
        js_weakmap_set(value(A), f64::from_bits(object(1)), 1.0);
    }
    grow_old();
    end();
    assert!(alive(live_value) && get(value(B)) == live_value);
    assert!(alive(young_value) && get(young_key) == young_value);
    assert!(!alive(dead_key) && !alive(dead_value));
}

/// A WeakRef born in the cycle to an old target that dies in it: the target is
/// swept, so the end clears the reference, promoted or not.
#[test]
fn a_weak_ref_born_in_the_cycle_is_cleared_at_its_end() {
    for collections in [0, 4] {
        let _fixture = fixture();
        js_shadow_slot_set(A, object(1));
        grow_old();
        let target = js_shadow_slot_get(A);
        assert!(is_old(target), "SUBJECT: an old target");
        js_shadow_slot_set(A, 0);
        js_shadow_slot_set(B, ptr_bits(js_weakref_new(f64::from_bits(target)) as usize));
        start(0);
        for _ in 0..collections {
            let _ = gc_collect_minor();
        }
        end();
        assert!(!alive(target), "{collections}: the target is dead");
        assert_eq!(
            crate::weakref::js_weakref_deref(value(B)).to_bits(),
            crate::value::TAG_UNDEFINED,
            "{collections}: the reference names a swept cell"
        );
    }
}

/// An old key list receives a young key: the list is remembered, whatever the size of
/// the key and whatever flags the key carries.
#[test]
fn an_old_key_list_keeps_its_young_keys() {
    for bytes in [40, 2 * 1024, LARGE_OBJECT_THRESHOLD_BYTES + 8] {
        let _fixture = fixture();
        js_shadow_slot_set(A, object(4));
        let owner = || (js_shadow_slot_get(A) & POINTER_MASK) as *mut crate::ObjectHeader;
        let add = |name: &str, number: f64| {
            let key = crate::string::js_string_from_str(name);
            crate::object::js_object_set_field_by_name(owner(), key, number);
        };
        add("first", 1.0);
        grow_old();
        assert!(is_old(js_shadow_slot_get(A)), "SUBJECT: an old owner");
        let name = "k".repeat(bytes);
        add(&name, 2.0);
        for _ in 0..3 {
            let _ = gc_collect_minor();
        }
        let key = crate::string::js_string_from_str(&name);
        let read = crate::object::js_object_get_field_by_name(owner(), key);
        assert_eq!(read.bits(), 2.0f64.to_bits(), "a key of {bytes} bytes");
        let keys = crate::object::js_object_keys(owner());
        let listed = crate::array::js_array_get(keys, 1).bits();
        assert!(alive(listed), "a key of {bytes} bytes is listed");
    }
}
