//! No vertical box with slots, which only iOS, tvOS and visionOS have.

#[macro_export]
macro_rules! export_unsupported_vbox {
    () => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_vbox_create() -> i64 {
            0
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_vbox_add_child(_parent: i64, _child: i64, _slot: f64) {}

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_vbox_finalize(_parent: i64) {}
    };
}
