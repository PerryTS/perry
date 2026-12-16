//! ImageGallery: a `GtkScrolledWindow` holding a horizontal `GtkBox` of fixed-size `GtkPicture`s.
//! Page snap is only approximated by `set_index` (`hadjustment.set_value(index * page_width)`);
//! a free swipe scrolls without snapping.

use gtk4::prelude::*;
use perry_ui::callback::Callback;
use std::cell::RefCell;
use std::collections::HashMap;

use perry_ffi::copy_string_from_raw as str_from_header;

const PAGE_PX: i32 = 320;

struct GalleryState {
    scrolled: gtk4::ScrolledWindow,
    inner: gtk4::Box,
    pages: Vec<gtk4::Picture>,
    on_index_change: Callback,
    current_index: i64,
}

thread_local! {
    static STATES: RefCell<HashMap<i64, GalleryState>> = RefCell::new(HashMap::new());
}

pub fn create(on_index_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let scrolled = gtk4::ScrolledWindow::new();
    scrolled.set_hscrollbar_policy(gtk4::PolicyType::Automatic);
    scrolled.set_vscrollbar_policy(gtk4::PolicyType::Never);
    scrolled.set_size_request(PAGE_PX, PAGE_PX);

    let inner = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    scrolled.set_child(Some(&inner));

    let handle = super::register_widget(scrolled.clone().upcast());

    {
        let h_handle = handle;
        let hadj = scrolled.hadjustment();
        hadj.connect_value_changed(move |adj| {
            let value = adj.value();
            let changed = STATES.with_borrow_mut(|states| {
                let state = states.get_mut(&h_handle)?;
                let index = ((value + PAGE_PX as f64 / 2.0) / PAGE_PX as f64).floor() as i64;
                let index = index.min(state.pages.len() as i64 - 1).max(0);
                (index != state.current_index).then(|| {
                    state.current_index = index;
                    (state.on_index_change.clone(), index)
                })
            });
            // It can add an image, which borrows the states.
            if let Some((on_index_change, index)) = changed {
                on_index_change.call(|| index as f64);
            }
        });
    }

    STATES.with(|s| {
        s.borrow_mut().insert(
            handle,
            GalleryState {
                scrolled,
                inner,
                pages: Vec::new(),
                on_index_change: Callback::new(on_index_change),
                current_index: 0,
            },
        );
    });
    handle
}

pub fn add_image(handle: i64, url_ptr: *const u8, alt_ptr: *const u8) {
    let url = unsafe { str_from_header(url_ptr) };
    let alt = unsafe { str_from_header(alt_ptr) };
    STATES.with(|s| {
        let mut states = s.borrow_mut();
        let Some(state) = states.get_mut(&handle) else {
            return;
        };

        let pic = gtk4::Picture::new();
        pic.set_size_request(PAGE_PX, PAGE_PX);
        pic.set_can_shrink(true);
        // keep-aspect-ratio + can_shrink already behaves as ContentFit::Contain.

        if !alt.is_empty() {
            pic.set_tooltip_text(Some(&alt));
        }

        if !url.is_empty() {
            if url.starts_with("http://") || url.starts_with("https://") {
                // Remote URLs are not loaded on GTK4 (that would need libsoup3).
            } else {
                let path = std::path::Path::new(&url);
                if path.exists() {
                    pic.set_filename(Some(url));
                }
            }
        }

        state.inner.append(&pic);
        state.pages.push(pic);
    });
}

pub fn set_index(handle: i64, index: i64) {
    STATES.with(|s| {
        let mut states = s.borrow_mut();
        let Some(state) = states.get_mut(&handle) else {
            return;
        };
        if (index as usize) >= state.pages.len() {
            return;
        }
        state.current_index = index;
        let target = (index as f64) * (PAGE_PX as f64);
        state.scrolled.hadjustment().set_value(target);
    });
}
