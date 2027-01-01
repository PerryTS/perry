//! The `EventEmitter` members of the HTTP/2 objects that are handles: a
//! session, a stream, and the compat request and response.

use perry_ffi::{JsThis, TransientRootScope, get_handle, get_handle_mut};

use super::server_stream::{self, function_arg};
use super::*;
use crate::server::request::{self, IncomingMessage, STREAM_TIMEOUT, create_im_once_wrapper};
use crate::server::response::{self, ServerResponse};

const NEW: &str = "newListener";
const REMOVED: &str = "removeListener";

static METHODS: [&[u8]; 15] = [
    b"on",
    b"addListener",
    b"once",
    b"prependListener",
    b"prependOnceListener",
    b"removeListener",
    b"off",
    b"removeAllListeners",
    b"listenerCount",
    b"listeners",
    b"rawListeners",
    b"eventNames",
    b"emit",
    b"setMaxListeners",
    b"getMaxListeners",
];

/// Which record keeps the listeners of an event.
enum Owner {
    Session,
    Stream,
    Request,
    Response,
}

/// Where the listeners of `event` are. A stream's `'data'`, `'end'` and
/// `'readable'` belong to the message it reads.
fn home(handle: i64, event: &str) -> Option<(Owner, i64)> {
    if get_handle::<Http2StreamHandle>(handle).is_some() {
        let reader = server_stream::reader(handle);
        let reads =
            matches!(event, "data" | "end" | "readable") && request::message(reader).is_some();
        return Some(if reads {
            (Owner::Request, reader)
        } else {
            (Owner::Stream, handle)
        });
    }
    if get_handle::<Http2SessionHandle>(handle).is_some() {
        return Some((Owner::Session, handle));
    }
    if get_handle::<IncomingMessage>(handle).is_some_and(|im| im.http2_compat) {
        return Some((Owner::Request, handle));
    }
    let response = get_handle::<ServerResponse>(handle)?;
    response.http2_compat.then_some((Owner::Response, handle))
}

fn lists(owner: &Owner, home: i64) -> Option<&'static mut HashMap<String, Vec<i64>>> {
    match owner {
        Owner::Session => get_handle_mut::<Http2SessionHandle>(home).map(|s| &mut s.listeners),
        Owner::Stream => get_handle_mut::<Http2StreamHandle>(home).map(|s| &mut s.listeners),
        Owner::Request => request::message_mut(home).map(|im| &mut im.listeners),
        Owner::Response => get_handle_mut::<ServerResponse>(home).map(|sr| &mut sr.listeners),
    }
}

/// What `setMaxListeners()` gave. Perry warns of no leak.
fn max_listeners(handle: i64) -> Option<&'static mut f64> {
    Some(match home(handle, "")? {
        (Owner::Session, home) => &mut get_handle_mut::<Http2SessionHandle>(home)?.max_listeners,
        (Owner::Stream, home) => &mut get_handle_mut::<Http2StreamHandle>(home)?.max_listeners,
        (Owner::Request, home) => &mut get_handle_mut::<IncomingMessage>(home)?.max_listeners,
        (Owner::Response, home) => &mut get_handle_mut::<ServerResponse>(home)?.max_listeners,
    })
}

/// The listeners of `event` at this moment. A `once` one removes itself when it
/// runs.
pub(super) fn listeners_of(handle: i64, event: &str) -> Vec<i64> {
    let lists = home(handle, event).and_then(|(owner, home)| lists(&owner, home));
    let listeners = lists.and_then(|lists| lists.get(event).cloned());
    listeners.unwrap_or_default()
}

/// The name of the member `name` when `handle` has it.
pub(crate) fn method(handle: i64, name: &str) -> Option<&'static [u8]> {
    let method = METHODS.iter().find(|method| **method == name.as_bytes())?;
    home(handle, "").map(|_| *method)
}

