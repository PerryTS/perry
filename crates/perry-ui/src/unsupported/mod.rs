//! Answers for the APIs a system does not have. The compiler emits the same calls for
//! every target, so a program that uses one still has to link.
//!
//! Each file defines one group of exports as a macro, which a backend without that API
//! calls: `perry-ui` is also inside the runtime archive, so a function it exported itself
//! would be defined twice in a program that links both archives.

mod accessibility;
mod app_group;
mod app_lifecycle;
mod back_button;
mod background;
mod camera;
mod chart;
mod command_palette;
mod dates;
mod deep_links;
mod frame_split;
mod image_gallery;
mod keyboard;
mod lazy_refresh;
mod lazy_scroll_end;
mod location_and_photos;
mod macos_only;
mod main_window;
mod menu_bar;
mod network;
mod notifications;
mod os_version;
mod pdf_view;
mod pointer;
mod qrcode;
mod rich_content;
mod safe_area;
mod scroll_refresh;
mod share;
mod sheet;
mod tab_bar;
mod table;
mod toolbar;
mod tray;
mod vbox;
mod webview;
mod window_controls;
mod windows;

pub use location_and_photos::{no_images, refuse};
pub use network::assume_connected;

use std::ffi::{c_char, CStr};

use perry_ffi::{call_value, JsThis, JsValue, TransientRootScope};

/// Say once per program that `function` does nothing here.
pub fn warn(function: &'static CStr, reason: &'static CStr) {
    // Reached by its C name because a backend and the runtime can be built with different
    // features, which gives the Rust function a different symbol in each.
    unsafe extern "C" {
        fn perry_stub_warn_ffi(name: *const c_char, reason: *const c_char, issue: *const c_char);
    }
    unsafe { perry_stub_warn_ffi(function.as_ptr(), reason.as_ptr(), std::ptr::null()) };
}

/// Call `callback` with the arguments `answer` allocates. An omitted callback gets nothing.
fn reply<const N: usize>(callback: f64, answer: impl FnOnce() -> [JsValue; N]) {
    if JsValue::from_bits(callback.to_bits()).is_undefined() {
        return;
    }
    let roots = TransientRootScope::enter();
    let callback = roots.root_nanbox(callback);
    let arguments = answer().map(|value| f64::from_bits(value.bits()));
    unsafe { call_value(callback.get(), JsThis::UNDEFINED, &arguments) };
}

fn string(text: &str) -> JsValue {
    JsValue::from_string_ptr(perry_ffi::alloc_string(text).as_raw())
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_ffi::{alloc_closure, js_array_length, ArrayHeader, ClosureHeader};
    use std::cell::RefCell;

    thread_local! {
        static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn callback(info: &'static perry_ffi::JsFunctionInfo) -> f64 {
        f64::from_bits(JsValue::from_object_ptr(alloc_closure(info, 0)).bits())
    }

    fn see(text: String) -> f64 {
        SEEN.with(|seen| seen.borrow_mut().push(text));
        0.0
    }

    fn text(value: f64) -> String {
        JsValue::from_bits(value.to_bits())
            .to_owned_string()
            .unwrap()
    }

    unsafe extern "C" fn status(
        _: *const ClosureHeader,
        _: JsThis,
        connected: f64,
        kind: f64,
    ) -> f64 {
        let connected = connected.to_bits() == JsValue::TRUE.bits();
        see(format!("{connected} {}", text(kind)))
    }

    unsafe extern "C" fn error(_: *const ClosureHeader, _: JsThis, message: f64) -> f64 {
        see(text(message))
    }

    unsafe extern "C" fn images(_: *const ClosureHeader, _: JsThis, list: f64) -> f64 {
        let array = (list.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader;
        see(format!("{} images", unsafe { js_array_length(array) }))
    }

    #[test]
    fn each_callback_gets_its_answer_and_an_omitted_one_gets_nothing() {
        assume_connected(callback(perry_ffi::js_function_info!(status, 2)));
        refuse(callback(perry_ffi::js_function_info!(error, 1)));
        no_images(callback(perry_ffi::js_function_info!(images, 1)));
        refuse(f64::from_bits(JsValue::UNDEFINED.bits()));
        assert_eq!(
            SEEN.with(|seen| seen.take()),
            ["true unknown", "unsupported-platform", "0 images"]
        );
    }
}
