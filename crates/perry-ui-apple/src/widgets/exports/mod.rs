//! The `perry_*` functions of the widgets in this folder.

#[cfg(not(target_os = "tvos"))]
mod chart;
mod map_view;
#[cfg(not(target_os = "tvos"))]
mod pdf_view;
#[cfg(not(target_os = "tvos"))]
mod webview;

#[cfg(not(target_os = "tvos"))]
pub use chart::*;
pub use map_view::*;
#[cfg(not(target_os = "tvos"))]
pub use pdf_view::*;
#[cfg(not(target_os = "tvos"))]
pub use webview::*;
