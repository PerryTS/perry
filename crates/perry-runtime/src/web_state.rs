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

/// Every binding carries the UI owner current when it was made (0 = none) and an id that grows
/// with each new binding, so a notification pass can name the entries it will visit and look each
/// up again after earlier ones ran: a discarded owner's entries are gone, the rest keep their place.
#[derive(Default)]
struct State {
    value: f64,
    listeners: Vec<Listener>,
    labels: Vec<Rc<Label>>,
    visibility: Vec<Visibility>,
    rows: Vec<Rows>,
    widgets: Vec<Bound>,
}

struct Listener {
    id: u64,
    owner: u64,
    slot: Callback,
}

/// A widget that follows a state's later writes.
#[derive(Clone, Copy)]
struct Bound {
    id: u64,
    owner: u64,
    widget: i64,
    emit: fn(i64, f64),
}

fn find<T>(entries: &[T], id: u64, id_of: impl Fn(&T) -> u64) -> Option<&T> {
    let at = entries.partition_point(|entry| id_of(entry) < id);
    entries.get(at).filter(|entry| id_of(entry) == id)
}

fn current_owner() -> u64 {
    crate::ui_text_registry::js_ui_owner_current()
}

/// The owner current now holds a binding on `handle`.
fn note_binding(handle: i64) {
    crate::web_ui::owners::note_binding(current_owner(), handle);
}

#[derive(Default)]
struct Registry {
    last_id: i32,
    state_count: i64,
    last_binding: u64,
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
    fn binding_id(&mut self) -> u64 {
        self.last_binding += 1;
        self.last_binding
    }

    fn issue(&mut self) -> Option<i32> {
        self.last_id = self.last_id.checked_add(1)?;
        Some(self.last_id)
    }

    /// A handle in the states' band; past it a state takes an ordinary id, which works
    /// wherever the compiler binds the receiver.
    fn issue_state(&mut self) -> Option<i64> {
        use value::addr_class::{UI_STATE_ID_BAND_END, UI_STATE_ID_BAND_START};
        let handle = UI_STATE_ID_BAND_START as i64 + self.state_count;
        if handle >= UI_STATE_ID_BAND_END as i64 {
            return self.issue().map(i64::from);
        }
        self.state_count += 1;
        Some(handle)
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
        ui.prune();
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
    crate::object::ui_state_handle::js_ui_state_handles_install(
        perry_ui_state_get,
        perry_ui_state_set,
    );
    with_registry_mut(|ui| {
        let Some(handle) = ui.issue_state() else {
            return 0;
        };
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
            state.labels.iter().map(|b| b.id).collect::<Vec<_>>(),
            state.widgets.iter().map(|b| b.id).collect::<Vec<_>>(),
            state.visibility.iter().map(|b| b.id).collect::<Vec<_>>(),
            state.rows.iter().map(|b| b.id).collect::<Vec<_>>(),
            state.listeners.iter().map(|b| b.id).collect::<Vec<_>>(),
        ))
    }) else {
        return;
    };

    // The entries to visit are named up front and looked up again before each call. A nested set
    // can replace the argument, a collection can move the next listener, and an earlier entry can
    // dispose a later one's owner or release the state: a discarded entry is not called and a
    // live one is not skipped.
    let scope = gc::RuntimeHandleScope::new();
    let argument = scope.root_nanbox_f64(value);
    for id in labels {
        render(handle, id);
    }
    for id in widgets {
        render_widget(handle, id);
    }
    for id in visibility {
        render_visibility(handle, id);
    }
    for id in rows {
        render_rows(handle, id);
    }
    for id in listeners {
        let Some(callback) = with_registry(|ui| {
            let state = ui.states.get(&handle)?;
            Some(find(&state.listeners, id, |l| l.id)?.slot.get())
        }) else {
            continue;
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
            let id = ui.binding_id();
            ui.states
                .get_mut(&handle)
                .unwrap()
                .listeners
                .push(Listener {
                    id,
                    owner: current_owner(),
                    slot,
                });
            note_binding(handle);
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

/// Drops the bindings made under `owner` from `states`, the ones it bound. A pass already
/// notifying looks its entries up again, so it neither calls a dropped one nor skips a kept one.
pub fn dispose_owner(owner: u64, states: &[i64]) {
    with_registry_mut(|ui| {
        for handle in states {
            let Some(state) = ui.states.get_mut(handle) else {
                continue;
            };
            state.listeners.retain(|b| b.owner != owner);
            state.labels.retain(|b| b.owner != owner);
            state.visibility.retain(|b| b.owner != owner);
            state.rows.retain(|b| b.owner != owner);
            state.widgets.retain(|b| b.owner != owner);
        }
    });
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
            last_binding: ui.last_binding,
            ..Registry::default()
        };
    });
}

