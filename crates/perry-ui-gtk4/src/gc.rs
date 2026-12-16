use std::sync::Once;

static GC_SCANNER_REGISTERED: Once = Once::new();

pub(crate) fn ensure_gc_scanner_registered() {
    perry_ui::ensure_gc_scanner_registered();
    GC_SCANNER_REGISTERED.call_once(|| {
        perry_ffi::gc_register_mutable_root_scanner_named("perry-ui-gtk4", scan_gtk4_gc_roots);
    });
}

fn scan_gtk4_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    crate::drag_drop::scan_gtk4_drag_drop_gc_roots(visitor);
    crate::media_playback::scan_gtk4_media_playback_gc_roots(visitor);
    crate::widgets::lazyvstack::scan_gtk4_lazyvstack_gc_roots(visitor);
}
