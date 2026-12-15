//! Exports for APIs a system does not have. The compiler emits the same calls for
//! every target, so a program that uses one still has to link.

#[cfg(target_os = "tvos")]
pub(crate) mod clipboard;
mod deep_links;
#[cfg(not(target_os = "visionos"))]
mod drag_drop;
mod location_and_photos;
mod network;
mod notifications;
