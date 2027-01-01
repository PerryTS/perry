//! What the runtime entries of the native-library ABI reach.
//!
//! A library that declares `perry.nativeLibrary.programAccess: "handed"`
//! may import the `Handed` entries only; the link stage checks the entries
//! its archive reaches against this list. The list covers every entry that
//! `perry-ffi` declares (`tests/runtime_reach.rs` compares the two), so a
//! new declaration cannot go unclassified.

/// The value a `Handed` entry makes, by the intrinsic prototype the runtime
/// gives it. What a program put on that prototype is found through the
/// value, so the facts read these prototypes for a native-born value
/// (`handed_prototypes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Makes {
    /// No object: a primitive, a native span, a registration, a call of an
    /// operand.
    Nothing,
    /// An ordinary object of class 0: %Object.prototype%.
    Object,
    /// An Array.
    Array,
    /// An Error, a TypeError or a RangeError (the `kind` operand).
    Error,
    /// A Promise.
    Promise,
    /// A Buffer, a Uint8Array, an ArrayBuffer or a DataView (the `brand`
    /// operand).
    Bytes,
}

impl Makes {
    /// The constructors whose `prototype` a value of this kind may have.
    pub const fn constructors(self) -> &'static [&'static str] {
        match self {
            Makes::Nothing => &[],
            Makes::Object => &["Object"],
            Makes::Array => &["Array"],
            Makes::Error => &["Error", "TypeError", "RangeError"],
            Makes::Promise => &["Promise"],
            Makes::Bytes => &["Buffer", "Uint8Array", "ArrayBuffer", "DataView"],
        }
    }
}

/// What one runtime entry can reach of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeReach {
    /// It works on its operands and on what it allocates: it makes a value
    /// from native data, fills a slot of an object by index, settles a
    /// promise the library made, calls a closure it is given, registers a
    /// native hook, or reads native state. It runs no property lookup and
    /// reads no global, whatever its operands are. The value it makes has
    /// an intrinsic prototype (`Makes`), never a program object's.
    Handed(Makes),
    /// It runs [[Get]], [[Set]] or [[Call]] by key (on some operand: a
    /// Proxy, an instance of a subclass), reads realm or global state,
    /// installs behavior on objects the program reaches, makes a value
    /// whose prototype an operand selects among the program's classes, or
    /// has not been shown to do none of these.
    Program,
}
use Makes::{Array, Bytes, Error, Nothing, Object, Promise};
use RuntimeReach::{Handed, Program};

