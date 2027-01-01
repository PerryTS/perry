//! What node's `EventEmitter` gives an interface, and the members of one that
//! the compiler does not know for an interface, such as one in an `any`.

use super::events::is_closed;
use super::*;
use perry_runtime::gc::RuntimeHandleScope;

pub(super) fn install() {
    crate::common::dispatch::install_readline(method, property, prototype);
}

/// `node:readline`'s install: the generated installer of a program that
/// imports the module calls it.
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_readline() {
    perry_runtime::readline_helpers::CONSTRUCT_INTERFACE.set(construct);
}

/// `readline.Interface(options)` or `(input, output, completer, terminal)`:
/// node takes the first argument for options when it has an `input`.
unsafe extern "C" fn construct(args: *const f64, len: usize) -> f64 {
    let args = if args.is_null() {
        &[]
    } else {
        // SAFETY: the runtime passes `len` arguments.
        unsafe { std::slice::from_raw_parts(args, len) }
    };
    let scope = RuntimeHandleScope::new();
    let args = scope.root_nanbox_f64_slice(args);
    let arg = |i: usize| args.get(i).map_or_else(undefined, |a| a.get_nanbox_f64());
    let input = object_field(arg(0), b"input").unwrap_or_else(undefined);
    if perry_runtime::value::js_is_truthy(input) != 0 {
        return handle_value(js_readline_create_interface(arg(0)));
    }
    let names = b"input\0output\0completer\0terminal\0";
    let options = js_object_alloc_with_shape(
        READLINE_ITER_SHAPE_ID + 2,
        4,
        names.as_ptr(),
        names.len() as u32,
    );
    for i in 0..4 {
        js_object_set_field(options, i, JSValue::from_bits(arg(i as usize).to_bits()));
    }
    handle_value(js_readline_create_interface(boxed_ptr(options as i64)))
}

unsafe fn prototype(handle: i64) -> Option<f64> {
    is_interface(handle).then(perry_runtime::readline_helpers::interface_prototype)
}

fn is_interface(handle: i64) -> bool {
    match handle {
        STDIN_READLINE_HANDLE => with_interface(handle, |_| ()).is_some(),
        _ => crate::common::handle::with_handle(handle, |_: &Registered| ()).is_some(),
    }
}

const METHODS: [&str; 25] = [
    "on",
    "addListener",
    "once",
    "prependListener",
    "prependOnceListener",
    "off",
    "removeListener",
    "removeAllListeners",
    "listenerCount",
    "listeners",
    "rawListeners",
    "eventNames",
    "emit",
    "setMaxListeners",
    "getMaxListeners",
    "close",
    "pause",
    "resume",
    "prompt",
    "setPrompt",
    "getPrompt",
    "question",
    "write",
    "getCursorPos",
    "@@asyncIterator",
];

const PROPERTIES: [&str; 7] = [
    "line", "terminal", "input", "output", "closed", "paused", "cursor",
];

fn text(value: f64) -> *const StringHeader {
    js_jsvalue_to_string(value)
}

fn callback(value: f64) -> i64 {
    if !is_callable(value) {
        perry_runtime::validators::throw_invalid_arg_type("listener", "of type function", value);
    }
    raw_ptr_from_value(value).unwrap_or_default()
}

unsafe fn method(handle: i64, name: &str, args: &[f64]) -> Option<f64> {
    if !METHODS.contains(&name) || !is_interface(handle) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let args: perry_runtime::gc::RootedSlice<'_> =
        args.iter().map(|arg| scope.root_nanbox_f64(*arg)).collect();
    let arg = |i: usize| {
        args.get(i)
            .map_or_else(undefined, |arg| arg.get_nanbox_f64())
    };
    // The text can allocate, and moves the listener behind it.
    let listen = |add: extern "C" fn(i64, *const StringHeader, i64) -> i64| {
        let event = scope.root_string_ptr(text(arg(0)));
        handle_value(add(handle, event.get_raw_const_ptr(), callback(arg(1))))
    };
    Some(match name {
        "on" | "addListener" => listen(js_readline_on),
        "once" => listen(js_readline_once),
        "prependListener" => listen(js_readline_prepend),
        "prependOnceListener" => listen(js_readline_prepend_once),
        "off" | "removeListener" => listen(js_readline_off),
        "removeAllListeners" => handle_value(js_readline_remove_all_listeners(handle, arg(0))),
        "listenerCount" => js_readline_listener_count(handle, text(arg(0))),
        "listeners" => js_readline_listeners(handle, text(arg(0))),
        "rawListeners" => js_readline_raw_listeners(handle, text(arg(0))),
        "@@asyncIterator" => boxed_ptr(js_readline_iterator(handle)),
        "eventNames" => js_readline_event_names(handle),
        "emit" => {
            let event = value_to_string(arg(0));
            let rest: perry_runtime::gc::HeldValues = (1..args.len()).map(arg).collect();
            bool_to_f64(emit_values(handle, &event, &rest))
        }
        "setMaxListeners" => handle_value(js_readline_set_max_listeners(handle, arg(0))),
        "getMaxListeners" => js_readline_get_max_listeners(handle),
        "close" => js_readline_close(handle),
        "pause" => handle_value(js_readline_pause(handle)),
        "resume" => handle_value(js_readline_resume(handle)),
        "prompt" => js_readline_prompt(handle),
        "setPrompt" => js_readline_set_prompt(handle, text(arg(0))),
        "getPrompt" => string_value(js_readline_get_prompt(handle)),
        "question" => {
            let query = scope.root_string_ptr(text(arg(0)));
            js_readline_question(handle, query.get_raw_const_ptr(), arg(1), arg(2))
        }
        "write" => js_readline_write(handle, arg(0)),
        _ => boxed_ptr(js_readline_get_cursor_pos(handle)),
    })
}

