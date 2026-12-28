//! The runtime's own mutable root scanners as one link-time constant table
//! (R-STATIC-BAND S4.7).
//!
//! `gc_init` used to push these entries (65 in the default build) one by one
//! into the thread's scanner list, on every start and on every thread. The
//! list now holds a prefix of this table instead
//! (`roots::MutableRootScannerList`): `gc_init` makes the table present segment
//! by segment, stopping at each conditional registration (an installed hook's
//! or a feature slot's scanner), so those and every later registration keep
//! their exact place in the collector's order.
//!
//! Segments are in `gc_init`'s former registration order, split at those
//! conditional points (H1..H7). Names are the scanner paths, as `reg_scanner!`
//! derived them (`gc/scanner_profile.rs`).

use super::roots::{MUTABLE_ROOT_SCANNERS, MutableRootScannerEntry, MutableRootScannerSource};
use super::*;

macro_rules! entry {
    ($scanner:expr_2021 $(,)?) => {
        MutableRootScannerEntry {
            scanner: $scanner,
            source: MutableRootScannerSource::RuntimeMutableScanner,
            budgeted_scanner: None,
            budgeted_state_factory: None,
            name: stringify!($scanner),
        }
    };
}

macro_rules! budgeted {
    ($scanner:expr_2021, $step:expr_2021, $state:expr_2021, $source:expr_2021 $(,)?) => {
        MutableRootScannerEntry {
            scanner: $scanner,
            source: $source,
            budgeted_scanner: Some($step),
            budgeted_state_factory: Some($state),
            name: stringify!($scanner),
        }
    };
}

