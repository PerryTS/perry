//! How a stack lays its children out.

#[macro_export]
macro_rules! export_stack {
    ($($widgets:ident)::+) => {
        /// A value of `NSLayoutAttribute`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_stack_set_alignment(handle: i64, alignment: f64) {
            $($widgets)::+::set_alignment(handle, alignment as i64);
        }

        /// A value of `UIStackViewDistribution`: 0 fills and 1 fills equally.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_stack_set_distribution(handle: i64, distribution: f64) {
            $($widgets)::+::set_distribution(handle, distribution as i64);
        }

        /// Whether a hidden child leaves its space to the others.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_stack_set_detaches_hidden(handle: i64, detaches: i64) {
            $($widgets)::+::set_detaches_hidden(handle, detaches != 0);
        }
    };
}
