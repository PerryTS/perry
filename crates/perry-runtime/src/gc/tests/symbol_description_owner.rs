//! A fresh symbol owns its description edge, without native description maps.
use super::super::*;
use super::support::*;
#[test]
fn symbol_description_moves_with_its_symbol_owner() {
    check_description();
}
fn check_description() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let desc = crate::string::js_string_from_bytes(b"owned-symbol".as_ptr(), 12);
    let owner = unsafe { crate::symbol::alloc_symbol(desc, false) };
    js_shadow_slot_set(0, crate::value::POINTER_TAG | owner as u64);
    let _ = gc_collect_minor();
    let moved =
        (js_shadow_slot_get(0) & crate::value::POINTER_MASK) as *mut crate::symbol::SymbolHeader;
    assert!(
        crate::gc::kept_in_place(moved, owner),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let desc_after = unsafe { (*moved).description };
    assert!(
        crate::gc::kept_in_place(desc_after, desc),
        "page heap: the child of the owner must be the same cell after the collection, and a collection must have reached it"
    );
    assert_eq!(
        unsafe { crate::symbol::symbol_description_text(moved) }.as_deref(),
        Some(b"owned-symbol".as_slice())
    );
    let empty = unsafe { crate::symbol::alloc_symbol(std::ptr::null_mut(), false) };
    assert!(unsafe { crate::symbol::symbol_description_text(empty) }.is_none());
}
