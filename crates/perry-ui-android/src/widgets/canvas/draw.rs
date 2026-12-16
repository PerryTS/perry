//! Replays a frame into a bitmap through `android.graphics.Canvas`.

use super::{images, text};
use crate::jni_bridge;
use jni::errors::Result;
use jni::objects::JObject;
use jni::JValue;
use perry_ui::canvas::path::{clockwise_end, Point};
use perry_ui::canvas::{Area, Color, DrawCommand, DrawState};

/// Call a method for its effect: `call!(env, object, "name", "(signature)", arguments...)`.
macro_rules! call {
    ($env:expr, $object:expr, $name:literal, $signature:literal $(, $argument:expr)*) => {
        $env.call_method(
            $object,
            jni::jni_str!($name),
            jni::jni_sig!($signature),
            &[$($argument),*],
        )?
    };
}
pub(super) use call;

/// Draws in the program's units, which the canvas scales to the bitmap's pixels.
pub(super) fn draw(
    env: &mut jni::Env,
    bitmap: &JObject,
    commands: &[DrawCommand],
    (width, height): (i32, i32),
    density: f32,
) {
    let Ok(canvas) = new_canvas(env, bitmap, density) else {
        let _ = env.exception_clear();
        return;
    };
    let frame = Frame {
        canvas: &canvas,
        width: width as f64 / density as f64,
        height: height as f64 / density as f64,
        density,
    };
    let mut state = DrawState::default();
    for command in commands {
        if state.apply(command) {
            continue;
        }
        let _ = jni_bridge::push_local_frame(env, 16);
        if frame.command(env, command, &state).is_err() {
            let _ = env.exception_clear();
        }
        unsafe {
            let _ = jni_bridge::pop_local_frame(env, &JObject::null());
        }
    }
}

fn new_canvas<'local>(
    env: &mut jni::Env<'local>,
    bitmap: &JObject,
    density: f32,
) -> Result<JObject<'local>> {
    let canvas = env.new_object(
        jni::jni_str!("android/graphics/Canvas"),
        jni::jni_sig!("(Landroid/graphics/Bitmap;)V"),
        &[JValue::Object(bitmap)],
    )?;
    call!(
        env,
        &canvas,
        "scale",
        "(FF)V",
        JValue::Float(density),
        JValue::Float(density)
    );
    Ok(canvas)
}

struct Frame<'a> {
    canvas: &'a JObject<'a>,
    width: f64,
    height: f64,
    density: f32,
}

