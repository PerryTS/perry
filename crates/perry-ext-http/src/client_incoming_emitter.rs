//! EventEmitter surface of the client `IncomingMessage`: prepended listeners, listener introspection (`listenerCount`, `listeners`,
//! `rawListeners`, `eventNames`), `removeAllListeners` and the max-listener
//! setting, over `IncomingMessageHandle::listeners`.
//!
//! Node's client registers `res.on('end', responseOnEnd)` before the response
//! callback runs. That listener is `ReadState::response_on_end`: it counts and
//! lists as the first `'end'` listener until `removeAllListeners` drops it, and
//! it never runs anything, so `has_listener(im, "end")` keeps seeing only the
//! program's listeners.

use super::*;
use crate::client_incoming_read::self_value;

const DEFAULT_MAX_LISTENERS: f64 = 10.0;

unsafe extern "C" {
    fn js_runtime_describe_received(value: f64) -> f64;
    fn js_value_typeof_tag(value: f64) -> u32;
}

/// Give a response the internal `'end'` listener Node's client installs.
/// Upgrade responses have none: Node returns before installing it.
pub(crate) fn install_response_on_end(incoming: Handle) {
    with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
        im.read.response_on_end = true;
        im.read.event_order.retain(|e| e != "end");
        im.read.event_order.insert(0, "end".to_string());
    });
}

/// `event` gained a listener. A key that had none moves to the end of
/// `eventNames()`: Node deletes an emptied key and re-creates it on the next
/// add.
pub(crate) fn note_listener_added(im: &mut IncomingMessageHandle, event: &str) {
    if event == "end" && im.read.response_on_end {
        return;
    }
    if im.listeners.get(event).map_or(0, Vec::len) == 1 {
        im.read.event_order.retain(|e| e != event);
        im.read.event_order.push(event.to_string());
    }
}

extern "C" fn response_on_end(_: *const RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

/// The internal `'end'` listener as a function value, created on first use.
fn response_on_end_function(handle: Handle) -> Option<i64> {
    let (present, existing) = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        (im.read.response_on_end, im.read.response_on_end_fn)
    })?;
    if !present {
        return None;
    }
    if existing != 0 {
        return Some(existing);
    }
    let function = perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(response_on_end, 0; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    ) as i64;
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        im.read.response_on_end_fn = function;
    });
    Some(function)
}

fn event_arg(args: &[f64]) -> Option<String> {
    let value = *args.first()?;
    if matches!(value.to_bits(), TAG_UNDEFINED | TAG_NULL) {
        return None;
    }
    perry_ffi::JsValue::from_bits(value.to_bits()).to_owned_string()
}

fn callback_arg(args: &[f64], index: usize) -> i64 {
    args.get(index).map_or(0, |value| {
        let bits = value.to_bits();
        if bits >> 48 == POINTER_TAG >> 48 {
            (bits & PTR_MASK) as i64
        } else {
            0
        }
    })
}

/// `res.prependListener(event, cb)` / `res.prependOnceListener(event, cb)`.
pub(crate) unsafe fn prepend(handle: Handle, args: &[f64], once: bool) -> f64 {
    let listener = args
        .get(1)
        .copied()
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));
    // ValueTypeofTag::Function: Node's `checkListener` runs before registration.
    if unsafe { js_value_typeof_tag(listener) } != 5 {
        let received = describe_received(listener);
        perry_ffi::throw_with_code(
            &format!("The \"listener\" argument must be of type function. Received {received}"),
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        );
    }
    let (Some(event), callback) = (event_arg(args), callback_arg(args, 1)) else {
        return self_value(handle);
    };
    if callback == 0 {
        return self_value(handle);
    }
    let roots = perry_ffi::TransientRootScope::enter();
    let callback = roots.root_addr(callback);
    let entry = if once {
        crate::client_request_surface::create_client_once_wrapper(
            handle,
            &event,
            callback.get(),
            true,
        )
    } else {
        callback.get()
    };
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        im.listeners
            .entry(event.clone())
            .or_default()
            .insert(0, entry);
        if once {
            im.read.once_targets.push((entry, callback.get()));
        }
    });
    crate::client_incoming_read::on_listener_added(handle, &event);
    self_value(handle)
}

/// The listener a registered entry stands for: a `once` wrapper's original.
fn original_of(im: &IncomingMessageHandle, entry: i64) -> i64 {
    im.read
        .once_targets
        .iter()
        .find(|(wrapper, _)| *wrapper == entry)
        .map_or(entry, |(_, original)| *original)
}

/// `res.listenerCount(event[, listener])`.
pub(crate) fn listener_count(handle: Handle, args: &[f64]) -> f64 {
    let Some(event) = event_arg(args) else {
        return 0.0;
    };
    let listener = callback_arg(args, 1);
    let internal = if event == "end" {
        response_on_end_function(handle).filter(|_| listener != 0)
    } else {
        None
    };
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        let user = im.listeners.get(&event).map_or(0, |entries| {
            entries
                .iter()
                .filter(|entry| {
                    listener == 0 || **entry == listener || original_of(im, **entry) == listener
                })
                .count()
        });
        let implicit = usize::from(
            event == "end"
                && im.read.response_on_end
                && (listener == 0 || internal == Some(listener)),
        );
        (user + implicit) as f64
    })
    .unwrap_or(0.0)
}

