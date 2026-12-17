//! A toast is an `android.widget.Toast`, which the system shows one after another.

use jni::JValue;

use crate::jni_bridge;

pub fn show(message: String) {
    crate::jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);

        if let Ok(jstr) = env.new_string(&message) {
            let bridge_class = crate::jni_bridge::with_cache(|c| {
                env.new_local_ref(&c.perry_bridge_class).unwrap()
            });
            let bridge_cls: &jni::objects::JClass = &bridge_class;
            let _ = env.call_static_method(
                bridge_cls,
                jni::jni_str!("showToast"),
                jni::jni_sig!("(Ljava/lang/String;)V"),
                &[JValue::Object(&jstr)],
            );
        }

        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &jni::objects::JObject::null());
        }
    })
}
