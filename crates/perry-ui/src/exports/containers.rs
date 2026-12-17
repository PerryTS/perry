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
            use $($widgets)::+ as widgets;
            let ops = $crate::navigation::Ops {
                add_child: widgets::add_child,
                remove_child: widgets::remove_child,
                set_hidden: widgets::set_hidden,
            };
            $crate::navigation::create(widgets::zstack::create(), widgets::zstack::create(), ops)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_navstack_push(handle: i64, body_handle: i64, _title_ptr: i64) {
            $crate::navigation::push(handle, body_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_navstack_pop(handle: i64) {
            $crate::navigation::pop(handle);
        }
    };
}
