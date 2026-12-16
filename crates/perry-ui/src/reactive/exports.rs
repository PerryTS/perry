//! The functions a program calls for `State` and `forEach`, the same in every backend.

/// Define them in a backend, with a `ready` that registers its
/// [`NativeOps`](crate::reactive::NativeOps) table `$ops`.
///
/// A macro, because `perry-ui` is also inside the runtime archive: functions it exported
/// itself would be defined twice in a program that links both archives.
#[macro_export]
macro_rules! export_state_bindings {
    ($ops:path) => {
        /// Register this backend with `perry_ui::reactive`.
        pub fn ready() {
            $crate::reactive::register_ops(&$ops);
        }

        /// An app calls this before its run loop starts.
        pub fn install_runtime_hooks(show_toast: $crate::reactive::ShowToast) {
            $crate::reactive::install_runtime_hooks(&$ops, show_toast);
        }

        /// `Text(content, id)`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_text_create_with_id(text_ptr: i64, id_ptr: i64) -> i64 {
            unsafe extern "C" {
                fn perry_ui_text_create(text_ptr: i64) -> i64;
            }
            unsafe {
                let handle = perry_ui_text_create(text_ptr);
                $crate::reactive::name_text(handle, id_ptr as *const u8);
                handle
            }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_set_text(id_ptr: i64, value_ptr: i64) {
            ready();
            unsafe {
                $crate::reactive::set_text_by_id(id_ptr as *const u8, value_ptr as *const u8);
            }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_create(initial: f64) -> i64 {
            ready();
            $crate::reactive::state_create(initial)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_get(state_handle: i64) -> f64 {
            $crate::reactive::state_get(state_handle)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_set(state_handle: i64, value: f64) {
            ready();
            $crate::reactive::state_set(state_handle, value);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_on_change(state_handle: i64, callback: f64) {
            $crate::reactive::state_on_change(state_handle, callback);
        }

        /// The text is `{prefix}{value}{suffix}`.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_bind_text_numeric(
            state_handle: i64,
            text_handle: i64,
            prefix_ptr: i64,
            suffix_ptr: i64,
        ) {
            unsafe {
                $crate::reactive::bind_text_numeric(
                    state_handle,
                    text_handle,
                    prefix_ptr as *const u8,
                    suffix_ptr as *const u8,
                )
            };
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_bind_text_template(
            text_handle: i64,
            num_parts: i32,
            types_ptr: i64,
            values_ptr: i64,
        ) {
            unsafe {
                $crate::reactive::bind_text_template(
                    text_handle,
                    num_parts,
                    types_ptr as *const i32,
                    values_ptr as *const i64,
                )
            };
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_bind_slider(state_handle: i64, slider_handle: i64) {
            $crate::reactive::bind_slider(state_handle, slider_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_bind_toggle(state_handle: i64, toggle_handle: i64) {
            $crate::reactive::bind_toggle(state_handle, toggle_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_bind_textfield(state_handle: i64, textfield_handle: i64) {
            ready();
            $crate::reactive::bind_textfield(state_handle, textfield_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_state_bind_visibility(
            state_handle: i64,
            show_handle: i64,
            hide_handle: i64,
        ) {
            ready();
            $crate::reactive::bind_visibility(state_handle, show_handle, hide_handle);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_for_each_init(
            container_handle: i64,
            state_handle: i64,
            render_closure: f64,
        ) {
            ready();
            $crate::reactive::for_each_init(container_handle, state_handle, render_closure);
        }

        /// A `forEach` over a `State<T[]>` that keeps the widgets of the keys that stay.
        #[unsafe(no_mangle)]
        pub extern "C" fn perry_ui_for_each_keyed_init(
            container_handle: i64,
            state_handle: i64,
            key_closure: f64,
            render_closure: f64,
        ) {
            ready();
            $crate::reactive::for_each_keyed_init(
                container_handle,
                state_handle,
                key_closure,
                render_closure,
            );
        }
    };
}
