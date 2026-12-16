use objc2::msg_send;
use objc2::rc::Retained;
use objc2_foundation::NSString;

/// Read the current text from the system clipboard (UIPasteboard).
/// Returns a NaN-boxed string (f64) or TAG_UNDEFINED if empty.
pub fn read() -> f64 {
    unsafe {
        let pasteboard: *const objc2::runtime::AnyObject = msg_send![
            objc2::runtime::AnyClass::get(c"UIPasteboard").unwrap(),
            generalPasteboard
        ];
        let text: Option<Retained<NSString>> = msg_send![pasteboard, string];
        perry_ui::js::optional_string(text.map(|text| text.to_string()).as_deref())
    }
}

use perry_ffi::copy_string_from_raw as str_from_header;

/// Write text to the system clipboard (UIPasteboard).
pub fn write(text_ptr: *const u8) {
    let text = unsafe { str_from_header(text_ptr) };
    unsafe {
        let pasteboard: *const objc2::runtime::AnyObject = msg_send![
            objc2::runtime::AnyClass::get(c"UIPasteboard").unwrap(),
            generalPasteboard
        ];
        let ns_string = NSString::from_str(&text);
        let _: () = msg_send![pasteboard, setString: &*ns_string];
    }
}
