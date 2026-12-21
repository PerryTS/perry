//! A toast slides down over the top of the window.

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{Box as GtkBox, CssProvider, Label, Overlay, Revealer, RevealerTransitionType};
use perry_ui::toast::{self, DURATION, FADE};
use std::cell::RefCell;

thread_local! {
    /// Covers the window.
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

pub fn set_overlay(overlay: &Overlay) {
    OVERLAY.set(Some(overlay.clone()));
    toast::resume();
}

pub fn show(message: String) {
    glib::MainContext::default().invoke(move || toast::show(message, present));
}

fn present(message: &str) -> bool {
    let Some(overlay) = OVERLAY.with_borrow(Clone::clone) else {
        return false;
    };
    let label = Label::new(Some(message));
    label.set_margin_top(8);
    label.set_margin_bottom(8);
    label.set_margin_start(16);
    label.set_margin_end(16);
    label.set_wrap(true);
    label.set_max_width_chars(60);

    let toast_box = GtkBox::new(gtk4::Orientation::Horizontal, 0);
    toast_box.add_css_class("perry-toast");
    toast_box.append(&label);

    let css = CssProvider::new();
    css.load_from_data(
        ".perry-toast { \
            background-color: rgba(30,30,30,0.88); \
            color: #ffffff; \
            border-radius: 8px; \
        }",
    );
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &css,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let revealer = Revealer::new();
    revealer.set_transition_type(RevealerTransitionType::SlideDown);
    revealer.set_transition_duration(FADE.as_millis() as u32);
    revealer.set_child(Some(&toast_box));
    revealer.set_halign(gtk4::Align::Center);
    revealer.set_valign(gtk4::Align::Start);
    revealer.set_margin_top(8);
    revealer.set_can_target(false); // pass click/pointer events through

    overlay.add_overlay(&revealer);
    revealer.set_reveal_child(true);
    glib::timeout_add_local_once(DURATION - FADE, move || {
        revealer.set_reveal_child(false);
        glib::timeout_add_local_once(FADE, move || {
            overlay.remove_overlay(&revealer);
            toast::finished();
        });
    });
    true
}
