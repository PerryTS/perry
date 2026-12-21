//! The language of the user.

unsafe extern "system" {
    fn GetUserDefaultLocaleName(name: *mut u16, capacity: i32) -> i32;
}

/// The environment wins, as in a shell or a test. A program started from the Start menu has
/// no locale there, so Windows answers.
pub fn language() -> Option<String> {
    perry_ui::locale::from_environment().or_else(|| {
        let mut name = [0u16; 85];
        let len = unsafe { GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
        // The length counts the final zero, and is zero after a failure.
        let name = name.get(..usize::try_from(len).ok()?.checked_sub(1)?)?;
        perry_ui::locale::language(&String::from_utf16_lossy(name))
    })
}
