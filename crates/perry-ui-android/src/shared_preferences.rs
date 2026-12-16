//! Files of `SharedPreferences`.

use crate::jni_bridge::{self, with_env};
use jni::objects::{JObject, JString};
use jni::{jni_sig, jni_str, Env, JValue};

/// A pending exception aborts the next JNI call, so none may remain after `work`.
fn with_file<R>(
    file: &str,
    work: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<R>,
) -> Option<R> {
    with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 16);
        let result = open(env, file).and_then(|file| work(env, &file));
        if env.exception_check() {
            env.exception_describe();
            env.exception_clear();
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
        result.ok()
    })
}

fn open<'local>(env: &mut Env<'local>, file: &str) -> jni::errors::Result<JObject<'local>> {
    const PRIVATE: i32 = 0;
    let activity = crate::widgets::get_activity(env);
    let file = env.new_string(file)?;
    env.call_method(
        &activity,
        jni_str!("getSharedPreferences"),
        jni_sig!("(Ljava/lang/String;I)Landroid/content/SharedPreferences;"),
        &[JValue::Object(&file), JValue::Int(PRIVATE)],
    )?
    .l()
}

fn edit(file: &str, change: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<()>) {
    with_file(file, |env, file| {
        let editor = env
            .call_method(
                file,
                jni_str!("edit"),
                jni_sig!("()Landroid/content/SharedPreferences$Editor;"),
                &[],
            )?
            .l()?;
        change(env, &editor)?;
        env.call_method(&editor, jni_str!("apply"), jni_sig!("()V"), &[])?;
        Ok(())
    });
}

pub(crate) fn put_string(file: &str, key: &str, value: &str) {
    edit(file, |env, editor| {
        let key = env.new_string(key)?;
        let value = env.new_string(value)?;
        env.call_method(
            editor,
            jni_str!("putString"),
            jni_sig!(
                "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;"
            ),
            &[JValue::Object(&key), JValue::Object(&value)],
        )?;
        Ok(())
    });
}

pub(crate) fn put_long(file: &str, key: &str, value: i64) {
    edit(file, |env, editor| {
        let key = env.new_string(key)?;
        env.call_method(
            editor,
            jni_str!("putLong"),
            jni_sig!("(Ljava/lang/String;J)Landroid/content/SharedPreferences$Editor;"),
            &[JValue::Object(&key), JValue::Long(value)],
        )?;
        Ok(())
    });
}

pub(crate) fn remove(file: &str, key: &str) {
    edit(file, |env, editor| {
        let key = env.new_string(key)?;
        env.call_method(
            editor,
            jni_str!("remove"),
            jni_sig!("(Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;"),
            &[JValue::Object(&key)],
        )?;
        Ok(())
    });
}

pub(crate) enum Stored {
    Text(String),
    Long(i64),
    Float(f32),
}

/// `None` when the key is absent, or holds a type that nothing here stores.
pub(crate) fn get(file: &str, key: &str) -> Option<Stored> {
    with_file(file, |env, file| {
        // The getters of one type throw when the key holds another.
        let all = env
            .call_method(file, jni_str!("getAll"), jni_sig!("()Ljava/util/Map;"), &[])?
            .l()?;
        let key = env.new_string(key)?;
        let value = env
            .call_method(
                &all,
                jni_str!("get"),
                jni_sig!("(Ljava/lang/Object;)Ljava/lang/Object;"),
                &[JValue::Object(&key)],
            )?
            .l()?;
        if value.is_null() {
            return Ok(None);
        }
        Ok(
            if env.is_instance_of(&value, jni_str!("java/lang/String"))? {
                let text = unsafe { JString::from_raw(env, value.into_raw()) };
                Some(Stored::Text(text.try_to_string(env)?.into()))
            } else if env.is_instance_of(&value, jni_str!("java/lang/Long"))? {
                let long = env.call_method(&value, jni_str!("longValue"), jni_sig!("()J"), &[])?;
                Some(Stored::Long(long.j()?))
            } else if env.is_instance_of(&value, jni_str!("java/lang/Float"))? {
                let float =
                    env.call_method(&value, jni_str!("floatValue"), jni_sig!("()F"), &[])?;
                Some(Stored::Float(float.f()?))
            } else {
                None
            },
        )
    })
    .flatten()
}
