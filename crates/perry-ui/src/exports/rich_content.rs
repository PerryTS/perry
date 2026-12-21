//! The rich text editor and the tree view.

#[macro_export]
macro_rules! export_rich_content {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_create(width: f64, height: f64, on_change: f64) -> i64 {
            $($widgets)::+::rich_text::create(width, height, on_change)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_set_string(h: i64, t: i64) {
            $($widgets)::+::rich_text::set_string(h, t as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_get_string(h: i64) -> f64 {
            $($widgets)::+::rich_text::get_string(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_set_html(h: i64, html: i64) -> i64 {
            $($widgets)::+::rich_text::set_html(h, html as *const u8)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_get_html(h: i64) -> f64 {
            $($widgets)::+::rich_text::get_html(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_toggle_bold(h: i64) {
            $($widgets)::+::rich_text::toggle_bold(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_toggle_italic(h: i64) {
            $($widgets)::+::rich_text::toggle_italic(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_toggle_underline(h: i64) {
            $($widgets)::+::rich_text::toggle_underline(h)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_node_create(id_ptr: i64, label_ptr: i64) -> i64 {
            let [id, label] =
                [id_ptr, label_ptr].map(|text| unsafe { perry_ffi::copy_string_from_raw(text as *const u8) });
            $crate::tree::create(id, label)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_node_add_child(parent: i64, child: i64) {
            $crate::tree::add_child(parent, child);
        }

        /// `on_select` gets the id of the node.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_view_create(root_node: i64, on_select: f64) -> i64 {
            $($widgets)::+::tree_view::create(root_node, on_select)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_view_expand_all(handle: i64) {
            $($widgets)::+::tree_view::expand_all(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_view_collapse_all(handle: i64) {
            $($widgets)::+::tree_view::collapse_all(handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_view_get_selected_id(handle: i64) -> f64 {
            $($widgets)::+::tree_view::get_selected_id(handle)
        }
    };
}
