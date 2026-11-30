use gtk4::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;

use crate::widgets;

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_string_from_bytes(ptr: *const u8, len: i64) -> *const u8;
    fn js_nanbox_string(ptr: i64) -> f64;
    fn js_get_string_pointer_unified(value: f64) -> *const u8;
}

struct StateEntry {
    value: f64,
}

struct TextBinding {
    text_handle: i64,
    prefix: String,
    suffix: String,
}

struct SliderBinding {
    slider_handle: i64,
}

struct ToggleBinding {
    toggle_handle: i64,
}

/// A part of a multi-state text template.
enum TextPart {
    Literal(String),
    StateRef(i64), // state handle
}

struct MultiTextBinding {
    text_handle: i64,
    parts: Vec<TextPart>,
}

struct VisibilityBinding {
    show_handle: i64,
    hide_handle: i64, // 0 = no widget to hide
}

struct ForEachBinding {
    container_handle: i64,
    render_closure: f64, // NaN-boxed closure ptr
}

struct OnChangeBinding {
    callback: f64, // NaN-boxed closure
}

struct TextFieldBinding {
    textfield_handle: i64,
    suppress: std::cell::Cell<bool>,
}

thread_local! {
    static STATES: RefCell<Vec<StateEntry>> = RefCell::new(Vec::new());
    /// Map from state_handle -> list of text bindings to update when state changes
    static TEXT_BINDINGS: RefCell<HashMap<i64, Vec<TextBinding>>> = RefCell::new(HashMap::new());
    /// Map from state_handle -> slider bindings (two-way)
    static SLIDER_BINDINGS: RefCell<HashMap<i64, Vec<SliderBinding>>> = RefCell::new(HashMap::new());
    /// Map from state_handle -> toggle bindings (two-way)
    static TOGGLE_BINDINGS: RefCell<HashMap<i64, Vec<ToggleBinding>>> = RefCell::new(HashMap::new());
    /// All multi-state text bindings
    static MULTI_TEXT_BINDINGS: RefCell<Vec<MultiTextBinding>> = RefCell::new(Vec::new());
    /// Map from state_handle -> indices into MULTI_TEXT_BINDINGS
    static MULTI_TEXT_INDEX: RefCell<HashMap<i64, Vec<usize>>> = RefCell::new(HashMap::new());
    /// Map from state_handle -> visibility bindings
    static VISIBILITY_BINDINGS: RefCell<HashMap<i64, Vec<VisibilityBinding>>> = RefCell::new(HashMap::new());
    /// Map from state_handle -> forEach bindings
    static FOR_EACH_BINDINGS: RefCell<HashMap<i64, Vec<ForEachBinding>>> = RefCell::new(HashMap::new());
    /// Map from state_handle -> onChange callback bindings
    static ON_CHANGE_BINDINGS: RefCell<HashMap<i64, Vec<OnChangeBinding>>> = RefCell::new(HashMap::new());
    /// Map from state_handle -> textfield bindings (two-way)
    static TEXTFIELD_BINDINGS: RefCell<HashMap<i64, Vec<std::rc::Rc<TextFieldBinding>>>> = RefCell::new(HashMap::new());
}

pub(crate) fn scan_gtk4_state_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    STATES.with(|states| {
        for state in states.borrow_mut().iter_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.value);
        }
    });
    FOR_EACH_BINDINGS.with(|bindings| {
        for binding in bindings.borrow_mut().values_mut().flatten() {
            visitor.visit_nanbox_f64_slot(&mut binding.render_closure);
        }
    });
    ON_CHANGE_BINDINGS.with(|bindings| {
        for binding in bindings.borrow_mut().values_mut().flatten() {
            visitor.visit_nanbox_f64_slot(&mut binding.callback);
        }
    });
}

/// Extract a &str from a *const StringHeader pointer.
use perry_ffi::copy_string_from_raw as str_from_header;

/// Check if a f64 value is a NaN-boxed string. Accepts heap
/// `STRING_TAG` (0x7FFF) and inline SSO `SHORT_STRING_TAG` (0x7FF9).
fn is_nanboxed_string(value: f64) -> bool {
    let tag = value.to_bits() >> 48;
    tag == 0x7FFF || tag == 0x7FF9
}

