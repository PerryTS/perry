//! No rich text editor and no tree view.

#[macro_export]
macro_rules! export_unsupported_rich_content {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_create(_w: f64, _h: f64, _cb: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_get_html(_h: i64) -> f64 {
            f64::from_bits(0x7FFC_0000_0000_0001)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_get_string(_h: i64) -> f64 {
            f64::from_bits(0x7FFC_0000_0000_0001)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_set_html(_h: i64, _html: i64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_set_string(_h: i64, _t: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_toggle_bold(_h: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_toggle_italic(_h: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_rich_text_toggle_underline(_h: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_node_add_child(_parent: i64, _child: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_node_create(_id_ptr: i64, _label_ptr: i64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_view_collapse_all(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_view_create(_root: i64, _on_select: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_view_expand_all(_handle: i64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_tree_view_get_selected_id(_handle: i64) -> f64 {
            f64::from_bits(0x7FFC_0000_0000_0001)
        }
    };
}
