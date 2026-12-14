//! `perry/ui` events, keyboard and clipboard over DOM primitives.
use super::with_text;
use crate::web_state::{self, Control};
use crate::{closure, gc, string, value, StringHeader};
use std::cell::RefCell;
use std::collections::BTreeMap;

#[cfg(test)]
use self::sink::*;

// Each `(ptr, len)` is a UTF-8 slice. Node 0 is the document.
#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn perry_dom_on(node: i32, event: i32, listener: i32);
    /// `modifiers` are Perry's bits; 1 is Cmd on Apple platforms and Ctrl elsewhere.
    /// A menu item's `node` silences the listener once cleared; 0 is none.
    fn perry_dom_on_shortcut(
        key: *const u8,
        key_len: usize,
        modifiers: i32,
        listener: i32,
        node: i32,
    );
    fn perry_dom_on_keys(listener: i32);
    /// 0 blurs the node, or whatever has focus when the node is 0.
    fn perry_dom_focus(node: i32, focus: i32);
    fn perry_dom_clipboard_write(text: *const u8, text_len: usize);
    /// Suspends until the clipboard answers, then lends the text through
    /// `perry_web_input_reserve` and returns its length, or -1 without one.
    fn perry_dom_clipboard_read() -> i32;
}

/// `perry_dom_on`'s events.
#[derive(Clone, Copy)]
pub(super) enum On {
    DoubleClick = 0,
    /// The payload is 1 on enter and 0 on leave.
    Hover = 1,
    /// Enter pressed in a field.
    Submit = 2,
    Focus = 3,
    /// A click, plus what makes a plain element a keyboard-operable button.
    Activate = 4,
    /// A press or focus outside a node that had them.
    FocusLost = 5,
    /// The page, node 0, became visible.
    Active = 6,
    /// The page, node 0, is going away.
    Terminate = 7,
}

#[derive(Default)]
struct Keyboard {
    /// The listener of the raw key events, once anything asked for them.
    listener: i32,
    /// Callback listener IDs by widget; widget 0 holds the app's.
    down: BTreeMap<i64, i32>,
    up: BTreeMap<i64, i32>,
    focused: i64,
    /// One bit per `Key` value, which `key_code` keeps below 128.
    held: u128,
    modifiers: i64,
}

crate::perry_thread_local! {
    static KEYBOARD: RefCell<Keyboard> = RefCell::default();
}

fn keyboard<T>(f: impl FnOnce(&mut Keyboard) -> T) -> T {
    KEYBOARD.with(|k| f(&mut k.borrow_mut()))
}

pub(super) fn on(widget: i64, event: On, callback: f64) {
    // A hover callback takes the boolean that a toggle's does.
    let control = match event {
        On::Hover => Control::Toggle,
        _ => Control::Button,
    };
    let listener = web_state::retain(callback, control);
    if listener != 0 && widget != 0 {
        unsafe { perry_dom_on(widget as i32, event as i32, listener) }
    }
}

