//! Menus, toolbars, windows, sheets and alerts over DOM primitives.
use super::dom::element;
use super::events::{self, On};
use super::{Host, Web, copy};
use super::{Widget, register_widget};
use crate::ui_text_registry::decode_jsvalue_string;
use crate::web_state::{self, Control};
use crate::{array, gc, value};

#[cfg(test)]
use self::sink::*;

#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// Attaches a node to the page: above the app's root when `top`, else at the end.
    fn perry_dom_mount(node: i32, top: i32);
    /// A `<dialog>`: 0 closes it, 1 shows it modally, 2 closes and removes it.
    fn perry_dom_modal(node: i32, state: i32);
    /// Opens the `popover` on a click of `anchor` (0 below it, 2 beside it) or
    /// on its context menu (1, at the pointer).
    fn perry_dom_popup(anchor: i32, popover: i32, mode: i32);
}

fn mount(node: i64, top: bool) {
    unsafe { perry_dom_mount(node as i32, i32::from(top)) }
}

fn popup(anchor: i64, menu: i64, mode: i32) {
    unsafe { perry_dom_popup(anchor as i32, menu as i32, mode) }
}

const BAR: &[(&str, &str)] = &[
    ("display", "flex"),
    ("gap", "8px"),
    ("padding", "4px 8px"),
    ("background", "#f5f5f5"),
    ("border-bottom", "1px solid #ddd"),
];
const FLAT: &[(&str, &str)] = &[
    ("border", "none"),
    ("background", "transparent"),
    ("padding", "4px 8px"),
];
const ITEM: &[(&str, &str)] = &[
    ("display", "block"),
    ("width", "100%"),
    ("border", "none"),
    ("background", "transparent"),
    ("padding", "4px 16px"),
    ("text-align", "left"),
];

fn button(title: &[u8], style: &[(&str, &str)]) -> i64 {
    let button = element("button", style);
    Web::set_text(button, title);
    button
}

