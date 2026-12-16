// FFI parity stubs / impls — symbols that exist on macOS / Windows / Android /
// iOS so codegen-emitted programs link uniformly. Without these, a Linux user
// who calls `Button({image: "..."})`, `TextField({onSubmit, onFocus})`, `TabBar`,
// `QRCode`, `FrameSplit`, etc. would hit `Undefined symbols: ...` at link time.
// Mirrors the macOS pattern of stubbing iOS-only widgets (tabbar / vbox /
// frame_split / scrollview pull-to-refresh) for link stability.
//
// Also: WebView (issue #658 Phase 4) — real Linux backend via WebKitGTK 6.0;
// AttributedText (Issue #710) — GTK4 GtkLabel + Pango AttrList;
// In-app screen capture (issue #918).
use crate::widgets;

/// Wire onFocus (gain keyboard focus → callback). Real GTK4 impl via
/// EventControllerFocus.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_on_focus(handle: i64, on_focus: f64) {
    widgets::textfield::set_on_focus(handle, on_focus);
}

/// Drop focus from every registered text field (mirrors macOS `blurAll()`).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_blur_all() {
    widgets::textfield::blur_all();
}

// --- WebView (issue #658) — stub on this platform; link-stability shape
//     matching the macOS / iOS / visionOS surface. v1 returns a 0 handle
//     and the imperative ops are no-ops; user code that imports WebView
//     still compiles and runs but the widget is invisible. Real backend
//     deferred to a later phase per #658's roadmap.
// --- WebView (issue #658 Phase 4) — real Linux backend via WebKitGTK 6.0.
// ---- In-app screen capture (issue #918) ----
