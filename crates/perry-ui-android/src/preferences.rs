//! Preferences.

use crate::shared_preferences::{self, Stored};
use perry_ui::storage::Preference;

/// `PerryActivity` writes the language of the device to the same file.
const FILE: &str = "perry_prefs";

/// `SharedPreferences` has no type for an `f64`, so a number is stored as its bits.
pub fn set(key: &str, value: Preference) {
    match value {
        Preference::Text(text) => shared_preferences::put_string(FILE, key, &text),
        Preference::Number(number) => {
            shared_preferences::put_long(FILE, key, number.to_bits() as i64)
        }
    }
}

/// A `Float` is a number from a version that stored them with less precision.
pub fn get(key: &str) -> Option<Preference> {
    Some(match shared_preferences::get(FILE, key)? {
        Stored::Text(text) => Preference::Text(text),
        Stored::Long(bits) => Preference::Number(f64::from_bits(bits as u64)),
        Stored::Float(number) => Preference::Number(number.into()),
    })
}
