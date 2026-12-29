//! Runtime Library for Perry
//!
//! Provides the runtime support needed by compiled TypeScript programs:
//! - JSValue representation (NaN-boxing)
//! - Object representation and allocation
//! - Array representation and operations
//! - Garbage collection integration
//! - Built-in object implementations
//! - Console and other global functions

#![recursion_limit = "256"]
// Anchors are `#[used(compiler)]`: retained by rustc, not ld64 dead-strip roots.
#![feature(used_with_arg)]
// Native file reads initialize only the bytes written into final string storage.
#![feature(read_buf, core_io_borrowed_buf)]
#![feature(linkage)]
#![feature(stmt_expr_attributes)]
// `agent_ptrs::PERRY_AGENT_PTRS`: a thread-local generated code names directly.
#![feature(thread_local)]
// `js_closure_call{N}` jumps to a plain body with `become` (a guaranteed tail
// call): the entry leaves no frame and touches no argument register.
#![feature(explicit_tail_calls)]
// Frame marks (`exception::marks`) read a frame's CFA through the LLVM
// intrinsics `llvm.addressofreturnaddress` / `llvm.sponentry`; there is no
// stable spelling, and inline asm cannot name the CFA on every target.
#![feature(link_llvm_intrinsics)]
#![feature(cfg_sanitize)]
// `sanitize(address = "off")` is only spelled in an AddressSanitizer build.
#![cfg_attr(sanitize = "address", feature(sanitize))]
#![allow(internal_features)]
#![allow(incomplete_features)]
// WASI (#11377): `std::os::wasi::fs::symlink_path` for `fs.symlink`.
#![cfg_attr(target_os = "wasi", feature(wasi_ext))]
#![cfg_attr(all(target_os = "wasi", target_env = "p2"), feature(wasip2))]
include!(concat!(env!("OUT_DIR"), "/realm-metadata.rs"));
/// Issue #62: route every Rust heap allocation through mimalloc instead of
/// the system `malloc`. `gc_malloc`, arena block allocation, Vec/HashMap
/// growth inside the runtime, and the compiled-program side of the FFI all
/// use `std::alloc::{alloc, realloc, dealloc}`, which dispatch through the
/// global allocator — so flipping it here affects the entire hot path
/// (strings, closures, bigints, promises, object/array backing stores)
/// without touching any call sites. Per-thread segregated free lists cut
/// allocation dispatch from ~25-40ns (macOS `malloc`) to ~5-10ns, which is
/// meaningful because `gc_malloc` is called ~1M+ times/sec in allocation-
/// heavy workloads (string concat loops, JSON roundtrip, gc_pressure).
// arm64_32: mimalloc on a 32-bit-pointer (ILP32) tier-3 target is unproven and
// a corruption suspect; use the system allocator (libsystem_malloc, solid on
// watchOS) on 32-bit. Keep mimalloc's speed on 64-bit.
// `alloc-mimalloc` (default-on) can be dropped by a size-optimized rebuild
// (`PERRY_SIZE_OPT`), trading the faster allocator for ~140 KB of binary.
#[cfg(all(
    target_pointer_width = "64",
    feature = "alloc-mimalloc",
    not(feature = "alloc-census"),
    not(feature = "pheap-audit"),
    // AddressSanitizer only sees blocks of the system allocator.
    not(sanitize = "address")
))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
// `pheap-audit` builds list every block (`pheap::audit`).
#[cfg(feature = "pheap-audit")]
#[global_allocator]
static GLOBAL: pheap::audit::AuditAlloc<mimalloc::MiMalloc> =
    pheap::audit::AuditAlloc(mimalloc::MiMalloc);
#[cfg(all(
    not(all(target_pointer_width = "64", feature = "alloc-mimalloc")),
    not(wasm_discard),
    not(feature = "alloc-census")
))]
#[global_allocator]
static GLOBAL: std::alloc::System = std::alloc::System;
// wasip1 with `wasm-discard`: the system allocator plus a discard of each large
// free's pages, so a host that provides `perry_host.discard_pages` gets them
// back (`wasm_discard.rs`).
#[cfg(all(wasm_discard, not(feature = "alloc-census")))]
#[global_allocator]
static GLOBAL: wasm_discard::DiscardAlloc = wasm_discard::DiscardAlloc;
// `alloc-census` builds wrap whichever allocator the target would have used.
// The wrapper is the only way to attribute native-heap bytes to a call site,
// and it is compiled out of every build that does not ask for it.
#[cfg(all(
    target_pointer_width = "64",
    feature = "alloc-mimalloc",
    feature = "alloc-census"
))]
#[global_allocator]
static GLOBAL: alloc_census::CensusAlloc<mimalloc::MiMalloc> =
    alloc_census::CensusAlloc(mimalloc::MiMalloc);
#[cfg(all(
    not(all(target_pointer_width = "64", feature = "alloc-mimalloc")),
    not(wasm_discard),
    feature = "alloc-census"
))]
#[global_allocator]
static GLOBAL: alloc_census::CensusAlloc<std::alloc::System> =
    alloc_census::CensusAlloc(std::alloc::System);
#[cfg(all(wasm_discard, feature = "alloc-census"))]
#[global_allocator]
static GLOBAL: alloc_census::CensusAlloc<wasm_discard::DiscardAlloc> =
    alloc_census::CensusAlloc(wasm_discard::DiscardAlloc);

/// Compile-time evaluation (CTEVAL) sandbox declaration of a runtime entry: a
/// module init the compiler runs at build time may call the entry. Written
/// directly above the entry `fn` (`cteval!(pure);`), or above the macro
/// invocation that generates entries, naming them (`cteval!(pure: js_a, js_b);`).
/// Classes: `pure` (a value of its operands and fresh cells), `static`
/// (registers static per-module data that attach repeats unchanged),
/// `dispatch` (reaches realm natives by value; the runner gates the native).
/// Expands to nothing: the compiler reads the declarations from this source
/// (perry-runtime-manifest `cteval`). An entry with no declaration trips.
#[macro_export]
macro_rules! cteval {
    ($($declaration:tt)*) => {};
}

/// The CTEVAL runner's check of a runtime-internal call of a function value
/// (`cteval_callee!("funnel", info)`), written in every runtime funnel that
/// enters a callee's body. A declared-pure entry can call a function value
/// from inside the runtime (ToPrimitive's `valueOf`/`toString`, a getter, an
/// iteration callback), where the runner link's `--wrap` gate does not
/// reach; the funnel is where such a callee would run. Only the runner's
/// runtime (`PERRY_RUNTIME_CTEVAL_RUNNER=1`, `cfg(perry_cteval_runner)`,
/// `scripts/build/cteval_runtime.sh`) checks: in every other build this
/// expands to nothing, so a program's runtime has no trace of it.
macro_rules! cteval_callee {
    ($funnel:literal, $info:expr_2021) => {
        #[cfg(perry_cteval_runner)]
        $crate::cteval_gate::runner_callee($funnel, $info);
    };
}

// Declared FIRST and with `#[macro_use]`: `per_test_global!` has to be in
// scope for every module below it. See its module docs for #7672.
#[macro_use]
pub mod per_test_global;
// Before every module that declares a thread-local.
#[cfg(all(target_family = "wasm", not(target_feature = "atomics")))]
#[macro_use]
mod single_thread_local;
/// The realm declaration guard, for this crate's tests and for test crates
/// that link providers of its hooks.
#[cfg(any(test, feature = "declaration-guard"))]
pub mod declaration_guard;
#[cfg(test)]
pub(crate) mod test_isolation;

