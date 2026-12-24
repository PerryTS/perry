//! A layout note counts at every index of an array. The header's layout word
//! describes the whole live prefix, so a store the note skips would leave a
//! declaration that no longer holds.

use super::super::*;
use super::support::*;
use crate::array::ArrayHeader;

const LEN: u32 = 16_000_001;

/// An array with room for `LEN` + 1 elements and a live prefix of `LEN`. The
/// prefix is never read here.
unsafe fn array_with_prefix() -> *mut ArrayHeader {
    let arr = crate::array::js_array_alloc(LEN + 1);
    (*arr).length = LEN;
    arr
}

unsafe fn layout_word(arr: *mut ArrayHeader) -> u16 {
    (*((arr as usize - GC_HEADER_SIZE) as *const GcHeader))._reserved
}

#[test]
fn an_object_after_many_numbers_ends_the_pointer_free_layout() {
    let _no_move = GcSuppressScope::new();
    unsafe {
        for aware in [false, true] {
            let arr = array_with_prefix();
            layout_init_pointer_free(arr as *mut u8);
            assert_eq!(
                layout_word(arr) & GC_LAYOUT_STATE_MASK,
                GC_LAYOUT_POINTER_FREE
            );
            let child = string_bits(young_leaf());
            if aware {
                layout_note_slot_aware(arr as usize, LEN as usize, child, crate::value::TAG_HOLE);
            } else {
                layout_note_slot(arr as usize, LEN as usize, child);
            }
            assert_ne!(
                layout_word(arr) & GC_LAYOUT_STATE_MASK,
                GC_LAYOUT_POINTER_FREE,
                "aware={aware}"
            );
            (*arr).length = 0;
        }
    }
}

#[test]
fn a_number_after_many_objects_ends_the_all_pointer_layout() {
    let _no_move = GcSuppressScope::new();
    unsafe {
        let arr = array_with_prefix();
        layout_init_all_pointer_slots(arr as *mut u8);
        assert_ne!(layout_word(arr) & GC_LAYOUT_ALL_POINTERS, 0);
        layout_note_slot(arr as usize, LEN as usize, 1.5f64.to_bits());
        assert_eq!(layout_word(arr) & GC_LAYOUT_ALL_POINTERS, 0);
        (*arr).length = 0;
    }
}
