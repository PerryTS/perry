//! Link-time feature installation for the runtime.
//!
//! The runtime's always-live hubs — the `globalThis` builder, the native-module
//! member lookup, the generic operators — must not name an optional subsystem
//! (the `eval` parser, Intl/ICU, Temporal, the Bun CLI utilities, …) directly.
//! A direct reference keeps that subsystem in every program linked against the
//! prebuilt full-feature `libperry_runtime.a`, which is what an installed perry
//! links when it has no workspace to rebuild from.
//!
//! Each optional feature instead fills [`Hook`] slots from its own
//! `js_runtime_install_<feature>` entry point, and a hub calls through the slot;
//! an empty slot takes the path the hub's `#[cfg(not(feature))]` branch takes
//! in a build without the feature. perry's link step generates an object whose
//! static constructor registers an installer through
//! [`js_runtime_register_feature_installer`]; [`crate::gc::js_gc_init`] runs it
//! before any user code. The installer names the program's runtime features on
//! a prebuilt-archive link and [`js_runtime_install_compiled`] otherwise (an
//! auto-optimized archive already holds exactly the needed features).
//!
//! perry-stdlib uses the same [`Hook`] for its own hubs
//! (`perry_stdlib::common::feature_hooks`).

use std::marker::PhantomData;
use std::sync::atomic::{AtomicUsize, Ordering};

/// One function-pointer slot. `F` must be a plain `fn` pointer type.
pub struct Hook<F: Copy> {
    /// An exposed address, not an `AtomicPtr`: LLVM turns a call through a
    /// pointer static with one stored value into a direct call, and that
    /// reference links the optional subsystem into every program.
    bits: AtomicUsize,
    _f: PhantomData<F>,
}

impl<F: Copy> Hook<F> {
    pub const fn empty() -> Self {
        Self {
            bits: AtomicUsize::new(0),
            _f: PhantomData,
        }
    }

    #[inline]
    pub fn set(&self, f: F) {
        const { assert!(std::mem::size_of::<F>() == std::mem::size_of::<usize>()) };
        // SAFETY: `F` is a fn pointer of pointer size (asserted above).
        let ptr: *const () = unsafe { std::mem::transmute_copy(&f) };
        self.bits.store(ptr.expose_provenance(), Ordering::Release);
    }

    /// The slot's value where perry's install selection guarantees one: an
    /// empty slot is a defect in that selection, so it aborts.
    #[inline]
    pub(crate) fn installed(&self) -> F {
        self.get()
            .expect("perry: runtime entry reached without its install")
    }

    /// The slot's value, without the unit-test fallback of [`Hook::get`]:
    /// for slots read while the runtime itself initializes (`gc_init`), where
    /// installing everything would re-enter it.
    #[inline]
    pub fn peek(&self) -> Option<F> {
        let bits = self.bits.load(Ordering::Acquire);
        if bits == 0 {
            None
        } else {
            let ptr = std::ptr::with_exposed_provenance::<()>(bits);
            // SAFETY: only `set` stores non-zero bits, and it exposes an `F`.
            Some(unsafe { std::mem::transmute_copy(&ptr) })
        }
    }

    #[inline]
    pub fn get(&self) -> Option<F> {
        #[cfg_attr(not(test), allow(unused_mut))]
        let mut bits = self.bits.load(Ordering::Acquire);
        // Unit tests reach hubs without the perry link step or `js_gc_init`,
        // so an empty slot installs everything compiled (the pre-hook
        // behavior) and is read again. Test builds only: a shipped archive
        // must not reference `js_runtime_install_compiled` from here.
        #[cfg(test)]
        if bits == 0 {
            install_compiled_for_tests();
            bits = self.bits.load(Ordering::Acquire);
        }
        if bits == 0 {
            None
        } else {
            let ptr = std::ptr::with_exposed_provenance::<()>(bits);
            // SAFETY: only `set` stores non-zero bits, and it exposes an `F`.
            Some(unsafe { std::mem::transmute_copy(&ptr) })
        }
    }
}

