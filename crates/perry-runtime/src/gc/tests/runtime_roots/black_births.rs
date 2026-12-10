//! Births while a full cycle marks are born black.
//!
//! A cycle allocates black from its first slice on (`set_birth_extra_flags`):
//! every young birth carries the live colour, and `gc_note_cycle_birth_of`
//! moves it from the header to the block's mark bits. A birth that missed that
//! step is unmarked inside a cycle that has already taken its snapshot: the
//! sweep frees it while the program still holds it. No other test names a
//! plain object, array or string born mid-mark: the JSON test above covers
//! one construction path.
use super::*;

unsafe fn births(round: usize) -> Vec<*mut u8> {
    let mut out = Vec::new();
    for i in 0..24 {
        out.push(crate::object::js_object_alloc(0, 2) as *mut u8);
        out.push(crate::array::js_array_alloc(4) as *mut u8);
        let text = format!("black birth {round} {i}");
        out.push(crate::js_string_from_bytes(text.as_ptr(), text.len() as u32) as *mut u8);
    }
    out
}

#[test]
fn young_births_during_marking_are_born_marked() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let mut state = GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
    state.set_progress_kind(GcProgressKind::NormalIncremental);
    state.step(GcWorkBudget::bounded(1));
    assert_eq!(state.phase(), GcCyclePhase::MarkPropagation);
    unsafe {
        let _no_move = crate::gc::GcSuppressScope::new();
        let born = births(0);
        for &p in &born {
            let header = header_from_user_ptr(p);
            assert!(
                crate::arena::pointer_in_nursery(p as usize),
                "a plain birth is young"
            );
            assert!(
                crate::gc::mark_state::is_marked(header),
                "a birth during marking is born marked (type {})",
                (*header).obj_type
            );
        }
        // A birth between slices, once the cycle has made progress.
        state.step(GcWorkBudget::bounded(1));
        if state.phase() == GcCyclePhase::MarkPropagation {
            for &p in &births(1) {
                assert!(crate::gc::mark_state::is_marked(header_from_user_ptr(p)));
            }
        }
        // Finish the cycle; nothing reads a birth after a sweep that may have
        // freed it.
        for _ in 0..100_000 {
            if state.phase() == GcCyclePhase::Complete {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Complete);
        let _ = state.take_outcome().unwrap();
    }
}
