//! GC program lifetime after bounded cache eviction releases its strong roots.
use super::*;
use crate::regex::RegExpHeader;

fn text<'s>(scope: &'s RuntimeHandleScope, value: &str) -> RuntimeHandle<'s> {
    scope.root_string_ptr(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ))
}

fn regex<'s>(scope: &'s RuntimeHandleScope, pattern: &str, flags: &str) -> RuntimeHandle<'s> {
    let source = text(scope, pattern);
    let flags = text(scope, flags);
    scope.root_raw_mut_ptr(source.with_const_ptr(|source| {
        flags.with_const_ptr(|flags| crate::regex::js_regexp_new(source, flags))
    }))
}

fn matches(re: &RuntimeHandle<'_>, input: &str) -> bool {
    let scope = RuntimeHandleScope::new();
    let input = text(&scope, input);
    re.with_const_ptr(|re| input.with_const_ptr(|input| crate::regex::js_regexp_test(re, input)))
        != 0
}

fn programs() -> usize {
    let mut cursor = crate::arena::ArenaObjectCursor::new(crate::arena::ArenaWalkOrder::Address);
    let mut remaining = usize::MAX;
    let mut count = 0;
    while let Some((header, _)) = cursor.next_budgeted(&mut remaining) {
        if unsafe { (*(header as *const GcHeader)).obj_type == GC_TYPE_REGEX_PROGRAM } {
            count += 1;
        }
    }
    count
}

#[test]
fn regexp_cache_registers_roots_only_on_use_and_not_again_after_eviction() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    super::perex_public::register_host_roots();
    let _ = crate::object::js_get_global_this();
    let before = root_scanner_registry_counts().1;
    crate::regex::perex_cache::census();
    assert_eq!(root_scanner_registry_counts().1, before);
    let scope = RuntimeHandleScope::new();
    let re = regex(&scope, "registered-on-use", "");
    assert_eq!(root_scanner_registry_counts().1, before + 1);
    assert!(matches(&re, "registered-on-use"));
    assert_eq!(root_scanner_registry_counts().1, before + 1);
    crate::regex::perex_cache::clear_for_tests();
    let re = regex(&scope, "registered-on-use", "");
    assert!(matches(&re, "registered-on-use"));
    assert_eq!(root_scanner_registry_counts().1, before + 1);
}

#[test]
fn perex_lifecycle_literal_and_dynamic_construction_have_independent_state() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    super::perex_public::register_host_roots();
    let scope = RuntimeHandleScope::new();
    let source = text(&scope, "born[0-9]+built");
    let flags = text(&scope, "g");
    let site = Box::leak(Box::new([0u64; 2])).as_mut_ptr();
    let mut owners = Vec::new();
    for _ in 0..2 {
        owners.push(scope.root_raw_mut_ptr(source.with_const_ptr(|source| {
            flags.with_const_ptr(|flags| {
                crate::regex::test_regexp_literal(source, flags, site as i64)
            })
        })));
    }
    owners.push(regex(&scope, "born[0-9]+built", "g"));
    for (i, owner) in owners.iter().enumerate() {
        assert!(
            owner
                .with_const_ptr(|p| crate::regex::test_original_strings_and_program(p))
                .2
        );
        for other in &owners[..i] {
            assert_ne!(
                handle_address::<RegExpHeader>(owner),
                handle_address::<RegExpHeader>(other)
            );
        }
    }
    assert!(matches(&owners[0], "xx born42built"));
    assert_eq!(
        owners[0].with_const_ptr(|p| crate::regex::regex_last_index_offset(p)),
        14
    );
    for owner in &owners[1..] {
        assert_eq!(
            owner.with_const_ptr(|p| crate::regex::regex_last_index_offset(p)),
            0
        );
    }
    gc_collect_minor();
    assert!(matches(&owners[1], "born7built"));
    assert!(!matches(&owners[1], "nothing"));
    assert!(matches(&owners[2], "born8built"));
    let insensitive = regex(&scope, "born[0-9]+built", "i");
    assert!(matches(&insensitive, "BORN9BUILT"));
}

fn caches() -> usize {
    let mut cursor = crate::arena::ArenaObjectCursor::new(crate::arena::ArenaWalkOrder::Address);
    let mut remaining = usize::MAX;
    let mut count = 0;
    while let Some((header, _)) = cursor.next_budgeted(&mut remaining) {
        if unsafe { (*(header as *const GcHeader)).obj_type == GC_TYPE_REGEX_CACHE } {
            count += 1;
        }
    }
    count
}
