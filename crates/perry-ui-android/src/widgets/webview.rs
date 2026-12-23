//! WebView widget: `android.webkit.WebView`.
//!
//! `PerryWebViewClient`, a Java class of the application, gives the events of the page to the
//! functions of this module.

use crate::jni_bridge;
use crate::jni_bridge::GlobalRef;
use jni::JValue;
use perry_ui::{callback::Callback, js, webview};
use std::cell::RefCell;
use std::collections::HashMap;

use perry_ffi::copy_string_from_raw as str_from_header;

/// Create a WebView. Returns the widget handle. `ephemeral_hint` ∈
/// {0.0, 1.0}: when 1.0 (ephemeral), wipes process-wide cookies +
/// WebStorage on init (Android WebViews share storage process-wide,
/// so true per-instance isolation needs a separate process — this is
/// the best-effort substitute).
pub fn create(url_ptr: *const u8, _width: f64, _height: f64, ephemeral_hint: f64) -> i64 {
    let url = unsafe { str_from_header(url_ptr) }.to_string();
    if ephemeral_hint > 0.5 {
        // Wipe at init time so the new WebView starts clean.
        // Mirrors set_ephemeral(1) but happens before any nav.
        wipe_process_storage();
    }
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 32);

        let activity = super::get_activity(env);
        let webview = match env.new_object(
            jni::jni_str!("android/webkit/WebView"),
            jni::jni_sig!("(Landroid/content/Context;)V"),
            &[JValue::Object(&activity)],
        ) {
            Ok(w) => w,
            Err(_) => {
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
                }
                return 0;
            }
        };

        // Enable JavaScript so user OAuth pages can run; gated by getSettings().setJavaScriptEnabled(true).
        if let Ok(settings) = env.call_method(
            &webview,
            jni::jni_str!("getSettings"),
            jni::jni_sig!("()Landroid/webkit/WebSettings;"),
            &[],
        ) {
            if let Ok(s) = settings.l() {
                let _ = env.call_method(
                    &s,
                    jni::jni_str!("setJavaScriptEnabled"),
                    jni::jni_sig!("(Z)V"),
                    &[JValue::Bool(true)],
                );
                let _ = env.call_method(
                    &s,
                    jni::jni_str!("setDomStorageEnabled"),
                    jni::jni_sig!("(Z)V"),
                    &[JValue::Bool(true)],
                );
            }
        }

        // Construct PerryWebViewClient(widgetHandle) — wires shouldOverrideUrlLoading
        // / onPageFinished / onReceivedError back through PerryBridge to native.
        // The handle isn't allocated until below; we register the WebView first
        // and then attach the client. Use a placeholder of 0 here and rewire
        // once we know the real handle.
        // NOTE: this two-pass shape avoids a chicken-and-egg between handle
        // allocation and client construction — see `attach_perry_client` below.

        if !url.is_empty() {
            if let Ok(jurl) = env.new_string(&url) {
                let _ = env.call_method(
                    &webview,
                    jni::jni_str!("loadUrl"),
                    jni::jni_sig!("(Ljava/lang/String;)V"),
                    &[JValue::Object(&jurl)],
                );
            }
        }

        let global_ref = match jni_bridge::new_global_ref(env, &webview) {
            Ok(g) => g,
            Err(_) => {
                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
                }
                return 0;
            }
        };
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }

        let handle = super::register_widget(global_ref);
        attach_perry_client(handle);
        handle
    })
}

fn attach_perry_client(handle: i64) {
    let view = match super::get_widget(handle) {
        Some(v) => v,
        None => return,
    };
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        if let Ok(client) = env.new_object(
            jni::jni_str!("com/perry/app/PerryWebViewClient"),
            jni::jni_sig!("(J)V"),
            &[JValue::Long(handle)],
        ) {
            let _ = env.call_method(
                view.as_obj(),
                jni::jni_str!("setWebViewClient"),
                jni::jni_sig!("(Landroid/webkit/WebViewClient;)V"),
                &[JValue::Object(&client)],
            );
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
    })
}

fn call_string_method(handle: i64, method: &str, sig: &str, jstr: &str) {
    let view = match super::get_widget(handle) {
        Some(v) => v,
        None => return,
    };
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        if let Ok(s) = env.new_string(jstr) {
            let parsed_sig = jni::signature::RuntimeMethodSignature::from_str(sig)
                .expect("valid WebView method signature");
            let _ = env.call_method(
                view.as_obj(),
                jni::strings::JNIString::new(method),
                parsed_sig.method_signature(),
                &[JValue::Object(&s)],
            );
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
    })
}

fn call_void_method(handle: i64, method: &str) {
    let view = match super::get_widget(handle) {
        Some(v) => v,
        None => return,
    };
    jni_bridge::with_env(|env| {
        let _ = env.call_method(
            view.as_obj(),
            jni::strings::JNIString::new(method),
            jni::jni_sig!("()V"),
            &[],
        );
    })
}

