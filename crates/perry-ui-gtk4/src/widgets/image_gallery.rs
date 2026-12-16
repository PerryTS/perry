//! ImageGallery: a `GtkScrolledWindow` holding a horizontal `GtkBox` of fixed-size `GtkPicture`s.
//! Page snap is only approximated by `set_index` (`hadjustment.set_value(index * page_width)`);
//! a free swipe scrolls without snapping.

use gtk4::prelude::*;
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::gallery;

const PAGE_PX: i32 = 320;

pub fn create(on_index_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let scrolled = gtk4::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk4::PolicyType::Automatic);
    scrolled.set_vscrollbar_policy(gtk4::PolicyType::Never);
    scrolled.set_size_request(PAGE_PX, PAGE_PX);
    let pages = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    scrolled.set_child(Some(&pages));

    let position = scrolled.hadjustment();
    let handle = super::register_widget(scrolled.upcast());
    gallery::open(handle, on_index_change);
    position.connect_value_changed(move |position| {
        gallery::turn(
            handle,
            (position.value() / f64::from(PAGE_PX)).round() as i64,
            || (),
        );
    });
    handle
}

fn scrolled_window(handle: i64) -> Option<gtk4::ScrolledWindow> {
    super::get_widget(handle)?.downcast().ok()
}

/// The box that holds the pages, inside the viewport that GTK adds around it.
fn pages(handle: i64) -> Option<gtk4::Box> {
    let viewport = scrolled_window(handle)?.child()?;
    viewport.first_child()?.downcast().ok()
}

pub fn add_image(handle: i64, url_ptr: *const u8, alt_ptr: *const u8) {
    let url = unsafe { str_from_header(url_ptr) };
    let alt = unsafe { str_from_header(alt_ptr) };
    let Some(pages) = pages(handle) else {
        return;
    };
    if gallery::add(handle).is_none() {
        return;
    }
    let picture = gtk4::Picture::new();
    picture.set_size_request(PAGE_PX, PAGE_PX);
    // It keeps the aspect ratio, so this is ContentFit::Contain.
    picture.set_can_shrink(true);
    if !alt.is_empty() {
        picture.set_tooltip_text(Some(&alt));
    }
    // Remote URLs are not loaded on GTK4 (that would need libsoup3).
    let path = perry_ui::assets::resolve(&url);
    if std::path::Path::new(&path).exists() {
        picture.set_filename(Some(path));
    }
    pages.append(&picture);
}

pub fn set_index(handle: i64, index: i64) {
    let Some(scrolled) = scrolled_window(handle) else {
        return;
    };
    gallery::turn(handle, index, || {
        let position = index as f64 * f64::from(PAGE_PX);
        scrolled.hadjustment().set_value(position);
    });
}
