//! `socket.resetAndDestroy()`: close a TCP connection with RST.

use perry_ffi::turnloop_net as tl;
use perry_ffi::{JsThis, JsValue, RawClosureHeader, TransientRootScope};

use super::payload_socket as socket;
use super::payload_transport as p;

/// `resetAndDestroy()` of the captured socket, for its `'connect'`.
unsafe extern "C" fn reset_connected(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    reset_and_destroy(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    p::undefined()
}

/// Only a TCP connection can be reset.
fn refuse_handle() -> ! {
    perry_ffi::throw_with_code(
        "This handle type cannot be sent",
        "ERR_INVALID_HANDLE_TYPE",
        perry_ffi::ErrorKind::TypeError,
    )
}

pub(crate) fn reset_and_destroy(owner: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let is = |key| JsValue::from_bits(socket::get(owner.get(), key).to_bits()).to_bool();
    if is("destroyed") {
        return owner.get();
    }
    let link = socket::link(owner.get());
    // A raw socket shares its transport with the TLS socket around it, and only
    // the raw one can be reset.
    if p::socket_link(owner.get()).is_ok_and(|own| own != link) {
        refuse_handle();
    }
    let wrapped = p::record_get(socket::state(owner.get()), "tlsWrapper");
    let wrapped = !JsValue::from_bits(wrapped.to_bits()).is_undefined();
    if is("connecting") {
        // SAFETY: the retained link belongs to this agent; the field access
        // ends before allocation or JS.
        let tcp = unsafe {
            p::socket_ptr(link).is_ok_and(|payload| {
                let fields = &(*payload).ext;
                !fields.pipe && (wrapped || (fields.tls.is_none() && fields.direct_tls.is_none()))
            })
        };
        // The socket of an https request gets its TLS layer once it is connected.
        if !tcp || is("encrypted") {
            refuse_handle();
        }
        let info =
            perry_ffi::js_function_info!(reset_connected, 0; with_flags(perry_ffi::FN_BUILTIN));
        let closure = scope.root_addr(perry_ffi::alloc_closure(info, 1) as i64);
        // SAFETY: the closure was allocated with one capture slot and is rooted.
        unsafe {
            perry_ffi::set_closure_capture_f64(
                closure.get() as *mut RawClosureHeader,
                0,
                owner.get(),
            );
        }
        let callback = f64::from_bits(JsValue::from_object_ptr(closure.get() as *mut u8).bits());
        socket::once(owner.get(), "connect", callback);
        return owner.get();
    }
    // SAFETY: the retained link belongs to this agent; projection checks
    // family/open lifecycle, and core access ends before allocation or JS.
    let (open, tcp) = unsafe {
        p::socket_core(link).ok().map_or((false, false), |core| {
            let core = &mut *core;
            (
                tl::link_handle_parts(core, link).is_some(),
                tl::link_local_address(core, link).is_some(),
            )
        })
    };
    if !open {
        let closed = socket::error("ERR_SOCKET_CLOSED", "Socket is closed");
        return socket::destroy(owner.get(), closed);
    }
    if !tcp || (!wrapped && super::payload_tls::installed(link)) {
        refuse_handle();
    }
    // SAFETY: as above. A platform that refuses the option closes normally.
    unsafe {
        if let Ok(core) = p::socket_core(link) {
            tl::link_reset_on_close(&mut *core, link);
        }
    }
    socket::destroy(owner.get(), p::undefined())
}
