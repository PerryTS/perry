//! Dates and combo boxes.

#[macro_export]
macro_rules! export_pickers {
    ($($widgets:ident)::+) => {
        /// `month` is 1-based. `on_change` gets the date as `yyyy-MM-dd`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_calendar_create(year: i64, month: i64, on_change: f64) -> i64 {
            $($widgets)::+::calendar::create(year, month, on_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_calendar_set_date(h: i64, y: i64, m: i64, d: i64) {
            $($widgets)::+::calendar::set_date(h, y, m, d)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_calendar_get_selected_date(h: i64) -> f64 {
            $($widgets)::+::calendar::get_selected_date(h)
        }

        /// `month` is 1-based. `on_change` gets the date as `yyyy-MM-dd`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_date_picker_create(year: i64, month: i64, on_change: f64) -> i64 {
            $($widgets)::+::date_picker::create(year, month, on_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_date_picker_set_date(h: i64, y: i64, m: i64, d: i64) {
            $($widgets)::+::date_picker::set_date(h, y, m, d)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_date_picker_get_selected_date(h: i64) -> f64 {
            $($widgets)::+::date_picker::get_selected_date(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_combobox_create(initial_ptr: i64, on_change: f64) -> i64 {
            $($widgets)::+::combobox::create(initial_ptr as *const u8, on_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_combobox_add_item(handle: i64, value_ptr: i64) {
            $($widgets)::+::combobox::add_item(handle, value_ptr as *const u8);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_combobox_set_value(handle: i64, value_ptr: i64) {
            $($widgets)::+::combobox::set_value(handle, value_ptr as *const u8);
        }

        /// Also the text the user typed that is not an item.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_combobox_get_value(handle: i64) -> f64 {
            $($widgets)::+::combobox::get_value(handle)
        }
    };
}