#[cfg(test)]
fn install_compiled_for_tests() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        js_runtime_install_compiled();
        crate::object::js_nm_install_events();
        crate::object::js_nm_install_fs();
        crate::cluster::install_default_value();
    });
}

/// Run `$body` once per process, so installs are idempotent.
#[macro_export]
#[doc(hidden)]
macro_rules! perry_install_once {
    ($body:block) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| $body);
    }};
}

/// Most installers one process registers: one per Perry image linked in.
const MAX_FEATURE_INSTALLERS: usize = 64;

/// The installers the programs' generated objects registered. One process can
/// link several Perry images (an embedder's main program plus precompiled
/// worker programs, each compiled with its own feature set), and every image's
/// static constructor registers its installer. The hooks are process-global,
/// so the process needs the union: each registration is kept, and all of them
/// run (a single slot let the last constructor to run silently drop the other
/// images' features).
static FEATURE_INSTALLERS: [Hook<extern "C" fn()>; MAX_FEATURE_INSTALLERS] =
    [const { Hook::empty() }; MAX_FEATURE_INSTALLERS];
static FEATURE_INSTALLER_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Called from a static constructor in the object perry's link step generates.
/// Only records the pointer: it runs before `main`; installing happens from
/// [`crate::gc::js_gc_init`]. A repeated registration of the same installer is
/// kept once.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_register_feature_installer(installer: extern "C" fn()) {
    let count = FEATURE_INSTALLER_COUNT.load(Ordering::Acquire);
    if FEATURE_INSTALLERS[..count.min(MAX_FEATURE_INSTALLERS)]
        .iter()
        .any(|slot| {
            slot.peek()
                .is_some_and(|known| known as usize == installer as usize)
        })
    {
        return;
    }
    let index = FEATURE_INSTALLER_COUNT.fetch_add(1, Ordering::AcqRel);
    assert!(
        index < MAX_FEATURE_INSTALLERS,
        "more than {MAX_FEATURE_INSTALLERS} Perry images registered feature installers"
    );
    FEATURE_INSTALLERS[index].set(installer);
}

/// Run the registered installer; called at the end of `js_gc_init`.
///
/// With no registration nothing optional is installed. This must not name
/// [`js_runtime_install_compiled`] outside tests: `js_gc_init` is live in every
/// program, so a fallback reference here would pin every feature again. The
/// crate's own unit tests keep the pre-hook behavior.
///
/// The installer is always the one `perry_codegen::stubs::generate_feature_installer_object`
/// generates, which only calls `js_runtime_install_*` entry points.
/// `scripts/gc_call_effects/seeds.txt` delegates this indirect call to those
/// entry points (and forbids any archive code from registering an installer),
/// which is what keeps `js_gc_init` Leaf in the GC call-effects tables.
/// `#[inline(never)]` keeps the indirect call in this named symbol.
#[inline(never)]
pub(crate) fn run_feature_installer() {
    let count = FEATURE_INSTALLER_COUNT
        .load(Ordering::Acquire)
        .min(MAX_FEATURE_INSTALLERS);
    let mut ran = false;
    for slot in &FEATURE_INSTALLERS[..count] {
        if let Some(installer) = slot.peek() {
            installer();
            ran = true;
        }
    }
    if ran {
        #[allow(
            clippy::needless_return,
            reason = "a test or debug build continues below"
        )]
        return;
    }
    #[cfg(test)]
    js_runtime_install_compiled();
}

