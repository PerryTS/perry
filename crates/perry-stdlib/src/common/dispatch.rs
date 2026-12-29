//! Handle-based method dispatch for perry-stdlib
//!
//! When native modules (Fastify, ioredis, etc.) use handle-based objects,
//! and those handles are passed to functions as generic parameters,
//! the codegen can't statically determine the type. This module provides
//! runtime dispatch by checking the handle type in the registry.

/// Return from the hub with the arm's value when the slot is filled and the
/// arm claims the call.
macro_rules! try_arm {
    ($hook:expr_2021, $($arg:expr_2021),+ $(,)?) => {
        if let Some(arm) = $hook.get() {
            if let Some(value) = arm($($arg),+) {
                return value;
            }
        }
    };
}

mod fastify_net;
mod init;
mod method_dispatch;
mod property_dispatch;
mod sqlite;

// Re-export the no_mangle FFI entry points and helper dispatchers that the
// rest of the crate (and the linker) reach by their original paths. The
// `#[unsafe(no_mangle)]` symbols are already exported objects; the explicit
// re-exports keep `crate::common::dispatch::<name>` resolving for in-crate
// callers and keep the sub-module dispatchers visible to each other.
pub use init::{
    js_handle_own_property_names_dispatch, js_handle_property_set_dispatch,
    js_handle_prototype_dispatch, js_stdlib_init_dispatch,
};
pub use method_dispatch::{js_handle_method_dispatch, js_handle_method_missing};
pub use property_dispatch::js_handle_property_dispatch;

#[cfg(feature = "database-sqlite")]
pub(crate) use sqlite::{dispatch_sqlite_db, dispatch_sqlite_stmt};

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) use fastify_net::dispatch_external_net_socket;

pub(crate) fn install_readline(
    method: super::feature_hooks::MethodArm,
    property: super::feature_hooks::PropertyArm,
    prototype: super::feature_hooks::HandleArm,
) {
    method_dispatch::install_readline(method);
    property_dispatch::install_readline(property);
    init::install_readline(prototype);
}

// ---- per-feature installs (see `super::feature_hooks`) ----
//
// Each fills its feature's slots in every hub of this module and performs the
// feature's runtime registrations.

#[cfg(feature = "bundled-streams")]
pub(crate) fn install_streams() {
    method_dispatch::install_streams();
    property_dispatch::install_streams();
    unsafe { init::install_streams_registrations() };
}

#[cfg(feature = "streams-compression")]
pub(crate) fn install_stream_compression() {
    unsafe { init::install_stream_compression_registrations() };
}

#[cfg(feature = "bundled-events")]
pub(crate) fn install_events() {
    unsafe { init::install_events_registrations() };
}

#[cfg(feature = "database-sqlite")]
pub(crate) fn install_sqlite() {
    method_dispatch::install_sqlite();
    property_dispatch::install_sqlite();
    unsafe { init::install_sqlite_registrations() };
}

#[cfg(feature = "crypto")]
pub(crate) fn install_crypto() {
    method_dispatch::install_crypto();
    property_dispatch::install_crypto();
    unsafe { init::install_crypto_registrations() };
}

#[cfg(all(
    feature = "tls-runtime",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) fn install_tls() {
    method_dispatch::install_tls();
    property_dispatch::install_tls();
    unsafe { init::install_tls_registrations() };
}

#[cfg(feature = "compression-gzip")]
pub(crate) fn install_zlib() {
    unsafe { init::install_zlib_registrations() };
}

#[cfg(feature = "external-zlib-pump")]
pub(crate) fn install_external_zlib() {
    unsafe { init::install_external_zlib_registrations() };
}

#[cfg(feature = "external-http-client-pump")]
pub(crate) fn install_external_http_client() {
    method_dispatch::install_external_http_client();
    property_dispatch::install_external_http_client();
    unsafe { init::install_http_client_registrations() };
}

#[cfg(feature = "external-http-server-pump")]
pub(crate) fn install_external_http_server() {
    method_dispatch::install_external_http_server();
    property_dispatch::install_external_http_server();
    unsafe { init::install_http_server_registrations() };
}

#[cfg(all(
    feature = "external-net-pump",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) fn install_external_net() {
    method_dispatch::install_external_net();
    property_dispatch::install_external_net();
    unsafe { init::install_external_net_registrations() };
}

#[cfg(feature = "web-fetch")]
pub(crate) fn install_fetch() {
    method_dispatch::install_fetch();
    property_dispatch::install_fetch();
    unsafe { init::install_fetch_registrations() };
}

pub(crate) const TAG_UNDEFINED_F64: f64 = f64::from_bits(0x7FFC_0000_0000_0001);
#[cfg(feature = "external-http-client-pump")]
pub(crate) fn nanbox_handle_value(handle: i64) -> f64 {
    perry_runtime::value::js_nanbox_pointer(handle as i64)
}
