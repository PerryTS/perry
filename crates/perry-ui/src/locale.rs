//! The language of the user, as `getLocale` gives it.

/// The language of a locale such as `de_DE.UTF-8` or `en-US`. `None` for the neutral locales.
pub fn language(locale: &str) -> Option<String> {
    let language = locale.split(['-', '_', '.', '@', ':']).next()?;
    (!["", "C", "POSIX"].contains(&language)).then(|| language.to_lowercase())
}

/// The language the environment asks for.
pub fn from_environment() -> Option<String> {
    ["LANG", "LC_ALL", "LANGUAGE"]
        .iter()
        .find_map(|name| language(&std::env::var(name).ok()?))
}

#[cfg(test)]
mod tests {
    use super::language;

    #[test]
    fn only_the_language_is_kept() {
        for (locale, expected) in [
            ("de_DE.UTF-8", "de"),
            ("en-US", "en"),
            ("fil_PH", "fil"),
            ("de:en", "de"),
            ("ES", "es"),
        ] {
            assert_eq!(language(locale).as_deref(), Some(expected));
        }
        for neutral in ["", "C", "C.UTF-8", "POSIX"] {
            assert_eq!(language(neutral), None);
        }
    }
}
