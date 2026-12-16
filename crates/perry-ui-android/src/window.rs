//! Multi-window — Dialog-based windows on Android

use crate::jni_bridge;
use crate::jni_bridge::GlobalRef;
use jni::objects::JObject;
use jni::JValue;
use std::cell::RefCell;
use std::collections::HashMap;

use perry_ffi::copy_string_from_raw as str_from_header;

struct WindowState {
    title: String,
    _width: f64,
    _height: f64,
    body_handle: Option<i64>,
    dialog_ref: Option<GlobalRef>,
}

thread_local! {
    static WINDOWS: RefCell<HashMap<i64, WindowState>> = RefCell::new(HashMap::new());
}

static WINDOW_OPS: perry_ui::window::WindowOps = perry_ui::window::WindowOps {
    set_body,
    show,
    hide: crate::unsupported::perry_ui_window_hide,
    close,
    set_size: crate::unsupported::perry_ui_window_set_size,
    on_focus_lost: crate::unsupported::perry_ui_window_on_focus_lost,
};

pub fn create(title_ptr: *const u8, width: f64, height: f64) -> i64 {
    let title = unsafe { str_from_header(title_ptr) }.to_string();
    let id = perry_ui::window::next_id(&WINDOW_OPS);

    WINDOWS.with(|w| {
        w.borrow_mut().insert(
            id,
            WindowState {
                title,
                _width: width,
                _height: height,
                body_handle: None,
                dialog_ref: None,
            },
        );
    });

    id
}

pub extern "C" fn set_body(window_handle: i64, widget_handle: i64) {
    let widget_handle = crate::toolbar::body(Some(window_handle), widget_handle);
    let open = WINDOWS.with_borrow_mut(|windows| {
        let state = windows.get_mut(&window_handle)?;
        state.body_handle = Some(widget_handle);
        state.dialog_ref.clone()
    });
    if let Some(dialog) = open {
        jni_bridge::with_env(|env| set_content(env, dialog.as_obj(), widget_handle));
    }
}

/// Set the body of a window again, after its toolbar changed.
pub(crate) fn reset_body(window_handle: i64) {
    let body = WINDOWS.with_borrow(|windows| windows.get(&window_handle)?.body_handle);
    if let Some(body) = body {
        set_body(window_handle, body);
    }
}

fn set_content(env: &mut jni::Env, dialog: &JObject, body_handle: i64) {
    let Some(view) = crate::widgets::get_widget(body_handle) else {
        return;
    };
    crate::widgets::leave_parent(body_handle);
    let _ = env.call_method(
        dialog,
        jni::jni_str!("setContentView"),
        jni::jni_sig!("(Landroid/view/View;)V"),
        &[JValue::Object(view.as_obj())],
    );
}

pub extern "C" fn show(window_handle: i64) {
    let (body, title) = WINDOWS.with(|w| {
        let windows = w.borrow();
        windows
            .get(&window_handle)
            .map(|st| (st.body_handle, st.title.clone()))
            .unwrap_or((None, String::new()))
    });

    if let Some(body_handle) = body {
        if crate::widgets::get_widget(body_handle).is_some() {
            jni_bridge::with_env(|env| {
                let _ = jni_bridge::push_local_frame(env, 32);

                let activity = crate::widgets::get_activity(env);

                let dialog = env
                    .new_object(
                        jni::jni_str!("android/app/Dialog"),
                        jni::jni_sig!("(Landroid/content/Context;)V"),
                        &[JValue::Object(&activity)],
                    )
                    .expect("Failed to create Dialog");

                // Set title
                if !title.is_empty() {
                    let jtitle = env.new_string(&title).expect("Failed to create JNI string");
                    let _ = env.call_method(
                        &dialog,
                        jni::jni_str!("setTitle"),
                        jni::jni_sig!("(Ljava/lang/CharSequence;)V"),
                        &[JValue::Object(&jtitle)],
                    );
                }

                // Set content
                set_content(env, &dialog, body_handle);

                let _ = env.call_method(&dialog, jni::jni_str!("show"), jni::jni_sig!("()V"), &[]);

                let global =
                    jni_bridge::new_global_ref(env, dialog).expect("Failed to create global ref");
                WINDOWS.with(|w| {
                    let mut windows = w.borrow_mut();
                    if let Some(state) = windows.get_mut(&window_handle) {
                        state.dialog_ref = Some(global);
                    }
                });

                unsafe {
                    let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
                }
            })
        }
    }
}

pub extern "C" fn close(window_handle: i64) {
    let dialog = WINDOWS.with(|w| {
        let mut windows = w.borrow_mut();
        windows
            .get_mut(&window_handle)
            .and_then(|st| st.dialog_ref.take())
    });

    if let Some(dialog_ref) = dialog {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let _ = env.call_method(
                dialog_ref.as_obj(),
                jni::jni_str!("dismiss"),
                jni::jni_sig!("()V"),
                &[],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
            }
        })
    }
}
