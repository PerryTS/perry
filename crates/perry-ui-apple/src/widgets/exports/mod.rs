//! The `perry_*` functions of the widgets in this folder.

mod canvas;
mod host_view;
mod map_view;

pub use canvas::*;
pub use host_view::*;
pub use map_view::*;

perry_ui::export_chart!(crate::widgets);
#[cfg(not(target_os = "tvos"))]
perry_ui::export_pdf_view!(crate::widgets::pdf_view);
#[cfg(not(target_os = "tvos"))]
perry_ui::export_webview!(crate::widgets::webview);
