pub mod accessibility;
pub mod adbanner;
pub mod attributed_text;
pub mod bloomview;
pub mod bottom_nav;
pub mod button;
pub mod calendar;
pub mod canvas;
pub mod chart;
pub mod combobox;
pub mod date_picker;
pub mod divider;
pub mod form;
pub mod hstack;
pub mod image;
pub mod image_gallery;
pub mod lazyvstack;
pub mod map_view;
pub mod material_symbols;
pub mod picker;
pub mod progressview;
pub mod qrcode;
pub mod rich_text;
pub mod rich_tooltip;
pub mod scrollview;
pub mod securefield;
pub mod slider;
pub mod spacer;
pub mod splitview;
pub mod tabbar;
pub mod table;
pub mod text;
pub mod textarea;
pub mod textfield;
pub mod toast;
pub mod toggle;
pub mod tree_view;
pub mod vstack;
pub mod webview;
pub mod wheel_picker;
pub mod zstack;

use crate::jni_bridge::GlobalRef;
use jni::objects::JObject;
use jni::JValue;
use perry_ui::ControlSize;
use std::sync::Mutex;

use crate::jni_bridge;

unsafe extern "C" {
    fn __android_log_print(prio: i32, tag: *const u8, fmt: *const u8, ...) -> i32;
}

/// Global widget registry — shared across threads so widgets created on
/// the native thread can be accessed from UI-thread callbacks.
/// A handle dies with the owner it was created under. Each entry carries its
/// registration number: slots are reused, so slot order is not creation order.
static WIDGETS: Mutex<perry_ui::slots::Slots<(u64, GlobalRef)>> =
    Mutex::new(perry_ui::slots::Slots::new());
static NEXT_REGISTRATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Perry JS ABI is NaN-boxed doubles. Widget handles from register_widget
/// are returned to TS as POINTER-tagged NaNs (0x7FFD_…_payload) with the
/// plain 1-based id in the lower 48 bits — same encoding as heap pointers,
/// but the payload is a small integer index, not a heap address.
///
/// `declare function` style FFIs must take `handle: f64` (System V float
/// regs) and decode here. An `i64` parameter leaves the real handle in an
/// xmm register while C reads garbage from rdi.
pub fn decode_js_handle_f64(v: f64) -> i64 {
    let bits = v.to_bits();
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    const INT32_TAG: u64 = 0x7FFE_0000_0000_0000;
    const TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
    const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
    let tag = bits & TAG_MASK;
    if tag == POINTER_TAG {
        return (bits & POINTER_MASK) as i64;
    }
    if tag == INT32_TAG {
        return (bits as u32) as i32 as i64;
    }
    if v.is_finite() && v >= 1.0 && v < 1_000_000.0 && (v - v.trunc()).abs() < 1e-9 {
        return v as i64;
    }
    0
}

fn coerce_handle_i64(handle: i64) -> i64 {
    if handle > 0 && handle < 1_000_000 {
        return handle;
    }
    let bits = handle as u64;
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    const INT32_TAG: u64 = 0x7FFE_0000_0000_0000;
    const TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
    const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
    let tag = bits & TAG_MASK;
    if tag == POINTER_TAG {
        return (bits & POINTER_MASK) as i64;
    }
    if tag == INT32_TAG {
        return (bits as u32) as i32 as i64;
    }
    let as_f = f64::from_bits(bits);
    if as_f.is_finite() && as_f >= 1.0 && as_f < 1_000_000.0 && (as_f - as_f.trunc()).abs() < 1e-9 {
        return as_f as i64;
    }
    handle
}

/// Store an Android View and return its handle (1-based i64).
pub fn register_widget(view: GlobalRef) -> i64 {
    let seq = NEXT_REGISTRATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let handle = WIDGETS.lock().unwrap().insert((seq, view));
    perry_ui::reactive::owner::on_cleanup(move || release_widget(handle));
    handle
}

/// Retire `handle` and drop its global ref; the Java view lives on while the
/// view tree or a running callback still holds it.
pub(crate) fn release_widget(handle: i64) {
    let released = WIDGETS.lock().unwrap().remove(handle);
    if released.is_some() {
        toggle::forget(handle);
        perry_ui::widget::release(handle);
    }
}

