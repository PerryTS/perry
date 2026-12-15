use std::sync::Once;

use perry_ffi::{gc_register_mutable_root_scanner_named, GcRootVisitor};

static GC_REGISTERED: Once = Once::new();

pub(crate) fn ensure_registered() {
    perry_ui::ensure_gc_scanner_registered();
    perry_ui_apple::ensure_gc_scanner_registered();
    GC_REGISTERED.call_once(|| {
        gc_register_mutable_root_scanner_named("perry-ui-ios", scan_roots);
    });
}

fn scan_roots(visitor: &mut GcRootVisitor<'_>) {
    crate::adaptive_layout::scan_adaptive_layout_gc_roots(visitor);
    crate::app::scan_app_gc_roots(visitor);
    crate::background::scan_background_gc_roots(visitor);
    crate::camera::scan_camera_gc_roots(visitor);
    crate::deeplinks::scan_deeplinks_gc_roots(visitor);
    crate::drag_drop::scan_drag_drop_gc_roots(visitor);
    crate::geolocation::scan_geolocation_gc_roots(visitor);
    crate::image_picker::scan_image_picker_gc_roots(visitor);
    crate::location::scan_location_gc_roots(visitor);
    crate::menu::scan_menu_gc_roots(visitor);
    crate::network::scan_network_gc_roots(visitor);
    crate::notifications::scan_notifications_gc_roots(visitor);
    crate::pointer::scan_pointer_gc_roots(visitor);
}
