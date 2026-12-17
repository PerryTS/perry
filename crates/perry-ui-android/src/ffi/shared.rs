//! The functions that forward the same way in every backend.

perry_ui::export_accessibility!(crate::widgets::accessibility);
perry_ui::export_alert!(crate::dialog);
perry_ui::export_app!(crate::app);
perry_ui::export_app_lifecycle!(crate::app);
perry_ui::export_audio!(crate::audio);
perry_ui::export_background!(crate::background);
perry_ui::export_bloomview!(crate::widgets::bloomview);
perry_ui::export_bottom_nav!(crate::widgets);
perry_ui::export_camera!(crate::camera);
perry_ui::export_canvas!(crate::widgets::canvas);
perry_ui::export_chart!(crate::widgets);
perry_ui::export_clipboard!(crate::clipboard);
perry_ui::export_containers!(crate::widgets);
perry_ui::export_device_idiom!("phone");
perry_ui::export_file_dialogs!(crate::file_dialog);
perry_ui::export_geolocation!(crate::geolocation);
perry_ui::export_images!(crate::widgets);
perry_ui::export_inputs!(crate::widgets);
perry_ui::export_keyboard!(crate::keyboard);
perry_ui::export_keychain!(crate::keychain);
perry_ui::export_layout!(crate::widgets);
perry_ui::export_link!(crate::widgets);
perry_ui::export_locale!(crate::locale::language);
perry_ui::export_map_view!(crate::widgets);
perry_ui::export_media_playback!(crate::media_playback);
perry_ui::export_menu!(crate::menu);
perry_ui::export_network!(crate::network);
perry_ui::export_pickers!(crate::widgets);
perry_ui::export_pointer!(crate::pointer);
perry_ui::export_preferences!(crate::preferences);
perry_ui::export_qrcode!(crate::widgets::qrcode);
perry_ui::export_radio_group!();
perry_ui::export_rich_content!(crate::widgets);
#[cfg(feature = "geisterhand")]
perry_ui::export_screenshot!(crate::screenshot::perry_ui_screenshot_capture);
#[cfg(not(feature = "geisterhand"))]
perry_ui::export_screenshot!(crate::ffi::perry_ui_screenshot_capture);
perry_ui::export_sheet!(crate::sheet);
perry_ui::export_splitview!(crate::widgets::splitview);
perry_ui::export_stack!(crate::widgets);
perry_ui::export_rich_tooltip!(crate::widgets);
perry_ui::export_styling!(crate::widgets);
perry_ui::export_system!(crate::system);
perry_ui::export_table!(crate::widgets::table);
perry_ui::export_text!(crate::widgets);
perry_ui::export_toolbar!(crate::toolbar);
perry_ui::export_web_only!();
perry_ui::export_webview!(crate::widgets::webview);
perry_ui::export_wheel_picker!(crate::widgets::wheel_picker);
perry_ui::export_windows!(crate::window);
perry_ui::export_unsupported_app_group!(
    c"app groups are not implemented on Android: a widget reads the `perry_shared` preferences, which nothing writes"
);
perry_ui::export_unsupported_os_version!(c"getOSVersion is not implemented on Android");
perry_ui::export_unsupported_share!(c"sharing is not implemented on Android");
