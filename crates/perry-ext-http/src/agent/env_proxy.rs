//! `NODE_USE_ENV_PROXY=1` for the built-in `createConnection`. A request whose
//! connection is the program's never dials, so the proxy has to be chosen where
//! an inherited `createConnection` opens the socket.

use super::connect::is_function;
use super::*;
use crate::client_turnloop::{dial_host, proxy};
use crate::{is_nullish, is_string_value};
use perry_ext_net::native_transport as net;
use perry_ffi::{runtime_get, runtime_set, TransientRootScope};

/// On the state of a socket opened to a proxy: the proxy's URL, and for https
/// the options of the peer behind the tunnel.
const PROXY: &str = "httpProxy";
const ASKED: &str = "httpProxyOptions";

unsafe extern "C" {
    fn js_number_coerce(value: f64) -> f64;
}
unsafe extern "C-unwind" {
    fn js_object_assign_one(target: f64, source: f64) -> f64;
}

fn is_object(value: f64) -> bool {
    JsValue::from_bits(value.to_bits()).is_pointer() && !is_function(value)
}

/// The options of `createConnection(options)` or `(port, host, options)`.
unsafe fn asked(args: [f64; 4]) -> f64 {
    if is_object(args[0]) {
        return args[0];
    }
    let scope = TransientRootScope::enter();
    let args = args.map(|arg| scope.root_nanbox(arg));
    let record = scope.root_nanbox(empty_object_f64());
    unsafe {
        if let Some(options) = args.iter().find(|arg| is_object(arg.get())) {
            js_object_assign_one(record.get(), options.get());
        }
        if !is_nullish(args[0].get()) {
            runtime_set(record.get(), b"port", args[0].get());
        }
        if is_string_value(args[1].get()) {
            runtime_set(record.get(), b"host", args[1].get());
        }
    }
    record.get()
}

/// The host and port `options` name, `None` for a pipe or an invalid port.
pub(crate) unsafe fn target(options: f64) -> Option<(String, u16)> {
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let text = |name: &'static [u8]| {
        JsValue::from_bits(unsafe { runtime_get(options.get(), name) }.to_bits())
            .to_owned_string()
            .filter(|text| !text.is_empty())
    };
    if text(b"path").is_some() {
        return None;
    }
    let host = text(b"host").unwrap_or_else(|| "localhost".to_string());
    let port = unsafe { js_number_coerce(runtime_get(options.get(), b"port")) };
    let valid = port.fract() == 0.0 && (1.0..=65535.0).contains(&port);
    valid.then_some((host, port as u16))
}

/// Connect to the proxy the environment names for this call, `None` when the
/// connection is direct. A proxy that cannot be used throws: going direct would
/// bypass it.
pub(super) unsafe fn connect(secure: bool, args: [f64; 4]) -> Option<Handle> {
    if !crate::node_env_proxy_enabled() {
        return None;
    }
    let scope = TransientRootScope::enter();
    let args = args.map(|arg| scope.root_nanbox(arg));
    let options = scope.root_nanbox(unsafe { asked(args.each_ref().map(|arg| arg.get())) });
    let (host, port) = unsafe { target(options.get()) }?;
    let scheme = if secure { "https" } else { "http" };
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    let proxy = url::Url::parse(&format!("{scheme}://{host}:{port}/"))
        .map_err(|error| error.to_string())
        .and_then(|url| proxy::proxy_for(&url))
        .unwrap_or_else(|message| {
            perry_ffi::throw_with_code(&message, "ERR_PROXY_INVALID_CONFIG", ErrorKind::Error)
        })?;
    if secure {
        // Throws for a bad option before anything connects.
        unsafe { perry_ext_net::ClientContext::read(options.get()) };
    }
    let connected = match args.iter().rev().find(|arg| is_function(arg.get())) {
        Some(callback) if !secure => callback.get(),
        _ => f64::from_bits(TAG_UNDEFINED),
    };
    let connected = scope.root_nanbox(connected);
    let to = scope.root_nanbox(empty_object_f64());
    let host = scope.root_nanbox(string_value(&dial_host(&proxy).unwrap_or_default()));
    let port = proxy.port_or_known_default().unwrap_or(80);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    unsafe {
        runtime_set(to.get(), b"host", host.get());
        runtime_set(to.get(), b"port", f64::from(port));
        let socket = perry_ext_net::js_net_socket_connect(to.get(), connected.get(), undefined);
        let socket = scope.root_addr(socket);
        let state = scope.root_nanbox(net::state(handle_value(socket.get())));
        let url = scope.root_nanbox(string_value(proxy.as_str()));
        net::own_set(state.get(), PROXY, url.get());
        if secure {
            net::own_set(state.get(), ASKED, options.get());
        }
        Some(socket.get())
    }
}

/// The proxy [`connect`] opened `socket` to, and the options of the peer an
/// https tunnel leads to.
pub(crate) fn dialed(socket: f64) -> Option<(url::Url, Option<f64>)> {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(socket));
    let proxy = JsValue::from_bits(net::record_get(state.get(), PROXY).to_bits());
    let proxy = url::Url::parse(&proxy.to_owned_string()?).ok()?;
    let options = net::record_get(state.get(), ASKED);
    Some((proxy, is_object(options).then_some(options)))
}