/// Runs `callback` on a click of `button`.
fn on_click(button: i64, callback: f64) {
    let listener = web_state::retain(callback, Control::Button);
    if listener != 0 {
        Web::add_listener(button, super::Event::Click, listener);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menu_create() -> i64 {
    let menu = element(
        "div",
        &[
            ("position", "fixed"),
            ("inset", "auto"),
            ("min-width", "160px"),
            ("padding", "4px"),
            ("background", "white"),
            ("border", "1px solid #ccc"),
            ("border-radius", "8px"),
            ("box-shadow", "0 4px 16px rgba(0,0,0,0.2)"),
        ],
    );
    Web::set_attribute(menu, "popover", b"auto");
    menu
}

fn menu_item(menu: i64, title: &[u8]) -> i64 {
    let item = button(title, ITEM);
    Web::set_attribute(item, "data-perry-item", b"");
    Web::append(menu, item);
    item
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menu_add_item(menu: i64, title: i64, callback: f64) {
    let title = copy(title);
    on_click(menu_item(menu, &title), callback);
}

/// The modifier bits and key of a shortcut string, parsed as on macOS: a key
/// without a modifier takes Cmd, and an upper-case one Shift as well.
fn parse_shortcut(shortcut: &str) -> (String, i32) {
    let (mut key, mut modifiers) = (String::new(), 0);
    for part in shortcut.split('+').map(str::trim) {
        match part.to_lowercase().as_str() {
            "cmd" | "command" => modifiers |= 1,
            "shift" => modifiers |= 2,
            "option" | "alt" => modifiers |= 4,
            "ctrl" | "control" => modifiers |= 8,
            _ => key = part.to_owned(),
        }
    }
    if modifiers == 0 && !key.is_empty() {
        modifiers = 1;
        if key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase() {
            modifiers |= 2;
            key.make_ascii_lowercase();
        }
    }
    (key, modifiers)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menu_add_item_with_shortcut(
    menu: i64,
    title: i64,
    shortcut: i64,
    callback: f64,
) {
    let (title, shortcut) = (copy(title), copy(shortcut));
    let item = menu_item(menu, &title);
    on_click(item, callback);
    let (key, modifiers) = parse_shortcut(&String::from_utf8_lossy(&shortcut));
    if !key.is_empty() {
        events::shortcut(key.as_bytes(), modifiers, callback, item);
    }
}

/// A page cannot send a platform selector, so the item is disabled.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menu_add_standard_action(
    menu: i64,
    _action: i64,
    title: i64,
    _shortcut: i64,
) {
    let title = copy(title);
    Web::set_attribute(menu_item(menu, &title), "disabled", b"");
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menu_add_separator(menu: i64) {
    Web::append(menu, element("hr", &[]));
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menu_add_submenu(menu: i64, title: i64, submenu: i64) {
    let mut title = copy(title);
    title.extend_from_slice(" \u{25b8}".as_bytes());
    let item = element("div", &[]);
    let open = button(&title, ITEM);
    Web::append(item, open);
    Web::append(item, submenu);
    Web::append(menu, item);
    popup(open, submenu, 2);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menu_clear(menu: i64) {
    Web::clear(menu);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menubar_create() -> i64 {
    element("div", BAR)
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menubar_add_menu(bar: i64, title: i64, menu: i64) {
    let title = copy(title);
    let open = button(&title, FLAT);
    Web::append(bar, open);
    Web::append(bar, menu);
    popup(open, menu, 0);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_menubar_attach(bar: i64) {
    mount(bar, true);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_widget_set_context_menu(widget: i64, menu: i64) {
    popup(widget, menu, 1);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_toolbar_create() -> i64 {
    let node = element("div", BAR);
    register_widget(
        node,
        Widget::Toolbar {
            parent: None,
            items: Default::default(),
        },
        0,
    );
    node
}

/// A toolbar has one item for each identifier: a later one with the same is ignored.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_toolbar_add_item(
    toolbar: i64,
    identifier: i64,
    label: i64,
    callback: f64,
) {
    let id = copy(identifier);
    if !web_state::with_widgets(|w| match w.nodes.get_mut(&toolbar) {
        Some(Widget::Toolbar { items, .. }) => items.insert(id),
        _ => false,
    }) {
        return;
    }
    let item = button(&copy(label), FLAT);
    on_click(item, callback);
    Web::append(toolbar, item);
}

fn window_body(window: i64) -> Option<i64> {
    web_state::with_widgets(|w| match w.nodes.get(&window)? {
        Widget::Window { body, .. } => Some(*body),
        _ => None,
    })
}

/// Into the window, or above the app's root when it is not one, in place of the toolbar there.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_toolbar_attach(toolbar: i64, window: i64) {
    let (of_window, earlier) = web_state::with_widgets(|w| {
        let (owner, slot) = match w.nodes.get_mut(&window) {
            Some(Widget::Window { toolbar, .. }) => (window, toolbar),
            _ => (0, &mut w.app_toolbar),
        };
        let old = std::mem::replace(slot, toolbar);
        // A toolbar can move to another window before its old window replaces it.
        let detach = old != toolbar
            && matches!(w.nodes.get(&old),
            Some(Widget::Toolbar { parent: Some(parent), .. }) if *parent == owner);
        if let Some(Widget::Toolbar { parent, .. }) = w.nodes.get_mut(&toolbar) {
            *parent = Some(owner);
        }
        (owner != 0, detach.then_some(old))
    });
    if let Some(earlier) = earlier {
        // An element outside the page.
        Web::append(element("div", &[]), earlier);
    }
    if of_window {
        Web::insert(window, toolbar, 1.0);
    } else {
        mount(toolbar, true);
    }
}

fn window_size(window: i64, width: f64, height: f64) {
    for (name, points, default) in [("width", width, 400.0), ("height", height, 300.0)] {
        let points = if points > 0.0 { points } else { default };
        Web::set_style(window, name, &format!("{points}px"));
    }
}

/// A floating panel, hidden until `show`.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_window_create(title: i64, width: f64, height: f64) -> i64 {
    let title = copy(title);
    let window = element(
        "div",
        &[
            ("display", "none"),
            ("flex-direction", "column"),
            ("position", "fixed"),
            ("top", "50px"),
            ("left", "50px"),
            ("background", "white"),
            ("border", "1px solid #ccc"),
            ("border-radius", "8px"),
            ("box-shadow", "0 4px 16px rgba(0,0,0,0.2)"),
            ("overflow", "hidden"),
            ("z-index", "999"),
        ],
    );
    window_size(window, width, height);
    Web::set_attribute(window, "role", b"dialog");
    Web::set_attribute(window, "aria-label", &title);
    Web::set_attribute(window, "tabindex", b"-1");
    let bar = element(
        "div",
        &[
            ("padding", "8px 12px"),
            ("background", "#f0f0f0"),
            ("border-bottom", "1px solid #ddd"),
            ("font-weight", "600"),
        ],
    );
    Web::set_text(bar, &title);
    let body = element(
        "div",
        &[("flex", "1 1 0%"), ("overflow", "auto"), ("padding", "8px")],
    );
    Web::append(window, bar);
    Web::append(window, body);
    mount(window, false);
    register_widget(window, Widget::Window { body, toolbar: 0 }, 0);
    window
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_window_set_body(window: i64, widget: i64) {
    if let Some(body) = window_body(window) {
        Web::clear(body);
        Web::append(body, widget);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_window_show(window: i64) {
    Web::set_style(window, "display", "flex");
    events::focus(window);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_window_hide(window: i64) {
    Web::set_style(window, "display", "none");
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_window_close(window: i64) {
    Web::set_style(window, "display", "none");
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_window_set_size(window: i64, width: f64, height: f64) {
    window_size(window, width, height);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_window_on_focus_lost(window: i64, callback: f64) {
    events::on(window, On::FocusLost, callback);
}

fn dialog(width: Option<f64>, height: Option<f64>) -> i64 {
    let dialog = element(
        "dialog",
        &[
            // The page's reset drops the margin that centres a dialog.
            ("margin", "auto"),
            ("padding", "16px"),
            ("border", "none"),
            ("border-radius", "12px"),
            ("box-shadow", "0 8px 32px rgba(0,0,0,0.3)"),
        ],
    );
    for (name, points) in [("width", width), ("height", height)] {
        if let Some(points) = points.filter(|points| *points > 0.0) {
            Web::set_style(dialog, name, &format!("{points}px"));
        }
    }
    dialog
}

fn modal(dialog: i64, state: i32) {
    unsafe { perry_dom_modal(dialog as i32, state) }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_sheet_create(body: i64, width: f64, height: f64) -> i64 {
    let sheet = dialog(Some(width), Some(height));
    Web::append(sheet, body);
    mount(sheet, false);
    sheet
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_sheet_present(sheet: i64) {
    modal(sheet, 1);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_sheet_dismiss(sheet: i64) {
    modal(sheet, 0);
}

/// Closes an alert and reports the chosen button.
pub(crate) fn choose(dialog: i64, index: u32, callback: f64) {
    modal(dialog, 2);
    if web_state::is_callback(callback) {
        web_state::invoke(callback, Some(f64::from(index)));
    }
}

fn alert_dialog(title: &[u8], message: &[u8], labels: &[String], callback: f64) {
    let scope = gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let alert = dialog(None, None);
    Web::set_attribute(alert, "role", b"alertdialog");
    Web::set_attribute(alert, "aria-label", title);
    for (tag, text) in [("h3", title), ("p", message)] {
        let line = element(tag, &[("margin-bottom", "8px")]);
        Web::set_text(line, text);
        Web::append(alert, line);
    }
    let row = element(
        "div",
        &[
            ("display", "flex"),
            ("gap", "8px"),
            ("justify-content", "flex-end"),
        ],
    );
    for (index, label) in labels.iter().enumerate() {
        let choice = button(label.as_bytes(), &[]);
        let control = Control::Choice {
            dialog: alert,
            index: index as u32,
        };
        let listener = if web_state::is_callback(callback.get_nanbox_f64()) {
            web_state::retain(callback.get_nanbox_f64(), control)
        } else {
            web_state::listener(control)
        };
        Web::add_listener(choice, super::Event::Click, listener);
        Web::append(row, choice);
    }
    Web::append(alert, row);
    mount(alert, false);
    modal(alert, 1);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_alert_simple(title: i64, message: i64) {
    let (title, message) = (copy(title), copy(message));
    let none = f64::from_bits(value::TAG_UNDEFINED);
    alert_dialog(&title, &message, &["OK".to_owned()], none);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_alert(title: i64, message: i64, buttons: f64, callback: f64) {
    let (title, message) = (copy(title), copy(message));
    let scope = gc::RuntimeHandleScope::new();
    let buttons = scope.root_nanbox_f64(buttons);
    let callback = scope.root_nanbox_f64(callback);
    let mut labels = Vec::new();
    if array::js_array_is_array(buttons.get_nanbox_f64()).to_bits() == value::TAG_TRUE {
        let list =
            || value::js_nanbox_get_pointer(buttons.get_nanbox_f64()) as *const array::ArrayHeader;
        for index in 0..array::js_array_length(list()) {
            // Converting a label can collect, so the array is read again.
            labels.push(decode_jsvalue_string(array::js_array_get_f64(
                list(),
                index,
            )));
        }
    }
    if labels.is_empty() {
        labels.push("OK".to_owned());
    }
    alert_dialog(&title, &message, &labels, callback.get_nanbox_f64());
}

// A page has no system tray.

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_tray_create(_icon: i64) -> i64 {
    0
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_tray_set_icon(_tray: i64, _icon: i64) {}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_tray_set_tooltip(_tray: i64, _tooltip: i64) {}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_tray_attach_menu(_tray: i64, _menu: i64) {}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_tray_on_click(_tray: i64, _callback: f64) {}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_tray_destroy(_tray: i64) {}

#[cfg(test)]
mod sink {
    pub(super) unsafe fn perry_dom_mount(_: i32, _: i32) {}
    pub(super) unsafe fn perry_dom_modal(_: i32, _: i32) {}
    pub(super) unsafe fn perry_dom_popup(_: i32, _: i32, _: i32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_parse_as_on_macos() {
        for (shortcut, key, modifiers) in [
            ("n", "n", 1),
            ("S", "s", 3),
            ("Ctrl+Shift+K", "K", 10),
            ("alt+F4", "F4", 4),
            ("", "", 0),
        ] {
            assert_eq!(
                parse_shortcut(shortcut),
                (key.to_owned(), modifiers),
                "{shortcut}"
            );
        }
    }
}
