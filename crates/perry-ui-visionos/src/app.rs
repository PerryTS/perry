//! visionOS apps run inside a SwiftUI host, which embeds the root view.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;
use objc2_ui_kit::UIView;

use perry_ui_apple::app;
pub use perry_ui_apple::app::{app_create, app_set_body, set_timer};

unsafe extern "C" {
    fn js_set_event_loop_host_driven(v: i32);
}

/// What the host shows when the program set no body: the app's title.
fn make_fallback_root_view() -> Retained<UIView> {
    let title = app::title();
    let title = if title.is_empty() {
        "Perry App"
    } else {
        &title
    };
    unsafe {
        let label_obj: Retained<AnyObject> = msg_send![AnyClass::get(c"UILabel").unwrap(), new];
        let label: Retained<UIView> = Retained::cast_unchecked(label_obj);
        let _: () = msg_send![&*label, setText: &*NSString::from_str(title)];
        label
    }
}

/// Called by the Swift host, which takes over the returned reference.
#[unsafe(no_mangle)]
pub extern "C" fn perry_visionos_root_view() -> i64 {
    let view = app::root_view().unwrap_or_else(make_fallback_root_view);
    app::start_hosted(view.clone());
    Retained::into_raw(view) as i64
}

/// Prepare the app and return: the Swift host owns the run loop and calls
/// [`perry_visionos_root_view`] for the widgets.
pub fn app_run(_app_handle: i64) {
    // Otherwise the generated entry waits for live timers and requests, and
    // `perry_main_init` never returns to the host.
    unsafe { js_set_event_loop_host_driven(1) };
    crate::crash_log::install_crash_hooks();
    app::runtime_hooks::register();
    app::register_view_controller();
    // `registerTask` calls must reach the scheduler before launch ends (#538).
    crate::background::flush_pending_registrations();
}