fn boxed_ptr(object: i64) -> f64 {
    f64::from_bits(JSValue::pointer(object as *const u8).bits())
}

fn string_value(text: *mut StringHeader) -> f64 {
    f64::from_bits(JSValue::string_ptr(text).bits())
}

unsafe fn property(handle: i64, name: &str) -> Option<f64> {
    unsafe extern "C" {
        fn js_class_method_bind(instance: f64, name: *const u8, len: usize) -> f64;
    }
    let method = METHODS.iter().find(|method| **method == name);
    let known = method.is_some() || PROPERTIES.contains(&name);
    if !known || !is_interface(handle) {
        return None;
    }
    if let Some(method) = method {
        // SAFETY: the name is static.
        return Some(unsafe {
            js_class_method_bind(handle_value(handle), method.as_ptr(), method.len())
        });
    }
    match name {
        "line" => Some(string_value(js_readline_line(handle))),
        "terminal" => Some(js_readline_terminal(handle)),
        "input" => with_interface(handle, |state| state.input),
        "closed" if is_closed(handle) => Some(bool_to_f64(true)),
        // close() pauses the interface, whose state may be gone by now.
        "paused" if is_closed(handle) => Some(bool_to_f64(true)),
        "paused" => with_interface(handle, |state| {
            state.paused.map_or_else(undefined, bool_to_f64)
        }),
        "closed" => Some(undefined()),
        // A line is only ever written at its end.
        "cursor" => with_interface(handle, |state| {
            if state.terminal {
                state.typed().encode_utf16().count() as f64
            } else {
                undefined()
            }
        }),
        _ => with_interface(handle, |state| state.output),
    }
}

/// Calls the listeners of `event` with `args`, and says whether there were any.
fn emit_values(handle: i64, event: &str, args: &[f64]) -> bool {
    let scope = RuntimeHandleScope::new();
    let args: perry_runtime::gc::RootedSlice<'_> =
        args.iter().map(|arg| scope.root_nanbox_f64(*arg)).collect();
    // A listener may remove those after it: each is rooted until the end.
    let mut callbacks = perry_runtime::gc::RootedSlice::new();
    let listeners: Vec<_> = with_interface(handle, |state| {
        let listeners = state.listeners.iter().filter(|l| l.event == event);
        listeners
            .map(|l| {
                (
                    scope
                        .root_raw_const_ptr(l.callback as *const ClosureHeader)
                        .held(&mut callbacks),
                    l.once,
                )
            })
            .collect()
    })
    .unwrap_or_default();
    let iterates = event == "line"
        && with_interface(handle, |state| state.async_iter_active && !state.ended) == Some(true);
    if listeners.is_empty() && event == "error" {
        let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
        perry_runtime::event_emitter_error::throw_unhandled_error_event(&args);
    }
    for (listener, once) in &listeners {
        if *once {
            let callback = listener.get_raw_const_ptr::<ClosureHeader>() as i64;
            events::remove_listener(handle, event, callback, true);
        }
        let args = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
        let listener = f64::from_bits(
            JSValue::pointer(listener.get_raw_const_ptr::<ClosureHeader>().cast()).bits(),
        );
        // SAFETY: `args` outlives the call.
        unsafe {
            perry_runtime::closure::js_native_call_value(
                listener,
                events::receiver(handle),
                args.as_ptr(),
                args.len(),
            );
        }
    }
    if iterates {
        let line = args
            .first()
            .map(|line| value_to_string(line.get_nanbox_f64()));
        deliver_async_iter_line(handle, line.unwrap_or_default());
    }
    iterates || !listeners.is_empty()
}

/// `rl.emit(event, ...args)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_emit(
    handle: i64,
    event: *const StringHeader,
    args: *const perry_runtime::array::ArrayHeader,
) -> f64 {
    let event = string_header_to_string(event);
    let len = perry_runtime::array::js_array_length(args);
    let args: perry_runtime::gc::HeldValues = (0..len)
        .map(|i| perry_runtime::array::js_array_get_f64(args, i))
        .collect();
    bool_to_f64(emit_values(handle, &event, &args))
}

/// `rl.listeners(event)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_listeners(handle: i64, event: *const StringHeader) -> f64 {
    let event = string_header_to_string(event);
    let listeners = with_interface(handle, |state| {
        let listeners = state.listeners.iter().filter(|l| l.event == event.as_str());
        listeners.map(|l| l.callback).collect()
    });
    listener_array_from_snapshot(listeners.unwrap_or_default())
}

