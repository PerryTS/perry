//! Menus and menu bars as the program describes them. A backend builds its own from `items` and
//! `bar`, and calls `run` with the id of the item that the user chose.

mod shortcut;

pub use shortcut::Shortcut;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use perry_ffi::copy_string_from_raw;

use crate::callback::Callback;
use crate::geisterhand;

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Action(Action),
    Separator,
    Submenu { title: String, menu: i64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    /// Unique among all menus, and never used again.
    pub id: u32,
    pub title: String,
    pub shortcut: Option<Shortcut>,
}

struct Menus {
    menus: Vec<Vec<Item>>,
    bars: Vec<Vec<(String, i64)>>,
    last_id: u32,
}

impl Menus {
    fn items(&self, menu: i64) -> &[Item] {
        self.menus.get(index(menu)).map_or(&[], Vec::as_slice)
    }

    /// `menu` and the menus inside it, outer ones first. Each one is there once, although many
    /// menus can share a submenu.
    fn tree(&self, menu: i64, tree: &mut Vec<i64>) {
        if tree.contains(&menu) {
            return;
        }
        tree.push(menu);
        for item in self.items(menu) {
            if let Item::Submenu { menu, .. } = item {
                self.tree(*menu, tree);
            }
        }
    }
}

/// The tray of Linux reads its menu from another thread.
static MENUS: Mutex<Menus> = Mutex::new(Menus {
    menus: Vec::new(),
    bars: Vec::new(),
    last_id: 0,
});
static CHANGED: OnceLock<fn()> = OnceLock::new();

thread_local! {
    static CALLBACKS: RefCell<HashMap<u32, Callback>> = RefCell::default();
}

fn menus() -> MutexGuard<'static, Menus> {
    MENUS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn index(handle: i64) -> usize {
    let index = handle.checked_sub(1);
    index
        .and_then(|index| usize::try_from(index).ok())
        .unwrap_or(usize::MAX)
}

fn text(pointer: *const u8) -> String {
    unsafe { copy_string_from_raw(pointer) }
}

/// Call `changed` after each change of a menu or a bar.
pub fn on_change(changed: fn()) {
    let _ = CHANGED.set(changed);
}

fn notify() {
    if let Some(changed) = CHANGED.get() {
        changed();
    }
}

fn push(menu: i64, item: Item) -> bool {
    let added = {
        let mut menus = menus();
        let mut inside = Vec::new();
        if let Item::Submenu { menu: submenu, .. } = item {
            menus.tree(submenu, &mut inside);
        }
        match menus.menus.get_mut(index(menu)) {
            Some(items) if !inside.contains(&menu) => {
                items.push(item);
                true
            }
            _ => false,
        }
    };
    if added {
        notify();
    }
    added
}

pub fn create() -> i64 {
    let mut menus = menus();
    menus.menus.push(Vec::new());
    menus.menus.len() as i64
}

pub fn add_item(menu: i64, title: *const u8, callback: f64) {
    add(menu, title, callback, "");
}

pub fn add_item_with_shortcut(menu: i64, title: *const u8, callback: f64, shortcut: *const u8) {
    add(menu, title, callback, &text(shortcut));
}

fn add(menu: i64, title: *const u8, callback: f64, shortcut: &str) {
    let held = Callback::new(callback);
    if let Some(action) = append(menu, title, shortcut) {
        CALLBACKS.with_borrow_mut(|callbacks| callbacks.insert(action.id, held));
        geisterhand::register_menu_item(menu, callback, title, shortcut);
    }
}

/// Add an action without a callback, for a backend that keeps its own. `None` without such a menu.
pub fn append(menu: i64, title: *const u8, shortcut: &str) -> Option<Action> {
    let id = {
        let mut menus = menus();
        menus.last_id += 1;
        menus.last_id
    };
    let action = Action {
        id,
        title: text(title),
        shortcut: Shortcut::parse(shortcut),
    };
    push(menu, Item::Action(action.clone())).then_some(action)
}

pub fn add_separator(menu: i64) {
    push(menu, Item::Separator);
}

/// Put `submenu` in `menu`, unless `menu` is already inside `submenu`.
pub fn add_submenu(menu: i64, title: *const u8, submenu: i64) {
    let title = text(title);
    push(
        menu,
        Item::Submenu {
            title,
            menu: submenu,
        },
    );
}

/// Remove every item, and drop their callbacks.
pub fn clear(menu: i64) {
    let removed = menus()
        .menus
        .get_mut(index(menu))
        .map(std::mem::take)
        .unwrap_or_default();
    for item in &removed {
        if let Item::Action(action) = item {
            CALLBACKS.with_borrow_mut(|callbacks| callbacks.remove(&action.id));
        }
    }
    if !removed.is_empty() {
        notify();
    }
}

