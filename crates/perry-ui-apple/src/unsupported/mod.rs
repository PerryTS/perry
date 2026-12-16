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
