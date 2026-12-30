//! O1 separates collecting nonmoving holders from ordinary movable backing.
use super::super::*;
use super::support::*;

#[test]
fn collecting_holder_publication_blocks_emergency_collection() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _publication = crate::gc::GcSuppressScope::new();
    assert!(!super::super::gc_try_emergency_reclaim());
}
