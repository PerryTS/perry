use std::sync::Once;

use perry_ffi::{gc_register_mutable_root_scanner_named, GcRootVisitor};

static GC_REGISTERED: Once = Once::new();

pub(crate) fn ensure_registered() {
    perry_ui::ensure_gc_scanner_registered();
    GC_REGISTERED.call_once(|| {
        gc_register_mutable_root_scanner_named("perry-ui-tvos", scan_roots);
    });
}

fn scan_roots(visitor: &mut GcRootVisitor<'_>) {
    crate::app::scan_app_gc_roots(visitor);
    crate::audio_playback::scan_audio_playback_gc_roots(visitor);
    crate::background::scan_background_gc_roots(visitor);
    crate::location::scan_location_gc_roots(visitor);
    crate::media_playback::scan_media_playback_gc_roots(visitor);
    crate::menu::scan_menu_gc_roots(visitor);
    crate::pointer::scan_pointer_gc_roots(visitor);
    crate::widgets::bottom_nav::scan_bottom_nav_gc_roots(visitor);
    crate::widgets::button::scan_button_gc_roots(visitor);
    crate::widgets::lazyvstack::scan_lazyvstack_gc_roots(visitor);
    crate::widgets::scan_widgets_gc_roots(visitor);
    crate::widgets::scrollview::scan_scrollview_gc_roots(visitor);
    crate::widgets::securefield::scan_securefield_gc_roots(visitor);
    crate::widgets::slider::scan_slider_gc_roots(visitor);
    crate::widgets::tabbar::scan_tabbar_gc_roots(visitor);
    crate::widgets::textarea::scan_textarea_gc_roots(visitor);
    crate::widgets::textfield::scan_textfield_gc_roots(visitor);
    crate::widgets::toggle::scan_toggle_gc_roots(visitor);
}
