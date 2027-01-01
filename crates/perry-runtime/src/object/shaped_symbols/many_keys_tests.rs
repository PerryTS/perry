//! An object with many symbol keys finds each through its overflow's index,
//! and answers as a scan of its key list does.

use super::*;

/// The keys the scans went through while `f` ran.
fn scanned(f: impl FnOnce()) -> usize {
    let before = SCANNED.with(|scanned| scanned.get());
    f();
    SCANNED.with(|scanned| scanned.get()) - before
}

#[test]
fn a_lookup_among_many_symbols_scans_no_key_list() {
    crate::pheap::scan::test_force_scan();
    const KEYS: usize = 3_000;
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    let symbols: crate::gc::RootedSlice<'_> = (0..KEYS)
        .map(|_| scope.root_nanbox_f64(unsafe { crate::symbol::js_symbol_new_empty() }))
        .collect();
    let addr = |i: usize| (symbols[i].get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
    let object = || obj.with_mut_ptr::<ObjectHeader, _>(|o| o as usize);
    unsafe {
        for i in 0..KEYS {
            assert!(define(object(), addr(i), (i as f64).to_bits(), 0));
        }
        assert!(super::super::overflow::has_overflow(object() as *const _));
        let work = scanned(|| {
            for i in 0..KEYS {
                assert_eq!(get(object(), addr(i)), Some((i as f64).to_bits()));
            }
        });
        assert_eq!(work, 0);

        // A deleted key is gone, and comes back as the last one.
        assert!(delete(object(), addr(7)));
        assert_eq!(get(object(), addr(7)), None);
        assert!(define(object(), addr(7), 70f64.to_bits(), 0));
        assert!(define(object(), addr(9), 90f64.to_bits(), 0));
        crate::gc::gc_collect_minor();
        assert_eq!(get(object(), addr(7)), Some(70f64.to_bits()));
        let order: Vec<usize> = entries(object(), false).iter().map(|e| e.0).collect();
        assert_eq!(order.len(), KEYS);
        assert_eq!(order[KEYS - 1], addr(7));
        assert_eq!(order[8], addr(9), "a redefinition keeps its place");

        // A private entry is in no index, and is found all the same.
        define_internal_slot(
            object() as *mut _,
            &super::super::runtime_layouts::NP_SYMBOL_TOKEN_TABLE,
            5f64.to_bits(),
        );
        let private = super::super::runtime_layouts::runtime_symbol_of_atom(
            &super::super::runtime_layouts::NP_SYMBOL_TOKEN_TABLE,
        )
        .unwrap() as usize;
        assert_eq!(
            own_private(object() as *const _, private),
            Some(5f64.to_bits())
        );
        assert_eq!(get(object(), addr(8)), Some(8f64.to_bits()));
    }
}
