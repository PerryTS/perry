//! What a program gets from a picture of its window.

use perry_base64::{engine::general_purpose::STANDARD, Engine as _};

/// A backend's `perry_ui_screenshot_capture`: a PNG from `malloc` and its length, or null.
pub type Capture = extern "C" fn(*mut usize) -> *mut u8;

/// The PNG in base64, as a string of the program. Empty when there is no picture.
pub fn base64(capture: Capture) -> i64 {
    let mut len = 0;
    let png = capture(&mut len);
    if png.is_null() {
        return crate::js::raw_string("");
    }
    let encoded = STANDARD.encode(unsafe { std::slice::from_raw_parts(png, len) });
    unsafe { libc::free(png.cast()) };
    crate::js::raw_string(&encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn no_window(_: *mut usize) -> *mut u8 {
        std::ptr::null_mut()
    }

    extern "C" fn picture(len: *mut usize) -> *mut u8 {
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
