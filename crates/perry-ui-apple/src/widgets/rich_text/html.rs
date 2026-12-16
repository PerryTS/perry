//! Attributed strings as HTML.

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSRange, NSString};

const UTF8: usize = 4; // NSUTF8StringEncoding

fn options() -> Retained<AnyObject> {
    let set = |options: &AnyObject, key: &str, value: &AnyObject| {
        let key = NSString::from_str(key);
        let _: () = unsafe { msg_send![options, setObject: value, forKey: &*key] };
    };
    unsafe {
        let options: Retained<AnyObject> = msg_send![class!(NSMutableDictionary), new];
        // The values of NSDocumentTypeDocumentAttribute, NSHTMLTextDocumentType and
        // NSCharacterEncodingDocumentAttribute.
        set(&options, "DocumentType", &NSString::from_str("NSHTML"));
        let encoding: Retained<AnyObject> =
            msg_send![class!(NSNumber), numberWithUnsignedInteger: UTF8];
        set(&options, "CharacterEncoding", &encoding);
        options
    }
}

/// Only on the main thread, where the system reads HTML with WebKit.
pub(super) fn read(html: &str) -> Option<Retained<AnyObject>> {
    unsafe {
        let html = NSString::from_str(html);
        let data: Option<Retained<AnyObject>> = msg_send![&*html, dataUsingEncoding: UTF8];
        let text: Allocated<AnyObject> = msg_send![class!(NSAttributedString), alloc];
        msg_send![
            text,
            initWithData: &*data?,
            options: &*options(),
            documentAttributes: std::ptr::null_mut::<*mut AnyObject>(),
            error: std::ptr::null_mut::<*mut AnyObject>()
        ]
    }
}

pub(super) fn write(text: &AnyObject) -> Option<String> {
    unsafe {
        let length: usize = msg_send![text, length];
        let data: Option<Retained<AnyObject>> = msg_send![
            text,
            dataFromRange: NSRange::from(0..length),
            documentAttributes: &*options(),
            error: std::ptr::null_mut::<*mut AnyObject>()
        ];
        let html: Allocated<NSString> = msg_send![class!(NSString), alloc];
        let html: Option<Retained<NSString>> =
            msg_send![html, initWithData: &*data?, encoding: UTF8];
        html.map(|html| html.to_string())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_written_as_html() {
        let text = NSString::from_str("señal");
        let attributed: Retained<AnyObject> = unsafe {
            let attributed: Allocated<AnyObject> = msg_send![class!(NSAttributedString), alloc];
            msg_send![attributed, initWithString: &*text]
        };
        let html = write(&attributed).unwrap();
        assert!(html.contains("<body>") && html.contains("señal"), "{html}");
    }
}
