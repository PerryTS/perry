//! Link-time feature installation.
//!
//! The always-live stdlib hubs (`js_handle_method_dispatch` and its property
//! siblings, the async pump, `js_stdlib_init_dispatch`) must not name an
//! optional subsystem directly. A direct reference keeps that subsystem alive
//! in every program linked against the prebuilt full-feature archive — the one
//! an installed `perry` links when it has no workspace to rebuild from — so a
//! program that never touches sqlite or WebCrypto still carried both.
//!
//! Each optional feature instead fills [`Hook`] slots from its own
//! `js_stdlib_install_<feature>` entry point. The hubs call through the slots,
//! and a slot nobody filled is a null check, so an uninstalled feature's code
//! is unreferenced and the linker drops it. The compiler decides which install
//! entry points to call: perry's link step generates an object whose static
//! constructor registers an installer through
//! [`js_stdlib_register_feature_installer`], and `js_stdlib_init_dispatch` runs
//! it. The installer calls the program's required features on a prebuilt link,
//! or [`js_stdlib_install_compiled`] on an auto-optimized link, where the
//! archive was already built with exactly the needed features.
//!
//! An install covers only its own feature. The compiler expands the program's
//! features through this crate's `[features]` table before choosing installs,
//! so `web-fetch` also installs `bundled-streams` and `turnloop-http-client`
//! without this module restating Cargo's implications. The installable names
//! are listed in perry's `stdlib_installs.rs`; a test there keeps that list
//! and the `js_stdlib_install_*` functions below in step.
//!
//! Slots are fixed per hub position, so the dispatch order is the one the hubs
//! spell out regardless of the order features are installed in, and every
//! install is idempotent.

/// The runtime's hook slot type, shared so both crates' hubs use one
/// implementation.
pub(crate) use perry_runtime::feature_hooks::Hook;

/// A hub arm that may claim a method call on a native handle.
pub(crate) type MethodArm = unsafe fn(i64, &str, &[f64]) -> Option<f64>;
/// A method arm that runs before the hub copies the name and arguments.
pub(crate) type RawMethodArm = unsafe fn(i64, *const u8, usize, *const f64, usize) -> Option<f64>;
/// A hub arm that may claim a property read on a native handle.
pub(crate) type PropertyArm = unsafe fn(i64, &str) -> Option<f64>;
/// A hub arm that may claim a property write; `true` means claimed.
pub(crate) type PropertySetArm = unsafe fn(i64, &str, f64) -> bool;
/// A hub arm answering a whole-handle query (own keys, prototype).
pub(crate) type HandleArm = unsafe fn(i64) -> Option<f64>;

/// Run `$body` once per process. Every install goes through this, so calling
/// an install twice (directly and through an implying feature) is harmless.
// Unused only in a build with no optional feature at all.
#[allow(unused_macros)]
macro_rules! install_once {
    ($body:block) => {{
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| $body);
    }};
}

/// The installer the program's generated object registered (see
/// [`js_stdlib_register_feature_installer`]).
static FEATURE_INSTALLER: Hook<extern "C" fn()> = Hook::empty();

/// Called from a static constructor in the object perry's link step generates
/// for every program that links this archive. Only stores the pointer: it runs
/// before `main`, and installing happens later from `js_stdlib_init_dispatch`.
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_register_feature_installer(installer: extern "C" fn()) {
    FEATURE_INSTALLER.set(installer);
}

/// Run the registered installer. `js_stdlib_init_dispatch` calls this after
/// its core registrations, on whichever path first initializes the stdlib.
///
/// With no registration nothing optional is installed. This function must not
/// name [`js_stdlib_install_compiled`] outside tests: `js_stdlib_init_dispatch`
/// is live in every program, so a fallback reference here would pin every
/// feature again. perry's link step always registers an installer; a Rust
/// binary linking this crate directly calls `js_stdlib_install_compiled`
/// itself. This crate's own unit tests keep the pre-hook behavior.
pub(crate) fn run_feature_installer() {
    if let Some(installer) = FEATURE_INSTALLER.get() {
        installer();
        #[allow(
            clippy::needless_return,
            reason = "a test or debug build continues below"
        )]
        return;
    }
    #[cfg(test)]
    js_stdlib_install_compiled();
}

