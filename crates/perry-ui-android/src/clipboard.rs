use crate::jni_bridge;
use jni::JValue;

/// Read the current text from the system clipboard.
/// Returns a NaN-boxed string (f64) or TAG_UNDEFINED if empty.
pub fn read() -> f64 {
    jni_bridge::with_env(|env| {
        let bridge_class =
            jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
        let bridge_cls: &jni::objects::JClass = &bridge_class;
        let result = env.call_static_method(
            bridge_cls,
            jni::jni_str!("clipboardRead"),
            jni::jni_sig!("()Ljava/lang/String;"),
            &[],
        );

        if let Ok(val) = result {
            if let Ok(obj) = val.l() {
                if !obj.is_null() {
                    let jstr: jni::objects::JString =
                        unsafe { jni::objects::JString::from_raw(env, obj.into_raw()) };
                    let s: String = jstr
                        .try_to_string(env)
                        .map(|js| js.into())
                        .unwrap_or_default();
                    return perry_ui::js::string(&s);
                }
            }
        }

        perry_ui::js::optional_string(None)
    })
}

/// Write text to the system clipboard.
pub fn write(text_ptr: *const u8) {
    let text = unsafe { crate::app::str_from_header(text_ptr) };
    jni_bridge::with_env(|env| {
        let jstr = env.new_string(text).expect("Failed to create JNI string");
        let bridge_class =
            jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
        let bridge_cls: &jni::objects::JClass = &bridge_class;
        let _ = env.call_static_method(
            bridge_cls,
            jni::jni_str!("clipboardWrite"),
            jni::jni_sig!("(Ljava/lang/String;)V"),
            &[JValue::Object(&jstr)],
        );
    })
}
