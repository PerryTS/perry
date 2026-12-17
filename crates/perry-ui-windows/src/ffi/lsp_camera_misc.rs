// FFI: LSP bridge stubs.

// =============================================================================
// LSP bridge stubs (not yet implemented on Windows)
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn hone_lsp_start(_cmd: i64, _args: i64, _cwd: i64) -> i64 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn hone_lsp_poll(_handle: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn hone_lsp_send(_handle: i64, _msg: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn hone_lsp_stop(_handle: i64) {}

// NOTE: a fake no-op `setjmp` stub used to live here so links succeeded when
// codegen host-cfg-gated the setjmp variant and emitted the bare `setjmp`
// name into Windows-target objects (MSVCRT only exports `_setjmp`/
// `_setjmpex`). Codegen now selects the setjmp ABI from the compile target's
// triple (`perry-codegen/src/setjmp_abi.rs`), so Windows targets always get
// the real 2-arg `_setjmp` — and a leftover bare-`setjmp` reference failing
// to link is the DESIRED loud failure, not something to paper over with a
// stub that silently corrupts try/catch (always-0 return, no saved context).
