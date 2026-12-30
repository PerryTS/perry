//! #10735: the cached CommonJS main module is a root. A real collection keeps
//! the record the cache names and frees an unrooted twin.
//!
//! Lives here because the collection needs `CopyingNurseryTestGuard`, private
//! to this `gc::tests` tree. That guard clears the thread's mutable scanner
//! registry, so this file registers the scanner under test again.

use super::super::*;
use super::support::CopyingNurseryTestGuard;

#[test]
fn the_cached_main_module_survives_a_collection_that_frees_its_twin() {
    let _nursery = CopyingNurseryTestGuard::new(0);
    // `CopyingNurseryTestGuard::new` clears the thread's scanner registry so
    // this collection sees exactly the roots the test installs -- put the
    // one under test back.
    gc_register_mutable_root_scanner(crate::module_require::scan_cjs_main_module_root_mut);

    // The CommonJS support module publishes the entry's record through
    // `js_cjs_install`; any heap object stands in for it here.
    let record = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    crate::module_require::js_set_cjs_main_module(record);
    let before_bits =
        crate::module_require::test_cjs_main_module_bits().expect("placeholder must be published");

    let twin = crate::gc::tests::support::young_leaf();
    js_gc_collect();

    let after_bits = crate::module_require::test_cjs_main_module_bits()
        .expect("placeholder must survive the collection");

    assert!(
        crate::gc::kept_in_place(before_bits, after_bits),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        crate::gc::tests::support::cell_generation(twin),
        None,
        "the same collection frees an unrooted twin of the placeholder"
    );
}
