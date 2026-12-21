//! Alerts.

use crate::{callback, jni_bridge};
use jni::JValue;
use perry_ui::js;

pub fn alert(title: &str, message: &str, buttons: &[String], callback: f64) {
    // 0 is no callback for `showButtonsAlert`.
    let key = match js::pointer(callback) {
        0 => 0,
        _ => callback::register(callback),
    };
    jni_bridge::in_frame(16, |env| {
        let bridge = jni_bridge::with_cache(|cache| env.new_local_ref(&cache.perry_bridge_class))?;
        let title = env.new_string(title)?;
        let message = env.new_string(message)?;
        // `showButtonsAlert` splits them at U+001F.
        let labels = env.new_string(buttons.join("\u{1f}"))?;
        env.call_static_method(
            &bridge,
            jni::jni_str!("showButtonsAlert"),
            jni::jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V"),
            &[
                JValue::Object(&title),
                JValue::Object(&message),
                JValue::Object(&labels),
                JValue::Long(key),
            ],
        )
        .map(drop)
    });
}
