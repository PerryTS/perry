//! Android MapView widget — issue #517. Backed by Google Maps SDK MapView
//! through PerryBridge.kt static helpers (`mapViewCreate` / `mapViewSetRegion`
//! / `mapViewAddPin` / `mapViewClearPins` / `mapViewSetMapType`).
//! PerryActivity forwards onResume / onPause / onLowMemory / onDestroy
//! to `PerryBridge.forwardMapsLifecycle` so MapView's lifecycle stays
//! correct.

use crate::app::str_from_header;
use crate::jni_bridge;
use jni::JValue;
use jni::objects::JObject;
use jni::signature::RuntimeMethodSignature;
use jni::strings::JNIString;

unsafe extern "C" {
    fn __android_log_print(prio: i32, tag: *const u8, fmt: *const u8, ...) -> i32;
}

unsafe fn call_bridge_static_object<'a>(
    env: &mut jni::Env<'a>,
    name: &str,
    sig: &str,
    args: &[JValue],
) -> Option<JObject<'a>> {
    let bridge_class =
        jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
    let cls: &jni::objects::JClass = &bridge_class;
    let parsed_sig = RuntimeMethodSignature::from_str(sig).expect("valid PerryBridge signature");
    match env.call_static_method(
        cls,
        JNIString::new(name),
        parsed_sig.method_signature(),
        args,
    ) {
        Ok(jvalue) => jvalue.l().ok(),
        Err(e) => {
            let msg = format!("PerryBridge.{} failed: {:?}\0", name, e);
            __android_log_print(
                6,
                c"PerryMap".as_ptr().cast(),
                c"%s".as_ptr().cast(),
                msg.as_ptr(),
            );
            if env.exception_check() {
                env.exception_describe();
                env.exception_clear();
            }
            None
        }
    }
}

unsafe fn call_bridge_static_void(env: &mut jni::Env, name: &str, sig: &str, args: &[JValue]) {
    let bridge_class =
        jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
    let cls: &jni::objects::JClass = &bridge_class;
    let parsed_sig = RuntimeMethodSignature::from_str(sig).expect("valid PerryBridge signature");
    if let Err(e) = env.call_static_method(
        cls,
        JNIString::new(name),
        parsed_sig.method_signature(),
        args,
    ) {
        let msg = format!("PerryBridge.{} failed: {:?}\0", name, e);
        __android_log_print(
            6,
            c"PerryMap".as_ptr().cast(),
            c"%s".as_ptr().cast(),
            msg.as_ptr(),
        );
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
        }
    }
}

pub fn create(width: f64, height: f64) -> i64 {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let map_view = unsafe {
            call_bridge_static_object(
                env,
                "mapViewCreate",
                "(DD)Lcom/google/android/gms/maps/MapView;",
                &[JValue::Double(width), JValue::Double(height)],
            )
        };
        let handle = match map_view {
            Some(obj) => {
                let global =
                    jni_bridge::new_global_ref(env, obj).expect("Failed to global-ref MapView");
                super::register_widget(global)
            }
            None => 0,
        };
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
        handle
    })
}

pub fn set_region(handle: i64, lat: f64, lon: f64, lat_span: f64, lon_span: f64) {
    if let Some(view) = super::get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 4);
            unsafe {
                call_bridge_static_void(
                    env,
                    "mapViewSetRegion",
                    "(Lcom/google/android/gms/maps/MapView;DDDD)V",
                    &[
                        JValue::Object(view.as_obj()),
                        JValue::Double(lat),
                        JValue::Double(lon),
                        JValue::Double(lat_span),
                        JValue::Double(lon_span),
                    ],
                );
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

pub fn add_pin(handle: i64, lat: f64, lon: f64, title_ptr: *const u8) {
    if let Some(view) = super::get_widget(handle) {
        let title = unsafe { str_from_header(title_ptr) };
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 4);
            let jstr = match env.new_string(title) {
                Ok(s) => s,
                Err(_) => return,
            };
            unsafe {
                call_bridge_static_void(
                    env,
                    "mapViewAddPin",
                    "(Lcom/google/android/gms/maps/MapView;DDLjava/lang/String;)V",
                    &[
                        JValue::Object(view.as_obj()),
                        JValue::Double(lat),
                        JValue::Double(lon),
                        JValue::Object(&jstr),
                    ],
                );
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

pub fn clear_pins(handle: i64) {
    if let Some(view) = super::get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 4);
            unsafe {
                call_bridge_static_void(
                    env,
                    "mapViewClearPins",
                    "(Lcom/google/android/gms/maps/MapView;)V",
                    &[JValue::Object(view.as_obj())],
                );
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

pub fn set_map_type(handle: i64, style: i64) {
    if let Some(view) = super::get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 4);
            unsafe {
                call_bridge_static_void(
                    env,
                    "mapViewSetMapType",
                    "(Lcom/google/android/gms/maps/MapView;J)V",
                    &[JValue::Object(view.as_obj()), JValue::Long(style)],
                );
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}