pub mod abi_trampoline;
pub mod agent;
#[cfg(test)]
mod agent_dispatch_tests;
pub mod agent_ptrs;
pub mod agent_state;
#[cfg(all(
    test,
    target_pointer_width = "64",
    feature = "alloc-mimalloc",
    not(feature = "alloc-census"),
    not(sanitize = "address")
))]
mod alloc_arena_tests;
#[cfg(feature = "alloc-census")]
pub mod alloc_census;
#[cfg(all(
    test,
    target_vendor = "apple",
    target_pointer_width = "64",
    feature = "alloc-mimalloc",
    not(feature = "alloc-census")
))]
mod alloc_tls_tests;
#[cfg(test)]
mod receiver_kind_tests;
/// An embedder's dump of the Rust-heap allocation census (`PERRY_ALLOC_CENSUS`):
/// under an external GC host, Perry's own GC census (which dumps it) never runs.
/// Returns 1 when the census is compiled in (it then appends one document if
/// `PERRY_ALLOC_CENSUS` is set), 0 when this build has no `alloc-census`.
#[cfg(feature = "external-gc")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_alloc_census_dump_v1(label: *const u8, len: usize) -> u32 {
    #[cfg(feature = "alloc-census")]
    {
        let label = if label.is_null() {
            ""
        } else {
            std::str::from_utf8(std::slice::from_raw_parts(label, len)).unwrap_or("")
        };
        alloc_census::alloc_census_dump(label);
        1
    }
    #[cfg(not(feature = "alloc-census"))]
    {
        let _ = (label, len);
        0
    }
}
pub mod app_group;
pub mod arena;
pub mod array;
pub mod async_context;
pub mod async_hooks;
pub mod async_local_storage;
pub mod atomics;
mod atomics_cell;
pub mod atomics_futex;
pub mod bigint;
mod bigint_coerce;
mod bigint_hooks;
pub mod r#box;
pub mod buffer;
mod build_stamp;
pub(crate) mod dyn_eval_hooks;
pub mod feature_hooks;
pub mod pheap;
/// The layout facts generated code bakes in (`perry-abi`).
pub use perry_abi as codegen_abi;
/// The array-type predicates, defined once in `perry_abi::array_type`.
pub use perry_abi::{gc_array_type_pat, gc_type_is_array, gc_type_is_not_array};
/// The object-type predicates, defined once in `perry_abi::object_type`.
pub use perry_abi::{
    gc_object_type_pat, gc_type_is_not_object, gc_type_is_object, object_has_meta_word,
    object_lacks_meta_word,
};
pub(crate) mod cold_sort;
pub(crate) mod once_init;
mod source_read_count;
pub use build_stamp::{PERRY_RUNTIME_BUILD_ID, PERRY_RUNTIME_BUILD_STAMP};
pub mod builtins;
pub mod bun_compat;
pub mod bun_ffi;
pub mod child_process;
pub mod clone_markers;
pub mod closure;
pub mod cluster;
pub mod cluster_sched;
pub(crate) mod collection_hook_slots;
pub mod collection_iter;
pub mod collection_iter_object;
pub mod collection_receiver;
pub mod color_parse;
#[cfg(perry_contract_checks)]
pub(crate) mod contracts;
// The install root of a program compiled with --source-root-target @entry.
pub mod install_root;
// The Mach-O image this runtime copy is linked into (stack maps, facts).
pub mod date;
#[cfg(any(not(target_arch = "wasm32"), target_os = "wasi"))]
pub mod dgram;
#[cfg(not(target_arch = "wasm32"))]
pub mod dgram_reactor;
#[cfg(feature = "native-host-objects")]
pub mod host_timezone;
#[cfg(target_vendor = "apple")]
pub(crate) mod own_image;
// A WASI guest has no turnloop: its dgram sockets are polled by the pump.
pub mod async_module;
#[cfg(target_os = "wasi")]
#[path = "wasi_net/dgram.rs"]
pub mod dgram_reactor;
pub mod disposable;
pub mod dns;
pub mod dns_resolver;
#[cfg(not(windows))]
pub mod eh;
#[cfg(windows)]
#[path = "eh_windows.rs"]
pub mod eh;
/// The GCC-format LSDA decoder both personalities share (#7354).
pub(crate) mod eh_lsda;
/// Mach-O `__unwind_info` searched in place (the walker's Apple index).
#[cfg(not(windows))]
pub(crate) mod eh_unwind_info;
#[cfg(not(windows))]
pub(crate) mod eh_walker;
pub mod embedded;
pub mod embedded_agent;
pub mod entry_contracts;
pub mod error;
pub mod event_pump;
pub mod event_target;
pub mod exception;
pub mod external_family;
pub mod fast_hash;
pub mod ffi;
pub mod frame;
pub mod fs;
pub mod function_order;
pub mod gc;
pub mod hot_diag;
pub mod image_restart;
pub mod intl;
pub mod iter_result;
pub mod iterator_helpers;
pub mod layout_slot;
pub mod loop_interrupt;
#[cfg(target_vendor = "apple")]
mod macho_function_end;
pub mod macos_bundle;
pub mod map;
pub mod math;
pub mod messaging;
pub mod mimalloc_os_tag;
pub mod module_hooks;
pub mod module_require;
pub mod native_abi;
pub mod native_arena;
pub mod native_handle;
pub mod native_object;
#[cfg(feature = "native-host-wasm")]
pub(crate) mod native_wasm_v2;
#[cfg(all(test, feature = "native-host-wasm"))]
extern crate perry_wasm_host_native;
pub mod crypto_key;
pub mod key_object;
pub mod native_payload;
pub mod native_payload_abi;
pub mod native_payload_buffer;
pub mod native_payload_stream_abi;
#[cfg(any(target_os = "linux", target_os = "android"))]
mod native_stack;
pub mod native_value_profile;
pub mod navigator;
pub mod net_validate;
pub mod node_api_host;
mod param_type_guard;
pub(crate) mod runtime_state_key;
mod startup_knobs;
mod startup_memory_profile;
/// wpfacts slice 2: run-time witness of each elided field access.
pub mod wpfacts_check;
// #6468: the `node:http2` constant tables are only reachable through the
// `http2` native-module namespace (via `module_hooks`), so a program that never
// imports `node:http2` links none of them.
mod json_hooks;
pub mod node_http2_constants;
pub mod node_inspector;
pub mod node_repl;
pub mod node_sea;
pub mod node_stream;
pub mod node_submodules;
pub mod node_test;
mod stream_hooks;
pub mod yoga;
pub(crate) mod zeroed_cache;
// #3137/#3138/#3142: public `node:v8` serialize/deserialize + heap stats + GCProfiler.
pub mod node_v8;
// #3127/#3128/#3130/#3283: public `node:vm` import/require and narrowed execution.
pub mod node_vm;
// #6559: scoped tree-walking interpreter behind `new Function(p1, …, body)`
// with a runtime-constructed body (ajv / fast-json-stringify / find-my-way
// codegen). Parses via perry-parser (SWC) and bridges into the real runtime
// value model in both directions.
#[cfg(feature = "dyn-eval")]
pub mod dyn_eval;
// #2935: surface the zlib option-level resolver at the crate root so
// perry-stdlib's bundled codecs (and the `perry-ext-zlib` extern) can reach it.
pub use node_submodules::{
    js_zlib_resolve_level, js_zlib_validate_buffer_arg, js_zlib_validate_options,
};
#[cfg(feature = "external-gc")]
pub mod frontend_module;
pub mod object;
pub(crate) mod object_value_doors;
pub mod os;
pub mod path;
pub mod perf_histogram;
pub mod perf_hooks;
pub mod pointer_event;
pub mod process;
pub mod promise;
pub mod pty;
pub mod punycode;
pub(crate) mod raw_stderr;
pub mod readline_helpers;
pub mod record_array;
pub mod regex;
pub mod registry_latch;
#[cfg(test)]
mod registry_latch_probes;
pub mod safe_area;
pub mod set;
pub mod shared_sab;
pub mod stack_guard;
pub(crate) mod state;
pub mod string;
pub mod symbol;
/// TC39 Temporal API (#4686): `Temporal.Duration`, `Temporal.Instant`,
/// `Temporal.PlainDate`, … wrapping the pure-Rust `temporal_rs` engine.
pub mod temporal;
/// Cross-module test-only serialization primitives (#6965). Nothing here
/// exists outside `cfg(test)`; production code must not grow a dependency on
/// it.
#[cfg(test)]
pub(crate) mod test_support;
pub mod text;
pub mod timer;
/// #7469: one `_tlv_get_addr` for the whole allocation hot path.
#[doc(hidden)]
pub mod tls_hot;
#[cfg(any(target_os = "android", all(test, unix)))]
#[doc(hidden)]
pub mod tls_os_pool;
pub mod typed_feedback;
pub mod typedarray;
pub mod typedarray_half;
pub(crate) mod typedarray_named;
pub(crate) mod typedarray_props;
pub mod typedarray_view;
// turnloop P1: Perry's stream networking on turnloop handles
// (`turnloop_net/mod.rs`). Native targets only, matching the turnloop
// dependency itself; the web/WASI targets keep their host integration until
// their backends are wired per agent.
#[cfg(not(target_arch = "wasm32"))]
pub mod turnloop_net;
#[cfg(target_os = "wasi")]
#[path = "wasi_net/mod.rs"]
pub mod turnloop_net;
// turnloop P2: child processes, their pipes, `process.stdin`, dgram sockets
// and OS signals on turnloop handles (`turnloop_proc/mod.rs`). Same target
// gate as P1 — the driver itself is a native-only dependency.
#[cfg(not(target_arch = "wasm32"))]
pub mod turnloop_proc;
// turnloop P4: blocking and CPU-bound work on turnloop's shared bounded pool
// (`turnloop_pool/mod.rs`). Same target gate as P1 and P2 — the driver itself
// is a native-only dependency, and the pool it wraps is turnloop's.
#[cfg(not(target_arch = "wasm32"))]
pub mod turnloop_pool;
#[cfg(target_os = "wasi")]
#[path = "turnloop_pool_wasm.rs"]
pub mod turnloop_pool;
// turnloop P10: run a host job on the loop of the agent this thread acts for
// (`turnloop_post/mod.rs`). Same target gate as P1, P2 and P4. This is what a
// thread that could not get a loop of its own uses INSTEAD of keeping a tokio
// driver alive — the single decline reason behind most of the remaining tokio
// edges in the binding crates.
pub mod component;
#[cfg(not(target_arch = "wasm32"))]
pub mod turnloop_post;
pub mod url;
pub mod v8;
pub mod validators;
pub mod value;
pub mod wasi;
#[cfg(wasm_discard)]
pub(crate) mod wasm_discard;
mod wasm_instance_state;
#[cfg(all(target_os = "wasi", target_env = "p1"))]
mod web_audio;
#[cfg(all(target_os = "wasi", target_env = "p1"))]
mod web_button;
#[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
mod web_ffi;
#[cfg(target_os = "wasi")]
pub mod web_host;
// The host compiles `web_state` and `web_ui` for their unit tests only; their
// callers exist on WASI alone.
#[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
#[cfg_attr(not(target_os = "wasi"), allow(dead_code))]
pub mod web_state;
pub mod web_storage;
#[cfg(target_os = "wasi")]
mod web_system;
#[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
#[cfg_attr(not(target_os = "wasi"), allow(dead_code))]
mod web_ui;
#[cfg(all(target_os = "wasi", target_env = "p1"))]
pub use web_ui::keyed as web_dom;
/// WebAssembly host shims (issue #76). The wasmi-backed engine lives in the
/// separate `perry-wasm-host` crate, which perry links only for a program
/// that uses WebAssembly; it registers its entry points with the runtime
/// (`webassembly::host`), so this module names none of its symbols, and
/// `js_runtime_install_wasm_host` installs the engine into the namespace.
pub mod webassembly;
// Networking is provided by perry-ext-net; the retired synchronous provider
// no longer contributes a second js_net_* export surface (#10678).
#[cfg(feature = "ohos-napi")]
pub mod arkts_callbacks;
pub mod geisterhand_registry;
pub mod i18n;
#[cfg(all(
    any(target_os = "ios", target_os = "tvos", target_os = "visionos"),
    feature = "ios-game-loop"
))]
pub mod ios_game_loop;
pub mod json;
pub mod json_tape;
pub(crate) mod json_tape_store;
pub mod jsx;
/// HarmonyOS streaming media playback (`perry/media`) — drain-queue
/// bridge to `@ohos.multimedia.media.AVPlayer`. Symbols mirror the per-
/// platform `media_playback.rs` modules in the perry-ui-* crates; on
/// harmonyos there's no perry-ui-harmonyos so they live here. Issue #369.
#[cfg(feature = "ohos-napi")]
pub mod media_playback;
#[cfg(feature = "ohos-napi")]
pub mod ohos_napi;
#[cfg(feature = "full")]
pub mod plugin;
pub mod proxy;
pub mod static_plugins;
#[cfg(not(feature = "stdlib"))]
pub mod stdlib_stubs;
/// First-call runtime diagnostic for no-op FFI stubs (#464). Owns the
/// `PERRY_STUB_DIAG` env-var policy; the stub list is perry-runtime-manifest's.
pub mod stub_diag;
pub mod thread;
pub mod tls;
pub mod tools;
/// TTY support (#347 Phase 3): tty.isatty, process.std{in,out,err}.isTTY,
/// process.stdout.columns/.rows, SIGWINCH 'resize' event handler. Lives
/// in runtime (not stdlib) because it's a thin libc wrapper with no
/// async-runtime dependency. The pump drain is hooked separately.
pub mod tty;
/// Native TUI engine (#358): cell-grid + double-buffered renderer +
/// widget tree + FFI surface for `import { Box, Text, render } from
/// "perry/tui"`. Lives in runtime so the `js_perry_tui_*` symbols are
/// always available; no separate cargo dep, no async-runtime, no
/// per-program link flag.
pub mod tui;
// #340/#341: the class ids of every runtime class whose instances are
// ordinary objects. Declared before the families that alias it.
pub mod native_class_ids;
pub mod ui_gradient;
/// HarmonyOS perry/ui FFI no-op stubs (#395). Auto-generated by
/// build.rs from perry-dispatch tables. Compiled only when `ohos-napi`
/// is on so the platform UI crates' definitions own the symbols on
/// every other target. See module docs for the harvest-model story.
#[cfg(feature = "ohos-napi")]
mod ui_harmonyos_stubs;
/// Cross-platform showToast / setText handler registry (Phase 2 v3.3).
/// Always compiled — provides `perry_arkts_*` stubs on non-harmonyos
/// builds so the codegen at lower_call/native.rs links cleanly without
/// target-aware branching. UI crates register their handlers here at
/// startup. See module docs for the ohos-napi gating story.
pub mod ui_text_registry;
pub mod update_notify;
pub mod utf8_stream_decoder;
pub mod util_abort;
pub mod util_call_sites;
pub mod util_debuglog;
pub mod util_diff;
pub mod util_inherits;
pub mod util_mime;
pub mod util_parse_args;
pub mod util_parse_env;
pub mod util_promisify;
pub mod util_settracesigint;
pub mod util_style_text;
pub mod util_syserr;
pub mod util_usv;
#[cfg(all(target_os = "watchos", feature = "watchos-game-loop"))]
pub mod watchos_game_loop;
pub mod weakref;
/// Shared Win32 console helpers: GetStdHandle/GetConsoleMode plumbing,
/// raw-input mode save/restore, window size, and the startup
/// ENABLE_VIRTUAL_TERMINAL_PROCESSING hook. Used by `tty` (isatty,
/// columns/rows, setRawMode), `tui::input` (render-loop raw mode) and
/// `gc::js_gc_init` (VT output at program start).
#[cfg(windows)]
pub mod win_console;

