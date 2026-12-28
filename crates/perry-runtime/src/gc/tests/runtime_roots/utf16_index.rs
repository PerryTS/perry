use super::*;
use crate::string::{js_string_char_code_at, js_string_from_str, test_utf16_index_entries};

#[test]
fn utf16_index_scanner_is_registered() {
    gc_init();
    assert!(
        MUTABLE_ROOT_SCANNERS.with(|scanners| scanners.borrow().iter().any(|entry| {
            entry.scanner as usize
                == crate::string::scan_utf16_index_roots_mut as MutableRootScanner as usize
        }))
    );
}

#[test]
fn utf16_index_is_pruned_before_full_sweep_reuses_addresses() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner(crate::string::scan_utf16_index_roots_mut);
    let s = js_string_from_str(&"中😀".repeat(256));
    assert_eq!(js_string_char_code_at(s, 767), 0xde00 as f64);
    assert!(!test_utf16_index_entries().is_empty());
    let force_marks = crate::gc::block_persist_force_mark_count();
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    assert_eq!(
        crate::gc::block_persist_force_mark_count(),
        force_marks,
        "fixture must not share a persisting block with a live object"
    );
    assert!(
        test_utf16_index_entries().is_empty(),
        "dead strings must release index storage"
    );
}
