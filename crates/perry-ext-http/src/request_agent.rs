//! The agent a client request resolves to (`req.agent`), and what Node's
//! `ClientRequest` constructor takes from it: the protocol it accepts and the
//! port it defaults to.

use std::collections::HashMap;

use super::*;
use crate::agent::AgentHandle;

unsafe extern "C" {
    fn js_native_module_property_by_name(
        module: *const u8,
        module_len: usize,
        property: *const u8,
        property_len: usize,
    ) -> f64;
    fn js_is_truthy(value: f64) -> i32;
    fn js_jsvalue_to_string(value: f64) -> *mut StringHeader;
    fn js_native_this_alias(value: f64) -> f64;
    fn js_object_lookup_getter(this: f64, key: f64) -> f64;
    fn js_object_get_prototype_of(value: f64) -> f64;
    fn js_proxy_is_proxy(value: f64) -> i32;
}

unsafe extern "C-unwind" {
    fn js_new_function_construct(function: f64, args: *const f64, args_len: usize) -> f64;
}

fn option(options: f64, name: &'static str) -> f64 {
    if is_string_value(options) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let value = JsValue::from_bits(options.to_bits());
    if value.is_pointer() {
        return unsafe { perry_ffi::runtime_get(options, name.as_bytes()) };
    }
    f64::from_bits(perry_ffi::object_field_by_name(value, name).bits())
}

unsafe fn global_agent(module: &str) -> f64 {
    let property = "globalAgent";
    unsafe {
        js_native_module_property_by_name(
            module.as_ptr(),
            module.len(),
            property.as_ptr(),
            property.len(),
        )
    }
}

/// The value `req.agent` holds: `options.agent`, or the module's current
/// `globalAgent` unless the request brings its own `createConnection`.
/// `agent: false` is a new Agent of the class `globalAgent` has, so what the
/// program did to that class applies to it.
unsafe fn resolve(options: &perry_ffi::TransientRootedNanbox, module: &str) -> f64 {
    unsafe {
        let agent = option(options.get(), "agent");
        if agent.to_bits() == JsValue::FALSE.bits() {
            let class = perry_ffi::runtime_get(global_agent(module), b"constructor");
            return js_new_function_construct(class, std::ptr::null(), 0);
        }
        if !is_nullish(agent) || agent::request_create_connection_from_options(options.get()) != 0 {
            return agent;
        }
        global_agent(module)
    }
}

/// What [`settle`] decides for a request.
pub(crate) struct Settled {
    pub(crate) agent: f64,
    /// The agent serves this request alone and keeps no socket.
    pub(crate) single: bool,
    pub(crate) url: String,
}

/// Resolve the request's agent, check that it speaks the target's protocol and
/// settle the port. `scheme` is the [`default_scheme`] of `module`.
pub(crate) unsafe fn settle(
    options: f64,
    target: &Target,
    module: &'static str,
    scheme: &str,
    headers: &mut HashMap<String, String>,
) -> Settled {
    let scope = perry_ffi::TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    unsafe {
        let agent = scope.root_nanbox(resolve(&options, module));
        let single = option(options.get(), "agent").to_bits() == JsValue::FALSE.bits()
            && js_is_truthy(agent::connect::get(agent.get(), b"keepAlive")) == 0;
        agent::connect::check_agent(agent.get());
        let speaks = agent_protocol(agent.get());
        let default = if speaks.as_deref() == Some("http:")
            && (module, target.scheme.as_str()) == ("https", "https")
            && derives_protocol(&agent)
        {
            None
        } else {
            let own = !is_nullish(option(options.get(), "agent"));
            check_protocol(speaks, target, own, scheme);
            default_port(&agent, &options)
        };
        let url = settle_port(target, default, headers);
        Settled {
            agent: agent.get(),
            single,
            url,
        }
    }
}

/// The native agent behind an agent value, 0 for none: its own, or that of the
/// Agent it inherits from (`Object.create(agent)`).
pub(crate) fn native(agent: f64) -> Handle {
    let mut object = agent;
    loop {
        let handle = own_native(object);
        let value = JsValue::from_bits(object.to_bits());
        if handle != 0 || !value.is_pointer() || unsafe { js_proxy_is_proxy(object) } != 0 {
            return handle;
        }
        object = unsafe { js_object_get_prototype_of(object) };
    }
}