pub use array::ArrayHeader;
pub use bigint::BigIntHeader;
pub use buffer::BufferHeader;
pub use closure::{ClosureHeader, JsThis};
pub use map::MapHeader;
pub use object::ObjectHeader;
pub use object::header::meta_form_alloc_bytes;
pub use object::{object_live_slot_count, perry_object_header_abi_revision};
pub use promise::Promise;
pub use regex::RegExpHeader;
pub use set::SetHeader;
pub use string::{OwnedStringBytes, StringHeader, perry_string_header_abi_revision};
pub use value::JSValue;

// Re-export closure module for stdlib to use js_closure_call* functions
pub use closure::{js_closure_call0, js_closure_call1, js_closure_call2, js_closure_call3};

// Re-export commonly used FFI functions for stdlib
pub use array::js_array_push_f64;
pub use array::{
    js_array_alloc, js_array_get, js_array_get_jsvalue, js_array_is_array, js_array_length,
    js_array_push, js_array_set,
};
pub use bigint::js_bigint_from_string;
pub use object::js_object_set_field_by_name;
pub use object::{
    js_object_alloc, js_object_alloc_null_proto, js_object_alloc_null_proto_ordinary,
    js_object_alloc_with_shape, js_object_entries, js_object_get_field,
    js_object_get_field_by_name, js_object_get_field_by_name_f64, js_object_get_own_field_or_undef,
    js_object_keys, js_object_set_field, js_object_set_field_f64, js_object_set_keys,
    js_object_values,
};
pub use promise::{js_is_promise, js_promise_run_microtasks, js_promise_state, js_promise_value};
pub use promise::{
    js_promise_mark_internally_handled, js_promise_new, js_promise_new_cross_thread,
    js_promise_reject, js_promise_rejected, js_promise_resolve, js_promise_resolved,
};
pub use string::js_string_from_bytes;
pub use value::{
    js_get_string_pointer_unified, js_jsvalue_to_string, js_nanbox_get_pointer, js_nanbox_pointer,
    js_nanbox_string,
};
pub use value::{
    js_set_handle_array_get, js_set_handle_array_length, js_set_handle_call_method,
    js_set_handle_object_get_property, js_set_handle_to_string, js_set_handle_typeof,
    js_set_native_async_hooks_construct, js_set_native_async_local_storage_subclass_init,
    js_set_native_bun_tcp_dispatch, js_set_native_crypto_dispatch, js_set_native_domain_dispatch,
    js_set_native_events_dispatch, js_set_native_http_dispatch, js_set_native_module_js_loader,
    js_set_native_net_dispatch, js_set_native_querystring_dispatch, js_set_native_sqlite_dispatch,
    js_set_native_subclass_init, js_set_native_tls_dispatch, js_set_native_webcrypto_dispatch,
    js_set_native_zlib_dispatch, js_set_new_from_handle_v8,
};

