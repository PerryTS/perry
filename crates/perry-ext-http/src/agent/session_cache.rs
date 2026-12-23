//! `https.Agent.prototype`, and the session cache its underscore methods keep
//! on their receiver: `agent._sessionCache` is a `{ map, list }` object user
//! code reads and may replace, so the methods go through it with ordinary
//! property access, as Node's do. rustls resumes from its own store
//! (`client_turnloop::tls`), which this object does not feed.

use super::*;
use crate::is_nullish;
use perry_ffi::{runtime_call, runtime_get, JsThis};

unsafe extern "C" {
    fn js_object_get_property_key(object: f64, key: f64) -> f64;
    fn js_object_set_property_key(object: f64, key: f64, value: f64) -> f64;
    fn js_object_delete_dynamic_value(object: f64, key: f64) -> i32;
    fn js_require_object_coercible(value: f64) -> f64;
}

unsafe extern "C-unwind" {
    fn js_throw_type_error_property_access(
        receiver_is_null: u32,
        name: *const u8,
        name_len: usize,
    ) -> !;
}

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn number(value: f64) -> Option<f64> {
    let value = JsValue::from_bits(value.to_bits());
    value.is_number().then(|| value.to_number())
}

/// Throw Node's TypeError for reading `name` of a nullish `object`.
pub(super) fn check_readable(object: f64, name: &str) {
    if is_nullish(object) {
        unsafe {
            js_throw_type_error_property_access(
                u32::from(JsValue::from_bits(object.to_bits()).is_null()),
                name.as_ptr(),
                name.len(),
            )
        }
    }
}

/// `object[name]`, throwing Node's TypeError on a nullish `object`.
unsafe fn member(object: f64, name: &'static str) -> f64 {
    check_readable(object, name);
    unsafe { runtime_get(object, name.as_bytes()) }
}

/// `map[key]` for any key, with the same TypeError.
unsafe fn entry(map: f64, key: f64) -> f64 {
    let name = JsValue::from_bits(key.to_bits());
    let name = match number(key) {
        Some(number) => number.to_string(),
        None => name.to_owned_string().unwrap_or_default(),
    };
    check_readable(map, &name);
    unsafe { js_object_get_property_key(map, key) }
}

unsafe fn get_session(agent: f64, key: f64) -> f64 {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let key = scope.root_nanbox(key);
        let map = member(connect::get(agent, b"_sessionCache"), "map");
        entry(map, key.get())
    }
}

unsafe fn cache_session(agent: f64, key: f64, session: f64) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let agent = scope.root_nanbox(agent);
        let key = scope.root_nanbox(key);
        let session = scope.root_nanbox(session);
        let limit = number(connect::get(agent.get(), b"maxCachedSessions"));
        if limit == Some(0.0) {
            return;
        }
        let cache = scope.root_nanbox(connect::get(agent.get(), b"_sessionCache"));
        let map = scope.root_nanbox(member(cache.get(), "map"));
        let known = entry(map.get(), key.get());
        if js_is_truthy(known) == 0 {
            let list = scope.root_nanbox(member(cache.get(), "list"));
            let length = number(member(list.get(), "length"));
            if length
                .zip(limit)
                .is_some_and(|(length, limit)| length >= limit)
            {
                let oldest = runtime_call(list.get(), b"shift", &[]);
                js_object_delete_dynamic_value(map.get(), oldest);
            }
            runtime_call(list.get(), b"push", &[key.get()]);
        }
        js_object_set_property_key(map.get(), key.get(), session.get());
    }
}

unsafe fn evict_session(agent: f64, key: f64) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let key = scope.root_nanbox(key);
        let cache = scope.root_nanbox(connect::get(agent, b"_sessionCache"));
        let list = scope.root_nanbox(member(cache.get(), "list"));
        let index = runtime_call(list.get(), b"indexOf", &[key.get()]);
        if number(index) == Some(-1.0) {
            return;
        }
        runtime_call(list.get(), b"splice", &[index, 1.0]);
        let map = js_require_object_coercible(member(cache.get(), "map"));
        js_object_delete_dynamic_value(map, key.get());
    }
}

/// The session-cache methods, `None` for any other name.
pub(super) unsafe fn call(agent: f64, method: &str, args: [f64; 2]) -> Option<f64> {
    unsafe {
        Some(match method {
            "_getSession" => get_session(agent, args[0]),
            "_cacheSession" => {
                cache_session(agent, args[0], args[1]);
                undefined()
            }
            "_evictSession" => {
                evict_session(agent, args[0]);
                undefined()
            }
            _ => return None,
        })
    }
}

