//! Spacing, stacks of layers and navigation.

#[macro_export]
macro_rules! export_containers {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_spacer_create() -> i64 {
            $($widgets)::+::spacer::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_divider_create() -> i64 {
            $($widgets)::+::divider::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_zstack_create() -> i64 {
            $($widgets)::+::zstack::create()
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_navstack_create() -> i64 {
            $($widgets)::+::navstack::create(std::ptr::null(), 0)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_navstack_push(handle: i64, title_ptr: i64, body_handle: i64) {
            $($widgets)::+::navstack::push(handle, title_ptr as *const u8, body_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_navstack_pop(handle: i64) {
            $($widgets)::+::navstack::pop(handle);
        }
    };
}
