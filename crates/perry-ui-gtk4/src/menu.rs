//! The menu bar and the context menus.

use std::cell::{Cell, RefCell};

use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};
use perry_ui::menu::{self, Item, Shortcut};

pub use perry_ui::menu::{
    add_item, add_item_with_shortcut, add_separator, add_submenu, clear, create, menubar_add_menu,
    menubar_create,
};

thread_local! {
    static ATTACHED: Cell<i64> = const { Cell::new(0) };
    /// The names of the actions that the menu bar added to the application.
    static BAR_ACTIONS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

/// Keep what the system shows equal to the menus, with one update for all the changes that a
/// callback makes.
pub(crate) fn follow_changes() {
    menu::on_change(|| {
        if !CHANGED.replace(true) {
            glib::idle_add_local_once(|| {
                CHANGED.set(false);
                install_menubar();
                crate::tray::refresh_menus();
            });
        }
    });
}

pub fn menubar_attach(bar: i64) {
    ATTACHED.set(bar);
    follow_changes();
    install_menubar();
}

/// Show the attached menu bar, once the application runs.
pub(crate) fn install_menubar() {
    let app = crate::app::GTK_APP.with_borrow(|app| app.clone());
    let (Some(app), bar @ 1..) = (app, ATTACHED.get()) else {
        return;
    };
    for name in BAR_ACTIONS.take() {
        app.remove_action(&name);
        app.set_accels_for_action(&format!("app.{name}"), &[]);
    }
    let model = gio::Menu::new();
    for (title, handle) in menu::bar(bar) {
        model.append_submenu(
            Some(&title),
            &build(handle, "app", &mut |action, accelerator| {
                app.add_action(action);
                let name = action.name().to_string();
                if let Some(accelerator) = accelerator {
                    app.set_accels_for_action(&format!("app.{name}"), &[accelerator]);
                }
                BAR_ACTIONS.with_borrow_mut(|names| names.push(name));
            }),
        );
    }
    app.set_menubar(Some(&model));
    for window in app.windows() {
        if let Ok(window) = window.downcast::<gtk4::ApplicationWindow>() {
            window.set_show_menubar(true);
        }
    }
}

/// A model of the menu, whose actions are in the group `scope`. `add` receives each one with its
/// accelerator.
fn build(
    handle: i64,
    scope: &str,
    add: &mut dyn FnMut(&gio::SimpleAction, Option<&str>),
) -> gio::Menu {
    let model = gio::Menu::new();
    let mut section = gio::Menu::new();
    for item in menu::items(handle) {
        match item {
            Item::Action(item) => {
                let name = format!("menu{}", item.id);
                let action = gio::SimpleAction::new(&name, None);
                action.connect_activate(move |_, _| menu::run(item.id));
                let accelerator = item.shortcut.as_ref().and_then(accelerator);
                add(&action, accelerator.as_deref());

                let entry = gio::MenuItem::new(Some(&item.title), Some(&format!("{scope}.{name}")));
                if let Some(accelerator) = accelerator {
                    entry.set_attribute_value("accel", Some(&accelerator.to_variant()));
                }
                section.append_item(&entry);
            }
            Item::Separator => {
                model.append_section(None, &section);
                section = gio::Menu::new();
            }
            Item::Submenu { title, menu } => {
                section.append_submenu(Some(&title), &build(menu, scope, add));
            }
        }
    }
    model.append_section(None, &section);
    model
}

/// `None` for a key that GTK does not know.
fn accelerator(shortcut: &Shortcut) -> Option<String> {
    let mut characters = shortcut.key.chars();
    let key = match (characters.next(), characters.next()) {
        (Some(character), None) => unsafe {
            glib::translate::from_glib(gdk::unicode_to_keyval(character as u32))
        },
        _ => {
            let mut name = shortcut.key.clone();
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            gdk::Key::from_name(&shortcut.key).or_else(|| gdk::Key::from_name(&name))?
        }
    };
    let modifiers = shortcut.modifiers("<Control>", "<Alt>", "<Shift>").concat();
    Some(format!("{modifiers}{}", key.name()?))
}

/// A right click on the widget opens the menu, as it is at that moment.
pub fn set_context_menu(widget: i64, menu: i64) {
    let Some(widget) = crate::widgets::get_widget(widget) else {
        return;
    };
    let popover = gtk4::PopoverMenu::from_model(None::<&gio::MenuModel>);
    popover.set_parent(&widget);
    popover.set_has_arrow(false);

    let gesture = gtk4::GestureClick::new();
    gesture.set_button(gdk::BUTTON_SECONDARY);
    gesture.connect_pressed(move |gesture, _, x, y| {
        let actions = gio::SimpleActionGroup::new();
        let model = build(menu, "ctx", &mut |action, _| actions.add_action(action));
        if let Some(widget) = gesture.widget() {
            widget.insert_action_group("ctx", Some(&actions));
        }
        popover.set_menu_model(Some(&model));
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.popup();
        gesture.set_state(gtk4::EventSequenceState::Claimed);
    });
    widget.add_controller(gesture);
}
