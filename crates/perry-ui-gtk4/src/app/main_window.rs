//! The options of the main window. Its GTK window exists from `app_run` on, so most of them wait
//! there.

use super::{AppEntry, APPS, APP_WINDOW};
use gtk4::prelude::*;
use perry_ui::frame::WindowState;
use perry_ui::main_window::{ActivationPolicy, WindowLevel};

fn change(app: i64, change: impl FnOnce(&mut AppEntry)) {
    APPS.with_borrow_mut(|apps| apps.get_mut(app).map(change));
}

/// Set the root widget (body) of the app.
pub fn app_set_body(app: i64, root: i64) {
    change(app, |entry| entry.root_handle = Some(root));
}

pub fn set_min_size(app: i64, width: f64, height: f64) {
    change(app, |entry| entry.min_size = Some((width, height)));
}

pub fn set_max_size(app: i64, width: f64, height: f64) {
    change(app, |entry| entry.max_size = Some((width, height)));
}

pub fn app_set_size(app: i64, width: f64, height: f64) {
    if let Some(window) = APP_WINDOW.with_borrow(|window| window.clone()) {
        window.set_default_size(width as i32, height as i32);
        // So that the window manager processes the change.
        window.queue_resize();
    }
    change(app, |entry| (entry.width, entry.height) = (width, height));
}

pub fn app_set_frameless(app: i64) {
    change(app, |entry| entry.frameless = true);
}

pub fn app_set_level(app: i64, level: WindowLevel) {
    change(app, |entry| entry.level = level);
}

pub fn app_set_transparent(app: i64) {
    change(app, |entry| entry.transparent = true);
}

/// GTK has no materials: any of them makes the window translucent.
pub fn app_set_vibrancy(app: i64, _material: &str) {
    change(app, |entry| entry.translucent = true);
}

pub fn apply_activation_policy(policy: ActivationPolicy) {
    if let Some(window) = APP_WINDOW.with_borrow(|window| window.clone()) {
        apply_policy(&window, policy);
    }
}

/// GTK4 has no hint to leave the taskbar, but some compositors take a window that cannot be
/// closed for a utility one.
pub(super) fn apply_policy(window: &impl IsA<gtk4::Window>, policy: ActivationPolicy) {
    window.set_deletable(!policy.hides_main_window());
}

pub fn set_window_state(app: i64, state: WindowState) {
    change(app, |entry| entry.window_state = state);
}

pub fn set_frame_autosave_name(app: i64, name: Option<String>) {
    change(app, |entry| entry.frame_autosave_name = name);
}
