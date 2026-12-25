//! Debug mode (`-O0`): a unit is emitted as an object directly, with the
//! compact GC map in it.
//!
//! The other levels print the unit as assembly, rewrite LLVM's stack map in
//! the text and assemble the whole text again (`gc_map::compact_and_assemble`).
//! Here LLVM hands its stack map to Perry's printer while it writes the
//! object (`direct_gc_map.cpp`); the printer calls back into the same rewrite
//! and assembles only the compact map. The map is the one the assembly path
//! produces: same serializer, same rewrite, same assembler.
//!
//! What stays on the assembly path: Windows hosts (LLVM-C.dll exports no C++
//! API) and what `gc_map::object_map_supported` leaves out.

use anyhow::Result;
use inkwell::module::Module;
use inkwell::targets::TargetMachine;

#[cfg(test)]
thread_local! {
    /// A test's switch to the assembly path, for the comparison of the two.
    pub(super) static ASSEMBLY_PATH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `emit` on the assembly path: for tests that read a `-O0` unit as text.
#[cfg(test)]
pub(crate) fn on_the_assembly_path<T>(emit: impl FnOnce() -> T) -> T {
    ASSEMBLY_PATH.with(|forced| forced.set(true));
    let emitted = emit();
    ASSEMBLY_PATH.with(|forced| forced.set(false));
    emitted
}

/// `PERRY_DEBUG_ASM_MAP` keeps a debug build on the assembly path (an A/B
/// switch; it is listed in `COMPILE_ENV_VARS`, so it is part of the cache keys).
fn assembly_path_requested() -> bool {
    #[cfg(test)]
    if ASSEMBLY_PATH.with(|forced| forced.get()) {
        return true;
    }
    std::env::var_os("PERRY_DEBUG_ASM_MAP").is_some()
}

/// Whether this unit's object is emitted directly.
pub(super) fn applies(effective_target: &str) -> bool {
    cfg!(not(windows))
        && !assembly_path_requested()
        && crate::gc_map::object_map_supported(effective_target)
}

/// Whether `bytes` is an object this module emits (ELF or 64-bit Mach-O) and
/// not assembly text.
pub(crate) fn is_object(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x7fELF") || bytes.starts_with(&[0xcf, 0xfa, 0xed, 0xfe])
}

#[cfg(windows)]
pub(super) fn emit(_: &TargetMachine, _: &Module<'_>, _: &str, _: &str) -> Result<Vec<u8>> {
    unreachable!("`applies` is false on a Windows host")
}

#[cfg(not(windows))]
pub(super) fn emit(
    tm: &TargetMachine,
    module: &Module<'_>,
    effective_target: &str,
    inline_chains: &str,
) -> Result<Vec<u8>> {
    use anyhow::anyhow;
    use std::ffi::{c_char, c_void, CStr};

    struct Request<'a> {
        target: &'a str,
        chains: &'a str,
    }
    type Put = extern "C" fn(*mut c_void, *const c_char, usize);
    type Rewrite = extern "C" fn(*mut c_void, *const c_char, usize, *mut c_void, Put) -> bool;

    extern "C" fn rewrite(
        user: *mut c_void,
        text: *const c_char,
        len: usize,
        sink: *mut c_void,
        put: Put,
    ) -> bool {
        // SAFETY: `user` is the `Request` of the `emit` call that is running,
        // and `text` is `len` bytes the printer owns for this call.
        let (request, text) = unsafe {
            (
                &*(user as *const Request<'_>),
                std::slice::from_raw_parts(text.cast::<u8>(), len),
            )
        };
        let answer = std::str::from_utf8(text)
            .map_err(|e| format!("LLVM's stack map is not UTF-8: {e}"))
            .and_then(|text| {
                crate::gc_map::compact_map_for_object(text, request.target, request.chains)
            });
        let (ok, text) = match answer {
            Ok(text) => (true, text),
            Err(reason) => (false, reason),
        };
        put(sink, text.as_ptr().cast(), text.len());
        ok
    }

    unsafe extern "C" {
        fn perry_llvm_emit_object_with_gc_map(
            machine: *mut c_void,
            module: llvm_sys::prelude::LLVMModuleRef,
            rewrite: Rewrite,
            user: *mut c_void,
            object: *mut llvm_sys::prelude::LLVMMemoryBufferRef,
            error: *mut *mut c_char,
        ) -> bool;
    }

    let request = Request {
        target: effective_target,
        chains: inline_chains,
    };
    let mut object: llvm_sys::prelude::LLVMMemoryBufferRef = std::ptr::null_mut();
    let mut error: *mut c_char = std::ptr::null_mut();
    // SAFETY: `tm` and `module` are live; `request` outlives the call, which
    // is the only time the printer calls `rewrite`.
    let failed = unsafe {
        perry_llvm_emit_object_with_gc_map(
            tm.as_mut_ptr().cast(),
            module.as_mut_ptr(),
            rewrite,
            &request as *const Request<'_> as *mut c_void,
            &mut object,
            &mut error,
        )
    };
    if failed {
        // SAFETY: on failure `error` is a message the callee allocated.
        let reason = unsafe {
            let text = CStr::from_ptr(error).to_string_lossy().into_owned();
            llvm_sys::core::LLVMDisposeMessage(error);
            text
        };
        return Err(anyhow!(
            "perry: this module's GC map could not be written into its object, so its \
             roots would be invisible to the collector. Refusing to emit it.\n\
             \n\
             reason: {reason}\n\
             target: {effective_target}\n\
             (PERRY_DEBUG_ASM_MAP=1 takes the assembly path)"
        ));
    }
    // SAFETY: on success `object` is a buffer this call owns.
    let bytes = unsafe {
        let start = llvm_sys::core::LLVMGetBufferStart(object).cast::<u8>();
        let size = llvm_sys::core::LLVMGetBufferSize(object);
        let bytes = std::slice::from_raw_parts(start, size).to_vec();
        llvm_sys::core::LLVMDisposeMemoryBuffer(object);
        bytes
    };
    Ok(bytes)
}

#[cfg(all(test, not(windows)))]
#[path = "direct_object_tests.rs"]
mod tests;