/// Extract the string content from a NaN-boxed string value. Routes
/// through `js_get_string_pointer_unified` so SSO inline strings get
/// materialized to a heap StringHeader instead of being misread as a
/// pointer (the SSO payload bytes look like a bogus address to
/// `js_nanbox_get_pointer`).
fn extract_nanboxed_string(value: f64) -> String {
    let ptr = unsafe { js_get_string_pointer_unified(value) };
    unsafe { str_from_header(ptr) }.to_string()
}

fn format_value(value: f64) -> String {
    if is_nanboxed_string(value) {
        extract_nanboxed_string(value)
    } else if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{}", value)
    }
}

/// Create a new state cell with an initial value. Returns state handle (1-based).
pub fn state_create(initial: f64) -> i64 {
    STATES.with(|s| {
        let mut states = s.borrow_mut();
        states.push(StateEntry { value: initial });
        states.len() as i64 // 1-based handle
    })
}

/// Get the current value of a state cell.
pub fn state_get(handle: i64) -> f64 {
    STATES.with(|s| {
        let states = s.borrow();
        let idx = (handle - 1) as usize;
        if idx < states.len() {
            states[idx].value
        } else {
            f64::from_bits(0x7FFC_0000_0000_0001) // undefined
        }
    })
}

/// Set a new value on a state cell and update all bound widgets.
pub fn state_set(handle: i64, value: f64) {
    STATES.with(|s| {
        let mut states = s.borrow_mut();
        let idx = (handle - 1) as usize;
        if idx < states.len() {
            states[idx].value = value;
        }
    });

    let formatted = format_value(value);

    // Update bound text widgets (single-state)
    TEXT_BINDINGS.with(|b| {
        if let Some(bindings) = b.borrow().get(&handle) {
            for binding in bindings {
                let text = format!("{}{}{}", binding.prefix, formatted, binding.suffix);
                widgets::text::set_text_str(binding.text_handle, &text);
            }
        }
    });

    // Update multi-state text bindings
    MULTI_TEXT_INDEX.with(|idx| {
        if let Some(binding_indices) = idx.borrow().get(&handle) {
            MULTI_TEXT_BINDINGS.with(|bindings| {
                let bindings = bindings.borrow();
                for &bi in binding_indices {
                    if bi < bindings.len() {
                        let binding = &bindings[bi];
                        let text = rebuild_multi_text(&binding.parts);
                        widgets::text::set_text_str(binding.text_handle, &text);
                    }
                }
            });
        }
    });

    // Update slider bindings (two-way)
    SLIDER_BINDINGS.with(|b| {
        if let Some(bindings) = b.borrow().get(&handle) {
            for binding in bindings {
                widgets::slider::set_value(binding.slider_handle, value);
            }
        }
    });

    // Update toggle bindings (two-way)
    TOGGLE_BINDINGS.with(|b| {
        if let Some(bindings) = b.borrow().get(&handle) {
            for binding in bindings {
                let on = if value != 0.0 && !value.is_nan() {
                    1
                } else {
                    0
                };
                widgets::toggle::set_state(binding.toggle_handle, on);
            }
        }
    });

    // Update visibility bindings (conditional rendering)
    VISIBILITY_BINDINGS.with(|b| {
        if let Some(bindings) = b.borrow().get(&handle) {
            let truthy = is_truthy_f64(value);
            for binding in bindings {
                widgets::set_hidden(binding.show_handle, !truthy);
                if binding.hide_handle != 0 {
                    widgets::set_hidden(binding.hide_handle, truthy);
                }
            }
        }
    });

    // Update forEach bindings (dynamic lists).
    // Clone into local Vec to release borrow before calling user closures
    // (render_for_each invokes js_closure_call1 which could re-enter state code).
    let foreach_snapshot: Vec<(i64, f64)> = FOR_EACH_BINDINGS.with(|b| {
        b.borrow()
            .get(&handle)
            .map(|bindings| {
                bindings
                    .iter()
                    .map(|b| (b.container_handle, b.render_closure))
                    .collect()
            })
            .unwrap_or_default()
    });
    for (container, closure) in foreach_snapshot {
        widgets::clear_children(container);
        render_for_each(container, closure, value);
    }

    // Invoke onChange callbacks.
    // Clone callbacks into a local Vec before invoking, so the immutable borrow
    // on ON_CHANGE_BINDINGS is released before user code runs. Without this,
    // a callback that registers new onChange handlers (e.g. perry-react's
    // _scheduleRerender -> re-render -> new useState -> sig.onChange) would try
    // borrow_mut while the immutable borrow is still held -> RefCell panic.
    let callbacks_snapshot: Vec<f64> = ON_CHANGE_BINDINGS.with(|b| {
        b.borrow()
            .get(&handle)
            .map(|v| v.iter().map(|binding| binding.callback).collect())
            .unwrap_or_default()
    });
    for closure_f64 in callbacks_snapshot {
        let closure_ptr = unsafe { js_nanbox_get_pointer(closure_f64) } as *const u8;
        unsafe {
            js_closure_call1(closure_ptr, perry_ffi::JsThis::UNDEFINED, value);
        }
    }

    // Update textfield bindings (state -> textfield direction)
    TEXTFIELD_BINDINGS.with(|b| {
        if let Some(bindings) = b.borrow().get(&handle) {
            for binding in bindings {
                if binding.suppress.get() {
                    continue;
                }
                // Convert value to string for textfield
                let text = {
                    let str_ptr = crate::system::js_get_string_pointer_unified_safe(value);
                    if !str_ptr.is_null() {
                        unsafe { str_from_header(str_ptr) }.to_string()
                    } else {
                        format_value(value)
                    }
                };
                if let Some(widget) = widgets::get_widget(binding.textfield_handle) {
                    if let Some(entry) = widget.downcast_ref::<gtk4::Entry>() {
                        binding.suppress.set(true);
                        entry.set_text(&text);
                        binding.suppress.set(false);
                    }
                }
            }
        }
    });
}