/// `rl.rawListeners(event)`: a `once` listener comes in its wrapper.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_raw_listeners(handle: i64, event: *const StringHeader) -> f64 {
    let name = string_header_to_string(event);
    let scope = RuntimeHandleScope::new();
    let mut callbacks = perry_runtime::gc::RootedSlice::new();
    let listeners: Vec<_> = with_interface(handle, |state| {
        let listeners = state.listeners.iter().filter(|l| l.event == name.as_str());
        let mut root = |l: &events::Listener| {
            scope
                .root_raw_const_ptr(l.callback as *const u8)
                .held(&mut callbacks)
        };
        listeners.map(|l| (root(l), l.once)).collect()
    })
    .unwrap_or_default();
    let mut wrappers = perry_runtime::gc::RootedSlice::new();
    for (listener, _) in listeners.iter().filter(|(_, once)| *once) {
        let event = scope.root_nanbox_f64(boxed_str(name.as_bytes()));
        let wrapper = js_closure_alloc(perry_runtime::fn_info!(once_wrapper, 1; with_rest(0)), 3);
        let own = boxed_ptr(listener.get_raw_const_ptr::<u8>() as i64);
        js_closure_set_capture_f64(wrapper, 0, handle_value(handle));
        js_closure_set_capture_f64(wrapper, WRAPPED, own);
        js_closure_set_capture_f64(wrapper, 2, event.get_nanbox_f64());
        let wrapper = scope
            .root_raw_const_ptr(wrapper as *const u8)
            .held(&mut wrappers);
        let addr = wrapper.get_raw_const_ptr::<u8>() as usize;
        perry_runtime::closure::closure_set_dynamic_prop(addr, "listener", own);
        listener.set_raw_const_ptr(wrapper.get_raw_const_ptr::<u8>());
    }
    let listeners = listeners
        .iter()
        .map(|(l, _)| l.get_raw_const_ptr::<u8>() as i64);
    listener_array_from_snapshot(listeners.collect())
}

/// The capture of [`once_wrapper`] that holds the listener.
const WRAPPED: u32 = 1;

/// The listener that `off()` is to remove for `callback`, which can be a wrapper
/// out of `rawListeners()`.
pub(super) fn unwrapped(callback: i64) -> i64 {
    let closure = callback as *const ClosureHeader;
    match perry_runtime::closure::closure_info(closure) {
        Some(info) if info.code == once_wrapper as *const u8 => {
            raw_ptr_from_value(js_closure_get_capture_f64(closure, WRAPPED)).unwrap_or(callback)
        }
        _ => callback,
    }
}

/// node's `onceWrapper`: the listener goes, and is called.
extern "C" fn once_wrapper(
    closure: *const ClosureHeader,
    this: perry_runtime::closure::JsThis,
    rest: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let rest = scope.root_nanbox_f64(rest);
    let listener = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, WRAPPED));
    let event = value_to_string(js_closure_get_capture_f64(closure, 2));
    let callback = raw_ptr_from_value(listener.get_nanbox_f64()).unwrap_or_default();
    events::remove_listener(captured_handle(closure), &event, callback, true);
    let rest = raw_ptr_from_value(rest.get_nanbox_f64()).unwrap_or_default();
    let rest = rest as *const perry_runtime::array::ArrayHeader;
    let args: perry_runtime::gc::HeldValues = (0..perry_runtime::array::js_array_length(rest))
        .map(|i| perry_runtime::array::js_array_get_f64(rest, i))
        .collect();
    // SAFETY: `args` outlives the call.
    unsafe {
        perry_runtime::closure::js_native_call_value(
            listener.get_nanbox_f64(),
            this,
            args.as_ptr(),
            args.len(),
        )
    }
}

/// `rl.eventNames()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_event_names(handle: i64) -> f64 {
    let mut names: Vec<String> = Vec::new();
    with_interface(handle, |state| {
        // Node listens to the `'close'` of its own interface.
        if !state.closed && state.uses_custom_stream {
            names.push("close".to_string());
        }
        for listener in &state.listeners {
            if !names.iter().any(|name| *name == listener.event) {
                names.push(listener.event.to_string());
            }
        }
    });
    let scope = RuntimeHandleScope::new();
    let array = scope.root_raw_mut_ptr(perry_runtime::array::js_array_alloc(names.len() as u32));
    for name in names {
        let name = boxed_str(name.as_bytes());
        array.set_raw_mut_ptr(perry_runtime::array::js_array_push_f64(
            array.get_raw_mut_ptr(),
            name,
        ));
    }
    f64::from_bits(JSValue::array_ptr(array.get_raw_mut_ptr()).bits())
}

/// `rl.getMaxListeners()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_get_max_listeners(handle: i64) -> f64 {
    with_interface(handle, |state| state.max_listeners).unwrap_or(10.0)
}

/// `rl.setMaxListeners(n)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_readline_set_max_listeners(handle: i64, count: f64) -> i64 {
    let count = perry_runtime::validators::validate_max_listeners(count);
    with_interface_mut(handle, |state| state.max_listeners = count);
    handle
}