impl Frame<'_> {
    fn command(&self, env: &mut jni::Env, command: &DrawCommand, state: &DrawState) -> Result<()> {
        let canvas = self.canvas;
        match command {
            DrawCommand::Stroke { color, line_width } => {
                let Some(line) = state.line() else {
                    return Ok(());
                };
                let pen = new_pen(env, *color, *line_width)?;
                let line = line_path(env, &line)?;
                self.path(env, &line, &pen)?;
            }
            DrawCommand::FillGradient {
                from,
                to,
                horizontal,
            } => {
                let Some(outline) = state.area_above(self.height) else {
                    return Ok(());
                };
                let end = if *horizontal {
                    (self.width, 0.0)
                } else {
                    (0.0, self.height)
                };
                let gradient = linear_gradient(env, end, *from, *to)?;
                // The paint's alpha also applies to a shader, and black has all of it.
                let paint = new_paint(env, [0.0, 0.0, 0.0, 1.0])?;

                call!(
                    env,
                    &paint,
                    "setShader",
                    "(Landroid/graphics/Shader;)Landroid/graphics/Shader;",
                    JValue::Object(&gradient)
                );
                let outline = line_path(env, &outline)?;
                self.path(env, &outline, &paint)?;
            }
            DrawCommand::StrokePath => {
                let pen = new_pen(env, state.stroke, state.line_width)?;
                let path = new_path(env, &state.path)?;
                self.path(env, &path, &pen)?;
            }
            DrawCommand::FillPath => {
                let paint = new_paint(env, state.fill)?;
                let path = new_path(env, &state.path)?;
                self.path(env, &path, &paint)?;
            }
            DrawCommand::FillRect(area) => {
                let paint = new_paint(env, state.fill)?;
                self.rect(env, area, &paint)?;
            }
            DrawCommand::StrokeRect(area) => {
                let paint = new_paint(env, state.stroke)?;
                set_stroke(env, &paint, state.line_width)?;
                self.rect(env, area, &paint)?;
            }
            DrawCommand::ClearRect(area) => self.clear(env, area)?,
            DrawCommand::FillText { text, x, y } => {
                let paint = new_paint(env, state.fill)?;

                call!(env, &paint, "setTextSize", "(F)V", float(state.font.size));
                if let Some(typeface) = text::typeface(env, &state.font) {
                    call!(
                        env,
                        &paint,
                        "setTypeface",
                        "(Landroid/graphics/Typeface;)Landroid/graphics/Typeface;",
                        JValue::Object(&typeface)
                    );
                }
                let text = env.new_string(text)?;
                call!(
                    env,
                    canvas,
                    "drawText",
                    "(Ljava/lang/String;FFLandroid/graphics/Paint;)V",
                    JValue::Object(&text),
                    float(*x),
                    float(*y),
                    JValue::Object(&paint)
                );
            }
            DrawCommand::DrawImage {
                image,
                source,
                target,
            } => {
                let paint = new_paint(env, [0.0, 0.0, 0.0, 1.0])?;
                images::draw(env, canvas, &paint, *image, *source, *target)?;
            }
            // The bitmap starts every frame transparent, and `state` took the rest.
            _ => {}
        }
        Ok(())
    }

    fn path(&self, env: &mut jni::Env, path: &JObject, paint: &JObject) -> Result<()> {
        let canvas = self.canvas;
        call!(
            env,
            canvas,
            "drawPath",
            "(Landroid/graphics/Path;Landroid/graphics/Paint;)V",
            JValue::Object(path),
            JValue::Object(paint)
        );
        Ok(())
    }

    fn rect(&self, env: &mut jni::Env, area: &Area, paint: &JObject) -> Result<()> {
        let canvas = self.canvas;
        let area = rect_f(env, area)?;
        call!(
            env,
            canvas,
            "drawRect",
            "(Landroid/graphics/RectF;Landroid/graphics/Paint;)V",
            JValue::Object(&area),
            JValue::Object(paint)
        );
        Ok(())
    }

    fn clear(&self, env: &mut jni::Env, area: &Area) -> Result<()> {
        // Skia ignores a clip that is not finite in pixels, which would clear everything.
        if !area
            .edges()
            .iter()
            .all(|edge| (*edge as f32 * self.density).is_finite())
        {
            return Ok(());
        }
        let canvas = self.canvas;
        let area = rect_f(env, area)?;
        let clear = constant(
            env,
            jni::jni_str!("android/graphics/PorterDuff$Mode"),
            jni::jni_str!("CLEAR"),
            jni::jni_sig!("Landroid/graphics/PorterDuff$Mode;"),
        )?;
        call!(env, canvas, "save", "()I");
        call!(
            env,
            canvas,
            "clipRect",
            "(Landroid/graphics/RectF;)Z",
            JValue::Object(&area)
        );
        call!(
            env,
            canvas,
            "drawColor",
            "(ILandroid/graphics/PorterDuff$Mode;)V",
            JValue::Int(0),
            JValue::Object(&clear)
        );
        call!(env, canvas, "restore", "()V");
        Ok(())
    }
}

fn float(value: f64) -> JValue<'static> {
    JValue::Float(value as f32)
}

fn argb(color: Color) -> i32 {
    let [r, g, b, a] = color.map(|part| (part * 255.0) as u8);
    i32::from_be_bytes([a, r, g, b])
}

pub(super) fn rect_f<'local>(env: &mut jni::Env<'local>, area: &Area) -> Result<JObject<'local>> {
    env.new_object(
        jni::jni_str!("android/graphics/RectF"),
        jni::jni_sig!("(FFFF)V"),
        &area.edges().map(float),
    )
}

/// A paint that fills, with smooth edges and images.
fn new_paint<'local>(env: &mut jni::Env<'local>, color: Color) -> Result<JObject<'local>> {
    const ANTI_ALIAS_FLAG: i32 = 1;
    const FILTER_BITMAP_FLAG: i32 = 2;
    let paint = env.new_object(
        jni::jni_str!("android/graphics/Paint"),
        jni::jni_sig!("(I)V"),
        &[JValue::Int(ANTI_ALIAS_FLAG | FILTER_BITMAP_FLAG)],
    )?;

    call!(env, &paint, "setColor", "(I)V", JValue::Int(argb(color)));
    Ok(paint)
}

/// A paint for lines, with round caps and joins.
fn new_pen<'local>(
    env: &mut jni::Env<'local>,
    color: Color,
    width: f64,
) -> Result<JObject<'local>> {
    let paint = new_paint(env, color)?;
    set_stroke(env, &paint, width)?;
    let cap = constant(
        env,
        jni::jni_str!("android/graphics/Paint$Cap"),
        jni::jni_str!("ROUND"),
        jni::jni_sig!("Landroid/graphics/Paint$Cap;"),
    )?;
    let join = constant(
        env,
        jni::jni_str!("android/graphics/Paint$Join"),
        jni::jni_str!("ROUND"),
        jni::jni_sig!("Landroid/graphics/Paint$Join;"),
    )?;
    call!(
        env,
        &paint,
        "setStrokeCap",
        "(Landroid/graphics/Paint$Cap;)V",
        JValue::Object(&cap)
    );
    call!(
        env,
        &paint,
        "setStrokeJoin",
        "(Landroid/graphics/Paint$Join;)V",
        JValue::Object(&join)
    );
    Ok(paint)
}

