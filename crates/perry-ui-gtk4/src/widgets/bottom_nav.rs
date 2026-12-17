//! `BottomNavigation` on GTK4: a row of flat buttons, each one an icon over its label.

use gtk4::pango;
use gtk4::prelude::*;
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::bottom_nav::{Bars, Tab};
use perry_ui::color::Color;

#[derive(Clone)]
struct Item {
    button: gtk4::Button,
    label: gtk4::Label,
    badge: gtk4::Label,
}

thread_local! {
    static BARS: Bars<Item> = const { Bars::new() };
}

perry_ui::bottom_nav!(BARS);

pub fn create(on_select: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    bar.add_css_class("toolbar");
    bar.set_homogeneous(true);
    let handle = super::register_widget(bar.upcast());
    BARS.with(|bars| bars.insert(handle, on_select));
    handle
}

pub fn add_item(handle: i64, icon: *const u8, label: *const u8) {
    let (icon, label) = unsafe { (str_from_header(icon), str_from_header(label)) };
    let Some(bar) = super::get_widget(handle).and_downcast::<gtk4::Box>() else {
        return;
    };
    BARS.with(|bars| {
        bars.add(handle, |index| {
            let item = Item::new(&icon, &label);
            item.button.connect_clicked(move |_| {
                BARS.with(|bars| bars.tapped(handle, index));
            });
            bar.append(&item.button);
            Some(item)
        })
    });
}

impl Item {
    fn new(icon: &str, label: &str) -> Self {
        let badge = gtk4::Label::new(None);
        // Adwaita makes it red.
        badge.add_css_class("error");
        badge.add_css_class("caption-heading");
        badge.set_visible(false);

        let image = gtk4::Image::new();
        if !icon.is_empty() {
            image.set_icon_name(Some(icon));
        }
        image.set_pixel_size(24);

        let label = gtk4::Label::new(Some(label));
        label.add_css_class("caption");

        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        content.set_halign(gtk4::Align::Center);
        content.append(&badge);
        content.append(&image);
        content.append(&label);

        let button = gtk4::Button::new();
        button.set_child(Some(&content));
        button.set_has_frame(false);
        Self {
            button,
            label,
            badge,
        }
    }
}

impl Tab for Item {
    fn style(&self, selected: bool, tint: Option<Color>) {
        let attributes = tint.map(|tint| {
            let attributes = pango::AttrList::new();
            attributes.insert(super::text::foreground(tint));
            attributes
        });
        self.label.set_attributes(attributes.as_ref());
        set_class(&self.button, "suggested-action", selected);
        set_class(&self.label, "accent", selected && tint.is_none());
    }

    fn set_badge(&self, text: &str) {
        self.badge.set_text(text);
        self.badge.set_visible(!text.is_empty());
    }
}

fn set_class(widget: &impl IsA<gtk4::Widget>, class: &str, on: bool) {
    if on {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}
