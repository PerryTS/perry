//! The wheel picker of a system without one: its ordinary picker.

#[macro_export]
macro_rules! export_wheel_picker_as_picker {
    ($($picker:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_wheel_picker_create(on_change: f64) -> i64 {
            $($picker)::+::create(std::ptr::null(), on_change, 0)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_wheel_picker_add_item(handle: i64, title_ptr: i64) {
            $($picker)::+::add_item(handle, title_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_wheel_picker_set_selected(handle: i64, index: i64) {
            $($picker)::+::set_selected(handle, index);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_wheel_picker_get_selected(handle: i64) -> i64 {
            $($picker)::+::get_selected(handle)
        }
    };
}
