//! Per-module native-module method-dispatch registry (devirtualization).
//! GENERATED scaffolding (native-module devirtualization, #5256). Each `js_nm_install_<m>()` is
//! dynamic dispatch owner of its `nm_dispatch_<m>` bucket fn. Statically selected
//! exports instead reference their own specialized bodies, so unused exports strip.
//! NOTHING here names all buckets together (that would re-pin everything).
use super::native_module_dispatch::{
    NmCtx, nm_dispatch_assert, nm_dispatch_async_hooks, nm_dispatch_bigint, nm_dispatch_buffer,
    nm_dispatch_bun, nm_dispatch_bun_ffi, nm_dispatch_child_process, nm_dispatch_cluster,
    nm_dispatch_console, nm_dispatch_crypto, nm_dispatch_dgram, nm_dispatch_dns,
    nm_dispatch_domain, nm_dispatch_events, nm_dispatch_fs, nm_dispatch_http,
    nm_dispatch_inspector, nm_dispatch_module, nm_dispatch_net, nm_dispatch_node_pty,
    nm_dispatch_os, nm_dispatch_path, nm_dispatch_perf, nm_dispatch_process, nm_dispatch_punycode,
    nm_dispatch_querystring, nm_dispatch_readline, nm_dispatch_repl, nm_dispatch_sea,
    nm_dispatch_sqlite, nm_dispatch_stream, nm_dispatch_timers, nm_dispatch_tls, nm_dispatch_tty,
    nm_dispatch_url, nm_dispatch_util, nm_dispatch_v8, nm_dispatch_vm, nm_dispatch_wasi,
    nm_dispatch_zlib,
};
use std::sync::atomic::{AtomicPtr, Ordering};

use perry_dispatch::native_module_bucket::{
    NativeModuleBucket as NmBucket, native_module_bucket as nm_module_index,
};

pub(crate) type NmDispatchFn = unsafe fn(&NmCtx, &str, &str) -> f64;

const NM_BUCKET_COUNT: usize = 41;
// #6580 merge: inserting BunFfi shifted every later NmBucket up one; keep this array
// big enough to index every variant (WorkerThreads is the last). Guard against silent overflow.
const _: () = assert!((NmBucket::WorkerThreads as usize) < NM_BUCKET_COUNT);

static NM_DISPATCH_REGISTRY: [AtomicPtr<()>; NM_BUCKET_COUNT] =
    [const { AtomicPtr::new(std::ptr::null_mut()) }; NM_BUCKET_COUNT];

per_test_global! {
    /// Test-only: suppress the `cfg(test)` lazy `js_nm_install_all()` fallback in
    /// the lookup fns below. The fallback exists so ordinary unit tests can
    /// dispatch without the codegen-emitted install — but it makes any test that
    /// asserts "path X armed bucket Y itself" vacuously green (the lookup self-
    /// heals). A test proving an arming obligation flips this on (RAII-guarded)
    /// so the registry state it observes is exactly what the code under test
    /// produced. See `tests::buffer_constructor_mint_arms_the_buffer_dispatch_bucket`.
    #[cfg(test)]
    pub(crate) static NM_TEST_DISABLE_LAZY_INSTALL: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
}

#[cfg(test)]
fn nm_lazy_install_enabled() -> bool {
    !NM_TEST_DISABLE_LAZY_INSTALL.load(Ordering::Relaxed)
}

/// Look up the installed per-module dispatch fn for `name`. `None` if unknown or
/// its `js_nm_install_<m>()` was never emitted (module not statically imported).
pub(crate) fn nm_dispatch_lookup(name: &str) -> Option<NmDispatchFn> {
    let b = nm_module_index(name)?;
    let p = NM_DISPATCH_REGISTRY[b as usize].load(Ordering::Relaxed);
    if !p.is_null() {
        return Some(unsafe { std::mem::transmute::<*mut (), NmDispatchFn>(p) });
    }
    // Unit tests call dispatch directly, without the codegen-emitted
    // `js_nm_install_<module>()` that precedes use in real programs. Lazily
    // populate so tests exercise the real registry path. (Not in production.)
    #[cfg(test)]
    if nm_lazy_install_enabled() {
        js_nm_install_all();
        let p = NM_DISPATCH_REGISTRY[b as usize].load(Ordering::Relaxed);
        if !p.is_null() {
            return Some(unsafe { std::mem::transmute::<*mut (), NmDispatchFn>(p) });
        }
    }
    None
}

