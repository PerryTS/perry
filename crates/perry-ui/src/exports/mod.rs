//! The functions a program calls for a widget, where each backend forwards them to its own
//! `widgets` module in the same way.
//!
//! Each file is a macro, which takes the path of that module when it needs it. They are macros because
//! `perry-ui` is also inside the runtime archive: functions it exported itself would be
//! defined twice in a program that links both archives.

mod attributed_text;
mod canvas;
mod chart;
mod containers;
mod image_gallery;
mod images;
mod inputs;
mod map_view;
mod pickers;
mod radio_group;
mod rich_content;
mod scrolling;
mod text;
mod web_only;
