//! WASIP1 UI state. Only integer capabilities cross the listener boundary.
use crate::{closure, gc, string, value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

#[cfg(test)]
mod tests;

/// A rooted closure: the collector rewrites the cell while anything else holds it.
pub(crate) type Callback = Rc<Cell<f64>>;

#[derive(Clone, Copy)]
pub(crate) enum Control {
    Button,
    Toggle,
    Slider {
        min: f64,
        max: f64,
    },
    Text {
        widget: i64,
    },
    /// The document's raw key events, which have no callback of their own.
    Keys,
    /// A table's or camera's picks, which have no callback of their own either.
    Widget {
        widget: i64,
    },
    /// Back, forward and link navigation; no callback of its own.
    Route,
    /// Every `perry/audio` and `perry/media` event; no callback of its own.
    Audio,
    /// A file dialog's answer; `data` adds the file's contents.
    File {
        data: bool,
    },
    /// A button of the alert `dialog`.
    Choice {
        dialog: i64,
        index: u32,
    },
}

#[derive(Default)]
struct State {
    value: f64,
    listeners: Vec<Callback>,
    labels: Vec<Rc<Label>>,
    visibility: Vec<Visibility>,
    rows: Vec<Rows>,
    widgets: Vec<Bound>,
}

/// A widget that follows a state's later writes, as `(handle, writer)`.
type Bound = (i64, fn(i64, f64));

#[derive(Default)]
struct Registry {
    last_id: i32,
    states: BTreeMap<i64, State>,
    controls: BTreeMap<i32, (Control, Callback)>,
    // Each lazy list's row renderer, by container.
    lists: BTreeMap<i64, Callback>,
    callbacks: Vec<Callback>,
    // Filled by the host, which invokes the text event before any other guest call.
    input: Vec<u8>,
}

crate::perry_thread_local! {
    static UI: RefCell<Registry> = RefCell::default();
}

fn with_registry<T>(f: impl FnOnce(&Registry) -> T) -> T {
    UI.with(|ui| f(&ui.borrow()))
}

fn with_registry_mut<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    UI.with(|ui| f(&mut ui.borrow_mut()))
}

impl Registry {
    fn issue(&mut self) -> Option<i32> {
        self.last_id = self.last_id.checked_add(1)?;
        Some(self.last_id)
    }

    // Distinct subscriptions can share a closure, but its slot is rewritten once.
    fn retain(&mut self, value: f64) -> Callback {
        if let Some(slot) = self
            .callbacks
            .iter()
            .find(|c| c.get().to_bits() == value.to_bits())
        {
            return slot.clone();
        }
        let slot = Rc::new(Cell::new(value));
        self.callbacks.push(slot.clone());
        slot
    }

    fn prune(&mut self) {
        self.callbacks.retain(|slot| Rc::strong_count(slot) > 1);
    }
}

fn scan(visitor: &mut gc::RuntimeRootVisitor<'_>) {
    with_registry_mut(|ui| {
        for state in ui.states.values_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.value);
        }
        for callback in &ui.callbacks {
            visitor.visit_cell_f64_slot(callback);
        }
    });
}

