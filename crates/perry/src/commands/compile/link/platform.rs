//! What the link of a target has to know about its platform.

use super::*;

#[derive(Clone, Copy)]
pub(crate) struct LinkPlatform {
    pub(crate) is_ios: bool,
    pub(crate) is_visionos: bool,
    /// Wear OS and every Android architecture share the NDK/cdylib link path.
    pub(crate) is_android: bool,
    pub(crate) is_harmonyos: bool,
    pub(crate) is_linux: bool,
    pub(crate) is_windows: bool,
    pub(crate) is_watchos: bool,
    pub(crate) is_tvos: bool,
    pub(crate) is_cross_windows: bool,
    pub(crate) is_cross_ios: bool,
    pub(crate) is_cross_visionos: bool,
    pub(crate) is_cross_macos: bool,
    pub(crate) is_cross_tvos: bool,
}

impl LinkPlatform {
    pub(crate) fn of(target: Option<&str>) -> Self {
        let on_mac = cfg!(target_os = "macos");
        let is_ios = matches!(target, Some("ios-simulator" | "ios"));
        let is_visionos = matches!(target, Some("visionos-simulator" | "visionos"));
        let is_tvos = matches!(target, Some("tvos" | "tvos-simulator"));
        let is_windows = is_windows_target(target);
        Self {
            is_ios,
            is_visionos,
            is_android: is_android_target(target),
            is_harmonyos: matches!(target, Some("harmonyos" | "harmonyos-simulator")),
            is_linux: target.map_or(cfg!(target_os = "linux"), |t| t.starts_with("linux")),
            is_windows,
            is_watchos: matches!(target, Some("watchos" | "watchos-simulator")),
            is_tvos,
            is_cross_windows: is_windows && !cfg!(target_os = "windows"),
            is_cross_ios: is_ios && !on_mac,
            is_cross_visionos: is_visionos && !on_mac,
            is_cross_macos: target == Some("macos") && !on_mac,
            is_cross_tvos: is_tvos && !on_mac,
        }
    }
}