const S0A: &[MutableRootScannerEntry] = &[
    budgeted!(
        scan_runtime_handle_roots_mut,
        scan_runtime_handle_roots_mut_step,
        new_runtime_handle_root_scan_state,
        MutableRootScannerSource::RuntimeHandles
    ),
    // #6951: expression temporaries generated code is holding in SSA registers
    // across a collection point. Same standing as the shadow stack — a precise
    // mutable root that is marked AND rewritten — and, like the shadow stack,
    // load-bearing the moment the conservative native-stack scan is off.
    budgeted!(
        scan_temp_roots_mut,
        scan_temp_roots_mut_step,
        new_temp_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ),
    entry!(crate::promise::scan_native_async_completion_roots_mut),
    // Runtime path-module exports and cached initialization errors live in a
    // per-heap Rust registry, so moving GC must mark and rewrite them.
    entry!(crate::module_require::scan_module_path_roots_mut),
    // #10735: the shared CJS "main module" (`require.main` / Node's
    // `process.mainModule`) is a raw heap pointer cached in a thread-local
    // outside any shadow frame — a moving collection must mark and rewrite
    // it like any other mutable root.
    entry!(crate::module_require::scan_cjs_main_module_root_mut),
    budgeted!(
        promise_mutable_root_scanner,
        crate::promise::scan_promise_roots_mut_step,
        crate::promise::new_promise_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ),
    budgeted!(
        timer_mutable_root_scanner,
        crate::timer::scan_timer_roots_mut_step,
        crate::timer::new_timer_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ),
    // #8067: the descriptor table is weak. Live-object layout scans trace its
    // ordered-keys slot; this scanner only follows existing forwarding records
    // for descriptors and the pointer-keyed slot accelerator after evacuation.
    // The same scanner visits the records' [[Prototype]] identity words
    // (object::shapes_prototype): one registration for every heap word a
    // shape record holds (#12313).
    entry!(crate::object::shapes::scan_shape_table_rekey_mut),
    // Object/string-valued `err.<prop> = v` user props live as raw bits in
    entry!(exception_mutable_root_scanner),
    entry!(async_context_mutable_root_scanner),
];
const S1A: &[MutableRootScannerEntry] = &[
    entry!(shape_cache_mutable_root_scanner),
    entry!(crate::regex::scan_last_exec_groups_root_mut),
    // #7211: the eight interned `typeof` result strings, and JSON.rawJSON's
    // interned `"rawJSON"` key. Both are thread-local caches of a RAW
    // `StringHeader*` allocated in the nursery and referenced by nothing else,
    // so before this registration the FIRST minor collection sweeps or
    // evacuates them and the cached pointer names abandoned memory forever
    // after. Not a timing-dependent stale register: a permanently wrong cache,
    // which is why `sfw-registry --help` under a
    // `PERRY_GC_MOVING_LOOP_POLLS=1` build failed 10/10 rather than
    // intermittently, and why the from-space reporter blamed
    // `retired_by_minor=#0`.
    entry!(crate::builtins::arithmetic::scan_typeof_string_roots_mut),
    // #6981: the memoized `Array.prototype` / `Object.prototype` addresses in
    // `array::indexing`. Raw addresses of movable objects — a relocating cycle
    // that does not rewrite them leaves the hole/OOB read fallback comparing a
    // stale address against a forwarding-resolved receiver, which defeats its
    // own self-recursion guard and drives the mutator into unbounded recursion.
    entry!(crate::array::scan_prototype_addr_cache_roots_mut),
    entry!(crate::agent_ptrs::scan_intrinsic_proto_roots_mut),
    // #6763: inherited-property resolution retains an owner while an accessor
    // or Proxy trap can re-enter after moving GC. Rewrite that temporary
    // identity so malformed prototype cycles remain bounded.
    entry!(crate::object::prototype_chain::scan_prototype_resolution_stack_roots_mut),
    entry!(crate::v8::scan_v8_promise_hook_roots_mut),
    entry!(transition_cache_mutable_root_scanner),
    entry!(crate::object::scan_object_cache_roots_mut),
    // bun:ffi (#6562): the cached FFIType enum object.
    entry!(crate::bun_ffi::scan_bun_ffi_roots_mut),
];
const S2A: &[MutableRootScannerEntry] = &[
    budgeted!(
        crate::object::scan_class_side_table_roots_mut,
        crate::object::scan_class_side_table_roots_mut_step,
        crate::object::new_class_side_table_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ),
    // Issue #1813: the dispatch-binding cells (`new.target`, the one-shot
    // static-`this` override, the static private-owner stack) hold a live heap
    // value across a call body. A moving GC triggered from inside that body
    // (e.g. @perryts/mysql Pool.acquire → handshake → nativeScramble under
    // concurrent load, when the implicit-`this` cell still existed) must
    // rewrite them, or the body's next read derefs a relocated value.
    entry!(crate::object::scan_dispatch_binding_roots_mut),
    // Fresh class evaluations are lexical environments, not merely template
    // class ids. Method dispatch keeps the active evaluation here so private
    // accesses remain exact across `.call`/`.apply`; root and rewrite those
    // class objects while a moving collection runs inside the method body.
    entry!(crate::object::scan_private_lexical_brand_roots_mut),
    // Connected inspector sessions are retained only by the inspector's
    // thread-local registry while they receive protocol notifications.
    entry!(crate::node_inspector::scan_inspector_roots_mut),
    // Issue #1790 (epic #1785 class-object dispatch / design #1772): the class
    // static-inheritance side-tables CLASS_PROTOTYPE_OBJECTS and
    // CLASS_PARENT_CLOSURES hold the heap parent (`class Sub extends make(...)`
    // / `extends Context.Tag(..)()`) as a raw `usize` pointer. Root + rewrite
    // them so a parent reachable only through the table survives collection and
    // its address is fixed up after a copying-nursery / evacuation move,
    // keeping `Sub.ast` and inherited static methods resolvable.
    entry!(crate::object::scan_class_inheritance_roots_mut),
    // #1934: live `child_process.spawn` ChildProcess objects are reachable only
    // from the reactor's registry (the event loop holds no JSValue root for a
    // fire-and-forget spawn). Scan + rewrite them so a GC between ticks doesn't
    // reclaim the object whose `data`/`exit` handlers are still pending.
    entry!(crate::child_process::reactor::cp_reactor_scan_roots_mut),
];
#[cfg(any(unix, windows))]
const S2B: &[MutableRootScannerEntry] = &[
    // #6563: live node-pty IPty objects are likewise reachable only from the
    // pty reactor's registry while their onData/onExit handlers are pending.
    entry!(crate::pty::reactor::pty_reactor_scan_roots_mut),
];
#[cfg(not(any(unix, windows)))]
const S2B: &[MutableRootScannerEntry] = &[];
const S2C: &[MutableRootScannerEntry] = &[
    // #4911: a bound node:dgram socket is reachable only from the dgram
    // reactor's registry while its recv thread runs; scan + rewrite it so a GC
    // between ticks doesn't reclaim the object whose `message` handlers fire.
    entry!(crate::string::scan_utf16_index_roots_mut),
];
const S3A: &[MutableRootScannerEntry] = &[
    entry!(small_int_cache_mutable_root_scanner),
    entry!(concat_memo_mutable_root_scanner),
    // A pinned object is a root: its holder is an external reference the
    // collector cannot see. Found through the block / malloc-registry pin
    // summaries the pin setters maintain (gc/pin.rs, arena/pinned.rs).
    entry!(pin::scan_pinned_object_roots_mut),
    entry!(crate::buffer::pool::scan_pool_roots_mut),
    entry!(crate::string::trim_cache::scan_trim_cache_roots_mut),
    entry!(crate::builtins::scan_console_log_singleton_roots_mut),
    entry!(crate::builtins::scan_inspect_runs_mut),
];
const S4A: &[MutableRootScannerEntry] = &[
    entry!(crate::weakref::scan_pending_finalization_jobs_roots_mut),
    // #6182: keep the weak-holder registry's stored holder ADDRESSES current
    // across evacuation. Metadata-only (non-rooting) — it rewrites forwarded
    // addresses in rewrite phases and emits nothing during mark, so it never
    // keeps a dead holder alive. Copied-minor liveness/prune is driven by
    // `process_weak_targets_from_registry`; this covers full-cycle currency.
    entry!(crate::weakref::scan_weak_holders_roots_mut),
    entry!(crate::string::scan_property_atoms),
    entry!(ephemeron::scan_ephemeron_seeds_roots_mut),
    // Issue #841: GC roots for the per-(submodule, export) function
    // singletons + per-submodule namespace stub objects allocated by
    // `node_submodules.rs`. Without this scanner the next GC cycle
    // after first import-binding use would reclaim the singletons
    // (nothing else holds them — they live for the program's lifetime
    // via codegen `getter` calls, not via a user-visible JSValue root).
    entry!(crate::node_submodules::scan_node_submodule_singleton_roots_mut),
    // Iter-result scratch slot — the async-step fast path stows the
    // generator's most recent yield value here; it stays live until
    // the step driver reads it back.
    entry!(crate::promise::scan_iter_result_root_mut),
    // Async-step thunk single-slot cache (build_async_step_thunks).
    entry!(crate::promise::scan_async_step_thunk_cache_mut),
    // Closure singleton caches. Captured-closure cache keys mirror closure
    // capture heap words, so copied-minor must rewrite them after moving
    // captured young values or future cache hits miss on stale addresses.
    entry!(crate::closure::scan_singleton_closure_roots_mut),
    // #8393: built-in prototype methods carry per-closure identity metadata
    // keyed by their raw heap address. Copying minor GC moves those closures;
    // keep the weak metadata keys aligned with the forwarded addresses so
    // value-called methods still reach the prototype dispatch tower.
    // Native-module callable export singletons and process stdio stream
    // singletons store heap pointers in TLS caches; keep them live and rewrite
    // them if a copying collection moves their backing allocations.
    entry!(crate::object::scan_native_callable_export_roots_mut),
    entry!(crate::object::scan_class_capture_value_roots_mut),
    entry!(crate::object::scan_class_env_roots_mut),
    entry!(crate::node_vm::scan_vm_roots_mut),
];
const S5A: &[MutableRootScannerEntry] = &[
    entry!(crate::tls::scan_tls_roots_mut),
    entry!(crate::process::scan_process_finalization_roots_mut),
    entry!(crate::process::scan_process_module_loader_roots_mut),
    // #7231: the materialize-once `process.*` caches. Each is a thread-local
    // cell holding a NURSERY-allocated object that nothing else refers to —
    // `process.env` / `.permission` / `.report` are getter CALLS, not fields
    // of the `process` object, so the cache is the whole reference graph.
    // `scan_process_finalization_roots_mut` above is the identical idiom and
    // was already registered; these three were an omission, not a design.
    // `CACHED_ENV` is the load-bearing one: `process.env` is touched by nearly
    // every real Node program, and every `process.env.X = v` after the first
    // collection wrote through a dangling pointer.
    entry!(crate::process::scan_process_env_cache_roots_mut),
    entry!(crate::process::argv_once::scan_process_argv_roots_mut),
    entry!(crate::process::scan_permission_cache_roots_mut),
];
const S6A: &[MutableRootScannerEntry] = &[
    // #7231: the raw `Error` constructor address behind
    // `Error.prepareStackTrace`. The closure is reachable through `globalThis`
    // so it is not swept, but this duplicate lives outside the object graph
    // and goes stale on a move.
    entry!(crate::object::scan_error_constructor_root_mut),
    // #7231: native callback slots that bypass their rooted sibling
    // structures. `RESIZE_CALLBACK` bypasses the EventEmitter listener array;
    // `FRAME_CALLBACKS` is rooted only transiently by a `RuntimeHandleScope`
    // during registration; `INPUT_HANDLER` holds the `useInput` arrow, which
    // in idiomatic inline form has no other reference at all.
    entry!(crate::tty::scan_tty_resize_callback_root_mut),
    entry!(crate::frame::scan_frame_callback_roots_mut),
    entry!(crate::tui::input::scan_tui_input_handler_root_mut),
    // #7231: three in-flight cells that hold a NaN-boxed heap value across a
    // window in which user code can run. Each is a second copy of a value
    // whose original is rooted elsewhere, or the only copy for the length of
    // the window; both shapes are the #7226 `prev_this` family. Rooting the
    // CELL is the half a scanner can close — the displaced value each
    // save/restore idiom parks in a bare Rust local is noted at each
    // declaration and needs `RuntimeHandleScope` plumbing, not a scanner.
    entry!(crate::object::scan_current_new_target_root_mut),
    entry!(crate::object::scan_accessor_receiver_override_root_mut),
    entry!(crate::object::scan_pending_fetch_signal_root_mut),
    // #6077: keep promises tracked for an unhandled rejection alive + address-
    // stable until reported, so the program-end report is not a stale/UAF read.
    entry!(crate::promise::scan_unhandled_rejection_roots_mut),
];
#[cfg(feature = "full")]
const S7A: &[MutableRootScannerEntry] = &[entry!(crate::plugin::scan_plugin_roots_mut)];
#[cfg(not(feature = "full"))]
const S7A: &[MutableRootScannerEntry] = &[];
const S7B: &[MutableRootScannerEntry] = &[
    entry!(crate::geisterhand_registry::scan_geisterhand_roots_mut),
    entry!(crate::ui_text_registry::scan_ui_text_registry_roots_mut),
    entry!(crate::tools::scan_tool_roots_mut),
    // perry/tui hook + state slot pools — they store raw NaN-boxed
    // value bits but the GC has no other way to know which slots hold
    // heap pointers (arrays/objects/strings stashed via setState /
    // useState / useRef). #679 follow-up: pre-fix, an Enter-press in
    // the perry-code demo stored a freshly-concat'd messages array,
    // the next allocation triggered minor GC, and the array was
    // reclaimed because nothing else held it — `messages.map(…)` on
    // the stale pointer produced an empty render.
    budgeted!(
        crate::tui::hooks::scan_hook_slot_roots_mut,
        crate::tui::hooks::scan_hook_slot_roots_mut_step,
        crate::tui::hooks::new_hook_slot_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ),
    budgeted!(
        crate::tui::state::scan_state_slot_roots_mut,
        crate::tui::state::scan_state_slot_roots_mut_step,
        crate::tui::state::new_state_slot_root_scan_state,
        MutableRootScannerSource::RuntimeMutableScanner
    ),
];
#[cfg(feature = "ohos-napi")]
const S7C: &[MutableRootScannerEntry] = &[entry!(
    crate::arkts_callbacks::arkts_callbacks_root_scanner_mut
)];
#[cfg(not(feature = "ohos-napi"))]
const S7C: &[MutableRootScannerEntry] = &[];

