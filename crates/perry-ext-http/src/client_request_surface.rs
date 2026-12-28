use super::*;

#[derive(Default)]
pub(super) struct ClientRequestSurfaceState {
    aborted: bool,
    pub(super) destroyed: bool,
    /// `url` as the constructor parsed it, until the transport takes it.
    pub(super) parsed_url: Option<url::Url>,
    /// The request-target where it is not the path of `url`
    /// ([`crate::request_target::Target::written`]).
    pub(super) written_target: Option<String>,
}

unsafe extern "C" {
    fn js_class_method_bind(
        instance: f64,
        method_name_ptr: *const u8,
        method_name_len: usize,
    ) -> f64;
    fn js_closure_call_array(
        closure: i64,
        this: perry_ffi::JsThis,
        args: *const f64,
        args_len: i64,
    ) -> f64;
    fn js_object_set_field_by_name(object: *mut ObjectHeader, key: *const StringHeader, value: f64);
    /// `[name, value]` pairs of a `Map` or a `Headers`; `undefined` for anything else.
    fn js_node_setheaders_entries(value: f64) -> f64;
}

pub(crate) fn create_client_once_wrapper(
    handle: Handle,
    event: &str,
    callback: i64,
    factory_callback: bool,
) -> i64 {
    if callback == 0 {
        return 0;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    let event = scope.root_nanbox(f64::from_bits(
        JsValue::from_string_ptr(alloc_string(event).as_raw()).bits(),
    ));
    let wrapper = perry_ffi::alloc_closure(&CLIENT_ONCE_WRAPPER_INFO, 5);
    let wrapper = scope.root_addr(wrapper as i64);
    let wrapper_ptr = wrapper.get() as *mut RawClosureHeader;
    unsafe {
        perry_ffi::set_closure_capture_f64(
            wrapper_ptr,
            0,
            crate::client_payloads::handle_capture(handle),
        );
        perry_ffi::set_closure_capture_f64(wrapper_ptr, 1, event.get());
        perry_ffi::set_closure_capture_f64(
            wrapper_ptr,
            2,
            f64::from_bits(
                perry_ffi::JsValue::from_object_ptr(callback.get() as usize as *mut u8).bits(),
            ),
        );
        perry_ffi::set_closure_capture_f64(
            wrapper_ptr,
            3,
            f64::from_bits(
                perry_ffi::JsValue::from_object_ptr(wrapper.get() as usize as *mut u8).bits(),
            ),
        );
        perry_ffi::set_closure_capture_f64(wrapper_ptr, 4, bool_value(factory_callback));
    }
    // Every request has a factory callback, and only `rawListeners` shows its
    // wrapper.
    if !factory_callback {
        name_listener(wrapper.get());
    }
    wrapper.get()
}

/// `wrapper.listener`, the callback a `once` wrapper stands for.
fn name_listener(wrapper: i64) {
    let scope = perry_ffi::TransientRootScope::enter();
    let wrapper = scope.root_addr(wrapper);
    let key = scope.root_nanbox(string_value("listener"));
    unsafe {
        js_object_set_field_by_name(
            wrapper.get() as *mut ObjectHeader,
            (key.get().to_bits() & PTR_MASK) as *const StringHeader,
            perry_ffi::closure_capture_f64(wrapper.get() as *const RawClosureHeader, 2),
        );
    }
}

extern "C" fn client_once_wrapper(
    closure: *const RawClosureHeader,
    this: perry_ffi::JsThis,
    rest: f64,
) -> f64 {
    unsafe {
        let handle = crate::client_payloads::capture_handle_at(closure, 0);
        let event_value = perry_ffi::closure_capture_f64(closure, 1);
        let callback_value = perry_ffi::closure_capture_f64(closure, 2);
        let wrapper_value = perry_ffi::closure_capture_f64(closure, 3);
        let factory_callback =
            JsValue::from_bits(perry_ffi::closure_capture_f64(closure, 4).to_bits()).is_bool()
                && JsValue::from_bits(perry_ffi::closure_capture_f64(closure, 4).to_bits())
                    .to_bool();
        let callback = (callback_value.to_bits() & PTR_MASK) as i64;
        let wrapper = (wrapper_value.to_bits() & PTR_MASK) as i64;
        // Heap or inline SSO event name (#11519).
        let event = JsValue::from_bits(event_value.to_bits())
            .to_owned_string()
            .unwrap_or_default();
        let removed = with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
            if factory_callback {
                if request.response_raw_wrapper == wrapper {
                    request.response_callback = 0;
                    request.response_raw_wrapper = 0;
                    return true;
                }
                return false;
            }
            let Some(listeners) = request.listeners.get_mut(&event) else {
                return false;
            };
            let Some(position) = listeners
                .iter()
                .rposition(|listener| listener.once && listener.raw_wrapper == wrapper)
            else {
                return false;
            };
            listeners.remove(position);
            true
        })
        .or_else(|| {
            with_handle_mut::<IncomingMessageHandle, _, _>(handle, |response| {
                let Some(listeners) = response.listeners.get_mut(&event) else {
                    return false;
                };
                let Some(position) = listeners.iter().rposition(|entry| *entry == wrapper) else {
                    return false;
                };
                listeners.remove(position);
                if event == "readable" && listeners.is_empty() {
                    response.read.readable_listening = false;
                }
                // The root scanner traces `once_targets`: a stale entry keeps
                // the fired listener alive with the response.
                response
                    .read
                    .once_targets
                    .retain(|(entry, _)| *entry != wrapper);
                true
            })
        })
        .or_else(|| {
            with_handle_mut::<crate::server::IncomingMessage, _, _>(handle, |request| {
                let Some(listeners) = request.listeners.get_mut(&event) else {
                    return false;
                };
                let Some(position) = listeners.iter().rposition(|entry| *entry == wrapper) else {
                    return false;
                };
                listeners.remove(position);
                true
            })
        })
        .unwrap_or(false);
        if !removed || callback == 0 {
            return undefined_value();
        }
        let value = JsValue::from_bits(rest.to_bits());
        if !value.is_pointer() {
            return js_closure_call_array(callback, this, std::ptr::null(), 0);
        }
        let array = value.as_pointer::<ArrayHeader>();
        if array.is_null() {
            return js_closure_call_array(callback, this, std::ptr::null(), 0);
        }
        let args: Vec<f64> = (0..(*array).length)
            .map(|index| f64::from_bits(perry_ffi::js_array_get(array, index).bits()))
            .collect();
        js_closure_call_array(callback, this, args.as_ptr(), args.len() as i64)
    }
}