/// `'newListener'` or `'removeListener'`, for `listener` of `event`.
fn announce(handle: i64, change: &str, event: &str, listener: i64) {
    if listeners_of(handle, change).is_empty() {
        return;
    }
    let scope = TransientRootScope::enter();
    let listener = scope.root_nanbox(request::raw_listener(listener));
    let event = string_value(event);
    emit_now(handle, change, &[event, listener.get()]);
}

pub(crate) fn add(handle: i64, event: &str, callback: i64, once: bool, first: bool) {
    let scope = TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    announce(handle, NEW, event, callback.get());
    let Some((owner, home)) = home(handle, event) else {
        return;
    };
    let callback = scope.root_addr(if once {
        create_im_once_wrapper(handle, event, callback.get())
    } else {
        callback.get()
    });
    match owner {
        Owner::Request => {
            let name = alloc_string(event);
            unsafe { request::js_node_http_im_on(home, name.as_raw(), callback.get()) };
        }
        Owner::Response => {
            let name = alloc_string(event);
            unsafe { response::js_node_http_res_on(home, name.as_raw(), callback.get()) };
        }
        Owner::Session | Owner::Stream => {
            if let Some(lists) = lists(&owner, home) {
                let list = lists.entry(event.to_string()).or_default();
                list.push(callback.get());
            }
        }
    }
    let list = lists(&owner, home).and_then(|lists| lists.get_mut(event));
    if let Some(list) = list.filter(|list| first && !list.is_empty()) {
        list.rotate_right(1);
    }
}

/// Remove the last listener that is `callback` or its `once`; whether it was
/// there.
pub(crate) fn remove(handle: i64, event: &str, callback: i64) -> bool {
    // As Node does, the last listener of an event is told as the program gave
    // it, and any other as the caller names it.
    let told = match listeners_of(handle, event)[..] {
        [] => return false,
        [only] => original(only),
        _ => callback,
    };
    let scope = TransientRootScope::enter();
    let told = scope.root_addr(told);
    let removed = match home(handle, event) {
        // The flow of a request follows its listeners.
        Some((Owner::Request, home)) => request::remove_listener(home, event, callback),
        Some((owner, home)) => {
            lists(&owner, home).is_some_and(|lists| request::remove_from(lists, event, callback))
        }
        None => false,
    };
    if removed {
        announce(handle, REMOVED, event, told.get());
    }
    removed
}

/// The events that have a listener. Node lists them by registration, which the
/// records do not keep, so the order here is by name.
fn names(handle: i64) -> Vec<String> {
    let mut names = Vec::new();
    for event in ["", "data"] {
        let Some(lists) = home(handle, event).and_then(|(owner, home)| lists(&owner, home)) else {
            continue;
        };
        let live = lists.iter().filter(|(name, list)| {
            !list.is_empty() && name.as_str() != STREAM_TIMEOUT && !names.contains(*name)
        });
        let live: Vec<String> = live.map(|(name, _)| name.clone()).collect();
        names.extend(live);
    }
    names.sort();
    names
}