/// Install every optional runtime feature this archive was compiled with
/// (its Cargo features).
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_compiled() {
    js_runtime_install_async_hooks();
    js_runtime_install_thread();
    js_runtime_install_date();
    js_runtime_install_perf_hooks();
    js_runtime_install_os();
    js_runtime_install_process_stdio();
    crate::wasi_hook_slots::install();
    js_runtime_install_messaging();
    js_runtime_install_event_target();
    js_runtime_install_navigator();
    js_runtime_install_typedarray();
    js_runtime_install_byte_dispatch();
    js_runtime_install_promise_api();
    js_runtime_install_iterator_helpers();
    js_runtime_install_string_dispatch();
    js_runtime_install_collection_dispatch();
    js_runtime_install_object_statics();
    js_runtime_install_native_globals();
    js_runtime_install_object_values();
    #[cfg(feature = "dyn-eval")]
    js_runtime_install_dyn_eval();
    #[cfg(feature = "bun-cli-utils")]
    js_runtime_install_bun_cli_utils();
    #[cfg(feature = "intl-namespace")]
    js_runtime_install_intl_namespace();
    #[cfg(feature = "temporal")]
    js_runtime_install_temporal();
    #[cfg(feature = "intl-datetime")]
    js_runtime_install_intl_datetime();
    #[cfg(feature = "intl-display-names")]
    js_runtime_install_intl_display_names();
    #[cfg(feature = "regex-engine")]
    js_runtime_install_regex_engine();
    #[cfg(feature = "regex-engine")]
    js_runtime_install_regex_unicode();
    #[cfg(feature = "url-engine")]
    js_runtime_install_url_engine();
    js_runtime_install_string_normalize();
    #[cfg(feature = "intl-collation")]
    js_runtime_install_intl_collation();
    js_runtime_install_intl_segmenter();
    js_runtime_install_intl_locale();
    js_runtime_install_turnloop();
    js_runtime_install_bigint();
    js_runtime_install_proxy();
    js_runtime_install_global_math();
    js_runtime_install_global_json();
    js_runtime_install_global_reflect();
    js_runtime_install_global_atomics();
    js_runtime_install_global_url();
    js_runtime_install_global_text();
    js_runtime_install_global_websocket();
    js_runtime_install_global_webcrypto();
    js_runtime_install_global_webfetch();
    js_runtime_install_proc_ipc();
    js_runtime_install_mod_dgram();
    js_runtime_install_mod_http2_constants();
    js_runtime_install_mod_node_test();
    // The user-facing diagnostics are always compiled; unit tests that reach
    // them expect the real builders. A shipped archive's installer does not
    // name them (the core archive would link the serializers).
    #[cfg(test)]
    js_runtime_install_gc_diagnostics();
    // The always-compiled hosts (Node-API, WebAssembly) are not Cargo
    // features: perry installs them by name for the programs that need them,
    // so installing "everything compiled" (the core archive's installer) must
    // not pull them in.
}

/// Exact-deadline waits and native IO, selected by the compiler or an owning
/// module installer. Empty operation slots leave a program with no IO inert.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_turnloop() {
    #[cfg(not(target_arch = "wasm32"))]
    perry_install_once!({
        crate::event_pump::loop_hooks::install();
    });
}

/// Root scanners an optional feature contributes. The root-scanner registry
/// is per thread: `gc_init` registers every filled slot on each thread it
/// initializes, and the install registers its scanner on the installing
/// thread (whose `gc_init` already ran).
/// The user-facing diagnostics (`v8.getHeapSnapshot` / `writeHeapSnapshot`,
/// `Bun.generateHeapSnapshot`, `process.report`): their JSON builders are
/// reached only through these slots, which `js_runtime_install_diagnostics`
/// fills, so a program that uses none of them links none of the serializers.
pub(crate) static JSON_FORMAT_ARG: Hook<unsafe fn(f64) -> String> = Hook::empty();

pub(crate) static HEAP_SNAPSHOT_JSON: Hook<fn(crate::gc::HeapSnapshotFormat) -> String> =
    Hook::empty();
pub(crate) static PROCESS_REPORT_JSON: Hook<fn(&str, Option<&str>) -> String> = Hook::empty();

pub(crate) static NODE_API_ROOT_SCANNER: Hook<crate::gc::MutableRootScanner> = Hook::empty();
pub(crate) type NodeApiWeakPruneFn = fn(&dyn Fn(usize) -> bool);
/// Clears Node-API weak references whose targets died; set when the host installs.
pub(crate) static NODE_API_WEAK_PRUNE: Hook<NodeApiWeakPruneFn> = Hook::empty();

