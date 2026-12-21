//! The camera preview.

#[macro_export]
macro_rules! export_camera {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_create() -> i64 {
            $($module)::+::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_start(handle: i64) {
            $($module)::+::start(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_stop(handle: i64) {
            $($module)::+::stop(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_freeze(handle: i64) {
            $($module)::+::freeze(handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_unfreeze(handle: i64) {
            $($module)::+::unfreeze(handle)
        }

        /// The colour under the point as `r * 65536 + g * 256 + b`, or -1 without a picture.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_sample_color(x: f64, y: f64) -> f64 {
            $($module)::+::sample_color(x, y)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_set_on_tap(handle: i64, callback: f64) {
            $($module)::+::set_on_tap(handle, callback)
        }
    };
}
