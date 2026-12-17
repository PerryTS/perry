//! The menu bar and the menus that open at a point, for a widget or the tray.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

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
const FIRST_COMMAND: u16 = 40_000;
const COMMANDS_COUNT: u16 = 25_000;

/// The action of each command, for one menu that the system shows.
#[derive(Default)]
struct Commands(HashMap<u16, u32>);

impl Commands {
    /// A new number each time: a command that waits in the queue does not run what replaced it.
    fn add(&mut self, action: u32) -> u16 {
        static ADDED: AtomicU32 = AtomicU32::new(0);
        let added = ADDED.fetch_add(1, Ordering::Relaxed) % u32::from(COMMANDS_COUNT);
        let command = FIRST_COMMAND + added as u16;
        self.0.insert(command, action);
        command
    }

    fn action(&self, command: u16) -> Option<u32> {
        self.0.get(&command).copied()
    }
}

thread_local! {
    static ATTACHED: Cell<i64> = const { Cell::new(0) };
    /// Whether the menus changed after the menu bar was filled.
    static CHANGED: Cell<bool> = const { Cell::new(false) };
    /// The commands of the menu bar.
    static BAR_COMMANDS: RefCell<Commands> = RefCell::default();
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
        if SetMenu(window, Some(handle)).is_err() {
            let _ = DestroyMenu(handle);
            return;
        }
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
    let mut commands = Commands::default();
    for (title, menu) in menu::bar(bar) {
        append_submenu(handle, &title, menu, &mut commands);
    }
    BAR_COMMANDS.set(commands);
}

unsafe fn append_submenu(handle: HMENU, title: &str, menu: i64, commands: &mut Commands) {
    if let Ok(submenu) = CreatePopupMenu() {
        fill(submenu, menu, commands);
        append(handle, MF_POPUP, submenu.0 as usize, title);
    }
}

unsafe fn fill(handle: HMENU, menu: i64, commands: &mut Commands) {
    for item in menu::items(menu) {
        match item {
            Item::Action(action) => {
                let command = commands.add(action.id);
                append(handle, MF_STRING, command as usize, &label(&action));
            }
            Item::Separator => append(handle, MF_SEPARATOR, 0, ""),
            Item::Submenu { title, menu } => append_submenu(handle, &title, menu, commands),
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
        crate::app::find_key(&shortcut.key).is_some_and(|found| {
            key == found.code
                && control == (shortcut.command || shortcut.control || found.control)
                && alt == (shortcut.option || found.alt)
                && shift == (shortcut.shift || found.shift)
        })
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
        let mut commands = Commands::default();
        fill(handle, menu, &mut commands);
        let command = TrackPopupMenu(handle, TPM_RETURNCMD | flags, x, y, Some(0), window, None);
        let _ = DestroyMenu(handle);
        if let Some(action) = commands.action(command.0 as u16) {
            menu::run(action);
        }
    }
}

/// For the `WM_COMMAND` of the menu bar.
pub fn dispatch_menu_item(command: u16) {
    let action = BAR_COMMANDS.with_borrow(|commands| commands.action(command));
    if let Some(action) = action {
        menu::run(action);
    }
}
