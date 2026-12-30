use perry_ffi::{GcRootVisitor, gc_register_mutable_root_scanner_named};

/// Register the callbacks this crate holds. Each backend calls it from its own
/// registration, before it retains a callback.
pub fn ensure_gc_scanner_registered() {
    gc_register_mutable_root_scanner_named("perry-ui-apple", scan_roots);
}

fn scan_roots(visitor: &mut GcRootVisitor<'_>) {
    crate::media::scan_gc_roots(visitor);
}