/// Install every optional feature this archive was compiled with, except the
/// `external-*` adapters: those call a wrapper archive (perry-ext-net / -http
/// / -zlib) and are installed only by perry's generated installer, for a
/// program that links the wrapper. A Rust binary linking this crate directly
/// calls this; perry's link step installs the program's selected features.
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_compiled() {
    #[cfg(feature = "bundled-streams")]
    js_stdlib_install_bundled_streams();
    #[cfg(feature = "streams-compression")]
    js_stdlib_install_streams_compression();
    #[cfg(feature = "bundled-events")]
    js_stdlib_install_events();
    #[cfg(feature = "database-sqlite")]
    js_stdlib_install_database_sqlite();
    #[cfg(feature = "crypto")]
    js_stdlib_install_crypto();
    #[cfg(feature = "tls-runtime")]
    js_stdlib_install_tls_runtime();
    #[cfg(feature = "compression-gzip")]
    js_stdlib_install_compression_gzip();
    #[cfg(feature = "web-fetch")]
    js_stdlib_install_web_fetch();
    #[cfg(feature = "turnloop-http-client")]
    js_stdlib_install_turnloop_http_client();
}

#[cfg(feature = "bundled-streams")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_bundled_streams() {
    install_once!({
        super::dispatch::install_streams();
    });
}

/// The by-value `CompressionStream` / `DecompressionStream` constructors.
/// Apart from `bundled-streams` because they reach every codec, the Brotli
/// encoder included: a stream program that cannot name either class links
/// none of them.
#[cfg(feature = "streams-compression")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_streams_compression() {
    install_once!({
        super::dispatch::install_stream_compression();
    });
}

#[cfg(feature = "bundled-events")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_events() {
    install_once!({
        super::dispatch::install_events();
    });
}

#[cfg(feature = "database-sqlite")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_database_sqlite() {
    perry_runtime::feature_hooks::js_runtime_install_bigint();
    install_once!({
        super::dispatch::install_sqlite();
    });
}

#[cfg(feature = "crypto")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_crypto() {
    perry_runtime::feature_hooks::js_runtime_install_bigint();
    install_once!({
        super::dispatch::install_crypto();
        perry_runtime::builtins::install_key_printer();
    });
}

#[cfg(feature = "tls-runtime")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_tls_runtime() {
    install_once!({
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            super::dispatch::install_tls();
            super::async_bridge::install_tls_pump();
        }
    });
}

#[cfg(feature = "compression-gzip")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_compression_gzip() {
    install_once!({
        super::dispatch::install_zlib();
    });
}

#[cfg(feature = "external-zlib-pump")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_external_zlib_pump() {
    install_once!({
        super::dispatch::install_external_zlib();
    });
}

#[cfg(feature = "external-http-client-pump")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_external_http_client_pump() {
    install_once!({
        super::dispatch::install_external_http_client();
    });
}

#[cfg(feature = "external-http-server-pump")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_external_http_server_pump() {
    install_once!({
        super::dispatch::install_external_http_server();
    });
}

#[cfg(feature = "external-net-pump")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_external_net_pump() {
    install_once!({
        #[cfg(not(target_arch = "wasm32"))]
        perry_runtime::turnloop_net::install();
        // A child's stdio pipes are net sockets; the hook runs at the first one.
        #[cfg(not(target_arch = "wasm32"))]
        perry_runtime::child_process::set_net_provider_install(
            super::wrapper_imports::js_ext_net_nm_install,
        );
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        super::dispatch::install_external_net();
        #[cfg(all(
            feature = "tls-runtime",
            not(any(target_os = "ios", target_os = "android"))
        ))]
        crate::tls::install_client_socket_arm();
    });
}

/// `tls` routed to perry-ext-net: bind `tls.connect` to its `js_tls_connect`
/// and its client TLSSockets' methods to its socket commands.
#[cfg(feature = "external-net-tls")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_external_net_tls() {
    install_once!({
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            crate::tls::install_ext_net_connect();
            crate::tls::install_client_socket_arm();
        }
    });
}

/// The TLS server / TLSSocket surface beside a perry-ext-net transport.
#[cfg(feature = "external-tls-server")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_external_tls_server() {
    install_once!({
        #[cfg(all(
            feature = "tls-runtime",
            not(any(target_os = "ios", target_os = "android"))
        ))]
        crate::tls::install_client_socket_arm();
    });
}

#[cfg(feature = "web-fetch")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_web_fetch() {
    install_once!({
        super::dispatch::install_fetch();
    });
}

#[cfg(feature = "turnloop-http-client")]
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_turnloop_http_client() {
    install_once!({
        super::async_bridge::install_turnloop_http_client_active();
    });
}
