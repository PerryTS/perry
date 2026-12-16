//! The language of the user.

pub fn language() -> Option<String> {
    perry_ui::locale::from_environment()
}
