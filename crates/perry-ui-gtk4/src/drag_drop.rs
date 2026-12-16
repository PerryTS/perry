//! Drag and drop on GTK4, with a `GtkDropTarget` and a `GtkDragSource` for each widget.
//!
//! A dropped string that is a `file://` or an `http(s)://` address counts as a file or a URL, as
//! on the systems that give each its own type.

use gtk4::gdk;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{DragSource, DropTarget};
use perry_ui::drag_drop::{self, Dropped, Offer};

// --- drop destination --------------------------------------------------------

/// Classify a dropped plain string. GTK delivers `file://` and `http(s)://`
/// drags either as typed `GFile` / `GdkFileList` values or, from some sources,
/// as a bare uri string — mirror the AppKit typed-rep split so the JS object
/// shape is identical across platforms.
enum DroppedText {
    Files(Vec<String>),
    Urls(Vec<String>),
    Text(String),
}

fn classify_text(s: &str) -> DroppedText {
    // A uri-list (text/uri-list) drop arrives newline-separated.
    let lines: Vec<&str> = s
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    if !lines.is_empty() && lines.iter().all(|l| l.starts_with("file://")) {
        let files = lines
            .iter()
            .filter_map(|l| gio::File::for_uri(l).path())
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        return DroppedText::Files(files);
    }
    if !lines.is_empty()
        && lines
            .iter()
            .all(|l| l.starts_with("http://") || l.starts_with("https://"))
    {
        return DroppedText::Urls(lines.iter().map(|l| l.to_string()).collect());
    }
    DroppedText::Text(s.to_string())
}

/// Build a `{ text?, files?, urls? }` object from a dropped `GValue` and invoke
/// the registered drop callback. Runs on the GTK main loop inside the `"drop"`
/// signal handler.
fn deliver_drop(handle: i64, value: &glib::Value) {
    let mut dropped = Dropped::default();

    // `GdkFileList` (multi-file drag) — preferred file representation.
    if let Ok(file_list) = value.get::<gdk::FileList>() {
        for file in file_list.files() {
            if let Some(path) = file.path() {
                dropped.files.push(path.to_string_lossy().into_owned());
            } else {
                // A non-local file (e.g. a remote `GFile`) has no local path;
                // surface its uri instead.
                dropped.urls.push(file.uri().to_string());
            }
        }
    } else if let Ok(file) = value.get::<gio::File>() {
        // Single `GFile`.
        if let Some(path) = file.path() {
            dropped.files.push(path.to_string_lossy().into_owned());
        } else {
            dropped.urls.push(file.uri().to_string());
        }
    } else if let Ok(s) = value.get::<String>() {
        // Plain string — split into text / files / urls by content.
        match classify_text(&s) {
            DroppedText::Files(f) => dropped.files.extend(f),
            DroppedText::Urls(u) => dropped.urls.extend(u),
            DroppedText::Text(t) => dropped.text = Some(t),
        }
    }

    drag_drop::deliver(handle, &dropped);
}

// --- drag source -------------------------------------------------------------

/// Build a `GdkContentProvider` from whichever providers are registered for
/// `handle`, calling each provider closure at drag-start time. Returns `None`
/// when nothing was produced (the drag is then cancelled by GTK).
fn build_content_provider(handle: i64) -> Option<gdk::ContentProvider> {
    let dragged = drag_drop::dragged(handle)?;
    let file = dragged.file.map(gio::File::for_path);
    // GTK has no type for a web address, and a text goes to browsers and editors.
    let values = [
        dragged.text.map(|text| text.to_value()),
        file.map(|file| file.to_value()),
        dragged.url.map(|url| url.to_value()),
    ];
    let providers: Vec<_> = values
        .iter()
        .flatten()
        .map(gdk::ContentProvider::for_value)
        .collect();
    Some(gdk::ContentProvider::new_union(&providers))
}

// --- registration ------------------------------------------------------------

perry_ui::export_drag_drop!(crate::drag_drop);

pub fn on_drop(widget: i64, callback: f64) {
    let Some(view) = crate::widgets::get_widget(widget) else {
        return;
    };
    if !drag_drop::accept(widget, callback) {
        return;
    }
    let target = DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY);
    target.set_types(&[
        gdk::FileList::static_type(),
        gio::File::static_type(),
        String::static_type(),
    ]);
    target.connect_drop(move |_, value, _, _| {
        deliver_drop(widget, value);
        true
    });
    view.add_controller(target);
}

pub fn offer(widget: i64, offer: Offer, provider: f64) {
    let Some(view) = crate::widgets::get_widget(widget) else {
        return;
    };
    if drag_drop::offer(widget, offer, provider) {
        let source = DragSource::new();
        source.set_actions(gdk::DragAction::COPY);
        source.connect_prepare(move |_, _, _| build_content_provider(widget));
        view.add_controller(source);
    }
}
