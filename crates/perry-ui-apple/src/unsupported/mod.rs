//! Exports for APIs a system does not have. The compiler emits the same calls for
//! every target, so a program that uses one still has to link.

#[cfg(target_os = "tvos")]
pub(crate) mod clipboard;
#[cfg(not(target_os = "visionos"))]
mod drag_drop;
#[cfg(not(target_os = "watchos"))]
mod notifications;

perry_ui::export_unsupported_deep_links!();
perry_ui::export_unsupported_location_and_photos!();
perry_ui::export_unsupported_network!();
perry_ui::export_unsupported_remote_notifications!();
#[cfg(not(target_os = "watchos"))]
perry_ui::export_unsupported_scheduled_notifications!();

#[cfg(not(target_os = "visionos"))]
perry_ui::export_unsupported_camera!();
#[cfg(not(target_os = "visionos"))]
perry_ui::export_unsupported_chart!();
#[cfg(not(target_os = "visionos"))]
perry_ui::export_unsupported_dates!();
#[cfg(not(target_os = "visionos"))]
perry_ui::export_unsupported_image_gallery!();
#[cfg(not(target_os = "visionos"))]
perry_ui::export_unsupported_lazy_refresh!();
#[cfg(not(target_os = "visionos"))]
perry_ui::export_unsupported_pdf_view!();
#[cfg(not(target_os = "visionos"))]
perry_ui::export_unsupported_qrcode!();
#[cfg(not(target_os = "visionos"))]
perry_ui::export_unsupported_rich_content!();
#[cfg(not(target_os = "visionos"))]
perry_ui::export_unsupported_webview!();

#[cfg(not(target_os = "tvos"))]
perry_ui::export_unsupported_keyboard!();

#[cfg(target_os = "watchos")]
perry_ui::export_unsupported_accessibility!();
#[cfg(target_os = "watchos")]
perry_ui::export_unsupported_back_button!();
#[cfg(target_os = "watchos")]
perry_ui::export_unsupported_lazy_scroll_end!();
#[cfg(target_os = "watchos")]
perry_ui::export_unsupported_menu_bar!();
#[cfg(target_os = "watchos")]
perry_ui::export_unsupported_pointer!();
#[cfg(target_os = "watchos")]
perry_ui::export_unsupported_safe_area!();
#[cfg(target_os = "watchos")]
perry_ui::export_unsupported_scroll_refresh!();
