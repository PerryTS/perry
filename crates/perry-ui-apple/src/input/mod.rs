//! Input on UIKit widgets: hardware keyboards, pointer events, menus, and drag
//! and drop.

#[cfg(not(target_os = "tvos"))]
pub mod drag_drop;
#[cfg(not(target_os = "visionos"))]
pub mod keyboard;
pub mod menu;
pub mod pointer;

#[cfg(not(target_os = "tvos"))]
pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    drag_drop::scan_drag_drop_gc_roots(visitor);
}
