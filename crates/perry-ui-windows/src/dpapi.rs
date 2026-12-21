//! DPAPI: only this Windows user on this machine can read what it protects.

use windows::core::{s, w};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

#[repr(C)]
struct Blob {
    len: u32,
    data: *mut u8,
}
// CryptProtectData / CryptUnprotectData share this shape (the description
// is an input on one and an output on the other; null on both here).
// crypt32 is loaded at run time: Perry's link line has no crypt32.lib.
type CryptFn = unsafe extern "system" fn(
    *const Blob,
    *mut core::ffi::c_void,
    *const Blob,
    *mut core::ffi::c_void,
    *mut core::ffi::c_void,
    u32,
    *mut Blob,
) -> i32;
unsafe extern "system" {
    fn LocalFree(mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}
const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

fn function(protect: bool) -> Option<CryptFn> {
    // SAFETY: crypt32.dll is a system DLL; the symbols have the CryptFn signature.
    unsafe {
        let module = LoadLibraryW(w!("crypt32.dll")).ok()?;
        let name = if protect {
            s!("CryptProtectData")
        } else {
            s!("CryptUnprotectData")
        };
        GetProcAddress(module, name).map(|f| std::mem::transmute::<_, CryptFn>(f))
    }
}

fn run(bytes: &[u8], protect: bool) -> Option<Vec<u8>> {
    let f = function(protect)?;
    let input = Blob {
        len: bytes.len() as u32,
        data: bytes.as_ptr() as *mut u8,
    };
    let mut out = Blob {
        len: 0,
        data: std::ptr::null_mut(),
    };
    let null = std::ptr::null_mut();
    // SAFETY: valid input blob; the output blob is LocalAlloc'd by DPAPI and freed below.
    let ok = unsafe {
        f(
            &input,
            null,
            std::ptr::null(),
            null,
            null,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out,
        )
    };
    if ok == 0 || out.data.is_null() {
        return None;
    }
    let v = unsafe { std::slice::from_raw_parts(out.data, out.len as usize).to_vec() };
    unsafe { LocalFree(out.data as *mut _) };
    Some(v)
}
pub fn protect(bytes: &[u8]) -> Option<Vec<u8>> {
    run(bytes, true)
}
pub fn unprotect(bytes: &[u8]) -> Option<Vec<u8>> {
    run(bytes, false)
}
