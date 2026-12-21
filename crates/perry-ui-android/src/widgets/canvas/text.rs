//! The typeface a canvas font names.

use jni::objects::JObject;
use jni::JValue;
use perry_ui::canvas::font::CanvasFont;

fn create_typeface<'local>(
    env: &mut jni::Env<'local>,
    family: &JObject,
    style: i32,
) -> Option<JObject<'local>> {
    env.call_static_method(
        jni::jni_str!("android/graphics/Typeface"),
        jni::jni_str!("create"),
        jni::jni_sig!("(Ljava/lang/String;I)Landroid/graphics/Typeface;"),
        &[JValue::Object(family), JValue::Int(style)],
    )
    .ok()?
    .l()
    .ok()
}

/// The first family Android has, generics included, else the default typeface.
pub(super) fn typeface<'local>(
    env: &mut jni::Env<'local>,
    font: &CanvasFont,
) -> Option<JObject<'local>> {
    // Typeface.NORMAL = 0, BOLD = 1, ITALIC = 2, BOLD_ITALIC = 3.
    let style = font.bold as i32 | (font.italic as i32) << 1;
    // An unknown family resolves to the same cached object as the default typeface.
    let fallback = create_typeface(env, &JObject::null(), style)?;
    for family in &font.families {
        let lower = family.to_ascii_lowercase();
        let (name, generic) = match lower.as_str() {
            "sans-serif" | "system-ui" => ("sans-serif", true),
            "serif" | "monospace" => (lower.as_str(), true),
            _ => (family.as_str(), false),
        };
        let jname = env.new_string(name).ok()?;
        let typeface = create_typeface(env, &jname, style)?;
        if generic || !env.is_same_object(&typeface, &fallback).unwrap_or(true) {
            return Some(typeface);
        }
    }
    Some(fallback)
}