/// Retrieve the JNI GlobalRef for a given widget handle.
pub fn get_widget(handle: i64) -> Option<GlobalRef> {
    let handle = coerce_handle_i64(handle);
    if handle <= 0 {
        return None;
    }
    WIDGETS
        .lock()
        .unwrap()
        .get(handle)
        .map(|(_, view)| view.clone())
}

/// Set the hidden state of a widget (View.VISIBLE=0, View.GONE=8).
pub fn set_hidden(handle: i64, hidden: bool) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let visibility = if hidden { 8i32 } else { 0i32 }; // View.GONE=8, View.VISIBLE=0
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setVisibility"),
                jni::jni_sig!("(I)V"),
                &[JValue::Int(visibility)],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Remove all child views from a ViewGroup container.
/// When clearing the root widget, also releases global refs for all child widgets
/// to prevent JNI global reference table overflow on rebuilds.
pub fn clear_children(handle: i64) {
    // Track the first widget that gets clearChildren called — it's the root
    crate::app::track_root_candidate(handle);
    if let Some(parent_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let _ = env.call_method(
                parent_ref.as_obj(),
                jni::jni_str!("removeAllViews"),
                jni::jni_sig!("()V"),
                &[],
            );
            unsafe {
                if env.exception_check() {
                    let _ = env.exception_describe();
                    let _ = env.exception_clear();
                }
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }

            // A root rebuild after the initial build releases every widget
            // registered after the root, but not the toolbar above it. During the initial build siblings of
            // a cleared container are still being created.
            if crate::app::is_initialized() {
                let root = crate::app::get_root_handle();
                if handle == perry_ui::navigation::host(root) {
                    let widgets = WIDGETS.lock().unwrap();
                    let root_seq = widgets.get(handle).map_or(u64::MAX, |(seq, _)| *seq);
                    let after_root: Vec<i64> = widgets
                        .iter()
                        .filter(|(_, (seq, _))| *seq > root_seq)
                        .map(|(h, _)| h)
                        .filter(|h| !perry_ui::toolbar::holds(*h))
                        .collect();
                    drop(widgets);
                    for h in after_root {
                        release_widget(h);
                    }
                }
            }
        })
    }
}

/// Add a child view to a parent ViewGroup. PerryBridge.relayout sizes it from
/// its layout intent and the parent stack's alignment / distribution.
pub fn add_child(parent_handle: i64, child_handle: i64) {
    if let (Some(parent_ref), Some(child_ref)) =
        (get_widget(parent_handle), get_widget(child_handle))
    {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 16);

            // Debug: log parent/child handles and child class
            unsafe {
                __android_log_print(
                    3,
                    b"PerryWidgets\0".as_ptr(),
                    b"add_child: parent=%lld child=%lld\0".as_ptr(),
                    parent_handle,
                    child_handle,
                );
            }

            let result = env.call_method(
                parent_ref.as_obj(),
                jni::jni_str!("addView"),
                jni::jni_sig!("(Landroid/view/View;)V"),
                &[JValue::Object(child_ref.as_obj())],
            );

            // Size the child by its layout intent and the parent's rules.
            if result.is_ok() {
                relayout(env, child_ref.as_obj());
            }

            unsafe {
                if env.exception_check() {
                    __android_log_print(
                        6,
                        b"PerryWidgets\0".as_ptr(),
                        b"add_child: JNI EXCEPTION!\0".as_ptr(),
                    );
                    let _ = env.exception_describe();
                    let _ = env.exception_clear();
                }
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Add a child view to a parent ViewGroup at a specific index.
pub fn add_child_at(parent_handle: i64, child_handle: i64, index: i64) {
    if let (Some(parent_ref), Some(child_ref)) =
        (get_widget(parent_handle), get_widget(child_handle))
    {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let _ = env.call_method(
                parent_ref.as_obj(),
                jni::jni_str!("addView"),
                jni::jni_sig!("(Landroid/view/View;I)V"),
                &[
                    JValue::Object(child_ref.as_obj()),
                    JValue::Int(index as i32),
                ],
            );
            relayout(env, child_ref.as_obj());
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Get the Activity context via PerryBridge.
pub fn get_activity<'a>(env: &mut jni::Env<'a>) -> JObject<'a> {
    try_activity(env).expect("Failed to get Activity")
}

pub(crate) fn try_activity<'a>(env: &mut jni::Env<'a>) -> jni::errors::Result<JObject<'a>> {
    let bridge_class = jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class))?;
    let bridge_cls: &jni::objects::JClass = &bridge_class;
    env.call_static_method(
        bridge_cls,
        jni::jni_str!("getActivity"),
        jni::jni_sig!("()Landroid/app/Activity;"),
        &[],
    )?
    .l()
}

