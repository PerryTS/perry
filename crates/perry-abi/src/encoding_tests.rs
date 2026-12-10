use super::*;

#[test]
fn an_array_birth_header_packs_length_low_and_capacity_high() {
    assert_eq!(array_birth_header(3, 8), 3 | 8 << 32);
    assert_eq!(array_birth_header(4, 4), 4 | 4 << 32);
}

#[test]
#[should_panic(expected = "capacity is below its length")]
fn an_array_birth_below_its_length_is_refused() {
    array_birth_header(5, 4);
}

#[test]
fn a_gc_plan_marks_only_any_slots_and_refuses_special_or_oversized_layouts() {
    // Slots: Any, F64, Any.
    assert_eq!(layout_gc_plan(3, 0b00_01_00), LAYOUT_GC_PLAN_STATIC | 0b101);
    assert_eq!(
        layout_gc_plan(LAYOUT_GC_PLAN_MAX_SLOTS, 0),
        LAYOUT_GC_PLAN_STATIC | 0x7fff_ffff
    );
    assert_eq!(layout_gc_plan(LAYOUT_GC_PLAN_MAX_SLOTS + 1, 0), 0);
    assert_eq!(layout_gc_plan(2, 0b11_00), 0);
}

#[test]
fn runtime_symbol_atoms_never_share_a_hash_with_well_known_symbols() {
    for n in 0..64 {
        for number in 0..WELL_KNOWN_SYMBOLS.len() as u32 {
            assert_ne!(
                runtime_symbol_atom_hash(n),
                well_known_symbol_atom_hash(number)
            );
        }
    }
}

#[test]
fn well_known_symbol_numbers_follow_the_table() {
    assert_eq!(well_known_symbol_number("iterator"), Some(0));
    assert_eq!(well_known_symbol_number("asyncDispose"), Some(14));
    assert_eq!(well_known_symbol_number("Symbol.iterator"), None);
}

#[test]
fn a_fill_birth_has_the_larger_of_its_floor_and_its_reserve() {
    assert_eq!(fill_birth_capacity(0, 0), MIN_ARRAY_CAPACITY);
    assert_eq!(fill_birth_capacity(5, 0), 5);
    assert_eq!(fill_birth_capacity(2, 9), 9);
    assert_eq!(fill_birth_capacity(10, 6), 10);
}

#[test]
fn callable_headers_are_closures_or_objects_and_proxies_with_the_callable_fact() {
    let callable = |kind: u8, facts: u16| {
        let [lo, hi] = facts.to_ne_bytes();
        gc_header_word_is_callable(u32::from_ne_bytes([kind, 0, lo, hi]))
    };
    assert!(callable(GC_TYPE_CLOSURE, 0));
    assert!(callable(GC_TYPE_OBJECT, GC_OBJECT_CALLABLE));
    assert!(callable(GC_TYPE_PROXY, GC_OBJECT_CALLABLE));
    assert!(!callable(GC_TYPE_OBJECT, 0));
    assert!(!callable(GC_TYPE_PROXY, 0));
    assert!(!callable(GC_TYPE_RECORD_ELEMS, GC_OBJECT_CALLABLE));
}

#[test]
fn a_closure_capture_count_fills_its_23_bits() {
    assert_eq!(
        checked_closure_capture_count(CLOSURE_CAPTURE_COUNT_MASK as usize),
        CLOSURE_CAPTURE_COUNT_MASK
    );
}

#[test]
#[should_panic(expected = "exceeds the 23-bit header capacity")]
fn a_closure_capture_count_past_23_bits_is_refused() {
    checked_closure_capture_count(CLOSURE_CAPTURE_COUNT_MASK as usize + 1);
}

#[test]
fn a_key_word_folds_its_bloom_and_saturates_after_a_slotted_predecessor() {
    const TAG: u64 = 0x7ffe_0000_0000_0000;
    assert_eq!(
        canonical_key_attribute_word(0, 1, 0b100, None),
        TAG | 1 | 2 << 8 | 0b100 << 16
    );
    let slotted = canonical_key_attribute_word(0, 0, 0, Some(5));
    assert_eq!(slotted, TAG | 0xc0 << 8 | 5 << 16);
    assert_eq!(
        canonical_key_attribute_word(slotted, 0, 0, None),
        TAG | 0x40 << 8 | 0xffff << 16 | 0xffff << 32
    );
}
