//! The `perry_*` functions of the widgets in this folder.

mod canvas;
#[cfg(not(target_os = "tvos"))]
mod chart;
mod host_view;
mod map_view;

pub use canvas::*;
#[cfg(not(target_os = "tvos"))]
pub use chart::*;
pub use host_view::*;
pub use map_view::*;

#[cfg(not(target_os = "tvos"))]
perry_ui::export_pdf_view!(crate::widgets::pdf_view);
#[cfg(not(target_os = "tvos"))]
perry_ui::export_webview!(crate::widgets::webview);
