//! Which pairs of a weak table a young collection reads, and what it decides.
//!
//! A remembered large table is read at its due slots only, and a pair is read again only
//! while its key has no mark.
use super::super::ephemeron::YOUNG_PAIRS_READ;
use super::super::*;
use super::cmark_weak_asks::{
    A, B, KEEP, UNDEFINED, alive, end, fixture, grow_old, is_old, object, set_field, start, value,
};
use super::support::*;
use crate::pheap::cmark;
use crate::weakref::{
    js_finreg_new, js_finreg_register, js_weakmap_get, js_weakmap_has, js_weakmap_new,
    js_weakmap_set, js_weakset_add, js_weakset_has, js_weakset_new,
};

/// More than a small cell holds, and room for more pairs without growth.
const PAIRS: u32 = 200;

fn word(bits: u64) -> f64 {
    f64::from_bits(bits)
}
fn set(key: u64, held: u64) {
    js_weakmap_set(value(A), word(key), word(held));
}
fn get(key: u64) -> u64 {
    js_weakmap_get(value(A), word(key)).to_bits()
}
fn has(key: u64) -> bool {
    js_weakmap_has(value(A), word(key)).to_bits() == crate::value::TAG_TRUE
}
/// One young collection. Returns the pairs it read.
fn young() -> usize {
    YOUNG_PAIRS_READ.with(|read| read.set(0));
    let _ = gc_collect_minor();
    YOUNG_PAIRS_READ.with(std::cell::Cell::get)
}
/// The `i`-th key of [`old_map`].
fn key(i: u32) -> u64 {
    let keys = (js_shadow_slot_get(KEEP) & POINTER_MASK) as *const crate::array::ArrayHeader;
    crate::array::js_array_get(keys, i).bits()
}
/// An old map in `A` whose table is a large cell, with `PAIRS` old pairs; an old array in
/// `KEEP` holds the keys, and nothing but the map the values.
fn old_map() {
    js_shadow_slot_set(A, ptr_bits(js_weakmap_new() as usize));
    js_shadow_slot_set(KEEP, ptr_bits(crate::array::js_array_alloc(PAIRS) as usize));
    for _ in 0..PAIRS {
        let key = object(0);
        js_shadow_slot_set(B, key);
        let keys = (js_shadow_slot_get(KEEP) & POINTER_MASK) as *mut crate::array::ArrayHeader;
        let keys = crate::array::js_array_push(keys, crate::JSValue::from_bits(key));
        js_shadow_slot_set(KEEP, ptr_bits(keys as usize));
        set(key, object(1));
    }
    js_shadow_slot_set(B, UNDEFINED);
    grow_old();
    let table = unsafe {
        crate::weakref::storage::owned_storage((js_shadow_slot_get(A) & POINTER_MASK) as *mut _)
    };
    let cell = crate::pheap::cell_of(table as usize).expect("SUBJECT: a page-heap table");
    assert!(cell.large && cell.generation == crate::pheap::Gen::Old);
    assert!(is_old(key(0)) && is_old(get(key(0))), "SUBJECT: old pairs");
    assert_eq!(young(), 0, "an old table with no due slot is not read");
}

#[test]
fn a_young_collection_reads_the_due_pairs_of_an_old_table() {
    let _fixture = fixture();
    old_map();
    let young_key = object(0);
    js_shadow_slot_set(B, young_key);
    set(young_key, object(1));
    // The key and its value stay young once; then the pair is as old as the others.
    assert_eq!(young(), 1);
    assert!(alive(get(young_key)) && !is_old(get(young_key)));
    assert_eq!(young(), 1, "a pair that stays young stays due");
    assert!(alive(get(young_key)) && is_old(get(young_key)));
    assert_eq!(young(), 0);
    assert!((0..PAIRS).all(|i| alive(get(key(i)))));
}

/// The pair of a young table is read once, not once a round.
#[test]
fn a_young_table_is_read_once() {
    let _fixture = fixture();
    js_shadow_slot_set(A, ptr_bits(js_weakmap_new() as usize));
    js_shadow_slot_set(B, object(0));
    set(js_shadow_slot_get(B), object(1));
    assert_eq!(young(), 1);
}

