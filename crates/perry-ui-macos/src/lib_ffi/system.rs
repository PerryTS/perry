use crate::*;

// =============================================================================
// System APIs (perry/system module)
// =============================================================================

/// #917 — system share sheet (text). Wraps `NSSharingServicePicker`
/// anchored to the key window's content view. `title` is currently
/// dropped on macOS (Cocoa's picker derives its label from the
/// item type); kept in the signature for cross-platform symmetry
/// with iOS/Android. Both args are Perry string pointers.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_text(text_ptr: i64, _title_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    let text = unsafe { str_from_header(text_ptr as *const u8) };
    if text.is_empty() {
        return;
    }
    unsafe {
        let ns_text = objc2_foundation::NSString::from_str(&text);
        let arr_cls = objc2::runtime::AnyClass::get(c"NSArray").unwrap();
        let items: *mut objc2::runtime::AnyObject =
            objc2::msg_send![arr_cls, arrayWithObject: &*ns_text];
        present_sharing_picker(items);
    }
}

/// #917 — system share sheet (URL). Same shape as `shareText` but
/// wraps the value as `NSURL` so the picker offers
/// Safari / Reading List / Add to Bookmarks alongside Messages / Mail.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_url(url_ptr: i64, _title_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    let url_str = unsafe { str_from_header(url_ptr as *const u8) };
    if url_str.is_empty() {
        return;
    }
    unsafe {
        let ns_str = objc2_foundation::NSString::from_str(&url_str);
        let url_cls = objc2::runtime::AnyClass::get(c"NSURL").unwrap();
        let url: *mut objc2::runtime::AnyObject =
            objc2::msg_send![url_cls, URLWithString: &*ns_str];
        let arr_cls = objc2::runtime::AnyClass::get(c"NSArray").unwrap();
        let items: *mut objc2::runtime::AnyObject = if url.is_null() {
            // Malformed URL → fall back to sharing as plain text.
            objc2::msg_send![arr_cls, arrayWithObject: &*ns_str]
        } else {
            objc2::msg_send![arr_cls, arrayWithObject: url]
        };
        present_sharing_picker(items);
    }
}

/// Build an `NSSharingServicePicker` for `items` and present it
/// anchored to the key window's content-view bounds. Common helper
/// so `shareText` and `shareUrl` share the presentation logic.
unsafe fn present_sharing_picker(items: *mut objc2::runtime::AnyObject) {
    let picker_cls = objc2::runtime::AnyClass::get(c"NSSharingServicePicker").unwrap();
    let alloc: *mut objc2::runtime::AnyObject = objc2::msg_send![picker_cls, alloc];
    let picker: *mut objc2::runtime::AnyObject = objc2::msg_send![alloc, initWithItems: items];
    if picker.is_null() {
        return;
    }
    let app_cls = objc2::runtime::AnyClass::get(c"NSApplication").unwrap();
    let app: *mut objc2::runtime::AnyObject = objc2::msg_send![app_cls, sharedApplication];
    let key_window: *mut objc2::runtime::AnyObject = objc2::msg_send![app, keyWindow];
    if key_window.is_null() {
        return;
    }
    let content_view: *mut objc2::runtime::AnyObject = objc2::msg_send![key_window, contentView];
    if content_view.is_null() {
        return;
    }
    let bounds: objc2_foundation::NSRect = objc2::msg_send![content_view, bounds];
    // showRelativeToRect:ofView:preferredEdge: — anchor to the
    // content view's bounds, preferred edge = NSRectEdgeMinY (1)
    // so the popover renders above the view.
    const NS_RECT_EDGE_MIN_Y: u64 = 1;
    let _: () = objc2::msg_send![
        picker,
        showRelativeToRect: bounds,
        ofView: content_view,
        preferredEdge: NS_RECT_EDGE_MIN_Y
    ];
}

/// Open a URL in the default browser/app.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_open_url(url_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    let url_str = unsafe { str_from_header(url_ptr as *const u8) };
    unsafe {
        let ns_url_str = objc2_foundation::NSString::from_str(&url_str);
        let url_cls = objc2::runtime::AnyClass::get(c"NSURL").unwrap();
        let url: *mut objc2::runtime::AnyObject =
            objc2::msg_send![url_cls, URLWithString: &*ns_url_str];
        if !url.is_null() {
            let workspace_cls = objc2::runtime::AnyClass::get(c"NSWorkspace").unwrap();
            let workspace: *mut objc2::runtime::AnyObject =
                objc2::msg_send![workspace_cls, sharedWorkspace];
            let _: bool = objc2::msg_send![workspace, openURL: url];
        }
    }
}

