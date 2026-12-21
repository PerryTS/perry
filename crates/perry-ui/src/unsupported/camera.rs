//! No camera.

#[macro_export]
macro_rules! export_unsupported_camera {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_create() -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_start(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_stop(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_freeze(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_unfreeze(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_sample_color(_x: f64, _y: f64) -> f64 {
            -1.0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_camera_set_on_tap(_handle: i64, _callback: f64) {}
    };
}
