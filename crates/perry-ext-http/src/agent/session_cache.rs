//! `https.Agent.prototype`, and the session cache its underscore methods keep
//! on their receiver: `agent._sessionCache` is a `{ map, list }` object user
//! code reads and may replace, so the methods go through it with ordinary
//! property access, as Node's do. rustls resumes from its own store
//! (`client_turnloop::tls`), which this object does not feed.

use super::*;
use perry_ffi::{runtime_call, runtime_get, JsThis};

unsafe extern "C" {
    fn js_object_get_property_key(object: f64, key: f64) -> f64;
    fn js_object_set_property_key(object: f64, key: f64, value: f64) -> f64;
    fn js_object_delete_field_value(object: f64, key: *const StringHeader) -> i32;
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

/// `object[name]`, throwing Node's TypeError on a nullish `object`.
unsafe fn member(object: f64, name: &'static [u8]) -> f64 {
    let value = JsValue::from_bits(object.to_bits());
    unsafe {
        if value.is_undefined() || value.is_null() {
            js_throw_type_error_property_access(
                u32::from(value.is_null()),
                name.as_ptr(),
                name.len(),
            );
        }
        runtime_get(object, name)
    }
}

/// `delete object[key]` for a key already used as a property name.
unsafe fn delete_key(object: f64, key: f64) {
    let Some(name) = JsValue::from_bits(key.to_bits()).to_owned_string() else {
        return;
    };
    let scope = perry_ffi::TransientRootScope::enter();
    let object = scope.root_nanbox(object);
    let name = alloc_string(&name);
    unsafe { js_object_delete_field_value(object.get(), name.as_raw()) };
}

unsafe fn get_session(agent: f64, key: f64) -> f64 {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let key = scope.root_nanbox(key);
        let map = member(runtime_get(agent, b"_sessionCache"), b"map");
        js_object_get_property_key(map, key.get())
    }
}

unsafe fn cache_session(agent: f64, key: f64, session: f64) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let agent = scope.root_nanbox(agent);
        let key = scope.root_nanbox(key);
        let session = scope.root_nanbox(session);
        let limit = number(runtime_get(agent.get(), b"maxCachedSessions"));
        if limit == Some(0.0) {
            return;
        }
        let cache = scope.root_nanbox(runtime_get(agent.get(), b"_sessionCache"));
        let map = scope.root_nanbox(member(cache.get(), b"map"));
        let known = js_object_get_property_key(map.get(), key.get());
        if js_is_truthy(known) == 0 {
            let list = scope.root_nanbox(member(cache.get(), b"list"));
            let length = number(member(list.get(), b"length"));
            if length
                .zip(limit)
                .is_some_and(|(length, limit)| length >= limit)
            {
                delete_key(map.get(), runtime_call(list.get(), b"shift", &[]));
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
        let cache = scope.root_nanbox(runtime_get(agent, b"_sessionCache"));
        let list = scope.root_nanbox(member(cache.get(), b"list"));
        let index = runtime_call(list.get(), b"indexOf", &[key.get()]);
        if number(index) == Some(-1.0) {
            return;
        }
        runtime_call(list.get(), b"splice", &[index, 1.0]);
        delete_key(member(cache.get(), b"map"), key.get());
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
    let cached = agent_field(handle, undefined(), |agent| agent.session_cache);
    if cached.to_bits() != TAG_UNDEFINED || !is_https(handle) {
        return cached;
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
        agent.session_cache = cache.get();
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

/// Node returns false only for a socket checked by a per-request
/// `checkServerIdentity`, which this transport never pools.
unsafe extern "C" fn proto_keep_socket_alive(
    _: *const RawClosureHeader,
    _: JsThis,
    _socket: f64,
) -> f64 {
    bool_f64(true)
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
