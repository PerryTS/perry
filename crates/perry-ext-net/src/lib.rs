//! Ordinary net.Socket and net.Server owners with link-routed transports.
//! Rust payloads own resources; callbacks and protocol owners are traced JS edges.
#![deny(unsafe_op_in_unsafe_fn)]
use perry_ffi::{alloc_buffer, alloc_string, JsValue, StringHeader, TransientRootScope};
mod bun_tcp;
mod ip;
mod native_dispatch;
mod tls;
pub use tls::{js_ext_tls_connect, js_tls_connect};
mod classes;
pub use classes::*;
mod jsvalue;
pub mod native_transport;
mod payload_closed;
mod payload_events;
mod payload_io;
mod payload_lookup;
pub use payload_io::{listen_error_value, socket_error_message, socket_error_value};
mod payload_pipe;
mod payload_prototype;
mod payload_provider;
#[cfg(test)]
mod payload_regression_tests;
mod payload_server;
mod payload_socket;
#[cfg(test)]
mod payload_tests;
mod payload_tls;
mod payload_transport;
#[cfg(test)]
mod test_async_shims;
use crate::tls::TlsClientConfigData;
pub(crate) use jsvalue::{
    get_object_bool_field, get_object_number_field, get_object_string_field,
    get_object_value_field, is_nanboxed_pointer, jsvalue_to_owned_string, jsvalue_to_socket_bytes,
    string_from_header_i64, unbox_pointer,
};
mod socket_facade;
pub mod turnloop_tls;
pub use socket_facade::*;
mod payload_abi;
pub use payload_abi::*;
pub const TURNLOOP_SUBSYSTEM: u8 = 0;
/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_net_socket_connect(
    arg1_f64: f64,
    arg2_f64: f64,
    arg3_f64: f64,
) -> i64 {
    unsafe { js_net_socket_connect(arg1_f64, arg2_f64, arg3_f64) }
}

/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_socket_connect(arg1_f64: f64, arg2_f64: f64, arg3_f64: f64) -> i64 {
    let scope = TransientRootScope::enter();
    let a = scope.root_nanbox(arg1_f64);
    let b = scope.root_nanbox(arg2_f64);
    let c = scope.root_nanbox(arg3_f64);
    let owner = scope.root_nanbox(payload_socket::new_socket(payload_io::ROUTE, a.get()));
    payload_socket::connect(owner.get(), a.get(), b.get(), c.get());
    payload_transport::raw_owner(owner.get())
}

/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_socket_alloc() -> i64 {
    payload_transport::raw_owner(payload_socket::new_socket(
        payload_io::ROUTE,
        payload_transport::undefined(),
    ))
}

/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_net_socket_alloc(options: f64) -> i64 {
    payload_transport::raw_owner(payload_socket::new_socket(payload_io::ROUTE, options))
}

/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_create_server(
    _options_i64: i64,
    connection_listener_i64: i64,
) -> i64 {
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(if _options_i64 == 0 {
        payload_transport::undefined()
    } else {
        payload_transport::boxed_addr(_options_i64)
    });
    let callback = scope.root_nanbox(if connection_listener_i64 == 0 {
        payload_transport::undefined()
    } else {
        payload_transport::boxed_addr(connection_listener_i64)
    });
    payload_transport::raw_owner(payload_server::new_server(
        payload_io::ROUTE,
        options.get(),
        callback.get(),
    ))
}

/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_net_create_server(
    options_i64: i64,
    connection_listener_i64: i64,
) -> i64 {
    unsafe { js_net_create_server(options_i64, connection_listener_i64) }
}

/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_server_listen(handle: i64, port: f64, arg2: f64, arg3: f64) {
    let values = [port, arg2, arg3];
    let len = values.iter().rposition(|v| !JsValue::from_bits(v.to_bits()).is_undefined())
        .map_or(0, |index| index + 1);
    payload_server::listen(payload_transport::boxed_addr(handle), &values[..len]);
}

/// # Safety
/// `args` points to the caller's `len` live JS argument slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_net_server_listen_args(
    handle: i64,
    args: *const f64,
    len: usize,
) -> f64 {
    let args = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args, len) }
    };
    payload_server::listen(payload_transport::boxed_addr(handle), args)
}

/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_server_close(handle: i64, callback_i64: i64) {
    payload_server::close(
        payload_transport::boxed_addr(handle),
        if callback_i64 == 0 {
            payload_transport::undefined()
        } else {
            payload_transport::boxed_addr(callback_i64)
        },
    );
}

/// `server.address()` as a JSON string, for the stdlib's untyped method
/// dispatch (`handle` is the server object's address).
/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_server_address(handle: i64) -> *mut StringHeader {
    alloc_string(&payload_server::address_json(
        payload_transport::boxed_addr(handle),
    ))
    .as_raw()
}

/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_net_socket_method_connect(
    handle: i64,
    arg1: f64,
    arg2: f64,
    arg3: f64,
) {
    unsafe {
        js_net_socket_method_connect(handle, arg1, arg2, arg3);
    }
}

/// # Safety
/// Call on the owning runtime thread. Heap-address carriers must name live,
/// rooted allocations in that realm; NaN-boxed arguments must be valid JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_socket_method_connect(
    handle: i64,
    arg1: f64,
    arg2: f64,
    arg3: f64,
) {
    payload_socket::connect(payload_transport::boxed_addr(handle), arg1, arg2, arg3);
}

#[cfg(test)]
mod static_record_layout_tests {
    #[test]
    fn static_layout_binding_records_keep_all_declared_properties() {
        let _serial = crate::test_serial();
        perry_ffi::initialize_runtime_fixture();
        let roots = perry_ffi::TransientRootScope::enter();
        let record = roots.root_addr(unsafe {
            perry_ffi::runtime_layouts::alloc_runtime_record(
                perry_ffi::runtime_layouts::RECORD_F20_0::desc(),
            )
        } as i64);
        for slot in 0..4 {
            assert_eq!(
                unsafe {
                    perry_ffi::js_object_get_field(
                        record.get() as *const perry_ffi::ObjectHeader,
                        slot,
                    )
                }
                .bits(),
                perry_ffi::JsValue::UNDEFINED.bits()
            );
        }
    }
}

/// The unit tests count process-wide descriptors and share the socket-cell
/// registry, so they cannot overlap: each takes this lock first.
#[cfg(test)]
pub(crate) fn test_serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
