//! GTK4 Rich text editor — `GtkTextView` + `GtkTextBuffer` with
//! pre-registered bold / italic / underline tags applied to the
//! current selection (issue #478 / Linux parity work).
//!
//! `GtkTextBuffer` reads and writes no HTML, so only the text goes through it
//! (`perry_ui::rich_text`).

use gtk4::prelude::*;
use perry_ui::{js, rich_text};
use std::cell::RefCell;
use std::collections::HashMap;

use super::input::{quietly, OnChange};

struct RichTextEntry {
    text_view: gtk4::TextView,
    buffer: gtk4::TextBuffer,
    bold_tag: gtk4::TextTag,
    italic_tag: gtk4::TextTag,
    underline_tag: gtk4::TextTag,
}

thread_local! {
    static EDITORS: RefCell<HashMap<i64, RichTextEntry>> = RefCell::new(HashMap::new());
}

use perry_ffi::copy_string_from_raw as str_from_header;

pub fn create(width: f64, height: f64, on_change: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let buffer = gtk4::TextBuffer::new(None);
    let bold_tag = buffer
        .create_tag(Some("perry_bold"), &[("weight", &(700i32))])
        .expect("create bold tag");
    let italic_tag = buffer
        .create_tag(
            Some("perry_italic"),
            &[("style", &gtk4::pango::Style::Italic)],
        )
        .expect("create italic tag");
    let underline_tag = buffer
        .create_tag(
            Some("perry_underline"),
            &[("underline", &gtk4::pango::Underline::Single)],
        )
        .expect("create underline tag");

    let text_view = gtk4::TextView::with_buffer(&buffer);
    text_view.set_wrap_mode(gtk4::WrapMode::WordChar);
    text_view.set_editable(true);
    text_view.set_monospace(false);
    text_view.set_top_margin(8);
    text_view.set_bottom_margin(8);
    text_view.set_left_margin(8);
    text_view.set_right_margin(8);

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Automatic);
    scroll.set_min_content_width(width.max(40.0) as i32);
    scroll.set_min_content_height(height.max(40.0) as i32);
    scroll.set_child(Some(&text_view));

    let on_change = OnChange::new(on_change);
    buffer.connect_changed(move |buffer| on_change.call(|| js::string(&buffer_text(buffer))));

    let handle = super::register_widget(scroll.upcast());
    EDITORS.with(|m| {
        m.borrow_mut().insert(
            handle,
            RichTextEntry {
                text_view,
                buffer,
                bold_tag,
                italic_tag,
                underline_tag,
            },
        );
    });
    handle
}

pub fn set_string(handle: i64, text_ptr: *const u8) {
    let s = unsafe { str_from_header(text_ptr) };
    EDITORS.with(|m| {
        if let Some(entry) = m.borrow().get(&handle) {
            quietly(|| entry.buffer.set_text(&s));
        }
    });
}

fn buffer_text(buffer: &gtk4::TextBuffer) -> String {
    let (start, end) = buffer.bounds();
    buffer.text(&start, &end, false).to_string()
}

fn editor_text(handle: i64) -> String {
    EDITORS
        .with_borrow(|editors| Some(buffer_text(&editors.get(&handle)?.buffer)))
        .unwrap_or_default()
}

pub fn get_string(handle: i64) -> f64 {
    js::string(&editor_text(handle))
}

/// Returns 1, or 0 when there is no such editor.
pub fn set_html(handle: i64, html_ptr: *const u8) -> i64 {
    let text = rich_text::text_of(&unsafe { str_from_header(html_ptr) });
    EDITORS.with_borrow(|editors| {
        let editor = editors.get(&handle);
        editor.inspect(|editor| quietly(|| editor.buffer.set_text(&text)));
        i64::from(editor.is_some())
    })
}

pub fn get_html(handle: i64) -> f64 {
    js::string(&rich_text::html_of(&editor_text(handle)))
}

fn apply_or_remove_tag(handle: i64, tag_kind: TagKind) {
    EDITORS.with(|m| {
        let map = m.borrow();
        let Some(entry) = map.get(&handle) else {
            return;
        };
        let bounds = entry.buffer.selection_bounds();
        let (start, end) = match bounds {
            Some(b) => b,
            None => return, // no selection — nothing to format
        };
        let tag = match tag_kind {
            TagKind::Bold => &entry.bold_tag,
            TagKind::Italic => &entry.italic_tag,
            TagKind::Underline => &entry.underline_tag,
        };
        // Toggle: if start already has the tag, remove it; else apply.
        let probe = start.clone();
        let already_on = probe.has_tag(tag);
        if already_on {
            entry.buffer.remove_tag(tag, &start, &end);
        } else {
            entry.buffer.apply_tag(tag, &start, &end);
        }
        // Silence unused if the iter probe ever changes shape.
        let _ = probe;
    });
}

#[derive(Copy, Clone)]
enum TagKind {
    Bold,
    Italic,
    Underline,
}

pub fn toggle_bold(handle: i64) {
    apply_or_remove_tag(handle, TagKind::Bold);
}

pub fn toggle_italic(handle: i64) {
    apply_or_remove_tag(handle, TagKind::Italic);
}

pub fn toggle_underline(handle: i64) {
    apply_or_remove_tag(handle, TagKind::Underline);
}
