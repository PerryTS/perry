//! A host that runs one document after another on the same heap restores the
//! page image between them (its writable data, the module records and class
//! entries of the image's ranges). `perry_image_restart_v1` is the runtime's
//! half of that restore: everything an image's run left in per-thread runtime
//! state ends with the run, so nothing of the ended document's realm stays
//! reachable through the runtime and the next document starts as the first
//! did.
//!
//! The host calls it once per restore, on the thread that runs the documents,
//! after the image's ranges are restored and BEFORE its collection, so that
//! collection frees what the restart unhooked; the end of that collection's
//! post-trace returns the freed pages to the OS once.

/// Embedder FFI: end the image's run on this thread.
/// - singleton closures (as `perry_closure_forget_singletons_v1`);
/// - values the run's native-module reads, module top-level `this` and
///   `perf_hooks` minted or stored (they belong to the ended realm);
/// - the host realm itself (`perry_host_realm_end_v1`): every cell
///   publication bound to it resolves again;
/// - the next host post-trace returns the allocator's free pages once
///   (ordinary collections keep the purge delay).
#[unsafe(no_mangle)]
pub extern "C" fn perry_image_restart_v1() {
    crate::closure::perry_closure_forget_singletons_v1();
    crate::object::native_module::forget_image_run_values();
    crate::object::global_this::forget_module_top_this();
    crate::perf_hooks::forget_image_run_entries();
    #[cfg(feature = "native-host-objects")]
    crate::object::builtin_proto_host::perry_host_realm_end_v1();
    crate::gc::owe_purge_after_restart();
}
