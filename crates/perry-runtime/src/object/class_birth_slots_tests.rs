//! Every inline slot of an instance is written at its birth.

use super::*;

const CLASS: u32 = 0x5A00_0C01;
const FIELDS: u32 = 12;
const KEYS: &[u8] = b"a\0b\0c\0d\0e\0f\0g\0h\0i\0j\0k\0l";

#[test]
fn a_class_birth_in_a_used_cell_shows_no_old_word() {
    std::thread::spawn(|| {
        crate::gc::gc_init();
        let birth =
            || js_object_alloc_class_with_keys(CLASS, 0, FIELDS, KEYS.as_ptr(), KEYS.len() as u32);
        let slots = |object: *mut ObjectHeader| unsafe {
            crate::meta_slots_of!(crate::meta_obj_runtime_born!(object)) as *mut u64
        };
        let mut used = std::collections::HashSet::new();
        for _ in 0..512 {
            let object = birth();
            used.insert(object as usize);
            for i in 0..FIELDS as usize {
                // GC_STORE_AUDIT(POINTER_FREE): `true`, which names no cell.
                unsafe { slots(object).add(i).write(crate::value::TAG_TRUE) };
            }
        }
        crate::gc::js_gc_collect();
        let mut again = 0;
        for _ in 0..4096 {
            let object = birth();
            again += used.contains(&(object as usize)) as u32;
            for i in 0..FIELDS as usize {
                let word = unsafe { slots(object).add(i).read() };
                assert_eq!(word, crate::value::TAG_UNDEFINED, "slot {i}");
            }
        }
        assert!(again > 0, "premise: a birth used a freed cell");
    })
    .join()
    .unwrap();
}