#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_assert() {
    super::native_module::constant_getters::assert();
    nm_register_attach(
        NmBucket::Assert,
        super::native_module::callable_exports::nm_attach_assert,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Assert as usize].store(
        nm_dispatch_assert as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
/// Seed `globalThis.AsyncLocalStorage` with the `async_hooks` constructor
/// BEFORE any module init runs. Next.js's `node-environment-baseline.js` does
/// exactly this assignment, but only when its own init runs — and several
/// Next modules (including the bundled app-page runtime) snapshot
/// `globalThis.AsyncLocalStorage` at *their* module scope. Perry's eager init
/// order can run those snapshots first, leaving them with `undefined` and a
/// FakeAsyncLocalStorage that throws `Invariant: AsyncLocalStorage accessed in
/// runtime where it is not available` (Next E504) on the first request.
/// Emitted by codegen at the top of the entry `main`, so the value exists
/// before ANY module-scope code observes it. (Divergence note: Node itself
/// does not expose AsyncLocalStorage on globalThis; programs feature-detecting
/// its absence will see it present under Perry.)
///
/// The seed mints the constructor before any module init, so before the
/// `js_nm_install_async_hooks()` an `async_hooks` import emits: it arms that
/// bucket itself, or the mint is published without its statics and prototype
/// (`AsyncLocalStorage.snapshot()` threw "value is not a function", and
/// `AsyncLocalStorage.bind` fell through to `Function.prototype.bind`).
#[unsafe(no_mangle)]
pub extern "C" fn js_globalthis_seed_async_local_storage() {
    js_nm_install_async_hooks();
    // #7497 (same shape as the proven site in `js_get_global_this_builtin_value`):
    // both the export-value lookup and the key allocation below can collect, and
    // `global` is the RECEIVER of the store that follows. Root it and re-read the
    // address after the last allocation; root the constructor value too, since it
    // is live across the key allocation.
    let scope = crate::gc::RuntimeHandleScope::new();
    let global_handle = scope.root_nanbox_f64(crate::object::js_get_global_this());
    let ctor = crate::object::native_module::bound_native_callable_export_value(
        "async_hooks",
        "AsyncLocalStorage",
    );
    let ctor_handle = scope.root_nanbox_f64(ctor);
    let key = crate::string::js_string_from_bytes(b"AsyncLocalStorage".as_ptr(), 17);
    crate::object::js_object_set_field_by_name(
        crate::value::js_nanbox_get_pointer(global_handle.get_nanbox_f64())
            as *mut crate::object::ObjectHeader,
        key,
        ctor_handle.get_nanbox_f64(),
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_async_hooks() {
    super::native_module::constant_getters::async_hooks();
    crate::async_hook_slots::install();
    nm_register_attach(
        NmBucket::AsyncHooks,
        super::native_module::callable_exports::nm_attach_async_hooks,
    );
    NM_DISPATCH_REGISTRY[NmBucket::AsyncHooks as usize].store(
        nm_dispatch_async_hooks as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_bigint() {
    NM_DISPATCH_REGISTRY[NmBucket::Bigint as usize].store(
        nm_dispatch_bigint as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_buffer() {
    super::native_module::constant_getters::buffer();
    NM_DISPATCH_REGISTRY[NmBucket::Buffer as usize].store(
        nm_dispatch_buffer as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
/// bun:ffi (#6562).
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_bun_ffi() {
    super::native_module::constant_getters::bun_ffi();
    NM_DISPATCH_REGISTRY[NmBucket::BunFfi as usize].store(
        nm_dispatch_bun_ffi as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_bun() {
    NM_DISPATCH_REGISTRY[NmBucket::Bun as usize].store(
        nm_dispatch_bun as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_child_process() {
    crate::feature_hooks::install_json_engine();
    js_nm_install_events();
    nm_register_attach(
        NmBucket::ChildProcess,
        super::native_module::constructor_shapes::nm_attach_child_process,
    );
    NM_DISPATCH_REGISTRY[NmBucket::ChildProcess as usize].store(
        nm_dispatch_child_process as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_ctor(NmBucket::ChildProcess, nm_ctor_child_process);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_cluster() {
    crate::cluster::install_default_value();
    crate::feature_hooks::install_json_engine();
    js_nm_install_events();
    nm_register_const(
        NmBucket::Cluster,
        super::native_module::constants::nm_const_cluster,
    );
    nm_register_attach(
        NmBucket::Cluster,
        super::native_module::constructor_shapes::nm_attach_cluster,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Cluster as usize].store(
        nm_dispatch_cluster as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_ctor(NmBucket::Cluster, nm_ctor_cluster);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_console() {
    NM_DISPATCH_REGISTRY[NmBucket::Console as usize].store(
        nm_dispatch_console as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_const(
        NmBucket::Console,
        super::native_module::constants::nm_const_console,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_crypto() {
    super::native_module::constant_getters::crypto();
    nm_register_ctor(
        NmBucket::Crypto,
        super::native_module_dispatch::nm_ctor_crypto,
    );
    js_nm_install_stream();
    nm_register_attach(
        NmBucket::Crypto,
        super::native_module::constructor_shapes::nm_attach_crypto,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Crypto as usize].store(
        nm_dispatch_crypto as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_dgram() {
    js_nm_install_events();
    nm_register_attach(
        NmBucket::Dgram,
        super::native_module::constructor_shapes::nm_attach_dgram,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Dgram as usize].store(
        nm_dispatch_dgram as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_dns() {
    super::native_module::constant_getters::dns();
    nm_register_attach(NmBucket::Dns, crate::dns::resolver::attach);
    NM_DISPATCH_REGISTRY[NmBucket::Dns as usize].store(
        nm_dispatch_dns as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_domain() {
    super::native_module::constant_getters::domain();
    js_nm_install_events();
    nm_register_attach(
        NmBucket::Domain,
        super::native_module::constructor_shapes::nm_attach_domain,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Domain as usize].store(
        nm_dispatch_domain as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_events() {
    super::native_module::constant_getters::events();
    js_nm_install_async_hooks();
    crate::stream_hooks::install_emitter();
    super::native_module::install_nm_ee_ops();
    nm_register_ctor(NmBucket::Events, nm_ctor_events);
    nm_register_attach(
        NmBucket::Events,
        super::native_module::constructor_shapes::nm_attach_events,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Events as usize].store(
        nm_dispatch_events as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_fs() {
    // The root scanners belong to the calling thread, the rest to the process.
    crate::fs::register_roots();
    if nm_attached(NmBucket::Fs) {
        js_nm_install_stream();
        return;
    }
    super::native_module::constant_getters::fs();
    crate::fs::install_roots();
    js_nm_install_stream();
    NM_DISPATCH_REGISTRY[NmBucket::Fs as usize]
        .store(nm_dispatch_fs as NmDispatchFn as *mut (), Ordering::Relaxed);
    nm_register_ctor(NmBucket::Fs, nm_ctor_fs);
    nm_register_attach(
        NmBucket::Fs,
        super::native_module::constructor_shapes::nm_attach_fs,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_http() {
    js_nm_install_stream();
    js_nm_install_net();
    js_nm_install_tls();
    nm_register_attach(
        NmBucket::Http,
        super::native_module::constructor_shapes::nm_attach_http,
    );
    nm_register_const(
        NmBucket::Http,
        super::native_module::constants::nm_const_http,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Http as usize].store(
        nm_dispatch_http as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_inspector() {
    js_nm_install_events();
    nm_register_attach(
        NmBucket::Inspector,
        super::native_module::constructor_shapes::nm_attach_inspector,
    );
    nm_register_const(
        NmBucket::Inspector,
        super::native_module::constants::nm_const_inspector,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Inspector as usize].store(
        nm_dispatch_inspector as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_module() {
    super::native_module::constant_getters::module();
    crate::feature_hooks::install_url_values();
    crate::feature_hooks::install_json_engine();
    nm_register_attach(
        NmBucket::Module,
        super::native_module::callable_exports::nm_attach_module,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Module as usize].store(
        nm_dispatch_module as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_net() {
    super::native_module::constant_getters::net();
    #[cfg(not(target_arch = "wasm32"))]
    crate::turnloop_net::install();
    js_nm_install_stream();
    nm_register_attach(
        NmBucket::Net,
        super::native_module::constructor_shapes::nm_attach_net,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Net as usize].store(
        nm_dispatch_net as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_ctor(NmBucket::Net, super::native_module_dispatch::nm_ctor_net);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_node_pty() {
    NM_DISPATCH_REGISTRY[NmBucket::NodePty as usize].store(
        nm_dispatch_node_pty as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_os() {
    super::native_module::constant_getters::os();
    NM_DISPATCH_REGISTRY[NmBucket::Os as usize]
        .store(nm_dispatch_os as NmDispatchFn as *mut (), Ordering::Relaxed);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_path() {
    super::native_module::constant_getters::path();
    NM_DISPATCH_REGISTRY[NmBucket::Path as usize].store(
        nm_dispatch_path as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_perf() {
    super::native_module::constant_getters::perf();
    nm_register_attach(
        NmBucket::Perf,
        super::native_module::callable_exports::nm_attach_perf_hooks,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Perf as usize].store(
        nm_dispatch_perf as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_process() {
    NM_DISPATCH_REGISTRY[NmBucket::Process as usize].store(
        nm_dispatch_process as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    crate::process::arm_process_stdio_properties();
    nm_register_const(
        NmBucket::Process,
        super::native_module::constants::nm_const_process,
    );
}

/// Install the dispatch surface behind the `process` / `console` / `performance`
/// VALUES (binary size). The namespaces exist from realm bootstrap, but their
/// runtime dispatch buckets are only needed once a program holds one as a
/// value — `const p = process; p.exit()`, `console[m](…)`, `globalThis.process`,
/// `const t = performance; t.now()` — because direct `process.x` /
/// `console.log(…)` member forms lower to intrinsics. Codegen emits this (or
/// the per-module installer) at every such value site; the dyn-eval and
/// `node:vm` entry points call it because interpreted code can reach either
/// global by name.
#[unsafe(no_mangle)]
pub extern "C" fn js_install_global_value_surfaces() {
    js_nm_install_process();
    js_nm_install_console();
    js_nm_install_perf();
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_punycode() {
    super::native_module::constant_getters::punycode();
    NM_DISPATCH_REGISTRY[NmBucket::Punycode as usize].store(
        nm_dispatch_punycode as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_querystring() {
    super::native_module::constant_getters::querystring();
    NM_DISPATCH_REGISTRY[NmBucket::Querystring as usize].store(
        nm_dispatch_querystring as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
/// Promise interfaces own their constructor decoration without retaining the
/// callback module's dispatcher and unrelated exports.
pub(crate) fn install_readline_constructor_metadata() {
    crate::stream_hooks::install();
    super::native_module::install_nm_ee_ops();
    nm_register_attach(
        NmBucket::Readline,
        super::native_module::constructor_shapes::nm_attach_readline,
    );
    nm_register_ctor(NmBucket::Readline, nm_ctor_readline);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_readline() {
    super::native_module::constant_getters::readline();
    js_nm_install_events();
    nm_register_attach(
        NmBucket::Readline,
        super::native_module::constructor_shapes::nm_attach_readline,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Readline as usize].store(
        nm_dispatch_readline as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_ctor(NmBucket::Readline, nm_ctor_readline);
    // `readline.promises` resolves through the readline/promises registry.
    crate::node_submodules::arm_readline_promises();
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_repl() {
    super::native_module::constant_getters::repl();
    js_nm_install_events();
    js_nm_install_readline();
    nm_register_attach(
        NmBucket::Repl,
        super::native_module::constructor_shapes::nm_attach_repl,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Repl as usize].store(
        nm_dispatch_repl as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_ctor(NmBucket::Repl, nm_ctor_repl);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_sea() {
    NM_DISPATCH_REGISTRY[NmBucket::Sea as usize].store(
        nm_dispatch_sea as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_sqlite() {
    super::native_module::constant_getters::sqlite();
    nm_register_attach(
        NmBucket::Sqlite,
        super::native_module::callable_exports::nm_attach_sqlite,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Sqlite as usize].store(
        nm_dispatch_sqlite as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_stream() {
    if nm_attached(NmBucket::Stream) {
        // A thread older than the first run of `js_nm_install_async_hooks` has
        // no root scanner for it from `gc_init`.
        crate::async_hook_slots::register_installed_roots();
        return;
    }
    super::native_module::constant_getters::stream();
    js_nm_install_events();
    crate::stream_hooks::install();
    super::native_module::install_nm_ee_ops();
    NM_DISPATCH_REGISTRY[NmBucket::Stream as usize].store(
        nm_dispatch_stream as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_ctor(NmBucket::Stream, nm_ctor_stream);
    install_stream_constructor_metadata();
    nm_register_attach(
        NmBucket::Stream,
        super::native_module::constructor_shapes::nm_attach_stream,
    );
}

/// Explicit-this construction belongs to each stream constructor, including
/// a statically selected export that has no containing module dispatcher.
pub(crate) fn install_stream_constructor_metadata() {
    // `black_box` for the reason `js_nm_enable_install_all` gives: this is the
    // only value ever stored to the single-pointer slot, and without it
    // whole-program optimization devirtualizes the load in
    // `nm_stream_subclass_init` into a direct call, re-pinning node_stream.
    let init = std::hint::black_box(
        super::native_this_alias::node_stream_subclass_init as NmStreamSubclassInitFn,
    );
    NM_STREAM_SUBCLASS_INIT.store(init as *mut (), Ordering::Relaxed);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_timers() {
    super::native_module::constant_getters::timers();
    // `timers.promises` resolves through the timers/promises registry.
    crate::node_submodules::js_node_submod_install_timers_promises();
    NM_DISPATCH_REGISTRY[NmBucket::Timers as usize].store(
        nm_dispatch_timers as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_tls() {
    js_nm_install_stream();
    js_nm_install_net();
    nm_register_const(NmBucket::Tls, super::native_module::constants::nm_const_tls);
    nm_register_attach(
        NmBucket::Tls,
        super::native_module::constructor_shapes::nm_attach_tls,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Tls as usize].store(
        nm_dispatch_tls as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_ctor(NmBucket::Tls, nm_ctor_tls);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_tty() {
    js_nm_install_stream();
    js_nm_install_net();
    nm_register_attach(
        NmBucket::Tty,
        super::native_module::constructor_shapes::nm_attach_tty,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Tty as usize].store(
        nm_dispatch_tty as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_ctor(NmBucket::Tty, nm_ctor_tty);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_url() {
    super::native_module::constant_getters::url();
    crate::feature_hooks::install_url_values();
    crate::feature_hooks::js_runtime_install_global_url();
    crate::feature_hooks::install_json_engine();
    NM_DISPATCH_REGISTRY[NmBucket::Url as usize].store(
        nm_dispatch_url as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
/// Whether the program has read an export of `node:util` as a value, so the
/// function objects of its exports can be called.
pub(crate) fn nm_util_installed() -> bool {
    !NM_DISPATCH_REGISTRY[NmBucket::Util as usize]
        .load(Ordering::Relaxed)
        .is_null()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_util() {
    super::native_module::constant_getters::util();
    nm_register_attach(
        NmBucket::Util,
        super::native_module::callable_exports::nm_attach_util,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Util as usize].store(
        nm_dispatch_util as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_v8() {
    nm_register_ctor(NmBucket::V8, crate::node_v8::serde_constructor);
    nm_register_attach(NmBucket::V8, crate::node_v8::attach_v8_constructor);
    // `black_box`: the only value the slot ever holds, see
    // `install_stream_constructor_metadata`.
    let init = std::hint::black_box(crate::node_v8::serde_subclass_init as NmV8SubclassInitFn);
    NM_V8_SUBCLASS_INIT.store(init as *mut (), Ordering::Relaxed);
    super::native_module::constant_getters::v8();
    crate::feature_hooks::install_json_engine();
    NM_DISPATCH_REGISTRY[NmBucket::V8 as usize]
        .store(nm_dispatch_v8 as NmDispatchFn as *mut (), Ordering::Relaxed);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_vm() {
    super::native_module::constant_getters::vm();
    NM_DISPATCH_REGISTRY[NmBucket::Vm as usize]
        .store(nm_dispatch_vm as NmDispatchFn as *mut (), Ordering::Relaxed);
    nm_register_ctor(NmBucket::Vm, nm_ctor_vm);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_wasi() {
    super::native_module::constant_getters::wasi();
    crate::wasi_hook_slots::install();
    nm_register_attach(
        NmBucket::Wasi,
        super::native_module::callable_exports::nm_attach_wasi,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Wasi as usize].store(
        nm_dispatch_wasi as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_ctor(NmBucket::Wasi, nm_ctor_wasi);
}
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_zlib() {
    js_nm_install_stream();
    nm_register_attach(
        NmBucket::Zlib,
        super::native_module::constructor_shapes::nm_attach_zlib,
    );
    nm_register_const(
        NmBucket::Zlib,
        super::native_module::constants::nm_const_zlib,
    );
    NM_DISPATCH_REGISTRY[NmBucket::Zlib as usize].store(
        nm_dispatch_zlib as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_worker_threads() {
    super::native_module::constant_getters::worker_threads();
    js_nm_install_events();
    NM_DISPATCH_REGISTRY[NmBucket::WorkerThreads as usize].store(
        super::native_module::worker_environment::dispatch as NmDispatchFn as *mut (),
        Ordering::Relaxed,
    );
    nm_register_attach(
        NmBucket::WorkerThreads,
        super::native_module::constructor_shapes::nm_attach_worker,
    );
}

/// Dynamic-require fallback: register every bucket. Emitted by codegen only when
/// a native module is imported under an unanalyzable (dynamic) name.
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_all() {
    js_nm_install_constants();
    js_nm_install_assert();
    js_nm_install_async_hooks();
    js_nm_install_bigint();
    js_nm_install_buffer();
    js_nm_install_bun();
    js_nm_install_bun_ffi();
    js_nm_install_child_process();
    js_nm_install_cluster();
    js_nm_install_console();
    js_nm_install_crypto();
    js_nm_install_dgram();
    js_nm_install_dns();
    js_nm_install_domain();
    js_nm_install_events();
    js_nm_install_fs();
    js_nm_install_http();
    js_nm_install_inspector();
    js_nm_install_module();
    js_nm_install_net();
    js_nm_install_node_pty();
    js_nm_install_os();
    js_nm_install_path();
    js_nm_install_perf();
    js_nm_install_process();
    js_nm_install_punycode();
    js_nm_install_querystring();
    js_nm_install_readline();
    js_nm_install_repl();
    js_nm_install_sea();
    js_nm_install_sqlite();
    js_nm_install_stream();
    js_nm_install_timers();
    js_nm_install_tls();
    js_nm_install_tty();
    js_nm_install_url();
    js_nm_install_util();
    js_nm_install_v8();
    js_nm_install_vm();
    js_nm_install_wasi();
    js_nm_install_zlib();
    js_nm_install_worker_threads();
}

// ── Dynamic-require install-all hook ───────────────────────────────────────
// `js_nm_install_all` names every bucket, so it must NOT be statically reachable
// from any always-linked function (the runtime builtin resolver is linked into
// every program via `process.getBuiltinModule`). Instead it is reached only
// through this indirect pointer, set by `js_nm_enable_install_all()` which
// codegen emits ONLY when the program uses dynamic `require`/`getBuiltinModule`.
// Programs without dynamic builtin require never reference the setter → both it
// and `js_nm_install_all` dead-strip, preserving precise per-module stripping.
static NM_INSTALL_ALL_HOOK: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

/// Arm the install-all fallback. Sole static reference to `js_nm_install_all`.
/// Emitted by codegen at dynamic require / getBuiltinModule lowering sites.
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_enable_install_all() {
    // `black_box` hides that the stored value is `js_nm_install_all`. Without it,
    // whole-program optimization proves this is the only value ever written to
    // the single-pointer NM_INSTALL_ALL_HOOK and speculatively DEVIRTUALIZES the
    // indirect call in `nm_run_install_all_hook` into a direct `js_nm_install_all`
    // reference — re-pinning every bucket in programs that merely LINK the
    // resolver (every program, via the process method table). The opaque pointer
    // keeps the call genuinely indirect, so `js_nm_install_all` is reachable only
    // through THIS setter, which only getBuiltinModule/require callers emit.
    // (The per-bucket NM_DISPATCH_REGISTRY array is immune — its loads are indexed
    // by a runtime bucket id, so the optimizer can't pin a specific slot's fn.)
    let f = std::hint::black_box(js_nm_install_all as extern "C" fn());
    NM_INSTALL_ALL_HOOK.store(f as *mut (), Ordering::Relaxed);
}

/// Run the install-all fallback if armed. References only the pointer — never
/// `js_nm_install_all` directly — so it pins nothing on its own.
pub(crate) fn nm_run_install_all_hook() {
    let p = NM_INSTALL_ALL_HOOK.load(Ordering::Relaxed);
    if !p.is_null() {
        unsafe { std::mem::transmute::<*mut (), extern "C" fn()>(p)() };
    }
}

// ── Per-module constructor registry (devirt phase 2) ───────────────────────
// `new <namespace>.<Ctor>()` for node-module-namespaced constructors. Mirrors
// the method-dispatch registry: populated by `js_nm_install_<module>()` (only
// the 8 ctor-owning buckets register a fn), looked up by `js_new_function_construct`.
use super::class_registry::{
    nm_ctor_child_process, nm_ctor_cluster, nm_ctor_events, nm_ctor_fs, nm_ctor_readline,
    nm_ctor_repl, nm_ctor_stream, nm_ctor_tls, nm_ctor_tty, nm_ctor_vm, nm_ctor_wasi,
};

type NmCtorFn = unsafe fn(&str, &str, *const f64, usize) -> Option<f64>;

static NM_CTOR_REGISTRY: [AtomicPtr<()>; NM_BUCKET_COUNT] =
    [const { AtomicPtr::new(std::ptr::null_mut()) }; NM_BUCKET_COUNT];

/// Look up the installed per-module constructor fn for `module`. `None` if the
/// module owns no namespaced constructors or its install was never emitted.
pub(crate) fn nm_ctor_lookup(module: &str) -> Option<NmCtorFn> {
    // `readline/promises` (and friends) bucket on the first path segment.
    let b = nm_module_index(module)
        .or_else(|| nm_module_index(module.split('/').next().unwrap_or(module)))?;
    let p = NM_CTOR_REGISTRY[b as usize].load(Ordering::Relaxed);
    if !p.is_null() {
        return Some(unsafe { std::mem::transmute::<*mut (), NmCtorFn>(p) });
    }
    // See nm_dispatch_lookup: unit tests construct directly without the codegen
    // install; lazily populate so tests exercise the real registry.
    #[cfg(test)]
    if nm_lazy_install_enabled() {
        js_nm_install_all();
        let p = NM_CTOR_REGISTRY[b as usize].load(Ordering::Relaxed);
        if !p.is_null() {
            return Some(unsafe { std::mem::transmute::<*mut (), NmCtorFn>(p) });
        }
    }
    None
}

/// Register a bucket's constructor fn. Called from the relevant
/// `js_nm_install_<module>()` so a ctor is reachable only when its module is
/// imported. `black_box` is unnecessary here (array slot indexed by a runtime
/// bucket id, like NM_DISPATCH_REGISTRY — not speculatively devirtualizable).
fn nm_register_ctor(b: NmBucket, f: NmCtorFn) {
    NM_CTOR_REGISTRY[b as usize].store(f as *mut (), Ordering::Relaxed);
}

type NmStreamSubclassInitFn = fn(&str, f64, f64) -> bool;

/// The stream bucket's subclass-init shim (`Readable.call(this, opts)`, a
/// dynamic `super(opts)` onto a stream base). Registered by
/// `js_nm_install_stream` so the always-linked call paths that reach it do not
/// pin node_stream into programs that never import `stream`.
static NM_STREAM_SUBCLASS_INIT: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

/// Run the installed stream subclass-init shim for stream base `method` on
/// `this`. False when `method` is no stream base or `stream` was never
/// installed (then no stream base callee can exist either).
pub(crate) fn nm_stream_subclass_init(method: &str, this: f64, opts: f64) -> bool {
    let p = NM_STREAM_SUBCLASS_INIT.load(Ordering::Relaxed);
    // See nm_dispatch_lookup: unit tests run without the codegen install.
    #[cfg(test)]
    let p = if p.is_null() && nm_lazy_install_enabled() {
        js_nm_install_all();
        NM_STREAM_SUBCLASS_INIT.load(Ordering::Relaxed)
    } else {
        p
    };
    if p.is_null() {
        return false;
    }
    let f = unsafe { std::mem::transmute::<*mut (), NmStreamSubclassInitFn>(p) };
    f(method, this, opts)
}

type NmV8SubclassInitFn = unsafe fn(&str, f64, *const f64, usize) -> bool;

/// The v8 bucket's subclass init (`super(...)` onto `v8.Serializer` and the
/// other codec classes). Every read of one of those constructors runs
/// `js_nm_install_v8`, so a program without them links no codec through the
/// always-linked `super` path.
static NM_V8_SUBCLASS_INIT: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

/// Give `this` the state of the v8 codec class `name`, constructed with the
/// `args_len` values at `args`. False when `name` is no codec class.
pub(crate) unsafe fn nm_v8_subclass_init(
    name: &str,
    this: f64,
    args: *const f64,
    args_len: usize,
) -> bool {
    let p = NM_V8_SUBCLASS_INIT.load(Ordering::Relaxed);
    if p.is_null() {
        return false;
    }
    let init = std::mem::transmute::<*mut (), NmV8SubclassInitFn>(p);
    init(name, this, args, args_len)
}

/// Per-module callable-export "attach" handlers: prototype/statics decoration
/// for bound module exports (`stream.Readable`'s prototype tower,
/// `sqlite.DatabaseSync`'s methods, `AsyncLocalStorage.bind`, …). A per-module ladder
/// inside `callable_exports::bound_native_callable_export_value` would statically pin every
/// module's attach machinery (and through stream, the whole readable/pipeline tower) into any
/// binary that could mint ANY bound export, so each module registers its own handler.
/// Registered by the same `js_nm_install_<module>()` the dispatch/ctor
/// registries use — sound because `bound_native_callable_export_value` is
/// only reached through a module's namespace, which exists only after its
/// install ran. Signature: (property_name, value, closure_addr) → possibly
/// relocated value (attach helpers may allocate/evacuate).
pub(crate) type NmAttachFn = unsafe fn(&str, f64, usize) -> f64;

per_test_global! {
    static NM_ATTACH_REGISTRY: [AtomicPtr<()>; NM_BUCKET_COUNT] =
        [const { AtomicPtr::new(std::ptr::null_mut()) }; NM_BUCKET_COUNT];
}

pub(crate) fn nm_attach_lookup(module: &str) -> Option<NmAttachFn> {
    let b = nm_module_index(module)
        .or_else(|| nm_module_index(module.split('/').next().unwrap_or(module)))?;
    let p = NM_ATTACH_REGISTRY[b as usize].load(Ordering::Relaxed);
    if !p.is_null() {
        return Some(unsafe { std::mem::transmute::<*mut (), NmAttachFn>(p) });
    }
    #[cfg(test)]
    if nm_lazy_install_enabled() {
        js_nm_install_all();
        let p = NM_ATTACH_REGISTRY[b as usize].load(Ordering::Relaxed);
        if !p.is_null() {
            return Some(unsafe { std::mem::transmute::<*mut (), NmAttachFn>(p) });
        }
    }
    None
}

/// Register a bucket's attach fn (runtime-indexed array slot — not
/// speculatively devirtualizable, same as the ctor registry).
fn nm_register_attach(b: NmBucket, f: NmAttachFn) {
    NM_ATTACH_REGISTRY[b as usize].store(f as *mut (), Ordering::Release);
}

/// Did an install that registers `b`'s attach fn last run to its end, on any
/// thread? What that install stored before is then visible here.
fn nm_attached(b: NmBucket) -> bool {
    !NM_ATTACH_REGISTRY[b as usize]
        .load(Ordering::Acquire)
        .is_null()
}

/// Per-module constant/value-export resolvers for `get_native_module_constant`
/// (binary size): that hub is live in every binary through the `console` /
/// `process` namespaces, so a module's arms live here instead and are linked
/// only when its `js_nm_install_<module>()` is.
pub(crate) type NmConstFn = unsafe fn(&str, &str, f64, bool) -> Option<f64>;

static NM_CONST_REGISTRY: [AtomicPtr<()>; NM_BUCKET_COUNT] =
    [const { AtomicPtr::new(std::ptr::null_mut()) }; NM_BUCKET_COUNT];

/// Sub-namespace tags whose bucket is their parent module's.
fn nm_const_bucket(module: &str) -> Option<NmBucket> {
    match module {
        "zlib.constants" => Some(NmBucket::Zlib),
        _ => nm_module_index(module),
    }
}

pub(crate) fn nm_const_lookup(module: &str) -> Option<NmConstFn> {
    let b = nm_const_bucket(module)?;
    let p = NM_CONST_REGISTRY[b as usize].load(Ordering::Relaxed);
    if !p.is_null() {
        return Some(unsafe { std::mem::transmute::<*mut (), NmConstFn>(p) });
    }
    #[cfg(test)]
    if nm_lazy_install_enabled() {
        js_nm_install_all();
        let p = NM_CONST_REGISTRY[b as usize].load(Ordering::Relaxed);
        if !p.is_null() {
            return Some(unsafe { std::mem::transmute::<*mut (), NmConstFn>(p) });
        }
    }
    None
}

fn nm_register_const(b: NmBucket, f: NmConstFn) {
    NM_CONST_REGISTRY[b as usize].store(f as *mut (), Ordering::Relaxed);
}

/// The legacy aggregate constants module has no method-dispatch bucket.
#[unsafe(no_mangle)]
pub extern "C" fn js_nm_install_constants() {
    super::native_module::constant_getters::constants();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A later setup of `fs` or `stream` stores nothing again, but it still
    /// registers the root scanners of the thread it runs on. A thread that ran
    /// `gc_init` before the first setup has none of them. The installs of a
    /// test build are per thread, so this one stands in for such a thread by
    /// dropping its scanners after the first setup.
    #[test]
    fn a_later_fs_or_stream_setup_registers_the_thread_scanners() {
        const ASYNC_HOOKS: &str = "async_hooks_mutable_root_scanner";
        const FS: &str = "crate::fs::scan_fs_handle_roots_mut";
        std::thread::spawn(|| {
            js_nm_install_fs();
            for (setup, scanners) in [
                (js_nm_install_stream as extern "C" fn(), &[ASYNC_HOOKS][..]),
                (js_nm_install_fs, &[ASYNC_HOOKS, FS][..]),
            ] {
                assert!(nm_attached(NmBucket::Fs) && nm_attached(NmBucket::Stream));
                crate::gc::drop_mutable_root_scanners_for_test();
                setup();
                let names = crate::gc::mutable_root_scanner_names_for_test();
                for name in scanners {
                    assert!(names.contains(name), "{name} is missing after the setup");
                }
            }
        })
        .join()
        .unwrap();
    }

    /// #6924 acceptance: minting the global `Buffer` constructor value must arm
    /// the buffer dispatch bucket ITSELF. `Buffer` is a global — a program that
    /// never imports `buffer` still mints its bound statics (`Buffer.from`
    /// captured as a value, `class MyBuf extends Buffer` inherited statics),
    /// and those dispatch by name through `nm_dispatch_lookup("buffer.Buffer")`.
    /// Before the fix nothing armed the bucket on that path, so every such call
    /// silently returned `undefined`.
    ///
    /// The gap-suite twin (`node-suite/buffer/extends-buffer-statics.ts`) covers
    /// the end-to-end program shape but is tag-gated; this test is the per-PR
    /// gate. Three resets make the assertion non-vacuous (sabotage-verified:
    /// removing the mint's install call turns this red):
    /// - the thread-local ctor cache, else a prior same-thread mint
    ///   early-returns before the install;
    /// - the bucket slot, else another test's arming lingers;
    /// - the `cfg(test)` lazy install-all (RAII-suppressed), else the
    ///   `nm_attach_lookup` the mint performs self-heals the whole registry
    ///   and the test cannot fail.
    ///   The brief null window on the process-global slot is unobservable under
    ///   CI's serial `RUST_TEST_THREADS=1` mode.
    #[test]
    fn buffer_constructor_mint_arms_the_buffer_dispatch_bucket() {
        struct LazyInstallGuard;
        impl Drop for LazyInstallGuard {
            fn drop(&mut self) {
                NM_TEST_DISABLE_LAZY_INSTALL.store(false, Ordering::Relaxed);
            }
        }
        NM_TEST_DISABLE_LAZY_INSTALL.store(true, Ordering::Relaxed);
        let _guard = LazyInstallGuard;

        super::super::native_module::BUFFER_CONSTRUCTOR_VALUE.with(|slot| slot.set(0));
        NM_DISPATCH_REGISTRY[NmBucket::Buffer as usize]
            .store(std::ptr::null_mut(), Ordering::Relaxed);

        let ctor = super::super::native_module::buffer_constructor_value();
        assert_ne!(
            ctor.to_bits(),
            crate::value::TAG_UNDEFINED,
            "Buffer constructor mint failed outright"
        );

        assert!(
            !NM_DISPATCH_REGISTRY[NmBucket::Buffer as usize]
                .load(Ordering::Relaxed)
                .is_null(),
            "buffer_constructor_value() must arm the buffer dispatch bucket: \
             its bound statics dispatch through nm_dispatch_lookup(\"buffer.Buffer\"), \
             and no import-emitted js_nm_install_buffer exists on the global-Buffer path"
        );
    }

    /// The `globalThis.AsyncLocalStorage` seed runs at the top of a Next.js
    /// program's `main`, before any module init — so before any import-emitted
    /// `js_nm_install_async_hooks`. It must arm the `async_hooks` attach bucket
    /// itself: the constructor it mints is the canonical one every later read
    /// returns, and a mint made with the bucket empty is published without its
    /// statics (`snapshot`/`bind`) and its prototype. Resets as in the buffer
    /// test: the thread-local export cache, the bucket slot, and the `cfg(test)`
    /// lazy install-all (RAII-suppressed), else the lookup self-heals.
    #[test]
    fn async_local_storage_seed_arms_the_async_hooks_attach_bucket() {
        struct LazyInstallGuard;
        impl Drop for LazyInstallGuard {
            fn drop(&mut self) {
                NM_TEST_DISABLE_LAZY_INSTALL.store(false, Ordering::Relaxed);
            }
        }
        NM_TEST_DISABLE_LAZY_INSTALL.store(true, Ordering::Relaxed);
        let _guard = LazyInstallGuard;

        super::super::native_module::NATIVE_CALLABLE_EXPORTS
            .with(|c| c.borrow_mut().remove("async_hooks\0AsyncLocalStorage"));
        NM_ATTACH_REGISTRY[NmBucket::AsyncHooks as usize]
            .store(std::ptr::null_mut(), Ordering::Relaxed);

        js_globalthis_seed_async_local_storage();

        let ctor = super::super::native_module::bound_native_callable_export_value(
            "async_hooks",
            "AsyncLocalStorage",
        );
        let addr = crate::value::js_nanbox_get_pointer(ctor) as usize;
        for method in ["snapshot", "bind"] {
            assert!(
                crate::closure::closure_get_own_dynamic_prop(addr, method).is_some(),
                "the seeded AsyncLocalStorage must carry its own static `{method}`"
            );
        }
    }

    /// #9202: `node:test`'s `run()` hands the caller a `node:stream` Readable,
    /// so the runner must arm the stream attach bucket ITSELF instead of
    /// inheriting it from a `node:stream` import the program may never make.
    /// Pre-fix nothing armed it on that path, so `Readable.prototype` was built
    /// without its method set and `for await (const e of run({ files: [] }))`
    /// threw `TypeError: value is not iterable`. The node-suite twin
    /// (`test/runner/api/run-empty`) covers the program shape end to end; this
    /// is the per-PR gate. The same two resets the sibling test needs apply:
    /// the bucket slot, else another test's arming lingers, and the `cfg(test)`
    /// lazy install-all (RAII-suppressed), else the `nm_attach_lookup` inside
    /// the runner self-heals the registry and the assertion cannot fail.
    #[test]
    fn node_test_run_arms_the_stream_attach_bucket_itself() {
        struct LazyInstallGuard;
        impl Drop for LazyInstallGuard {
            fn drop(&mut self) {
                NM_TEST_DISABLE_LAZY_INSTALL.store(false, Ordering::Relaxed);
            }
        }
        NM_TEST_DISABLE_LAZY_INSTALL.store(true, Ordering::Relaxed);
        let _guard = LazyInstallGuard;

        NM_ATTACH_REGISTRY[NmBucket::Stream as usize]
            .store(std::ptr::null_mut(), Ordering::Relaxed);

        let _stream = crate::node_submodules::test::runner::thunk_test_run(
            std::ptr::null(),
            crate::closure::plain_call_receiver(),
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );

        assert!(
            !NM_ATTACH_REGISTRY[NmBucket::Stream as usize]
                .load(Ordering::Relaxed)
                .is_null(),
            "thunk_test_run() must arm the node:stream attach bucket: it hands \
             the caller a node:stream Readable, and a program that imports only \
             node:test emits no js_nm_install_stream of its own"
        );
    }
}
