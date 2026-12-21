//! The wheel picker.

#[macro_export]
macro_rules! export_wheel_picker {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_wheel_picker_create(on_change: f64) -> i64 {
            $($module)::+::create(on_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_wheel_picker_add_item(handle: i64, title_ptr: i64) {
            $($module)::+::add_item(handle, title_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_wheel_picker_set_selected(handle: i64, index: i64) {
            $($module)::+::set_selected(handle, index);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_wheel_picker_get_selected(handle: i64) -> i64 {
            $($module)::+::get_selected(handle)
        }
    };
}
