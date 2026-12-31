//! `opendir` builds one Dirent for each entry before the directory's record exists. The births
//! of a later Dirent can collect, and a full collection frees every cell no root names.

use super::js_fs_opendir_value_with_path;
use crate::fs::dir_read_next_result;
use crate::pheap::scan::test_every_birth_collects;

const ENTRIES: usize = 12;

#[test]
fn finished_dirents_outlive_the_births_of_the_later_ones() {
    let dir = std::env::temp_dir().join(format!("perry-opendir-births-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for i in 0..ENTRIES {
        std::fs::write(dir.join(format!("entry-{i:02}")), b"").unwrap();
    }
    let path = dir.to_str().unwrap().to_owned();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(move || {
            crate::gc::gc_init();
            // Only a thread that scans its stack collects inside an allocation.
            crate::pheap::scan::test_force_scan();
            let boxed = |s: &str| {
                let cell = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
                crate::value::js_nanbox_string(cell as i64)
            };
            let path = boxed(&path);
            let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
            // Of the collections of this schedule one in 16 is a full.
            test_every_birth_collects(true);
            // Closes the runs of cells that were open before, and the trigger's bound with them.
            crate::gc::js_gc_collect();
            let before = test_every_birth_collects(true);
            let opened = js_fs_opendir_value_with_path(path, undefined);
            let after = test_every_birth_collects(false);
            assert!(opened.is_ok());
            assert!(
                after > before + 32,
                "premise: fulls ran while the list grew"
            );
            // The first directory of this thread.
            for i in 0..ENTRIES {
                let entry = dir_read_next_result(1).ok().flatten().expect("an entry");
                let cell = (entry.to_bits() & crate::value::POINTER_MASK) as usize;
                assert!(
                    crate::gc::cell_generation(cell).is_some(),
                    "dirent {i} was freed while the list was built"
                );
                let key = crate::string::js_string_from_bytes(b"name".as_ptr(), 4);
                let name = crate::object::js_object_get_field_by_name(cell as *const _, key);
                assert_eq!(
                    crate::validators::received::read_js_string_pub(f64::from_bits(name.bits())),
                    format!("entry-{i:02}")
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
