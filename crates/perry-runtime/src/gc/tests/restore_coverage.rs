//! #9877: the diagnostic must describe the actual repair walk and its slots.
use super::super::*;
use super::support::*;

#[test]
fn restore_coverage_keeps_an_untraced_malloc_parents_uncovered_page() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    reset_remembered_set();
    unsafe {
        let child = young_leaf();
        let mut captures = vec![crate::value::TAG_UNDEFINED; LARGE_OBJECT_THRESHOLD_BYTES / 8 + 64];
        captures[1] = string_bits(child);
        let closure = crate::closure::js_closure_alloc_init(
            std::ptr::null(),
            captures.len() as u32,
            captures.as_ptr(),
        );
        let header = header_from_user_ptr(closure as *const u8) as usize;
        let slot = crate::closure::closure_capture_slots_mut(closure).add(1);
        let page = crate::arena::generation_page_for_addr(slot as usize);
        activate_malloc_registry_for_tests();
        assert!(super::super::malloc::gc_malloc_header_is_local(
            header as *const GcHeader
        ));
        assert_eq!(
            crate::gc::mark_state::flags((header as *const GcHeader)) & GC_FLAG_MARKED,
            0
        );
        // A scan can miss an owner's other pages. Repair must retain their
        // young edges even when the malloc parent was not marked this minor.
        let snapshot = RememberedDirtySnapshot {
            external_dirty_entries: vec![(page + 1, header), (page + 2, header), (0, 0)],
            dirty_pages: [page + 1, page + 2].into_iter().collect(),
            fallback_headers: Vec::new(),
        };
        remembered_set_clear();
        restore_surviving_dirty_coverage::<{ cfg!(test) }>(
            &snapshot,
            &Default::default(),
            "malloc_uncovered",
        );
        assert!(
            EXTERNAL_DIRTY_SLOT_PAGES.with(|s| {
                s.borrow()
                    .get(&page)
                    .is_some_and(|owners| owners.contains(&header))
            }),
            "repair must restore the young capture's page for an unmarked malloc owner"
        );
        remembered_set_clear();
    }
}
