//! Two panes with a divider that moves.

#[macro_export]
macro_rules! export_splitview {
    ($($module:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_splitview_create() -> i64 {
            $($module)::+::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_splitview_add_child(parent_handle: i64, child_handle: i64) {
            $($module)::+::add_child(parent_handle, child_handle);
        }
    };
}