/// The one `_sessionCache` object of an https agent handle, born on first read.
pub(super) fn of_handle(handle: Handle) -> f64 {
    if let Some(cached) = agent_field(handle, None, |agent| agent.session_cache) {
        return cached;
    }
    if !is_https(handle) {
        return undefined();
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let map = scope.root_nanbox(empty_object_f64());
    let list = scope.root_nanbox(f64::from_bits(
        JsValue::from_object_ptr(unsafe { perry_ffi::js_array_alloc(0) }).bits(),
    ));
    let cache = scope.root_nanbox(empty_object_f64());
    unsafe {
        perry_ffi::runtime_set(cache.get(), b"map", map.get());
        perry_ffi::runtime_set(cache.get(), b"list", list.get());
    }
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.session_cache = Some(cache.get());
    }
    cache.get()
}

unsafe extern "C" fn proto_create_connection(
    _: *const RawClosureHeader,
    _: JsThis,
    first: f64,
    second: f64,
    third: f64,
) -> f64 {
    unsafe { create_connection(true, [first, second, third, undefined()]) }
}

/// The answer a request's own `checkServerIdentity` gave holds for that request
/// alone, so its socket is not kept.
unsafe extern "C" fn proto_keep_socket_alive(
    closure: *const RawClosureHeader,
    this: JsThis,
    socket: f64,
) -> f64 {
    let request = connect::request_of(pool::message(socket));
    if crate::client_turnloop::has_own_identity_check(request) {
        return bool_f64(false);
    }
    unsafe { connect::proto_keep_socket_alive(closure, this, socket) }
}

unsafe extern "C" fn proto_get_name(_: *const RawClosureHeader, _: JsThis, options: f64) -> f64 {
    let name = unsafe { agent_name(true, options) };
    f64::from_bits(JsValue::from_string_ptr(name).bits())
}

unsafe extern "C" fn proto_get_session(_: *const RawClosureHeader, this: JsThis, key: f64) -> f64 {
    unsafe { get_session(this.as_f64(), key) }
}

unsafe extern "C" fn proto_cache_session(
    _: *const RawClosureHeader,
    this: JsThis,
    key: f64,
    session: f64,
) -> f64 {
    unsafe { cache_session(this.as_f64(), key, session) };
    undefined()
}

unsafe extern "C" fn proto_evict_session(
    _: *const RawClosureHeader,
    this: JsThis,
    key: f64,
) -> f64 {
    unsafe { evict_session(this.as_f64(), key) };
    undefined()
}

pub(super) fn is_built_in(code: *const u8) -> bool {
    [
        proto_create_connection as *const u8,
        proto_keep_socket_alive as *const u8,
        proto_get_name as *const u8,
    ]
    .contains(&code)
}

/// Fill `https.Agent.prototype`. Each member is declared on
/// `node:https.Agent.prototype` (prototype_objects.rs).
pub(crate) unsafe fn install_prototype(proto: f64) {
    let scope = perry_ffi::TransientRootScope::enter();
    let proto = scope.root_nanbox(proto);
    let method = |name, info, length| unsafe {
        crate::server::enumerable_method(proto.get(), name, info, length)
    };
    method(
        "createConnection",
        perry_ffi::fn_info!(#[realm("node:https.Agent.prototype.createConnection")] reference export crate::agent::session_cache::proto_create_connection, 3; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    );
    method(
        "keepSocketAlive",
        perry_ffi::fn_info!(#[realm("node:https.Agent.prototype.keepSocketAlive")] reference export crate::agent::session_cache::proto_keep_socket_alive, 1; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    );
    method(
        "getName",
        perry_ffi::fn_info!(#[realm("node:https.Agent.prototype.getName")] reference export crate::agent::session_cache::proto_get_name, 1; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    );
    method(
        "_getSession",
        perry_ffi::fn_info!(#[realm("node:https.Agent.prototype._getSession")] reference export crate::agent::session_cache::proto_get_session, 1; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    );
    method(
        "_cacheSession",
        perry_ffi::fn_info!(#[realm("node:https.Agent.prototype._cacheSession")] reference export crate::agent::session_cache::proto_cache_session, 2; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    );
    method(
        "_evictSession",
        perry_ffi::fn_info!(#[realm("node:https.Agent.prototype._evictSession")] reference export crate::agent::session_cache::proto_evict_session, 1; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    );
}
