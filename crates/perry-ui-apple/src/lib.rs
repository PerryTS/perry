//! Native code shared by every Apple UI backend.
//!
//! A module belongs here when the framework it drives exists on more than one
//! Apple OS. The `perry_*` symbols it exports reach the program through the
//! staticlib of whichever `perry-ui-<os>` backend links this crate, so a
//! backend must not define them again. Differences between systems stay inside
//! the function that needs them, behind `cfg(target_os)`.
#![cfg(target_vendor = "apple")]

#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod app;
#[cfg(not(target_os = "watchos"))]
pub mod assets;
#[cfg(not(target_os = "watchos"))]
pub mod callbacks;
pub mod crash_log;
#[cfg(not(target_os = "macos"))]
mod desktop_only;
pub mod device;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod exports;
mod ffi;
mod gc;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod input;
pub mod log;
pub mod media;
pub mod queue;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod state;
pub mod system;
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
pub mod uikit;
#[cfg(any(target_os = "tvos", target_os = "visionos", target_os = "watchos"))]
mod unsupported;

#[cfg(not(target_os = "watchos"))]
pub mod widgets;

pub use gc::ensure_gc_scanner_registered;
