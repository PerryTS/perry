//! Standalone stdlib fixtures use the runtime's shared startup path.
pub(crate) fn initialize() {
    install();
    perry_runtime::gc::initialize_runtime_fixture();
}

/// What a linked program's installer does before `js_gc_init` returns: the
/// runtime fills its own hooks on demand only in its own unit tests.
pub(crate) fn install() {
    unsafe extern "C" {
        fn js_runtime_install_compiled();
        fn js_nm_install_events();
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        js_runtime_install_compiled();
        js_nm_install_events();
    });
}