fn undefined_value() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn null_value() -> f64 {
    f64::from_bits(TAG_NULL)
}

fn bool_value(value: bool) -> f64 {
    f64::from_bits(JsValue::from_bool(value).bits())
}

fn string_value(value: &str) -> f64 {
    f64::from_bits(JsValue::from_string_ptr(alloc_string(value).as_raw()).bits())
}

fn handle_value(handle: Handle) -> f64 {
    f64::from_bits(perry_ffi::JsValue::from_handle(handle as u64).bits())
}

fn is_client_request_handle(handle: Handle) -> bool {
    get_handle_mut::<ClientRequestHandle>(handle).is_some()
}

fn with_state_mut<T>(handle: Handle, f: impl FnOnce(&mut ClientRequestSurfaceState) -> T) -> T {
    match get_handle_mut::<ClientRequestHandle>(handle) {
        Some(request) => f(&mut request.surface),
        None => f(&mut ClientRequestSurfaceState::default()),
    }
}

/// The program listens for `event`.
pub(crate) fn note_listener(handle: Handle, event: &str) {
    if event == "finish" {
        client_stream::watch(handle);
    }
}

/// Whether `req.destroy()` has been called on this request (#4905 —
/// the timeout drain path checks this to emit the coded ECONNRESET).
pub(crate) fn request_destroyed(handle: Handle) -> bool {
    with_state_mut(handle, |state| state.destroyed)
}

/// The error of a request that ends without a response.
pub(crate) fn hang_up(request: Handle) {
    let error = perry_ffi::error_value_with_code(
        "socket hang up",
        "ECONNRESET",
        perry_ffi::ErrorKind::Error,
    );
    with_handle_mut::<ClientRequestHandle, _, _>(request, |req| {
        req.program_error_bits = error.bits();
    });
}

/// Whether the program called `req.abort()`.
pub(crate) fn request_aborted(handle: Handle) -> bool {
    with_state_mut(handle, |state| state.aborted)
}

/// `setHeader` and `appendHeader`.
fn store_header(handle: Handle, name: &str, value: f64, append: bool) {
    let scope = perry_ffi::TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    client_stream::check_open_head(handle, if append { "append" } else { "set" });
    header_values::validate(0, name, value.get());
    let old = get_handle::<ClientRequestHandle>(handle)
        .filter(|_| append)
        .and_then(|req| req.headers.get(name));
    let value = match old {
        Some(old) => header_values::appended(old, value.get()),
        None => value.get(),
    };
    if let Some(req) = get_handle_mut::<ClientRequestHandle>(handle) {
        match old {
            Some(_) => req.headers.replace(name, value),
            None => req.headers.set(name, value),
        }
        note_removed(req, name, false);
    }
}

