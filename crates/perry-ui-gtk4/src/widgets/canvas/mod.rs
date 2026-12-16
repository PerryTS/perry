//! Canvas: a `DrawingArea` that replays its recording with cairo.

mod draw;
mod images;

pub use images::load as load_image;

use super::register_widget;
use gtk4::prelude::*;
use gtk4::DrawingArea;
use perry_ui::canvas::Recording;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    static RECORDINGS: RefCell<HashMap<i64, Rc<RefCell<Recording>>>> = RefCell::default();
}

/// Create a Canvas of a fixed size.
pub fn create(width: f64, height: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let area = DrawingArea::new();
    area.set_content_width(width as i32);
    area.set_content_height(height as i32);
    let recording = Rc::<RefCell<Recording>>::default();
    let drawn = recording.clone();
    area.set_draw_func(move |_, cr, w, h| {
        let mut recording = drawn.borrow_mut();
        draw::draw(
            cr,
            recording.next_frame((w as f64, h as f64)),
            (width, height),
        );
    });
    let handle = register_widget(area.upcast());
    RECORDINGS.with(|all| all.borrow_mut().insert(handle, recording));
    handle
}

/// Run `change` on the recording behind `handle`, and draw again when it asks for it.
pub fn update(handle: i64, change: impl FnOnce(&mut Recording) -> bool) {
    let recording = RECORDINGS.with(|all| all.borrow().get(&handle).cloned());
    if recording.is_some_and(|recording| change(&mut recording.borrow_mut())) {
        if let Some(widget) = super::get_widget(handle) {
            widget.queue_draw();
        }
    }
}

#[cfg(test)]
mod tests {
    use gtk4::prelude::*;

    const CHILD_ENV: &str = "PERRY_GTK4_CANVAS_FIRST_CALL_CHILD";

    /// A canvas can be a program's first GTK call, so `create` initializes GTK
    /// before constructing its `DrawingArea` (#7995). The body runs in a
    /// re-executed child so no other test has initialized GTK first. Without a
    /// display the child runs under `xvfb-run`; with neither, the test fails
    /// rather than passing without exercising GTK.
    #[test]
    fn create_as_first_gtk_call_returns_a_drawing_area() {
        if std::env::var_os(CHILD_ENV).is_some() {
            let handle = super::create(64.0, 32.0);
            let widget = super::super::get_widget(handle).expect("create returned no widget");
            assert!(widget.is::<gtk4::DrawingArea>());
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let has_display =
            std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
        let mut child = if has_display {
            std::process::Command::new(&exe)
        } else {
            let mut xvfb = std::process::Command::new("xvfb-run");
            xvfb.arg("-a").arg(&exe);
            xvfb
        };
        let status = child
            .args([
                "--exact",
                "widgets::canvas::tests::create_as_first_gtk_call_returns_a_drawing_area",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .status()
            .unwrap_or_else(|e| {
                panic!("this test needs a display: no DISPLAY or WAYLAND_DISPLAY, and xvfb-run failed to start ({e})")
            });
        assert!(
            status.success(),
            "canvas create as the first GTK call failed: {status}"
        );
    }
}
