//! System services behind `perry/system` and `perry/background` that have no view.

pub mod app_group;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod background;
pub mod background_tasks;
#[cfg(any(target_os = "ios", target_os = "visionos"))]
pub mod clipboard;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub mod deep_links;
mod defaults;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod file_dialog;
pub mod keychain;
pub mod locale;
#[cfg(not(target_os = "watchos"))]
pub mod location;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub mod network;
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "watchos"))]
pub mod notifications;
pub mod os_version;
pub mod preferences;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod websocket;