/// Every runtime entry `perry-ffi` declares, sorted by name.
pub const RUNTIME_ENTRIES: &[(&str, RuntimeReach)] = &[
    ("js_array_alloc", Handed(Array)),
    ("js_array_get", Program),
    ("js_array_length", Program),
    // On a Proxy or an instance of an Array subclass it runs the traps
    // or the `push` it finds.
    ("js_array_push", Program),
    ("js_array_remove_value", Program),
    ("js_array_set", Program),
    ("js_bigint_from_string", Program),
    ("js_buffer_to_string", Program),
    ("js_clear_exception", Program),
    ("js_closure_alloc", Program),
    ("js_closure_call0", Handed(Nothing)),
    ("js_closure_call1", Handed(Nothing)),
    ("js_closure_call2", Handed(Nothing)),
    ("js_closure_call3", Handed(Nothing)),
    ("js_closure_call4", Handed(Nothing)),
    ("js_closure_call_array", Handed(Nothing)),
    ("js_closure_get_capture_f64", Program),
    ("js_closure_set_capture_f64", Program),
    ("js_error_value_with_code", Handed(Error)),
    ("js_ffi_arg_ptr", Program),
    ("js_ffi_root_get_heap_addr", Program),
    ("js_ffi_root_get_nanbox", Program),
    ("js_ffi_root_push_heap_addr", Program),
    ("js_ffi_root_push_nanbox", Program),
    ("js_ffi_root_scope_enter", Program),
    ("js_ffi_root_scope_exit", Program),
    ("js_fs_fd_source", Program),
    ("js_fs_filehandle_fd", Program),
    ("js_fs_open_on_pool", Program),
    ("js_get_exception", Program),
    ("js_json_stringify", Program),
    ("js_nanbox_bigint", Program),
    ("js_native_call_value", Program),
    ("js_node_system_error_value", Program),
    ("js_notify_main_thread", Program),
    // The class id operand selects the prototype: any program class.
    ("js_object_alloc", Program),
    ("js_object_alloc_null_proto_ordinary", Program),
    ("js_object_alloc_with_shape", Handed(Object)),
    ("js_object_get_field", Program),
    ("js_object_get_field_by_name", Program),
    ("js_object_live_slot_count", Program),
    ("js_object_record_get_by_bytes", Program),
    ("js_object_record_set_by_bytes", Program),
    ("js_object_set_field", Handed(Nothing)),
    ("js_object_set_keys", Program),
    ("js_perry_agent_current", Program),
    ("js_perry_agent_post", Program),
    ("js_perry_agent_post_available", Program),
    ("js_perry_agent_post_dispatched", Program),
    ("js_perry_agent_register_retire_hook", Program),
    ("js_perry_bytes_abi_layout", Handed(Nothing)),
    ("js_perry_bytes_adopt", Program),
    ("js_perry_bytes_borrow", Handed(Nothing)),
    ("js_perry_bytes_copy", Handed(Bytes)),
    ("js_perry_bytes_new", Program),
    ("js_perry_bytes_pin", Program),
    ("js_perry_bytes_scope_enter", Program),
    ("js_perry_bytes_scope_leave", Program),
    ("js_perry_bytes_unpin", Program),
    ("js_perry_net_abi_layout", Program),
    ("js_perry_net_accept_start", Program),
    ("js_perry_net_accepted_local_address", Program),
    ("js_perry_net_accepted_peer_address", Program),
    ("js_perry_net_adopt_stream", Program),
    ("js_perry_net_available", Program),
    ("js_perry_net_close", Program),
    ("js_perry_net_cluster_listener_drop", Program),
    ("js_perry_net_cluster_listener_release", Program),
    ("js_perry_net_core_drop", Program),
    ("js_perry_net_core_init", Program),
    ("js_perry_net_errno_for_code", Program),
    ("js_perry_net_error_from_os", Program),
    ("js_perry_net_is_live", Program),
    ("js_perry_net_issue_submitted", Program),
    ("js_perry_net_link_accept_start", Program),
    ("js_perry_net_link_adopt_descriptor", Program),
    ("js_perry_net_link_adopt_stream", Program),
    ("js_perry_net_link_close", Program),
    ("js_perry_net_link_cluster_listen", Program),
    ("js_perry_net_link_deadline_arm", Program),
    ("js_perry_net_link_deadline_cancel", Program),
    ("js_perry_net_link_deadline_park", Program),
    ("js_perry_net_link_discard_unread", Program),
    ("js_perry_net_link_dispatch_plaintext", Program),
    ("js_perry_net_link_handle_matches", Program),
    ("js_perry_net_link_handle_parts", Program),
    ("js_perry_net_link_has_pending_read", Program),
    ("js_perry_net_link_install_accepted", Program),
    ("js_perry_net_link_listen_descriptor", Program),
    ("js_perry_net_link_local_address", Program),
    ("js_perry_net_link_peer_address", Program),
    ("js_perry_net_link_pipe_connect", Program),
    ("js_perry_net_link_pipe_listen", Program),
    ("js_perry_net_link_queued_bytes", Program),
    ("js_perry_net_link_read_start", Program),
    ("js_perry_net_link_read_stop", Program),
    ("js_perry_net_link_reset_on_close", Program),
    ("js_perry_net_link_retained_bytes", Program),
    ("js_perry_net_link_set_ref", Program),
    ("js_perry_net_link_set_route", Program),
    ("js_perry_net_link_shutdown", Program),
    ("js_perry_net_link_snapshot_handle", Program),
    ("js_perry_net_link_tcp_connect", Program),
    ("js_perry_net_link_tcp_connect_addrs", Program),
    ("js_perry_net_link_tcp_connect_pending", Program),
    ("js_perry_net_link_tcp_listen", Program),
    ("js_perry_net_link_write", Program),
    ("js_perry_net_live_handles", Program),
    ("js_perry_net_local_address", Program),
    ("js_perry_net_peer_address", Program),
    ("js_perry_net_pipe_connect", Program),
    ("js_perry_net_pipe_listen", Program),
    ("js_perry_net_queued_bytes", Program),
    ("js_perry_net_read_start", Program),
    ("js_perry_net_refuse_attempt", Program),
    ("js_perry_net_register_link_sink", Program),
    ("js_perry_net_register_sink", Program),
    ("js_perry_net_set_ref", Program),
    ("js_perry_net_shutdown", Program),
    ("js_perry_net_sink_installed", Program),
    ("js_perry_net_tcp_connect", Program),
    ("js_perry_net_tcp_listen", Program),
    ("js_perry_net_timer_arm", Program),
    ("js_perry_net_timer_cancel", Program),
    ("js_perry_net_timer_park", Program),
    ("js_perry_net_transfer", Program),
    ("js_perry_net_write", Program),
    ("js_perry_payload_abi_layout", Handed(Nothing)),
    ("js_perry_payload_alloc", Program),
    ("js_perry_payload_attach", Program),
    ("js_perry_payload_attach_http_transport", Program),
    ("js_perry_payload_buffer_abi", Program),
    ("js_perry_payload_buffer_alloc", Program),
    ("js_perry_payload_buffer_grow", Program),
    ("js_perry_payload_buffer_hook_alloc", Program),
    ("js_perry_payload_buffer_hook_free", Program),
    ("js_perry_payload_buffer_live_bytes", Program),
    ("js_perry_payload_buffer_release", Program),
    ("js_perry_payload_buffer_shrink", Program),
    ("js_perry_payload_close", Program),
    ("js_perry_payload_close_attached", Program),
    ("js_perry_payload_external_bytes", Program),
    ("js_perry_payload_get", Program),
    ("js_perry_payload_get_attached", Program),
    ("js_perry_payload_has_attached", Program),
    ("js_perry_payload_js_state", Program),
    ("js_perry_payload_lifecycle", Program),
    ("js_perry_payload_link_born_state", Program),
    ("js_perry_payload_link_close", Program),
    ("js_perry_payload_link_event_owner", Program),
    ("js_perry_payload_link_external_bytes", Program),
    ("js_perry_payload_link_js_state", Program),
    ("js_perry_payload_link_lifecycle", Program),
    ("js_perry_payload_link_ptr", Program),
    ("js_perry_payload_link_ref", Program),
    ("js_perry_payload_link_reopen", Program),
    ("js_perry_payload_link_unref", Program),
    ("js_perry_payload_own", Program),
    ("js_perry_payload_owner_link", Program),
    ("js_perry_payload_project", Program),
    ("js_perry_payload_proto_data", Program),
    ("js_perry_payload_proto_getter", Program),
    ("js_perry_payload_proto_inherit", Program),
    ("js_perry_payload_proto_method", Program),
    ("js_perry_payload_prototype", Program),
    ("js_perry_payload_receiver_link", Program),
    ("js_perry_payload_reopen", Program),
    ("js_perry_stream_abi_layout", Program),
    ("js_perry_stream_flush", Program),
    ("js_perry_stream_init_transform", Program),
    ("js_perry_stream_init_writable", Program),
    ("js_perry_stream_prototype_step", Program),
    ("js_perry_stream_queue_immediate", Program),
    ("js_process_emit_warning", Program),
    ("js_register_agent_aux_pump", Program),
    ("js_register_aux_has_active", Program),
    ("js_register_aux_pump", Program),
    ("js_register_aux_tick_begin", Handed(Nothing)),
    ("js_register_ffi_handle_exists_probe", Handed(Nothing)),
    ("js_run_stdlib_pump", Program),
    ("js_runtime_state_key_call", Program),
    ("js_runtime_state_key_get", Program),
    ("js_runtime_state_key_get_for", Program),
    ("js_runtime_state_key_set", Program),
    ("js_state", Program),
    ("js_string_from_bytes", Handed(Nothing)),
    ("js_throw_error_with_code", Handed(Error)),
    ("js_throw_program_value", Program),
    ("js_tls_default_ca_version", Program),
    ("js_tls_with_default_ca", Program),
    ("js_trap_call", Program),
    ("perry_ffi_gc_cycle_starts", Handed(Nothing)),
    ("perry_ffi_gc_free_handle_ids", Program),
    ("perry_ffi_gc_handle_birth_point", Program),
    ("perry_ffi_gc_handle_born", Handed(Nothing)),
    ("perry_ffi_gc_handle_handed_out", Handed(Nothing)),
    ("perry_ffi_gc_judged_edges_of", Handed(Nothing)),
    ("js_value_is_closure", Handed(Nothing)),
    ("perry_ffi_gc_register_mutable_root_scanner_named", Program),
    (
        "perry_ffi_gc_register_pool_handle_liveness",
        Handed(Nothing),
    ),
    ("perry_ffi_gc_register_pool_handle_trace", Handed(Nothing)),
    ("perry_ffi_gc_register_root_scanner", Program),
    ("perry_ffi_gc_request_handle_collection", Handed(Nothing)),
    ("perry_ffi_gc_root_visitor_is_full_mark", Program),
    ("perry_ffi_gc_thread_is_mutator", Handed(Nothing)),
    ("perry_ffi_native_async_attach_handle", Program),
    ("perry_ffi_native_async_cancel", Program),
    ("perry_ffi_native_async_new", Program),
    ("perry_ffi_native_async_promise", Program),
    ("perry_ffi_native_async_reject_bits", Program),
    ("perry_ffi_native_async_reject_string", Program),
    ("perry_ffi_native_async_resolve_bits", Program),
    ("perry_ffi_pool_cancel", Program),
    ("perry_ffi_pool_submit", Program),
    ("perry_ffi_pool_turn", Program),
    ("perry_ffi_promise_new", Handed(Promise)),
    ("perry_ffi_promise_reject_bits", Handed(Nothing)),
    ("perry_ffi_promise_reject_deferred", Handed(Nothing)),
    ("perry_ffi_promise_resolve_bits", Handed(Nothing)),
    ("perry_ffi_promise_resolve_deferred", Handed(Nothing)),
    ("perry_ffi_run_pending", Program),
    ("perry_ffi_spawn_blocking", Handed(Nothing)),
    ("perry_runtime_image_result", Program),
    ("perry_stub_warn_ffi", Program),
];

/// The reach of the runtime entry `symbol`; `None` for a symbol that is no
/// entry of the native-library ABI.
pub fn runtime_reach(symbol: &str) -> Option<RuntimeReach> {
    RUNTIME_ENTRIES
        .binary_search_by(|(name, _)| name.cmp(&symbol))
        .ok()
        .map(|i| RUNTIME_ENTRIES[i].1)
}

/// The constructors whose `prototype` a value made by some `Handed` entry
/// may have, in the order of `RUNTIME_ENTRIES`, each once.
pub fn handed_prototypes() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for (_, reach) in RUNTIME_ENTRIES {
        if let Handed(makes) = reach {
            for c in makes.constructors() {
                if !out.contains(c) {
                    out.push(c);
                }
            }
        }
    }
    out
}

/// Whether `symbol` is in the namespace of the runtime's exported entries.
pub fn is_runtime_entry(symbol: &str) -> bool {
    symbol.starts_with("js_") || symbol.starts_with("perry_")
}
