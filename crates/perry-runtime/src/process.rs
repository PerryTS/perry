//! Process module - provides access to environment and process information
//!
//! The bulk of the `process.*` / `node:module` runtime surface lives in topical
//! sub-modules (see the `mod` declarations below); this trunk keeps the shared
//! NaN-box/string/object construction helpers, the process-wide thread-local
//! and static state, the metadata-property dispatcher, and the re-exports that
//! preserve the existing `crate::process::*` call paths.

use crate::string::{StringHeader, js_string_from_bytes};
use crate::value::JSValue;
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) mod argv_once;
mod attributes;
mod credentials;
mod env_cache;
mod env_misc;
mod environment;
#[cfg(test)]
mod environment_tests;
mod exec_env;
mod metadata_values;
#[cfg(test)]
pub(crate) use env_misc::run_process_exit_sequence;
pub(crate) use env_misc::{
    exit_after_current_thread_collection_teardown, exit_without_exit_listeners,
    memory_usage_rss_info, process_env_delete_field, process_env_get_field, process_env_has_field,
    process_env_set_field, process_env_takes_store, refresh_process_env, refuse_env_integrity,
    refuse_env_symbol, run_fatal_exit_sequence, scan_process_env_cache_roots_mut,
};
pub(crate) mod finalization;
pub(crate) mod ipc;
mod ipc_bootstrap;
mod ipc_hooks;
pub use ipc_hooks::{js_process_ipc_drain, js_process_ipc_has_active};
mod node_module;
mod permission;
pub(crate) mod report;
pub(crate) mod worker_restrictions;
pub use credentials::{
    js_process_getegid, js_process_geteuid, js_process_getgid, js_process_getgroups,
    js_process_getuid, js_process_initgroups, js_process_setegid, js_process_seteuid,
    js_process_setgid, js_process_setgroups, js_process_setuid,
};
pub(crate) use ipc::*;
pub use worker_restrictions::WorkerProcessState;

/// Native child launches retain raw OS inheritance unless the agent owns a
/// private backing. Cloning releases its lock before option coercion or GC.
pub(crate) fn private_environment_snapshot() -> Option<Vec<(String, String)>> {
    match environment::current() {
        environment::Environment::Os => None,
        private => Some(private.entries()),
    }
}

/// Another number after each write to an environment block.
pub(crate) fn environment_generation() -> u64 {
    env_cache::generation()
}

/// Native code that can write to the environment itself is loaded: such a write
/// moves no [`environment_generation`].
pub(crate) fn environment_may_change_unseen() -> bool {
    env_cache::foreign_code()
}

pub(crate) fn effective_environment_var(name: &str) -> Option<String> {
    environment::get(name)
}

pub(crate) fn effective_environment_vars() -> Vec<(String, String)> {
    environment::current().entries()
}

pub(crate) fn set_effective_environment_var(name: &str, value: &str) {
    environment::set(name, value);
}

pub(crate) fn remove_effective_environment_var(name: &str) {
    environment::remove(name);
}

/// An embedded program's environment block (`agent_state`), or `None` to
/// return the image to the OS block.
pub(crate) fn install_image_environment(entries: Option<Vec<(String, String)>>) {
    environment::install_image(entries);
}

pub use env_cache::js_process_note_foreign_code;
pub(crate) use env_cache::note_foreign_code;
pub use env_cache::note_write as note_environment_write;
#[cfg(test)]
pub(crate) use env_cache::{test_keep as test_keep_env_read, test_kept as test_kept_env_read};

// ── env_misc re-exports (preserve `crate::process::*` paths) ────────────────
#[cfg(windows)]
pub(crate) use env_misc::end_process_now;
#[cfg(target_family = "wasm")]
pub(crate) use env_misc::run_exit_sequence_with_listeners;
pub use env_misc::{
    is_process_env_object, is_process_env_ptr, js_getenv, js_getenv_value, js_process_abort,
    js_process_active_resources_info, js_process_add_uncaught_exception_capture_callback,
    js_process_available_memory, js_process_binding, js_process_constrained_memory,
    js_process_cpu_usage, js_process_debug_end, js_process_debug_process, js_process_dlopen,
    js_process_emit_warning, js_process_env, js_process_exit, js_process_exit_code_get,
    js_process_exit_code_set, js_process_fatal_exception, js_process_get_active_handles,
    js_process_get_active_requests, js_process_has_uncaught_exception_capture_callback,
    js_process_internal_kill, js_process_linked_binding, js_process_memory_usage,
    js_process_open_stdin, js_process_pending_exit_code, js_process_raw_debug,
    js_process_really_exit, js_process_ref, js_process_run_exit_sequence,
    js_process_set_uncaught_exception_capture_callback, js_process_start_profiler_idle_notifier,
    js_process_stop_profiler_idle_notifier, js_process_thread_cpu_usage, js_process_tick_callback,
    js_process_unref, js_removeenv, js_setenv,
};
pub(crate) use env_misc::{note_env_replaced, replaced_env, set_environment, store_exit_code};

// ── exec_env / attributes re-exports (preserve `crate::process::*` paths) ───
pub use attributes::{
    js_process_resource_usage, js_process_set_title, js_process_title, js_process_umask,
    js_process_umask_set,
};
pub(crate) use exec_env::js_process_chdir_jsv;
pub use exec_env::{js_process_execve, js_process_load_env_file};

// ── finalization re-exports ─────────────────────────────────────────────────
pub use finalization::{
    js_process_run_finalization_before_exit, js_process_run_finalization_exit,
    scan_process_finalization_roots_mut,
};

