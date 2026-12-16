//! Embedded native views, device queries and the camera.

use crate::{audio, camera, file_dialog, jni_bridge, widgets};

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_open_folder_dialog(callback: f64) {
    // On Android, use the same file dialog (SAF) for folder picking
    file_dialog::open_dialog(callback);
}

/// Register an external Android View (from a native library) as a Perry widget.
/// The pointer must be a JNI GlobalRef to an Android View object.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_embed_nsview(view_ptr: i64) -> i64 {
    if view_ptr == 0 {
        return 0;
    }
    // On Android, the native view pointer is a raw JNI object pointer.
    // Convert it to a GlobalRef and register as a widget.
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let obj = unsafe { jni::objects::JObject::from_raw(env, view_ptr as jni::sys::jobject) };
        let global = match jni_bridge::new_global_ref(env, obj) {
            Ok(g) => g,
            Err(_) => {
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
                }
                return 0;
            }
        };
        let handle = widgets::register_widget(global);
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
        handle
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_frame_split_create(_left_width: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_frame_split_add_child(_parent: i64, _child: i64) {}

/// Query display metrics from the Android system.
/// Returns (widthDp, heightDp, density).
fn query_display_metrics() -> (f64, f64, f64) {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 16);

        // Get Application context: ActivityThread.currentApplication()
        let result = (|| -> Option<(f64, f64, f64)> {
            let app = env
                .call_static_method(
                    jni::jni_str!("android/app/ActivityThread"),
                    jni::jni_str!("currentApplication"),
                    jni::jni_sig!("()Landroid/app/Application;"),
                    &[],
                )
                .ok()?
                .l()
                .ok()?;
            if app.is_null() {
                return None;
            }

            // Get Resources
            let res = env
                .call_method(
                    &app,
                    jni::jni_str!("getResources"),
                    jni::jni_sig!("()Landroid/content/res/Resources;"),
                    &[],
                )
                .ok()?
                .l()
                .ok()?;
            // Get DisplayMetrics
            let dm = env
                .call_method(
                    &res,
                    jni::jni_str!("getDisplayMetrics"),
                    jni::jni_sig!("()Landroid/util/DisplayMetrics;"),
                    &[],
                )
                .ok()?
                .l()
                .ok()?;

            let width_px = env
                .get_field(&dm, jni::jni_str!("widthPixels"), jni::jni_sig!("I"))
                .ok()?
                .i()
                .ok()? as f64;
            let height_px = env
                .get_field(&dm, jni::jni_str!("heightPixels"), jni::jni_sig!("I"))
                .ok()?
                .i()
                .ok()? as f64;
            let density = env
                .get_field(&dm, jni::jni_str!("density"), jni::jni_sig!("F"))
                .ok()?
                .f()
                .ok()? as f64;

            if density > 0.0 {
                Some((width_px / density, height_px / density, density))
            } else {
                None
            }
        })();

        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
        result.unwrap_or((412.0, 915.0, 2.625))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_screen_width() -> f64 {
    query_display_metrics().0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_screen_height() -> f64 {
    query_display_metrics().1
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_scale_factor() -> f64 {
    query_display_metrics().2
}

/// perry_get_device_idiom() → "phone" (raw `*mut StringHeader`, NaN-boxed
/// by the `ReturnKind::Str` dispatch row). Android tablets are not yet
/// discriminated (needs a JNI smallest-width check); report the phone
/// form factor, matching the previous numeric code 0.
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_device_idiom() -> i64 {
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe { js_string_from_bytes(b"phone".as_ptr(), 5) }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_device_model() -> i64 {
    audio::get_device_model()
}
/// Bug-report-flow utility: stable OS-version string. Android stub —
/// native impl will read `Build.VERSION.RELEASE` via JNI.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_os_version() -> i64 {
    perry_runtime::stub_diag::perry_stub_warn(
        "perry_system_get_os_version",
        "Android getOSVersion (Build.VERSION.RELEASE) not yet implemented",
        None,
    );
    unsafe extern "C" {
        fn js_string_from_bytes(ptr: *const u8, len: i32) -> i64;
    }
    unsafe { js_string_from_bytes(std::ptr::null(), 0) }
}
// Camera (Camera2 API via JNI)
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_create() -> i64 {
    camera::create()
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_start(handle: i64) {
    camera::start(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_stop(handle: i64) {
    camera::stop(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_freeze(handle: i64) {
    camera::freeze(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_unfreeze(handle: i64) {
    camera::unfreeze(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_sample_color(x: f64, y: f64) -> f64 {
    camera::sample_color(x, y)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_set_on_tap(handle: i64, callback: f64) {
    camera::set_on_tap(handle, callback)
}

// Geisterhand screenshot stub: only when the geisterhand feature is OFF.
// When the feature is ON, `screenshot::perry_ui_screenshot_capture` is the
// real implementation and providing this stub here would be a duplicate
// `#[unsafe(no_mangle)]` symbol.
#[cfg(not(feature = "geisterhand"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_screenshot_capture(_out_len: *mut usize) -> *mut u8 {
    std::ptr::null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_on_layout_change(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn __wrapper_perry_on_layout_change(_callback: f64) {}

unsafe extern "C" {
    fn js_string_from_bytes(ptr: *const u8, len: i64) -> *const u8;
}

unsafe extern "C" {
    fn js_nanbox_string(ptr: *const u8) -> f64;
}

fn get_app_files_dir_string() -> f64 {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 16);
        let result = (|| -> Option<f64> {
            let activity = env
                .call_static_method(
                    jni::jni_str!("com/perry/app/PerryBridge"),
                    jni::jni_str!("getActivity"),
                    jni::jni_sig!("()Landroid/app/Activity;"),
                    &[],
                )
                .ok()?
                .l()
                .ok()?;
            if activity.is_null() {
                return None;
            }
            let files_dir = env
                .call_method(
                    &activity,
                    jni::jni_str!("getFilesDir"),
                    jni::jni_sig!("()Ljava/io/File;"),
                    &[],
                )
                .ok()?
                .l()
                .ok()?;
            if files_dir.is_null() {
                return None;
            }
            let abs_path = env
                .call_method(
                    &files_dir,
                    jni::jni_str!("getAbsolutePath"),
                    jni::jni_sig!("()Ljava/lang/String;"),
                    &[],
                )
                .ok()?
                .l()
                .ok()?;
            let abs_path = unsafe { jni::objects::JString::from_raw(env, abs_path.into_raw()) };
            let rust_str = abs_path.try_to_string(env).ok()?;
            let bytes = rust_str.as_bytes();
            if bytes.is_empty() {
                return None;
            }
            // Append /workspace to the files dir
            let mut path = String::from_utf8_lossy(bytes).to_string();
            path.push_str("/workspace");
            crate::log_debug(&format!("get_app_files_dir: path={}", path));
            let path_bytes = path.as_bytes();
            let str_ptr =
                unsafe { js_string_from_bytes(path_bytes.as_ptr(), path_bytes.len() as i64) };
            // NaN-box the string pointer so Perry can use it as a string value
            let nanboxed = unsafe { js_nanbox_string(str_ptr) };
            Some(nanboxed)
        })();
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
        // Return empty string NaN-boxed (not 0, which is integer 0)
        result.unwrap_or_else(|| unsafe { js_nanbox_string(std::ptr::null()) })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn hone_get_app_files_dir() -> f64 {
    get_app_files_dir_string()
}

#[unsafe(no_mangle)]
pub extern "C" fn __wrapper_hone_get_app_files_dir() -> f64 {
    get_app_files_dir_string()
}

#[unsafe(no_mangle)]
pub extern "C" fn hone_get_documents_dir() -> f64 {
    get_app_files_dir_string()
}

#[unsafe(no_mangle)]
pub extern "C" fn __wrapper_hone_get_documents_dir() -> f64 {
    get_app_files_dir_string()
}

/// perry_ui_poll_open_file() — macOS "Open With" not applicable on Android
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_poll_open_file() -> i64 {
    perry_ui::empty_string()
}

/// perry_ui_textfield_blur_all() — dismiss all keyboard focus
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_blur_all() {
    // TODO: hide soft keyboard via InputMethodManager
}

/// perry_ui_textfield_set_on_focus(handle, callback) — on-focus callback for textfield
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_on_focus(_handle: i64, _callback: f64) {
    // TODO: wire OnFocusChangeListener
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_next_key_view(_handle: i64, _next_handle: i64) {
    // Android handles tab/next navigation automatically
}

/// perry_ui_widget_add_overlay(parent, child) — add overlay view
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_overlay(_parent: i64, _child: i64) {
    // TODO: add child as overlay in FrameLayout
}

/// perry_ui_widget_set_overlay_frame(child, x, y, w, h) — position overlay
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_overlay_frame(
    _child: i64,
    _x: f64,
    _y: f64,
    _w: f64,
    _h: f64,
) {
    // TODO: set FrameLayout.LayoutParams with margins
}
