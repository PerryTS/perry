//! Preferences and secrets, and the files that hold them where the system has no store.

mod file;
mod preference;

pub use file::{Cipher, FileStore, app_name};
pub use preference::{FilePreferences, Preference};