pub(crate) fn set_header(handle: Handle, name: &str, value: f64) {
    store_header(handle, name, value, false);
}

/// Whether the program took out `name`, which Node adds to a head by itself.
fn note_removed(req: &mut ClientRequestHandle, name: &str, removed: bool) {
    let fields = &mut req.out.removed;
    match name.to_ascii_lowercase().as_str() {
        "connection" => fields.connection = removed,
        "content-length" => fields.length = removed,
        "transfer-encoding" => fields.encoding = removed,
        _ => {}
    }
}

fn set_headers(handle: Handle, headers: f64) {
    client_stream::check_open_head(handle, "set");
    let scope = perry_ffi::TransientRootScope::enter();
    let headers = scope.root_nanbox(headers);
    let entries = scope.root_nanbox(unsafe { js_node_setheaders_entries(headers.get()) });
    if entries.get().to_bits() == TAG_UNDEFINED {
        crate::server::http2_server::server_stream::throw_invalid_type(
            "headers",
            "an instance of Headers or Map",
            headers.get(),
        );
    }
    // Node sets the cookies after every other field.
    for cookies in [false, true] {
        for index in 0..header_values::array_len(entries.get()) {
            let pair = scope.root_nanbox(header_values::array_get(entries.get(), index));
            let name = header_values::string(header_values::array_get(pair.get(), 0));
            if (name == "set-cookie") == cookies {
                set_header(handle, &name, header_values::array_get(pair.get(), 1));
            }
        }
    }
}

fn get_header(handle: Handle, name: Option<String>) -> f64 {
    get_handle::<ClientRequestHandle>(handle)
        .zip(name)
        .and_then(|(req, name)| req.headers.get(&name))
        .unwrap_or_else(undefined_value)
}

fn has_header(handle: Handle, name: Option<String>) -> f64 {
    let own = get_handle::<ClientRequestHandle>(handle)
        .zip(name)
        .is_some_and(|(req, name)| req.headers.get(&name).is_some());
    bool_value(own)
}

fn remove_header(handle: Handle, name: Option<String>) -> f64 {
    client_stream::check_open_head(handle, "remove");
    if let Some((req, name)) = get_handle_mut::<ClientRequestHandle>(handle).zip(name) {
        req.headers.remove(&name);
        note_removed(req, &name, true);
    }
    undefined_value()
}

fn header_names(handle: Handle, raw: bool) -> Vec<String> {
    get_handle::<ClientRequestHandle>(handle).map_or(Vec::new(), |req| {
        let spelled = |name: &str| match raw {
            true => name.to_string(),
            false => name.to_ascii_lowercase(),
        };
        req.headers.names().map(spelled).collect()
    })
}

fn headers_object(handle: Handle) -> f64 {
    let names = header_names(handle, false);
    let values: Vec<f64> = get_handle::<ClientRequestHandle>(handle).map_or(Vec::new(), |req| {
        req.headers.values().map(f64::from_bits).collect()
    });
    header_values::header_object(&names, &values)
}

/// `{ name: <class name> }` — stands in for `<handle>.constructor` so
/// `out.constructor.name` discriminates ClientRequest/ServerResponse the
/// way the corpus outgoing-message tests expect (#4909).
pub(crate) fn constructor_object(name: &str) -> f64 {
    f64::from_bits(
        perry_ffi::alloc_null_proto_object(&[(
            "name",
            JsValue::from_string_ptr(alloc_string(name).as_raw()),
        )])
        .bits(),
    )
}

fn socket_value(handle: Handle) -> f64 {
    if !is_client_request_handle(handle) {
        return undefined_value();
    }
    if let Some(socket) = get_handle_mut::<ClientRequestHandle>(handle)
        .map(|request| request.socket_handle)
        .filter(|socket| *socket != 0)
    {
        // A heap Socket's address, so its box is the one `res.socket` has.
        return f64::from_bits(JsValue::from_object_ptr(socket as usize as *mut u8).bits());
    }
    f64::from_bits(JsValue::NULL.bits())
}