/// Check if dark mode is active. Returns 1 if dark, 0 if light.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_is_dark_mode() -> i64 {
    unsafe {
        // Method 1: NSUserDefaults — works before the window exists and for
        // explicit Dark mode. Returns nil for Auto mode.
        let defaults_cls = objc2::runtime::AnyClass::get(c"NSUserDefaults").unwrap();
        let defaults: *mut objc2::runtime::AnyObject =
            objc2::msg_send![defaults_cls, standardUserDefaults];
        let key = objc2_foundation::NSString::from_str("AppleInterfaceStyle");
        let style: *mut objc2::runtime::AnyObject = objc2::msg_send![defaults, stringForKey: &*key];
        if !style.is_null() {
            let dark_str = objc2_foundation::NSString::from_str("Dark");
            let is_dark: bool = objc2::msg_send![style, isEqualToString: &*dark_str];
            if is_dark {
                return 1;
            }
        }

        // Method 2: NSApp.effectiveAppearance — works once the app is initialized.
        let app_cls = objc2::runtime::AnyClass::get(c"NSApplication").unwrap();
        let app: *mut objc2::runtime::AnyObject = objc2::msg_send![app_cls, sharedApplication];
        let appearance: *mut objc2::runtime::AnyObject = objc2::msg_send![app, effectiveAppearance];
        if !appearance.is_null() {
            let name: *mut objc2::runtime::AnyObject = objc2::msg_send![appearance, name];
            if !name.is_null() {
                let dark_name = objc2_foundation::NSString::from_str("NSAppearanceNameDarkAqua");
                let is_dark: bool = objc2::msg_send![name, isEqualToString: &*dark_name];
                if is_dark {
                    return 1;
                }
            }
        }
        0
    }
}

/// Play a haptic feedback effect (perry/system hapticPlay) via
/// NSHapticFeedbackManager — the Force Touch trackpad actuator. Only
/// fires on hardware with a haptic trackpad; AppKit makes it a silent
/// no-op elsewhere, which matches the API contract.
///
/// Pattern raw values verified against the macOS 26.5 SDK's
/// `AppKit/NSHapticFeedback.h`: Generic=0, Alignment=1, LevelChange=2.
/// PerformanceTime: Default=0, Now=1, DrawCompleted=2.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(type_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    let name = unsafe { str_from_header(type_ptr as *const u8) };
    // Semantic notification types get the stronger LevelChange pattern;
    // everything else (impacts, ticks, directions) maps to Generic.
    let pattern: i64 = match name.as_str() {
        "success" | "warning" | "error" => 2, // NSHapticFeedbackPatternLevelChange
        _ => 0,                               // NSHapticFeedbackPatternGeneric
    };
    unsafe {
        if let Some(mgr_cls) = objc2::runtime::AnyClass::get(c"NSHapticFeedbackManager") {
            let performer: *mut objc2::runtime::AnyObject =
                objc2::msg_send![mgr_cls, defaultPerformer];
            if !performer.is_null() {
                // NSHapticFeedbackPerformanceTimeNow = 1
                let _: () = objc2::msg_send![
                    performer,
                    performFeedbackPattern: pattern,
                    performanceTime: 1i64
                ];
            }
        }
    }
}

/// Set the font family on a Text widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_font_family(handle: i64, family_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    let family = unsafe { str_from_header(family_ptr as *const u8) };
    if let Some(view) = widgets::get_widget(handle) {
        unsafe {
            let tf: &objc2_app_kit::NSTextField =
                &*(objc2::rc::Retained::as_ptr(&view) as *const objc2_app_kit::NSTextField);
            // Get current font size (default 13.0 if none)
            let current_font: Option<objc2::rc::Retained<objc2_app_kit::NSFont>> = tf.font();
            let size = current_font.as_ref().map(|f| f.pointSize()).unwrap_or(13.0);

            let font: objc2::rc::Retained<objc2_app_kit::NSFont> =
                if family == "monospaced" || family == "monospace" {
                    objc2::msg_send![
                        objc2::runtime::AnyClass::get(c"NSFont").unwrap(),
                        monospacedSystemFontOfSize: size as objc2_core_foundation::CGFloat,
                        weight: 0.0 as objc2_core_foundation::CGFloat
                    ]
                } else {
                    let ns_name = objc2_foundation::NSString::from_str(&family);
                    let result: *mut objc2_app_kit::NSFont = objc2::msg_send![
                        objc2::runtime::AnyClass::get(c"NSFont").unwrap(),
                        fontWithName: &*ns_name,
                        size: size as objc2_core_foundation::CGFloat
                    ];
                    if result.is_null() {
                        // Fallback to system font
                        objc2::msg_send![
                            objc2::runtime::AnyClass::get(c"NSFont").unwrap(),
                            systemFontOfSize: size as objc2_core_foundation::CGFloat
                        ]
                    } else {
                        objc2::rc::Retained::retain(result).unwrap()
                    }
                };
            tf.setFont(Some(&font));
            widgets::text::refresh_spacing(handle);
        }
    }
}
