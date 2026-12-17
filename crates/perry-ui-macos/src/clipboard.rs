use objc2::msg_send;
use objc2::rc::Retained;
use objc2_app_kit::NSPasteboard;
use objc2_foundation::NSString;

/// Read the current text from the system clipboard.
/// Returns a NaN-boxed string (f64) or TAG_UNDEFINED if empty.
pub fn read() -> f64 {
    unsafe {
        let pasteboard = NSPasteboard::generalPasteboard();
        let ns_type = NSString::from_str("public.utf8-plain-text");
        let result: Option<Retained<NSString>> = msg_send![&*pasteboard, stringForType: &*ns_type];
        perry_ui::js::optional_string(result.map(|text| text.to_string()).as_deref())
    }
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Write text to the system clipboard.
pub fn write(text_ptr: *const u8) {
    let text = unsafe { str_from_header(text_ptr) };
    unsafe {
        let pasteboard = NSPasteboard::generalPasteboard();
        pasteboard.clearContents();
        let ns_type = NSString::from_str("public.utf8-plain-text");
        let ns_string = NSString::from_str(&text);
        let types = objc2_foundation::NSArray::from_retained_slice(&[ns_type]);
        pasteboard.declareTypes_owner(&types, None);
        let _: bool = msg_send![&*pasteboard, setString: &*ns_string, forType: &*objc2_foundation::NSString::from_str("public.utf8-plain-text")];
    }
}
