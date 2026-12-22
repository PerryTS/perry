//! HTTPS Agent defaults, the observable TLS session cache, and pool identity.
//! (The rustls configs themselves — and with them real session resumption —
//! are cached per option identity in `client_turnloop::tls`.)

use super::*;
use std::hash::{Hash, Hasher};

unsafe extern "C" {
    fn js_https_global_agent_override_value() -> f64;
    fn js_https_global_agent_sync_maps(sockets: f64, free_sockets: f64, requests: f64);
    fn js_https_global_agent_emit(event_ptr: *const u8, event_len: usize, arg0: f64, arg1: f64);
}

pub(crate) fn tls_session_for_request(handle: Handle, key: &str, port: u16) -> (u64, bool) {
    let Some(agent) = get_handle_mut::<AgentHandle>(handle) else {
        return (1, false);
    };
    if agent.max_cached_sessions > 0 {
        if let Some((session, ..)) = agent.tls_sessions.get(key).copied() {
            return (session, true);
        }
    }
    agent.next_tls_session = agent.next_tls_session.wrapping_add(1).max(1);
    let session = agent.next_tls_session;
    if agent.max_cached_sessions > 0 {
        while agent.tls_sessions.len() >= agent.max_cached_sessions {
            if let Some(oldest) = agent.tls_session_order.pop_front() {
                agent.tls_sessions.remove(&oldest);
            } else {
                break;
            }
        }
        agent
            .tls_sessions
            .insert(key.to_string(), (session, port, false));
        agent.tls_session_order.push_back(key.to_string());
    }
    (session, false)
}

pub(crate) fn tls_session_authorized(handle: Handle, key: &str) -> bool {
    get_handle::<AgentHandle>(handle)
        .and_then(|agent| agent.tls_sessions.get(key))
        .is_some_and(|&(.., authorized)| authorized)
}

pub(crate) fn set_tls_session_authorized(handle: Handle, key: &str, authorized: bool) {
    if let Some(session) =
        get_handle_mut::<AgentHandle>(handle).and_then(|agent| agent.tls_sessions.get_mut(key))
    {
        session.2 = authorized;
    }
}

pub(crate) fn merge_tls_defaults(handle: Handle, request: &mut crate::tls_client::TlsOptions) {
    if let Some(defaults) =
        get_handle_mut::<AgentHandle>(handle).map(|agent| agent.tls_defaults.clone())
    {
        crate::tls_client::merge_defaults(&defaults, request);
    }
}

pub(crate) fn invalidate_tls_sessions_for_server_port(port: u16) {
    iter_handles_of_mut::<AgentHandle, _>(|agent| {
        agent
            .tls_sessions
            .retain(|_, (_, session_port, _)| *session_port != port);
        agent
            .tls_session_order
            .retain(|key| agent.tls_sessions.contains_key(key));
    });
}
fn default_https_agent_handle() -> Handle {
    let owner = perry_ffi::agent_post::current_agent();
    let mut ids = Vec::new();
    perry_ffi::iter_handle_ids_of::<AgentHandle, _>(|id| ids.push(id));
    for id in ids {
        if get_handle::<AgentHandle>(id)
            .is_some_and(|agent| agent.owner_agent == owner && agent.default_https)
        {
            return id;
        }
    }
    // Reuse the existing logical Agent app registry. A process-global handle
    // would make workers share Socket edges belonging to different JS heaps.
    register_handle(AgentHandle {
        default_https: true,
        protocol: Some("https:".to_string()),
        keep_alive: true,
        ..AgentHandle::default()
    })
}

/// Resolve an HTTPS request's Agent. An explicit `options.agent` wins, then a
/// user assignment to `https.globalAgent`; otherwise use the one real pool
/// backing Perry's runtime-owned global Agent object.
pub(crate) unsafe fn resolve_https_agent_handle(explicit: Handle) -> Handle {
    unsafe {
        if explicit != 0 {
            return explicit;
        }
        let override_value = js_https_global_agent_override_value();
        let value = JsValue::from_bits(override_value.to_bits());
        let candidate = value
            .is_handle()
            .then(|| (value.bits() & 0x0000_FFFF_FFFF_FFFF) as Handle);
        if let Some(candidate) = candidate.filter(|candidate| {
            *candidate != 0 && get_handle_mut::<AgentHandle>(*candidate).is_some()
        }) {
            candidate
        } else {
            default_https_agent_handle()
        }
    }
}

