pub mod ad_banner;
pub mod assets;
pub mod binding;
pub mod bottom_nav;
pub mod callback;
pub mod canvas;
pub mod capture;
pub mod color;
pub mod command_palette;
pub mod dialog;
pub mod drag_drop;
mod exports;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub mod frame;
pub mod gallery;
pub mod geisterhand;
pub mod js;
pub mod key_dispatch;
pub mod keys;
pub mod lazy_list;
pub mod link;
pub mod locale;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
pub mod main_window;
pub mod media;
pub mod menu;
pub mod navigation;
pub mod pointer;
pub mod pump;
pub mod reactive;
pub mod resize;
pub mod rich_text;
pub mod screenshot;
pub mod scroll_view;
pub mod slots;
pub mod sound_level;
pub mod state;
pub mod storage;
pub mod styling_matrix;
pub mod test_mode;
pub mod toast;
pub mod toolbar;
pub mod tooltip;
pub mod tree;
pub mod unsupported;
pub mod webview;
pub mod widget;
pub mod window;

use std::sync::Once;

use perry_ffi::{
    GcRootVisitor, StandaloneRootScanner, gc_register_standalone_mutable_root_scanner,
};

pub use keys::{KEY_TABLE, KeyCode};
pub use perry_dispatch::ui_model::{control_size::ControlSize, scroll_end};
pub use state::StateId;
pub use widget::{WidgetHandle, WidgetKind};

/// An empty runtime string in the form the `perry_*` functions return.
pub fn empty_string() -> i64 {
    perry_ffi::alloc_string("").as_raw() as i64
}

static GC_REGISTERED: Once = Once::new();

/// Register roots owned by the platform-independent UI dispatcher.
///
/// Platform backends call this from their own GC registration path before
/// they retain any user callback.
pub fn ensure_gc_scanner_registered() {
    GC_REGISTERED.call_once(|| {
        gc_register_standalone_mutable_root_scanner::<UiRoots>();
    });
}

/// Registered through the standalone path: `perry_ffi`'s shared registry sits in the archive
/// member that names perry-stdlib, which a UI-only program must not link.
struct UiRoots;

impl StandaloneRootScanner for UiRoots {
    const SOURCE: &'static str = "perry-ui";

    fn scan(visitor: &mut GcRootVisitor<'_>) {
        callback::scan_gc_roots(visitor);
        key_dispatch::scan_key_dispatch_gc_roots(visitor);
        reactive::scan_gc_roots(visitor);
    }
}