// ── permission re-exports ───────────────────────────────────────────────────
pub(crate) use permission::{process_permission_enabled, scan_permission_cache_roots_mut};

// ── report re-exports ───────────────────────────────────────────────────────
pub(crate) use node_module::js_module_instance_require;
pub(crate) use report::scan_report_cache_roots_mut;

// ── node_module re-exports ──────────────────────────────────────────────────
pub use node_module::{
    js_module_builtin_modules, js_module_constants, js_module_dynamic_import_apply_hooks,
    js_module_enable_compile_cache, js_module_find_package_json, js_module_find_path,
    js_module_find_source_map, js_module_flush_compile_cache, js_module_get_compile_cache_dir,
    js_module_get_source_maps_support, js_module_init_paths, js_module_instance_load,
    js_module_is_builtin, js_module_load, js_module_module_new, js_module_node_module_paths,
    js_module_preload_modules, js_module_register, js_module_register_hooks,
    js_module_resolve_filename, js_module_resolve_lookup_paths, js_module_set_source_maps_support,
    js_module_source_map_new, js_module_strip_typescript_types, js_process_get_builtin_module,
    js_process_get_builtin_module_devirt, js_process_set_source_maps_enabled,
    js_process_source_maps_enabled, module_source_map_attach_constructor,
    scan_process_module_loader_roots_mut,
};

// ─────────────────────────────────────────────────────────────────────────────
// Shared NaN-box / construction helpers (used across the sub-modules above).
// ─────────────────────────────────────────────────────────────────────────────

pub(crate) fn bool_value(value: bool) -> f64 {
    f64::from_bits(if value {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    })
}

pub(crate) fn undefined_value() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

pub(crate) fn is_function_value(value: f64) -> bool {
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_pointer() {
        let ptr = jv.as_pointer::<u8>() as usize;
        if crate::closure::is_closure_ptr(ptr) {
            return true;
        }
    }
    crate::value::js_handle_is_function(value)
}

/// #6651: single source of truth for the RUNTIME dynamic builtin resolvers.
/// `process.getBuiltinModule(id)` and the `require` returned by
/// `module.createRequire(...)` derive their Node surface from
/// `module.builtinModules` (`MODULE_BUILTIN_MODULES`). Pi walls #3 (#6644,
/// `diagnostics_channel`) and #5 (#6651, `v8`) were both a module implemented
/// and statically importable but missing from one hand-copied allowlist. Perry
/// extensions are listed separately so resolving one cannot add it to Node's
/// public inventory. Two carve-outs apply:
///
/// - `_`-prefixed legacy internals (`_http_agent`, …): Node still serves
///   them, Perry has no implementation — they must keep failing with an
///   error that names the module, not resolve to a method-dead namespace.
/// - Scheme-only builtins (`node:sea`, `node:sqlite`, `node:test`, and
///   `node:test/reporters` — stored WITH the prefix, exactly as Node spells
///   them in `module.builtinModules`): resolve only when the caller wrote the
///   `node:` prefix. The bare spelling is an ordinary npm package name in
///   Node (`require('sqlite')` is `MODULE_NOT_FOUND`,
///   `getBuiltinModule('sqlite')` is `undefined`). Perry's scheme-only
///   extensions use the same resolver rule but live outside the public Node
///   inventory.
///
/// Takes the RAW specifier (either spelling); returns the prefixless name.
pub(crate) fn supported_builtin_module_name(specifier: &str) -> Option<&str> {
    let (name, had_node_prefix) = match specifier.strip_prefix("node:") {
        Some(stripped) => (stripped, true),
        None => (specifier, false),
    };
    if name.starts_with('_') {
        return None;
    }
    // A residual `node:` after one strip is a double-prefixed specifier
    // (`node:node:test`). Node rejects those; without this check the
    // stripped form matches the scheme-only entries (stored WITH their
    // prefix in MODULE_BUILTIN_MODULES) and a prefixed "prefixless" name
    // escapes to the value router.
    if name.starts_with("node:") {
        return None;
    }
    if MODULE_BUILTIN_MODULES.contains(&name)
        || (had_node_prefix
            && (MODULE_BUILTIN_MODULES.contains(&specifier)
                || PERRY_BUILTIN_MODULE_EXTENSIONS.contains(&specifier)))
    {
        return Some(name);
    }
    None
}

/// Builtin modules the dynamic resolvers must route through the
/// `node_submodules` registry (submodule-spec exports) instead of a
/// native-module namespace. These have no native-module dispatch bucket —
/// `js_create_native_module_namespace` would hand back a method-dead object.
/// The registry key differs from the module name (`/` → `_`).
pub(crate) fn builtin_submodule_key(module_name: &str) -> Option<&'static str> {
    match module_name {
        "diagnostics_channel" => Some("diagnostics_channel"),
        "fs/promises" => Some("fs_promises"),
        "readline/promises" => Some("readline_promises"),
        "stream/consumers" => Some("stream_consumers"),
        "stream/promises" => Some("stream_promises"),
        "stream/web" => Some("stream_web"),
        "test/reporters" => Some("test_reporters"),
        "timers/promises" => Some("timers_promises"),
        "trace_events" => Some("trace_events"),
        _ => None,
    }
}

