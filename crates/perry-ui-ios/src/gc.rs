use std::sync::Once;

use perry_ffi::{gc_register_mutable_root_scanner_named, GcRootVisitor};

static GC_REGISTERED: Once = Once::new();

/// Register the callbacks only iOS holds; `perry_ui_apple` registers its own.
pub(crate) fn ensure_registered() {
    GC_REGISTERED.call_once(|| {
        gc_register_mutable_root_scanner_named("perry-ui-ios", scan_roots);
    });
}

fn scan_roots(visitor: &mut GcRootVisitor<'_>) {
    crate::adaptive_layout::scan_adaptive_layout_gc_roots(visitor);
    crate::deeplinks::scan_deeplinks_gc_roots(visitor);
    crate::image_picker::scan_image_picker_gc_roots(visitor);
    crate::notifications::scan_notifications_gc_roots(visitor);
}
