//! Core widget constructors: app/text/button/stack/state/spacer/divider/
//! textfield/toggle/slider. Originally `lib.rs` lines 239-343 plus the
//! "Phase 4: Advanced Reactive UI" follow-ons.

use crate::{app, catch_panic, catch_panic_void, state, widgets};

// =============================================================================
// FFI exports — identical signatures to perry-ui-macos and perry-ui-ios
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_create(title_ptr: i64, width: f64, height: f64) -> i64 {
    app::app_create(title_ptr as *const u8, width, height)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_body(app_handle: i64, root_handle: i64) {
    app::app_set_body(app_handle, root_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_run(app_handle: i64) {
    app::app_run(app_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_create(text_ptr: i64) -> i64 {
    catch_panic("perry_ui_text_create", || {
        widgets::text::create(text_ptr as *const u8)
    })
}

/// A caption that also names `field` for a screen reader.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_label_create(text_ptr: i64, field: i64) -> i64 {
    catch_panic("perry_ui_label_create", || {
        let handle = widgets::text::create(text_ptr as *const u8);
        widgets::set_label_for(handle, field);
        handle
    })
}

/// Set the name a screen reader announces.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(handle: i64, text_ptr: i64) {
    catch_panic_void("perry_ui_widget_set_accessibility_label", || {
        let text = unsafe { app::str_from_header(text_ptr as *const u8) };
        widgets::accessibility::set_label(handle, &text);
    });
}

/// Set the role a screen reader reports; a name outside the documented set is ignored.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_role(handle: i64, role_ptr: i64) {
    catch_panic_void("perry_ui_widget_set_accessibility_role", || {
        let role = unsafe { app::str_from_header(role_ptr as *const u8) };
        widgets::accessibility::set_role(handle, &role);
    });
}

/// Set the value a screen reader reads for a control.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_value(handle: i64, text_ptr: i64) {
    catch_panic_void("perry_ui_widget_set_accessibility_value", || {
        let text = unsafe { app::str_from_header(text_ptr as *const u8) };
        widgets::accessibility::set_value(handle, &text);
    });
}

/// Set the hint a screen reader reads after the name.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_hint(handle: i64, text_ptr: i64) {
    catch_panic_void("perry_ui_widget_set_accessibility_hint", || {
        let text = unsafe { app::str_from_header(text_ptr as *const u8) };
        widgets::accessibility::set_hint(handle, &text);
    });
}

/// Set the identifier UI automation finds a widget by.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_identifier(handle: i64, id_ptr: i64) {
    catch_panic_void("perry_ui_widget_set_accessibility_identifier", || {
        let id = unsafe { app::str_from_header(id_ptr as *const u8) };
        widgets::accessibility::set_identifier(handle, &id);
    });
}

/// Hide (1) or show (0) a widget for screen readers only.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_hidden(handle: i64, hidden: i64) {
    catch_panic_void("perry_ui_widget_set_accessibility_hidden", || {
        widgets::accessibility::set_hidden(handle, hidden != 0);
    });
}

/// Have the screen reader speak `text`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_accessibility_announce(text_ptr: i64) {
    catch_panic_void("perry_ui_accessibility_announce", || {
        let text = unsafe { app::str_from_header(text_ptr as *const u8) };
        widgets::accessibility::announce(&text);
    });
}

/// `Text(content, id)` — create + register for `setText(id, value)`.
/// Other platforms export this; Android was missing it, so dlopen of apps
/// that use reactive Text ids failed with:
/// `cannot locate symbol "perry_ui_text_create_with_id"`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_create_with_id(text_ptr: i64, id_ptr: i64) -> i64 {
    catch_panic("perry_ui_text_create_with_id", || {
        let handle = widgets::text::create(text_ptr as *const u8);
        if id_ptr != 0 {
            let id = unsafe { app::str_from_header(id_ptr as *const u8) };
            widgets::text_registry::register_text_id_handler(handle, id.as_ptr(), id.len());
        }
        handle
    })
}