fn register() {
    gc::gc_register_mutable_root_scanner_named_once("crate::web_state::scan", scan);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_state_create(initial: f64) -> i64 {
    register();
    with_registry_mut(|ui| {
        let Some(id) = ui.issue() else { return 0 };
        let handle = i64::from(id);
        ui.states.insert(
            handle,
            State {
                value: initial,
                ..State::default()
            },
        );
        handle
    })
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_state_get(handle: i64) -> f64 {
    with_registry(|ui| {
        ui.states
            .get(&handle)
            .map_or(f64::from_bits(value::TAG_UNDEFINED), |s| s.value)
    })
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_state_set(handle: i64, value: f64) {
    let Some((labels, widgets, visibility, rows, listeners)) = with_registry_mut(|ui| {
        let state = ui.states.get_mut(&handle)?;
        state.value = value;
        Some((
            state.labels.len(),
            state.widgets.len(),
            state.visibility.len(),
            state.rows.len(),
            state.listeners.len(),
        ))
    }) else {
        return;
    };

    // Snapshot lengths, not movable words. A nested set can replace the argument,
    // a collection can move the next listener, and disposal cancels the rest.
    let scope = gc::RuntimeHandleScope::new();
    let argument = scope.root_nanbox_f64(value);
    for index in 0..labels {
        render(handle, index);
    }
    for index in 0..widgets {
        render_widget(handle, index);
    }
    for index in 0..visibility {
        render_visibility(handle, index);
    }
    for index in 0..rows {
        render_rows(handle, index);
    }
    for index in 0..listeners {
        let Some(callback) =
            with_registry(|ui| Some(ui.states.get(&handle)?.listeners.get(index)?.get()))
        else {
            return;
        };
        invoke(callback, Some(argument.get_nanbox_f64()));
    }
}

pub(crate) fn is_callback(callback: f64) -> bool {
    value::js_nanbox_is_pointer(callback) != 0 && closure::is_closure_bits(callback.to_bits())
}

pub(crate) fn invoke(callback: f64, arg: Option<f64>) {
    let scope = gc::RuntimeHandleScope::new();
    let active = scope.root_nanbox_f64(callback);
    let ptr =
        value::js_nanbox_get_pointer(active.get_nanbox_f64()) as *const closure::ClosureHeader;
    let this = closure::plain_call_receiver();
    if let Some(value) = arg {
        closure::js_closure_call1(ptr, this, value);
    } else {
        closure::js_closure_call0(ptr, this);
    }
}

pub(crate) fn invoke2(callback: f64, first: f64, second: f64) {
    let ptr = value::js_nanbox_get_pointer(callback) as *const closure::ClosureHeader;
    closure::js_closure_call2(ptr, closure::plain_call_receiver(), first, second);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_state_on_change(handle: i64, callback: f64) {
    with_registry_mut(|ui| {
        if ui.states.contains_key(&handle) && is_callback(callback) {
            let slot = ui.retain(callback);
            ui.states.get_mut(&handle).unwrap().listeners.push(slot);
        }
    });
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_state_release(handle: i64) -> i32 {
    with_registry_mut(|ui| {
        let removed = ui.states.remove(&handle).is_some();
        ui.prune();
        i32::from(removed)
    })
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_callback_retain(callback: f64) -> i32 {
    retain(callback, Control::Button)
}

pub(crate) fn retain(callback: f64, control: Control) -> i32 {
    if !is_callback(callback) {
        return 0;
    }
    register();
    with_registry_mut(|ui| {
        let Some(id) = ui.issue() else { return 0 };
        let slot = ui.retain(callback);
        ui.controls.insert(id, (control, slot));
        id
    })
}

/// A listener ID whose events the runtime handles itself.
pub(crate) fn listener(control: Control) -> i32 {
    with_registry_mut(|ui| {
        let Some(id) = ui.issue() else { return 0 };
        let slot = Rc::new(Cell::new(f64::from_bits(value::TAG_UNDEFINED)));
        ui.controls.insert(id, (control, slot));
        id
    })
}

/// Roots a closure the runtime calls itself, for as long as the slot is held.
pub(crate) fn slot(callback: f64) -> Option<Callback> {
    if !is_callback(callback) {
        return None;
    }
    register();
    Some(with_registry_mut(|ui| ui.retain(callback)))
}

/// Unroots the closures whose last [`slot`] was dropped.
pub(crate) fn prune() {
    with_registry_mut(Registry::prune);
}

pub(crate) fn callback(id: i32) -> Option<f64> {
    lookup(id).map(|(_, callback)| callback)
}

/// The bytes the host wrote to `perry_web_input_reserve`.
pub(crate) fn take_input() -> Vec<u8> {
    with_registry_mut(|ui| std::mem::take(&mut ui.input))
}

/// Records the DOM widget of a text control, which bound states are matched by.
pub(crate) fn attach(id: i32, handle: i64) {
    with_registry_mut(|ui| {
        if let Some((Control::Text { widget }, _)) = ui.controls.get_mut(&id) {
            *widget = handle;
        }
    });
}

/// Drops listeners that have fired for the last time, and the callbacks only they held.
fn release(done: impl Fn(i32, Control) -> bool) {
    with_registry_mut(|ui| {
        ui.controls.retain(|&id, (control, _)| !done(id, *control));
        ui.prune();
    });
}

fn lookup(id: i32) -> Option<(Control, f64)> {
    with_registry(|ui| ui.controls.get(&id).map(|(kind, slot)| (*kind, slot.get())))
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_callback_invoke(id: i32) -> i32 {
    match lookup(id) {
        Some((Control::Button, callback)) => invoke(callback, None),
        Some((Control::Choice { dialog, index }, callback)) => {
            release(|_, c| matches!(c, Control::Choice { dialog: closed, .. } if closed == dialog));
            crate::web_ui::chrome::choose(dialog, index, callback)
        }
        _ => return 0,
    }
    1
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_control_invoke(id: i32, input: f64) -> i32 {
    let Some((control, callback)) = lookup(id) else {
        return 0;
    };
    // Never let an untrusted NaN payload become a guest pointer.
    let argument = match control {
        Control::Toggle if input == 0.0 => f64::from_bits(value::TAG_FALSE),
        Control::Toggle if input == 1.0 => f64::from_bits(value::TAG_TRUE),
        Control::Slider { min, max } if input.is_finite() && (min..=max).contains(&input) => input,
        _ => return 0,
    };
    invoke(callback, Some(argument));
    1
}

/// Returns `len` writable guest bytes for the next text event, or null.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_input_reserve(len: usize) -> *mut u8 {
    with_registry_mut(|ui| {
        ui.input.clear();
        if ui.input.try_reserve_exact(len).is_err() {
            return std::ptr::null_mut();
        }
        ui.input.resize(len, 0);
        ui.input.as_mut_ptr()
    })
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_text_invoke(id: i32) -> i32 {
    let input = take_input();
    let Some((control, callback)) = lookup(id) else {
        return 0;
    };
    let Ok(typed) = std::str::from_utf8(&input) else {
        return 0;
    };
    let widget = match control {
        Control::Text { widget } => widget,
        Control::Keys => {
            crate::web_ui::events::on_key(typed);
            return 1;
        }
        Control::Widget { widget } => {
            crate::web_ui::on_widget_event(widget, typed);
            return 1;
        }
        Control::Route => {
            crate::web_ui::app::on_route();
            return 1;
        }
        #[cfg(all(target_os = "wasi", target_env = "p1"))]
        Control::Audio => {
            crate::web_audio::on_event(typed);
            return 1;
        }
        Control::File { data } => {
            // `on_file` roots the callback before it can collect.
            release(|other, _| other == id);
            crate::web_ui::app::on_file(callback, typed, data);
            return 1;
        }
        _ => return 0,
    };
    let scope = gc::RuntimeHandleScope::new();
    let text = string::js_string_from_builder_bytes(&input);
    let text = scope.root_nanbox_f64(value::js_nanbox_string(text as i64));
    let bound: Vec<i64> = with_registry(|ui| {
        ui.states
            .iter()
            .filter(|(_, s)| s.labels.iter().any(|l| l.input && l.widget == widget))
            .map(|(handle, _)| *handle)
            .collect()
    });
    // Bound states first, so a callback that writes a transformed value wins.
    for handle in bound {
        perry_ui_state_set(handle, text.get_nanbox_f64());
    }
    // Read the closure again: a collection during the state listeners moves it.
    if let Some((_, callback)) = lookup(id) {
        invoke(callback, Some(text.get_nanbox_f64()));
    }
    1
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_web_dispose() {
    with_registry_mut(|ui| {
        *ui = Registry {
            last_id: ui.last_id,
            ..Registry::default()
        };
    });
}

/// Replaces a container's children with the rows `state` counts.
type RenderRows = extern "C" fn(i64, f64, f64);

#[derive(Clone)]
struct Rows {
    container: i64,
    render: Callback,
    emit: RenderRows,
}

/// Renders a state-bound list now and after every write.
pub(crate) fn bind_rows(handle: i64, container: i64, render: f64, emit: RenderRows) {
    if !is_callback(render) {
        return;
    }
    register();
    let index = with_registry_mut(|ui| {
        if !ui.states.contains_key(&handle) {
            return None;
        }
        let render = ui.retain(render);
        let rows = &mut ui.states.get_mut(&handle)?.rows;
        rows.push(Rows {
            container,
            render,
            emit,
        });
        Some(rows.len() - 1)
    });
    if let Some(index) = index {
        render_rows(handle, index);
    }
}

/// Keeps a list's row renderer alive for a later `lazyvstackUpdate`.
pub(crate) fn retain_rows(container: i64, render: f64) {
    if is_callback(render) {
        register();
        with_registry_mut(|ui| {
            let slot = ui.retain(render);
            ui.lists.insert(container, slot);
        });
    }
}

pub(crate) fn rows(container: i64) -> Option<f64> {
    with_registry(|ui| Some(ui.lists.get(&container)?.get()))
}

fn render_rows(handle: i64, index: usize) {
    let Some((rows, render, current)) = with_registry(|ui| {
        let state = ui.states.get(&handle)?;
        let rows = state.rows.get(index)?;
        Some((rows.clone(), rows.render.get(), state.value))
    }) else {
        return;
    };
    (rows.emit)(rows.container, render, current);
}

/// Binding moves nothing: the widget takes each value written from now on.
pub(crate) fn bind_widget(handle: i64, widget: i64, emit: fn(i64, f64)) {
    with_registry_mut(|ui| {
        if let Some(state) = ui.states.get_mut(&handle) {
            state.widgets.push((widget, emit));
        }
    });
}

fn render_widget(handle: i64, index: usize) {
    let Some(((widget, emit), current)) = with_registry(|ui| {
        let state = ui.states.get(&handle)?;
        Some((*state.widgets.get(index)?, state.value))
    }) else {
        return;
    };
    emit(widget, current);
}

#[derive(Clone, Copy)]
struct Visibility {
    widget: i64,
    inverse: bool,
    emit: fn(i64, i64),
}

#[cfg(not(test))]
pub(crate) fn set_hidden(widget: i64, hidden: i64) {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn perry_ui_set_widget_hidden(handle: i64, hidden: i64);
    }
    unsafe { perry_ui_set_widget_hidden(widget, hidden) }
}

#[cfg(test)]
pub(crate) use tests::set_hidden;

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_state_bind_visibility(handle: i64, show: i64, hide: i64) {
    let Some(indices) = with_registry_mut(|ui| {
        let bindings = &mut ui.states.get_mut(&handle)?.visibility;
        let start = bindings.len();
        for (widget, inverse) in [(show, false), (hide, true)] {
            if widget > 0 {
                bindings.push(Visibility {
                    widget,
                    inverse,
                    emit: set_hidden,
                });
            }
        }
        Some(start..bindings.len())
    }) else {
        return;
    };
    for index in indices {
        render_visibility(handle, index);
    }
}

fn render_visibility(handle: i64, index: usize) {
    // The first widget's sink can synchronously replace or release the state.
    let Some((binding, current)) = with_registry(|ui| {
        let state = ui.states.get(&handle)?;
        Some((*state.visibility.get(index)?, state.value))
    }) else {
        return;
    };
    let truthy = value::js_is_truthy(current) != 0;
    (binding.emit)(binding.widget, i64::from(truthy == binding.inverse));
}

struct Label {
    widget: i64,
    prefix: string::OwnedStringBytes,
    suffix: string::OwnedStringBytes,
    // Taking the import's address only at bind time lets non-UI links drop it.
    emit: fn(i64, i64),
    // A text field writes its edits back into this state.
    input: bool,
}

#[cfg(not(test))]
pub(crate) fn set_value(widget: i64, text: i64) {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn perry_web_textfield_set_string(handle: i64, text_ptr: i64);
    }
    unsafe { perry_web_textfield_set_string(widget, text) }
}

#[cfg(test)]
pub(crate) use tests::set_value;

#[cfg(not(test))]
fn set_text(widget: i64, text: i64) {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn perry_ui_text_set_string(handle: i64, text_ptr: i64);
    }
    unsafe { perry_ui_text_set_string(widget, text) }
}

#[cfg(test)]
use tests::set_text;

fn affix(ptr: i64) -> string::OwnedStringBytes {
    if ptr == 0 {
        string::OwnedStringBytes::copy_from_slice(&[])
    } else {
        // The UI Str ABI supplies a live StringHeader for the duration of bind.
        unsafe { string::OwnedStringBytes::copy_from_header(ptr as *const crate::StringHeader) }
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_state_bind_text_numeric(
    handle: i64,
    text: i64,
    prefix: i64,
    suffix: i64,
) {
    bind(
        handle,
        Label {
            widget: text,
            prefix: affix(prefix),
            suffix: affix(suffix),
            emit: set_text,
            input: false,
        },
    );
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_state_bind_textfield(handle: i64, widget: i64) {
    bind(
        handle,
        Label {
            widget,
            prefix: affix(0),
            suffix: affix(0),
            emit: set_value,
            input: true,
        },
    );
}

fn bind(handle: i64, label: Label) {
    let index = with_registry_mut(|ui| {
        let state = ui.states.get_mut(&handle)?;
        let index = state.labels.len();
        state.labels.push(Rc::new(label));
        Some(index)
    });
    if let Some(index) = index {
        render(handle, index);
    }
}

fn render(handle: i64, index: usize) {
    let Some((label, value)) = with_registry(|ui| {
        let state = ui.states.get(&handle)?;
        Some((state.labels.get(index)?.clone(), state.value))
    }) else {
        return;
    };

    let mut bytes = label.prefix.as_bytes().to_vec();
    let text = if value::JSValue::from_bits(value.to_bits()).is_number() {
        string::js_number_to_string_box(value)
    } else {
        value
    };
    string::with_string_value_bytes(text, |part| bytes.extend_from_slice(part));
    bytes.extend_from_slice(label.suffix.as_bytes());
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(string::js_string_from_builder_bytes(&bytes));
    text.with_const_ptr::<crate::StringHeader, _>(|ptr| (label.emit)(label.widget, ptr as i64));
}