/// `res.listeners(event)` (originals) / `res.rawListeners(event)` (the `once`
/// wrappers, which carry the original as `.listener`).
pub(crate) fn listeners(handle: Handle, args: &[f64], raw: bool) -> f64 {
    let event = event_arg(args).unwrap_or_default();
    let internal = if event == "end" {
        response_on_end_function(handle)
    } else {
        None
    };
    let entries = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        let mut entries: Vec<i64> = internal.into_iter().collect();
        entries.extend(
            im.listeners
                .get(&event)
                .into_iter()
                .flatten()
                .map(|entry| if raw { *entry } else { original_of(im, *entry) }),
        );
        entries
    })
    .unwrap_or_default();
    let scope = perry_ffi::TransientRootScope::enter();
    let entries = scope.root_addrs(&entries);
    let array = unsafe { perry_ffi::js_array_alloc(entries.len() as u32) };
    let mut array = scope.root_nanbox(f64::from_bits(JsValue::from_object_ptr(array).bits()));
    for entry in entries {
        let current = JsValue::from_bits(array.get().to_bits()).as_pointer::<ArrayHeader>();
        let grown = unsafe {
            perry_ffi::js_array_push(current, JsValue::from_object_ptr(entry.get() as *mut u8))
        };
        array = scope.root_nanbox(f64::from_bits(JsValue::from_object_ptr(grown).bits()));
    }
    array.get()
}

/// `res.eventNames()`: events with a listener, in the order each key was
/// created.
pub(crate) fn event_names(handle: Handle) -> f64 {
    let names = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        im.read
            .event_order
            .iter()
            .filter(|event| {
                (event.as_str() == "end" && im.read.response_on_end)
                    || im
                        .listeners
                        .get(event.as_str())
                        .is_some_and(|l| !l.is_empty())
            })
            .cloned()
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let scope = perry_ffi::TransientRootScope::enter();
    let array = unsafe { perry_ffi::js_array_alloc(names.len() as u32) };
    let mut array = scope.root_nanbox(f64::from_bits(JsValue::from_object_ptr(array).bits()));
    for name in names {
        let value = JsValue::from_string_ptr(alloc_string(&name).as_raw());
        let current = JsValue::from_bits(array.get().to_bits()).as_pointer::<ArrayHeader>();
        let grown = unsafe { perry_ffi::js_array_push(current, value) };
        array = scope.root_nanbox(f64::from_bits(JsValue::from_object_ptr(grown).bits()));
    }
    array.get()
}

/// `res.removeAllListeners([event])`. Dropping every `'readable'` listener
/// leaves paused mode, as `removeListener` does.
pub(crate) fn remove_all(handle: Handle, args: &[f64]) -> f64 {
    // Only an omitted argument clears every event; an explicit non-string
    // names a key no listener here can have.
    let all = args.is_empty();
    let event = event_arg(args);
    if !all && event.is_none() {
        return self_value(handle);
    }
    let left_readable = with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        match &event {
            Some(event) => {
                im.listeners.remove(event);
                if event == "end" {
                    im.read.response_on_end = false;
                }
            }
            None => {
                im.listeners.clear();
                im.read.response_on_end = false;
            }
        }
        if !im.read.response_on_end {
            im.read.response_on_end_fn = 0;
        }
        let live: Vec<i64> = im.listeners.values().flatten().copied().collect();
        im.read
            .once_targets
            .retain(|(wrapper, _)| live.contains(wrapper));
        let readable_gone = im.read.readable_listening
            && !im.listeners.get("readable").is_some_and(|l| !l.is_empty());
        if readable_gone {
            im.read.readable_listening = false;
        }
        readable_gone
    })
    .unwrap_or(false);
    if left_readable {
        crate::client_incoming_read::queue_drain(handle);
    }
    self_value(handle)
}

/// Node's rendering of a rejected argument (`type string ('3')`, `undefined`).
pub(crate) fn describe_received(value: f64) -> String {
    let received = unsafe { js_runtime_describe_received(value) };
    JsValue::from_bits(received.to_bits())
        .to_owned_string()
        .unwrap_or_default()
}

/// Whether `value` is a KeyObject or CryptoKey. It is stored as a string or a
/// buffer, so a body would take its key for text or bytes.
pub(crate) fn is_key(value: f64) -> bool {
    unsafe extern "C" {
        fn js_util_types_is_key_object(value: f64) -> f64;
        fn js_util_types_is_crypto_key(value: f64) -> f64;
    }
    unsafe {
        js_util_types_is_key_object(value).to_bits() == TAG_TRUE
            || js_util_types_is_crypto_key(value).to_bits() == TAG_TRUE
    }
}

/// The number given to `setMaxListeners(n)`, validated as Node's
/// `validateNumber(n, ..., 0)`.
pub(crate) fn max_listeners_arg(args: &[f64]) -> f64 {
    let value = args
        .first()
        .copied()
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));
    if !JsValue::from_bits(value.to_bits()).is_number() {
        let received = describe_received(value);
        perry_ffi::throw_with_code(
            &format!(
                "The \"setMaxListeners\" argument must be of type number. Received {received}"
            ),
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        );
    }
    let n = JsValue::from_bits(value.to_bits()).to_number();
    if n.is_nan() || n < 0.0 {
        crate::agent::throw_out_of_range("setMaxListeners", ">= 0", n);
    }
    n
}

/// `res.setMaxListeners(n)`.
pub(crate) fn set_max_listeners(handle: Handle, args: &[f64]) -> f64 {
    let n = max_listeners_arg(args);
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
        im.read.max_listeners = Some(n);
    });
    self_value(handle)
}

/// `res.getMaxListeners()`.
pub(crate) fn get_max_listeners(handle: Handle) -> f64 {
    with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| im.read.max_listeners)
        .flatten()
        .unwrap_or(DEFAULT_MAX_LISTENERS)
}
