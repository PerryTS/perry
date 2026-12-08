//! `PERRY_FACTS_LITERAL_STRINGS`: a class-field store of a static child
//! (`write_barrier::with_static_child`), whose barrier is emitted as nothing,
//! does not test the value and the parent for it.

/// `PERRY_FACTS_LITERAL_STRINGS=0` turns the static-child cleanup off (the
/// wpfacts facts are then empty too, wpfacts `literal_strings::enabled`).
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_FACTS_LITERAL_STRINGS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

#[cfg(test)]
#[path = "literal_strings_tests.rs"]
mod tests;
