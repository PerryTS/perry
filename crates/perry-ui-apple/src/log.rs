//! Diagnostics for code that runs where stderr may not be visible.

/// macOS programs keep their stderr; the other systems discard it, so their
/// messages go to a file.
pub fn write(message: std::fmt::Arguments<'_>) {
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

/// Log one formatted line.
#[macro_export]
macro_rules! ws_log {
    ($($arg:tt)*) => { $crate::log::write(format_args!($($arg)*)) };
}
