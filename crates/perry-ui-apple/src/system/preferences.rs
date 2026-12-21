//! `preferencesGet` and `preferencesSet`.

use super::defaults;
use perry_ui::storage::Preference;

fn get(key: &str) -> Option<Preference> {
    defaults::get(&defaults::standard(), key)
}

fn set(key: &str, value: Preference) {
    defaults::set(&defaults::standard(), key, value);
}

perry_ui::export_preferences!(self);