/// Direct `setText(id, value)` entry for the `import { setText }` surface.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_set_text(id_ptr: i64, value_ptr: i64) {
    if id_ptr == 0 {
        return;
    }
    catch_panic_void("perry_ui_set_text", || {
        let id = unsafe { app::str_from_header(id_ptr as *const u8) };
        let val = if value_ptr == 0 {
            ""
        } else {
            unsafe { &app::str_from_header(value_ptr as *const u8) }
        };
        widgets::text_registry::set_text_handler(id.as_ptr(), id.len(), val.as_ptr(), val.len());
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_create(label_ptr: i64, on_press: f64) -> i64 {
    catch_panic("perry_ui_button_create", || {
        widgets::button::create(label_ptr as *const u8, on_press)
    })
}

/// A Link is its text; a tap opens its URL.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_link_create(text_ptr: i64, href_ptr: i64) -> i64 {
    catch_panic("perry_ui_link_create", || {
        let href = unsafe { app::str_from_header(href_ptr as *const u8) };
        let handle = widgets::text::create(text_ptr as *const u8);
        let open = perry_ui::link::open_link_callback(href, super::perry_system_open_url);
        widgets::set_on_click(handle, open);
        handle
    })
}
/// The router follows the browser's location and history, which exist on the web target
/// only: here navigation does nothing, no change is ever reported, and the path is "".
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_router_navigate(_path_ptr: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_router_on_change(_callback: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_router_current_path() -> i64 {
    perry_ffi::alloc_string("").as_raw() as i64
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vstack_create(spacing: f64) -> i64 {
    catch_panic("perry_ui_vstack_create", || {
        widgets::vstack::create(spacing)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_hstack_create(spacing: f64) -> i64 {
    catch_panic("perry_ui_hstack_create", || {
        widgets::hstack::create(spacing)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_child(parent_handle: i64, child_handle: i64) {
    catch_panic_void("perry_ui_widget_add_child", || {
        widgets::add_child(parent_handle, child_handle)
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_state_create(initial: f64) -> i64 {
    state::state_create(initial)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_state_get(state_handle: i64) -> f64 {
    state::state_get(state_handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_state_set(state_handle: i64, value: f64) {
    state::state_set(state_handle, value);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_state_bind_text_numeric(
    state_handle: i64,
    text_handle: i64,
    prefix_ptr: i64,
    suffix_ptr: i64,
) {
    state::bind_text_numeric(
        state_handle,
        text_handle,
        prefix_ptr as *const u8,
        suffix_ptr as *const u8,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_spacer_create() -> i64 {
    widgets::spacer::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_divider_create() -> i64 {
    widgets::divider::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_create(placeholder_ptr: i64, on_change: f64) -> i64 {
    widgets::textfield::create(placeholder_ptr as *const u8, on_change)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toggle_create(label_ptr: i64, on_change: f64) -> i64 {
    widgets::toggle::create(label_ptr as *const u8, on_change)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_slider_create(min: f64, max: f64, on_change: f64) -> i64 {
    // Codegen emits 3-arg `Slider(min, max, onChange)`; default initial=min.
    widgets::slider::create(min, max, min, on_change)
}

// =============================================================================
// Phase 4: Advanced Reactive UI
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_state_bind_slider(state_handle: i64, slider_handle: i64) {
    state::bind_slider(state_handle, slider_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_state_bind_toggle(state_handle: i64, toggle_handle: i64) {
    state::bind_toggle(state_handle, toggle_handle);
}

/// Set an existing Toggle's on/off state (issue #5076). `on` is 0 for
/// off, non-zero for on.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_toggle_set_state(handle: i64, on: i64) {
    widgets::toggle::set_state(handle, on);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_state_bind_text_template(
    text_handle: i64,
    num_parts: i32,
    types_ptr: i64,
    values_ptr: i64,
) {
    state::bind_text_template(
        text_handle,
        num_parts,
        types_ptr as *const i32,
        values_ptr as *const i64,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_state_bind_visibility(
    state_handle: i64,
    show_handle: i64,
    hide_handle: i64,
) {
    state::bind_visibility(state_handle, show_handle, hide_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_set_widget_hidden(handle: i64, hidden: i64) {
    widgets::set_hidden(handle, hidden != 0);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_for_each_init(
    container_handle: i64,
    state_handle: i64,
    render_closure: f64,
) {
    state::for_each_init(container_handle, state_handle, render_closure);
}

/// Initialize a keyed ForEach list binding over a `State<T[]>`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_for_each_keyed_init(
    container_handle: i64,
    state_handle: i64,
    key_closure: f64,
    render_closure: f64,
) {
    state::for_each_keyed_init(container_handle, state_handle, key_closure, render_closure);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_clear_children(handle: i64) {
    widgets::clear_children(handle);
}
