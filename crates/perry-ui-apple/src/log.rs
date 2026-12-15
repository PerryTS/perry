//! Diagnostics for code that runs where stderr may not be visible.

/// macOS programs keep their stderr; the other systems discard it, so their
/// messages go to a file.
pub(crate) fn write(message: std::fmt::Arguments<'_>) {
    #[cfg(target_os = "macos")]
    eprintln!("{message}");
    #[cfg(not(target_os = "macos"))]
    {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("/tmp/hone-ws-ios.log")
        {
            let _ = writeln!(file, "{message}");
        }
    }
}

macro_rules! apple_log {
    ($($arg:tt)*) => { $crate::log::write(format_args!($($arg)*)) };
}
pub(crate) use apple_log;