/// Check if a f64 value is truthy in JavaScript sense.
fn is_truthy_f64(value: f64) -> bool {
    let bits = value.to_bits();
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;

    if bits == TAG_FALSE || bits == TAG_UNDEFINED || bits == TAG_NULL {
        return false;
    }
    if value == 0.0 || value.is_nan() {
        return false;
    }
    true
}

/// Rebuild multi-state text from template parts by reading current state values.
fn rebuild_multi_text(parts: &[TextPart]) -> String {
    let mut result = String::new();
    for part in parts {
        match part {
            TextPart::Literal(s) => result.push_str(s),
            TextPart::StateRef(state_handle) => {
                let val = state_get(*state_handle);
                result.push_str(&format_value(val));
            }
        }
    }
    result
}

/// Render ForEach children by calling the closure for each index.
fn render_for_each(container: i64, closure: f64, count: f64) {
    let n = count as i64;
    let closure_ptr = unsafe { js_nanbox_get_pointer(closure) } as *const u8;
    for i in 0..n {
        let child_f64 =
            unsafe { js_closure_call1(closure_ptr, perry_ffi::JsThis::UNDEFINED, i as f64) };
        let child_handle = unsafe { js_nanbox_get_pointer(child_f64) };
        widgets::add_child(container, child_handle);
    }
}

/// Bind a text widget to a state cell with prefix and suffix strings.
pub fn bind_text_numeric(
    state_handle: i64,
    text_handle: i64,
    prefix_ptr: *const u8,
    suffix_ptr: *const u8,
) {
    let prefix = unsafe { str_from_header(prefix_ptr) }.to_string();
    let suffix = unsafe { str_from_header(suffix_ptr) }.to_string();
    TEXT_BINDINGS.with(|b| {
        b.borrow_mut()
            .entry(state_handle)
            .or_default()
            .push(TextBinding {
                text_handle,
                prefix,
                suffix,
            });
    });
}

/// Bind a slider widget to a state cell (two-way binding).
pub fn bind_slider(state_handle: i64, slider_handle: i64) {
    SLIDER_BINDINGS.with(|b| {
        b.borrow_mut()
            .entry(state_handle)
            .or_default()
            .push(SliderBinding { slider_handle });
    });
}

/// Bind a toggle widget to a state cell (two-way binding).
pub fn bind_toggle(state_handle: i64, toggle_handle: i64) {
    TOGGLE_BINDINGS.with(|b| {
        b.borrow_mut()
            .entry(state_handle)
            .or_default()
            .push(ToggleBinding { toggle_handle });
    });
}

