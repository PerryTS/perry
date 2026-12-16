//! The size of a widget and the children it holds.

#[macro_export]
macro_rules! export_layout {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_add_child(parent_handle: i64, child_handle: i64) {
            $($module)::+::add_child($crate::navigation::host(parent_handle), child_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_add_child_at(parent_handle: i64, child_handle: i64, index: f64) {
            $($module)::+::add_child_at($crate::navigation::host(parent_handle), child_handle, index as i64);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_remove_child(parent_handle: i64, child_handle: i64) {
            use $crate::navigation;
            if !navigation::remove(parent_handle, child_handle) {
                $($module)::+::remove_child(navigation::host(parent_handle), child_handle);
            }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_clear_children(handle: i64) {
            $($module)::+::clear_children($crate::navigation::clear(handle));
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_width(handle: i64, width: f64) {
            $($module)::+::set_width(handle, width);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_height(handle: i64, height: f64) {
            $($module)::+::set_height(handle, height);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_match_parent_width(handle: i64) {
            $($module)::+::match_parent_width(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_match_parent_height(handle: i64) {
            $($module)::+::match_parent_height(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_edge_insets(handle: i64, top: f64, left: f64, bottom: f64, right: f64) {
            $($module)::+::set_edge_insets(handle, top, left, bottom, right);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_set_widget_hidden(handle: i64, hidden: i64) {
            $($module)::+::set_hidden(handle, hidden != 0);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_vstack_create(spacing: f64) -> i64 {
            $($module)::+::vstack::create(spacing)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_vstack_create_with_insets(spacing: f64, top: f64, left: f64, bottom: f64, right: f64) -> i64 {
            $($module)::+::vstack::create_with_insets(spacing, top, left, bottom, right)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_hstack_create(spacing: f64) -> i64 {
            $($module)::+::hstack::create(spacing)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_hstack_create_with_insets(spacing: f64, top: f64, left: f64, bottom: f64, right: f64) -> i64 {
            $($module)::+::hstack::create_with_insets(spacing, top, left, bottom, right)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_set_wraps(handle: i64, max_width: f64) {
            $($module)::+::text::set_wraps(handle, max_width);
        }
    };
}