/// Set enabled/disabled on a widget.
pub fn set_enabled(handle: i64, enabled: bool) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setEnabled"),
                jni::jni_sig!("(Z)V"),
                &[JValue::Bool(enabled)],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set tooltip (API 26+).
pub fn set_tooltip(handle: i64, text: &str) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let jstr = env.new_string(text).expect("tooltip string");
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setTooltipText"),
                jni::jni_sig!("(Ljava/lang/CharSequence;)V"),
                &[JValue::Object(&jstr)],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Name `field` with the `label` view. A content description would replace what TalkBack
/// reads of a text field's value.
pub fn set_label_for(label: i64, field: i64) {
    let (Some(label_ref), Some(field_ref)) = (get_widget(label), accessibility::target(field))
    else {
        return;
    };
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let mut id = env
            .call_method(
                field_ref.as_obj(),
                jni::jni_str!("getId"),
                jni::jni_sig!("()I"),
                &[],
            )
            .and_then(|v| v.i())
            .unwrap_or(-1);
        // View.NO_ID = -1
        if id == -1 {
            id = env
                .call_static_method(
                    jni::jni_str!("android/view/View"),
                    jni::jni_str!("generateViewId"),
                    jni::jni_sig!("()I"),
                    &[],
                )
                .and_then(|v| v.i())
                .unwrap_or(-1);
            let _ = env.call_method(
                field_ref.as_obj(),
                jni::jni_str!("setId"),
                jni::jni_sig!("(I)V"),
                &[JValue::Int(id)],
            );
        }
        let _ = env.call_method(
            label_ref.as_obj(),
            jni::jni_str!("setLabelFor"),
            jni::jni_sig!("(I)V"),
            &[JValue::Int(id)],
        );
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
    })
}

/// Set control size (map to scale).
pub fn set_control_size(handle: i64, size: ControlSize) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let scale = match size {
                ControlSize::Mini => 0.75f32,
                ControlSize::Small => 0.85f32,
                ControlSize::Regular => 1.0f32,
                ControlSize::Large => 1.15f32,
            };
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setScaleX"),
                jni::jni_sig!("(F)V"),
                &[JValue::Float(scale)],
            );
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setScaleY"),
                jni::jni_sig!("(F)V"),
                &[JValue::Float(scale)],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set corner radius via GradientDrawable.
/// If the view already has a GradientDrawable background, updates its corner radius
/// (preserving the existing color). Otherwise creates a new transparent GradientDrawable.
pub fn set_corner_radius(handle: i64, radius: f64) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 16);
            let radius_px = dp_to_px(env, radius as f32) as f32;

            // Try to reuse existing GradientDrawable background (preserving color)
            let mut reused = false;
            if let Ok(bg) = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("getBackground"),
                jni::jni_sig!("()Landroid/graphics/drawable/Drawable;"),
                &[],
            ) {
                if let Ok(bg_obj) = bg.l() {
                    if !bg_obj.is_null() {
                        if env
                            .is_instance_of(
                                &bg_obj,
                                jni::jni_str!("android/graphics/drawable/GradientDrawable"),
                            )
                            .unwrap_or(false)
                        {
                            let _ = env.call_method(
                                &bg_obj,
                                jni::jni_str!("setCornerRadius"),
                                jni::jni_sig!("(F)V"),
                                &[JValue::Float(radius_px)],
                            );
                            reused = true;
                        }
                    }
                }
            }
            if !reused {
                let gd = env
                    .new_object(
                        jni::jni_str!("android/graphics/drawable/GradientDrawable"),
                        jni::jni_sig!("()V"),
                        &[],
                    )
                    .expect("GradientDrawable");
                let _ = env.call_method(
                    &gd,
                    jni::jni_str!("setCornerRadius"),
                    jni::jni_sig!("(F)V"),
                    &[JValue::Float(radius_px)],
                );
                let _ = env.call_method(
                    &gd,
                    jni::jni_str!("setColor"),
                    jni::jni_sig!("(I)V"),
                    &[JValue::Int(0)],
                );
                let _ = env.call_method(
                    view_ref.as_obj(),
                    jni::jni_str!("setBackground"),
                    jni::jni_sig!("(Landroid/graphics/drawable/Drawable;)V"),
                    &[JValue::Object(&gd)],
                );
            }
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setClipToOutline"),
                jni::jni_sig!("(Z)V"),
                &[JValue::Bool(true)],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set background color using GradientDrawable for compatibility with corner radius.