/// The handle itself, or the one an instance of an Agent subclass forwards to.
/// An embedder may box the id as a pointer.
fn own_native(agent: f64) -> Handle {
    let value = JsValue::from_bits(agent.to_bits());
    if !value.is_handle() && !value.is_pointer() {
        return 0;
    }
    let is_agent = |handle| perry_ffi::get_handle::<AgentHandle>(handle).is_some();
    let handle = (value.bits() & PTR_MASK) as Handle;
    if is_agent(handle) {
        return handle;
    }
    let alias = unsafe { js_native_this_alias(agent) }.to_bits();
    let handle = (alias & PTR_MASK) as Handle;
    if JsValue::from_bits(alias).is_handle() && is_agent(handle) {
        handle
    } else {
        0
    }
}

/// The pool a request of `scheme` runs on. An https request always has one:
/// the TLS session state lives there.
pub(crate) unsafe fn pool(agent: f64, scheme: &str) -> Handle {
    let handle = match native(agent) {
        0 if scheme == "https" => agent::default_https_agent_handle(),
        0 => return 0,
        handle => handle,
    };
    // `maxCachedSessions` written on a subclass instance or on `globalAgent`
    // is the object's own property, which the native agent does not see.
    let scope = perry_ffi::TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    unsafe {
        if scheme == "https"
            && JsValue::from_bits(agent.get().to_bits()).is_pointer()
            && has_options(agent.get())
        {
            let limit = agent::connect::get(agent.get(), b"maxCachedSessions");
            agent::set_max_cached_sessions(handle, limit);
        }
    }
    handle
}

/// Whether an https request takes the options of this agent: Perry's own
/// `globalAgent` is an object without a native agent.
pub(crate) unsafe fn has_options(agent: f64) -> bool {
    let scope = perry_ffi::TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    native(agent.get()) != 0 || unsafe { global_agent("https") }.to_bits() == agent.get().to_bits()
}

/// `agent.protocol` as Node prints it, `None` when it is falsy.
unsafe fn agent_protocol(agent: f64) -> Option<String> {
    let value = JsValue::from_bits(agent.to_bits());
    if !value.is_pointer() && !value.is_handle() {
        return None;
    }
    unsafe {
        let protocol = agent::connect::get(agent, b"protocol");
        if js_is_truthy(protocol) == 0 {
            return None;
        }
        read_str(js_jsvalue_to_string(protocol))
    }
}

