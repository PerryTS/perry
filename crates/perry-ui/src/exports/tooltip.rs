//! Rich tooltips.

#[macro_export]
macro_rules! export_rich_tooltip {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_rich_tooltip(
            handle: i64,
            content: i64,
            hover_delay_ms: f64,
        ) {
            let first = $crate::tooltip::set(handle, content, hover_delay_ms);
            $($widgets)::+::rich_tooltip::watch(handle, first);
        }
    };
}
