//! System services behind `perry/system` and `perry/background` that have no view.

#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod background;
#[cfg(any(target_os = "ios", target_os = "visionos"))]
pub mod clipboard;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub mod deep_links;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod file_dialog;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub mod geolocation;
#[cfg(not(target_os = "watchos"))]
pub mod location;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub mod network;
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "watchos"))]
pub mod notifications;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod websocket;

pub(crate) fn scan_gc_roots(_visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    #[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
    background::scan_background_gc_roots(_visitor);
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        deep_links::scan_gc_roots(_visitor);
        geolocation::scan_geolocation_gc_roots(_visitor);
        network::scan_network_gc_roots(_visitor);
    }
    #[cfg(not(target_os = "watchos"))]
    location::scan_location_gc_roots(_visitor);
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "watchos"))]
    notifications::scan_gc_roots(_visitor);
}
