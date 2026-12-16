//! `BottomNavigation` on Android: a row of plain views, each tab an icon over its label and its
//! badge. The icon is the name of a drawable of the app, and stays empty without one.

use super::{argb, dp_to_px, get_activity, get_widget, register_widget};
use crate::jni_bridge::{self, call};
use jni::errors::Result;
use jni::objects::JObject;
use jni::{Env, JValue};
use perry_ffi::copy_string_from_raw as str_from_header;
use perry_ui::bottom_nav::{Bars, Tab};
use perry_ui::color::Color;

const MATCH_PARENT: i32 = -1;
const WRAP_CONTENT: i32 = -2;
const CENTER: i32 = 17;
const SP: i32 = 2;

const SELECTED: i32 = 0xFF25_63EB_u32 as i32;
const UNSELECTED: i32 = 0xFF6B_7280_u32 as i32;

/// Handles, because the views go away with the window that shows them.
#[derive(Clone, Copy)]
struct Item {
    icon: i64,
    label: i64,
    badge: i64,
}

thread_local! {
    static BARS: Bars<Item> = const { Bars::new() };
}

perry_ui::bottom_nav!(BARS);

pub fn create(on_select: f64) -> i64 {
    let Some(handle) = jni_bridge::in_frame(16, |env| {
        let divider = new_view(env, "android/view/View")?;
        call!(
            env,
            &divider,
            "setBackgroundColor",
            "(I)V",
            JValue::Int(0xFFE0_E0E0_u32 as i32)
        );
        let line = dp_to_px(env, 1.0);
        set_size(env, &divider, MATCH_PARENT, line, 0.0)?;

        let row = new_view(env, "android/widget/LinearLayout")?;
        call!(env, &row, "setBackgroundColor", "(I)V", JValue::Int(-1));

        let bar = new_column(env)?;
        set_size(env, &bar, MATCH_PARENT, WRAP_CONTENT, 0.0)?;
        add_view(env, &bar, &divider)?;
        add_view(env, &bar, &row)?;
        register(env, &bar)
    }) else {
        return 0;
    };
    BARS.with(|bars| bars.insert(handle, on_select));
    handle
}

pub fn add_item(handle: i64, icon: *const u8, label: *const u8) {
    let (icon, label) = unsafe { (str_from_header(icon), str_from_header(label)) };
    let Some(bar) = get_widget(handle) else {
        return;
    };
    BARS.with(|bars| {
        bars.add(handle, |index| {
            jni_bridge::in_frame(32, |env| {
                let row = call!(
                    env,
                    bar.as_obj(),
                    "getChildAt",
                    "(I)Landroid/view/View;",
                    JValue::Int(1)
                )
                .l()?;
                let (tab, item) = Item::new(env, &icon, &label)?;
                let bridge = jni_bridge::with_cache(|c| env.new_local_ref(&c.perry_bridge_class))?;
                env.call_static_method(
                    &bridge,
                    jni::jni_str!("setOnClickCallbackWithArg"),
                    jni::jni_sig!("(Landroid/view/View;JD)V"),
                    // The keys of `callback` are positive, so this one comes to `tapped`.
                    &[
                        JValue::Object(&tab),
                        JValue::Long(-handle),
                        JValue::Double(index as f64),
                    ],
                )?;
                add_view(env, &row, &tab)?;
                Ok(item)
            })
        })
    });
}

/// A click whose key is no callback: it is a bar, and `index` one of its tabs.
pub(crate) fn tapped(key: i64, index: f64) {
    BARS.with(|bars| bars.tapped(-key, index as i64));
}

impl Item {
    /// Also the view that holds the others.
    fn new<'local>(
        env: &mut Env<'local>,
        icon: &str,
        label: &str,
    ) -> Result<(JObject<'local>, Self)> {
        let tab = new_column(env)?;
        call!(env, &tab, "setGravity", "(I)V", JValue::Int(CENTER));
        let padding = JValue::Int(dp_to_px(env, 8.0));
        call!(
            env,
            &tab,
            "setPadding",
            "(IIII)V",
            padding,
            padding,
            padding,
            padding
        );
        // All the tabs are equally wide.
        set_size(env, &tab, 0, WRAP_CONTENT, 1.0)?;

        let image = new_view(env, "android/widget/ImageView")?;
        let side = dp_to_px(env, 24.0);
        set_size(env, &image, side, side, 0.0)?;
        let drawable = drawable(env, icon)?;
        if drawable != 0 {
            call!(
                env,
                &image,
                "setImageResource",
                "(I)V",
                JValue::Int(drawable)
            );
        }
        add_view(env, &tab, &image)?;

        let text = new_text(env, 11.0)?;
        set_text(env, &text, label)?;
        add_view(env, &tab, &text)?;

        let badge = new_text(env, 9.0)?;
        call!(env, &badge, "setTextColor", "(I)V", JValue::Int(-1));
        call!(
            env,
            &badge,
            "setBackgroundColor",
            "(I)V",
            JValue::Int(0xFFD8_3333_u32 as i32)
        );
        let side = JValue::Int(dp_to_px(env, 4.0));
        call!(
            env,
            &badge,
            "setPadding",
            "(IIII)V",
            side,
            JValue::Int(0),
            side,
            JValue::Int(0)
        );
        show(env, &badge, false)?;
        add_view(env, &tab, &badge)?;

        let item = Self {
            icon: register(env, &image)?,
            label: register(env, &text)?,
            badge: register(env, &badge)?,
        };
        Ok((tab, item))
    }
}