/// Shared value resolver behind `process.getBuiltinModule` and createRequire's
/// `require` (#6651): submodule-spec modules resolve through the
/// `node_submodules` registry, everything else through the native-module
/// namespace (whose dispatch the caller's devirt entry armed via the
/// install-all hooks).
pub(crate) fn builtin_module_value(module_name: &str) -> f64 {
    if let Some(key) = builtin_submodule_key(module_name) {
        return crate::node_submodules::commonjs_value(key);
    }
    crate::object::native_module_get_builtin_module_value(module_name)
}

pub(crate) const MODULE_CJS_CLASS_ID: u32 = 0xC0_00_4D;

/// Perry-provided scheme-only modules which resolve like builtins but are not
/// part of Node 26's public `module.builtinModules` / `Module.isBuiltin()`
/// inventory.
pub(crate) const PERRY_BUILTIN_MODULE_EXTENSIONS: &[&str] = &["node:ffi"];

pub(crate) const MODULE_BUILTIN_MODULES: &[&str] = &[
    "_http_agent",
    "_http_client",
    "_http_common",
    "_http_incoming",
    "_http_outgoing",
    "_http_server",
    "_tls_common",
    "_tls_wrap",
    "assert",
    "assert/strict",
    "async_hooks",
    "buffer",
    "child_process",
    "cluster",
    "console",
    "constants",
    "crypto",
    "dgram",
    "diagnostics_channel",
    "dns",
    "dns/promises",
    "domain",
    "events",
    "fs",
    "fs/promises",
    "http",
    "http2",
    "https",
    "inspector",
    "inspector/promises",
    "module",
    "net",
    "os",
    "path",
    "path/posix",
    "path/win32",
    "perf_hooks",
    "process",
    "punycode",
    "querystring",
    "readline",
    "readline/promises",
    "repl",
    "stream",
    "stream/consumers",
    "stream/promises",
    "stream/web",
    "string_decoder",
    "sys",
    "timers",
    "timers/promises",
    "tls",
    "trace_events",
    "tty",
    "url",
    "util",
    "util/types",
    "v8",
    "vm",
    "wasi",
    "worker_threads",
    "zlib",
    "node:sea",
    "node:sqlite",
    "node:test",
    "node:test/reporters",
];

pub(crate) fn module_string_value(value: &str) -> f64 {
    let ptr = js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

pub(crate) fn module_object_value(obj: *mut crate::object::ObjectHeader) -> f64 {
    f64::from_bits(JSValue::object_ptr(obj as *mut u8).bits())
}

pub(crate) fn module_set_field(obj: *mut crate::object::ObjectHeader, name: &str, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let value = scope.root_nanbox_f64(value);
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    obj.with_mut_ptr(|obj: *mut crate::object::ObjectHeader| {
        crate::object::js_object_set_field_by_name(obj, key, value.get_nanbox_f64());
    });
}

/// `module_set_field` for an object still named only by its handle. Reading
/// the raw address at the call site would both trip the rooting ratchet and
/// order the read BEFORE any allocating argument expression; taking the handle
/// defers it until every argument has been evaluated.
pub(crate) fn module_set_field_rooted(
    handle: &crate::gc::RuntimeHandle<'_>,
    name: &str,
    value: f64,
) {
    handle.with_mut_ptr(|obj: *mut crate::object::ObjectHeader| module_set_field(obj, name, value));
}

#[derive(Clone, Copy)]
pub(crate) struct ModuleLoaderHookEntry {
    pub(crate) id: u64,
    pub(crate) resolve: f64,
    pub(crate) load: f64,
    pub(crate) active: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum ProcessFinalizationKind {
    Exit,
    BeforeExit,
}

#[derive(Clone, Copy)]
pub(crate) struct ProcessFinalizationEntry {
    pub(crate) obj: f64,
    pub(crate) callback: f64,
    pub(crate) kind: ProcessFinalizationKind,
}

#[derive(Clone)]
pub(crate) struct ProcessPermissionDrop {
    pub(crate) scope: String,
    pub(crate) reference: Option<String>,
}

thread_local! {
    pub(crate) static PROCESS_FINALIZATION_REGISTRY: RefCell<Vec<ProcessFinalizationEntry>> =
        const { RefCell::new(Vec::new()) };
    pub(crate) static PROCESS_FINALIZATION_BEFORE_EXIT_RAN: Cell<bool> = const { Cell::new(false) };
    pub(crate) static PROCESS_FINALIZATION_EXIT_RAN: Cell<bool> = const { Cell::new(false) };
    pub(crate) static PROCESS_FINALIZATION_OBJECT: Cell<f64> = const { Cell::new(0.0) };
    pub(crate) static PROCESS_FINALIZATION_BEFORE_EXIT_LISTENER:
        Cell<*const crate::closure::ClosureHeader> = const { Cell::new(std::ptr::null()) };
    pub(crate) static PROCESS_FINALIZATION_BEFORE_EXIT_LISTENER_INSTALLED: Cell<bool> =
        const { Cell::new(false) };
    pub(crate) static MODULE_LOADER_HOOKS: RefCell<Vec<ModuleLoaderHookEntry>> =
        const { RefCell::new(Vec::new()) };
    pub(crate) static MODULE_LOADER_HOOK_NEXT_ID: Cell<u64> = const { Cell::new(1) };
    pub(crate) static PROCESS_PERMISSION_DROPS: RefCell<Vec<ProcessPermissionDrop>> =
        const { RefCell::new(Vec::new()) };
    pub(crate) static MODULE_LOADER_NEXT_RESOLVE: Cell<*const crate::closure::ClosureHeader> =
        const { Cell::new(std::ptr::null()) };
    pub(crate) static MODULE_LOADER_NEXT_LOAD: Cell<*const crate::closure::ClosureHeader> =
        const { Cell::new(std::ptr::null()) };
}

/// A 1-parameter module function; `info` is its body's
/// (`fn_info!(thunk, 1; with_declared(1), with_length(length))`).
pub(crate) fn module_function1(
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
    length: u32,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 0);
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_mut_ptr(closure);
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::object::set_bound_native_closure_name(closure, name);
    });
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::object::set_builtin_closure_length(closure as usize, length);
    });
    closure.with_mut_ptr(|closure: *mut crate::closure::ClosureHeader| {
        crate::value::js_nanbox_pointer(closure as i64)
    })
}

