//! No split whose left side has a fixed width, which only iOS, tvOS and visionOS have.

#[macro_export]
macro_rules! export_unsupported_frame_split {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_frame_split_create(_left_width: f64) -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_frame_split_add_child(_parent: i64, _child: i64) {}
    };
}
