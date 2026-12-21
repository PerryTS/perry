//! PDF viewer: `PDFView` from PDFKit, reached by class name so that this crate
//! does not link the framework. The program does.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSString;

use super::NativeView;
use perry_ffi::copy_string_from_raw as str_from_header;

/// `kPDFDisplaySinglePageContinuous`.
const SINGLE_PAGE_CONTINUOUS: isize = 1;

/// Returns 0 if PDFKit is not loaded.
pub fn create(width: f64, height: f64) -> i64 {
    unsafe {
        let Some(cls) = AnyClass::get(c"PDFView") else {
            return 0;
        };
        let alloc: *mut AnyObject = msg_send![cls, alloc];
        let frame = super::frame(width.max(40.0), height.max(40.0));
        let raw: *mut AnyObject = msg_send![alloc, initWithFrame: frame];
        let view: Retained<AnyObject> = match Retained::from_raw(raw) {
            Some(r) => r,
            None => return 0,
        };
        let _: () = msg_send![&*view, setDisplayMode: SINGLE_PAGE_CONTINUOUS];
        let _: () = msg_send![&*view, setAutoScales: true];
        super::register_widget(Retained::cast_unchecked::<NativeView>(view))
    }
}

pub fn load_file(handle: i64, path_ptr: *const u8) -> bool {
    let path = unsafe { str_from_header(path_ptr) };
    if path.is_empty() {
        return false;
    }
    let Some(view) = super::get_widget(handle) else {
        return false;
    };
    unsafe {
        let Some(url_cls) = AnyClass::get(c"NSURL") else {
            return false;
        };
        let ns_path = NSString::from_str(&crate::assets::resolve(&path));
        let url: *mut AnyObject = msg_send![url_cls, fileURLWithPath: &*ns_path];
        if url.is_null() {
            return false;
        }
        let Some(doc_cls) = AnyClass::get(c"PDFDocument") else {
            return false;
        };
        let alloc: *mut AnyObject = msg_send![doc_cls, alloc];
        let doc: *mut AnyObject = msg_send![alloc, initWithURL: url];
        if doc.is_null() {
            return false;
        }
        let _: () = msg_send![&*view, setDocument: doc];
        true
    }
}

pub fn get_page_count(handle: i64) -> i64 {
    let Some(view) = super::get_widget(handle) else {
        return 0;
    };
    unsafe {
        let doc: *mut AnyObject = msg_send![&*view, document];
        if doc.is_null() {
            return 0;
        }
        let count: usize = msg_send![doc, pageCount];
        count as i64
    }
}

/// Jump to a 0-based page. An index out of range does nothing.
pub fn go_to_page(handle: i64, page_index: i64) {
    if page_index < 0 {
        return;
    }
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    unsafe {
        let doc: *mut AnyObject = msg_send![&*view, document];
        if doc.is_null() {
            return;
        }
        let count: usize = msg_send![doc, pageCount];
        if (page_index as usize) >= count {
            return;
        }
        let page: *mut AnyObject = msg_send![doc, pageAtIndex: page_index as usize];
        if page.is_null() {
            return;
        }
        let _: () = msg_send![&*view, goToPage: page];
    }
}

/// The 0-based index of the page on screen, -1 without a document.
pub fn get_current_page(handle: i64) -> i64 {
    let Some(view) = super::get_widget(handle) else {
        return -1;
    };
    unsafe {
        let doc: *mut AnyObject = msg_send![&*view, document];
        if doc.is_null() {
            return -1;
        }
        let cur: *mut AnyObject = msg_send![&*view, currentPage];
        if cur.is_null() {
            return -1;
        }
        let idx: i64 = msg_send![doc, indexForPage: cur];
        idx
    }
}

pub fn set_scale(handle: i64, scale: f64) {
    let Some(view) = super::get_widget(handle) else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*view, setScaleFactor: scale.max(0.1)];
    }
}
