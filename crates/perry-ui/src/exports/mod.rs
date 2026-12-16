//! The functions a program calls for a widget, where each backend forwards them to its own
//! `widgets` module in the same way.
//!
//! Each file is a macro, which takes the path of that module when it needs it. They are macros because
//! `perry-ui` is also inside the runtime archive: functions it exported itself would be
//! defined twice in a program that links both archives.

mod accessibility;
mod app_lifecycle;
mod attributed_text;
mod audio;
mod background;
mod camera;
mod canvas;
mod chart;
mod clipboard;
mod command_palette;
mod containers;
mod device_idiom;
mod geolocation;
mod image_gallery;
mod images;
mod inputs;
mod keyboard;
mod keychain;
mod layout;
mod locale;
mod main_window;
mod map_view;
mod media_playback;
mod menu;
mod menu_bar;
mod network;
mod pdf_view;
mod pickers;
mod pointer;
mod preferences;
mod qrcode;
mod radio_group;
mod rich_content;
mod scrolling;
mod sheet;
mod styling;
mod system;
mod table;
mod text;
mod toolbar;
mod tray;
mod web_only;
mod webview;
mod wheel_picker;
mod wheel_picker_as_picker;
mod window_controls;
mod windows;
