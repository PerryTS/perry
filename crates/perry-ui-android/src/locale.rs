//! The language of the user.

use crate::jni_bridge::with_env;
use jni::objects::JString;
use jni::{jni_sig, jni_str, Env};

pub fn language() -> Option<String> {
    with_env(|env| read(env).ok()).and_then(|language| perry_ui::locale::language(&language))
}

fn read(env: &mut Env) -> jni::errors::Result<String> {
    let locale = env
        .call_static_method(
            jni_str!("java/util/Locale"),
            jni_str!("getDefault"),
            jni_sig!("()Ljava/util/Locale;"),
            &[],
        )?
        .l()?;
    let language = env
        .call_method(
            &locale,
            jni_str!("getLanguage"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    let language = unsafe { JString::from_raw(env, language.into_raw()) };
    Ok(language.try_to_string(env)?.into())
}
