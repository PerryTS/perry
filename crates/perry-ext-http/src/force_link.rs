//! Linker-retention anchors for perry-ext-http server module's `#[unsafe(no_mangle)]` FFI
//! symbols. Split out of lib.rs (#4975) to stay under the 2000-line CI cap;
//! see the `FORCE_LINK_HTTP_SERVER` table below for the mechanism.

// #1652: force the linker to retain perry-ext-http server module's `#[unsafe(no_mangle)]`
// FFI symbols. The server functions are referenced only by codegen-generated callsites
// in the *user* program — never by this crate's Rust. Under LTO / staticlib
// emission they can therefore be dead-stripped, and the final link then
// fails with `Undefined symbols: _js_node_http_create_server` for any
// program that does `import { createServer } from 'node:http'`. Anchoring
// their addresses in a `#[used(compiler)]` table makes the retention explicit.
// `compiler`, not a bare `#[used]`: that one is also a root of the final link
// (SHF_GNU_RETAIN / N_NO_DEAD_STRIP), and this crate is in the stdlib archive,
// so every program that links the stdlib would keep the HTTP server.
//
// `cfg(not(test))`: the anchor must NOT fire in `cargo test -p perry-ext-http`.
// Forcing the server functions into the unit-test binary drags in their
// transitive `perry_ffi_spawn_blocking*` references, which only the host
// (perry-stdlib) provides at the final perry-compile link — the test binary
// has no host, so it fails with `undefined symbol: perry_ffi_spawn_blocking`.
// The staticlib (the real perry-compile artifact) is built without `test`,
// so retention there is unaffected. Nothing cargo-depends on this crate, so
// gating on `test` is sufficient.
/// Anchor table referencing every server FFI entry point so the compiler keeps
/// them in the archive. See above (#1652).
/// Gated on `not(test)` so the unit-test binary doesn't drag
/// in the server's host-provided `perry_ffi_*` symbols.
#[cfg(not(test))]
#[used(compiler)]
static FORCE_LINK_HTTP_SERVER: &[unsafe extern "C" fn()] = {
    use crate::server::http2_server::dispatch::*;
    use crate::server::http2_settings::*;
    use crate::server::response::turnloop_shape::*;
    use crate::server::response_cork::*;
    use crate::server::response_end::*;
    use crate::server::*;
    &[
        anchor(js_node_http_create_server as *const ()),
        anchor(js_node_http_create_server_with_options as *const ()),
        anchor(js_node_http_server_listen as *const ()),
        anchor(js_node_http_server_listening as *const ()),
        anchor(js_node_http_server_close as *const ()),
        anchor(js_node_http_server_on as *const ()),
        anchor(js_node_http_server_address_json as *const ()),
        anchor(js_node_http_server_process_pending as *const ()),
        anchor(js_node_http_server_has_active as *const ()),
        anchor(js_node_http_server_close_all_connections as *const ()),
        anchor(js_node_http_server_close_idle_connections as *const ()),
        anchor(js_node_http_server_headers_timeout as *const ()),
        anchor(js_node_http_server_set_headers_timeout as *const ()),
        anchor(js_node_http_server_keep_alive_timeout as *const ()),
        anchor(js_node_http_server_set_keep_alive_timeout as *const ()),
        anchor(js_node_http_server_keep_alive_timeout_buffer as *const ()),
        anchor(js_node_http_server_set_keep_alive_timeout_buffer as *const ()),
        anchor(js_node_http_server_request_timeout as *const ()),
        anchor(js_node_http_server_set_request_timeout as *const ()),
        anchor(js_node_http_server_idle_timeout as *const ()),
        anchor(js_node_http_server_set_idle_timeout as *const ()),
        anchor(js_node_http_server_max_headers_count as *const ()),
        anchor(js_node_http_server_set_max_headers_count as *const ()),
        anchor(js_node_http_server_max_requests_per_socket as *const ()),
        anchor(js_node_http_server_set_max_requests_per_socket as *const ()),
        anchor(js_node_http_server_set_timeout_method as *const ()),
        anchor(js_node_http_server_ref as *const ()),
        anchor(js_node_http_server_unref as *const ()),
        anchor(js_node_http_res_end as *const ()),
        anchor(js_node_http_res_write as *const ()),
        anchor(js_node_http_res_write_head as *const ()),
        anchor(js_node_http_res_set_header as *const ()),
        anchor(js_node_http_res_set_header_self as *const ()),
        anchor(js_node_http_res_get_header as *const ()),
        anchor(js_node_http_res_get_header_names as *const ()),
        anchor(js_node_http_res_get_headers as *const ()),
        anchor(js_node_http_res_has_header as *const ()),
        anchor(js_node_http_res_has_header_value as *const ()),
        anchor(js_node_http_res_remove_header as *const ()),
        anchor(js_node_http_res_append_header as *const ()),
        anchor(js_node_http_res_set_headers as *const ()),
        anchor(js_node_http_res_set_status as *const ()),
        anchor(js_node_http_res_get_status as *const ()),
        anchor(js_node_http_res_set_status_message as *const ()),
        anchor(js_node_http_res_get_status_message as *const ()),
        anchor(js_node_http_res_finished as *const ()),
        anchor(js_node_http_res_send_date as *const ()),
        anchor(js_node_http_res_set_send_date as *const ()),
        anchor(js_node_http_res_strict_content_length as *const ()),
        anchor(js_node_http_res_set_strict_content_length as *const ()),
        anchor(js_node_http_res_req_handle as *const ()),
        anchor(js_node_http_res_headers_sent as *const ()),
        anchor(js_node_http_res_writable_ended as *const ()),
        anchor(js_node_http_res_writable_finished as *const ()),
        anchor(js_node_http_res_flush_headers as *const ()),
        anchor(js_node_http_res_add_trailers as *const ()),
        anchor(js_node_http_res_cork as *const ()),
        anchor(js_node_http_res_uncork as *const ()),
        anchor(js_node_http_res_set_timeout as *const ()),
        anchor(js_node_http_res_write_early_hints as *const ()),
        anchor(js_node_http_res_write_continue as *const ()),
        anchor(js_node_http_res_write_processing as *const ()),
        anchor(js_node_http_res_on as *const ()),
        anchor(js_node_http_im_method as *const ()),
        anchor(js_node_http_im_url as *const ()),
        anchor(js_node_http_im_http_version as *const ()),
        anchor(js_node_http_im_headers_json as *const ()),
        anchor(js_node_http_im_raw_headers_json as *const ()),
        anchor(js_node_http_im_headers_distinct_json as *const ()),
        anchor(js_node_http_im_trailers_json as *const ()),
        anchor(js_node_http_im_raw_trailers_json as *const ()),
        anchor(js_node_http_im_trailers_distinct_json as *const ()),
        anchor(js_node_http_im_remote_address as *const ()),
        anchor(js_node_http_im_remote_port as *const ()),
        anchor(js_node_http_im_on as *const ()),
        anchor(js_node_http_im_read as *const ()),
        anchor(js_node_http_im_pause as *const ()),
        anchor(js_node_http_im_resume as *const ()),
        anchor(js_node_http_im_pause_self as *const ()),
        anchor(js_node_http_im_resume_self as *const ()),
        anchor(js_node_http_im_aborted as *const ()),
        anchor(js_node_http_im_complete as *const ()),
        anchor(js_node_http_im_destroy as *const ()),
        anchor(js_node_http_im_destroyed as *const ()),
        anchor(js_node_http_im_set_timeout as *const ()),
        anchor(js_node_https_create_server as *const ()),
        anchor(js_node_https_server_new as *const ()),
        anchor(js_node_http2_create_secure_server as *const ()),
        anchor(js_node_http2_server_listen as *const ()),
        anchor(js_node_http2_server_close as *const ()),
        anchor(js_node_http2_server_on as *const ()),
        anchor(js_node_http2_server_address_json as *const ()),
        anchor(js_node_http2_get_default_settings as *const ()),
        anchor(js_node_http2_get_packed_settings as *const ()),
        anchor(js_node_http2_get_unpacked_settings as *const ()),
    ]
};

/// The address of an entry point, whose parameters do not matter here.
#[cfg(not(test))]
const fn anchor(entry: *const ()) -> unsafe extern "C" fn() {
    // SAFETY: `entry` is the address of a function, and nobody calls the table.
    unsafe { std::mem::transmute::<*const (), unsafe extern "C" fn()>(entry) }
}
