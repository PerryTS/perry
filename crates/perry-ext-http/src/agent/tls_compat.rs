//! HTTPS Agent defaults, the observable TLS session cache, and pool identity.
//! The rustls configs are cached per option identity in `client_turnloop::tls`.

use super::*;
use std::hash::{Hash, Hasher};

unsafe extern "C" {
    fn js_https_global_agent_sync_maps(sockets: f64, free_sockets: f64, requests: f64);
    fn js_https_global_agent_emit(event_ptr: *const u8, event_len: usize, arg0: f64, arg1: f64);
}

/// `maxCachedSessions` as a limit; a value that is no number sets none.
fn session_limit(agent: &AgentHandle) -> f64 {
    let limit = JsValue::from_bits(agent.max_cached_sessions.to_bits());
    if limit.is_number() {
        limit.to_number()
    } else {
        f64::INFINITY
    }
}

pub(crate) fn set_max_cached_sessions(handle: Handle, limit: f64) {
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.max_cached_sessions = plain_number(limit);
    }
}

#[derive(Clone)]
pub(crate) struct TlsSessionEntry {
    /// The id `TLSSocket` reports; the session's own bytes stay in rustls.
    id: u64,
    /// The server's port, kept apart so that nothing parses the key.
    port: u16,
    authorized: bool,
    resumption: rustls::client::Resumption,
}

/// The store a TLS connection under `key` resumes from and saves to.
pub(crate) fn resumption(handle: Handle, key: &str, port: u16) -> rustls::client::Resumption {
    let cached = session_entry(handle, key, port).0;
    cached.map_or_else(rustls::client::Resumption::disabled, |entry| {
        entry.resumption
    })
}

pub(crate) fn tls_session_for_request(handle: Handle, key: &str, port: u16) -> (u64, bool) {
    let (entry, known) = session_entry(handle, key, port);
    if let Some(entry) = entry {
        return (entry.id, known);
    }
    (next_session_id(handle), false)
}

fn next_session_id(handle: Handle) -> u64 {
    get_handle_mut::<AgentHandle>(handle).map_or(1, |agent| {
        agent.next_tls_session = agent.next_tls_session.wrapping_add(1).max(1);
        agent.next_tls_session
    })
}

/// The entry of `key`, born here within `maxCachedSessions`, and whether it
/// was there already. `None` when the agent caches nothing.
fn session_entry(handle: Handle, key: &str, port: u16) -> (Option<TlsSessionEntry>, bool) {
    let Some(agent) = get_handle_mut::<AgentHandle>(handle) else {
        return (None, false);
    };
    let limit = session_limit(agent);
    if limit == 0.0 {
        return (None, false);
    }
    if let Some(entry) = agent.tls_sessions.get(key) {
        return (Some(entry.clone()), true);
    }
    while agent.tls_sessions.len() as f64 >= limit {
        let Some(oldest) = agent.tls_session_order.pop_front() else {
            break;
        };
        agent.tls_sessions.remove(&oldest);
    }
    let entry = TlsSessionEntry {
        id: next_session_id(handle),
        port,
        authorized: false,
        resumption: rustls::client::Resumption::in_memory_sessions(8),
    };
    agent.tls_sessions.insert(key.to_string(), entry.clone());
    agent.tls_session_order.push_back(key.to_string());
    (Some(entry), false)
}

pub(crate) fn tls_session_authorized(handle: Handle, key: &str) -> bool {
    get_handle::<AgentHandle>(handle)
        .and_then(|agent| agent.tls_sessions.get(key))
        .is_some_and(|entry| entry.authorized)
}

pub(crate) fn set_tls_session_authorized(handle: Handle, key: &str, authorized: bool) {
    if let Some(session) =
        get_handle_mut::<AgentHandle>(handle).and_then(|agent| agent.tls_sessions.get_mut(key))
    {
        session.authorized = authorized;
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
        agent.tls_sessions.retain(|_, entry| entry.port != port);
        agent
            .tls_session_order
            .retain(|key| agent.tls_sessions.contains_key(key));
    });
}
pub(crate) fn default_https_agent_handle() -> Handle {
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
        secure: true,
        default_port: 443.0,
        keep_alive: true,
        ..AgentHandle::default()
    })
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
        // Node names the pool after the host and port the request goes to.
        let mut opts = crate::parse_options_object(options_f64)
            .filter(serde_json::Value::is_object)
            .unwrap_or_else(|| serde_json::json!({}));
        if let Ok(url) = url::Url::parse(url) {
            opts["host"] = url.host_str().unwrap_or("localhost").into();
            opts["port"] = url.port_or_known_default().into();
        }
        let opts = Some(opts);
        let mut name = build_http_agent_name(opts.as_ref());
        if is_https(handle) {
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
