//! LLVM's wasm linker (lld) built into this binary, so a `--target wasi --wasi-preview 1`
//! link needs no external `wasm-ld`. `build/embedded_wasm_ld.rs` links it
//! when the `target-wasi` feature is on and static lld libraries are found.
//!
//! The link runs in a child process, `perry __perry-wasm-ld <wasm-ld args>`:
//! lld exits the process on a fatal error and keeps global state, so the
//! compiler never calls it on its own thread.

/// The first argument that turns this binary into `wasm-ld`.
#[cfg(feature = "target-wasi")]
pub(crate) const ARG: &str = "__perry-wasm-ld";

/// Whether this binary carries lld.
#[cfg(feature = "target-wasi")]
pub(crate) const AVAILABLE: bool = cfg!(perry_embedded_wasm_ld);

/// Runs lld and exits when `perry` was started as `wasm-ld`.
pub(crate) fn run_if_requested() {
    #[cfg(perry_embedded_wasm_ld)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStringExt;

        let mut args = std::env::args_os();
        let program = args.next();
        if args.next().as_deref() != Some(std::ffi::OsStr::new(ARG)) {
            return;
        }
        let args: Vec<CString> = program
            .into_iter()
            .chain(args)
            .map(|arg| CString::new(arg.into_vec()).expect("argument without NUL bytes"))
            .collect();
        let argv: Vec<*const std::ffi::c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
        unsafe extern "C" {
            fn perry_embedded_wasm_ld(argc: i32, argv: *const *const std::ffi::c_char) -> i32;
        }
        // SAFETY: `argv` holds `argc` NUL-terminated strings that outlive the call.
        let code = unsafe { perry_embedded_wasm_ld(argv.len() as i32, argv.as_ptr()) };
        std::process::exit(code);
    }
}