fn set_stroke(env: &mut jni::Env, paint: &JObject, width: f64) -> Result<()> {
    let style = constant(
        env,
        jni::jni_str!("android/graphics/Paint$Style"),
        jni::jni_str!("STROKE"),
        jni::jni_sig!("Landroid/graphics/Paint$Style;"),
    )?;
    call!(
        env,
        paint,
        "setStyle",
        "(Landroid/graphics/Paint$Style;)V",
        JValue::Object(&style)
    );
    call!(env, paint, "setStrokeWidth", "(F)V", float(width));
    Ok(())
}

fn linear_gradient<'local>(
    env: &mut jni::Env<'local>,
    (x, y): Point,
    from: Color,
    to: Color,
) -> Result<JObject<'local>> {
    let clamp = constant(
        env,
        jni::jni_str!("android/graphics/Shader$TileMode"),
        jni::jni_str!("CLAMP"),
        jni::jni_sig!("Landroid/graphics/Shader$TileMode;"),
    )?;
    env.new_object(
        jni::jni_str!("android/graphics/LinearGradient"),
        jni::jni_sig!("(FFFFIILandroid/graphics/Shader$TileMode;)V"),
        &[
            float(0.0),
            float(0.0),
            float(x),
            float(y),
            JValue::Int(argb(from)),
            JValue::Int(argb(to)),
            JValue::Object(&clamp),
        ],
    )
}

fn empty_path<'local>(env: &mut jni::Env<'local>) -> Result<JObject<'local>> {
    env.new_object(
        jni::jni_str!("android/graphics/Path"),
        jni::jni_sig!("()V"),
        &[],
    )
}

/// One line through `points`.
fn line_path<'local>(env: &mut jni::Env<'local>, points: &[Point]) -> Result<JObject<'local>> {
    let line = empty_path(env)?;
    let path = &line;
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            call!(env, path, "moveTo", "(FF)V", float(x), float(y));
        } else {
            call!(env, path, "lineTo", "(FF)V", float(x), float(y));
        }
    }
    Ok(line)
}

/// The path of a program. A LineTo with no current point starts a subpath, as on HTML canvas.
fn new_path<'local>(
    env: &mut jni::Env<'local>,
    commands: &[&DrawCommand],
) -> Result<JObject<'local>> {
    let built = empty_path(env)?;
    let path = &built;
    let mut has_point = false;
    for command in commands {
        match **command {
            DrawCommand::LineTo(x, y) if has_point => {
                call!(env, path, "lineTo", "(FF)V", float(x), float(y));
            }
            DrawCommand::MoveTo(x, y) | DrawCommand::LineTo(x, y) => {
                call!(env, path, "moveTo", "(FF)V", float(x), float(y));
            }
            DrawCommand::Arc {
                x,
                y,
                r,
                start,
                end,
            } => {
                let sweep = clockwise_end(start, end) - start;
                let circle = Area {
                    x: x - r,
                    y: y - r,
                    w: 2.0 * r,
                    h: 2.0 * r,
                };
                let circle = rect_f(env, &circle)?;
                // arcTo wraps a full turn to nothing, so an arc is two halves. Whole turns come
                // off the start in f64, which an f32 of a huge angle would lose.
                let start = start.rem_euclid(std::f64::consts::TAU);
                let half = float((sweep / 2.0).to_degrees());
                for from in [start, start + sweep / 2.0] {
                    call!(
                        env,
                        path,
                        "arcTo",
                        "(Landroid/graphics/RectF;FFZ)V",
                        JValue::Object(&circle),
                        float(from.to_degrees()),
                        half,
                        JValue::Bool(false)
                    );
                }
            }
            DrawCommand::ClosePath if has_point => {
                call!(env, path, "close", "()V");
            }
            _ => continue,
        }
        has_point = true;
    }
    Ok(built)
}

/// A constant of an enum class.
fn constant<'local>(
    env: &mut jni::Env<'local>,
    class: &'static jni::strings::JNIStr,
    name: &'static jni::strings::JNIStr,
    signature: jni::signature::FieldSignature<'static>,
) -> Result<JObject<'local>> {
    env.get_static_field(class, name, signature)?.l()
}