/// The scheme of a request that names none: that of the module's current
/// `globalAgent`, whatever agent the request brings.
pub(crate) unsafe fn default_scheme(module: &'static str) -> &'static str {
    match unsafe { agent_protocol(global_agent(module)) }.as_deref() {
        Some("http:") => "http",
        Some("https:") => "https",
        _ => module,
    }
}

/// Whether the agent computes `protocol`, as `agent-base` does from Node's own
/// stack frames. Those do not exist here, so its answer for an https request
/// is wrong, and so is its `defaultPort`.
pub(crate) unsafe fn derives_protocol(agent: &perry_ffi::TransientRootedNanbox) -> bool {
    if !JsValue::from_bits(agent.get().to_bits()).is_pointer() {
        return false;
    }
    let key = perry_ffi::alloc_string("protocol");
    let key = f64::from_bits(JsValue::from_string_ptr(key.as_raw()).bits());
    !is_nullish(unsafe { js_object_lookup_getter(agent.get(), key) })
}

/// Throw `ERR_INVALID_PROTOCOL` unless `speaks`, the agent's protocol, is the
/// target's. `own` is whether the request brought the agent.
fn check_protocol(speaks: Option<String>, target: &Target, own: bool, scheme: &str) {
    // Nothing but the default agent names a protocol.
    if !target.names_protocol && !own {
        return;
    }
    let expected = speaks.unwrap_or_else(|| format!("{scheme}:"));
    let protocol = format!("{}:", target.scheme);
    if expected != protocol {
        perry_ffi::throw_with_code(
            &format!("Protocol \"{protocol}\" not supported. Expected \"{expected}\""),
            "ERR_INVALID_PROTOCOL",
            perry_ffi::ErrorKind::TypeError,
        );
    }
}

/// The port of a request that names none: `options.defaultPort`, else the
/// agent's. `None` without an agent, or when the value is no port.
unsafe fn default_port(
    agent: &perry_ffi::TransientRootedNanbox,
    options: &perry_ffi::TransientRootedNanbox,
) -> Option<u16> {
    let mut port = option(options.get(), "defaultPort");
    if unsafe { js_is_truthy(port) } == 0 {
        let value = JsValue::from_bits(agent.get().to_bits());
        if !value.is_pointer() && !value.is_handle() {
            return None;
        }
        port = unsafe { agent::connect::get(agent.get(), b"defaultPort") };
    }
    let port = JsValue::from_bits(port.to_bits());
    if port.is_number() {
        let number = port.to_number();
        (number.fract() == 0.0 && (1.0..=65535.0).contains(&number)).then_some(number as u16)
    } else {
        port.to_owned_string()?
            .parse()
            .ok()
            .filter(|port| *port != 0)
    }
}

/// The URL with its port. Node's Host header leaves out the default port and
/// the transport's leaves out the scheme's, so where they differ it is set here.
fn settle_port(
    target: &Target,
    default: Option<u16>,
    headers: &mut HashMap<String, String>,
) -> String {
    let scheme_port = if target.scheme == "https" { 443 } else { 80 };
    let port = target
        .port
        .clone()
        .or_else(|| Some(default?.to_string()).filter(|_| default != Some(scheme_port)));
    if let Some(default) = default.filter(|default| *default != scheme_port) {
        let is = |other: u16| port.as_deref().and_then(|port| port.parse().ok()) == Some(other);
        let explicit = headers.keys().any(|name| name.eq_ignore_ascii_case("host"));
        if !explicit && is(default) {
            headers.insert("Host".to_string(), target.authority());
        } else if !explicit && is(scheme_port) {
            headers.insert(
                "Host".to_string(),
                format!("{}:{scheme_port}", target.authority()),
            );
        }
    }
    target.url(port.as_deref())
}

/// Record `req.agent` on the new request.
pub(crate) fn note(request: Handle, agent: f64, single: bool) {
    with_handle_mut::<ClientRequestHandle, _, _>(request, |request| {
        request.agent_bits = agent.to_bits();
        request.agent_false = single;
    });
}

/// The TLS sessions the request may resume. An `agent: false` request runs on
/// an agent of its own, which has none.
pub(crate) fn resumption(request: Handle, port: u16) -> rustls::client::Resumption {
    perry_ffi::get_handle::<ClientRequestHandle>(request)
        .filter(|request| !request.agent_false)
        .map_or_else(rustls::client::Resumption::disabled, |request| {
            agent::resumption(request.agent_handle, &request.agent_key, port)
        })
}

/// `req.agent`.
pub(crate) fn property(request: Handle) -> Option<f64> {
    let bits = perry_ffi::get_handle::<ClientRequestHandle>(request)?.agent_bits;
    Some(f64::from_bits(if bits == 0 { TAG_UNDEFINED } else { bits }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_header_leaves_out_only_the_default_port() {
        let settled = |options: serde_json::Value, default| {
            let mut headers = HashMap::new();
            let target = Target::new(None, &options, "http");
            let url = settle_port(&target, default, &mut headers);
            (url, headers.remove("Host"))
        };
        let explicit = serde_json::json!({"host": "h", "port": 80});
        let absent = serde_json::json!({"host": "h"});
        assert_eq!(
            settled(explicit.clone(), Some(8080)),
            ("http://h:80/".into(), Some("h:80".into()))
        );
        assert_eq!(
            settled(absent.clone(), Some(8080)),
            ("http://h:8080/".into(), Some("h".into()))
        );
        assert_eq!(
            settled(serde_json::json!({"host": "h", "port": 8080}), Some(8080)),
            ("http://h:8080/".into(), Some("h".into()))
        );
        assert_eq!(settled(explicit, Some(80)), ("http://h:80/".into(), None));
        assert_eq!(settled(absent, None), ("http://h/".into(), None));
    }
}