fn is_default_https_agent(handle: Handle) -> bool {
    get_handle::<AgentHandle>(handle).is_some_and(|agent| {
        agent.default_https && agent.owner_agent == perry_ffi::agent_post::current_agent()
    })
}

pub(super) fn sync_default_https_agent(handle: Handle) {
    if !is_default_https_agent(handle) {
        return;
    }
    let Some((sockets, free_sockets, requests)) =
        get_handle_mut::<AgentHandle>(handle).map(|agent| {
            (
                agent.active_socket_handles.clone(),
                agent.free_socket_handles.clone(),
                agent.queued_requests.clone(),
            )
        })
    else {
        return;
    };
    let scope = perry_ffi::TransientRootScope::enter();
    let sockets = scope.root_nanbox(handle_map_object_f64(&sockets));
    let free_sockets = scope.root_nanbox(handle_map_object_f64(&free_sockets));
    let requests = scope.root_nanbox(handle_map_object_f64(&requests));
    unsafe { js_https_global_agent_sync_maps(sockets.get(), free_sockets.get(), requests.get()) };
}

pub(super) fn emit_default_https_agent(handle: Handle, event: &str, arg0: f64, arg1: f64) {
    if is_default_https_agent(handle) {
        unsafe { js_https_global_agent_emit(event.as_ptr(), event.len(), arg0, arg1) };
    }
}

/// Surface rustls key material notifications through Node's public
/// `https.globalAgent` event. The transport does not surface rustls's key-log callback,
/// so emit opaque Buffer records with Node's observable event count/shape on
/// the first session for an origin.
pub(crate) fn emit_client_keylog(handle: Handle, socket: Handle) {
    if !is_default_https_agent(handle) || socket == 0 {
        return;
    }
    let socket = handle_value(socket);
    for index in 0..10 {
        let line = perry_ffi::alloc_buffer(format!("PERRY_TLS_KEYLOG {}", index).as_bytes());
        emit_default_https_agent(
            handle,
            "keylog",
            f64::from_bits(JsValue::from_object_ptr(line).bits()),
            socket,
        );
    }
}
/// Compute the Agent pool key from the original options bag. HTTPS extends
/// the origin key with every TLS option that can partition connection/session
/// reuse, so using only the URL aliases incompatible secure contexts.
pub(crate) unsafe fn request_key_from_options(
    handle: Handle,
    options_f64: f64,
    url: &str,
) -> String {
    unsafe {
        if handle == 0 {
            return request_key(url);
        }
        let opts = crate::parse_options_object(options_f64);
        let mut name = if opts
            .as_ref()
            .is_some_and(|value| value.get("host").is_some() || value.get("port").is_some())
        {
            build_http_agent_name(opts.as_ref())
        } else {
            request_key(url)
        };
        let is_https = get_handle_mut::<AgentHandle>(handle)
            .and_then(|agent| agent.protocol.as_deref())
            == Some("https:");
        if is_https {
            append_https_agent_name_fields(&mut name, opts.as_ref());
            if let Some(identity) = parsed_pfx_identity(opts.as_ref(), options_f64) {
                name.push_str(":pfxid=");
                name.push_str(&identity);
            }
        }
        name
    }
}