impl Tab for Item {
    fn style(&self, selected: bool, tint: Option<Color>) {
        let color = match tint {
            Some(tint) => argb(tint),
            None if selected => SELECTED,
            None => UNSELECTED,
        };
        let (Some(icon), Some(label)) = (get_widget(self.icon), get_widget(self.label)) else {
            return;
        };
        jni_bridge::in_frame(4, |env| {
            call!(
                env,
                icon.as_obj(),
                "setColorFilter",
                "(I)V",
                JValue::Int(color)
            );
            call!(
                env,
                label.as_obj(),
                "setTextColor",
                "(I)V",
                JValue::Int(color)
            );
            Ok(())
        });
    }

    fn set_badge(&self, text: &str) {
        if let Some(badge) = get_widget(self.badge) {
            jni_bridge::in_frame(4, |env| {
                set_text(env, badge.as_obj(), text)?;
                show(env, badge.as_obj(), !text.is_empty())
            });
        }
    }
}

fn new_view<'local>(env: &mut Env<'local>, class: &str) -> Result<JObject<'local>> {
    let activity = get_activity(env);
    env.new_object(
        jni::strings::JNIString::from(class),
        jni::jni_sig!("(Landroid/content/Context;)V"),
        &[JValue::Object(&activity)],
    )
}

fn new_column<'local>(env: &mut Env<'local>) -> Result<JObject<'local>> {
    const VERTICAL: i32 = 1;
    let column = new_view(env, "android/widget/LinearLayout")?;
    call!(
        env,
        &column,
        "setOrientation",
        "(I)V",
        JValue::Int(VERTICAL)
    );
    Ok(column)
}

/// A centered text of `size` sp.
fn new_text<'local>(env: &mut Env<'local>, size: f32) -> Result<JObject<'local>> {
    let text = new_view(env, "android/widget/TextView")?;
    call!(
        env,
        &text,
        "setTextSize",
        "(IF)V",
        JValue::Int(SP),
        JValue::Float(size)
    );
    call!(env, &text, "setGravity", "(I)V", JValue::Int(CENTER));
    Ok(text)
}

fn set_text(env: &mut Env, view: &JObject, text: &str) -> Result<()> {
    let text = env.new_string(text)?;
    call!(
        env,
        view,
        "setText",
        "(Ljava/lang/CharSequence;)V",
        JValue::Object(&text)
    );
    Ok(())
}

fn show(env: &mut Env, view: &JObject, visible: bool) -> Result<()> {
    const GONE: i32 = 8;
    call!(
        env,
        view,
        "setVisibility",
        "(I)V",
        JValue::Int(if visible { 0 } else { GONE })
    );
    Ok(())
}

/// How a `LinearLayout` places the view.
fn set_size(env: &mut Env, view: &JObject, width: i32, height: i32, weight: f32) -> Result<()> {
    let params = env.new_object(
        jni::jni_str!("android/widget/LinearLayout$LayoutParams"),
        jni::jni_sig!("(IIF)V"),
        &[
            JValue::Int(width),
            JValue::Int(height),
            JValue::Float(weight),
        ],
    )?;
    call!(
        env,
        view,
        "setLayoutParams",
        "(Landroid/view/ViewGroup$LayoutParams;)V",
        JValue::Object(&params)
    );
    Ok(())
}

fn add_view(env: &mut Env, parent: &JObject, child: &JObject) -> Result<()> {
    call!(
        env,
        parent,
        "addView",
        "(Landroid/view/View;)V",
        JValue::Object(child)
    );
    Ok(())
}

fn register(env: &mut Env, view: &JObject) -> Result<i64> {
    Ok(register_widget(jni_bridge::new_global_ref(env, view)?))
}

/// The resource of that name, or 0.
fn drawable(env: &mut Env, name: &str) -> Result<i32> {
    if name.is_empty() {
        return Ok(0);
    }
    let activity = get_activity(env);
    let resources = call!(
        env,
        &activity,
        "getResources",
        "()Landroid/content/res/Resources;"
    )
    .l()?;
    let package = call!(env, &activity, "getPackageName", "()Ljava/lang/String;").l()?;
    let name = env.new_string(name)?;
    let kind = env.new_string("drawable")?;
    call!(
        env,
        &resources,
        "getIdentifier",
        "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
        JValue::Object(&name),
        JValue::Object(&kind),
        JValue::Object(&package)
    )
    .i()
}
