use gtk4::prelude::*;

use perry_ffi::copy_string_from_raw as str_from_header;

/// Open a URL using the default browser.
pub fn open_url(url_ptr: *const u8) {
    let url = unsafe { str_from_header(url_ptr) };
    // Try gio first, fall back to xdg-open
    if gtk4::gio::AppInfo::launch_default_for_uri(&url, None::<&gtk4::gio::AppLaunchContext>)
        .is_err()
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

/// Check if dark mode is preferred.
pub fn is_dark_mode() -> i64 {
    crate::app::ensure_gtk_init();
    let settings = gtk4::Settings::default().unwrap();
    if settings.is_gtk_application_prefer_dark_theme() {
        return 1;
    }
    // Also check theme name for common dark theme patterns
    if let Some(theme) = settings.gtk_theme_name() {
        let theme = theme.to_lowercase();
        if theme.contains("dark") {
            return 1;
        }
    }
    0
}

/// Send a desktop notification.
pub fn notification_send(title_ptr: *const u8, body_ptr: *const u8) {
    let title = unsafe { str_from_header(title_ptr) };
    let body = unsafe { str_from_header(body_ptr) };

    crate::app::GTK_APP.with(|ga| {
        if let Some(app) = ga.borrow().as_ref() {
            let notif = gtk4::gio::Notification::new(&title);
            notif.set_body(Some(&body));
            app.send_notification(None, &notif);
        } else {
            // Fallback: try notify-send
            let _ = std::process::Command::new("notify-send")
                .arg(title)
                .arg(body)
                .spawn();
        }
    });
}
