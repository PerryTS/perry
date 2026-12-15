use std::sync::Once;

use perry_ffi::{gc_register_mutable_root_scanner_named, GcRootVisitor};

static GC_REGISTERED: Once = Once::new();

/// Register the callbacks this crate holds. Each backend calls it from its own
/// registration, before it retains a callback.
pub fn ensure_gc_scanner_registered() {
    GC_REGISTERED.call_once(|| {
        gc_register_mutable_root_scanner_named("perry-ui-apple", scan_roots);
    });
}

fn scan_roots(visitor: &mut GcRootVisitor<'_>) {
    crate::media::scan_gc_roots(visitor);
    crate::system::scan_gc_roots(visitor);
    #[cfg(not(target_os = "watchos"))]
    crate::callbacks::scan_gc_roots(visitor);
    #[cfg(not(any(target_os = "tvos", target_os = "watchos")))]
    crate::widgets::scan_gc_roots(visitor);
    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    {
        crate::app::scan_gc_roots(visitor);
        crate::input::scan_gc_roots(visitor);
        crate::uikit::scan_gc_roots(visitor);
    }
}