pub fn load_url(handle: i64, url_ptr: *const u8) {
    let url = unsafe { str_from_header(url_ptr) };
    if url.is_empty() {
        return;
    }
    call_string_method(handle, "loadUrl", "(Ljava/lang/String;)V", &url);
}

pub fn reload(handle: i64) {
    call_void_method(handle, "reload");
}

pub fn go_back(handle: i64) {
    call_void_method(handle, "goBack");
}

pub fn go_forward(handle: i64) {
    call_void_method(handle, "goForward");
}

pub fn can_go_back(handle: i64) -> i64 {
    let view = match super::get_widget(handle) {
        Some(v) => v,
        None => return 0,
    };
    jni_bridge::with_env(|env| {
        match env.call_method(
            view.as_obj(),
            jni::jni_str!("canGoBack"),
            jni::jni_sig!("()Z"),
            &[],
        ) {
            Ok(v) => match v.z() {
                Ok(b) => {
                    if b {
                        1
                    } else {
                        0
                    }
                }
                Err(_) => 0,
            },
            Err(_) => 0,
        }
    })
}

/// Fire `evaluateJavascript(js, PerryWebViewEvalCallback(callbackKey))`.
/// The Java helper's `ValueCallback<String>.onReceiveValue(value)` calls
/// back into native via `nativeWebViewEvalResult(callbackKey, value)`,
/// where we look up the user's TS closure (stashed in EVAL_CALLBACKS at
/// call time) and invoke it with the result. Android wraps successful
/// returns as JSON-encoded strings; we strip outer quotes for plain
/// string results matching the Windows / WKWebView ergonomics.
pub fn evaluate_js(handle: i64, js_ptr: *const u8, callback: f64) {
    let js = unsafe { str_from_header(js_ptr) };
    let view = match super::get_widget(handle) {
        Some(v) => v,
        None => return,
    };
    let key = next_eval_callback_key();
    EVAL_CALLBACKS.with(|m| {
        m.borrow_mut().insert(key, Callback::new(callback));
    });
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        if let Ok(jjs) = env.new_string(js) {
            if let Ok(cb) = env.new_object(
                jni::jni_str!("com/perry/app/PerryWebViewEvalCallback"),
                jni::jni_sig!("(J)V"),
                &[JValue::Long(key)],
            ) {
                let _ = env.call_method(
                    view.as_obj(),
                    jni::jni_str!("evaluateJavascript"),
                    jni::jni_sig!("(Ljava/lang/String;Landroid/webkit/ValueCallback;)V"),
                    &[JValue::Object(&jjs), JValue::Object(&cb)],
                );
            } else {
                // Fallback: stock evaluateJavascript with null callback — the
                // JS still runs, but the user callback never fires. Drop the
                // EVAL_CALLBACKS entry so it doesn't leak.
                EVAL_CALLBACKS.with(|m| {
                    m.borrow_mut().remove(&key);
                });
                let null_cb = jni::objects::JObject::null();
                let _ = env.call_method(
                    view.as_obj(),
                    jni::jni_str!("evaluateJavascript"),
                    jni::jni_sig!("(Ljava/lang/String;Landroid/webkit/ValueCallback;)V"),
                    &[JValue::Object(&jjs), JValue::Object(&null_cb)],
                );
            }
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
    })
}

// =============================================================================
// JNI exports — called from PerryWebViewClient / PerryWebViewEvalCallback
// =============================================================================

use std::sync::atomic::{AtomicI64, Ordering};

thread_local! {
    /// Per-call eval callback registry — populated by `evaluate_js`,
    /// drained by `Java_..._nativeWebViewEvalResult`.
    static EVAL_CALLBACKS: RefCell<HashMap<i64, Callback>> = RefCell::new(HashMap::new());
}

static NEXT_EVAL_KEY: AtomicI64 = AtomicI64::new(1);

