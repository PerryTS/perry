//! Preferences and secrets, and the files that hold them where the system has no store.

mod file;
mod preference;

pub use file::{app_name, Cipher, FileStore};
pub use preference::{FilePreferences, Preference};
