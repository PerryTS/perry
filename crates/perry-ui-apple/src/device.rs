//! Hardware identification (`perry/system`).

use crate::ffi::runtime_string;

/// macOS names the machine in `hw.model` (`MacBookPro18,3`); there `hw.machine`
/// is only the CPU architecture. The other systems name it in `hw.machine`
/// (`iPhone15,2`).
#[cfg(target_os = "macos")]
const MODEL_KEY: &std::ffi::CStr = c"hw.model";
#[cfg(not(target_os = "macos"))]
const MODEL_KEY: &std::ffi::CStr = c"hw.machine";

fn model() -> String {
    let mut size: libc::size_t = 0;
    unsafe {
        libc::sysctlbyname(
            MODEL_KEY.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        );
        if size == 0 {
            return "Unknown".to_string();
        }
        let mut buf = vec![0u8; size];
        libc::sysctlbyname(
            MODEL_KEY.as_ptr(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
            std::ptr::null_mut(),
            0,
        );
        std::ffi::CStr::from_ptr(buf.as_ptr() as *const std::ffi::c_char)
            .to_string_lossy()
            .into_owned()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_device_model() -> i64 {
    runtime_string(&model())
}