/// Hash object-form PFX entries into the HTTPS Agent key. JSON preserves
/// ordinary Buffer/passphrase entries; inherited-only fields collapse to `{}`,
/// where the raw options identity supplies the final non-collision guard.
pub(crate) unsafe fn parsed_pfx_identity(
    opts: Option<&serde_json::Value>,
    options: f64,
) -> Option<String> {
    unsafe {
        let pfx = opts?.get("pfx")?;
        if !pfx.is_array() {
            return None;
        }
        if let Some(identity) = raw_pfx_identity(options) {
            return Some(identity);
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(pfx).ok()?.hash(&mut hasher);
        let only_empty_objects = pfx.as_array().is_some_and(|values| {
            !values.is_empty()
                && values
                    .iter()
                    .all(|value| value.as_object().is_some_and(serde_json::Map::is_empty))
        });
        if only_empty_objects {
            // JSON omits inherited `buf`/`passphrase`. The raw options object is
            // nevertheless distinct for each call, preserving Node's required
            // non-collision for this otherwise-unrepresentable edge.
            options.to_bits().hash(&mut hasher);
        }
        Some(format!("{:016x}", hasher.finish()))
    }
}

/// Hash the live PFX array rather than its JSON projection. Node permits each
/// `{ buf, passphrase }` entry to inherit those properties from its prototype;
/// JSON serialization drops them, while an ordinary property read preserves
/// the values that actually define the TLS identity.
unsafe fn raw_pfx_identity(options: f64) -> Option<String> {
    unsafe {
        unsafe extern "C" {
            fn js_array_is_array(value: f64) -> f64;
            fn js_buffer_is_buffer(ptr: i64) -> i32;
        }

        let pfx_bits = read_field_bits(options, "pfx")?;
        let pfx = f64::from_bits(pfx_bits);
        let is_array = JsValue::from_bits(js_array_is_array(pfx).to_bits());
        if !is_array.is_bool() || !is_array.to_bool() {
            return None;
        }
        let array = JsValue::from_bits(pfx_bits).as_pointer::<perry_ffi::ArrayHeader>();
        if array.is_null() {
            return None;
        }

        fn hash_value(
            value: JsValue,
            hasher: &mut std::collections::hash_map::DefaultHasher,
            is_buffer: unsafe extern "C" fn(i64) -> i32,
        ) {
            if value.is_string() {
                1_u8.hash(hasher);
                let ptr = value.as_string_ptr();
                if let Some(text) = perry_ffi::read_string(unsafe { JsString::from_raw(ptr) }) {
                    text.hash(hasher);
                }
                return;
            }
            if value.is_pointer() {
                let raw = value.as_pointer::<u8>() as i64;
                if unsafe { is_buffer(raw) } != 0 {
                    2_u8.hash(hasher);
                    perry_ffi::bytes::no_gc(|scope| {
                        if let Some(bytes) = perry_ffi::read_buffer_bytes(
                            raw as *const perry_ffi::BufferHeader,
                            scope,
                        ) {
                            bytes.hash(hasher);
                        }
                    });
                    return;
                }
            }
            value.bits().hash(hasher);
        }

        let default_passphrase =
            perry_ffi::object_field_by_name(JsValue::from_bits(options.to_bits()), "passphrase");
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let len = perry_ffi::js_array_length(array);
        len.hash(&mut hasher);
        for index in 0..len {
            let entry = perry_ffi::js_array_get(array, index);
            let buf = perry_ffi::object_field_by_name(entry, "buf");
            if buf.is_undefined() {
                hash_value(entry, &mut hasher, js_buffer_is_buffer);
            } else {
                hash_value(buf, &mut hasher, js_buffer_is_buffer);
            }
            let passphrase = perry_ffi::object_field_by_name(entry, "passphrase");
            hash_value(
                if passphrase.is_undefined() {
                    default_passphrase
                } else {
                    passphrase
                },
                &mut hasher,
                js_buffer_is_buffer,
            );
        }
        Some(format!("{:016x}", hasher.finish()))
    }
}

#[cfg(test)]
#[test]
fn default_https_agents_belong_to_their_worker_heap() {
    let workers: Vec<_> = (0..2)
        .map(|_| {
            std::thread::spawn(|| {
                let worker = perry_runtime::agent::enter_worker_agent();
                let handle = default_https_agent_handle();
                assert_eq!(
                    get_handle::<AgentHandle>(handle).unwrap().owner_agent,
                    perry_ffi::agent_post::current_agent(),
                    "a default HTTPS Agent must belong to its worker heap"
                );
                assert_eq!(default_https_agent_handle(), handle);
                perry_runtime::agent::retire_agent(worker);
                handle
            })
        })
        .collect();
    let handles: Vec<_> = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect();
    assert_ne!(
        handles[0], handles[1],
        "workers must not share their default HTTPS Agent"
    );
}