// Stdlib pump registration — allows perry-ui-macos pump timer to call
// js_stdlib_process_pending without a hard link dependency on perry-stdlib.
pub(crate) mod stdlib_pump {
    use std::ptr::null_mut;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicUsize, Ordering};

    static STDLIB_PUMP_FN: AtomicPtr<()> = AtomicPtr::new(null_mut());
    /// Optional deadline provider for stdlib-owned one-shot work. The callback
    /// returns milliseconds until its next wake, or -1 when it has no deadline.
    /// Kept as a function pointer for the same reason as `STDLIB_PUMP_FN`: the
    /// runtime must not hard-link perry-stdlib into runtime-only binaries.
    static STDLIB_NEXT_WAKE_FN: AtomicPtr<()> = AtomicPtr::new(null_mut());

    /// Number of OS threads currently executing an outer pump. JS normally
    /// runs on one owning thread, but platform background-task callbacks can
    /// enter the pump from a system queue. Treat overlapping entries as one
    /// process-wide tick so lifecycle hooks never run while another pump is
    /// dispatching callbacks.
    static ACTIVE_OUTER_PUMPS: AtomicU32 = AtomicU32::new(0);
    /// Serializes the zero-to-one transition with the tick-begin hooks. Once
    /// the count is non-zero, other threads may join the same logical tick.
    static OUTER_PUMP_ENTRY: Mutex<()> = Mutex::new(());

    /// `await` inside a pump callback can synchronously re-enter the host
    /// pump. Lifecycle hooks belong to the outer tick only.
    /// One entry per pump level in flight, with the frame mark of the
    /// level's owner (`crate::exception::marks`): a throw that abandons
    /// a level skips its guard's drop, and the catching landing pad pops
    /// the level instead.
    ///
    /// A field of the per-thread record of frame-marked stacks
    /// ([`crate::exception::marks::CatchStacks`]).
    static PUMP_DEPTH: crate::exception::marks::CatchStackKey<()> =
        crate::exception::marks::CatchStackKey::new(|stacks| &stacks.pump);

    struct PumpDepthGuard {
        depth_before: usize,
        entered_outer_pump: bool,
    }

    impl PumpDepthGuard {
        /// Enter a pump level owned by the calling frame (`#[inline(always)]`:
        /// the frame mark must be read in the guard's owner).
        #[inline(always)]
        fn enter() -> (Self, bool) {
            Self::enter_at(crate::exception::frame_mark())
        }

        fn enter_at(mark: usize) -> (Self, bool) {
            let current = PUMP_DEPTH.with(|depth| {
                let mut depth = depth.borrow_mut();
                let current = depth.len();
                depth.push(mark, ());
                current
            });
            let entered_outer_pump = current == 0;
            if entered_outer_pump {
                begin_outer_pump();
            }
            (
                Self {
                    depth_before: current,
                    entered_outer_pump,
                },
                entered_outer_pump,
            )
        }
    }

    impl Drop for PumpDepthGuard {
        fn drop(&mut self) {
            // A landing pad may already have popped this level (its frame was
            // abandoned and a later system-unwinder cleanup runs this drop):
            // then it must not pop an enclosing level a second time.
            let popped = PUMP_DEPTH.with(|depth| {
                let mut depth = depth.borrow_mut();
                let popped = depth.len() > self.depth_before;
                if popped {
                    depth.truncate(self.depth_before);
                }
                popped
            });
            if popped && self.entered_outer_pump {
                end_outer_pump();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn test_enter_catch_pump(mark: usize) {
        std::mem::forget(PumpDepthGuard::enter_at(mark).0);
    }

    /// The re-entrant stdlib-pump depth.
    #[cfg(test)]
    pub(crate) fn pump_depth() -> u32 {
        PUMP_DEPTH.with(|depth| depth.borrow().len() as u32)
    }

    /// Landing pad at stack pointer `sp`: pop the pump levels the throw
    /// abandoned, keeping the next top-level pump recognizable as a new tick
    /// (and therefore running its lifecycle hooks). Only a restore across this
    /// thread's outermost pump removes its process-wide active-pump
    /// contribution; a later guard drop sees the popped level and stays
    /// idempotent.
    pub(crate) fn pump_depth_unwind_to(sp: usize) {
        let emptied = PUMP_DEPTH.with(|depth| {
            let mut depth = depth.borrow_mut();
            depth.unwind_to(sp) > 0 && depth.is_empty()
        });
        if emptied {
            end_outer_pump();
        }
    }

    #[cfg(any(test, target_os = "wasi"))]
    pub(crate) fn pump_depth_restore_depth(keep: usize) {
        let emptied = PUMP_DEPTH.with(|depth| {
            let mut depth = depth.borrow_mut();
            let popped = depth.len() > keep;
            depth.restore_depth(keep);
            popped && depth.is_empty()
        });
        if emptied {
            end_outer_pump();
        }
    }

    pub(crate) fn pump_depth_check_marks(sp: usize) {
        PUMP_DEPTH
            .with(|depth| crate::exception::marks::check_marks(depth.borrow().marks(), sp, "pump"));
    }

    // Runtime-internal reactor pumps (child_process, node-pty) register here
    // when their first live handle appears, mirroring `STDLIB_PUMP_FN`. The
    // static calls from `js_run_stdlib_pump` would pin those subsystems (and, via the
    // child-process emitter → cluster chain, the whole module-namespace web) into every
    // binary; an armed slot links a reactor exactly when the program can create its handles.
    // Each reactor owns a fixed slot: arming it again stores the same function.
    const RUNTIME_PUMP_SLOTS: usize = 4;
    static RUNTIME_PUMP_FNS: [AtomicPtr<()>; RUNTIME_PUMP_SLOTS] = [
        AtomicPtr::new(null_mut()),
        AtomicPtr::new(null_mut()),
        AtomicPtr::new(null_mut()),
        AtomicPtr::new(null_mut()),
    ];

    /// Arm runtime pump slot `slot` with `f`. `black_box` guards against
    /// whole-program opt speculatively devirtualizing the single-store slot
    /// back into a direct reference (the `NM_INSTALL_ALL_HOOK` trap).
    pub(crate) fn register_runtime_pump(slot: usize, f: extern "C" fn()) {
        if slot >= RUNTIME_PUMP_SLOTS {
            return;
        }
        RUNTIME_PUMP_FNS[slot].store(std::hint::black_box(f as *mut ()), Ordering::Release);
    }

    fn run_runtime_pumps() {
        for slot in &RUNTIME_PUMP_FNS {
            let p = slot.load(Ordering::Acquire);
            if !p.is_null() {
                // SAFETY: only `extern "C" fn()` values are ever stored.
                let func: extern "C" fn() = unsafe { std::mem::transmute(p) };
                func();
            }
        }
        // #4911: deliver this agent's queued UDP datagrams as `'message'`
        // events. Lives in perry-runtime so node:dgram works without
        // perry-stdlib linked. Zero-cost (one relaxed load) when no sockets
        // are bound.
        crate::module_hooks::dgram_pump();
    }

    // #9591: the has-active counterpart of `RUNTIME_PUMP_FNS` — armed slots
    // for runtime-internal subsystems whose live handles must keep the loop
    // alive, with the same reason for the indirection: a direct call from
    // `js_stdlib_has_active_handles` into the fs.watch backend would pin the
    // OS watcher (and its notify dependency) into every binary.
    const RUNTIME_HAS_ACTIVE_SLOTS: usize = 4;
    static RUNTIME_HAS_ACTIVE_FNS: [AtomicPtr<()>; RUNTIME_HAS_ACTIVE_SLOTS] = [
        AtomicPtr::new(null_mut()),
        AtomicPtr::new(null_mut()),
        AtomicPtr::new(null_mut()),
        AtomicPtr::new(null_mut()),
    ];

    /// Arm runtime has-active slot `slot` with `f` (see `register_runtime_pump`).
    pub(crate) fn register_runtime_has_active(slot: usize, f: extern "C" fn() -> i32) {
        if slot >= RUNTIME_HAS_ACTIVE_SLOTS {
            return;
        }
        RUNTIME_HAS_ACTIVE_FNS[slot].store(std::hint::black_box(f as *mut ()), Ordering::Release);
    }

    fn run_runtime_has_active() -> bool {
        RUNTIME_HAS_ACTIVE_FNS.iter().any(|slot| {
            let p = slot.load(Ordering::Acquire);
            if p.is_null() {
                return false;
            }
            // SAFETY: only `extern "C" fn() -> i32` values are ever stored.
            let func: extern "C" fn() -> i32 = unsafe { std::mem::transmute(p) };
            func() != 0
        })
    }

    // #2532/#9696 — extension pump / keepalive registries.
    //
    // A prebuilt stdlib cannot know which `perry-ext-*` archives a program
    // will link. Each extension therefore registers its own pending-work pump
    // and activity contributor when its first entry point runs. The runtime
    // drains and queries them without either side naming the other's symbols,
    // which also lets out-of-tree extensions participate. Registration is
    // idempotent for each function pointer.
    static AUX_TICK_BEGIN_HOOKS: Mutex<Vec<extern "C" fn()>> = Mutex::new(Vec::new());
    static AUX_PUMPS: Mutex<Vec<extern "C" fn() -> i32>> = Mutex::new(Vec::new());
    /// The pumps among `AUX_PUMPS` that drain only the calling agent's queue,
    /// so a `worker_threads` worker may run them for its own events.
    static AUX_AGENT_PUMPS: Mutex<Vec<extern "C" fn() -> i32>> = Mutex::new(Vec::new());
    static AUX_HAS_ACTIVE: Mutex<Vec<extern "C" fn() -> i32>> = Mutex::new(Vec::new());
    /// turnloop P0: `AUX_HAS_ACTIVE.len()`. The registry only grows, so a zero
    /// here is an exact "no extension contributes"; the per-turn keep-alive
    /// check then skips the lock and the callback-list clone entirely.
    static AUX_HAS_ACTIVE_LEN: AtomicUsize = AtomicUsize::new(0);

    /// Register an auxiliary pump callback (a `perry-ext-*` crate's
    /// `*_process_pending`). Idempotent — registering the same function
    /// twice stores it once. Called the first time the ext crate's entry
    /// point runs (e.g. `js_node_http_create_server`).
    #[unsafe(no_mangle)]
    pub extern "C" fn js_register_aux_pump(f: extern "C" fn() -> i32) {
        if let Ok(mut pumps) = AUX_PUMPS.lock() {
            if !pumps.contains(&f) {
                pumps.push(f);
            }
        }
    }

    /// The same registration under the name that extensions outside of this repository call.
    #[unsafe(no_mangle)]
    pub extern "C" fn js_register_ext_pump(f: extern "C" fn() -> i32) {
        js_register_aux_pump(f);
    }

    /// Register an auxiliary pump that drains only the calling agent's events
    /// (its queue is keyed by `agent::current_agent`). The main loop runs it
    /// like any auxiliary pump; a worker's loop runs it through
    /// [`js_run_agent_pumps`]. A pump with one process-wide queue must not
    /// register here: a worker would take the main thread's events.
    #[unsafe(no_mangle)]
    pub extern "C" fn js_register_agent_aux_pump(f: extern "C" fn() -> i32) {
        js_register_aux_pump(f);
        if let Ok(mut pumps) = AUX_AGENT_PUMPS.lock() {
            if !pumps.contains(&f) {
                pumps.push(f);
            }
        }
    }

    /// Run the per-agent pumps on this thread: a worker's loop calls this to
    /// deliver its own events. That is the runtime reactors (its child
    /// processes, ptys, fs watchers and UDP sockets — each delivers only what this agent
    /// created) and the per-agent auxiliary pumps (zlib streams, …).
    #[unsafe(no_mangle)]
    pub extern "C" fn js_run_agent_pumps() -> i32 {
        run_runtime_pumps();
        let fns: Vec<extern "C" fn() -> i32> = match AUX_AGENT_PUMPS.lock() {
            Ok(g) => g.clone(),
            Err(_) => return 0,
        };
        fns.into_iter()
            .fold(0i32, |count, f| count.saturating_add(f()))
    }

    /// Register work that must run once at the beginning of an outer host
    /// pump tick, before any runtime, stdlib, or extension callback can free
    /// resources during that tick. Registration is idempotent per function
    /// pointer.
    #[unsafe(no_mangle)]
    pub extern "C" fn js_register_aux_tick_begin(f: extern "C" fn()) {
        if let Ok(mut hooks) = AUX_TICK_BEGIN_HOOKS.lock() {
            if !hooks.contains(&f) {
                hooks.push(f);
            }
        }
    }

    fn run_aux_tick_begin_hooks() {
        let fns: Vec<extern "C" fn()> = match AUX_TICK_BEGIN_HOOKS.lock() {
            Ok(g) => g.clone(),
            Err(_) => return,
        };
        for f in fns {
            f();
        }
    }

    /// Join the process-wide pump tick. The entry mutex keeps another thread
    /// from dispatching pump callbacks until the thread that transitions the
    /// count from zero to one has completed every tick-begin hook.
    fn begin_outer_pump() {
        let _entry = OUTER_PUMP_ENTRY
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = ACTIVE_OUTER_PUMPS.fetch_add(1, Ordering::AcqRel);
        let begins_tick = previous == 0;
        if begins_tick {
            run_aux_tick_begin_hooks();
        }
    }

    fn end_outer_pump() {
        let previous = ACTIVE_OUTER_PUMPS.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(previous > 0, "outer pump activity counter underflow");
    }

    /// Register an auxiliary has-active callback (a `perry-ext-*` crate's
    /// `*_has_active`). Idempotent. Keeps the event loop alive while the
    /// ext crate reports live handles (e.g. a listening HTTP server).
    #[unsafe(no_mangle)]
    pub extern "C" fn js_register_aux_has_active(f: extern "C" fn() -> i32) {
        if let Ok(mut fns) = AUX_HAS_ACTIVE.lock() {
            if !fns.contains(&f) {
                fns.push(f);
                AUX_HAS_ACTIVE_LEN.store(fns.len(), Ordering::Release);
            }
        }
    }

    /// Drain every registered auxiliary pump, returning the total work done.
    fn run_aux_pumps() -> i32 {
        let fns: Vec<extern "C" fn() -> i32> = match AUX_PUMPS.lock() {
            Ok(g) => g.clone(),
            Err(_) => return 0,
        };
        let mut count = 0i32;
        for f in fns {
            count = count.saturating_add(f());
        }
        count
    }

    /// True if any registered auxiliary has-active callback reports live work.
    fn aux_has_active() -> bool {
        if AUX_HAS_ACTIVE_LEN.load(Ordering::Acquire) == 0 {
            return false;
        }
        let fns: Vec<extern "C" fn() -> i32> = match AUX_HAS_ACTIVE.lock() {
            Ok(g) => g.clone(),
            Err(_) => return false,
        };
        fns.iter().any(|f| f() != 0)
    }

    /// Query the registered extension keepalive contributors.
    ///
    /// Exported so the stdlib wait driver's fast path can decide whether to
    /// advance native I/O without naming any extension crate or symbol.
    #[unsafe(no_mangle)]
    pub extern "C" fn js_aux_has_active() -> i32 {
        i32::from(aux_has_active())
    }

    /// Register the stdlib's process_pending function pointer.
    /// Called by perry-stdlib during initialization.
    #[unsafe(no_mangle)]
    pub extern "C" fn js_register_stdlib_pump(f: extern "C" fn() -> i32) {
        STDLIB_PUMP_FN.store(f as *mut (), Ordering::Release);
    }

    /// Register the stdlib's nearest-deadline provider. This lets native
    /// one-shots participate in `js_wait_for_event` without manufacturing a JS
    /// timer callback or relying on the one-second idle heartbeat.
    ///
    /// Contract (turnloop P0): the callback returns the remaining time in
    /// *fractional* milliseconds (`-1` for none). The primary agent's park
    /// converts it to an exact `Instant`, so a provider must not round — the
    /// legacy whole-millisecond park truncates on its own side.
    #[unsafe(no_mangle)]
    pub extern "C" fn js_register_stdlib_next_wake(f: extern "C" fn() -> f64) {
        STDLIB_NEXT_WAKE_FN.store(f as *mut (), Ordering::Release);
    }

    /// Milliseconds until the closest registered stdlib deadline, or -1 when
    /// perry-stdlib is absent or currently owns no timed work.
    pub(crate) fn stdlib_next_wake_ms() -> f64 {
        let f = STDLIB_NEXT_WAKE_FN.load(Ordering::Acquire);
        if f.is_null() {
            return -1.0;
        }
        // SAFETY: `js_register_stdlib_next_wake` only stores callbacks with
        // this exact ABI and signature.
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        let func: extern "C" fn() -> f64 = unsafe { std::mem::transmute(f) };
        func()
    }

    /// Run the registered stdlib pump if available. Safe to call even if perry-stdlib
    /// is not linked (no-op in that case).
    #[unsafe(no_mangle)]
    pub extern "C" fn js_run_stdlib_pump() {
        let (_depth_guard, outermost) = PumpDepthGuard::enter();
        // This is the process-wide outer pump boundary. Run lifecycle hooks
        // before any callback in this tick can release resources. In
        // particular, perry-ffi promotes handles quarantined during the
        // previous tick here, rather than inside one extension pump where a
        // later extension could reuse a handle in the same outer tick.
        // `PumpDepthGuard::enter` already ran the hook while holding the
        // process-wide entry gate. This branch documents the lifecycle point
        // and keeps the result live for debug assertions/tests.
        debug_assert!(!outermost || ACTIVE_OUTER_PUMPS.load(Ordering::Acquire) > 0);
        crate::promise::js_native_async_process_pending();
        crate::node_api_host::hooks::process_pending();
        crate::os_hook_slots::js_process_signal_drain();
        // Drain the tty resize-pending flag (#347 Phase 3). Lives in
        // perry-runtime, not stdlib, so it runs even when stdlib isn't
        // linked — a TUI program that uses process.stdout.on('resize')
        // without importing any stdlib module still sees its callback
        // fire on SIGWINCH.
        crate::tty::js_tty_resize_drain();
        // #1934/#6563: the child_process spawn reactor and node-pty reactor
        // register themselves into the armed runtime-pump slots when their
        // first live handle appears (see `register_runtime_pump`) — a program
        // that never spawns links neither reactor.
        run_runtime_pumps();
        crate::process::js_process_ipc_drain();
        let f = STDLIB_PUMP_FN.load(Ordering::Acquire);
        if !f.is_null() {
            unsafe {
                let func: extern "C" fn() -> i32 = std::mem::transmute(f);
                func();
            }
        }
        // #2532/#9696 — drain every initialized extension through the
        // registry; stdlib deliberately has no per-extension pump arms.
        run_aux_pumps();
        crate::gc::gc_runtime_safepoint_poll();
    }

    static STDLIB_HAS_ACTIVE_FN: AtomicPtr<()> = AtomicPtr::new(null_mut());

    /// Register the stdlib's has_active_handles function pointer.
    /// Called by perry-stdlib during initialization.
    #[unsafe(no_mangle)]
    pub extern "C" fn js_register_stdlib_has_active(f: extern "C" fn() -> i32) {
        STDLIB_HAS_ACTIVE_FN.store(f as *mut (), Ordering::Release);
    }

    /// Check if the stdlib has active event sources (WS servers, pending
    /// async ops, etc.). Returns 0 if perry-stdlib is not linked.
    #[unsafe(no_mangle)]
    pub extern "C" fn js_stdlib_has_active_handles() -> i32 {
        // Payload transports have no extension handle registry. Their driver
        // already accounts for ref'd sockets and owed completions, including
        // Closed after destroy; a socket destroyed while resolving owes its
        // Closed, and an EOF read behind data owes its delivery, from
        // `turnloop_net`'s own queues. Query the existing agent loop without
        // creating one, so a net-only program stays alive to deliver those
        // completions.
        #[cfg(not(target_arch = "wasm32"))]
        if crate::event_pump::agent_loop_has_outstanding_work()
            || crate::turnloop_net::close_queued()
            || crate::turnloop_net::eof_parked()
        {
            return 1;
        }
        if crate::node_api_host::hooks::has_active_work() {
            return 1;
        }
        if crate::promise::js_native_async_has_active() != 0 {
            return 1;
        }
        // turnloop P4: a job accepted by the shared blocking pool is work the
        // process still owes an answer for. Its promise (or its callback, or
        // an addon's `complete`) settles only when the completion reaches the
        // owning thread, so the loop must outlive the job exactly as it
        // outlived a `perry_ffi_spawn_blocking` closure (#591). Process-wide
        // and one relaxed load; a program that never used the pool pays an
        // atomic read.
        #[cfg(not(target_arch = "wasm32"))]
        if crate::turnloop_pool::has_pending_jobs() {
            return 1;
        }
        // #1934: a live spawn-reactor child keeps the event loop alive even when
        // perry-stdlib isn't linked (or reports no handles).
        if crate::child_process::reactor::cp_reactor_has_live() {
            return 1;
        }
        // #6563: a live pty keeps the event loop alive (its onData/onExit
        // handlers are still pending), like a live spawn-reactor child.
        #[cfg(any(unix, windows))]
        if crate::pty::reactor::pty_reactor_has_live() {
            return 1;
        }
        // #4911: a bound + `ref`'d node:dgram socket keeps the loop alive.
        if crate::module_hooks::dgram_has_active() {
            return 1;
        }
        // #9416: a `process.stdin` listener registered on the stdin OBJECT —
        // an alias (`const s = process.stdin`), a parameter, or a field —
        // files its callback in perry-runtime's OWN stdin registries and
        // starts perry-runtime's own fd-0 reader. #9399 taught *perry-stdlib's*
        // `js_stdlib_has_active_handles` about those lists, but a program whose
        // only stdlib-flavoured work IS that listener links RUNTIME-ONLY, and
        // then the symbol the generated event loop calls is THIS trampoline —
        // whose `STDLIB_HAS_ACTIVE_FN` is null, so the stdlib arm is never
        // reached. `stdin_listeners_keep_loop_alive()` answered "keep running"
        // on every check and nothing asked it: the loop found no work and
        // `main` returned with the pipe still open and the bytes unread, which
        // kills every stdin-driven CLI filter, REPL and stdio transport that
        // does not also hold a timer. The registry, the reader and the
        // predicate are all perry-runtime's, so the check belongs here; the
        // stdlib copy stays for the stdlib-linked path and is simply redundant.
        //
        // Not a pin: the predicate is false when nobody is listening, false
        // once stdin is detached (`pause`/`unref`/`destroy`), and false again
        // after EOF has been seen and the terminal `'end'`/`'close'` dispatch
        // has run.
        if crate::os_hook_slots::stdin_listeners_keep_loop_alive() {
            return 1;
        }
        if crate::process::js_process_ipc_has_active() != 0 {
            return 1;
        }
        if crate::os_hook_slots::js_process_signal_has_active() != 0 {
            return 1;
        }
        // #9591: a ref'd `fs.watch` handle / started `fsPromises.watch`
        // iterator (armed slot, see `register_runtime_has_active`).
        if run_runtime_has_active() {
            return 1;
        }
        // #2532 — a live `perry-ext-*` handle (e.g. a listening HTTP
        // server registered out-of-tree) keeps the loop alive even when
        // perry-stdlib reports none.
        if js_aux_has_active() != 0 {
            return 1;
        }
        let f = STDLIB_HAS_ACTIVE_FN.load(Ordering::Acquire);
        if !f.is_null() {
            unsafe {
                let func: extern "C" fn() -> i32 = std::mem::transmute(f);
                func()
            }
        } else {
            0
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicI32, Ordering as AtomicOrdering};

        static PUMP_CALLS: AtomicI32 = AtomicI32::new(0);
        static TICK_BEGIN_CALLS: AtomicI32 = AtomicI32::new(0);
        extern "C" fn counting_pump() -> i32 {
            PUMP_CALLS.fetch_add(1, AtomicOrdering::SeqCst);
            0
        }

        extern "C" fn counting_tick_begin() {
            TICK_BEGIN_CALLS.fetch_add(1, AtomicOrdering::SeqCst);
        }

        #[test]
        fn pump_depth_identifies_only_the_outer_tick() {
            let (outer_guard, outermost) = PumpDepthGuard::enter();
            assert!(outermost);
            let (inner_guard, outermost) = PumpDepthGuard::enter();
            assert!(!outermost, "a re-entrant pump is still the same outer tick");
            drop(inner_guard);
            let (second_inner_guard, outermost) = PumpDepthGuard::enter();
            assert!(!outermost);
            drop(second_inner_guard);
            drop(outer_guard);
            let (_next_tick_guard, outermost) = PumpDepthGuard::enter();
            assert!(outermost, "a later top-level pump starts a new tick");
        }

        #[test]
        fn overlapping_outer_guards_share_a_tick_and_restore_one_contribution() {
            // `ACTIVE_OUTER_PUMPS` counts the outer pumps of every thread in the
            // process, so "exactly this test's two contributions" can only be
            // asserted by a process that owns it.
            let Some(_isolated) = crate::test_support::isolated_process_guard() else {
                return;
            };
            use std::sync::mpsc;
            use std::time::Duration;

            assert_eq!(pump_depth(), 0);
            assert_eq!(ACTIVE_OUTER_PUMPS.load(Ordering::Acquire), 0);
            js_register_aux_tick_begin(counting_tick_begin);
            let ticks_before = TICK_BEGIN_CALLS.load(AtomicOrdering::SeqCst);
            let (outer, is_outer) = PumpDepthGuard::enter();
            assert!(is_outer);
            let (joined_tx, joined_rx) = mpsc::channel();
            let (release_tx, release_rx) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                // Only exercise lifecycle bookkeeping on this thread, not
                // runtime callbacks or thread-owned GC state.
                let (guard, is_outer) = PumpDepthGuard::enter();
                joined_tx.send(is_outer).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                drop(guard);
            });
            assert!(joined_rx.recv_timeout(Duration::from_secs(5)).unwrap());
            assert_eq!(ACTIVE_OUTER_PUMPS.load(Ordering::Acquire), 2);
            assert_eq!(
                TICK_BEGIN_CALLS.load(AtomicOrdering::SeqCst),
                ticks_before + 1
            );

            // A landing pad above every pump level removes this thread's
            // contribution, but cannot end the other thread's still-active
            // logical tick.
            pump_depth_unwind_to(usize::MAX);
            assert_eq!(ACTIVE_OUTER_PUMPS.load(Ordering::Acquire), 1);
            drop(outer);
            assert_eq!(ACTIVE_OUTER_PUMPS.load(Ordering::Acquire), 1);
            release_tx.send(()).unwrap();
            worker.join().unwrap();
            assert_eq!(ACTIVE_OUTER_PUMPS.load(Ordering::Acquire), 0);

            let (next, is_outer) = PumpDepthGuard::enter();
            assert!(is_outer);
            assert_eq!(
                TICK_BEGIN_CALLS.load(AtomicOrdering::SeqCst),
                ticks_before + 2
            );
            drop(next);
            assert_eq!(ACTIVE_OUTER_PUMPS.load(Ordering::Acquire), 0);
        }

        #[test]
        fn caught_throw_restores_pump_depth_and_guard_drops_are_idempotent() {
            let base_depth = pump_depth();
            let here = crate::exception::frame_mark();

            let (outer_guard, outermost) = PumpDepthGuard::enter();
            assert_eq!(outermost, base_depth == 0);
            let (inner_guard, outermost) = PumpDepthGuard::enter();
            assert!(!outermost);
            assert_eq!(pump_depth(), base_depth + 2);

            // Replay the restore of a landing pad in this frame's caller.
            // System unwinding may then run both guards, so their Drops must
            // leave the restored depth alone.
            pump_depth_unwind_to(here + 1);
            assert_eq!(pump_depth(), base_depth);
            drop(inner_guard);
            drop(outer_guard);
            assert_eq!(pump_depth(), base_depth);
        }

        #[test]
        fn real_longjmp_does_not_leak_pump_depth() {
            let base_depth = pump_depth();
            assert_eq!(base_depth, 0, "test thread began inside a pump");
            let thrown = f64::from_bits(0x7FFD_0000_0000_99F1);

            let outcome = crate::exception::catch_js_throw(|| -> () {
                let (_skipped_guard, outermost) = PumpDepthGuard::enter();
                assert!(outermost);
                crate::exception::test_throw(thrown);
            });
            match outcome {
                Err(value) => assert_eq!(value.to_bits(), thrown.to_bits()),
                Ok(()) => panic!("throw unexpectedly returned normally"),
            }
            assert_eq!(pump_depth(), base_depth);

            let (_next_tick_guard, outermost) = PumpDepthGuard::enter();
            assert!(
                outermost,
                "the next pump after a caught throw is a new tick"
            );
        }

        #[test]
        fn aux_tick_begin_registration_is_idempotent() {
            js_register_aux_tick_begin(counting_tick_begin);
            js_register_aux_tick_begin(counting_tick_begin);
            js_register_aux_tick_begin(counting_tick_begin);
            let before = TICK_BEGIN_CALLS.load(AtomicOrdering::SeqCst);
            run_aux_tick_begin_hooks();
            let after = TICK_BEGIN_CALLS.load(AtomicOrdering::SeqCst);
            assert_eq!(after - before, 1);
        }

        /// #9416: the symbol the generated event loop calls must itself
        /// consult the runtime-local stdin registries.
        ///
        /// A `process.stdin` listener registered on the stdin OBJECT lands in
        /// perry-runtime's own lists, and a program whose only work is that
        /// listener links RUNTIME-ONLY — `STDLIB_HAS_ACTIVE_FN` is null, so the
        /// perry-stdlib arm that #9399 taught about those lists is unreachable.
        /// Before the fix this returned 0 with a live listener and the loop
        /// exited with the pipe still open.
        #[test]
        fn stdin_object_listener_keeps_the_loop_alive_without_stdlib() {
            crate::test_isolation::in_own_process(|| {
                crate::os::test_set_stdin_data_listener(None);
                assert_eq!(
                    js_stdlib_has_active_handles(),
                    0,
                    "no stdin listener and no other source: the loop must be free to exit"
                );
                crate::os::test_set_stdin_data_listener(Some(0x1234));
                assert_eq!(
                    js_stdlib_has_active_handles(),
                    1,
                    "a live runtime-local stdin listener must keep the event loop alive \
                     even when perry-stdlib is not linked (#9416)"
                );
                crate::os::test_set_stdin_data_listener(None);
                assert_eq!(
                    js_stdlib_has_active_handles(),
                    0,
                    "removing the listener must release the loop again"
                );
            });
        }

        static HAS_ACTIVE_FLAG: AtomicI32 = AtomicI32::new(0);

        #[cfg(not(target_arch = "wasm32"))]
        #[test]
        fn agent_driver_reference_keeps_the_generated_loop_alive_without_an_extension_map() {
            crate::test_isolation::in_own_process(|| {
                std::thread::spawn(|| {
                    let agent = crate::agent::enter_worker_agent();
                    assert_eq!(js_stdlib_has_active_handles(), 0);
                    let handle = crate::event_pump::with_net_driver(|driver| {
                        driver
                            .tcp_listen("127.0.0.1:0".parse().unwrap(), &Default::default())
                            .unwrap()
                    })
                    .expect("a JS agent must own its driver");
                    assert_eq!(
                        js_stdlib_has_active_handles(),
                        1,
                        "a referenced driver handle must keep the generated loop alive"
                    );
                    crate::event_pump::with_net_driver(|driver| {
                        driver.set_ref(handle, false).unwrap()
                    });
                    assert_eq!(js_stdlib_has_active_handles(), 0);
                    crate::event_pump::with_net_driver(|driver| {
                        driver.set_ref(handle, true).unwrap()
                    });
                    assert_eq!(js_stdlib_has_active_handles(), 1);
                    crate::agent::retire_agent(agent);
                    assert_eq!(js_stdlib_has_active_handles(), 0);
                })
                .join()
                .unwrap();
            });
        }

        extern "C" fn flag_has_active() -> i32 {
            HAS_ACTIVE_FLAG.load(AtomicOrdering::SeqCst)
        }

        /// #9591: an armed runtime has-active slot keeps the loop alive
        /// exactly while its callback reports live work — the fs.watch
        /// backend's liveness reaches the generated event loop through
        /// this slot, not through a timer.
        #[test]
        fn runtime_has_active_slot_gates_the_loop() {
            crate::test_isolation::in_own_process(|| {
                crate::os::test_set_stdin_data_listener(None);
                register_runtime_has_active(RUNTIME_HAS_ACTIVE_SLOTS - 1, flag_has_active);
                HAS_ACTIVE_FLAG.store(0, AtomicOrdering::SeqCst);
                assert_eq!(
                    js_stdlib_has_active_handles(),
                    0,
                    "an armed slot reporting 0 must not pin the loop"
                );
                HAS_ACTIVE_FLAG.store(1, AtomicOrdering::SeqCst);
                assert_eq!(
                    js_stdlib_has_active_handles(),
                    1,
                    "an armed slot reporting live work must keep the loop alive"
                );
                HAS_ACTIVE_FLAG.store(0, AtomicOrdering::SeqCst);
                assert_eq!(
                    js_stdlib_has_active_handles(),
                    0,
                    "the loop is released again once the work is gone"
                );
                // Out-of-range slots are ignored, never a panic.
                register_runtime_has_active(RUNTIME_HAS_ACTIVE_SLOTS, flag_has_active);
            });
        }

        #[test]
        fn aux_pump_registration_is_idempotent() {
            // Registering the same fn pointer repeatedly stores it once,
            // so the in-tree compile-time arm calling the same function
            // can't multiply the per-tick drain count.
            js_register_aux_pump(counting_pump);
            js_register_aux_pump(counting_pump);
            js_register_aux_pump(counting_pump);
            let before = PUMP_CALLS.load(AtomicOrdering::SeqCst);
            run_aux_pumps();
            let after = PUMP_CALLS.load(AtomicOrdering::SeqCst);
            assert_eq!(
                after - before,
                1,
                "counting_pump must be invoked exactly once per run_aux_pumps despite triple registration"
            );
        }

        static AUX_ACTIVE_FLAG: AtomicI32 = AtomicI32::new(0);
        extern "C" fn aux_flag_has_active() -> i32 {
            AUX_ACTIVE_FLAG.load(AtomicOrdering::SeqCst)
        }

        #[test]
        fn aux_has_active_registration_is_idempotent_and_queryable() {
            js_register_aux_has_active(aux_flag_has_active);
            js_register_aux_has_active(aux_flag_has_active);
            AUX_ACTIVE_FLAG.store(0, AtomicOrdering::SeqCst);
            assert_eq!(
                js_aux_has_active(),
                0,
                "an idle registered extension must not pin the event loop"
            );
            AUX_ACTIVE_FLAG.store(1, AtomicOrdering::SeqCst);
            assert_eq!(
                js_aux_has_active(),
                1,
                "a live registered extension must keep the event loop alive"
            );
            AUX_ACTIVE_FLAG.store(0, AtomicOrdering::SeqCst);
            assert_eq!(
                js_aux_has_active(),
                0,
                "the contributor must release the loop when it becomes idle"
            );
        }
    }
}