pub fn items(menu: i64) -> Vec<Item> {
    menus().items(menu).to_vec()
}

pub fn len(menu: i64) -> usize {
    menus().items(menu).len()
}

pub fn item(menu: i64, position: usize) -> Option<Item> {
    menus().items(menu).get(position).cloned()
}

pub fn menubar_create() -> i64 {
    let mut menus = menus();
    menus.bars.push(Vec::new());
    menus.bars.len() as i64
}

pub fn menubar_add_menu(bar: i64, title: *const u8, menu: i64) {
    let title = text(title);
    let added = menus()
        .bars
        .get_mut(index(bar))
        .map(|menus| menus.push((title, menu)));
    if added.is_some() {
        notify();
    }
}

/// The titles and the menus of a bar.
pub fn bar(bar: i64) -> Vec<(String, i64)> {
    menus().bars.get(index(bar)).cloned().unwrap_or_default()
}

/// The first action in `bar` whose shortcut satisfies `pressed`. The items of a menu come before
/// those of its submenus.
pub fn action_for(bar: i64, pressed: impl Fn(&Shortcut) -> bool) -> Option<u32> {
    let menus = menus();
    let mut tree = Vec::new();
    for (_, menu) in menus.bars.get(index(bar))? {
        menus.tree(*menu, &mut tree);
    }
    tree.iter()
        .flat_map(|menu| menus.items(*menu))
        .find_map(|item| match item {
            Item::Action(action) => action
                .shortcut
                .as_ref()
                .is_some_and(&pressed)
                .then_some(action.id),
            _ => None,
        })
}

/// Call the callback of an action, on the thread that added it. An action that was removed while
/// its menu was open does nothing.
pub fn run(id: u32) {
    if let Some(callback) = CALLBACKS.with_borrow(|callbacks| callbacks.get(&id).cloned()) {
        callback.run();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_ffi::alloc_string;

    fn title(text: &str) -> *const u8 {
        alloc_string(text).as_raw().cast()
    }

    #[test]
    fn a_menu_keeps_its_items_in_order_until_it_is_cleared() {
        let (menu, submenu) = (create(), create());
        let open = append(menu, title("Open"), "o").unwrap();
        add_separator(menu);
        add_submenu(menu, title("Recent"), submenu);
        let last = append(submenu, title("Last"), "Cmd+Shift+T").unwrap();
        let recent = Item::Submenu {
            title: "Recent".into(),
            menu: submenu,
        };
        assert_eq!(
            items(menu),
            [Item::Action(open.clone()), Item::Separator, recent]
        );

        let file = menubar_create();
        menubar_add_menu(file, title("File"), menu);
        assert_eq!(bar(file), [("File".to_string(), menu)]);
        assert_eq!(
            action_for(file, |shortcut| shortcut.key == "t"),
            Some(last.id)
        );
        assert_eq!(action_for(file, |shortcut| shortcut.key == "x"), None);

        clear(menu);
        assert_eq!(items(menu), []);
    }

    #[test]
    fn a_cleared_item_drops_its_callback() {
        let menu = create();
        let held = || CALLBACKS.with_borrow(|callbacks| callbacks.len());
        add_item(0, title("Nowhere"), 0.0);
        assert_eq!(held(), 0);
        add_item(menu, title("Open"), 0.0);
        assert_eq!(held(), 1);
        clear(menu);
        assert_eq!(held(), 0);
    }

    #[test]
    fn a_menu_never_contains_itself() {
        let (outer, inner) = (create(), create());
        add_submenu(outer, title("Inner"), inner);
        add_submenu(inner, title("Outer"), outer);
        add_submenu(outer, title("Outer"), outer);
        assert_eq!(items(outer).len(), 1);
        assert_eq!(items(inner), []);
    }

    #[test]
    fn a_submenu_that_many_menus_share_is_searched_once() {
        let first = create();
        let mut last = first;
        for _ in 0..64 {
            let next = create();
            add_submenu(last, title("a"), next);
            add_submenu(last, title("b"), next);
            last = next;
        }
        let bar = menubar_create();
        menubar_add_menu(bar, title("File"), first);
        assert_eq!(action_for(bar, |_| true), None);
        add_submenu(last, title("First"), first);
        assert_eq!(len(last), 0);
    }

    #[test]
    fn a_handle_that_names_no_menu_adds_nothing() {
        assert_eq!(append(0, title("a"), ""), None);
        assert_eq!(append(i64::MAX, title("a"), ""), None);
        assert_eq!(append(i64::MIN, title("a"), ""), None);
        add_separator(-1);
        clear(0);
        assert!(bar(0).is_empty());
    }
}
