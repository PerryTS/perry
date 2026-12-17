//! Secrets, in a file private to the program. They are not encrypted.

use crate::shared_preferences::{self, Stored};

const FILE: &str = "perry_keychain";

pub fn save(key: &str, value: &str) {
    shared_preferences::put_string(FILE, key, value);
}

pub fn get(key: &str) -> Option<String> {
    match shared_preferences::get(FILE, key)? {
        Stored::Text(text) => Some(text),
        Stored::Long(_) | Stored::Float(_) => None,
    }
}

pub fn delete(key: &str) {
    shared_preferences::remove(FILE, key);
}
