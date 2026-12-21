//! Geolocation and the image picker.

use super::{reply, string};
use perry_ffi::{js_array_alloc, JsValue};

/// Tell an error or permission callback that the system has no such service.
pub fn refuse(callback: f64) {
    reply(callback, || [string("unsupported-platform")]);
}

/// Give an image picker's callback an empty array.
pub fn no_images(callback: f64) {
    reply(callback, || {
        [JsValue::from_object_ptr(unsafe { js_array_alloc(0) })]
    });
}

/// Every request is refused, a watch never reports, and the picker returns no images.
#[macro_export]
macro_rules! export_unsupported_location_and_photos {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_geolocation_get_current(_on_success: f64, on_error: f64) {
            $crate::unsupported::refuse(on_error);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_geolocation_watch(_callback: f64) -> f64 {
            0.0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_geolocation_stop_watch(_id: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_geolocation_request_permission(callback: f64) {
            $crate::unsupported::refuse(callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_system_image_picker_pick(
            _max_count: f64,
            _allow_multiple: f64,
            callback: f64,
        ) {
            $crate::unsupported::no_images(callback);
        }
    };
}
