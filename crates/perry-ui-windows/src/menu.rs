//! The menu bar and the menus that open at a point, for a widget or the tray.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use perry_ui::menu::{self, Action, Item};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::wide::to_wide;

pub use perry_ui::menu::{
    add_item, add_item_with_shortcut, add_separator, add_submenu, clear, create, menubar_add_menu,
    menubar_create,
};

/// A command has 16 bits, and the controls of the program use the low ones.
const FIRST_COMMAND: u32 = 40_000;
const COMMANDS_COUNT: u32 = 25_000;

thread_local! {
    static ATTACHED: Cell<i64> = const { Cell::new(0) };
    /// Whether the menus changed after the menu bar was filled.
    static CHANGED: Cell<bool> = const { Cell::new(false) };
    /// The action of each command.
    static COMMANDS: RefCell<HashMap<u16, u32>> = RefCell::default();
    /// The context menu of each widget.
    static CONTEXT_MENUS: RefCell<HashMap<i64, i64>> = RefCell::default();
}

/// Show the menu bar in the main window, now or when `attach_pending_menubar` runs.
pub fn menubar_attach(bar: i64) {
    ATTACHED.set(bar);
    menu::on_change(changed);
    if let Some(window) = crate::app::get_main_hwnd() {
        attach_pending_menubar(window);
    }
}

pub fn attach_pending_menubar(window: HWND) {
    let bar = ATTACHED.get();
    if bar == 0 {
        return;
    }
    unsafe {
        let Ok(handle) = CreateMenu() else { return };
        fill_bar(handle, bar);
        let previous = GetMenu(window);
        let _ = SetMenu(window, Some(handle));
        let _ = DrawMenuBar(window);
        if !previous.is_invalid() {
            let _ = DestroyMenu(previous);
        }
    }
}

/// The items wait until the menu bar opens, because it can be open now. Its titles cannot.
fn changed() {
    CHANGED.set(true);
    if let Some(window) = crate::app::get_main_hwnd() {
        let shown = unsafe { GetMenuItemCount(Some(GetMenu(window))) };
        if shown != menu::bar(ATTACHED.get()).len() as i32 {
            attach_pending_menubar(window);
        }
    }
}

/// For `WM_INITMENU`, which Windows sends before it opens `handle`.
pub fn refresh_menubar(window: HWND, handle: HMENU) {
    unsafe {
        if GetMenu(window) == handle && CHANGED.take() {
            while DeleteMenu(handle, 0, MF_BYPOSITION).is_ok() {}
            fill_bar(handle, ATTACHED.get());
        }
    }
}

unsafe fn fill_bar(handle: HMENU, bar: i64) {
    CHANGED.set(false);
    for (title, menu) in menu::bar(bar) {
        append_submenu(handle, &title, menu);
    }
}

unsafe fn append_submenu(handle: HMENU, title: &str, menu: i64) {
    if let Ok(submenu) = CreatePopupMenu() {
        fill(submenu, menu);
        append(handle, MF_POPUP, submenu.0 as usize, title);
    }
}

unsafe fn fill(handle: HMENU, menu: i64) {
    for item in menu::items(menu) {
        match item {
            Item::Action(action) => {
                let command = (FIRST_COMMAND + action.id % COMMANDS_COUNT) as u16;
                COMMANDS.with_borrow_mut(|commands| commands.insert(command, action.id));
                append(handle, MF_STRING, command as usize, &label(&action));
            }
            Item::Separator => append(handle, MF_SEPARATOR, 0, ""),
            Item::Submenu { title, menu } => append_submenu(handle, &title, menu),
        }
    }
}

unsafe fn append(handle: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
    let text = to_wide(text);
    let _ = AppendMenuW(handle, flags, id, PCWSTR(text.as_ptr()));
}

/// The title, with the shortcut in the right column.
fn label(action: &Action) -> String {
    let Some(shortcut) = &action.shortcut else {
        return action.title.clone();
    };
    let mut key = shortcut.key.clone();
    if let Some(first) = key.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let mut keys = shortcut.modifiers("Ctrl", "Alt", "Shift");
    keys.push(&key);
    format!("{}\t{}", action.title, keys.join("+"))
}

/// Run the action of the menu bar that has this shortcut.
pub fn run_shortcut(key: u16, control: bool, shift: bool, alt: bool) -> bool {
    let action = menu::action_for(ATTACHED.get(), |shortcut| {
        // The layout of the keyboard decides whether a symbol needs Shift.
        let symbol = !shortcut.key.chars().all(char::is_alphanumeric);
        key != 0
            && key == crate::app::key_to_vk(&shortcut.key)
            && control == (shortcut.command || shortcut.control)
            && alt == shortcut.option
            && (shift == shortcut.shift || symbol)
    });
    if let Some(action) = action {
        menu::run(action);
    }
    action.is_some()
}

pub fn set_context_menu(widget: i64, menu: i64) {
    CONTEXT_MENUS.with_borrow_mut(|menus| menus.insert(widget, menu));
}

/// For `WM_CONTEXTMENU`.
pub fn handle_context_menu(parent: HWND, child: HWND, x: i32, y: i32) {
    let widget = crate::widgets::find_handle_by_hwnd(child);
    let menu = CONTEXT_MENUS.with_borrow(|menus| menus.get(&widget).copied());
    if let Some(menu) = menu {
        open(menu, parent, x, y, TPM_LEFTALIGN | TPM_TOPALIGN);
    }
}

/// Open a menu, and run the action that the user chooses.
pub fn open(menu: i64, window: HWND, x: i32, y: i32, flags: TRACK_POPUP_MENU_FLAGS) {
    unsafe {
        let Ok(handle) = CreatePopupMenu() else {
            return;
        };
        fill(handle, menu);
        let command = TrackPopupMenu(handle, TPM_RETURNCMD | flags, x, y, Some(0), window, None);
        let _ = DestroyMenu(handle);
        if command.as_bool() {
            dispatch_menu_item(command.0 as u16);
        }
    }
}

/// For the `WM_COMMAND` of a menu.
pub fn dispatch_menu_item(command: u16) {
    let action = COMMANDS.with_borrow(|commands| commands.get(&command).copied());
    if let Some(action) = action {
        menu::run(action);
    }
}
