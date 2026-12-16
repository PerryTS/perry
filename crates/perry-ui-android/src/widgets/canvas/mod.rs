//! Canvas: an `ImageView` showing a bitmap that each frame replays its recording into.

mod draw;
mod images;
mod text;

pub use images::load as load_image;

use crate::jni_bridge;
use jni::objects::JObject;
use jni::JValue;
use perry_ui::canvas::Recording;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

struct Canvas {
    /// In device pixels, `density` of them to each unit a program draws in.
    width: i32,
    height: i32,
    density: f32,
    recording: Recording,
    /// Has something to draw since the last `flush_dirty`.
    dirty: bool,
}

/// Shared between threads: a canvas is created on the perry-native thread and drawn from
/// timers on the UI thread.
static CANVASES: LazyLock<Mutex<HashMap<i64, Canvas>>> = LazyLock::new(Mutex::default);

pub fn create(width: f64, height: f64) -> i64 {
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 32);

        let activity = super::get_activity(env);

        // Get display density to convert dp to px
        let resources = env
            .call_method(
                &activity,
                jni::jni_str!("getResources"),
                jni::jni_sig!("()Landroid/content/res/Resources;"),
                &[],
            )
            .expect("getResources")
            .l()
            .expect("resources");
        let display_metrics = env
            .call_method(
                &resources,
                jni::jni_str!("getDisplayMetrics"),
                jni::jni_sig!("()Landroid/util/DisplayMetrics;"),
                &[],
            )
            .expect("getDisplayMetrics")
            .l()
            .expect("displayMetrics");
        let density = env
            .get_field(
                &display_metrics,
                jni::jni_str!("density"),
                jni::jni_sig!("F"),
            )
            .expect("density")
            .f()
            .expect("float");

        let w = (width as f32 * density) as i32;
        let h = (height as f32 * density) as i32;

        // Create ImageView
        let image_view = env
            .new_object(
                jni::jni_str!("android/widget/ImageView"),
                jni::jni_sig!("(Landroid/content/Context;)V"),
                &[JValue::Object(&activity)],
            )
            .expect("Failed to create ImageView");

        // Set explicit layout params so the ImageView has a visible size
        let layout_params = env
            .new_object(
                jni::jni_str!("android/widget/LinearLayout$LayoutParams"),
                jni::jni_sig!("(II)V"),
                &[JValue::Int(w), JValue::Int(h)],
            )
            .expect("Failed to create LayoutParams");
        let _ = env.call_method(
            &image_view,
            jni::jni_str!("setLayoutParams"),
            jni::jni_sig!("(Landroid/view/ViewGroup$LayoutParams;)V"),
            &[JValue::Object(&layout_params)],
        );

        // Scale type: FIT_XY so the bitmap fills the allocated space
        let scale_class = env
            .find_class(jni::jni_str!("android/widget/ImageView$ScaleType"))
            .expect("ScaleType");
        let fit_xy = env
            .get_static_field(
                &scale_class,
                jni::jni_str!("FIT_XY"),
                jni::jni_sig!("Landroid/widget/ImageView$ScaleType;"),
            )
            .expect("FIT_XY")
            .l()
            .expect("scale type");
        let _ = env.call_method(
            &image_view,
            jni::jni_str!("setScaleType"),
            jni::jni_sig!("(Landroid/widget/ImageView$ScaleType;)V"),
            &[JValue::Object(&fit_xy)],
        );

        show(env, &image_view, w, h, |_, _| {});

        let global =
            jni_bridge::new_global_ref(env, image_view).expect("Failed to create global ref");
        let handle = super::register_widget(global);
        let canvas = Canvas {
            width: w,
            height: h,
            density,
            recording: Recording::default(),
            dirty: false,
        };
        CANVASES.lock().unwrap().insert(handle, canvas);

        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
        handle
    })
}

/// Run `change` on the recording behind `handle`, and mark it dirty when it asks for that.
pub fn update(handle: i64, change: impl FnOnce(&mut Recording) -> bool) {
    if let Some(canvas) = CANVASES.lock().unwrap().get_mut(&handle) {
        canvas.dirty |= change(&mut canvas.recording);
    }
}

/// Draw each dirty canvas once. The UI pump calls this on every tick after the JS timers, so
/// the calls between two ticks form one frame.
pub fn flush_dirty() {
    let mut canvases = CANVASES.lock().unwrap();
    for (handle, canvas) in canvases.iter_mut().filter(|(_, canvas)| canvas.dirty) {
        canvas.dirty = false;
        let Some(view) = super::get_widget(*handle) else {
            continue;
        };
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 64);
            let (width, height) = (canvas.width, canvas.height);
            let commands = canvas.recording.next_frame((width as f64, height as f64));
            show(env, view.as_obj(), width, height, |env, bitmap| {
                draw::draw(env, bitmap, commands, (width, height), canvas.density);
            });
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        });
    }
}

/// Show a new bitmap in `view`, transparent until `draw` fills it.
fn show(
    env: &mut jni::Env,
    view: &JObject,
    w: i32,
    h: i32,
    draw: impl FnOnce(&mut jni::Env, &JObject),
) {
    // Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
    let config_class = env
        .find_class(jni::jni_str!("android/graphics/Bitmap$Config"))
        .expect("Bitmap$Config");
    let argb_config = env
        .get_static_field(
            &config_class,
            jni::jni_str!("ARGB_8888"),
            jni::jni_sig!("Landroid/graphics/Bitmap$Config;"),
        )
        .expect("ARGB_8888")
        .l()
        .expect("config object");

    let bitmap = env
        .call_static_method(
            jni::jni_str!("android/graphics/Bitmap"),
            jni::jni_str!("createBitmap"),
            jni::jni_sig!("(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;"),
            &[JValue::Int(w), JValue::Int(h), JValue::Object(&argb_config)],
        )
        .expect("createBitmap")
        .l()
        .expect("bitmap");

    draw(env, &bitmap);
    let _ = env.call_method(
        view,
        jni::jni_str!("setImageBitmap"),
        jni::jni_sig!("(Landroid/graphics/Bitmap;)V"),
        &[JValue::Object(&bitmap)],
    );
}
