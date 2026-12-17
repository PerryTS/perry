//! The dialogs that choose a file.

use crate::{callback, jni_bridge};
use jni::JValue;
use perry_ui::js;

/// The callback gets the content of the file, because its URI is not a path.
pub fn open_file(callback: f64) {
    let key = callback::register(callback);
    jni_bridge::in_frame(8, |env| {
        let bridge = jni_bridge::with_cache(|cache| env.new_local_ref(&cache.perry_bridge_class))?;
        env.call_static_method(
            &bridge,
            jni::jni_str!("openFileDialog"),
            jni::jni_sig!("(J)V"),
            &[JValue::Long(key)],
        )
        .map(drop)
    });
}

/// There is no picker for folders: it shows the one for files.
pub fn open_folder(callback: f64) {
    open_file(callback);
}

/// Not implemented: it answers as if the user cancelled.
pub fn save_file(callback: f64, _name: &str) {
    js::call(callback, || js::string(""));
}

/// `content` is null when the user cancelled.
#[unsafe(no_mangle)]
pub extern "C" fn Java_com_perry_app_PerryBridge_nativeFileDialogResult(
    mut env: jni::EnvUnowned,
    _class: jni::objects::JClass,
    key: jni::sys::jlong,
    content: jni::objects::JString,
) {
    jni_bridge::with_unowned_env(&mut env, |env| {
        let content = if content.is_null() {
            String::new()
        } else {
            content.try_to_string(env).unwrap_or_default()
        };
        callback::invoke1(key, js::string(&content));
    });
}
