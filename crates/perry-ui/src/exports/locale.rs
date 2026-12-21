//! The language of the user.

/// Takes a function that returns the language, if the system has one.
#[macro_export]
macro_rules! export_locale {
    ($($language:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_get_locale() -> i64 {
            let language: Option<String> = $($language)::+();
            $crate::js::raw_string(language.as_deref().unwrap_or("en"))
        }
    };
}