/// An event of the page itself.
pub(super) fn on_app(event: On, callback: f64) {
    let listener = web_state::retain(callback, Control::Button);
    if listener != 0 {
        unsafe { perry_dom_on(0, event as i32, listener) }
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_on_click(widget: i64, callback: f64) {
    on(widget, On::Activate, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_on_hover(widget: i64, callback: f64) {
    on(widget, On::Hover, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_on_double_click(widget: i64, callback: f64) {
    on(widget, On::DoubleClick, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_set_on_submit(widget: i64, callback: f64) {
    on(widget, On::Submit, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_set_on_focus(widget: i64, callback: f64) {
    on(widget, On::Focus, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_focus(widget: i64) {
    focus(widget);
}

pub(super) fn focus(widget: i64) {
    unsafe { perry_dom_focus(widget as i32, 1) }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_textfield_blur_all() {
    unsafe { perry_dom_focus(0, 0) }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_add_keyboard_shortcut(key: i64, modifiers: f64, callback: f64) {
    let scope = gc::RuntimeHandleScope::new();
    let key = scope.root_string_ptr(key as *const StringHeader);
    with_text(&key, |key| shortcut(key, modifiers as i32, callback, 0));
}

/// `key` must not point into the guest heap across a collection.
pub(super) fn shortcut(key: &[u8], modifiers: i32, callback: f64, node: i64) {
    let listener = web_state::retain(callback, Control::Button);
    if listener != 0 {
        let node = node as i32;
        unsafe { perry_dom_on_shortcut(key.as_ptr(), key.len(), modifiers, listener, node) }
    }
}

/// A page cannot hear keys while another application has the keyboard.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_register_global_hotkey(_key: i64, _modifiers: f64, _callback: f64) {}

fn listen_keys() {
    if keyboard(|k| k.listener) != 0 {
        return;
    }
    let listener = web_state::listener(Control::Keys);
    keyboard(|k| k.listener = listener);
    unsafe { perry_dom_on_keys(listener) }
}

fn set_key_callback(widget: i64, down: bool, callback: f64) {
    let listener = web_state::retain(callback, Control::Button);
    if listener != 0 {
        keyboard(|k| {
            let callbacks = if down { &mut k.down } else { &mut k.up };
            callbacks.insert(widget, listener)
        });
        listen_keys();
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_on_key_down(widget: i64, callback: f64) {
    set_key_callback(widget, true, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_on_key_up(widget: i64, callback: f64) {
    set_key_callback(widget, false, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_app_set_on_key_down(callback: f64) {
    set_key_callback(0, true, callback);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_app_set_on_key_up(callback: f64) {
    set_key_callback(0, false, callback);
}

/// Keyboard focus is logical, as natively: it routes key events only.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_focus_widget(widget: i64) {
    keyboard(|k| k.focused = widget);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_blur_widget(widget: i64) {
    keyboard(|k| {
        if k.focused == widget {
            k.focused = 0;
        }
    });
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_is_key_down(key: f64) -> i64 {
    listen_keys();
    let held = keyboard(|k| k.held);
    i64::from((1.0..128.0).contains(&key) && held & (1 << key as u32) != 0)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_current_modifiers() -> i64 {
    listen_keys();
    keyboard(|k| k.modifiers)
}

/// The `Key` value of a `KeyboardEvent.code`, as in `perry-ui::keys`; 0 is unknown.
fn key_code(code: &str) -> u32 {
    let number = |prefix: &str| code.strip_prefix(prefix)?.parse::<u32>().ok();
    if let Some(&[letter @ b'A'..=b'Z']) = code.strip_prefix("Key").map(str::as_bytes) {
        return u32::from(letter - b'A') + 1;
    }
    if let Some(digit @ 0..=9) = number("Digit") {
        return 27 + digit;
    }
    if let Some(digit @ 0..=9) = number("Numpad") {
        return 83 + digit;
    }
    match number("F") {
        Some(n @ 1..=12) => return 36 + n,
        Some(n @ 13..=20) => return 62 + n,
        _ => {}
    }
    const NAMED: [(&str, u32); 34] = [
        ("ArrowUp", 49),
        ("ArrowDown", 50),
        ("ArrowLeft", 51),
        ("ArrowRight", 52),
        ("Space", 53),
        ("Enter", 54),
        ("NumpadEnter", 54),
        ("Tab", 55),
        ("Escape", 56),
        ("Backspace", 57),
        ("Delete", 58),
        ("Home", 59),
        ("End", 60),
        ("PageUp", 61),
        ("PageDown", 62),
        ("Insert", 63),
        ("Minus", 64),
        ("Equal", 65),
        ("BracketLeft", 66),
        ("BracketRight", 67),
        ("Backslash", 68),
        ("Semicolon", 69),
        ("Quote", 70),
        ("Comma", 71),
        ("Period", 72),
        ("Slash", 73),
        ("Backquote", 74),
        ("NumpadDecimal", 93),
        ("NumpadAdd", 95),
        ("NumpadSubtract", 96),
        ("NumpadMultiply", 97),
        ("NumpadDivide", 98),
        ("NumpadEqual", 99),
        ("NumpadClear", 100),
    ];
    NAMED
        .iter()
        .find(|(name, _)| *name == code)
        .map_or(0, |&(_, key)| key)
}

/// One raw key event: `down|up`, the DOM code, the modifier bits and the repeat
/// flag, separated by spaces.
pub(crate) fn on_key(event: &str) {
    let mut fields = event.split(' ');
    let (Some(phase), Some(code), Some(modifiers), Some(repeat)) =
        (fields.next(), fields.next(), fields.next(), fields.next())
    else {
        return;
    };
    let down = phase == "down";
    let modifiers = modifiers.parse().unwrap_or(0);
    let key = key_code(code);
    let listener = keyboard(|k| {
        k.modifiers = modifiers;
        if key == 0 {
            return None;
        }
        if down {
            k.held |= 1 << key;
        } else {
            k.held &= !(1 << key);
        }
        let callbacks = if down { &k.down } else { &k.up };
        callbacks
            .get(&k.focused)
            .or_else(|| callbacks.get(&0))
            .copied()
    });
    let Some(callback) = listener.and_then(web_state::callback) else {
        return;
    };
    let scope = gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let ptr =
        value::js_nanbox_get_pointer(callback.get_nanbox_f64()) as *const closure::ClosureHeader;
    let this = closure::plain_call_receiver();
    let (key, modifiers) = (f64::from(key), modifiers as f64);
    if down {
        let repeat = f64::from(repeat == "1");
        closure::js_closure_call3(ptr, this, key, modifiers, repeat);
    } else {
        closure::js_closure_call2(ptr, this, key, modifiers);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_clipboard_write(text: i64) {
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(text as *const StringHeader);
    with_text(&text, |text| unsafe {
        perry_dom_clipboard_write(text.as_ptr(), text.len())
    });
}

/// `undefined` without clipboard text, as natively.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_clipboard_read() -> f64 {
    let undefined = f64::from_bits(value::TAG_UNDEFINED);
    if unsafe { perry_dom_clipboard_read() } < 0 {
        return undefined;
    }
    let text = web_state::take_input();
    value::js_nanbox_string(string::js_string_from_builder_bytes(&text) as i64)
}

#[cfg(test)]
mod sink {
    pub(super) unsafe fn perry_dom_on(_: i32, _: i32, _: i32) {}
    pub(super) unsafe fn perry_dom_on_shortcut(_: *const u8, _: usize, _: i32, _: i32, _: i32) {}
    pub(super) unsafe fn perry_dom_on_keys(_: i32) {}
    pub(super) unsafe fn perry_dom_focus(_: i32, _: i32) {}
    pub(super) unsafe fn perry_dom_clipboard_write(_: *const u8, _: usize) {}
    pub(super) unsafe fn perry_dom_clipboard_read() -> i32 {
        -1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dom_codes_map_to_the_key_enum() {
        for (code, key) in [
            ("KeyA", 1),
            ("KeyZ", 26),
            ("Digit0", 27),
            ("F1", 37),
            ("F13", 75),
            ("Numpad9", 92),
            ("NumpadEnter", 54),
            ("Backquote", 74),
            ("ShiftLeft", 0),
            ("F21", 0),
        ] {
            assert_eq!(key_code(code), key, "{code}");
        }
    }

    #[test]
    fn key_events_track_the_held_keys_and_modifiers() {
        on_key("down KeyA 2 0");
        assert_eq!(perry_ui_is_key_down(1.0), 1);
        assert_eq!(perry_ui_current_modifiers(), 2);
        on_key("up KeyA 0 0");
        assert_eq!(perry_ui_is_key_down(1.0), 0);
        assert_eq!(perry_ui_current_modifiers(), 0);
    }
}
