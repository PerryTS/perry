//! Input on UIKit widgets: hardware keyboards, pointer events, menus, and drag
//! and drop.

#[cfg(not(target_os = "tvos"))]
pub mod drag_drop;
#[cfg(not(target_os = "visionos"))]
pub mod keyboard;
pub mod menu;
pub mod pointer;

pub(crate) fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    #[cfg(not(target_os = "tvos"))]
    drag_drop::scan_drag_drop_gc_roots(visitor);
    menu::scan_menu_gc_roots(visitor);
    pointer::scan_pointer_gc_roots(visitor);
}
