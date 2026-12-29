//! What a program gets from a picture of its window.

use perry_codec::base64::{Engine as _, engine::general_purpose::STANDARD};

/// A backend's `perry_ui_screenshot_capture`: a PNG from `malloc` and its length, or null.
pub type Capture = extern "C" fn(*mut usize) -> *mut u8;

pub(crate) fn png(capture: Capture) -> Option<Vec<u8>> {
    let mut len = 0;
    let png = capture(&mut len);
    if png.is_null() {
        return None;
    }
    let copy = unsafe { std::slice::from_raw_parts(png, len) }.to_vec();
    unsafe { libc::free(png.cast()) };
    Some(copy)
}

/// The PNG in base64, as a string of the program. Empty when there is no picture.
pub fn base64(capture: Capture) -> i64 {
    crate::js::raw_string(&STANDARD.encode(png(capture).unwrap_or_default()))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) extern "C" fn no_window(_: *mut usize) -> *mut u8 {
        std::ptr::null_mut()
    }

    pub(crate) extern "C" fn picture(len: *mut usize) -> *mut u8 {
        unsafe {
            *len = 3;
            let png = libc::malloc(3).cast::<u8>();
            png.copy_from_nonoverlapping(b"png".as_ptr(), 3);
            png
        }
    }

    #[test]
    fn the_picture_is_base64_and_a_missing_one_is_empty() {
        let text =
            |capture| unsafe { perry_ffi::copy_string_from_raw(base64(capture) as *const u8) };
        assert_eq!(text(picture), "cG5n");
        assert_eq!(text(no_window), "");
    }
}