/// A 2-parameter module function; `info` is its body's
/// (`fn_info!(thunk, 2; with_declared(2), with_length(length))`).
pub(crate) fn module_function2(
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
    length: u32,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 0);
    crate::object::set_bound_native_closure_name(closure, name);
    crate::object::set_builtin_closure_length(closure as usize, length);
    crate::value::js_nanbox_pointer(closure as i64)
}

/// A static module array: the empty birth (no element, scalar layout), or a
/// string array born with its pointer layout and filled in order.
pub(crate) fn module_array_value(items: &[&str]) -> f64 {
    if !items.is_empty() {
        return crate::array::realm_string_array(items, false);
    }
    let arr =
        crate::array::realm_array_alloc(0, perry_abi::realm_header::ArrayElements::Scalars, false);
    f64::from_bits(JSValue::array_ptr(arr).bits())
}

/// `module.builtinModules`: born from `MODULE_BUILTIN_MODULES` in its order,
/// then frozen.
pub(crate) fn module_builtin_modules_array() -> f64 {
    let value = crate::realm_decl! { birth crate::array::realm_string_array(MODULE_BUILTIN_MODULES, false); realm { "node:module.builtinModules", elements_source = MODULE_BUILTIN_MODULES, integrity = frozen } };
    crate::object::js_object_freeze(value);
    value
}

fn process_exec_argv_value() -> f64 {
    crate::effect!(host_read, argv);
    crate::snap_funnel!(ExecArgv);
    static EXEC_ARGV: OnceLock<Vec<String>> = OnceLock::new();
    let values = crate::once_init::get_or_init(&EXEC_ARGV, || {
        let raw = std::env::var("PERRY_PROCESS_EXEC_ARGV").unwrap_or_else(|_| "[]".to_string());
        unsafe { std::env::remove_var("PERRY_PROCESS_EXEC_ARGV") };
        env_cache::note_write();
        serde_json::from_str(&raw).unwrap_or_default()
    });
    crate::realm_decl! { birth crate::array::realm_string_array(&values.iter().map(String::as_str).collect::<Vec<_>>(), false); realm { process.execArgv, value = dynamic, elements = string; "node:process.execArgv", value = dynamic, elements = string; } }
}

pub(crate) fn module_set_value(items: &[&str]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let set = scope.root_raw_mut_ptr(crate::set::js_set_alloc(items.len() as u32));
    for item in items {
        let value = module_string_value(item);
        set.with_mut_ptr(|p| crate::set::js_set_add(p, value));
    }
    set.with_mut_ptr(|p: *mut crate::set::SetHeader| crate::value::js_nanbox_pointer(p as i64))
}

/// The process's arguments, decoded the way Node decodes them: every byte that
/// is not valid UTF-8 becomes U+FFFD (#9401).
///
/// `std::env::args()` PANICS on an argument that is not valid Unicode
/// (`library/std/src/env.rs`: `called Result::unwrap() on an Err value`), and
/// with `panic = "abort"` that is a SIGABRT with a raw Rust backtrace where
/// Node prints the program's own output. Non-UTF-8 filenames are ordinary on
/// Linux, so `prog $'\xff\xfe\x80abc'` reached it trivially — and
/// `init_trace_events_runtime` then read argv from `js_gc_init`, so the
/// process died before a line of JavaScript ran.
///
/// Node's decoding is byte-for-byte `String::from_utf8_lossy`: verified
/// against Node 26.5.1, `$'\xff\xfe\x80abc\xc3\x28'` arrives as the eight
/// code points `fffd fffd fffd 61 62 63 fffd 28`. Every argv reader in the
/// runtime goes through here so one bad byte cannot resurrect the abort in a
/// path nobody thought to check.
pub(crate) fn process_args_lossy() -> impl Iterator<Item = String> {
    // An embedded agent's command line is its configuration's.
    let configured = crate::agent_state::argv();
    let os = configured.is_none().then(|| {
        host_args_os()
            .into_iter()
            .map(|arg| arg.to_string_lossy().into_owned())
    });
    configured
        .into_iter()
        .flatten()
        .chain(os.into_iter().flatten())
}

