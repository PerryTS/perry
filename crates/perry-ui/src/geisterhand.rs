//! Lets Geisterhand, the server that drives a program in tests, find the widgets and act on them.
//! Without the `geisterhand` feature these functions do nothing, so a backend calls them always.

/// The numbers are those of `WIDGET_*` in the runtime's `geisterhand_registry`.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Widget {
    /// Also any other widget that has a click, hover or double click handler.
    Button = 0,
    TextField = 1,
    Slider = 2,
    Toggle = 3,
    Picker = 4,
    Menu = 5,
    ScrollView = 8,
}

/// The numbers are those of `CB_ON_*` in the runtime's `geisterhand_registry`.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Event {
    Click = 0,
    Change = 1,
    Submit = 2,
    Hover = 3,
    DoubleClick = 4,
}

/// What a backend tells about its widgets.
pub struct Reader {
    pub scroll_to: fn(handle: i64, x: f64, y: f64),
    /// The text of a field, the number of a slider or the state of a toggle. `None` for a widget
    /// that has no value.
    pub value: fn(handle: i64) -> Option<String>,
    pub frames: fn() -> Vec<Frame>,
}

/// Where a widget is.
pub struct Frame {
    pub handle: i64,
    pub visible: bool,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Let a request run `callback`. `label` is a string of the program, or null.
pub fn register(handle: i64, widget: Widget, event: Event, callback: f64, label: *const u8) {
    #[cfg(feature = "geisterhand")]
    unsafe {
        hooks::perry_geisterhand_register(handle, widget as u8, event as u8, callback, label);
    }
    #[cfg(not(feature = "geisterhand"))]
    let _ = (handle, widget, event, callback, label);
}

/// Let a request run the menu item `label` by name or by its `shortcut`.
pub fn register_menu_item(menu: i64, callback: f64, label: *const u8, shortcut: &str) {
    #[cfg(feature = "geisterhand")]
    unsafe {
        hooks::perry_geisterhand_register_with_shortcut(
            menu,
            Widget::Menu as u8,
            Event::Click as u8,
            callback,
            label,
            shortcut.as_ptr(),
            shortcut.len(),
        );
    }
    #[cfg(not(feature = "geisterhand"))]
    let _ = (menu, callback, label, shortcut);
}

/// Call it once before the program starts. Without a `reader`, requests for values, frames and
/// scrolling have no answer.
pub fn install(reader: Option<Reader>) {
    #[cfg(feature = "geisterhand")]
    hooks::install(reader);
    #[cfg(not(feature = "geisterhand"))]
    let _ = reader;
}

/// Run the requests that arrived. Call it on the UI thread at each tick.
pub fn pump() {
    #[cfg(feature = "geisterhand")]
    hooks::perry_geisterhand_pump();
}

#[cfg(feature = "geisterhand")]
mod hooks;

#[cfg(any(test, feature = "geisterhand"))]
fn json(frames: &[Frame]) -> String {
    let frame = |frame: &Frame| {
        let Frame {
            handle,
            visible,
            x,
            y,
            width,
            height,
        } = frame;
        format!(
            r#"{{"handle":{handle},"visible":{visible},"frame":{{"x":{x:.0},"y":{y:.0},"width":{width:.0},"height":{height:.0}}}}}"#
        )
    };
    format!(
        "[{}]",
        frames.iter().map(frame).collect::<Vec<_>>().join(",")
    )
}

/// `text` in memory that the reader releases with `free`. Never null for an empty text, because
/// null means that there is no value.
#[cfg(any(test, feature = "geisterhand"))]
fn malloc_text(text: &str, len: &mut usize) -> *mut u8 {
    unsafe {
        let copy = libc::malloc(text.len().max(1)).cast::<u8>();
        if !copy.is_null() {
            std::ptr::copy_nonoverlapping(text.as_ptr(), copy, text.len());
            *len = text.len();
        }
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_a_json_list() {
        let frame = |handle, visible| Frame {
            handle,
            visible,
            x: 1.0,
            y: 2.4,
            width: 30.0,
            height: 40.0,
        };
        assert_eq!(json(&[]), "[]");
        assert_eq!(
            json(&[frame(1, true), frame(2, false)]),
            r#"[{"handle":1,"visible":true,"frame":{"x":1,"y":2,"width":30,"height":40}},{"handle":2,"visible":false,"frame":{"x":1,"y":2,"width":30,"height":40}}]"#
        );
    }

    #[test]
    fn an_empty_text_is_not_null() {
        for text in ["", "señal"] {
            let mut len = usize::MAX;
            let copy = malloc_text(text, &mut len);
            assert!(!copy.is_null());
            let read = unsafe { std::slice::from_raw_parts(copy, len) };
            assert_eq!(read, text.as_bytes());
            unsafe { libc::free(copy.cast()) };
        }
    }
}
