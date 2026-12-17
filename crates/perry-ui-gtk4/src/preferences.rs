//! Preferences, in `~/.config/perry/apps/<program>/prefs.ini`.

use perry_ui::storage::{FilePreferences, Preference};
use std::cell::RefCell;

thread_local! {
    static PREFERENCES: RefCell<FilePreferences> = RefCell::new({
        let (shared, own) = crate::storage::folders(dirs::config_dir());
        FilePreferences::open(own.join("prefs.ini"), &shared.join("prefs.ini"))
    });
}

pub fn get(key: &str) -> Option<Preference> {
    PREFERENCES.with_borrow(|preferences| preferences.get(key))
}

pub fn set(key: &str, value: Preference) {
    PREFERENCES.with_borrow_mut(|preferences| preferences.set(key, value));
}
