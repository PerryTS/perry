//! Issue #553 follow-up exports — image gallery,
//! scroll-end callbacks, webview stubs, attributed text, and in-app
//! screen capture. Originally `lib.rs` lines 2549-2837.

use crate::widgets;

// =============================================================================
// Issue #553 — Real Android implementations.
//
// ImageGallery: HorizontalScrollView containing a LinearLayout of equal-page
// ImageViews. `set_index` calls smoothScrollTo for animated paging; user
// swipe scrolls freely (true page-snapping requires ViewPager2 / AndroidX,
// which this crate intentionally avoids).
//
// onScrollEnd: View.OnScrollChangeListener via PerryBridge.setOnScrollEndCallback
// with backpressure (re-arms only when the user scrolls back up past the
// threshold).
//
// Pull-to-refresh on LazyVStack: stays no-op — SwipeRefreshLayout requires
// AndroidX, same constraint that limits the existing scrollview impl.
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_row_height(handle: i64, height: f64) {
    widgets::lazyvstack::set_row_height(handle, height);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_scroll_end_callback(
    handle: i64,
    callback: f64,
    threshold_items: i64,
) {
    widgets::lazyvstack::set_scroll_end_callback(handle, callback, threshold_items);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_scroll_end_callback(
    handle: i64,
    callback: f64,
    threshold_px: f64,
) {
    widgets::scrollview::set_scroll_end_callback(handle, callback, threshold_px as f32)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_gallery_create(on_index_change: f64) -> i64 {
    widgets::image_gallery::create(on_index_change)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_gallery_add_image(handle: i64, url_ptr: i64, alt_ptr: i64) {
    widgets::image_gallery::add_image(handle, url_ptr as *const u8, alt_ptr as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_gallery_set_index(handle: i64, index: i64) {
    widgets::image_gallery::set_index(handle, index)
}

// --- WebView (issue #658) — stub on this platform; link-stability shape
// AttributedText (Issue #710) — Android SpannableStringBuilder-backed.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_attributed_text_create() -> i64 {
    widgets::attributed_text::create()
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_attributed_text_append(
    h: i64,
    t: i64,
    bold: i64,
    italic: i64,
    underline: i64,
    font_size: f64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    widgets::attributed_text::append(
        h,
        t as *const u8,
        perry_ui::style::TextRun {
            bold: bold != 0,
            italic: italic != 0,
            underline: underline != 0,
            font_size,
            color: [r, g, b, a],
        },
    )
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_attributed_text_clear(h: i64) {
    widgets::attributed_text::clear(h)
}

// ---- In-app screen capture (issue #918) ----
// Screenshot capture lives in the geisterhand renderer. Under the default
// Android Views (JNI) backend that module is configured out, so honor the
// documented contract and return an empty string instead of referencing
// the absent `crate::screenshot` (which broke the default Android build).
