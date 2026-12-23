//! `socket.resetAndDestroy()`: close a TCP connection with RST.

use perry_ffi::turnloop_net as tl;
use perry_ffi::{JsThis, JsValue, RawClosureHeader, TransientRootScope};

use super::payload_socket as socket;
use super::payload_transport as p;

/// More than the kernel takes at once: Node lets such a write finish first.
const FLUSH_FIRST: usize = 64 * 1024;

/// `resetAndDestroy()` of the captured socket, for its `'connect'`.
unsafe extern "C" fn reset_connected(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    reset_and_destroy(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    p::undefined()
}

/// `destroy()` of the captured socket, for the end of its writes.
unsafe extern "C" fn destroy_flushed(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let owner = unsafe { perry_ffi::closure_capture_f64(closure, 0) };
    socket::destroy(owner, p::undefined());
    p::undefined()
}

pub(crate) fn reset_and_destroy(owner: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let on_owner = |info| {
        let closure = scope.root_addr(perry_ffi::alloc_closure(info, 1) as i64);
        // SAFETY: the closure was allocated with one capture slot and is rooted.
        unsafe {
            perry_ffi::set_closure_capture_f64(
                closure.get() as *mut RawClosureHeader,
                0,
                owner.get(),
            );
        }
        f64::from_bits(JsValue::from_object_ptr(closure.get() as *mut u8).bits())
    };
    let is = |key| JsValue::from_bits(socket::get(owner.get(), key).to_bits()).to_bool();
    if is("destroyed") {
        return owner.get();
    }
    if is("connecting") {
        let callback = on_owner(
            perry_ffi::js_function_info!(reset_connected, 0; with_flags(perry_ffi::FN_BUILTIN)),
        );
        socket::once(owner.get(), "connect", callback);
        return owner.get();
    }
    let link = socket::link(owner.get());
    // SAFETY: the retained link belongs to this agent; projection checks
    // family/open lifecycle, and core access ends before allocation or JS.
    let (open, tcp, queued) = unsafe {
        p::socket_core(link).ok().map_or((false, false, 0), |core| {
            let core = &mut *core;
            (
                tl::link_handle_parts(core, link).is_some(),
                tl::link_local_address(core, link).is_some(),
                tl::link_queued_bytes(core, link),
            )
        })
    };
    if !open {
        let closed = socket::error("ERR_SOCKET_CLOSED", "Socket is closed");
        return socket::destroy(owner.get(), closed);
    }
    if !tcp || super::payload_tls::installed(link) {
        perry_ffi::throw_with_code(
            "This handle type cannot be sent",
            "ERR_INVALID_HANDLE_TYPE",
            perry_ffi::ErrorKind::TypeError,
        );
    }
    // SAFETY: as above. A platform that refuses the option closes normally.
    unsafe {
        if let Ok(core) = p::socket_core(link) {
            tl::link_reset_on_close(&mut *core, link);
        }
    }
    if queued < FLUSH_FIRST {
        return socket::destroy(owner.get(), p::undefined());
    }
    let callback = on_owner(
        perry_ffi::js_function_info!(destroy_flushed, 0; with_flags(perry_ffi::FN_BUILTIN)),
    );
    socket::end(owner.get(), p::undefined(), p::undefined(), callback)
}
