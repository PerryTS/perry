//! A growing string is a tagged word that names a cell, and the cell names a
//! buffer: both are kept through the word alone, and a store of the word owes
//! the same barriers as a store of a heap string. The page heap ages a cell in
//! place: a collection that reached it leaves it a survivor or old, never new.

use super::super::barrier::satb::satb_logged_for_tests;
use super::super::*;
use super::support::*;
use crate::pheap::{Gen, cell_of};
use crate::string::growing::{append, view};
use crate::value::{heap_ref_addr, is_growing_string_bits};

/// The generation of the allocated cell that holds `addr`; `None` once it is free.
fn generation(addr: usize) -> Option<Gen> {
    cell_of(addr).map(|cell| cell.generation)
}

/// A collection reached the cell that holds `addr` and aged it in place.
fn reached(addr: usize) -> bool {
    matches!(generation(addr), Some(Gen::Survivor | Gen::Old))
}

fn growing(parts: [&str; 2]) -> u64 {
    let [l, r] =
        parts.map(|t| f64::from_bits(string_bits(crate::string::js_string_from_str(t) as usize)));
    append(l, r).expect("a growing string").to_bits()
}

fn text(bits: u64) -> String {
    let (data, len, _) = view(bits).expect("a growing string");
    String::from_utf8(unsafe { std::slice::from_raw_parts(data, len as usize) }.to_vec()).unwrap()
}

#[test]
fn a_minor_collection_keeps_the_cell_and_its_buffer() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let before = growing(["kept by its ", "word alone"]);
    js_shadow_slot_set(0, before);
    let data = view(before).unwrap().0;
    assert_eq!(generation(heap_ref_addr(before)), Some(Gen::New));
    assert_eq!(generation(data as usize), Some(Gen::New));
    gc_collect_minor();
    let after = js_shadow_slot_get(0);
    assert!(is_growing_string_bits(after));
    assert!(
        reached(heap_ref_addr(after)),
        "the collection reached the cell"
    );
    assert!(
        reached(view(after).unwrap().0 as usize),
        "the collection reached the buffer"
    );
    assert_eq!(text(after), "kept by its word alone");
    let more = append(
        f64::from_bits(after),
        f64::from_bits(growing([" and goes", " on"])),
    );
    assert_eq!(
        text(more.unwrap().to_bits()),
        "kept by its word alone and goes on"
    );
    js_shadow_slot_set(0, after);
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
    assert_eq!(text(js_shadow_slot_get(0)), "kept by its word alone");
}

#[test]
fn an_old_object_keeps_a_young_growing_string() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    unsafe {
        let (owner, fields) = alloc_old_test_object(1);
        js_shadow_slot_set(0, ptr_bits(owner as usize));
        let word = growing(["held by an ", "old object"]);
        js_write_barrier_slot(ptr_bits(owner as usize), fields as u64, word);
        fields.write(word);
        assert_eq!(generation(heap_ref_addr(word)), Some(Gen::New));
        gc_collect_minor();
        assert!(
            reached(heap_ref_addr(fields.read())),
            "the collection reached the string through the old object's slot"
        );
        assert_eq!(text(fields.read()), "held by an old object");
    }
}

/// The log of the incremental mark holds the word a store drops.
#[test]
fn an_overwrite_during_the_mark_logs_the_dropped_word() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    unsafe {
        let (owner, fields) = alloc_old_test_object(1);
        js_shadow_slot_set(0, ptr_bits(owner as usize));
        let word = growing(["dropped while ", "marking"]);
        js_write_barrier_slot(ptr_bits(owner as usize), fields as u64, word);
        fields.write(word);
        let mut state = GcCycleState::new_full(GcTriggerSnapshot {
            kind: GcTriggerKind::Manual,
            steps_before: Some(GcStepSnapshot::current()),
        });
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        for _ in 0..1000 {
            if satb_marking() {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert!(satb_marking(), "premise: the snapshot is taken");
        let word = fields.read();
        js_write_barrier_slot_validated_parent(owner as u64, fields as u64, crate::value::TAG_NULL);
        fields.write(crate::value::TAG_NULL);
        let logged = satb_logged_for_tests();
        let addr = heap_ref_addr(word) as u64;
        assert!(
            logged.iter().any(|w| *w == word || *w == addr),
            "{word:#x} is not in {logged:x?}"
        );
        let _ = state.run_to_completion();
    }
}