/// If the view already has a GradientDrawable, updates its color (preserving corner radius).
///
/// Material / AppCompat buttons also need backgroundTint cleared or the tint
/// paints over (or instead of) the drawable we set — which left daisy-perry
/// looking like default gray Material chips forever.
pub fn set_background_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    unsafe {
        __android_log_print(
            3,
            b"PerryStyle\0".as_ptr(),
            b"set_bg decoded_handle=%lld r=%.3f g=%.3f b=%.3f a=%.3f\0".as_ptr(),
            handle,
            r,
            g,
            b,
            a,
        );
    }
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 24);
            let color = argb([r, g, b, a]);

            // Clear backgroundTint so MaterialButton doesn't paint over our drawable.
            // Signature: setBackgroundTintList(ColorStateList?) — pass null.
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setBackgroundTintList"),
                jni::jni_sig!("(Landroid/content/res/ColorStateList;)V"),
                &[JValue::Object(&JObject::null())],
            );
            if env.exception_check() {
                let _ = env.exception_clear();
            }

            // Prefer GradientDrawable so corner radius can share the same bg.
            let mut reused = false;
            if let Ok(bg) = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("getBackground"),
                jni::jni_sig!("()Landroid/graphics/drawable/Drawable;"),
                &[],
            ) {
                if let Ok(bg_obj) = bg.l() {
                    if !bg_obj.is_null() {
                        if env
                            .is_instance_of(
                                &bg_obj,
                                jni::jni_str!("android/graphics/drawable/GradientDrawable"),
                            )
                            .unwrap_or(false)
                        {
                            let _ = env.call_method(
                                &bg_obj,
                                jni::jni_str!("setColor"),
                                jni::jni_sig!("(I)V"),
                                &[JValue::Int(color)],
                            );
                            reused = true;
                        }
                    }
                }
            }
            if !reused {
                let gd = env
                    .new_object(
                        jni::jni_str!("android/graphics/drawable/GradientDrawable"),
                        jni::jni_sig!("()V"),
                        &[],
                    )
                    .expect("GradientDrawable");
                let _ = env.call_method(
                    &gd,
                    jni::jni_str!("setColor"),
                    jni::jni_sig!("(I)V"),
                    &[JValue::Int(color)],
                );
                // solid shape rect
                let _ = env.call_method(
                    &gd,
                    jni::jni_str!("setShape"),
                    jni::jni_sig!("(I)V"),
                    &[JValue::Int(0)],
                );
                let _ = env.call_method(
                    view_ref.as_obj(),
                    jni::jni_str!("setBackground"),
                    jni::jni_sig!("(Landroid/graphics/drawable/Drawable;)V"),
                    &[JValue::Object(&gd)],
                );
            }

            // MaterialButton: the real paint path is backgroundTintList.
            // Set it to our solid color so the button actually shows DaisyUI fills.
            // Buttons only: on any other view the tint (SRC_IN) multiplies the
            // drawable's alpha by the colour's alpha a second time, so a 20%
            // white fill painted at 4%.
            let is_button = env
                .is_instance_of(view_ref.as_obj(), jni::jni_str!("android/widget/Button"))
                .unwrap_or(false);
            if !is_button {
                // nothing: the GradientDrawable above already has the colour
            } else if let Ok(csl) = env.call_static_method(
                jni::jni_str!("android/content/res/ColorStateList"),
                jni::jni_str!("valueOf"),
                jni::jni_sig!("(I)Landroid/content/res/ColorStateList;"),
                &[JValue::Int(color)],
            ) {
                if let Ok(csl_obj) = csl.l() {
                    let _ = env.call_method(
                        view_ref.as_obj(),
                        jni::jni_str!("setBackgroundTintList"),
                        jni::jni_sig!("(Landroid/content/res/ColorStateList;)V"),
                        &[JValue::Object(&csl_obj)],
                    );
                }
            }
            if env.exception_check() {
                let _ = env.exception_clear();
            }

            unsafe {
                __android_log_print(
                    3,
                    b"PerryStyle\0".as_ptr(),
                    b"set_bg applied handle=%lld color=0x%08x\0".as_ptr(),
                    handle,
                    color as u32,
                );
            }
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    } else {
        unsafe {
            __android_log_print(
                6,
                b"PerryStyle\0".as_ptr(),
                b"set_bg MISSING handle=%lld\0".as_ptr(),
                handle,
            );
        }
    }
}

