//! The images `loadImage` decodes for `drawImage`.

use super::draw::rect_f;
use crate::jni_bridge::call;
use crate::jni_bridge::{self, GlobalRef};
use jni::JValue;
use jni::objects::JObject;
use perry_ui::canvas::Area;
use perry_ui::canvas::images::{Images, promise};
use std::sync::Mutex;

/// Shared between threads, as the canvases are.
static IMAGES: Mutex<Images<GlobalRef>> = Mutex::new(Images::new());

pub fn load(path: String) -> i64 {
    let images = || IMAGES.lock().unwrap();
    let loaded = images().find(&path);
    // The UI thread needs the lock to draw a frame, so it is free while the image is decoded.
    let loaded = loaded.or_else(|| {
        let decoded = decode(&path)?;
        Some(images().add(path.clone(), decoded))
    });
    promise(&path, loaded)
}

/// The bitmap of an app asset or else of a file, with its width and height.
fn decode(path: &str) -> Option<(GlobalRef, f64, f64)> {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 32);
        let activity = crate::widgets::get_activity(env);

        let mut bitmap = JObject::null();
        if !path.starts_with('/') {
            if let Ok(asset_mgr) = env.call_method(
                &activity,
                jni::jni_str!("getAssets"),
                jni::jni_sig!("()Landroid/content/res/AssetManager;"),
                &[],
            ) {
                if let Ok(mgr) = asset_mgr.l() {
                    let jpath = env.new_string(path).expect("asset path string");
                    if let Ok(stream_val) = env.call_method(
                        &mgr,
                        jni::jni_str!("open"),
                        jni::jni_sig!("(Ljava/lang/String;)Ljava/io/InputStream;"),
                        &[JValue::Object(&jpath)],
                    ) {
                        if let Ok(stream_obj) = stream_val.l() {
                            if !stream_obj.is_null() {
                                if let Ok(bmp_val) = env.call_static_method(
                                    jni::jni_str!("android/graphics/BitmapFactory"),
                                    jni::jni_str!("decodeStream"),
                                    jni::jni_sig!(
                                        "(Ljava/io/InputStream;)Landroid/graphics/Bitmap;"
                                    ),
                                    &[JValue::Object(&stream_obj)],
                                ) {
                                    bitmap = bmp_val.l().unwrap_or_else(|_| JObject::null());
                                }
                                let _ = env.call_method(
                                    &stream_obj,
                                    jni::jni_str!("close"),
                                    jni::jni_sig!("()V"),
                                    &[],
                                );
                            }
                        }
                    }
                    if env.exception_check() {
                        let _ = env.exception_clear();
                    }
                }
            }
        }

        if bitmap.is_null() {
            let jpath = env.new_string(path).expect("bitmap path string");
            if let Ok(bmp_val) = env.call_static_method(
                jni::jni_str!("android/graphics/BitmapFactory"),
                jni::jni_str!("decodeFile"),
                jni::jni_sig!("(Ljava/lang/String;)Landroid/graphics/Bitmap;"),
                &[JValue::Object(&jpath)],
            ) {
                bitmap = bmp_val.l().unwrap_or_else(|_| JObject::null());
            }
        }

        let _ = env.exception_clear();

        let decoded = (!bitmap.is_null()).then(|| {
            let width = env
                .call_method(
                    &bitmap,
                    jni::jni_str!("getWidth"),
                    jni::jni_sig!("()I"),
                    &[],
                )
                .and_then(|v| v.i())
                .unwrap_or(0);
            let height = env
                .call_method(
                    &bitmap,
                    jni::jni_str!("getHeight"),
                    jni::jni_sig!("()I"),
                    &[],
                )
                .and_then(|v| v.i())
                .unwrap_or(0);
            let global = jni_bridge::new_global_ref(env, &bitmap)
                .expect("Failed to create image global ref");
            (global, width as f64, height as f64)
        });
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
        decoded
    })
}

/// Draws the `source` part of an image over `target`.
pub(super) fn draw(
    env: &mut jni::Env,
    canvas: &JObject,
    paint: &JObject,
    handle: i64,
    source: Area,
    target: Area,
) -> jni::errors::Result<()> {
    let images = IMAGES.lock().unwrap();
    let Some(image) = images.get(handle) else {
        return Ok(());
    };
    let Some((source, target)) = image.placement(source, target) else {
        return Ok(());
    };
    // A source `Rect` has whole pixels only, so the whole image is drawn and cut to the target.
    let whole = rect_f(env, &image.whole(source, target))?;
    let target = rect_f(env, &target)?;
    call!(env, canvas, "save", "()I");
    call!(
        env,
        canvas,
        "clipRect",
        "(Landroid/graphics/RectF;)Z",
        JValue::Object(&target)
    );
    call!(
        env,
        canvas,
        "drawBitmap",
        "(Landroid/graphics/Bitmap;Landroid/graphics/Rect;Landroid/graphics/RectF;Landroid/graphics/Paint;)V",
        JValue::Object(image.native.as_obj()),
        JValue::Object(&JObject::null()),
        JValue::Object(&whole),
        JValue::Object(paint)
    );
    call!(env, canvas, "restore", "()V");
    Ok(())
}