/// Replaces a container's children with the rows `state` counts.
type RenderRows = extern "C" fn(i64, f64, f64);

#[derive(Clone)]
struct Rows {
    id: u64,
    owner: u64,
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
        let id = ui.binding_id();
        let rows = &mut ui.states.get_mut(&handle)?.rows;
        rows.push(Rows {
            id,
            owner: current_owner(),
            container,
            render,
            emit,
        });
        note_binding(handle);
        Some(id)
    });
    if let Some(id) = index {
        render_rows(handle, id);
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

fn render_rows(handle: i64, id: u64) {
    let Some((rows, render, current)) = with_registry(|ui| {
        let state = ui.states.get(&handle)?;
        let rows = find(&state.rows, id, |r| r.id)?;
        Some((rows.clone(), rows.render.get(), state.value))
    }) else {
        return;
    };
    (rows.emit)(rows.container, render, current);
}

/// Binding moves nothing: the widget takes each value written from now on.
pub(crate) fn bind_widget(handle: i64, widget: i64, emit: fn(i64, f64)) {
    with_registry_mut(|ui| {
        let id = ui.binding_id();
        if let Some(state) = ui.states.get_mut(&handle) {
            state.widgets.push(Bound {
                id,
                owner: current_owner(),
                widget,
                emit,
            });
            note_binding(handle);
        }
    });
}

fn render_widget(handle: i64, id: u64) {
    let Some((bound, current)) = with_registry(|ui| {
        let state = ui.states.get(&handle)?;
        Some((*find(&state.widgets, id, |b| b.id)?, state.value))
    }) else {
        return;
    };
    (bound.emit)(bound.widget, current);
}

#[derive(Clone, Copy)]
struct Visibility {
    id: u64,
    owner: u64,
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
    let Some(ids) = with_registry_mut(|ui| {
        if !ui.states.contains_key(&handle) {
            return None;
        }
        let owner = current_owner();
        let mut ids = Vec::new();
        for (widget, inverse) in [(show, false), (hide, true)] {
            if widget > 0 {
                let id = ui.binding_id();
                ui.states.get_mut(&handle)?.visibility.push(Visibility {
                    id,
                    owner,
                    widget,
                    inverse,
                    emit: set_hidden,
                });
                ids.push(id);
                note_binding(handle);
            }
        }
        Some(ids)
    }) else {
        return;
    };
    for id in ids {
        render_visibility(handle, id);
    }
}

fn render_visibility(handle: i64, id: u64) {
    // The first widget's sink can synchronously replace or release the state.
    let Some((binding, current)) = with_registry(|ui| {
        let state = ui.states.get(&handle)?;
        Some((*find(&state.visibility, id, |b| b.id)?, state.value))
    }) else {
        return;
    };
    let truthy = value::js_is_truthy(current) != 0;
    (binding.emit)(binding.widget, i64::from(truthy == binding.inverse));
}

struct Label {
    id: u64,
    owner: u64,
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
            id: 0,
            owner: 0,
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
            id: 0,
            owner: 0,
            widget,
            prefix: affix(0),
            suffix: affix(0),
            emit: set_value,
            input: true,
        },
    );
}

fn bind(handle: i64, mut label: Label) {
    let id = with_registry_mut(|ui| {
        if !ui.states.contains_key(&handle) {
            return None;
        }
        label.id = ui.binding_id();
        label.owner = current_owner();
        note_binding(handle);
        let id = label.id;
        ui.states.get_mut(&handle)?.labels.push(Rc::new(label));
        Some(id)
    });
    if let Some(id) = id {
        render(handle, id);
    }
}

fn render(handle: i64, id: u64) {
    let Some((label, value)) = with_registry(|ui| {
        let state = ui.states.get(&handle)?;
        Some((find(&state.labels, id, |l| l.id)?.clone(), state.value))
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
