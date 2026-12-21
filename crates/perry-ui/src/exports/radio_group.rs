//! The radio group.

/// Only the web has radio buttons. A radio group takes the same items and reports the same
/// index as a Picker, so here it is one.
#[macro_export]
macro_rules! export_radio_group {
    () => {
        unsafe extern "C" {
            #[link_name = "perry_ui_picker_create"]
            safe fn picker_create(on_change: f64) -> i64;
            #[link_name = "perry_ui_picker_add_item"]
            safe fn picker_add_item(handle: i64, title_ptr: i64);
            #[link_name = "perry_ui_picker_set_selected"]
            safe fn picker_set_selected(handle: i64, index: i64);
            #[link_name = "perry_ui_picker_get_selected"]
            safe fn picker_get_selected(handle: i64) -> i64;
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_radio_group_create(on_change: f64) -> i64 {
            picker_create(on_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_radio_group_add_item(handle: i64, title_ptr: i64) {
            picker_add_item(handle, title_ptr);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_radio_group_set_selected(handle: i64, index: i64) {
            picker_set_selected(handle, index);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_radio_group_get_selected(handle: i64) -> i64 {
            picker_get_selected(handle)
        }
    };
}