/// `gc::dead_owner` entry for Node-API weak references: a no-op until the
/// Node-API host is installed (its TLS storage does not exist before that).
pub(crate) fn prune_dead_node_api_weak_references(is_dead: &dyn Fn(usize) -> bool) {
    if let Some(prune) = NODE_API_WEAK_PRUNE.peek() {
        prune(is_dead);
    }
}
pub(crate) static WASM_ROOT_SCANNER: Hook<crate::gc::MutableRootScanner> = Hook::empty();
pub(crate) static DGRAM_ROOT_SCANNER: Hook<crate::gc::MutableRootScanner> = Hook::empty();
pub(crate) static NODE_TEST_ROOT_SCANNER: Hook<crate::gc::MutableRootScanner> = Hook::empty();

/// Node-API addon hosting (#8523): `process.dlopen`, `require` of an
/// allowlisted `.node` addon, and the addon environment's pump, roots and
/// shutdown. perry installs it for a program with an approved native addon.
/// BigInt comes with it: an element of a `BigInt64Array` that an addon made is
/// a BigInt that the source never names. The stdio streams do not: an addon
/// gets one only from a program that names it.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_node_api_host() {
    js_runtime_install_bigint();
    js_runtime_install_turnloop();
    perry_install_once!({
        crate::node_api_host::install();
    });
}

/// The WebAssembly engine (#76). Installs only when a `perry-wasm-host`
/// archive registered its entry points (`js_runtime_set_wasm_host_ops`), which
/// perry links for a program that uses WebAssembly; otherwise the namespace
/// keeps its graceful-failure behavior.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_wasm_host() {
    crate::wasm_hook_slots::install();
    js_runtime_install_bigint();
    perry_install_once!({
        crate::webassembly::install();
    });
}

/// The heap-snapshot and `process.report` builders. Always compiled: they
/// are user APIs, not instruments, so every archive carries them and perry
/// installs them for a program that references one. The GC diagnostic
/// observers install with them; the diagnostic collector body waits for the
/// program's first snapshot or report (`gc::diagnostic_hooks::install_collector`).
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_diagnostics() {
    perry_install_once!({
        crate::gc::diagnostic_hooks::install();
        HEAP_SNAPSHOT_JSON.set(heap_snapshot_json);
        PROCESS_REPORT_JSON.set(process_report_json);
        crate::diagnostic_report_roots::install();
    });
}

/// The diagnostics install for a build compiled with a GC diagnostics knob
/// (`PERRY_GC_DIAG`, `PERRY_GC_TRACE`, `PERRY_GC_VERIFY_EVACUATION`): the
/// diagnostic collector body from the first collection on.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_gc_diagnostics() {
    js_runtime_install_diagnostics();
    crate::gc::diagnostic_hooks::install_collector();
}

/// The heap-snapshot builder slot's value. The first snapshot selects the
/// diagnostic collector body; the snapshot itself is built exactly as before.
fn heap_snapshot_json(format: crate::gc::HeapSnapshotFormat) -> String {
    crate::gc::diagnostic_hooks::install_collector();
    crate::gc::gc_build_v8_heap_snapshot_json_with_format(format)
}

/// The `process.report` JSON builder slot's value; see [`heap_snapshot_json`].
fn process_report_json(trigger: &str, filename: Option<&str>) -> String {
    crate::gc::diagnostic_hooks::install_collector();
    crate::process::report::process_report_json_string(trigger, filename)
}

#[cfg(feature = "dyn-eval")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_dyn_eval() {
    perry_install_once!({
        // Interpreted code can obtain a native namespace through a runtime
        // specifier, even when the compiled source names no native module.
        crate::object::native_module::constant_getters::install_all();
        crate::object::install_dyn_eval();
        crate::dyn_eval_hooks::install();
    });
}

#[cfg(feature = "bun-cli-utils")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_bun_cli_utils() {
    js_runtime_install_bigint();
    perry_install_once!({
        crate::bun_compat::install_cli_utils();
        crate::bun_hook_slots::install();
    });
}

#[cfg(feature = "intl-namespace")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_intl_namespace() {
    perry_install_once!({
        crate::intl::install_intl_namespace_feature();
    });
}

#[cfg(feature = "temporal")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_temporal() {
    js_runtime_install_bigint();
    perry_install_once!({
        crate::temporal::hooked::install();
    });
}

