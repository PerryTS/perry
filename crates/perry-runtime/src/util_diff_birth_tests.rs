//! `util.diff` makes one string for each character of a text before it builds the list. The
//! births of the later ones can collect.

use super::*;
use crate::pheap::scan::test_every_birth_collects;

const CHARS: u32 = 48;

#[test]
fn the_characters_of_a_text_outlive_the_births_of_the_later_ones() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            crate::gc::gc_init();
            crate::pheap::scan::test_force_scan();
            let char_at = |i: u32| char::from_u32(0x4e00 + i).unwrap();
            let boxed = |s: &str| {
                let cell = js_string_from_bytes(s.as_ptr(), s.len() as u32);
                crate::value::js_nanbox_string(cell as i64)
            };
            let scope = crate::gc::RuntimeHandleScope::new();
            let text: String = (0..CHARS).map(char_at).collect();
            let (text, none) = (scope.root_nanbox_f64(boxed(&text)), boxed(""));
            // Of the collections of this schedule one in 16 is a full.
            test_every_birth_collects(true);
            // Closes the runs of cells that were open before, and the trigger's bound with them.
            crate::gc::js_gc_collect();
            let before = test_every_birth_collects(true);
            let list = js_util_diff(text.get_nanbox_f64(), none);
            let after = test_every_birth_collects(false);
            assert!(
                after > before + 32,
                "premise: fulls ran while the list grew"
            );
            let list = scope.root_nanbox_f64(list);
            let list = || array_ptr_from_value(list.get_nanbox_f64()).unwrap();
            assert_eq!(js_array_length(list()), CHARS);
            for i in 0..CHARS {
                let tuple = array_ptr_from_value(js_array_get_f64(list(), i)).unwrap();
                let value = js_array_get_f64(tuple, 1);
                let cell = (value.to_bits() & crate::value::POINTER_MASK) as usize;
                assert!(
                    crate::gc::cell_generation(cell).is_some(),
                    "character {i} was freed while the list was built"
                );
                assert_eq!(read_js_string(value), Some(char_at(i).to_string()));
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
