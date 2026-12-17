//! A device check a native library can offer to PerryActivity, before any app code runs.
//!
//! A library linked into `libperry_app.so` (a GPU engine, say) may export
//!
//! ```c
//! const char *perry_device_unsupported_reason(const char *files_dir, const char *build);
//! ```
//!
//! It returns NULL when the app may start. Otherwise it returns the reason, a NUL-terminated
//! UTF-8 text for the user (one or two sentences), shown under the title "<App> can't run on this
//! device". The pointer must stay valid for the life of the process. `files_dir` is the Activity's
//! files directory and `build` the app's version code, for a library that keeps state across starts.
//!
//! Each PerryActivity asks once, after `libperry_app` is loaded and before `nativeInit`. With an
//! answer, it shows a screen with the text and does not run the app. Without the symbol, the app
//! starts. `perry compile` keeps the symbol in the link and exports it (`ANDROID_DEVICE_CHECK_HOOK`).
//! The symbol is looked up in this library's own image (`dladdr`, then `dlopen` with
//! `RTLD_NOLOAD`), not in the global scope, because `System.loadLibrary` loads it local.

use std::ffi::{c_char, c_void, CStr, CString};

type Reason = unsafe extern "C" fn(*const c_char, *const c_char) -> *const c_char;

/// The library's hook, if one is linked in.
fn hook() -> Option<Reason> {
    unsafe {
        let mut info: libc::Dl_info = std::mem::zeroed();
        let here = hook as *const c_void;
        if libc::dladdr(here, &mut info) == 0 || info.dli_fname.is_null() {
            return None;
        }
        let image = libc::dlopen(info.dli_fname, libc::RTLD_NOW | libc::RTLD_NOLOAD);
        if image.is_null() {
            return None;
        }
        let symbol = libc::dlsym(image, c"perry_device_unsupported_reason".as_ptr());
        // The image stays loaded: this only drops the count `RTLD_NOLOAD` added.
        libc::dlclose(image);
        if symbol.is_null() {
            return None;
        }
        Some(std::mem::transmute::<*mut c_void, Reason>(symbol))
    }
}

/// The hook's answer, or `None` when there is no hook or it lets the app start.
pub fn unsupported_reason(files_dir: &str, build: &str) -> Option<String> {
    let reason = hook()?;
    let files_dir = CString::new(files_dir).ok()?;
    let build = CString::new(build).ok()?;
    let text = unsafe { reason(files_dir.as_ptr(), build.as_ptr()) };
    if text.is_null() {
        return None;
    }
    Some(
        unsafe { CStr::from_ptr(text) }
            .to_string_lossy()
            .into_owned(),
    )
}

/// `PerryBridge.nativeDeviceUnsupportedReason(filesDir: String, build: String): String?`.
#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryBridge_nativeDeviceUnsupportedReason<'local>(
    mut env: jni::EnvUnowned<'local>,
    _class: jni::objects::JClass<'local>,
    files_dir: jni::objects::JString<'local>,
    build: jni::objects::JString<'local>,
) -> jni::objects::JString<'local> {
    crate::jni_bridge::with_unowned_env(&mut env, |env| {
        let files_dir = files_dir.try_to_string(env).unwrap_or_default();
        let build = build.try_to_string(env).unwrap_or_default();
        match unsupported_reason(&files_dir, &build) {
            Some(text) => env.new_string(text).unwrap_or_default(),
            None => jni::objects::JString::default(),
        }
    })
}

#[cfg(test)]
mod tests {
    /// No library in a test binary exports the hook: the app starts.
    #[test]
    fn without_a_hook_the_app_starts() {
        assert_eq!(super::unsupported_reason("/data/x", "1"), None);
    }
}