#[cfg(feature = "intl-datetime")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_intl_datetime() {
    perry_install_once!({
        crate::date::install_compiled_tzdb();
    });
}

#[cfg(feature = "intl-display-names")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_intl_display_names() {
    perry_install_once!({
        crate::intl::install_intl_display_names_feature();
    });
}

#[cfg(feature = "regex-engine")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_regex_engine() {
    perry_install_once!({
        crate::regex::install_iterator_hooks();
    });
}

/// Selected independently of the engine: ASCII-only literal programs do not
/// retain the Unicode membership database through the common regex installer.
#[cfg(feature = "regex-engine")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_regex_unicode() {
    perex::install_unicode_properties();
}

/// URL value operations are available in every archive. Native module
/// installers use them even when the optional host canonicalizer is absent.
pub(crate) fn install_url_values() {
    perry_install_once!({
        crate::url_hooks::install_values();
    });
}

#[cfg(feature = "url-engine")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_url_engine() {
    perry_install_once!({
        crate::url::install_engine();
    });
    install_url_values();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_string_normalize() {
    perry_install_once!({
        crate::string::normalize_hooked::install();
    });
}

#[cfg(feature = "intl-collation")]
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_intl_collation() {
    perry_install_once!({
        crate::intl::install_collation();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_intl_segmenter() {
    perry_install_once!({
        crate::intl::install_intl_segmenter_feature();
        crate::segmenter_hook_roots::install();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_intl_locale() {
    perry_install_once!({
        crate::intl::install_intl_locale_feature();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_global_math() {
    perry_install_once!({
        crate::object::global_this::web_hooks::install_math();
    });
}
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_global_json() {
    install_json_engine();
    crate::object::global_this::web_hooks::install_json();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_global_reflect() {
    perry_install_once!({
        crate::object::global_this::web_hooks::install_reflect();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_global_atomics() {
    perry_install_once!({
        crate::object::global_this::web_hooks::install_atomics();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_global_url() {
    perry_install_once!({
        crate::object::global_this::web_hooks::install_url();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_global_text() {
    perry_install_once!({
        crate::object::global_this::web_hooks::install_text();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_global_websocket() {
    perry_install_once!({
        crate::object::global_this::web_hooks::install_websocket();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_global_webcrypto() {
    perry_install_once!({
        crate::object::native_module::constant_getters::webcrypto();
        crate::object::global_this::web_hooks::install_webcrypto();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_global_webfetch() {
    install_json_engine();
    perry_install_once!({
        crate::object::global_this::web_hooks::install_webfetch();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_proc_ipc() {
    js_runtime_install_bigint();
    perry_install_once!({
        js_runtime_install_os();
        crate::process::ipc::install();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_mod_dgram() {
    perry_install_once!({
        crate::module_hooks::install_dgram();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_mod_http2_constants() {
    perry_install_once!({
        crate::module_hooks::install_http2_constants();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_mod_node_test() {
    perry_install_once!({
        crate::node_submodules::install_node_test();
        crate::node_test_hook_slots::install();
    });
}

#[cfg(test)]
mod diagnostics_install_tests {
    /// The heap-snapshot and `process.report` builders are user APIs, not
    /// instruments: after the install they answer in every build, with or
    /// without the `perry_diagnostics` instrument cfg.
    #[test]
    fn the_diagnostics_install_fills_the_user_api_builders() {
        super::js_runtime_install_diagnostics();
        assert!(super::PROCESS_REPORT_JSON.peek().is_some());
        let json = crate::node_v8::heap_snapshot_json();
        assert!(
            json.starts_with("{\"snapshot\""),
            "{}",
            &json[..json.len().min(80)]
        );
    }
}

/// Install the integer operations used by generic value hubs.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_bigint() {
    perry_install_once!({
        crate::bigint_hooks::install();
    });
}

/// Format an already produced BigInt from a cross-crate generic value hub.
pub fn bigint_to_string(value: *const crate::bigint::BigIntHeader) -> *mut crate::StringHeader {
    crate::bigint_hooks::js_bigint_to_string(value)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_proxy() {
    crate::perry_install_once!({
        crate::proxy_hooks::install();
    });
}
/// Formatting can stringify without publishing a JSON namespace.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_json_format() {
    crate::json_hooks::install_roots();
    crate::builtins::install_json_format();
}

/// JSON value operations required by native producers (IPC, fetch, module
/// data), independently of exposing the global namespace member table.
pub(crate) fn install_json_engine() {
    crate::json_hooks::install_roots();
    crate::perry_install_once!({
        crate::builtins::install_json_format();
        crate::json_hooks::install();
    });
}

/// Direct JSON operations require the engine without a namespace object.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_json_engine() {
    install_json_engine();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_async_hooks() {
    crate::async_hook_slots::install();
}

pub(crate) static FS_REGISTER_ROOTS: Hook<fn()> = Hook::empty();

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_thread() {
    crate::thread_hook_slots::install();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_date() {
    crate::date_hook_slots::install();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_perf_hooks() {
    crate::perf_hook_slots::install();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_os() {
    crate::os_hook_slots::install();
}

/// K-B1 R-STDIO-VALUE-REACH: the stdio stream objects, for a program that
/// can hold one as a value (`os_hook_slots::install_stdio`).
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_process_stdio() {
    js_runtime_install_os();
    crate::os_hook_slots::install_stdio();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_messaging() {
    crate::messaging_hook_slots::install();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_event_target() {
    crate::event_target_hook_slots::install();
}

/// `Navigator.prototype`'s getters (`navigator.rs`), for a program that
/// reaches navigator.
#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_navigator() {
    crate::navigator::PROTOTYPE_INSTALL.set(crate::navigator::install_prototype);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_typedarray() {
    crate::typedarray_hook_slots::install();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_byte_dispatch() {
    crate::typedarray_hook_slots::install_byte_dispatch();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_promise_api() {
    crate::promise::api_hooks::install();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_iterator_helpers() {
    crate::iterator_helpers::hooks::install();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_string_dispatch() {
    crate::object::install_string_dispatch();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_collection_dispatch() {
    crate::object::install_collection_dispatch();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_object_statics() {
    crate::object::global_this::member_slots::install_object();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_native_globals() {
    crate::object::native_module::global_hooks::install();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_runtime_install_object_values() {
    crate::object_value_doors::install();
}

#[cfg(test)]
mod installer_registration_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    per_test_global! {
        static A_RUNS: AtomicUsize = AtomicUsize::new(0);
        static B_RUNS: AtomicUsize = AtomicUsize::new(0);
    }
    extern "C" fn image_a() {
        A_RUNS.fetch_add(1, Ordering::SeqCst);
    }
    extern "C" fn image_b() {
        B_RUNS.fetch_add(1, Ordering::SeqCst);
    }

    /// A process linking several Perry images (a main program and precompiled
    /// worker programs) registers one installer per image; every one of them
    /// runs, so no image loses the features only it uses.
    #[test]
    fn every_registered_image_installer_runs() {
        crate::test_support::isolated_test(|| {
            super::js_runtime_register_feature_installer(image_a);
            super::js_runtime_register_feature_installer(image_b);
            super::js_runtime_register_feature_installer(image_a);
            super::run_feature_installer();
            assert_eq!(
                A_RUNS.load(Ordering::SeqCst),
                1,
                "the first image's installer ran once"
            );
            assert_eq!(
                B_RUNS.load(Ordering::SeqCst),
                1,
                "the last image's installer ran"
            );
        });
    }
}

/// `family_never`: a family is claimed never only when every registered
/// image claims it. The number of images, an image's registration index,
/// and the most there can be.
pub(crate) const MAX_IMAGES: usize = MAX_FEATURE_INSTALLERS;
pub(crate) fn registered_images() -> usize {
    FEATURE_INSTALLER_COUNT
        .load(Ordering::Acquire)
        .min(MAX_FEATURE_INSTALLERS)
}
pub(crate) fn image_index(installer: extern "C" fn()) -> Option<usize> {
    FEATURE_INSTALLERS[..registered_images()]
        .iter()
        .position(|slot| {
            slot.peek()
                .is_some_and(|known| known as usize == installer as usize)
        })
}