/// argc/argv as the C runtime passed them to the generated `main`.
///
/// Rust's `std::env::args_os` is filled by `lang_start`, which a Perry
/// executable never runs (its `main` is the compiler's), or on glibc alone
/// by an `.init_array` hook glibc calls with `(argc, argv, envp)`. musl and
/// bionic make no such call, so on a `--target linux --libc musl` binary
/// `args_os` is empty. The pointers are kept,
/// not copied: like std, the strings are read when asked for, and argv
/// lives as long as the process.
#[cfg(unix)]
static MAIN_ARGC: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
#[cfg(unix)]
static MAIN_ARGV: std::sync::atomic::AtomicPtr<*const std::ffi::c_char> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// Record the generated `main`'s argc/argv (its first call, before
/// `js_gc_init_with_layouts`). Windows ignores them: its C `argv` is the
/// ANSI code page's, and `args_os` already reads the UTF-16 command line.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_set_process_args(
    argc: i32,
    argv: *const *const std::ffi::c_char,
) {
    #[cfg(unix)]
    {
        use std::sync::atomic::Ordering;
        MAIN_ARGV.store(argv.cast_mut(), Ordering::Relaxed);
        MAIN_ARGC.store(argc as isize, Ordering::Release);
    }
    #[cfg(not(unix))]
    let _ = (argc, argv);
    #[cfg(windows)]
    crate::eh::refuse_closed_descriptors();
}

/// The host process's raw arguments: the generated `main`'s argv when it
/// handed one over (Unix), else what Rust's std captured.
pub(crate) fn host_args_os() -> Vec<std::ffi::OsString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        use std::sync::atomic::Ordering;
        let argc = MAIN_ARGC.load(Ordering::Acquire);
        let argv = MAIN_ARGV.load(Ordering::Relaxed);
        if argc > 0 && !argv.is_null() {
            // SAFETY: the C runtime's argv holds `argc` NUL-terminated
            // strings and outlives every caller; a null entry ends it early.
            return (0..argc as usize)
                .map(|i| unsafe { *argv.add(i) })
                .take_while(|arg| !arg.is_null())
                .map(|arg| {
                    let bytes = unsafe { std::ffi::CStr::from_ptr(arg) }.to_bytes();
                    std::ffi::OsString::from_vec(bytes.to_vec())
                })
                .collect();
        }
    }
    std::env::args_os().collect()
}

#[cfg(all(test, unix))]
mod main_args_tests {
    #[test]
    fn main_argv_wins_over_std_and_is_read_lossily() {
        let raw: [&[u8]; 3] = [b"/bin/app\0", b"one\0", b"\xff\xfex\0"];
        let argv: Vec<*const std::ffi::c_char> = raw.iter().map(|a| a.as_ptr().cast()).collect();
        unsafe { super::js_set_process_args(3, argv.as_ptr()) };
        let args: Vec<String> = super::process_args_lossy().collect();
        unsafe { super::js_set_process_args(0, std::ptr::null()) };
        assert_eq!(args, ["/bin/app", "one", "\u{fffd}\u{fffd}x"]);
        // Nothing handed over: std's list, as before.
        assert_eq!(
            super::host_args_os(),
            std::env::args_os().collect::<Vec<_>>()
        );
    }
}

pub(crate) fn process_argv0_string() -> String {
    process_args_lossy().next().unwrap_or_default()
}

/// The OS identifies the executable independently of how it was invoked.
/// Node resolves symlinks on Unix; keep the OS path if realpath fails (for
/// example, after unlinking the executable). Windows already supplies an
/// absolute path, and canonicalize would introduce a verbatim-path prefix.
pub(crate) fn process_exec_path_string() -> String {
    crate::snap_funnel!(ExecPath);
    if let Some(path) = crate::agent_state::exec_path() {
        return path;
    }
    std::env::current_exe()
        .map(|exe| {
            #[cfg(unix)]
            let exe = exe.canonicalize().unwrap_or(exe);
            exe.to_string_lossy().into_owned()
        })
        .unwrap_or_else(|_| process_argv0_string())
}

pub(crate) fn node_arch_name() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "arm" => "arm",
        "x86" | "i386" | "i686" => "ia32",
        "powerpc64" => "ppc64",
        "riscv64" => "riscv64",
        "s390x" => "s390x",
        _ => std::env::consts::ARCH,
    }
}

pub(crate) fn node_platform_name() -> &'static str {
    match std::env::consts::OS {
        "macos" | "ios" => "darwin",
        "windows" => "win32",
        "linux" => "linux",
        "freebsd" => "freebsd",
        other => other,
    }
}

pub(crate) fn empty_object_value() -> f64 {
    module_object_value(unsafe {
        crate::realm_decl! { birth crate::object::runtime_layouts::RECORD_PCHECKED031::build_record(&mut []); realm { process._events, kind = namespace, members = { }; "node:process._events", kind = namespace, members = { }; } }
    })
}

#[cfg(unix)]
pub(crate) fn read_process_cpu_micros() -> (f64, f64) {
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
        return (0.0, 0.0);
    }
    let user = (usage.ru_utime.tv_sec as f64) * 1_000_000.0 + usage.ru_utime.tv_usec as f64;
    let system = (usage.ru_stime.tv_sec as f64) * 1_000_000.0 + usage.ru_stime.tv_usec as f64;
    (user, system)
}

#[cfg(not(unix))]
pub(crate) fn read_process_cpu_micros() -> (f64, f64) {
    (0.0, 0.0)
}

/// Read the current thread's CPU time as (user_us, system_us). The split
/// isn't directly available from CLOCK_THREAD_CPUTIME_ID — that clock
/// reports total. Node returns the user/system split when libuv can
/// produce it (Linux/macOS via getrusage(RUSAGE_THREAD)/thread_info), but
/// for Perry we report all of it as `user` and 0 for `system`. The exact
/// split is uncommon to depend on in tests; the shape is what matters.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn read_thread_cpu_micros() -> (f64, f64) {
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    if ok != 0 {
        return (0.0, 0.0);
    }
    let total_us = ((ts.tv_sec as f64) * 1_000_000.0 + (ts.tv_nsec as f64) / 1_000.0).floor();
    (total_us, 0.0)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn read_thread_cpu_micros() -> (f64, f64) {
    (0.0, 0.0)
}