fn next_eval_callback_key() -> i64 {
    NEXT_EVAL_KEY.fetch_add(1, Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_perry_app_PerryBridge_nativeWebViewShouldNavigate(
    mut env: jni::EnvUnowned,
    _class: jni::objects::JClass,
    widget_handle: jni::sys::jlong,
    url: jni::objects::JString,
) -> jni::sys::jboolean {
    jni_bridge::with_unowned_env(&mut env, |env| {
        let url_str = match url.try_to_string(env) {
            Ok(s) => s,
            Err(_) => return true, // allow on read failure (open default)
        };

        webview::allows(widget_handle, &url_str)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_perry_app_PerryBridge_nativeWebViewLoaded(
    mut env: jni::EnvUnowned,
    _class: jni::objects::JClass,
    widget_handle: jni::sys::jlong,
    url: jni::objects::JString,
) {
    jni_bridge::with_unowned_env(&mut env, |env| {
        let url_str = url.try_to_string(env).unwrap_or_default();
        webview::loaded(widget_handle, &url_str);
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_perry_app_PerryBridge_nativeWebViewError(
    mut env: jni::EnvUnowned,
    _class: jni::objects::JClass,
    widget_handle: jni::sys::jlong,
    code: jni::sys::jlong,
    message: jni::objects::JString,
) {
    jni_bridge::with_unowned_env(&mut env, |env| {
        let msg = message.try_to_string(env).unwrap_or_default();
        webview::failed(widget_handle, code as f64, &msg);
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_perry_app_PerryBridge_nativeWebViewEvalResult(
    mut env: jni::EnvUnowned,
    _class: jni::objects::JClass,
    callback_key: jni::sys::jlong,
    result: jni::objects::JString,
) {
    jni_bridge::with_unowned_env(&mut env, |env| {
        let raw = result.try_to_string(env).unwrap_or_default();
        let callback = EVAL_CALLBACKS.with(|m| m.borrow_mut().remove(&(callback_key as i64)));
        let Some(callback) = callback else {
            return;
        };
        // Strip outer JSON quotes for plain string returns (matches the
        // Windows / WKWebView ergonomic for `document.cookie`-style reads);
        // `null` becomes empty.
        let s = if raw == "null" {
            String::new()
        } else if raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2 {
            let inner = &raw[1..raw.len() - 1];
            inner.replace("\\\"", "\"").replace("\\\\", "\\")
        } else {
            raw
        };
        callback.call(|| js::string(&s));
    });
}

pub fn clear_cookies(_handle: i64) {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        // CookieManager.getInstance().removeAllCookies(null) — process-wide.
        if let Ok(mgr_class) = env.find_class(jni::jni_str!("android/webkit/CookieManager")) {
            if let Ok(mgr) = env.call_static_method(
                &mgr_class,
                jni::jni_str!("getInstance"),
                jni::jni_sig!("()Landroid/webkit/CookieManager;"),
                &[],
            ) {
                if let Ok(mgr_obj) = mgr.l() {
                    let null_cb = jni::objects::JObject::null();
                    let _ = env.call_method(
                        &mgr_obj,
                        jni::jni_str!("removeAllCookies"),
                        jni::jni_sig!("(Landroid/webkit/ValueCallback;)V"),
                        &[JValue::Object(&null_cb)],
                    );
                }
            }
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
    })
}

pub fn set_user_agent(handle: i64, ua_ptr: *const u8) {
    let ua = unsafe { str_from_header(ua_ptr) };
    let view = match super::get_widget(handle) {
        Some(v) => v,
        None => return,
    };
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        if let Ok(settings) = env.call_method(
            view.as_obj(),
            jni::jni_str!("getSettings"),
            jni::jni_sig!("()Landroid/webkit/WebSettings;"),
            &[],
        ) {
            if let Ok(s) = settings.l() {
                if let Ok(jua) = env.new_string(ua) {
                    let _ = env.call_method(
                        &s,
                        jni::jni_str!("setUserAgentString"),
                        jni::jni_sig!("(Ljava/lang/String;)V"),
                        &[JValue::Object(&jua)],
                    );
                }
            }
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
    })
}

pub fn set_ephemeral(_handle: i64, ephemeral: i64) {
    if ephemeral != 0 {
        wipe_process_storage();
    }
}

/// Wipes process-wide cookies + WebStorage. Called both from
/// `set_ephemeral(true)` and from `create()` when `ephemeral_hint` is
/// truthy. Best-effort; errors are swallowed so a missing
/// CookieManager / WebStorage class doesn't take down widget creation.
fn wipe_process_storage() {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        if let Ok(mgr_class) = env.find_class(jni::jni_str!("android/webkit/CookieManager")) {
            if let Ok(mgr) = env.call_static_method(
                &mgr_class,
                jni::jni_str!("getInstance"),
                jni::jni_sig!("()Landroid/webkit/CookieManager;"),
                &[],
            ) {
                if let Ok(mgr_obj) = mgr.l() {
                    let null_cb = jni::objects::JObject::null();
                    let _ = env.call_method(
                        &mgr_obj,
                        jni::jni_str!("removeAllCookies"),
                        jni::jni_sig!("(Landroid/webkit/ValueCallback;)V"),
                        &[JValue::Object(&null_cb)],
                    );
                }
            }
        }
        if let Ok(storage_class) = env.find_class(jni::jni_str!("android/webkit/WebStorage")) {
            if let Ok(s) = env.call_static_method(
                &storage_class,
                jni::jni_str!("getInstance"),
                jni::jni_sig!("()Landroid/webkit/WebStorage;"),
                &[],
            ) {
                if let Ok(storage) = s.l() {
                    let _ = env.call_method(
                        &storage,
                        jni::jni_str!("deleteAllData"),
                        jni::jni_sig!("()V"),
                        &[],
                    );
                }
            }
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
    })
}

fn _ref_globalref() {
    let _ = std::marker::PhantomData::<GlobalRef>;
}
