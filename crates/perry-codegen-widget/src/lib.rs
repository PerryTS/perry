//! Source emitters for `perry/widget` declarations, one per widget system.
//! Each turns a `WidgetDecl` into the sources and manifest that platform's own
//! toolchain builds.

#![forbid(unsafe_code)]

pub mod glance;
pub mod swiftui;
pub mod wear_tiles;