#[test]
fn a_due_pair_goes_with_its_dead_young_key() {
    let _fixture = fixture();
    old_map();
    let (dead, held) = (object(0), object(1));
    set(dead, held);
    let reads = young();
    assert!(reads <= 3, "{reads}: a waiting pair alone is read again");
    assert!(!alive(dead) && !alive(held) && !has(dead));
    assert!((0..PAIRS).all(|i| has(key(i))));
}

#[test]
fn a_young_value_under_an_old_key_is_kept() {
    let _fixture = fixture();
    old_map();
    let held = object(1);
    set(key(7), held);
    for reads in [1, 1, 0] {
        assert_eq!(young(), reads);
        assert!(alive(held) && get(key(7)) == held);
    }
}

/// An array key grows after it was stored: the slot names its stub until the collection
/// writes the array there, and that slot of the old table stays due.
#[test]
fn a_due_key_that_grew_is_rewritten_to_its_array() {
    let _fixture = fixture();
    old_map();
    let array = crate::array::js_array_alloc(2);
    let held = object(1);
    set(ptr_bits(array as usize), held);
    let grown = ptr_bits(crate::array::js_array_grow(array, 64) as usize);
    assert_ne!(grown, ptr_bits(array as usize), "SUBJECT: it moved");
    js_shadow_slot_set(B, grown);
    for _ in 0..3 {
        young();
        assert!(alive(held) && get(grown) == held);
    }
    let map = (js_shadow_slot_get(A) & POINTER_MASK) as *const crate::ObjectHeader;
    let keys = crate::weakref::weak_collection_entries(map);
    assert!(keys.iter().any(|(key, _)| key.to_bits() == grown));
}

extern "C" fn cleanup(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    _: f64,
) -> f64 {
    word(UNDEFINED)
}

/// `first` -> `second` -> `third` -> a value: each pair's value is the key of the next.
/// Only `first` has a root. A symbol in the chain is marked without being scanned.
fn chain(old_table: bool, reversed: bool) {
    let _fixture = fixture();
    if old_table {
        old_map();
    } else {
        js_shadow_slot_set(A, ptr_bits(js_weakmap_new() as usize));
    }
    let symbol = unsafe { crate::symbol::js_symbol_new_empty() }.to_bits();
    let (first, second, third, last) = (object(0), symbol, object(0), object(1));
    let dead = object(0);
    js_shadow_slot_set(B, first);
    let mut pairs = [
        (first, second),
        (second, third),
        (third, last),
        (dead, dead),
    ];
    if reversed {
        pairs.reverse();
    }
    for (key, held) in pairs {
        set(key, held);
    }
    // A WeakSet has the same table; a registry asks for its targets after the fixpoint.
    js_shadow_slot_set(KEEP, object(2));
    let keep = |field, bits| {
        let keep = (js_shadow_slot_get(KEEP) & POINTER_MASK) as *mut crate::ObjectHeader;
        crate::object::js_object_set_field(keep, field, crate::JSValue::from_bits(bits));
    };
    let set = ptr_bits(js_weakset_new() as usize);
    keep(0, set);
    let cleanup = crate::closure::js_closure_alloc(crate::fn_info!(cleanup, 1), 0) as usize;
    let registry = ptr_bits(js_finreg_new(word(ptr_bits(cleanup))) as usize);
    keep(1, registry);
    for target in [third, dead] {
        js_weakset_add(word(set), word(target));
        js_finreg_register(word(registry), word(target), 1.0, word(UNDEFINED));
    }
    let in_set = |key| js_weakset_has(word(set), word(key)).to_bits() == crate::value::TAG_TRUE;
    let jobs = crate::weakref::pending_finalization_jobs_count();
    for _ in 0..3 {
        young();
        assert!([second, third, last].iter().all(|&cell| alive(cell)));
        assert_eq!((get(first), get(second), get(third)), (second, third, last));
        assert!(in_set(third) && !in_set(dead) && !has(dead) && !alive(dead));
        assert_eq!(crate::weakref::pending_finalization_jobs_count(), jobs + 1);
    }
}
#[test]
fn a_value_that_marks_a_waiting_key_settles_its_pair() {
    for old_table in [false, true] {
        for reversed in [false, true] {
            chain(old_table, reversed);
        }
    }
}

