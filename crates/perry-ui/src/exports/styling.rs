//! How a widget looks, and how it moves.

#[macro_export]
macro_rules! export_styling {
    ($($widgets:ident)::+) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_background_color(
            handle: i64,
            r: f64,
            g: f64,
            b: f64,
            a: f64,
        ) {
            $($widgets)::+::set_background_color(handle, r, g, b, a);
        }

        /// `direction` 0 goes from top to bottom and 1 from left to right.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_background_gradient(
            handle: i64,
            r1: f64,
            g1: f64,
            b1: f64,
            a1: f64,
            r2: f64,
            g2: f64,
            b2: f64,
            a2: f64,
            direction: f64,
        ) {
            $($widgets)::+::set_background_gradient(
                handle,
                $crate::style::Gradient {
                    from: [r1, g1, b1, a1],
                    to: [r2, g2, b2, a2],
                    direction,
                },
            );
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_border_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
            $($widgets)::+::set_border_color(handle, r, g, b, a);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_border_width(handle: i64, width: f64) {
            $($widgets)::+::set_border_width(handle, width);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_corner_radius(handle: i64, radius: f64) {
            $($widgets)::+::set_corner_radius(handle, radius);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_control_size(handle: i64, size: i64) {
            $($widgets)::+::set_control_size(handle, $crate::ControlSize::from(size));
        }

        /// From 0, invisible, to 1.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_opacity(handle: i64, alpha: f64) {
            $($widgets)::+::set_opacity(handle, alpha);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_enabled(handle: i64, enabled: i64) {
            $($widgets)::+::set_enabled(handle, enabled != 0);
        }

        /// With a low `priority` the widget stretches; with a high one it keeps its own size.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_hugging(handle: i64, priority: f64) {
            $($widgets)::+::set_hugging_priority(handle, priority);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_animate_opacity(handle: i64, target: f64, duration_secs: f64) {
            $($widgets)::+::animate_opacity(handle, target, duration_secs);
        }

        /// The widget moves by `dx` and `dy`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_animate_position(
            handle: i64,
            dx: f64,
            dy: f64,
            duration_secs: f64,
        ) {
            $($widgets)::+::animate_position(handle, dx, dy, duration_secs);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_reorder_child(
            parent_handle: i64,
            from_index: f64,
            to_index: f64,
        ) {
            $($widgets)::+::reorder_child($crate::navigation::host(parent_handle), from_index as i64, to_index as i64);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_double_click(handle: i64, callback: f64) {
            $($widgets)::+::set_on_double_click(handle, callback);
        }

        /// A positive `offset_y` moves the shadow down.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_shadow(
            handle: i64,
            r: f64,
            g: f64,
            b: f64,
            a: f64,
            blur: f64,
            offset_x: f64,
            offset_y: f64,
        ) {
            $($widgets)::+::set_shadow(
                handle,
                $crate::style::Shadow {
                    color: [r, g, b, a],
                    blur,
                    offset_x,
                    offset_y,
                },
            );
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_click(handle: i64, callback: f64) {
            $($widgets)::+::set_on_click(handle, callback);
        }

        /// Touch screens have no hover.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_on_hover(handle: i64, callback: f64) {
            $($widgets)::+::set_on_hover(handle, callback);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_widget_set_tooltip(handle: i64, text_ptr: i64) {
            let text = unsafe { perry_ffi::copy_string_from_raw(text_ptr as *const u8) };
            $($widgets)::+::set_tooltip(handle, &text);
        }
    };
}