fn state_bool(handle: Handle, property: &str) -> f64 {
    let ended = get_handle_mut::<ClientRequestHandle>(handle)
        .map(|req| req.ended)
        .unwrap_or(false);
    bool_value(match property {
        "aborted" => with_state_mut(handle, |state| state.aborted),
        "destroyed" => with_state_mut(handle, |state| state.destroyed),
        "closed" => get_handle::<ClientRequestHandle>(handle).is_none_or(|req| req.close_emitted),
        "finished" | "writableEnded" => ended,
        "writableFinished" => client_stream::finished(handle),
        "headersSent" => {
            get_handle::<ClientRequestHandle>(handle).is_some_and(|req| req.out.rendered())
        }
        "writableNeedDrain" => {
            !ended
                && !client_events::request_gone(handle)
                && get_handle_mut::<ClientRequestHandle>(handle)
                    .is_some_and(|req| req.out.need_drain)
        }
        "reusedSocket" => get_handle_mut::<ClientRequestHandle>(handle)
            .map(|request| request.reused_socket)
            .unwrap_or(false),
        _ => false,
    })
}

fn string_arg(args: &[f64], index: usize) -> Option<String> {
    args.get(index)
        .copied()
        .and_then(|value| unsafe { extract_string_value(value) })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ext_http_client_request_is_handle(handle: Handle) -> i32 {
    if is_client_request_handle(handle) {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_get_header(
    handle: Handle,
    name_ptr: *const StringHeader,
) -> f64 {
    get_header(handle, unsafe { read_str(name_ptr) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_has_header(
    handle: Handle,
    name_ptr: *const StringHeader,
) -> f64 {
    has_header(handle, unsafe { read_str(name_ptr) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_remove_header(
    handle: Handle,
    name_ptr: *const StringHeader,
) -> f64 {
    remove_header(handle, unsafe { read_str(name_ptr) })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_get_header_names(handle: Handle) -> f64 {
    header_values::key_array(&header_names(handle, false))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_get_raw_header_names(handle: Handle) -> f64 {
    header_values::key_array(&header_names(handle, true))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_get_headers(handle: Handle) -> f64 {
    headers_object(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_abort(handle: Handle) -> f64 {
    if is_client_request_handle(handle) {
        let already = with_state_mut(handle, |state| {
            let was = state.aborted;
            state.aborted = true;
            state.destroyed = true;
            was
        });
        if !already {
            // Node: `abort()` tears the exchange down — a later `end()`
            // must not dispatch, no `'error'` fires, and the (legacy)
            // `'abort'` event precedes the once-only `'close'`. Both edges
            // are deferred until after the current JS callback returns.
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                req.completed = true;
            });
            // Close the exchange's socket too, so the peer sees the abort.
            crate::client_turnloop::cancel(handle);
            push_event(PendingHttpEvent::Abort {
                request_handle: handle,
            });
        }
    }
    undefined_value()
}

fn response_is_open(incoming: Handle) -> bool {
    perry_ffi::with_handle::<IncomingMessageHandle, _, _>(incoming, |im| {
        !im.complete && !im.read.destroyed
    })
    .unwrap_or(false)
}

/// The end of a request the program aborted, after its `'abort'`. A response
/// under way closes with it.
pub(crate) unsafe fn end_aborted(handle: Handle) {
    let (incoming, assigned) = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
        (req.incoming_handle, req.out.assigned)
    })
    .unwrap_or_default();
    if incoming == 0 && assigned && is_open(handle) {
        hang_up(handle);
    }
    unsafe {
        if response_is_open(incoming) {
            client_incoming_read::mark_destroyed(incoming);
            finish_agent_request(handle, false);
            client_events::handle_response_destroyed_event(handle);
        } else {
            end_request(handle);
        }
    }
}

/// Take down the socket of a request whose response was destroyed unread. The
/// response's queued edges emit the request's `'close'`; until then
/// `req.destroyed` is false, as in Node.
pub(crate) fn abandon(handle: Handle) {
    with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| req.completed = true);
    crate::client_turnloop::cancel(handle);
    // SAFETY: called from a JS callback's native frame, like `req.destroy()`.
    unsafe { finish_agent_request(handle, false) };
}

/// The request has not emitted `'close'`.
pub(crate) fn is_open(handle: Handle) -> bool {
    with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| !req.close_emitted).unwrap_or(false)
}

/// The response's queued edges end this request; see [`abandon`].
pub(crate) fn close_is_owed(handle: Handle) -> bool {
    with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| req.incoming_handle)
        .and_then(|incoming| {
            with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| im.read.request_close)
        })
        .unwrap_or(false)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_destroy(handle: Handle, error: f64) -> Handle {
    if !is_client_request_handle(handle) {
        return handle;
    }
    let given = !matches!(error.to_bits(), TAG_UNDEFINED | TAG_NULL);
    let already = with_state_mut(handle, |state| {
        std::mem::replace(&mut state.destroyed, true)
    });
    if already || close_is_owed(handle) {
        return handle;
    }
    // Node: a request without a response, sent or not, emits the error it was
    // given, or the coded ECONNRESET "socket hang up", then `'close'`. Once a
    // response is streaming, that one is aborted instead
    // (`PendingHttpEvent::ResponseDestroyed`). A request whose response
    // completed just gets the (once-only) `'close'`.
    let mut socket_due = false;
    let (in_flight, incoming) = with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
        let was_completed = req.completed;
        req.completed = true;
        if given && !was_completed {
            req.program_error_bits = error.to_bits();
            client_stream::fail_with(handle, error);
        }
        socket_due = !was_completed && req.socket_due;
        (
            !was_completed && req.incoming_handle == 0,
            if was_completed {
                0
            } else {
                req.incoming_handle
            },
        )
    })
    .unwrap_or((false, 0));
    if socket_due {
        return handle;
    }
    if incoming != 0 && response_is_open(incoming) {
        client_incoming_read::mark_destroyed(incoming);
        crate::client_turnloop::cancel(handle);
        unsafe {
            finish_agent_request(handle, false);
        }
        push_event(PendingHttpEvent::ResponseDestroyed {
            request_handle: handle,
        });
        return handle;
    }
    if in_flight && !given {
        hang_up(handle);
    }
    // Node destroys the socket: the peer sees the close, and nothing more of
    // the exchange is delivered.
    crate::client_turnloop::cancel(handle);
    unsafe {
        end_request(handle);
    }
    crate::client_payloads::park_client_exchange(handle);
    handle
}

/// `req.cork()`. A call without arguments that has no static route is taken for
/// a property read, so each of these has one.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_cork(handle: Handle) -> f64 {
    client_stream::cork(handle);
    undefined_value()
}

/// `req.uncork()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_uncork(handle: Handle) -> f64 {
    client_stream::uncork(handle);
    undefined_value()
}

/// `req.clearTimeout([callback])`, which is `setTimeout(0, callback)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_clear_timeout(handle: Handle, callback: i64) -> f64 {
    // SAFETY: the same handle and callback word this entry was given.
    unsafe { client_outgoing::js_http_set_timeout_full(handle, 0.0, callback) };
    undefined_value()
}

/// `req.setNoDelay([noDelay])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_set_no_delay(handle: Handle, on: f64) -> f64 {
    client_stream::on_socket(handle, "setNoDelay", &[on]);
    undefined_value()
}

/// `req.setSocketKeepAlive([enable][, initialDelay])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_set_keep_alive(
    handle: Handle,
    on: f64,
    delay: f64,
) -> f64 {
    client_stream::on_socket(handle, "setKeepAlive", &[on, delay]);
    undefined_value()
}