/// Run `method` of a session, a stream or a compat object.
pub(crate) fn dispatch(handle: i64, method: &str, args: &[f64]) -> Option<f64> {
    self::method(handle, method)?;
    let this = handle_to_pointer_f64(handle);
    let named = args.first().filter(|name| name.to_bits() != TAG_UNDEFINED);
    let event = named
        .and_then(|name| raw_event_name(*name))
        .unwrap_or_default();
    let callback = || function_arg("listener", args.get(1).copied());
    Some(match method {
        "on" | "addListener" | "once" | "prependListener" | "prependOnceListener" => {
            let once = matches!(method, "once" | "prependOnceListener");
            add(
                handle,
                &event,
                callback(),
                once,
                method.starts_with("prepend"),
            );
            this
        }
        "removeListener" | "off" => {
            remove(handle, &event, callback());
            this
        }
        "removeAllListeners" => {
            let mut events = match named {
                Some(_) => vec![event],
                None => names(handle),
            };
            events.sort_by_key(|event| event == REMOVED);
            for event in events {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_of(handle, &event));
                for listener in listeners.iter().rev() {
                    remove(handle, &event, listener.get());
                }
            }
            this
        }
        "listenerCount" => {
            let of = closure_arg(args.get(1).copied());
            let is_it = |listener: &i64| of == 0 || of == *listener || of == original(*listener);
            listeners_of(handle, &event)
                .iter()
                .filter(|l| is_it(l))
                .count() as f64
        }
        "listeners" => {
            let listeners = listeners_of(handle, &event);
            let listeners: Vec<i64> = listeners.iter().map(|l| original(*l)).collect();
            array_of(&listeners, |listener| handle_to_pointer_f64(*listener))
        }
        "rawListeners" => {
            let scope = TransientRootScope::enter();
            let listeners = scope.root_addrs(&listeners_of(handle, &event));
            array_of(&listeners, |listener| request::raw_listener(listener.get()))
        }
        "eventNames" => array_of(&names(handle), |name| string_value(name)),
        "emit" => bool_value(emit_now(handle, &event, args.get(1..).unwrap_or(&[]))),
        "setMaxListeners" => {
            *max_listeners(handle)? = crate::client_incoming_emitter::max_listeners_arg(args);
            this
        }
        "getMaxListeners" => *max_listeners(handle)?,
        _ => return None,
    })
}

/// The callback the program gave for `listener`.
fn original(listener: i64) -> i64 {
    request::once_target(listener).unwrap_or(listener)
}

fn array_of<T>(items: &[T], value: impl Fn(&T) -> f64) -> f64 {
    let scope = TransientRootScope::enter();
    let items: Vec<_> = items
        .iter()
        .map(|item| scope.root_nanbox(value(item)))
        .collect();
    headers::array(&items)
}

/// `emit()` by the program: a throw reaches it.
fn emit_now(handle: i64, event: &str, args: &[f64]) -> bool {
    let scope = TransientRootScope::enter();
    let listeners = scope.root_addrs(&listeners_of(handle, event));
    let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
    if listeners.is_empty() {
        if event == "error" {
            let error = args.first().map(|error| error.get());
            perry_ffi::throw_program_value(error.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
        }
        return false;
    }
    for listener in &listeners {
        // SAFETY: The listener and its arguments are rooted, and nothing
        // collects between their last read and the call.
        unsafe {
            let listener = JsClosure::from_raw(listener.get() as *const RawClosureHeader);
            let args: Vec<f64> = args.iter().map(|arg| arg.get()).collect();
            if !listener.is_null() {
                listener.call_slice(JsThis::from_f64(handle_to_pointer_f64(handle)), &args);
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn nothing(_: *const RawClosureHeader, _: JsThis) -> f64 {
        0.0
    }

    static NOTHING: perry_ffi::JsFunctionInfo =
        perry_ffi::JsFunctionInfo::of(nothing as perry_ffi::JsBody0);

    #[test]
    fn a_once_listener_keeps_its_place_and_is_removed_by_its_callback() {
        crate::test_runtime::initialize();
        let scope = TransientRootScope::enter();
        let callback = || scope.root_addr(perry_ffi::alloc_closure(&NOTHING, 0) as i64);
        let (a, b, c) = (callback(), callback(), callback());
        let mut response = ServerResponse::new();
        response.http2_compat = true;
        let session = perry_ffi::register_handle(test_client_session(0));
        for handle in [session, perry_ffi::register_handle(response)] {
            add(handle, "finish", a.get(), false, false);
            add(handle, "finish", b.get(), true, false);
            add(handle, "finish", c.get(), true, true);
            let order: Vec<i64> = listeners_of(handle, "finish")
                .into_iter()
                .map(original)
                .collect();
            assert_eq!(order, [c.get(), a.get(), b.get()]);
            assert!(remove(handle, "finish", b.get()));
            assert!(!remove(handle, "finish", b.get()));
            assert_eq!(names(handle), ["finish"]);
            dispatch(handle, "removeAllListeners", &[]);
            assert!(names(handle).is_empty());
            perry_ffi::drop_handle(handle);
        }
    }
}