/// Every segment, in collector order.
const SEGMENTS: &[&[MutableRootScannerEntry]] =
    &[S0A, S1A, S2A, S2B, S2C, S3A, S4A, S5A, S6A, S7A, S7B, S7C];

/// Table length before each conditional registration point of `gc_init`.
/// H1: async_hooks roots. H2: Node-API / wasm / dgram / node:test feature
/// slots. H3: segmenter roots. H4: os + event_target hook roots. H5: dyn-eval
/// roots. H6: diagnostic-report roots. H7: perf hook + fs roots.
pub(super) const H1: usize = S0A.len();
pub(super) const H2: usize = H1 + S1A.len();
pub(super) const H3: usize = H2 + S2A.len() + S2B.len() + S2C.len();
pub(super) const H4: usize = H3 + S3A.len();
pub(super) const H5: usize = H4 + S4A.len();
pub(super) const H6: usize = H5 + S5A.len();
pub(super) const H7: usize = H6 + S6A.len();
pub(super) const RUNTIME_ROOT_SCANNER_COUNT: usize = H7 + S7A.len() + S7B.len() + S7C.len();

const fn concat_segments<const N: usize>(
    segments: &[&[MutableRootScannerEntry]],
) -> [MutableRootScannerEntry; N] {
    let mut out = [segments[0][0]; N];
    let mut filled = 0;
    let mut segment = 0;
    while segment < segments.len() {
        let entries = segments[segment];
        let mut index = 0;
        while index < entries.len() {
            out[filled] = entries[index];
            filled += 1;
            index += 1;
        }
        segment += 1;
    }
    assert!(filled == N, "runtime root scanner table length");
    out
}

