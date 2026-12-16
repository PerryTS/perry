//! Drag and drop between widgets and other applications.

#[macro_export]
macro_rules! export_drag_drop {
    ($($module:ident)::+) => {
        /// `callback` gets `{ text?, files?, urls? }`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_on_drop(widget: i64, callback: f64) {
            $($module)::+::on_drop(widget, callback);
        }

        /// `provider` returns the text when a drag begins.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_drag_text(widget: i64, provider: f64) {
            $($module)::+::offer(widget, $crate::drag_drop::Offer::Text, provider);
        }

        /// `provider` returns the absolute path of a file.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_drag_file(widget: i64, provider: f64) {
            $($module)::+::offer(widget, $crate::drag_drop::Offer::File, provider);
        }

        /// `provider` returns a web address.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_drag_url(widget: i64, provider: f64) {
            $($module)::+::offer(widget, $crate::drag_drop::Offer::Url, provider);
        }
    };
}