// Module init guard for preventing circular dependency stack overflow.
// Uses a simple bitset in the runtime so the compiler cannot optimize it away.
mod init_guard {
    use std::sync::atomic::{AtomicU8, Ordering};

    // Support up to 2048 modules (256 bytes). Each bit = one module.
    const GUARD_BYTES: usize = 256;
    static INIT_GUARD: [AtomicU8; GUARD_BYTES] = {
        const ZERO: AtomicU8 = AtomicU8::new(0);
        [ZERO; GUARD_BYTES]
    };

    /// Check and set the init guard for a module. Returns 1 if already set (skip init),
    /// 0 if not set (proceed with init). The guard is set atomically.
    #[unsafe(no_mangle)]
    pub extern "C" fn perry_init_guard_check_and_set(module_id: u64) -> i32 {
        let byte_idx = (module_id as usize) / 8;
        let bit_idx = (module_id as usize) % 8;
        if byte_idx >= GUARD_BYTES {
            return 0; // Out of range, don't guard
        }
        let mask = 1u8 << bit_idx;
        let prev = INIT_GUARD[byte_idx].fetch_or(mask, Ordering::SeqCst);
        if prev & mask != 0 { 1 } else { 0 }
    }
}

/// Lightweight runtime init for widget extensions.
/// Sets up GC, arena, and string interning without starting tokio or the full async runtime.
/// Called from generated Swift/Kotlin glue before invoking the native provider function.
#[unsafe(no_mangle)]
pub extern "C" fn perry_runtime_widget_init() {
    gc::js_gc_init();

    // Install early panic hook so we capture panics that happen before App()
    std::panic::set_hook(Box::new(|info| {
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic".to_string()
        };
        let location = if let Some(loc) = info.location() {
            format!(" at {}:{}", loc.file(), loc.line())
        } else {
            String::new()
        };
        let full = format!("PERRY PANIC: {}{}\n", msg, location);
        // Write to stderr (may not be visible on iOS)
        eprintln!("{}", full);
        // Write to a file in the app's Documents directory
        if let Ok(home) = crate::agent_state::env::std_var("HOME") {
            let path = format!("{}/Documents/perry-crash.log", home);
            let _ = std::fs::write(&path, full.as_bytes());
        }
        // Also try the tmp directory (always writable on iOS)
        let _ = std::fs::write("/tmp/perry-crash.log", full.as_bytes());
    }));
}

