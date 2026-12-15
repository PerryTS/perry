use std::sync::Once;

use perry_ffi::{gc_register_mutable_root_scanner_named, GcRootVisitor};

static GC_REGISTERED: Once = Once::new();

pub(crate) fn ensure_registered() {
    perry_ui::ensure_gc_scanner_registered();
    GC_REGISTERED.call_once(|| {
        gc_register_mutable_root_scanner_named("perry-ui-ios", scan_roots);
    });
}

fn scan_roots(visitor: &mut GcRootVisitor<'_>) {
    crate::adaptive_layout::scan_adaptive_layout_gc_roots(visitor);
    crate::app::scan_app_gc_roots(visitor);
    crate::audio_playback::scan_audio_playback_gc_roots(visitor);
    crate::background::scan_background_gc_roots(visitor);
    crate::camera::scan_camera_gc_roots(visitor);
    crate::deeplinks::scan_deeplinks_gc_roots(visitor);
    crate::drag_drop::scan_drag_drop_gc_roots(visitor);
    crate::geolocation::scan_geolocation_gc_roots(visitor);
    crate::image_picker::scan_image_picker_gc_roots(visitor);
    crate::location::scan_location_gc_roots(visitor);
    crate::media_playback::scan_media_playback_gc_roots(visitor);
    crate::menu::scan_menu_gc_roots(visitor);
    crate::network::scan_network_gc_roots(visitor);
    crate::notifications::scan_notifications_gc_roots(visitor);
    crate::pointer::scan_pointer_gc_roots(visitor);
    crate::widgets::bottom_nav::scan_bottom_nav_gc_roots(visitor);
    crate::widgets::button::scan_button_gc_roots(visitor);
    crate::widgets::calendar::scan_calendar_gc_roots(visitor);
    crate::widgets::combobox::scan_combobox_gc_roots(visitor);
    crate::widgets::date_picker::scan_date_picker_gc_roots(visitor);
    crate::widgets::image_gallery::scan_image_gallery_gc_roots(visitor);
    crate::widgets::lazyvstack::scan_lazyvstack_gc_roots(visitor);
    crate::widgets::scan_widgets_gc_roots(visitor);
    crate::widgets::picker::scan_picker_gc_roots(visitor);
    crate::widgets::rich_text::scan_rich_text_gc_roots(visitor);
    crate::widgets::scrollview::scan_scrollview_gc_roots(visitor);
    crate::widgets::securefield::scan_securefield_gc_roots(visitor);
    crate::widgets::slider::scan_slider_gc_roots(visitor);
    crate::widgets::tabbar::scan_tabbar_gc_roots(visitor);
    crate::widgets::textarea::scan_textarea_gc_roots(visitor);
    crate::widgets::textfield::scan_textfield_gc_roots(visitor);
    crate::widgets::toggle::scan_toggle_gc_roots(visitor);
    crate::widgets::tree_view::scan_tree_view_gc_roots(visitor);
    crate::widgets::webview::scan_webview_gc_roots(visitor);
    crate::widgets::wheel_picker::scan_wheel_picker_gc_roots(visitor);
}