/// The runtime's own mutable root scanners, in collector order.
pub(super) static RUNTIME_ROOT_SCANNERS: [MutableRootScannerEntry; RUNTIME_ROOT_SCANNER_COUNT] =
    concat_segments(SEGMENTS);

/// The scanners whose tables hold only objects, functions and the names of
/// their fields: a program that holds none (`object_value_doors`) leaves them
/// empty. A scanner missing here is run by every program.
#[cfg(target_family = "wasm")]
const OBJECT_SCANNERS: &[&str] = &[
    "crate::promise::scan_native_async_completion_roots_mut",
    "crate::module_require::scan_cjs_main_module_root_mut",
    "promise_mutable_root_scanner",
    "timer_mutable_root_scanner",
    "crate::object::shapes::scan_shape_table_rekey_mut",
    "async_context_mutable_root_scanner",
    "shape_cache_mutable_root_scanner",
    "crate::regex::scan_last_exec_groups_root_mut",
    "crate::array::scan_prototype_addr_cache_roots_mut",
    "crate::object::prototype_chain::scan_prototype_resolution_stack_roots_mut",
    "crate::v8::scan_v8_promise_hook_roots_mut",
    "transition_cache_mutable_root_scanner",
    "crate::object::scan_object_cache_roots_mut",
    "crate::bun_ffi::scan_bun_ffi_roots_mut",
    "crate::object::scan_class_side_table_roots_mut",
    "crate::object::scan_dispatch_binding_roots_mut",
    "crate::object::scan_private_lexical_brand_roots_mut",
    "crate::node_inspector::scan_inspector_roots_mut",
    "crate::object::scan_class_inheritance_roots_mut",
    "crate::child_process::reactor::cp_reactor_scan_roots_mut",
    "crate::buffer::pool::scan_pool_roots_mut",
    "crate::builtins::scan_console_log_singleton_roots_mut",
    "crate::builtins::scan_inspect_runs_mut",
    "crate::weakref::scan_pending_finalization_jobs_roots_mut",
    "crate::weakref::scan_weak_holders_roots_mut",
    "ephemeron::scan_ephemeron_seeds_roots_mut",
    "crate::node_submodules::scan_node_submodule_singleton_roots_mut",
    "crate::promise::scan_iter_result_root_mut",
    "crate::promise::scan_async_step_thunk_cache_mut",
    "crate::closure::scan_singleton_closure_roots_mut",
    "crate::object::scan_native_callable_export_roots_mut",
    "crate::object::scan_class_capture_value_roots_mut",
    "crate::object::scan_class_env_roots_mut",
    "crate::node_vm::scan_vm_roots_mut",
    "crate::tls::scan_tls_roots_mut",
    "crate::process::scan_process_finalization_roots_mut",
    "crate::process::scan_process_module_loader_roots_mut",
    "crate::process::scan_process_env_cache_roots_mut",
    "crate::process::argv_once::scan_process_argv_roots_mut",
    "crate::process::scan_permission_cache_roots_mut",
    "crate::object::scan_error_constructor_root_mut",
    "crate::tty::scan_tty_resize_callback_root_mut",
    "crate::frame::scan_frame_callback_roots_mut",
    "crate::tui::input::scan_tui_input_handler_root_mut",
    "crate::object::scan_current_new_target_root_mut",
    "crate::object::scan_accessor_receiver_override_root_mut",
    "crate::object::scan_pending_fetch_signal_root_mut",
    "crate::promise::scan_unhandled_rejection_roots_mut",
    "crate::geisterhand_registry::scan_geisterhand_roots_mut",
    "crate::ui_text_registry::scan_ui_text_registry_roots_mut",
    "crate::tools::scan_tool_roots_mut",
    "crate::tui::hooks::scan_hook_slot_roots_mut",
    "crate::tui::state::scan_state_slot_roots_mut",
];

