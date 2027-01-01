//! The `blockList` option of `node:net`, for the crates that own a listener or
//! a dial: [`option`] admits the value, [`refuses`] asks it about one address.

use crate::payload_events as events;
use perry_ffi::{JsValue, TransientRootScope};

unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
    fn js_runtime_describe_received(value: f64) -> f64;
}

const KEY: &[u8] = b"blockList";

fn truthy(value: f64) -> bool {
    // SAFETY: truthiness reads a live value and neither allocates nor runs JS.
    unsafe { js_is_truthy(value) != 0 }
}

/// `options.blockList`, not rooted; `None` for a falsy one. Another value that
/// is not a `BlockList` throws.
pub fn option(options: f64) -> Option<f64> {
    if !JsValue::from_bits(options.to_bits()).is_pointer() {
        return None;
    }
    // SAFETY: `options` is a live value of this agent, and nothing of Rust is
    // owned here while its getter runs.
    let list = unsafe { perry_ffi::runtime_get(options, KEY) };
    if !truthy(list) {
        return None;
    }
    if JsValue::from_bits(crate::js_net_block_list_is_block_list(list).to_bits()).to_bool() {
        return Some(list);
    }
    // SAFETY: the describer reads a live value and returns a string.
    let received = crate::payload_lookup::display(unsafe { js_runtime_describe_received(list) });
    perry_ffi::throw_with_code(
        &format!(
            "The \"options.blockList\" property must be an net.BlockList. Received {received}"
        ),
        "ERR_INVALID_ARG_TYPE",
        perry_ffi::ErrorKind::TypeError,
    )
}

/// Make `list` the `blockList` of `holder`, a server or a socket.
pub fn install(holder: f64, list: Option<f64>) {
    if let Some(list) = list {
        // SAFETY: both are live values of this agent, and the store roots them.
        unsafe { perry_ffi::runtime_set(holder, KEY, list) };
    }
}

/// Whether `holder` has a list now. One that cannot be read counts.
pub fn is_set(holder: f64) -> bool {
    // SAFETY: `holder` is a live value of this agent.
    !matches!(
        perry_ffi::catch_throw(|| truthy(unsafe { perry_ffi::runtime_get(holder, KEY) })),
        Ok(false)
    )
}

/// Whether the `blockList` that `holder` has now refuses `address`, an IP in
/// text. A check that throws refuses it too, and its error is uncaught.
pub fn refuses(holder: f64, address: &str) -> bool {
    let scope = TransientRootScope::enter();
    let holder = scope.root_nanbox(holder);
    // SAFETY: a rooted live value.
    ask(address, || unsafe {
        perry_ffi::runtime_get(holder.get(), KEY)
    })
}

/// [`refuses`] for a list that is at hand.
pub fn refused_by(list: f64, address: &str) -> bool {
    let scope = TransientRootScope::enter();
    let list = scope.root_nanbox(list);
    ask(address, || list.get())
}

fn ask(address: &str, list: impl Fn() -> f64) -> bool {
    let scope = TransientRootScope::enter();
    let family = if address.contains(':') {
        "ipv6"
    } else {
        "ipv4"
    };
    let address = scope.root_nanbox(events::string(address));
    let family = scope.root_nanbox(events::string(family));
    let refused = perry_ffi::catch_throw(|| {
        // SAFETY: every value is rooted outside of what the throw skips.
        unsafe {
            let list = list();
            truthy(list)
                && truthy(perry_ffi::runtime_call(
                    list,
                    b"check",
                    &[address.get(), family.get()],
                ))
        }
    });
    refused.unwrap_or_else(|error| {
        events::uncaught(error);
        true
    })
}

/// What a refused address fails with.
pub fn error(address: &str) -> f64 {
    crate::payload_socket::error("ERR_IP_BLOCKED", &error_message(address))
}

pub fn error_message(address: &str) -> String {
    format!("IP({address}) is blocked by net.BlockList")
}

/// A `net.Socket` of the program's `options`.
pub(crate) fn new_socket(options: f64, receiver: Option<f64>) -> f64 {
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let receiver = receiver.map(|it| scope.root_nanbox(it));
    let list = option(options.get()).map(|list| scope.root_nanbox(list));
    let owner = scope.root_nanbox(crate::payload_socket::initialize_socket(
        crate::payload_io::ROUTE,
        options.get(),
        u64::MAX,
        receiver.map(|it| it.get()),
    ));
    install(owner.get(), list.map(|list| list.get()));
    owner.get()
}
