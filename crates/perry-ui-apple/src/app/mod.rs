//! The app's root view, the window that shows it and the pump that runs
//! JavaScript while UIKit owns the run loop.
//!
//! The application and scene delegates stay in the backends, because the events
//! they receive differ between systems.

mod keyboard_avoidance;
mod pump;
#[cfg(target_os = "ios")]
mod root_health;
pub mod runtime_hooks;
#[cfg(not(target_os = "visionos"))]
mod scene;
#[cfg(not(target_os = "visionos"))]
mod test_exit;
mod view_controller;

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2_ui_kit::UIView;

pub use pump::set_timer;
#[cfg(not(target_os = "visionos"))]
pub use scene::{
    connect_scene, register_scene_delegate, run_application, window, SceneWillConnect,
};
pub use view_controller::{add_method, register_view_controller};

thread_local! {
    static TITLE: RefCell<String> = const { RefCell::new(String::new()) };
    static ROOT_WIDGET: Cell<Option<i64>> = const { Cell::new(None) };
}

pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    pump::scan_gc_roots(visitor);
}

/// Create the app and return its handle. UIKit sizes the window, so only the
/// title is kept.
pub fn app_create(title_ptr: *const u8, _width: f64, _height: f64) -> i64 {
    perry_ui::ensure_gc_scanner_registered();
    crate::ensure_gc_scanner_registered();
    let title = unsafe { perry_ffi::copy_string_from_raw(title_ptr) }.to_string();
    TITLE.with(|t| *t.borrow_mut() = title);
    1
}

/// The title given to `App`, or an empty string.
pub fn title() -> String {
    TITLE.with(|t| t.borrow().clone())
}

/// Set the root widget (body) of the app.
pub fn app_set_body(_app_handle: i64, root_handle: i64) {
    ROOT_WIDGET.set(Some(root_handle));
}

/// The view of the root widget.
pub fn root_view() -> Option<Retained<UIView>> {
    crate::uikit::get_widget(ROOT_WIDGET.get()?)
}

/// Start the pump for a root view that another host shows. Later calls only
/// change the view the on-screen keyboard moves.
#[cfg(target_os = "visionos")]
pub fn start_hosted(view: Retained<UIView>) {
    thread_local! {
        static STARTED: Cell<bool> = const { Cell::new(false) };
    }
    keyboard_avoidance::set_view(view);
    if !STARTED.replace(true) {
        keyboard_avoidance::register_observers();
        pump::start();
    }
}
