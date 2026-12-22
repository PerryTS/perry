//! Standalone http fixtures use the runtime's shared startup path.
pub(crate) fn initialize() {
    install();
    perry_ffi::initialize_runtime_fixture();
}

/// What a linked `http` program's installer does before main: payload
/// prototypes come from the `net`/`http` exports, and events reach their
/// receiver through its `emit`.
pub(crate) fn install() {
    unsafe extern "C" {
        fn js_runtime_install_compiled();
        fn js_nm_install_events();
        fn js_ext_net_nm_install();
        fn js_ext_http_nm_install();
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        js_runtime_install_compiled();
        js_nm_install_events();
        js_ext_net_nm_install();
        js_ext_http_nm_install();
    });
}