/// Static-dispatch route for `req.flushHeaders()`.
///
/// # Safety
/// FFI entry; `handle` must be a live `ClientRequestHandle` id (or absent).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_flush_headers(
    handle: Handle,
    _arg0: f64,
    _arg1: f64,
) -> f64 {
    client_stream::flush_headers(handle);
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_aborted(handle: Handle) -> f64 {
    state_bool(handle, "aborted")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_destroyed(handle: Handle) -> f64 {
    state_bool(handle, "destroyed")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_finished(handle: Handle) -> f64 {
    state_bool(handle, "finished")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_reused_socket(handle: Handle) -> f64 {
    state_bool(handle, "reusedSocket")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_max_headers_count(handle: Handle) -> f64 {
    let _ = handle;
    null_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_writable_ended(handle: Handle) -> f64 {
    state_bool(handle, "writableEnded")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_writable_finished(handle: Handle) -> f64 {
    state_bool(handle, "writableFinished")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_client_request_socket(handle: Handle) -> f64 {
    socket_value(handle)
}

fn dispatch_property(handle: Handle, property: &str) -> Option<f64> {
    if !is_client_request_handle(handle) {
        return None;
    }
    let method: Option<&'static [u8]> = match property {
        "on" => Some(b"on"),
        "once" => Some(b"once"),
        "addListener" => Some(b"addListener"),
        "prependListener" => Some(b"prependListener"),
        "prependOnceListener" => Some(b"prependOnceListener"),
        "removeListener" => Some(b"removeListener"),
        "off" => Some(b"off"),
        "removeAllListeners" => Some(b"removeAllListeners"),
        "end" => Some(b"end"),
        "write" => Some(b"write"),
        "setHeader" => Some(b"setHeader"),
        "appendHeader" => Some(b"appendHeader"),
        "setHeaders" => Some(b"setHeaders"),
        "addTrailers" => Some(b"addTrailers"),
        "setTimeout" => Some(b"setTimeout"),
        "clearTimeout" => Some(b"clearTimeout"),
        "listenerCount" => Some(b"listenerCount"),
        "listeners" => Some(b"listeners"),
        "rawListeners" => Some(b"rawListeners"),
        "getHeader" => Some(b"getHeader"),
        "hasHeader" => Some(b"hasHeader"),
        "removeHeader" => Some(b"removeHeader"),
        "getHeaderNames" => Some(b"getHeaderNames"),
        "getHeaders" => Some(b"getHeaders"),
        "getRawHeaderNames" => Some(b"getRawHeaderNames"),
        "abort" => Some(b"abort"),
        "destroy" => Some(b"destroy"),
        "flushHeaders" => Some(b"flushHeaders"),
        "cork" => Some(b"cork"),
        "uncork" => Some(b"uncork"),
        "setNoDelay" => Some(b"setNoDelay"),
        "setSocketKeepAlive" => Some(b"setSocketKeepAlive"),
        "onSocket" => Some(b"onSocket"),
        "emit" => Some(b"emit"),
        _ => None,
    };
    if let Some(name) = method {
        return Some(unsafe {
            js_class_method_bind(handle_value(handle), name.as_ptr(), name.len())
        });
    }
    Some(match property {
        "method" => {
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| string_value(&req.method))
                .unwrap_or_else(undefined_value)
        }
        "agent" => crate::request_agent::property(handle)?,
        "protocol" => with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            url::Url::parse(&req.url)
                .map(|u| string_value(&format!("{}:", u.scheme())))
                .unwrap_or_else(|_| string_value(""))
        })
        .unwrap_or_else(undefined_value),
        "host" => with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            let host = url::Url::parse(&req.url)
                .ok()
                .and_then(|u| crate::request_target::bare_host(&u).map(String::from))
                .unwrap_or_default();
            string_value(&host)
        })
        .unwrap_or_else(undefined_value),
        "path" => with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
            string_value(&crate::request_target::path(req))
        })
        .unwrap_or_else(undefined_value),
        // #4909 — `out.constructor.name` discrimination (the corpus
        // outgoing-message tests branch on it). A plain `{ name }` object:
        // the real class object isn't reachable from a raw handle.
        "constructor" => constructor_object("ClientRequest"),
        "aborted" => js_http_client_request_aborted(handle),
        "destroyed" => js_http_client_request_destroyed(handle),
        "closed" => state_bool(handle, "closed"),
        // As in node, it does not change.
        "writable" => bool_value(true),
        "finished" => js_http_client_request_finished(handle),
        "reusedSocket" => js_http_client_request_reused_socket(handle),
        "maxHeadersCount" => js_http_client_request_max_headers_count(handle),
        "writableEnded" => js_http_client_request_writable_ended(handle),
        "writableFinished" => js_http_client_request_writable_finished(handle),
        "writableHighWaterMark" => client_stream::HIGH_WATER_MARK as f64,
        "writableNeedDrain" => state_bool(handle, "writableNeedDrain"),
        "writableObjectMode" => bool_value(false),
        // As in node, whose `destroy(error)` does not set it for a client.
        "errored" => null_value(),
        "headersSent" => state_bool(handle, "headersSent"),
        "_header" => client_stream::head_text(handle)
            .map_or(f64::from_bits(JsValue::NULL.bits()), |text| {
                string_value(&text)
            }),
        "writableLength" => client_stream::writable_length(handle) as f64,
        "writableCorked" => {
            get_handle::<ClientRequestHandle>(handle).map_or(0.0, |req| req.out.corked() as f64)
        }
        "socket" | "connection" => js_http_client_request_socket(handle),
        _ => return None,
    })
}