/// Pairs that get their key or their value while a marking cycle is open. The table is
/// listed when the cycle starts, for a pair that is none of them.
#[test]
fn pairs_written_inside_a_cycle_outlive_it() {
    for collections in [0, 1, 3] {
        let _fixture = fixture();
        old_map();
        let moved = object(1);
        js_shadow_slot_set(B, moved);
        grow_old();
        // Not due at the start: the one way to what it will hold.
        let (owner, silent) = (get(key(3)), get(key(4)));
        set(key(0), object(1));
        start(0);
        assert!(cmark::step_words(usize::MAX), "SUBJECT: dry, but open");
        let (behind, fresh, new_key) = (object(0), object(1), object(0));
        set_field(owner, behind);
        set(key(5), fresh);
        // An old value that leaves its root for a pair with a new key.
        set(new_key, moved);
        js_shadow_slot_set(B, new_key);
        for _ in 0..collections {
            young();
        }
        end();
        for _ in 0..2 {
            assert!(alive(owner) && alive(silent) && get(key(4)) == silent);
            assert!(
                alive(behind),
                "{collections}: behind a pair not due at the start"
            );
            assert!(alive(fresh) && get(key(5)) == fresh);
            assert!(alive(moved) && get(new_key) == moved);
            young();
        }
    }
}

/// A dead old pair that was not due at the start of a cycle goes at its end.
#[test]
fn a_dead_pair_not_due_at_the_start_goes_with_the_cycle() {
    let _fixture = fixture();
    old_map();
    let (dead, held) = (object(0), object(1));
    js_shadow_slot_set(B, dead);
    set(dead, held);
    grow_old();
    assert!(is_old(dead) && is_old(held), "SUBJECT: an old pair");
    js_shadow_slot_set(B, UNDEFINED);
    set(key(0), object(1));
    start(0);
    end();
    assert!(!alive(dead) && !alive(held) && !has(dead));
}

mod ids {
    use super::*;
    use std::cell::Cell;
    use std::ffi::c_void;

    const ID: u64 = crate::value::HANDLE_TAG | 0x2345;
    thread_local! {
        static LIVE: Cell<bool> = const { Cell::new(true) };
    }
    extern "C" fn phase(_: u32) -> bool {
        true
    }
    extern "C" fn observe(_: u64, _: extern "C" fn(u64, *mut c_void), _: *mut c_void) -> bool {
        true
    }
    extern "C" fn is_live(bits: u64) -> bool {
        bits & POINTER_MASK != ID & POINTER_MASK || LIVE.with(Cell::get)
    }

    /// An id is given out again only after a full trace released it, and that trace takes
    /// its pair. So a pair keyed by an id is never owed to a young collection for its key:
    /// it holds the old value until the trace, and only the new one after it.
    #[test]
    fn a_reused_id_finds_nothing_of_its_old_pair() {
        std::thread::spawn(|| {
            let _fixture = fixture();
            full_trace::perry_ffi_gc_register_pool_handle_trace(phase, observe);
            full_trace::perry_ffi_gc_register_pool_handle_liveness(is_live);
            old_map();
            let before = object(1);
            set(ID, before);
            for reads in [1, 1, 0] {
                assert_eq!(young(), reads);
                assert!(get(ID) == before && alive(before));
            }
            LIVE.with(|live| live.set(false));
            js_gc_collect();
            assert!(!has(ID), "the trace that releases the id takes its pair");
            assert!(!alive(before));
            LIVE.with(|live| live.set(true));
            assert_eq!(young(), 0);
            let after = object(1);
            set(ID, after);
            for reads in [1, 1, 0] {
                assert_eq!(young(), reads);
                assert!(get(ID) == after && alive(after));
            }
        })
        .join()
        .expect("the fixture must not panic");
    }
}