/// Bind a text widget to multiple states with a template.
pub fn bind_text_template(
    text_handle: i64,
    num_parts: i32,
    types_ptr: *const i32,
    values_ptr: *const i64,
) {
    let mut parts = Vec::new();
    let mut state_handles = Vec::new();

    for i in 0..num_parts as usize {
        let part_type = unsafe { *types_ptr.add(i) };
        let part_value = unsafe { *values_ptr.add(i) };

        if part_type == 0 {
            let s = unsafe { str_from_header(part_value as *const u8) }.to_string();
            parts.push(TextPart::Literal(s));
        } else {
            state_handles.push(part_value);
            parts.push(TextPart::StateRef(part_value));
        }
    }

    MULTI_TEXT_BINDINGS.with(|bindings| {
        let mut bindings = bindings.borrow_mut();
        let idx = bindings.len();
        bindings.push(MultiTextBinding { text_handle, parts });

        MULTI_TEXT_INDEX.with(|index| {
            let mut index = index.borrow_mut();
            for &sh in &state_handles {
                index.entry(sh).or_default().push(idx);
            }
        });
    });
}

/// Bind visibility of widgets to a state cell (conditional rendering).
pub fn bind_visibility(state_handle: i64, show_handle: i64, hide_handle: i64) {
    VISIBILITY_BINDINGS.with(|b| {
        b.borrow_mut()
            .entry(state_handle)
            .or_default()
            .push(VisibilityBinding {
                show_handle,
                hide_handle,
            });
    });
    // Set initial visibility
    let value = state_get(state_handle);
    let truthy = is_truthy_f64(value);
    widgets::set_hidden(show_handle, !truthy);
    if hide_handle != 0 {
        widgets::set_hidden(hide_handle, truthy);
    }
}

/// Initialize a ForEach binding: create initial children and register for updates.
pub fn for_each_init(container_handle: i64, state_handle: i64, render_closure: f64) {
    let count = state_get(state_handle);
    render_for_each(container_handle, render_closure, count);

    FOR_EACH_BINDINGS.with(|b| {
        b.borrow_mut()
            .entry(state_handle)
            .or_default()
            .push(ForEachBinding {
                container_handle,
                render_closure,
            });
    });
}

/// Register an onChange callback for a state cell.
pub fn on_change(state_handle: i64, callback: f64) {
    ON_CHANGE_BINDINGS.with(|b| {
        b.borrow_mut()
            .entry(state_handle)
            .or_default()
            .push(OnChangeBinding { callback });
    });
}

/// Bind a textfield to a state cell (two-way binding).
/// When state changes, textfield updates. When textfield changes, state updates.
pub fn bind_textfield(state_handle: i64, textfield_handle: i64) {
    use std::rc::Rc;

    let binding = Rc::new(TextFieldBinding {
        textfield_handle,
        suppress: std::cell::Cell::new(false),
    });

    TEXTFIELD_BINDINGS.with(|b| {
        b.borrow_mut()
            .entry(state_handle)
            .or_default()
            .push(binding.clone());
    });

    // Set up the reverse binding (textfield -> state)
    if let Some(widget) = widgets::get_widget(textfield_handle) {
        if let Some(entry) = widget.downcast_ref::<gtk4::Entry>() {
            let sh = state_handle;
            let bind = binding;
            entry.connect_changed(move |entry| {
                if bind.suppress.get() {
                    return;
                }
                let text = entry.text().to_string();
                let bytes = text.as_bytes();
                let str_ptr = unsafe { js_string_from_bytes(bytes.as_ptr(), bytes.len() as i64) };
                let nanboxed = unsafe { js_nanbox_string(str_ptr as i64) };
                bind.suppress.set(true);
                state_set(sh, nanboxed);
                bind.suppress.set(false);
            });
        }
    }

    // Set initial value
    let value = state_get(state_handle);
    let text = {
        let str_ptr = unsafe { js_get_string_pointer_unified(value) };
        if !str_ptr.is_null() {
            unsafe { str_from_header(str_ptr) }.to_string()
        } else {
            format_value(value)
        }
    };
    if let Some(widget) = widgets::get_widget(textfield_handle) {
        if let Some(entry) = widget.downcast_ref::<gtk4::Entry>() {
            entry.set_text(&text);
        }
    }
}
