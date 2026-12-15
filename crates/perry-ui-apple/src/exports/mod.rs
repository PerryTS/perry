//! The `perry_*` functions compiled programs call, for iOS, tvOS and visionOS.
//!
//! A function is here when the three systems answer it the same way, or when only
//! tvOS lacks it. The backend exports the rest, and the stubs tvOS needs.

mod app;
mod bindings;
mod canvas;
mod containers;
mod content;
mod dialogs;
mod hone;
mod inputs;
#[cfg(not(target_os = "visionos"))]
mod keyboard;
mod keychain;
mod menus;
#[cfg(not(target_os = "tvos"))]
mod pickers;
#[cfg(not(target_os = "tvos"))]
mod rich_content;
mod system;
mod text;
#[cfg(not(target_os = "tvos"))]
mod webview;
mod widget;
mod windows;

pub use app::*;
pub use bindings::*;
pub use canvas::*;
pub use containers::*;
pub use content::*;
pub use dialogs::*;
pub use hone::*;
pub use inputs::*;
#[cfg(not(target_os = "visionos"))]
pub use keyboard::*;
pub use keychain::*;
pub use menus::*;
#[cfg(not(target_os = "tvos"))]
pub use pickers::*;
#[cfg(not(target_os = "tvos"))]
pub use rich_content::*;
pub use system::*;
pub use text::*;
#[cfg(not(target_os = "tvos"))]
pub use webview::*;
pub use widget::*;
pub use windows::*;

use crate::ffi::{js_get_string_pointer_unified, js_string_from_bytes};
use crate::input::{menu, pointer};
#[cfg(not(target_os = "tvos"))]
use crate::system::clipboard;
use crate::system::{background, file_dialog, location, websocket};
#[cfg(not(target_os = "tvos"))]
use crate::uikit::camera;
#[cfg(target_os = "tvos")]
use crate::unsupported::clipboard;
use crate::{state, uikit as widgets};
