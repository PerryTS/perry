//! `node:dgram` socket operation implementations: createSocket, bind, address,
//! close, connect/disconnect, send routing, membership, multicast and buffer
//! size setters/getters.
//!
//! Split out of `dgram.rs` (pure code move). See the trunk module for the data
//! model and shared helpers.

use super::*;

use std::net::Ipv4Addr;

extern "C" fn dgram_abort_close_task(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if closure.is_null() {
        return undefined_value();
    }
    close_impl(js_closure_get_capture_f64(closure, 0), &[]);
    undefined_value()
}

fn schedule_abort_close(socket: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(socket);

    let task = js_closure_alloc(
        crate::fn_info!(dgram_abort_close_task, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_f64(task, 0, socket.get_nanbox_f64());
    crate::builtins::js_queue_microtask(task as i64);
}

extern "C" fn dgram_abort_listener(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if !closure.is_null() {
        schedule_abort_close(js_closure_get_capture_f64(closure, 0));
    }
    undefined_value()
}

fn attach_abort_signal(socket: f64, signal: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(socket);
    let signal = scope.root_nanbox_f64(signal);
    let signal_ptr =
        crate::event_target_hook_slots::js_abort_signal_resolve_ptr(signal.get_nanbox_f64());
    if signal_ptr.is_null() {
        throw_invalid_arg_type("options.signal", "AbortSignal", signal.get_nanbox_f64());
    }
    if crate::event_target_hook_slots::js_abort_signal_is_aborted(signal_ptr) != 0 {
        schedule_abort_close(socket.get_nanbox_f64());
        return;
    }

    let listener = js_closure_alloc(
        crate::fn_info!(dgram_abort_listener, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_f64(listener, 0, socket.get_nanbox_f64());
    let listener = scope.root_nanbox_f64(boxed_pointer(listener as *const u8));
    let abort_event = scope.root_nanbox_f64(str_value("abort"));
    let signal_ptr =
        crate::event_target_hook_slots::js_abort_signal_resolve_ptr(signal.get_nanbox_f64());
    crate::event_target_hook_slots::js_abort_signal_add_listener(
        signal_ptr,
        abort_event.get_nanbox_f64(),
        listener.get_nanbox_f64(),
    );
    set_hidden_value(
        socket.get_nanbox_f64(),
        KEY_ABORT_SIGNAL,
        signal.get_nanbox_f64(),
    );
    set_hidden_value(
        socket.get_nanbox_f64(),
        KEY_ABORT_LISTENER,
        listener.get_nanbox_f64(),
    );
}

fn detach_abort_signal(socket: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(socket);
    let Some(signal) = get_hidden_value(socket.get_nanbox_f64(), KEY_ABORT_SIGNAL) else {
        return;
    };
    let signal = scope.root_nanbox_f64(signal);
    let Some(listener) = get_hidden_value(socket.get_nanbox_f64(), KEY_ABORT_LISTENER) else {
        return;
    };
    let listener = scope.root_nanbox_f64(listener);
    let abort_event = scope.root_nanbox_f64(str_value("abort"));
    let signal_ptr =
        crate::event_target_hook_slots::js_abort_signal_resolve_ptr(signal.get_nanbox_f64());
    crate::event_target_hook_slots::js_abort_signal_remove_listener(
        signal_ptr,
        abort_event.get_nanbox_f64(),
        listener.get_nanbox_f64(),
    );
    set_hidden_value(socket.get_nanbox_f64(), KEY_ABORT_SIGNAL, undefined_value());
    set_hidden_value(
        socket.get_nanbox_f64(),
        KEY_ABORT_LISTENER,
        undefined_value(),
    );
}

/// `options[name]`, `None` for a falsy one; a value that is not a
/// `net.BlockList` throws.
fn block_list_option(options: f64, name: &str) -> Option<f64> {
    let list = get_prop(options, name).filter(|&list| crate::value::js_is_truthy(list) != 0)?;
    let is_list = crate::native_payload::payload_cell_of_value(list).is_some_and(|cell| {
        // SAFETY: the live payload cell of `list`, whose type names its family.
        unsafe { (*cell).type_id as u32 == crate::native_class_ids::NET_BLOCK_LIST }
    });
    if !is_list {
        let message = format!(
            "The \"options.{name}\" property must be an net.BlockList. Received {}",
            crate::fs::validate::describe_received(list)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    Some(list)
}

pub(crate) fn create_socket_impl(args: &[f64]) -> f64 {
    let first = args.first().copied().unwrap_or_else(undefined_value);
    let socket_type = if let Some(kind) = string_to_rust(first) {
        kind
    } else if let Some(kind_value) = get_prop(first, "type") {
        string_to_rust(kind_value).unwrap_or_default()
    } else {
        throw_bad_socket_type(first);
    };
    if socket_type != "udp4" && socket_type != "udp6" {
        throw_bad_socket_type(first);
    }
    let socket = socket_object(&socket_type);
    if let Some(options) = object_ptr_from_value(first) {
        let options = boxed_pointer(options as *const u8);
        if let Some(lookup) = get_prop(options, "lookup") {
            if !is_callable_value(lookup) {
                throw_invalid_arg_type("options.lookup", "function", lookup);
            }
            set_hidden_value(socket, KEY_LOOKUP, lookup);
        }
        if let Some(signal) = get_prop(options, "signal") {
            attach_abort_signal(socket, signal);
        }
        if let Some(size) = get_prop(options, "recvBufferSize") {
            set_hidden_value(
                socket,
                KEY_RECV_BUFFER_SIZE,
                validate_option_buffer_size(size, "options.recvBufferSize").max(1.0),
            );
        }
        if let Some(size) = get_prop(options, "sendBufferSize") {
            set_hidden_value(
                socket,
                KEY_SEND_BUFFER_SIZE,
                validate_option_buffer_size(size, "options.sendBufferSize").max(1.0),
            );
        }
        if let Some(reuse_addr) = get_prop(options, "reuseAddr") {
            set_hidden_value(
                socket,
                KEY_REUSE_ADDR,
                bool_value(crate::value::js_is_truthy(reuse_addr) != 0),
            );
        }
        if let Some(ipv6_only) = get_prop(options, "ipv6Only") {
            set_hidden_value(
                socket,
                KEY_IPV6_ONLY,
                bool_value(crate::value::js_is_truthy(ipv6_only) != 0),
            );
        }
        for (name, slot) in [
            ("receiveBlockList", KEY_RECEIVE_BLOCK_LIST),
            ("sendBlockList", KEY_SEND_BLOCK_LIST),
        ] {
            if let Some(list) = block_list_option(options, name) {
                set_hidden_value(socket, slot, list);
            }
        }
    }
    if let Some(callback) = callback_from_args(args) {
        add_listener(socket, str_value("message"), callback, false);
    }
    socket
}

pub(crate) fn bind_impl(socket: f64, args: &[f64]) -> f64 {
    if is_truthy_hidden(socket, KEY_CLOSED) {
        return socket;
    }
    let mut port = 0u16;
    let mut address = default_bind_address(socket);
    if let Some(first) = args.first().copied() {
        if let Some(option_port) = get_prop(first, "port") {
            port = port_from_value(option_port, true);
            if let Some(option_address) = get_prop(first, "address").and_then(string_to_rust) {
                address = option_address;
            }
        } else if is_number_like(first) {
            port = port_from_value(first, true);
            if let Some(second) = args.get(1).copied().and_then(string_to_rust) {
                address = second;
            }
        }
    }
    if let Some(lookup) = get_hidden_value(socket, KEY_LOOKUP) {
        invoke_lookup(socket, lookup, &address);
    }
    let bind_result = if deterministic() {
        bind_socket(socket, port, address);
        Ok(())
    } else {
        real_bind(socket, port, &address)
    };
    match bind_result {
        Ok(()) => {
            emit_on_tick(socket, "listening", callback_from_args(args));
        }
        Err(error) => {
            set_hidden_value(socket, KEY_BIND_ATTEMPTED, bool_value(true));
            emit_error_deferred(socket, error, true);
        }
    }
    socket
}

pub(crate) fn address_impl(socket: f64) -> f64 {
    if !is_truthy_hidden(socket, KEY_BOUND) {
        if is_truthy_hidden(socket, KEY_BIND_ATTEMPTED) {
            return build_address_info(
                &default_bind_address(socket),
                family_for_type(
                    &hidden_string(socket, KEY_TYPE).unwrap_or_else(|| "udp4".to_string()),
                ),
                0,
            );
        }
        throw_not_bound();
    }
    let address =
        hidden_string(socket, KEY_ADDRESS).unwrap_or_else(|| default_bind_address(socket));
    let family = hidden_string(socket, KEY_FAMILY)
        .unwrap_or_else(|| family_for_address(&address, socket).to_string());
    build_address_info(&address, &family, hidden_port(socket, KEY_PORT))
}

pub(crate) fn close_impl(socket: f64, args: &[f64]) -> f64 {
    if is_truthy_hidden(socket, KEY_CLOSED) {
        return undefined_value();
    }
    if deterministic() {
        remove_bound_socket(socket);
    } else if let Some(id) = reactor_id(socket) {
        crate::dgram_reactor::unregister(id);
    }
    detach_abort_signal(socket);
    set_hidden_value(socket, KEY_BOUND, bool_value(false));
    set_hidden_value(socket, KEY_CONNECTED, bool_value(false));
    set_hidden_value(socket, KEY_CLOSED, bool_value(true));
    emit_on_tick(socket, "close", callback_from_args(args));
    socket
}

/// Connects on the next tick, from which `remoteAddress()` answers, and emits
/// `'connect'` on the one after it.
pub(crate) fn connect_impl(socket: f64, args: &[f64]) -> f64 {
    let port = args
        .first()
        .copied()
        .map(|value| port_from_value(value, false))
        .unwrap_or_else(|| port_from_value(undefined_value(), false));
    if is_truthy_hidden(socket, KEY_CONNECTED) || is_truthy_hidden(socket, KEY_CONNECTING) {
        crate::fs::validate::throw_error_with_code(
            "Already connected",
            "ERR_SOCKET_DGRAM_IS_CONNECTED",
        );
    }
    let address = args
        .get(1)
        .copied()
        .and_then(string_to_rust)
        .unwrap_or_else(|| default_loopback_address(socket));
    let address = normalize_address(&address, socket);
    let scope = crate::gc::RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(socket);
    let callback = scope.root_nanbox_f64(callback_from_args(args).unwrap_or_else(undefined_value));
    set_hidden_value(socket.get_nanbox_f64(), KEY_CONNECTING, bool_value(true));
    // An unbound socket registers it once it is bound, as in Node.
    let registers = is_truthy_hidden(socket.get_nanbox_f64(), KEY_BOUND);
    if registers && is_callable_value(callback.get_nanbox_f64()) {
        let event = str_value("connect");
        add_listener(
            socket.get_nanbox_f64(),
            event,
            callback.get_nanbox_f64(),
            true,
        );
    }
    let address = scope.root_nanbox_f64(str_value(&address));
    let tick = js_closure_alloc(crate::fn_info!(connect_tick, 0; with_declared(0)), 5);
    js_closure_set_capture_f64(tick, 0, socket.get_nanbox_f64());
    js_closure_set_capture_f64(tick, 1, f64::from(port));
    js_closure_set_capture_f64(tick, 2, address.get_nanbox_f64());
    js_closure_set_capture_f64(tick, 3, callback.get_nanbox_f64());
    js_closure_set_capture_f64(tick, 4, f64::from(u8::from(registers)));
    crate::builtins::js_queue_next_tick(tick as i64);
    undefined_value()
}

extern "C" fn connect_tick(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let socket = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let callback = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 3));
    let port = js_closure_get_capture_f64(closure, 1) as u16;
    let registered = js_closure_get_capture_f64(closure, 4) != 0.0;
    let mut address = string_to_rust(js_closure_get_capture_f64(closure, 2)).unwrap_or_default();
    let store = |slot, value| set_hidden_value(socket.get_nanbox_f64(), slot, value);
    store(KEY_CONNECTING, bool_value(false));
    if is_truthy_hidden(socket.get_nanbox_f64(), KEY_CLOSED) {
        return undefined_value();
    }
    let mut failure = match ensure_bound(socket.get_nanbox_f64()) {
        Ok(true) => None,
        Ok(false) => return undefined_value(),
        Err(error) => Some(error),
    };
    if failure.is_none() && get_hidden_value(socket.get_nanbox_f64(), KEY_SEND_BLOCK_LIST).is_some()
    {
        // The list knows addresses, and the sends go to the one it let pass.
        let socket = socket.get_nanbox_f64();
        failure = match super::net::resolve_send_addr(&address, port, is_udp6(socket)) {
            Ok(found) => {
                address = found.ip().to_string();
                blocked(socket, KEY_SEND_BLOCK_LIST, &address).then(|| blocked_error(&address))
            }
            Err(error) => Some(error),
        };
    }
    let called_back = is_callable_value(callback.get_nanbox_f64());
    if let Some(error) = failure {
        let error = scope.root_nanbox_f64(error);
        if called_back {
            let event = str_value("connect");
            remove_listener(socket.get_nanbox_f64(), event, callback.get_nanbox_f64());
            let args = [callback.get_nanbox_f64()];
            finish_send(socket.get_nanbox_f64(), &args, Err(error.get_nanbox_f64()));
        } else {
            emit_error_deferred(socket.get_nanbox_f64(), error.get_nanbox_f64(), false);
        }
        return undefined_value();
    }
    let callback = (called_back && !registered).then(|| callback.get_nanbox_f64());
    emit_on_tick(socket.get_nanbox_f64(), "connect", callback);
    store(KEY_REMOTE_ADDRESS, str_value(&address));
    let family = family_for_address(&address, socket.get_nanbox_f64());
    store(KEY_REMOTE_FAMILY, str_value(family));
    store(KEY_REMOTE_PORT, f64::from(port));
    store(KEY_CONNECTED, bool_value(true));
    undefined_value()
}

pub(crate) fn disconnect_impl(socket: f64) -> f64 {
    if !is_truthy_hidden(socket, KEY_CONNECTED) {
        throw_not_connected();
    }
    set_hidden_value(socket, KEY_CONNECTED, bool_value(false));
    set_hidden_value(socket, KEY_REMOTE_ADDRESS, undefined_value());
    set_hidden_value(socket, KEY_REMOTE_FAMILY, undefined_value());
    set_hidden_value(socket, KEY_REMOTE_PORT, 0.0);
    undefined_value()
}

pub(crate) fn remote_address_impl(socket: f64) -> f64 {
    if !is_truthy_hidden(socket, KEY_CONNECTED) {
        throw_not_connected();
    }
    let address = hidden_string(socket, KEY_REMOTE_ADDRESS)
        .unwrap_or_else(|| default_loopback_address(socket));
    let family = hidden_string(socket, KEY_REMOTE_FAMILY)
        .unwrap_or_else(|| family_for_address(&address, socket).to_string());
    build_address_info(&address, &family, hidden_port(socket, KEY_REMOTE_PORT))
}

pub(crate) fn send_destination(socket: f64, args: &[f64]) -> (u16, String) {
    if is_truthy_hidden(socket, KEY_CONNECTED) {
        let uses_slice = send_uses_offset_length(socket, args);
        let port = args.get(3).copied();
        let address = args.get(4).copied();
        let has_port = port.is_some_and(|value| {
            crate::value::js_is_truthy(value) != 0 && !(uses_slice && is_callable_value(value))
        });
        let has_address = address.is_some_and(|value| crate::value::js_is_truthy(value) != 0);
        if has_port || has_address {
            crate::fs::validate::throw_error_with_code(
                "Already connected",
                "ERR_SOCKET_DGRAM_IS_CONNECTED",
            );
        }
        let address = hidden_string(socket, KEY_REMOTE_ADDRESS)
            .unwrap_or_else(|| default_loopback_address(socket));
        return (hidden_port(socket, KEY_REMOTE_PORT), address);
    }
    if send_uses_offset_length(socket, args) {
        let port = port_from_value(args[3], false);
        let address = send_address(socket, args.get(4).copied());
        return (port, address);
    }
    let port = args
        .get(1)
        .copied()
        .map(|value| port_from_value(value, false))
        .unwrap_or_else(|| port_from_value(undefined_value(), false));
    let address = send_address(socket, args.get(2).copied());
    (port, address)
}

pub(crate) fn send_impl(socket: f64, args: &[f64]) -> f64 {
    let (message, size, bytes) = send_message(socket, args);
    let (port, address) = send_destination(socket, args);
    if !deterministic() {
        let target = send_target(socket, args, port);
        return real_send_bytes(socket, args, bytes, port, address, target);
    }
    if let Ok(false) = ensure_bound(socket) {
        return undefined_value();
    }
    if blocked(socket, KEY_SEND_BLOCK_LIST, &address) {
        return finish_send(socket, args, Err(blocked_error(&address)));
    }
    let source_address =
        hidden_string(socket, KEY_ADDRESS).unwrap_or_else(|| default_loopback_address(socket));
    let source_family = hidden_string(socket, KEY_FAMILY)
        .unwrap_or_else(|| family_for_address(&source_address, socket).to_string());
    let source_port = hidden_port(socket, KEY_PORT);
    if let Some(target) = lookup_bound_socket(&address, port, socket)
        && !is_truthy_hidden(target, KEY_CLOSED)
        && !blocked(target, KEY_RECEIVE_BLOCK_LIST, &source_address)
    {
        let rinfo = build_rinfo(
            source_address.as_bytes(),
            source_family == "IPv6",
            source_port,
            size,
        );
        emit_event(target, "message", &[message, rinfo]);
    }
    finish_send(socket, args, Ok(size))
}

pub(crate) fn sendto_impl(socket: f64, args: &[f64]) -> f64 {
    let message = args.first().copied().unwrap_or_else(undefined_value);
    if message_bytes(message).is_none() {
        throw_invalid_message(message, false);
    }
    for (index, name) in [(1, "offset"), (2, "length")] {
        let value = args.get(index).copied().unwrap_or_else(undefined_value);
        if number_value(value).is_none() {
            throw_invalid_arg_type(name, "number", value);
        }
    }
    let port = args.get(3).copied().unwrap_or_else(undefined_value);
    if number_value(port).is_none() {
        throw_invalid_arg_type("port", "number", port);
    }
    let address = args.get(4).copied().unwrap_or_else(undefined_value);
    if string_to_rust(address).is_none() {
        throw_invalid_arg_type("address", "string", address);
    }
    send_impl(socket, args)
}

/// What the error of a failed `send()` names: the call's own arguments, so not
/// the loopback address that stands in for a missing one.
fn send_target(socket: f64, args: &[f64], port: u16) -> SendTarget {
    if is_truthy_hidden(socket, KEY_CONNECTED) {
        return SendTarget {
            address: None,
            port: 0,
        };
    }
    let at = if send_uses_offset_length(socket, args) {
        4
    } else {
        2
    };
    let named = |value: &f64| match value.to_bits() {
        TAG_NULL => Some("null".to_string()),
        _ => string_to_rust(*value),
    };
    SendTarget {
        address: args.get(at).and_then(named),
        port,
    }
}

fn send_address(socket: f64, value: Option<f64>) -> String {
    let Some(value) = value else {
        return default_loopback_address(socket);
    };
    if matches!(value.to_bits(), TAG_UNDEFINED | TAG_NULL) || is_callable_value(value) {
        return default_loopback_address(socket);
    }
    let address =
        string_to_rust(value).unwrap_or_else(|| throw_invalid_arg_type("address", "string", value));
    if address.is_empty() {
        default_loopback_address(socket)
    } else {
        address
    }
}

fn send_uses_offset_length(socket: f64, args: &[f64]) -> bool {
    if is_truthy_hidden(socket, KEY_CONNECTED) {
        return args.get(2).copied().is_some_and(is_number_like);
    }
    args.get(4)
        .copied()
        .is_some_and(|value| crate::value::js_is_truthy(value) != 0)
        || args.get(3).copied().is_some_and(|value| {
            crate::value::js_is_truthy(value) != 0 && !is_callable_value(value)
        })
}

fn send_message(socket: f64, args: &[f64]) -> (f64, usize, Vec<u8>) {
    let value = args.first().copied().unwrap_or_else(undefined_value);
    let mut bytes = message_bytes(value).unwrap_or_else(|| throw_invalid_message(value, true));
    if send_uses_offset_length(socket, args) {
        let offset_value = args.get(1).copied().unwrap_or_else(undefined_value);
        let length_value = args.get(2).copied().unwrap_or_else(undefined_value);
        let offset_number = number_value(offset_value)
            .unwrap_or_else(|| throw_invalid_arg_type("offset", "number", offset_value));
        let length_number = number_value(length_value)
            .unwrap_or_else(|| throw_invalid_arg_type("length", "number", length_value));
        if !offset_number.is_finite()
            || !length_number.is_finite()
            || offset_number < 0.0
            || length_number < 0.0
        {
            crate::fs::validate::throw_range_error_named(
                "Attempt to access memory outside buffer bounds",
                "ERR_BUFFER_OUT_OF_BOUNDS",
            );
        }
        let offset = offset_number as usize;
        let length = length_number as usize;
        if offset.saturating_add(length) > bytes.len() {
            crate::fs::validate::throw_range_error_named(
                "Attempt to access memory outside buffer bounds",
                "ERR_BUFFER_OUT_OF_BOUNDS",
            );
        }
        bytes = bytes[offset..offset + length].to_vec();
    }
    let message = make_buffer(&bytes);
    (message, bytes.len(), bytes)
}

/// Whether the list in `slot` refuses `address`, an IP in text. A check that
/// throws refuses it too, and its error is uncaught.
pub(crate) fn blocked(socket: f64, slot: Slot, address: &str) -> bool {
    let Some(list) = get_hidden_value(socket, slot) else {
        return false;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(list);
    let family = if address.contains(':') {
        "ipv6"
    } else {
        "ipv4"
    };
    let address = scope.root_nanbox_f64(str_value(address));
    let family = scope.root_nanbox_f64(str_value(family));
    let args = [address.get_nanbox_f64(), family.get_nanbox_f64()];
    crate::exception::run_host_callback(|| unsafe {
        crate::runtime_state_key::js_runtime_state_key_call(
            list.get_nanbox_f64(),
            b"check".as_ptr(),
            5,
            args.as_ptr(),
            args.len(),
        )
    })
    .is_none_or(|refused| crate::value::js_is_truthy(refused) != 0)
}

pub(crate) fn blocked_error(address: &str) -> f64 {
    let message = format!("IP({address}) is blocked by net.BlockList");
    let message = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(message, "ERR_IP_BLOCKED");
    crate::error::CoreError::error(message).value()
}

extern "C" fn lookup_callback(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _rest: f64,
) -> f64 {
    undefined_value()
}

fn invoke_lookup(socket: f64, lookup: f64, address: &str) {
    let callback = js_closure_alloc(crate::fn_info!(lookup_callback, 1; with_rest(0)), 0);
    let family = if address.contains(':') { 6.0 } else { 4.0 };
    call_function(
        lookup,
        socket,
        &[
            str_value(address),
            family,
            boxed_pointer(callback as *const u8),
        ],
    );
}

pub(crate) fn membership_impl(socket: f64, args: &[f64], syscall: &'static str) -> f64 {
    health_check(socket);
    let multicast_address = args.first().copied().unwrap_or_else(undefined_value);
    if is_missing_membership_arg(multicast_address) {
        throw_missing_arg("multicastAddress");
    }
    let Some(group) = string_to_rust(multicast_address) else {
        throw_socket_errno(syscall, "EINVAL");
    };
    if group.is_empty() {
        throw_socket_errno(syscall, "EINVAL");
    }
    if deterministic() {
        return undefined_value();
    }
    let Some(udp) = live_udp(socket) else {
        throw_socket_errno(syscall, "EBADF");
    };
    let interface = args.get(1).copied().and_then(string_to_rust);
    let dropping = syscall == "dropMembership";
    let result = if let Some(group_v4) = parse_multicast_v4(&group) {
        let iface = match interface.as_deref() {
            Some(value) => value
                .parse::<Ipv4Addr>()
                .unwrap_or_else(|_| throw_socket_errno(syscall, "EINVAL")),
            None => Ipv4Addr::UNSPECIFIED,
        };
        if dropping {
            udp.leave_multicast_v4(&group_v4, &iface)
        } else {
            udp.join_multicast_v4(&group_v4, &iface)
        }
    } else if let Some(group_v6) = parse_multicast_v6(&group) {
        if dropping {
            udp.leave_multicast_v6(&group_v6, 0)
        } else {
            udp.join_multicast_v6(&group_v6, 0)
        }
    } else {
        throw_socket_errno(syscall, "EINVAL");
    };
    if result.is_err() {
        throw_socket_errno(syscall, "EINVAL");
    }
    undefined_value()
}

pub(crate) fn source_membership_impl(socket: f64, args: &[f64], syscall: &'static str) -> f64 {
    health_check(socket);
    let source_address = validate_string_arg(
        args.first().copied().unwrap_or_else(undefined_value),
        "sourceAddress",
    );
    let group_address = validate_string_arg(
        args.get(1).copied().unwrap_or_else(undefined_value),
        "groupAddress",
    );
    if source_address.is_empty() || group_address.is_empty() {
        throw_socket_errno(syscall, "EINVAL");
    }
    if deterministic() {
        return undefined_value();
    }
    let Some(udp) = live_udp(socket) else {
        throw_socket_errno(syscall, "EBADF");
    };
    let (Ok(source_v4), Ok(group_v4)) = (
        source_address.parse::<Ipv4Addr>(),
        group_address.parse::<Ipv4Addr>(),
    ) else {
        // Source-specific multicast over IPv6 is not exposed here.
        throw_socket_errno(syscall, "EINVAL");
    };
    let iface = args
        .get(2)
        .copied()
        .and_then(string_to_rust)
        .and_then(|s| s.parse::<Ipv4Addr>().ok())
        .unwrap_or(Ipv4Addr::UNSPECIFIED);
    #[cfg(target_os = "wasi")]
    {
        // wasi:sockets/udp has no multicast membership at all.
        let _ = (udp, source_v4, group_v4, iface);
        throw_socket_errno(syscall, "ENOTSUP");
    }
    #[cfg(not(target_os = "wasi"))]
    {
        let sock_ref = socket2::SockRef::from(&*udp);
        let result = if syscall.starts_with("drop") {
            sock_ref.leave_ssm_v4(&source_v4, &group_v4, &iface)
        } else {
            sock_ref.join_ssm_v4(&source_v4, &group_v4, &iface)
        };
        if result.is_err() {
            throw_socket_errno(syscall, "EINVAL");
        }
        undefined_value()
    }
}

pub(crate) fn set_broadcast_impl(socket: f64, args: &[f64]) -> f64 {
    ensure_running(socket, "setBroadcast");
    if !deterministic() {
        let flag = args
            .first()
            .copied()
            .is_some_and(|v| crate::value::js_is_truthy(v) != 0);
        with_udp(socket, |udp| {
            let _ = udp.set_broadcast(flag);
        });
    }
    undefined_value()
}

pub(crate) fn set_ttl_impl(socket: f64, args: &[f64]) -> f64 {
    let ttl = validate_number_arg(args.first().copied().unwrap_or_else(undefined_value), "ttl");
    if !ttl.is_finite() || !(1.0..=255.0).contains(&ttl) {
        throw_socket_errno("setTTL", "EINVAL");
    }
    ensure_running(socket, "setTTL");
    if !deterministic() {
        with_udp(socket, |udp| {
            let _ = udp.set_ttl(ttl as u32);
        });
    }
    ttl
}

pub(crate) fn set_multicast_ttl_impl(socket: f64, args: &[f64]) -> f64 {
    let ttl = validate_number_arg(args.first().copied().unwrap_or_else(undefined_value), "ttl");
    if ttl.is_nan() || (ttl.is_finite() && !(0.0..=255.0).contains(&ttl)) {
        throw_socket_errno("setMulticastTTL", "EINVAL");
    }
    ensure_running(socket, "setMulticastTTL");
    if !deterministic() {
        let result = live_udp(socket)
            .ok_or(())
            .and_then(|udp| udp.set_multicast_ttl_v4(ttl as u32).map_err(|_| ()));
        if result.is_err() {
            throw_socket_errno("setMulticastTTL", "EINVAL");
        }
    }
    ttl
}

pub(crate) fn set_multicast_loopback_impl(socket: f64, args: &[f64]) -> f64 {
    let arg = args.first().copied().unwrap_or_else(undefined_value);
    ensure_running(socket, "setMulticastLoopback");
    if !deterministic() {
        let flag = crate::value::js_is_truthy(arg) != 0;
        let is_v6 = string_eq(
            get_hidden_value(socket, KEY_TYPE).unwrap_or_else(|| str_value("udp4")),
            b"udp6",
        );
        let result = live_udp(socket).ok_or(()).and_then(|udp| {
            if is_v6 {
                udp.set_multicast_loop_v6(flag).map_err(|_| ())
            } else {
                udp.set_multicast_loop_v4(flag).map_err(|_| ())
            }
        });
        if result.is_err() {
            throw_socket_errno("setMulticastLoopback", "EINVAL");
        }
    }
    arg
}

pub(crate) fn set_multicast_interface_impl(socket: f64, args: &[f64]) -> f64 {
    let interface_address = validate_string_arg(
        args.first().copied().unwrap_or_else(undefined_value),
        "interfaceAddress",
    );
    if interface_address.is_empty() {
        throw_socket_errno("setMulticastInterface", "EINVAL");
    }
    ensure_running(socket, "setMulticastInterface");
    if !deterministic() {
        let iface = interface_address
            .parse::<Ipv4Addr>()
            .unwrap_or_else(|_| throw_socket_errno("setMulticastInterface", "EINVAL"));
        // wasi:sockets/udp has no multicast interface option.
        #[cfg(target_os = "wasi")]
        {
            let _ = iface;
            throw_socket_errno("setMulticastInterface", "ENOTSUP");
        }
        #[cfg(not(target_os = "wasi"))]
        {
            let result = live_udp(socket).ok_or(()).and_then(|udp| {
                socket2::SockRef::from(&*udp)
                    .set_multicast_if_v4(&iface)
                    .map_err(|_| ())
            });
            if result.is_err() {
                throw_socket_errno("setMulticastInterface", "EINVAL");
            }
        }
    }
    undefined_value()
}

pub(crate) fn validate_buffer_size(value: f64) -> f64 {
    let Some(size) = number_value(value) else {
        throw_bad_buffer_size();
    };
    if !size.is_finite() || size < 0.0 || size.fract() != 0.0 {
        throw_bad_buffer_size();
    }
    size
}

fn validate_option_buffer_size(value: f64, name: &'static str) -> f64 {
    if number_value(value).is_none() {
        throw_invalid_arg_type(name, "number", value);
    }
    validate_buffer_size(value)
}

pub(crate) fn set_buffer_size_impl(
    socket: f64,
    args: &[f64],
    key: Slot,
    syscall: &'static str,
) -> f64 {
    let size = validate_buffer_size(args.first().copied().unwrap_or_else(undefined_value));
    ensure_buffer_running(socket, syscall);
    set_hidden_value(socket, key, size.max(1.0));
    undefined_value()
}

pub(crate) fn get_buffer_size_impl(socket: f64, key: Slot, syscall: &'static str) -> f64 {
    ensure_buffer_running(socket, syscall);
    get_hidden_value(socket, key).unwrap_or(65536.0)
}
