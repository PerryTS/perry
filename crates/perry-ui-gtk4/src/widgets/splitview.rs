use gtk4::prelude::*;
use gtk4::{Orientation, Paned};

/// Create a horizontal split-pane container. Mirrors macOS
/// `perry_ui_splitview_create` (`NSSplitView`): a vertical divider with the panes side by
/// side.
///
/// **Caveat (vs macOS):** GTK4 `Paned` supports exactly **two** children
/// (`start_child` + `end_child`). `NSSplitView` supports N. Use nested
/// `SplitView`s to express more than two panes on Linux, or call
/// `splitview_add_child` at most twice — the third+ call is a no-op with
/// a warning.
pub fn create() -> i64 {
    crate::app::ensure_gtk_init();
    let paned = Paned::new(Orientation::Horizontal);
    super::register_widget(paned.upcast())
}

/// Add a child to a Paned. First call → `set_start_child`, second call →
/// `set_end_child`, third+ call → no-op + warning.
pub fn add_child(parent_handle: i64, child_handle: i64) {
    if let (Some(parent), Some(child)) = (
        super::get_widget(parent_handle),
        super::get_widget(child_handle),
    ) {
        let Some(paned) = parent.downcast_ref::<Paned>() else {
            eprintln!("perry-ui-gtk4: splitview_add_child called on non-Paned parent");
            return;
        };
        if child.parent().is_some() {
            child.unparent();
        }
        if paned.start_child().is_none() {
            paned.set_start_child(Some(&child));
        } else if paned.end_child().is_none() {
            paned.set_end_child(Some(&child));
        } else {
            eprintln!(
                "perry-ui-gtk4: splitview_add_child — Paned only supports 2 children; \
                 third+ child ignored. Use nested SplitViews for N panes."
            );
        }
    }
}