#[cfg(target_family = "wasm")]
pub(super) const fn same_name(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut index = 0;
    while index < a.len() {
        if a[index] != b[index] {
            return false;
        }
        index += 1;
    }
    true
}

#[cfg(target_family = "wasm")]
fn no_roots(_: &mut RuntimeRootVisitor<'_>) {}

/// [`RUNTIME_ROOT_SCANNERS`] with [`no_roots`] in the place of every object
/// scanner. The positions are the same, so the scanners registered between two
/// segments keep theirs when [`install_object_scanners`] swaps the tables.
#[cfg(target_family = "wasm")]
static CORE_ROOT_SCANNERS: [MutableRootScannerEntry; RUNTIME_ROOT_SCANNER_COUNT] = {
    let mut table: [MutableRootScannerEntry; RUNTIME_ROOT_SCANNER_COUNT] =
        concat_segments(SEGMENTS);
    let mut object = 0;
    while object < OBJECT_SCANNERS.len() {
        let mut index = 0;
        while !same_name(
            table[index].name.as_bytes(),
            OBJECT_SCANNERS[object].as_bytes(),
        ) {
            index += 1;
        }
        table[index] = entry!(no_roots);
        object += 1;
    }
    table
};

#[cfg(target_family = "wasm")]
use CORE_ROOT_SCANNERS as STARTUP_ROOT_SCANNERS;
#[cfg(not(target_family = "wasm"))]
use RUNTIME_ROOT_SCANNERS as STARTUP_ROOT_SCANNERS;

/// Run the object scanners from now on. The feature installer calls it at the
/// end of start-up, before the program makes a value.
#[cfg(target_family = "wasm")]
pub(super) fn install_object_scanners() {
    MUTABLE_ROOT_SCANNERS.with(|scanners| {
        scanners
            .borrow_mut()
            .replace_runtime_table(&RUNTIME_ROOT_SCANNERS);
    });
}

/// Make the first `len` runtime table entries present in this thread's scanner
/// list. Scanners registered afterwards follow them.
pub(super) fn install_runtime_root_scanners_through(len: usize) {
    MUTABLE_ROOT_SCANNERS.with(|scanners| {
        scanners
            .borrow_mut()
            .install_runtime_through(&STARTUP_ROOT_SCANNERS, len);
    });
}
