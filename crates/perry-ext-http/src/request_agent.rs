//! The agent a client request resolves to (`req.agent`), and what Node's
//! `ClientRequest` constructor takes from it: the protocol it accepts and the
//! port it defaults to.

use std::collections::HashMap;

use super::*;
use crate::agent::AgentHandle;

const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;

unsafe extern "C" {
    fn js_native_module_property_by_name(
        module: *const u8,
        module_len: usize,
        property: *const u8,
        property_len: usize,
    ) -> f64;
    fn js_is_truthy(value: f64) -> i32;
}

fn option(options: f64, name: &str) -> f64 {
    if is_string_value(options) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    f64::from_bits(
        perry_ffi::object_field_by_name(JsValue::from_bits(options.to_bits()), name).bits(),
    )
}

/// The value `req.agent` holds: `options.agent`, or the module's current
/// `globalAgent` unless the request brings its own `createConnection`.
/// `agent: false` stays `false` here; see [`property`].
unsafe fn resolve(options: f64, module: &str) -> f64 {
    unsafe {
        let agent = option(options, "agent");
        if !is_nullish(agent) || agent::request_create_connection_from_options(options) != 0 {
            return agent;
        }
        let property = "globalAgent";
        js_native_module_property_by_name(
            module.as_ptr(),
            module.len(),
            property.as_ptr(),
            property.len(),
        )
    }
}

/// Resolve the request's agent, check that it speaks the URL's protocol and
/// give the URL its default port. `named` is whether a URL or
/// `options.protocol` named the protocol.
pub(crate) unsafe fn settle(
    options: f64,
    named: bool,
    module: &str,
    url: &mut String,
    headers: &mut HashMap<String, String>,
) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    unsafe {
        let agent = scope.root_nanbox(resolve(options.get(), module));
        check_protocol(agent.get(), &options, url, named, module);
        default_port(agent.get(), options.get(), url, headers);
        agent.get()
    }
}

/// The native pool behind an agent value, 0 for none. An embedder may box the
/// id as a pointer.
fn native(agent: f64) -> Handle {
    let value = JsValue::from_bits(agent.to_bits());
    if !value.is_handle() && !value.is_pointer() {
        return 0;
    }
    let handle = (value.bits() & PTR_MASK) as Handle;
    if perry_ffi::get_handle::<AgentHandle>(handle).is_some() {
        handle
    } else {
        0
    }
}

/// The pool the request runs on. An https request always has one: the TLS
/// session state lives there.
pub(crate) fn pool(agent: f64, module: &str) -> Handle {
    match native(agent) {
        0 if module == "https" => agent::default_https_agent_handle(),
        handle => handle,
    }
}

unsafe fn agent_protocol(agent: f64) -> Option<String> {
    let value = JsValue::from_bits(agent.to_bits());
    if !value.is_pointer() && !value.is_handle() {
        return None;
    }
    let protocol = unsafe { perry_ffi::runtime_get(agent, b"protocol") };
    JsValue::from_bits(protocol.to_bits())
        .to_owned_string()
        .filter(|protocol| !protocol.is_empty())
}

/// Throw `ERR_INVALID_PROTOCOL` unless the agent speaks the request's
/// protocol.
unsafe fn check_protocol(
    agent: f64,
    options: &perry_ffi::TransientRootedNanbox,
    url: &str,
    named: bool,
    module: &str,
) {
    let expected = unsafe { agent_protocol(agent) };
    let factory = format!("{module}:");
    let scheme = url.split_once("://").map_or(module, |(scheme, _)| scheme);
    let protocol = format!("{scheme}:");
    let accepted = match &expected {
        // Nothing but the default agent names a protocol.
        _ if !named && is_nullish(option(options.get(), "agent")) => true,
        // A JS agent may derive `protocol` from Node's own stack frames, as
        // `agent-base` does, and those do not exist here.
        Some(_) if native(agent) == 0 && protocol == factory => true,
        Some(expected) => *expected == protocol,
        None => protocol == factory,
    };
    if !accepted {
        let expected = expected.unwrap_or(factory);
        perry_ffi::throw_with_code(
            &format!("Protocol \"{protocol}\" not supported. Expected \"{expected}\""),
            "ERR_INVALID_PROTOCOL",
            perry_ffi::ErrorKind::TypeError,
        );
    }
}

/// A URL that names no port takes `options.defaultPort`, else the agent's.
/// The Host header leaves a default port out, so it is fixed here.
unsafe fn default_port(
    agent: f64,
    options: f64,
    url: &mut String,
    headers: &mut HashMap<String, String>,
) {
    let mut port = option(options, "defaultPort");
    if unsafe { js_is_truthy(port) } == 0 {
        if native(agent) == 0 {
            return;
        }
        port = agent::js_http_agent_default_port(native(agent));
    }
    let port = JsValue::from_bits(port.to_bits());
    let port = if port.is_number() {
        Some(port.to_number())
    } else {
        port.to_owned_string().and_then(|port| port.parse().ok())
    };
    let Some(port) = port.filter(|port| port.fract() == 0.0 && (1.0..=65535.0).contains(port))
    else {
        return;
    };
    let scheme_port = if url.starts_with("https:") {
        443.0
    } else {
        80.0
    };
    if port == scheme_port {
        return;
    }
    let Ok(parsed) = url::Url::parse(url) else {
        return;
    };
    let (Some(host), None) = (parsed.host_str(), parsed.port()) else {
        return;
    };
    let authority = url.find("://").map_or(0, |at| at + 3);
    let end = url[authority..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |at| authority + at);
    if !headers.keys().any(|name| name.eq_ignore_ascii_case("host")) {
        headers.insert("Host".to_string(), host.to_string());
    }
    // `host:` with an empty port is the same authority.
    let bare = url[..end].trim_end_matches(':').to_string();
    *url = format!("{bare}:{port}{}", &url[end..]);
}

/// Record `req.agent` on the new request.
pub(crate) fn note(request: Handle, agent: f64) {
    with_handle_mut::<ClientRequestHandle, _, _>(request, |request| {
        request.agent_bits = agent.to_bits();
        request.agent_false = agent.to_bits() == TAG_FALSE;
    });
}

/// `req.agent`. Node gives an `agent: false` request a fresh default agent; it
/// is born when the program first asks for it.
pub(crate) unsafe fn property(request: Handle) -> Option<f64> {
    let (bits, secure) = with_handle_mut::<ClientRequestHandle, _, _>(request, |request| {
        (request.agent_bits, request.url.starts_with("https:"))
    })?;
    if bits != TAG_FALSE {
        return Some(f64::from_bits(if bits == 0 { TAG_UNDEFINED } else { bits }));
    }
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let agent = client_payloads::handle_word(unsafe {
        if secure {
            agent::js_https_agent_new(undefined)
        } else {
            agent::js_http_agent_new(undefined)
        }
    });
    with_handle_mut::<ClientRequestHandle, _, _>(request, |request| request.agent_bits = agent);
    Some(f64::from_bits(agent))
}
