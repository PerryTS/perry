//! TalkBack properties: label, role, value, hint, hidden, identifier, announcements.

use super::*;

/// The view TalkBack reaches for `handle`: a Toggle's is its Switch.
pub(super) fn target(handle: i64) -> Option<GlobalRef> {
    toggle::switch(handle).or_else(|| get_widget(handle))
}

/// `PerryBridge.setAccessibility` applies `property`; it ignores an unknown role.
fn set(view: Option<GlobalRef>, property: &str, text: &str) {
    let Some(view) = view else { return };
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let class = jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
        let class: &jni::objects::JClass = &class;
        let property = env.new_string(property).expect("accessibility property");
        let text = env.new_string(text).expect("accessibility text");
        let _ = env.call_static_method(
            class,
            jni::jni_str!("setAccessibility"),
            jni::jni_sig!("(Landroid/view/View;Ljava/lang/String;Ljava/lang/String;)V"),
            &[
                JValue::Object(view.as_obj()),
                JValue::Object(&property),
                JValue::Object(&text),
            ],
        );
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
    })
}

pub fn set_label(handle: i64, text: &str) {
    set(target(handle), "label", text);
}

pub fn set_role(handle: i64, role: &str) {
    set(target(handle), "role", role);
}

pub fn set_value(handle: i64, text: &str) {
    set(target(handle), "value", text);
}

pub fn set_hint(handle: i64, text: &str) {
    set(target(handle), "hint", text);
}

pub fn set_identifier(handle: i64, id: &str) {
    set(target(handle), "identifier", id);
}

/// Hides the widget and what it contains from TalkBack only; it stays on screen.
pub fn set_hidden(handle: i64, hidden: bool) {
    set(get_widget(handle), "hidden", if hidden { "1" } else { "0" });
}

/// Speaks `text` through TalkBack without moving focus.
pub fn announce(text: &str) {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let class = jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
        let class: &jni::objects::JClass = &class;
        let text = env.new_string(text).expect("accessibility announcement");
        let _ = env.call_static_method(
            class,
            jni::jni_str!("accessibilityAnnounce"),
            jni::jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&text)],
        );
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
    })
}