/// Set drop shadow on a widget (issue #185 Phase B).
///
/// Maps the cross-platform `(r, g, b, a, blur, offset_x, offset_y)` shape
/// onto Android's Material elevation model. Android Views don't expose
/// arbitrary blur/offset/color shadows like CSS or CALayer; instead the
/// platform owns the lighting and the app picks the elevation depth (in
/// dp). The mapping:
///   - `elevation = blur / 2` dp (clamped to ≥ 0). A 12-px blur becomes a
///     6 dp elevation, which gives a Material-style soft shadow that
///     reads similarly to the iOS / macOS / Web twins.
///   - `(r, g, b, a)` is forwarded to `setOutlineSpotShadowColor` and
///     `setOutlineAmbientShadowColor` (API 28+). Both calls silently
///     no-op on API 24-27, so we don't gate them — older devices get the
///     default system shadow color, newer devices get the requested tint.
///   - `(offset_x, offset_y)` is intentionally ignored — Android's
///     elevation model derives shadow direction from the device-level
///     light source, not per-widget. Phase C's `style: { shadow: {...} }`
///     ergonomic API will document this caveat.
pub fn set_shadow(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
    blur: f64,
    _offset_x: f64,
    _offset_y: f64,
) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);

            let elevation_dp = (blur / 2.0).max(0.0) as f32;
            let elevation_px = dp_to_px(env, elevation_dp) as f32;
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setElevation"),
                jni::jni_sig!("(F)V"),
                &[JValue::Float(elevation_px)],
            );

            // API 28+ shadow tinting; both call_method results are ignored
            // because older API levels just don't have the method and we
            // accept the system default in that case.
            let color = argb([r, g, b, a]);
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setOutlineSpotShadowColor"),
                jni::jni_sig!("(I)V"),
                &[JValue::Int(color)],
            );
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setOutlineAmbientShadowColor"),
                jni::jni_sig!("(I)V"),
                &[JValue::Int(color)],
            );

            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set background gradient.
pub fn set_background_gradient(
    handle: i64,
    r1: f64,
    g1: f64,
    b1: f64,
    a1: f64,
    r2: f64,
    g2: f64,
    b2: f64,
    a2: f64,
    direction: f64,
) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 16);

            let c1 = argb([r1, g1, b1, a1]);
            let c2 = argb([r2, g2, b2, a2]);

            let gd = env
                .new_object(
                    jni::jni_str!("android/graphics/drawable/GradientDrawable"),
                    jni::jni_sig!("()V"),
                    &[],
                )
                .expect("GradientDrawable");

            // Set colors
            let colors = env.new_int_array(2).expect("int array");
            let _ = colors.set_region(env, 0, &[c1, c2]);
            let _ = env.call_method(
                &gd,
                jni::jni_str!("setColors"),
                jni::jni_sig!("([I)V"),
                &[JValue::Object(&colors)],
            );

            // Set orientation
            let orient_name = if direction < 0.5 {
                "TOP_BOTTOM"
            } else {
                "LEFT_RIGHT"
            };
            let orient_class = env
                .find_class(jni::jni_str!(
                    "android/graphics/drawable/GradientDrawable$Orientation"
                ))
                .expect("Orientation");
            let orient = env
                .get_static_field(
                    &orient_class,
                    jni::strings::JNIString::new(orient_name),
                    jni::jni_sig!("Landroid/graphics/drawable/GradientDrawable$Orientation;"),
                )
                .expect("orient")
                .l()
                .expect("orient obj");
            let _ = env.call_method(
                &gd,
                jni::jni_str!("setOrientation"),
                jni::jni_sig!("(Landroid/graphics/drawable/GradientDrawable$Orientation;)V"),
                &[JValue::Object(&orient)],
            );

            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setBackground"),
                jni::jni_sig!("(Landroid/graphics/drawable/Drawable;)V"),
                &[JValue::Object(&gd)],
            );

            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set on-hover callback (no-op on Android touch devices).
