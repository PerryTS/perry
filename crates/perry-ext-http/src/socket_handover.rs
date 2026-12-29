//! A socket that HTTP has let go and the program has not got yet. Node hands it
//! over in the turn of its last read, so nothing can fail in between. Here a
//! listener runs later, from the queue: until then an error of the socket finds
//! no listener of the program and only destroys the socket.

use perry_ext_net::native_transport as net;
use perry_ffi::{JsValue, TransientRootScope};

const LISTENER: &str = "httpHandoverListener";

unsafe extern "C" fn swallow(
    _: *const perry_ffi::RawClosureHeader,
    _: perry_ffi::JsThis,
    _: f64,
) -> f64 {
    f64::from_bits(JsValue::UNDEFINED.bits())
}

/// Keep the socket's errors until [`release`]: an error still destroys it.
pub(crate) fn hold(socket: f64) {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let listener = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(swallow, 1; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    ) as i64);
    let listener = || f64::from_bits(JsValue::from_object_ptr(listener.get() as *mut u8).bits());
    net::own_set(net::state(socket.get()), LISTENER, listener());
    net::once(socket.get(), "error", listener());
}

/// The program's listeners have run: from here an error is the program's.
pub(crate) fn release(socket: f64) {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let state = scope.root_nanbox(net::state(socket.get()));
    let listener = scope.root_nanbox(net::record_get(state.get(), LISTENER));
    if !JsValue::from_bits(listener.get().to_bits()).is_pointer() {
        return;
    }
    let none = f64::from_bits(JsValue::UNDEFINED.bits());
    net::own_set(state.get(), LISTENER, none);
    net::remove_listener(socket.get(), "error", listener.get());
}