#[cfg(test)]
mod hot_text;

mod source_read_log;

pub mod proxy_hooks;

pub mod url_hooks;

pub mod async_hook_slots;

mod fs_hook_slots;
mod io_error;

mod thread_hook_slots;

mod calendar;
mod clock;
pub mod date_hook_slots;
mod date_layout;

mod perf_clock;
mod perf_hook_slots;

pub mod event_emitter_error;
mod os_hook_slots;
mod process_startup;

mod messaging_hook_slots;

mod wasi_hook_slots;

pub mod event_target_hook_slots;

mod byte_cell_support;
pub mod typedarray_hook_slots;

mod builtin_value_support;
mod bun_hook_slots;

mod node_test_hook_slots;

#[path = "temporal/hooked.rs"]
pub mod temporal_hook_slots;
mod temporal_layout;

#[cfg(any(not(target_arch = "wasm32"), target_os = "wasi"))]
mod dgram_registry_owner;

mod wasm_hook_slots;

mod segmenter_hook_roots;

mod native_finalizer_hook;

mod string_combining_class;

mod diagnostic_report_roots;

mod dyn_eval_hook_roots;
mod interp_proto_guard;

pub(crate) mod builtin_write_guard;
mod family_never;
pub(crate) mod proto_key_guard;

/// The native stack for a diagnostic report. std's `Backtrace` has no
/// symbolizer in this workspace's std on unix (`.cargo/config.toml`), so it
/// prints `<unknown>` for every frame there, and its capture and formatting
/// code is linked into every program.
#[cfg(unix)]
pub(crate) use error::native_stack as diagnostic_backtrace;

/// Windows: std symbolizes through dbghelp.
#[cfg(not(any(unix, target_family = "wasm")))]
#[inline(always)]
pub(crate) fn diagnostic_backtrace() -> std::backtrace::Backtrace {
    std::backtrace::Backtrace::force_capture()
}

/// wasm32 has no unwinder; this is the text std prints for a backtrace it
/// cannot capture.
#[cfg(target_family = "wasm")]
pub(crate) fn diagnostic_backtrace() -> &'static str {
    "unsupported backtrace"
}
pub mod snap_census;

#[cfg_attr(
    not(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")),
    allow(unused_imports)
)]
mod snap_image;
// CTEVAL runner half: `js_cteval_enter` / `js_cteval_cut` (compile-time
// evaluation of pure module inits, `PERRY_CTEVAL`).
pub mod cteval;
// CTEVAL dispatch gate: `__wrap_<entry>` for every `cteval!(dispatch)` entry,
// reached only from a runner link that passes `--wrap` (zero cost elsewhere).
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
mod cteval_gate;