/// Get resident set size (RSS) in bytes using platform-specific APIs.
///
/// The mach `task_info` path is identical on every Apple OS, so it is not gated to macOS:
/// a 0 RSS on iOS/tvOS/watchOS/visionOS would silence every RSS-pressure GC heuristic
/// where memory is scarcest. Android reads the same procfs file as Linux.
pub(crate) fn get_rss_bytes() -> u64 {
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos"
    ))]
    {
        use std::mem;
        unsafe extern "C" {
            fn mach_task_self() -> u32;
            fn task_info(
                target_task: u32,
                flavor: u32,
                task_info_out: *mut u8,
                task_info_outCnt: *mut u32,
            ) -> i32;
        }
        #[repr(C)]
        struct MachTaskBasicInfo {
            virtual_size: u64,
            resident_size: u64,
            resident_size_max: u64,
            user_time: [u32; 2],
            system_time: [u32; 2],
            policy: i32,
            suspend_count: i32,
        }
        const MACH_TASK_BASIC_INFO: u32 = 20;
        let mut info: MachTaskBasicInfo = unsafe { mem::zeroed() };
        let mut count = (mem::size_of::<MachTaskBasicInfo>() / mem::size_of::<u32>()) as u32;
        let ret = unsafe {
            task_info(
                mach_task_self(),
                MACH_TASK_BASIC_INFO,
                &mut info as *mut _ as *mut u8,
                &mut count,
            )
        };
        if ret == 0 { info.resident_size } else { 0 }
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // Read /proc/self/statm - second field is RSS in pages.
        // Page size must be queried: 16 K (many Android/Asahi kernels) and
        // 64 K (some aarch64 distros) pages under-reported RSS 4-16× with
        // the old hardcoded 4096, inflating every RSS threshold to match.
        if let Ok(statm) = std::fs::read_to_string("/proc/self/statm") {
            let parts: Vec<&str> = statm.split_whitespace().collect();
            if parts.len() >= 2
                && let Ok(pages) = parts[1].parse::<u64>()
            {
                let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
                let page_size = if page_size > 0 {
                    page_size as u64
                } else {
                    4096
                };
                return pages * page_size;
            }
        }
        0
    }
    #[cfg(target_os = "windows")]
    {
        #[repr(C)]
        struct PROCESS_MEMORY_COUNTERS {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32GetProcessMemoryInfo(
                process: isize,
                ppsmemCounters: *mut PROCESS_MEMORY_COUNTERS,
                cb: u32,
            ) -> i32;
        }
        unsafe {
            let mut pmc: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
            pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) != 0 {
                pmc.working_set_size as u64
            } else {
                0
            }
        }
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "tvos",
        target_os = "watchos",
        target_os = "visionos",
        target_os = "linux",
        target_os = "android",
        target_os = "windows"
    )))]
    {
        0
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Shared value-coercion helpers (used by env_misc / node_module / permission).
// ─────────────────────────────────────────────────────────────────────────────

pub(crate) fn module_value_to_string(value: f64) -> Option<String> {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_any_string() {
        return None;
    }
    let ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    module_string_header_to_string(ptr)
}

pub(crate) fn module_value_to_string_or_buffer(value: f64) -> Option<String> {
    if let Some(value) = module_value_to_string(value) {
        return Some(value);
    }
    if crate::buffer::js_buffer_is_buffer(value.to_bits() as i64) == 1 {
        let addr =
            (value.to_bits() & crate::value::POINTER_MASK) as *const crate::buffer::BufferHeader;
        let ptr = crate::buffer::js_buffer_to_string(addr, 0);
        return module_string_header_to_string(ptr);
    }
    None
}

pub(crate) fn module_string_header_to_string(ptr: *const StringHeader) -> Option<String> {
    if ptr.is_null() {
        return Some(String::new());
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        Some(String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned())
    }
}

pub(crate) fn module_object_ptr(value: f64) -> Option<*const crate::object::ObjectHeader> {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let ptr = jv.as_pointer::<u8>();
    if ptr.is_null() || (ptr as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    let gc_header = unsafe { &*(ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader) };
    if crate::gc_type_is_object!(gc_header.obj_type) {
        Some(ptr as *const crate::object::ObjectHeader)
    } else {
        None
    }
}

pub(crate) fn module_required_options_object(
    value: f64,
    name: &str,
) -> Option<*const crate::object::ObjectHeader> {
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_undefined() {
        return None;
    }
    if let Some(obj) = module_object_ptr(value) {
        return Some(obj);
    }
    let message = format!(
        "The \"{}\" argument must be of type object. Received {}",
        name,
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

pub(crate) fn module_get_named_field(obj: *const crate::object::ObjectHeader, name: &str) -> f64 {
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_get_field_by_name_f64(obj, key)
}

pub(crate) fn module_throw_plain_type_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

pub(crate) fn module_throw_syntax_error_with_code(message: &str, code: &'static str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, code);
    crate::exception::throw_core(crate::error::CoreError::syntax_error(msg))
}

pub(crate) fn module_validate_bool_property(value: f64, name: &str) -> Option<bool> {
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_undefined() {
        return None;
    }
    if jv.is_bool() {
        return Some(jv.as_bool());
    }
    let message = format!(
        "The \"options.{}\" property must be of type boolean. Received {}",
        name,
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

/// True when `jv` is a heap pointer whose GC type tag marks it as an
/// Array. Used by `process.hrtime` to reject any non-array `prior`
/// argument before reading the `[secs, nanos]` tuple.
pub(crate) fn is_array_value(jv: JSValue) -> bool {
    if !jv.is_pointer() {
        return false;
    }
    let ptr = jv.as_pointer::<u8>();
    if ptr.is_null() || (ptr as usize) < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return false;
    }
    let gc_header = unsafe { &*(ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader) };
    crate::gc_type_is_array!(gc_header.obj_type)
}

// ─────────────────────────────────────────────────────────────────────────────
// `process.*` metadata-property dispatcher and the process-title cell.
// ─────────────────────────────────────────────────────────────────────────────

static PROCESS_STDIO_HOOK: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

fn process_stdio_value(property: &str) -> f64 {
    match property {
        "stdin" => crate::os_hook_slots::js_process_stdin(),
        "stdout" => crate::os_hook_slots::js_process_stdout(),
        _ => crate::os_hook_slots::js_process_stderr(),
    }
}

/// Arm the dynamic `process.stdin/stdout/stderr` reads (see
/// `process_metadata_property`). `black_box`: a single-store slot is otherwise
/// devirtualized back into a direct reference by whole-program optimization.
pub(crate) fn arm_process_stdio_properties() {
    PROCESS_STDIO_HOOK.store(
        std::hint::black_box(process_stdio_value as fn(&str) -> f64 as *mut ()),
        std::sync::atomic::Ordering::Release,
    );
}

fn process_stdio_property(property: &str) -> Option<f64> {
    let p = PROCESS_STDIO_HOOK.load(std::sync::atomic::Ordering::Acquire);
    if p.is_null() {
        return None;
    }
    // SAFETY: only ever stores `process_stdio_value`.
    let f: fn(&str) -> f64 = unsafe { std::mem::transmute(p) };
    Some(f(property))
}

/// The functions of `process` over POSIX user and group ids, which Node leaves
/// undefined on Windows.
pub(crate) fn is_undefined_posix_identity(property: &str) -> bool {
    cfg!(windows)
        && matches!(
            property,
            "getuid"
                | "geteuid"
                | "getgid"
                | "getegid"
                | "getgroups"
                | "setuid"
                | "seteuid"
                | "setgid"
                | "setegid"
                | "setgroups"
                | "initgroups"
        )
}

pub fn process_metadata_property(property: &str) -> Option<f64> {
    if is_undefined_posix_identity(property) {
        return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    Some(match property {
        // #4987: core value-properties. The bare `process` identifier lowers
        // these to codegen intrinsics, but `import process from
        // 'node:process'` and `globalThis.process` resolve through the
        // native-module runtime dispatcher, which lands here. Serve them from
        // the same runtime constructors the intrinsics call so all three
        // forms observe the same values (env/stdout are live singletons).
        "exitCode" => js_process_exit_code_get(),
        "env" => env_misc::environment_object(),
        "argv" => crate::os::js_process_argv_value(),
        "platform" => f64::from_bits(JSValue::string_ptr(crate::os::js_os_platform()).bits()),
        "arch" => f64::from_bits(JSValue::string_ptr(crate::os::js_os_arch()).bits()),
        "pid" => crate::os::js_process_pid(),
        "ppid" => crate::os::js_process_ppid(),
        "version" => f64::from_bits(JSValue::string_ptr(crate::os::js_process_version()).bits()),
        "versions" => crate::os::js_process_versions(),
        // Dynamic reads only (`p.stdin`, `process["stdout"]`): the member
        // forms lower to the `ProcessStdin`/`ProcessStdout` intrinsics. Armed by
        // `js_nm_install_process`, which every value site of `process` runs
        // first, so the stream objects stay out of binaries that never read
        // `process` dynamically.
        "stdin" | "stdout" | "stderr" => process_stdio_property(property)?,
        "allowedNodeEnvironmentFlags" => report::process_allowed_flags_value(),
        "argv0" => {
            crate::snap_host_value!(3);
            module_string_value(&process_argv0_string())
        }
        "execPath" => {
            crate::snap_host_value!(2);
            module_string_value(&process_exec_path_string())
        }
        "config" => report::process_config_value(),
        "debugPort" => 9229.0,
        "execArgv" => process_exec_argv_value(),
        "moduleLoadList" => crate::realm_decl! { birth module_array_value(&[]); realm { process.moduleLoadList; "node:process.moduleLoadList"; } },
        "features" => report::process_features_value(),
        "finalization" => finalization::process_finalization_value(),
        "permission" => permission::process_permission_value()?,
        "release" => report::process_release_value(),
        "report" => crate::diagnostic_report_roots::report_value(),
        "sourceMapsEnabled" => js_process_source_maps_enabled(),
        "title" => js_process_title(),
        "_eval" => undefined_value(),
        "_events" => empty_object_value(),
        "_eventsCount" => 0.0,
        "_exiting" => bool_value(false),
        "_maxListeners" => undefined_value(),
        "_preload_modules" => crate::realm_decl! { birth module_array_value(&[]); realm { process._preload_modules; "node:process._preload_modules"; } },
        "domain" => active_domain_value(),
        _ => return None,
    })
}

fn active_domain_value() -> f64 {
    let ptr = crate::value::JS_NATIVE_DOMAIN_DISPATCH.load(Ordering::SeqCst);
    if ptr.is_null() {
        return f64::from_bits(crate::value::TAG_NULL);
    }
    let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
        unsafe { std::mem::transmute(ptr) };
    unsafe { dispatch(b"active".as_ptr(), b"active".len(), std::ptr::null(), 0) }
}

// ─────────────────────────────────────────────────────────────────────────────
// #3108 — source-maps toggle state, shared by `process` + `node:module`.
// ─────────────────────────────────────────────────────────────────────────────
//
// Node exposes a live boolean toggle: `setSourceMapsEnabled(true|false)`
// flips the flag and returns `undefined`, the getter reflects it, and a
// non-boolean setter argument throws `TypeError [ERR_INVALID_ARG_TYPE]`.
// Perry compiles AOT and ships no source-map resolver, so the flag drives
// nothing observable beyond its own state — but mirroring Node's round-trip
// + validation lets feature-detecting libraries (and the parity suite)
// behave identically. The flag starts `false`, matching a fresh Node process
// launched without `--enable-source-maps`.
pub(crate) static SOURCE_MAPS_ENABLED: AtomicBool = AtomicBool::new(false);
pub(crate) static SOURCE_MAPS_NODE_MODULES: AtomicBool = AtomicBool::new(false);
pub(crate) static SOURCE_MAPS_GENERATED_CODE: AtomicBool = AtomicBool::new(false);
pub(crate) static MODULE_COMPILE_CACHE_DIR: std::sync::Mutex<Option<String>> =
    std::sync::Mutex::new(None);

// Thread-local cell holding the process title set via `process.title = X`
// (#1401). `None` means "not assigned yet, fall back to argv[0]". The
// setter records the value here; on Linux it also calls `prctl(PR_SET_NAME)`
// so `/proc/<pid>/comm` reflects the new value. macOS has no per-process
// analog — the assignment is still observable via subsequent `process.title`
// reads, matching Node's best-effort semantics.
thread_local! {
    pub(crate) static PROCESS_TITLE: std::cell::RefCell<Option<String>> = const {
        std::cell::RefCell::new(None)
    };
}

/// #6651 family regression guard: the dynamic builtin resolvers
/// (`createRequire(...)`'s `require` + `process.getBuiltinModule`) derive their
/// Node surface from `MODULE_BUILTIN_MODULES`, so every module Perry lists in
/// `module.builtinModules` must resolve through them — and only through the
/// spellings Node itself accepts. Perry extensions are checked separately.
#[cfg(test)]
mod builtin_module_list_tests {
    use super::*;

    #[test]
    fn dynamic_resolvers_cover_every_builtin_modules_entry() {
        for &entry in MODULE_BUILTIN_MODULES {
            if entry.starts_with('_') {
                // Legacy internals: listed for `module.builtinModules` parity,
                // but unimplemented — both spellings must keep failing.
                assert_eq!(supported_builtin_module_name(entry), None, "{entry}");
                let prefixed = format!("node:{entry}");
                assert_eq!(supported_builtin_module_name(&prefixed), None, "{prefixed}");
            } else if let Some(bare) = entry.strip_prefix("node:") {
                // Scheme-only builtins (node:sea, node:sqlite, node:test,
                // node:test/reporters): the prefixed spelling resolves, the bare
                // spelling is an ordinary npm name (Node parity).
                assert_eq!(supported_builtin_module_name(entry), Some(bare), "{entry}");
                assert_eq!(supported_builtin_module_name(bare), None, "{bare}");
            } else {
                // Ordinary builtins: both spellings resolve to the bare name.
                assert_eq!(supported_builtin_module_name(entry), Some(entry), "{entry}");
                let prefixed = format!("node:{entry}");
                assert_eq!(
                    supported_builtin_module_name(&prefixed),
                    Some(entry),
                    "{prefixed}"
                );
            }
        }
    }

    #[test]
    fn perry_extensions_resolve_without_polluting_the_node_inventory() {
        for &entry in PERRY_BUILTIN_MODULE_EXTENSIONS {
            let bare = entry.strip_prefix("node:").expect("scheme-only extension");
            assert!(!MODULE_BUILTIN_MODULES.contains(&entry), "{entry}");
            assert_eq!(supported_builtin_module_name(entry), Some(bare), "{entry}");
            assert_eq!(supported_builtin_module_name(bare), None, "{bare}");
        }
    }

    #[test]
    fn non_builtins_are_rejected() {
        for specifier in [
            "lodash",
            "node:nope",
            "./file.js",
            "/abs/file.js",
            "",
            // Double-prefixed spellings must not reach the scheme-only
            // entries via the single strip (Node rejects them).
            "node:node:test",
            "node:node:fs",
        ] {
            assert_eq!(
                supported_builtin_module_name(specifier),
                None,
                "{specifier}"
            );
        }
    }

    /// Every submodule-routed builtin must (a) itself be a resolvable builtin
    /// name and (b) map to a registered `node_submodules` spec key — a typo'd
    /// key would silently produce the empty unresolved-namespace stub.
    #[test]
    fn submodule_routes_point_at_real_specs() {
        for &entry in MODULE_BUILTIN_MODULES {
            let name = entry.strip_prefix("node:").unwrap_or(entry);
            if let Some(key) = builtin_submodule_key(name) {
                assert_eq!(
                    supported_builtin_module_name(entry),
                    Some(name),
                    "submodule-routed {name} must be resolvable"
                );
                assert!(
                    crate::node_submodules::is_registered_submodule_key(key),
                    "builtin_submodule_key({name:?}) = {key:?} names no registered spec"
                );
            }
        }
    }
}

pub(crate) mod tick_args;