pub fn set_on_hover(_handle: i64, _callback: f64) {
    // No-op — hover events are uncommon on touch devices
}

/// Set double-click (double-tap) callback.
pub fn set_on_double_click(_handle: i64, _callback: f64) {
    // Would require GestureDetector setup via PerryBridge
    // No-op for now
}

// Continuous pointer events (issue #1868). Real implementation lives
// in [`crate::pointer`], which calls into the Kotlin
// `PerryBridge.setOnPointerCallbacks` to install a `View.OnTouchListener`.

/// Animate opacity. `duration_secs` is in seconds.
pub fn animate_opacity(handle: i64, target: f64, duration_secs: f64) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let animator = env
                .call_method(
                    view_ref.as_obj(),
                    jni::jni_str!("animate"),
                    jni::jni_sig!("()Landroid/view/ViewPropertyAnimator;"),
                    &[],
                )
                .expect("animate")
                .l()
                .expect("animator");
            let dur_ms = (duration_secs * 1000.0) as i64;
            let _ = env.call_method(
                &animator,
                jni::jni_str!("alpha"),
                jni::jni_sig!("(F)Landroid/view/ViewPropertyAnimator;"),
                &[JValue::Float(target as f32)],
            );
            let _ = env.call_method(
                &animator,
                jni::jni_str!("setDuration"),
                jni::jni_sig!("(J)Landroid/view/ViewPropertyAnimator;"),
                &[JValue::Long(dur_ms)],
            );
            let _ = env.call_method(&animator, jni::jni_str!("start"), jni::jni_sig!("()V"), &[]);
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Animate position. `duration_secs` is in seconds.
pub fn animate_position(handle: i64, dx: f64, dy: f64, duration_secs: f64) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let animator = env
                .call_method(
                    view_ref.as_obj(),
                    jni::jni_str!("animate"),
                    jni::jni_sig!("()Landroid/view/ViewPropertyAnimator;"),
                    &[],
                )
                .expect("animate")
                .l()
                .expect("animator");
            let dur_ms = (duration_secs * 1000.0) as i64;
            let _ = env.call_method(
                &animator,
                jni::jni_str!("translationXBy"),
                jni::jni_sig!("(F)Landroid/view/ViewPropertyAnimator;"),
                &[JValue::Float(dx as f32)],
            );
            let _ = env.call_method(
                &animator,
                jni::jni_str!("translationYBy"),
                jni::jni_sig!("(F)Landroid/view/ViewPropertyAnimator;"),
                &[JValue::Float(dy as f32)],
            );
            let _ = env.call_method(
                &animator,
                jni::jni_str!("setDuration"),
                jni::jni_sig!("(J)Landroid/view/ViewPropertyAnimator;"),
                &[JValue::Long(dur_ms)],
            );
            let _ = env.call_method(&animator, jni::jni_str!("start"), jni::jni_sig!("()V"), &[]);
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set a fixed width on a widget via LayoutParams.
/// Record a sizing intent and recompute the view's LayoutParams (see
/// `PerryBridge.relayout`). kind: 0 width px, 1 height px, 2 hugging,
/// 3 match width, 4 match height.
pub fn layout_intent(handle: i64, kind: i32, value: f32) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let bridge_class =
                jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
            let bridge_cls: &jni::objects::JClass = &bridge_class;
            let _ = env.call_static_method(
                bridge_cls,
                jni::jni_str!("layoutIntent"),
                jni::jni_sig!("(Landroid/view/View;IF)V"),
                &[
                    JValue::Object(view_ref.as_obj()),
                    JValue::Int(kind),
                    JValue::Float(value),
                ],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Recompute a just-added child's LayoutParams from its intent and parent.
fn relayout(env: &mut jni::Env, child: &JObject) {
    let bridge_class =
        jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
    let bridge_cls: &jni::objects::JClass = &bridge_class;
    let _ = env.call_static_method(
        bridge_cls,
        jni::jni_str!("relayout"),
        jni::jni_sig!("(Landroid/view/View;)V"),
        &[JValue::Object(child)],
    );
}

pub fn set_width(handle: i64, width: f64) {
    let px = jni_bridge::with_env(|env| dp_to_px(env, width as f32));
    layout_intent(handle, 0, px as f32);
}

/// Set a fixed height on a widget via LayoutParams.
pub fn set_height(handle: i64, height: f64) {
    let px = jni_bridge::with_env(|env| dp_to_px(env, height as f32));
    layout_intent(handle, 1, px as f32);
}

/// Take a view out of the view that has it, so another can.
pub fn leave_parent(handle: i64) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    jni_bridge::with_env(|env| {
        let _ = jni_bridge::push_local_frame(env, 8);
        let parent = env
            .call_method(
                view.as_obj(),
                jni::jni_str!("getParent"),
                jni::jni_sig!("()Landroid/view/ViewParent;"),
                &[],
            )
            .and_then(|parent| parent.l());
        if let Some(parent) = parent.ok().filter(|parent| !parent.is_null()) {
            let _ = env.call_method(
                &parent,
                jni::jni_str!("removeView"),
                jni::jni_sig!("(Landroid/view/View;)V"),
                &[JValue::Object(view.as_obj())],
            );
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
    })
}

/// Remove a single child view from a parent ViewGroup.
pub fn remove_child(parent_handle: i64, child_handle: i64) {
    if let (Some(parent_ref), Some(child_ref)) =
        (get_widget(parent_handle), get_widget(child_handle))
    {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let _ = env.call_method(
                parent_ref.as_obj(),
                jni::jni_str!("removeView"),
                jni::jni_sig!("(Landroid/view/View;)V"),
                &[JValue::Object(child_ref.as_obj())],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Reorder a child widget within a parent ViewGroup by index.
pub fn reorder_child(parent_handle: i64, from_index: i64, to_index: i64) {
    if let Some(parent_ref) = get_widget(parent_handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 16);
            // Get child at from_index
            let child_result = env.call_method(
                parent_ref.as_obj(),
                jni::jni_str!("getChildAt"),
                jni::jni_sig!("(I)Landroid/view/View;"),
                &[JValue::Int(from_index as i32)],
            );
            if let Ok(child_val) = child_result {
                if let Ok(child_obj) = child_val.l() {
                    if !child_obj.is_null() {
                        // Remove and re-add at target index
                        let _ = env.call_method(
                            parent_ref.as_obj(),
                            jni::jni_str!("removeViewAt"),
                            jni::jni_sig!("(I)V"),
                            &[JValue::Int(from_index as i32)],
                        );
                        let _ = env.call_method(
                            parent_ref.as_obj(),
                            jni::jni_str!("addView"),
                            jni::jni_sig!("(Landroid/view/View;I)V"),
                            &[JValue::Object(&child_obj), JValue::Int(to_index as i32)],
                        );
                    }
                }
            }
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Pin a child view's width to match its parent (MATCH_PARENT).
pub fn match_parent_width(child_handle: i64) {
    layout_intent(child_handle, 3, 1.0);
}

/// Pin a child view's height to match its parent (MATCH_PARENT).
pub fn match_parent_height(child_handle: i64) {
    layout_intent(child_handle, 4, 1.0);
}

/// Nothing to set: a `LinearLayout` always gives the space of a hidden child to the others.
pub fn set_detaches_hidden(_handle: i64, _detaches: bool) {}

fn set_stack_property(handle: i64, setter: &'static jni::strings::JNIStr, value: i32) {
    let Some(view) = get_widget(handle) else {
        return;
    };
    jni_bridge::in_frame(8, |env| {
        let bridge = jni_bridge::with_cache(|cache| env.new_local_ref(&cache.perry_bridge_class))?;
        env.call_static_method(
            &bridge,
            setter,
            jni::jni_sig!("(Landroid/view/View;I)V"),
            &[jni::JValue::Object(view.as_obj()), jni::JValue::Int(value)],
        )
        .map(drop)
    });
}

/// Every value but 1, which gives each child the same space, lays out as 0. The bridge keeps it
/// in the stack, so it also applies to the children that are added later.
pub fn set_distribution(handle: i64, distribution: i64) {
    let equally = i32::from(distribution == 1);
    set_stack_property(handle, jni::jni_str!("setStackDistribution"), equally);
}

/// `alignment` is a value of `NSLayoutAttribute`. The bridge takes 0 for fill, 1 for the start,
/// 3 for the center and 4 for the end.
pub fn set_alignment(handle: i64, alignment: i64) {
    let alignment = match alignment {
        0 | 7 | 8 => 0,
        1 | 3 | 5 | 11 | 12 => 1,
        2 | 4 | 6 => 4,
        9 | 10 => 3,
        _ => return,
    };
    set_stack_property(handle, jni::jni_str!("setStackAlignment"), alignment);
}

/// Set border color (GradientDrawable stroke). PerryBridge keeps colour and
/// width per view, so the two setters can come in either order.
pub fn set_border_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let color = argb([r, g, b, a]);
            let bridge_class =
                jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
            let bridge_cls: &jni::objects::JClass = &bridge_class;
            if env
                .call_static_method(
                    bridge_cls,
                    jni::jni_str!("setBorderColor"),
                    jni::jni_sig!("(Landroid/view/View;I)V"),
                    &[JValue::Object(view_ref.as_obj()), JValue::Int(color)],
                )
                .is_err()
            {
                let _ = env.exception_clear();
            }
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set border width in points (GradientDrawable stroke, keeps the colour).
pub fn set_border_width(handle: i64, width: f64) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let width_px = if width <= 0.0 {
                0
            } else {
                dp_to_px(env, width as f32).max(1)
            };
            let bridge_class =
                jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
            let bridge_cls: &jni::objects::JClass = &bridge_class;
            if env
                .call_static_method(
                    bridge_cls,
                    jni::jni_str!("setBorderWidthPx"),
                    jni::jni_sig!("(Landroid/view/View;I)V"),
                    &[JValue::Object(view_ref.as_obj()), JValue::Int(width_px)],
                )
                .is_err()
            {
                let _ = env.exception_clear();
            }
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set edge insets (padding) on a widget.
pub fn set_edge_insets(handle: i64, top: f64, left: f64, bottom: f64, right: f64) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let t = dp_to_px(env, top as f32);
            let l = dp_to_px(env, left as f32);
            let b = dp_to_px(env, bottom as f32);
            let r = dp_to_px(env, right as f32);
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setPadding"),
                jni::jni_sig!("(IIII)V"),
                &[
                    JValue::Int(l),
                    JValue::Int(t),
                    JValue::Int(r),
                    JValue::Int(b),
                ],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set view opacity (alpha) in [0.0, 1.0].
pub fn set_opacity(handle: i64, alpha: f64) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let _ = env.call_method(
                view_ref.as_obj(),
                jni::jni_str!("setAlpha"),
                jni::jni_sig!("(F)V"),
                &[JValue::Float(alpha as f32)],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set on-click callback for any widget (via PerryBridge).
pub fn set_on_click(handle: i64, callback: f64) {
    if let Some(view_ref) = get_widget(handle) {
        jni_bridge::with_env(|env| {
            let _ = jni_bridge::push_local_frame(env, 8);
            let cb_key = crate::callback::register(callback);
            let bridge_class =
                jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
            let bridge_cls: &jni::objects::JClass = &bridge_class;
            let _ = env.call_static_method(
                bridge_cls,
                jni::jni_str!("setOnClickCallback"),
                jni::jni_sig!("(Landroid/view/View;J)V"),
                &[JValue::Object(view_ref.as_obj()), JValue::Long(cb_key)],
            );
            unsafe {
                let _ = jni_bridge::pop_local_frame(env, &JObject::null());
            }
        })
    }
}

/// Set content hugging priority (layout weight hint).
/// On Android, this maps to LinearLayout.LayoutParams.weight.
/// A low hugging value means the view WANTS to expand (high weight).
pub fn set_hugging_priority(handle: i64, priority: f64) {
    layout_intent(handle, 2, priority as f32);
}

/// A colour the way Java takes it: the bits of `0xAARRGGBB`.
fn argb(color: perry_ui::color::Color) -> i32 {
    perry_ui::color::argb(color) as i32
}

/// Convert dp to pixels via PerryBridge.
pub fn dp_to_px(env: &mut jni::Env, dp: f32) -> i32 {
    let bridge_class =
        jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class).unwrap());
    let bridge_cls: &jni::objects::JClass = &bridge_class;
    let result = env
        .call_static_method(
            bridge_cls,
            jni::jni_str!("dpToPx"),
            jni::jni_sig!("(F)I"),
            &[JValue::Float(dp)],
        )
        .expect("Failed to convert dp to px");
    result.i().expect("dpToPx did not return int")
}