fn dispatch_method(handle: Handle, method: &str, args: &[f64]) -> Option<f64> {
    if !is_client_request_handle(handle) {
        return None;
    }
    // #4909 — the `(encoding?, callback?)` tail rides in args[1]/args[2]
    // as raw NaN-boxed bits for the write/end/setTimeout surfaces.
    let arg_bits = |index: usize| -> i64 {
        args.get(index)
            .map(|v| v.to_bits() as i64)
            .unwrap_or(TAG_UNDEFINED as i64)
    };
    let arg = |index: usize| args.get(index).copied().unwrap_or_else(undefined_value);
    Some(match method {
        "end" => {
            unsafe {
                client_outgoing::js_http_client_request_end_full(
                    handle,
                    args.first().copied().unwrap_or_else(undefined_value),
                    arg_bits(1),
                    arg_bits(2),
                );
            }
            handle_value(handle)
        }
        "write" => unsafe {
            client_outgoing::js_http_client_request_write_full(
                handle,
                args.first().copied().unwrap_or_else(undefined_value),
                arg_bits(1),
                arg_bits(2),
            )
        },
        "setHeader" => {
            let name = string_arg(args, 0).unwrap_or_default();
            let value = args.get(1).copied().unwrap_or_else(undefined_value);
            set_header(handle, &name, value);
            handle_value(handle)
        }
        "appendHeader" => {
            let name = string_arg(args, 0).unwrap_or_default();
            store_header(handle, &name, arg(1), true);
            handle_value(handle)
        }
        "setHeaders" => {
            set_headers(handle, arg(0));
            handle_value(handle)
        }
        "addTrailers" => {
            client_stream::add_trailers(handle, arg(0));
            undefined_value()
        }
        "getHeader" => get_header(handle, string_arg(args, 0)),
        "hasHeader" => has_header(handle, string_arg(args, 0)),
        "removeHeader" => remove_header(handle, string_arg(args, 0)),
        "getHeaderNames" => header_values::key_array(&header_names(handle, false)),
        "getHeaders" => headers_object(handle),
        "getRawHeaderNames" => header_values::key_array(&header_names(handle, true)),
        "setTimeout" => {
            unsafe {
                client_outgoing::js_http_set_timeout_full(
                    handle,
                    args.first().copied().unwrap_or(0.0),
                    arg_bits(1),
                );
            }
            handle_value(handle)
        }
        "clearTimeout" => js_http_client_request_clear_timeout(handle, arg_bits(0)),
        "listenerCount" => {
            let event = string_arg(args, 0).unwrap_or_default();
            get_handle_mut::<ClientRequestHandle>(handle)
                .map(|req| {
                    let explicit = req.listeners.get(&event).map(|v| v.len()).unwrap_or(0);
                    let implicit_response = if event == "response" && req.response_callback != 0 {
                        1
                    } else {
                        0
                    };
                    (explicit + implicit_response) as f64
                })
                .unwrap_or(0.0)
        }
        "listeners" | "rawListeners" => {
            let event = string_arg(args, 0).unwrap_or_default();
            let raw = method == "rawListeners";
            let callbacks = get_handle_mut::<ClientRequestHandle>(handle)
                .map(|req| {
                    let mut callbacks = req
                        .listeners
                        .get(&event)
                        .into_iter()
                        .flatten()
                        .map(|listener| {
                            if raw {
                                listener.raw_wrapper
                            } else {
                                listener.callback
                            }
                        })
                        .collect::<Vec<_>>();
                    if event == "response" && req.response_callback != 0 {
                        callbacks.insert(
                            0,
                            if raw {
                                req.response_raw_wrapper
                            } else {
                                req.response_callback
                            },
                        );
                    }
                    callbacks
                })
                .unwrap_or_default();
            let scope = perry_ffi::TransientRootScope::enter();
            let callbacks = scope.root_addrs(&callbacks);
            let factory =
                get_handle::<ClientRequestHandle>(handle).map_or(0, |req| req.response_raw_wrapper);
            if raw && event == "response" && factory != 0 {
                name_listener(factory);
            }
            let array = unsafe { perry_ffi::js_array_alloc(callbacks.len() as u32) };
            let array = scope.root_nanbox(f64::from_bits(JsValue::from_object_ptr(array).bits()));
            for callback in callbacks {
                let current = JsValue::from_bits(array.get().to_bits()).as_pointer::<ArrayHeader>();
                let _ = unsafe {
                    perry_ffi::js_array_push(
                        current,
                        JsValue::from_object_ptr(callback.get() as *mut u8),
                    )
                };
            }
            array.get()
        }
        "abort" => js_http_client_request_abort(handle),
        "destroy" => {
            let error = args.first().copied().unwrap_or_else(undefined_value);
            handle_value(js_http_client_request_destroy(handle, error))
        }
        // #4909 — the dynamic path (an untyped `out` parameter). The
        // statically-typed route registers through `js_http_on`.
        "on" | "addListener" | "prependListener" => {
            let event = string_arg(args, 0).unwrap_or_default();
            let cb = client_outgoing::callback_from_bits(arg_bits(1));
            if !event.is_empty() && cb != 0 {
                with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                    let listeners = req.listeners.entry(event.clone()).or_default();
                    let listener = ClientEventListener::persistent(cb);
                    if method == "prependListener" {
                        listeners.insert(0, listener);
                    } else {
                        listeners.push(listener);
                    }
                });
                note_listener(handle, &event);
            }
            handle_value(handle)
        }
        "once" | "prependOnceListener" => {
            let event = string_arg(args, 0).unwrap_or_default();
            let callback = client_outgoing::callback_from_bits(arg_bits(1));
            if !event.is_empty() && callback != 0 {
                let raw_wrapper = create_client_once_wrapper(handle, &event, callback, false);
                with_handle_mut::<ClientRequestHandle, _, _>(handle, |request| {
                    let listeners = request.listeners.entry(event.clone()).or_default();
                    let listener = ClientEventListener {
                        callback,
                        raw_wrapper,
                        once: true,
                    };
                    if method == "once" {
                        listeners.push(listener);
                    } else {
                        listeners.insert(0, listener);
                    }
                });
                note_listener(handle, &event);
            }
            handle_value(handle)
        }
        "removeListener" | "off" => {
            let event = string_arg(args, 0).unwrap_or_default();
            let cb = client_outgoing::callback_from_bits(arg_bits(1));
            if !event.is_empty() && cb != 0 {
                with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                    if let Some(listeners) = req.listeners.get_mut(&event) {
                        if let Some(position) = listeners.iter().rposition(|listener| {
                            listener.callback == cb || listener.raw_wrapper == cb
                        }) {
                            listeners.remove(position);
                            return;
                        }
                    }
                    if event == "response"
                        && (req.response_callback == cb || req.response_raw_wrapper == cb)
                    {
                        req.response_callback = 0;
                        req.response_raw_wrapper = 0;
                    }
                });
            }
            handle_value(handle)
        }
        "removeAllListeners" => {
            let event = string_arg(args, 0);
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| match &event {
                Some(e) => {
                    req.listeners.remove(e);
                    if e == "response" {
                        req.response_callback = 0;
                        req.response_raw_wrapper = 0;
                    }
                }
                None => {
                    req.listeners.clear();
                    req.response_callback = 0;
                    req.response_raw_wrapper = 0;
                }
            });
            handle_value(handle)
        }
        "flushHeaders" => {
            client_stream::flush_headers(handle);
            undefined_value()
        }
        "cork" => {
            client_stream::cork(handle);
            undefined_value()
        }
        "uncork" => {
            client_stream::uncork(handle);
            undefined_value()
        }
        "setNoDelay" => {
            client_stream::on_socket(handle, "setNoDelay", args);
            undefined_value()
        }
        "setSocketKeepAlive" => {
            client_stream::on_socket(handle, "setKeepAlive", args);
            undefined_value()
        }
        "onSocket" => {
            unsafe { crate::agent::connect::settle(handle, arg(0), arg(1)) };
            undefined_value()
        }
        "emit" => {
            let event = string_arg(args, 0).unwrap_or_default();
            let args = args.get(1..).unwrap_or_default();
            bool_value(unsafe { client_events::emit_request_event(handle, &event, args) })
        }
        _ => return None,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http_client_request_dispatch_property(
    handle: Handle,
    property_ptr: *const u8,
    property_len: usize,
) -> f64 {
    unsafe {
        if property_ptr.is_null() || property_len == 0 {
            return undefined_value();
        }
        let property =
            String::from_utf8_lossy(std::slice::from_raw_parts(property_ptr, property_len));
        dispatch_property(handle, &property).unwrap_or_else(undefined_value)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http_client_request_dispatch_method(
    handle: Handle,
    method_ptr: *const u8,
    method_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    unsafe {
        if method_ptr.is_null() || method_len == 0 {
            return undefined_value();
        }
        let method = String::from_utf8_lossy(std::slice::from_raw_parts(method_ptr, method_len));
        let args = if args_len > 0 && !args_ptr.is_null() {
            std::slice::from_raw_parts(args_ptr, args_len)
        } else {
            &[]
        };
        dispatch_method(handle, &method, args).unwrap_or_else(undefined_value)
    }
}

static CLIENT_ONCE_WRAPPER_INFO: perry_ffi::JsFunctionInfo =
    perry_ffi::JsFunctionInfo::of(client_once_wrapper as perry_ffi::JsBody1).with_rest(0);
