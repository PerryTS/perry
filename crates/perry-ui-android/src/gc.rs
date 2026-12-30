use perry_ffi::{GcRootVisitor, gc_register_mutable_root_scanner_named};

pub(crate) fn ensure_registered() {
    perry_ui::ensure_gc_scanner_registered();
    gc_register_mutable_root_scanner_named("perry-ui-android", scan_roots);
}

fn scan_roots(visitor: &mut GcRootVisitor<'_>) {
    crate::app::scan_android_app_gc_roots(visitor);
    crate::callback::scan_android_callback_gc_roots(visitor);
    crate::media_playback::scan_gc_roots(visitor);
    crate::widgets::picker::scan_android_picker_gc_roots(visitor);
    crate::ws::scan_android_ws_gc_roots(visitor);
}
