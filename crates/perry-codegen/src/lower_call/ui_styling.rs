//! Inline `style: { ... }` destructure for perry/ui widget constructors.
//!
//! Extracted from `lower_call.rs` (Tier 2.2 of the compiler-improvement
//! plan, v0.5.333). The entry point `apply_inline_style` is called by
//! `lower_perry_ui_table_call` after a widget handle is created — it
//! destructures a trailing object-literal arg and emits the matching
//! `widgetSetXxx` setter calls.
//!
//! Issue #185 lineage: every helper here is the result of one Phase C
//! step (color destructure, padding shapes, shadow object, gradient,
//! runtime-fallback color parsing). They cluster together because they
//! all consume `extract_options_fields`-shaped objects.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::{lower_expr, unbox_to_i64, FnCtx};
use crate::types::{DOUBLE, I1, I32, I64, VOID};

// `extract_options_fields` and `get_raw_string_ptr` stay in
// `lower_call.rs` (the parent module) — they're used by other parts
// of native-method dispatch too.
use super::{
    branch_values, config_defined, config_or, config_reads_of, config_typeof_is,
    extract_literal_options, get_raw_string_ptr, if_config_defined, with_config_reads,
};

/// The style keys a perry/ui widget reads, in the order a style that is no
/// literal is read at run time.
const STYLE_KEYS: &[&str] = &[
    "borderRadius",
    "opacity",
    "borderWidth",
    "tooltip",
    "hidden",
    "enabled",
    "backgroundColor",
    "color",
    "borderColor",
    "padding",
    "shadow",
    "textDecoration",
    "gradient",
];

pub(super) fn apply_inline_style(
    ctx: &mut FnCtx<'_>,
    handle: &str,
    style_arg: &Expr,
) -> Result<()> {
    if let Some(props) = extract_literal_options(ctx, style_arg) {
        for (key, val) in &props {
            apply_style_key(ctx, handle, key, val)?;
        }
        return Ok(());
    }
    // A style that is no literal is read at run time, key by key ([[Get]]);
    // an absent or `undefined` key sets nothing, and `undefined` as the whole
    // style gives the bare widget.
    with_config_reads(ctx, style_arg, STYLE_KEYS, |ctx, vals| {
        for (key, val) in STYLE_KEYS.iter().zip(vals) {
            if_config_defined(ctx, val, |ctx| apply_style_key(ctx, handle, key, val))?;
        }
        Ok(())
    })
}

/// One key of a style: its setter on `handle`.
fn apply_style_key(ctx: &mut FnCtx<'_>, handle: &str, key: &str, val: &Expr) -> Result<()> {
    {
        match key {
            "borderRadius" => {
                let v = lower_expr(ctx, val)?;
                ctx.pending_declares.push((
                    "perry_ui_widget_set_corner_radius".to_string(),
                    VOID,
                    vec![I64, DOUBLE],
                ));
                ctx.block().call_void(
                    "perry_ui_widget_set_corner_radius",
                    &[(I64, handle), (DOUBLE, &v)],
                );
            }
            "opacity" => {
                let v = lower_expr(ctx, val)?;
                ctx.pending_declares.push((
                    "perry_ui_widget_set_opacity".to_string(),
                    VOID,
                    vec![I64, DOUBLE],
                ));
                ctx.block().call_void(
                    "perry_ui_widget_set_opacity",
                    &[(I64, handle), (DOUBLE, &v)],
                );
            }
            "borderWidth" => {
                let v = lower_expr(ctx, val)?;
                ctx.pending_declares.push((
                    "perry_ui_widget_set_border_width".to_string(),
                    VOID,
                    vec![I64, DOUBLE],
                ));
                ctx.block().call_void(
                    "perry_ui_widget_set_border_width",
                    &[(I64, handle), (DOUBLE, &v)],
                );
            }
            "tooltip" => {
                let s = get_raw_string_ptr(ctx, val)?;
                ctx.pending_declares.push((
                    "perry_ui_widget_set_tooltip".to_string(),
                    VOID,
                    vec![I64, I64],
                ));
                ctx.block()
                    .call_void("perry_ui_widget_set_tooltip", &[(I64, handle), (I64, &s)]);
            }
            "hidden" => {
                let v = lower_expr(ctx, val)?;
                let blk = ctx.block();
                let bits = unbox_to_i64(blk, &v);
                ctx.pending_declares.push((
                    "perry_ui_set_widget_hidden".to_string(),
                    VOID,
                    vec![I64, I64],
                ));
                ctx.block()
                    .call_void("perry_ui_set_widget_hidden", &[(I64, handle), (I64, &bits)]);
            }
            "enabled" => {
                let v = lower_expr(ctx, val)?;
                let blk = ctx.block();
                let bits = unbox_to_i64(blk, &v);
                ctx.pending_declares.push((
                    "perry_ui_widget_set_enabled".to_string(),
                    VOID,
                    vec![I64, I64],
                ));
                ctx.block().call_void(
                    "perry_ui_widget_set_enabled",
                    &[(I64, handle), (I64, &bits)],
                );
            }
            // Issue #185 Phase C step 3: multi-arg destructure for
            // color, padding-object, and shadow. PerryColor object
            // literals get destructured to (r, g, b, a) at HIR time;
            // anything else (string colors, runtime expressions) falls
            // through to the catch-all and is silently skipped — step 4
            // will add runtime parseColor + dynamic-value paths.
            "backgroundColor" => {
                let (r, g, b, a) = lower_color_with_runtime_fallback(ctx, val)?;
                ctx.pending_declares.push((
                    "perry_ui_widget_set_background_color".to_string(),
                    VOID,
                    vec![I64, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
                ));
                ctx.block().call_void(
                    "perry_ui_widget_set_background_color",
                    &[
                        (I64, handle),
                        (DOUBLE, &r),
                        (DOUBLE, &g),
                        (DOUBLE, &b),
                        (DOUBLE, &a),
                    ],
                );
            }
            "color" => {
                // For most widgets `text_set_color` is the right setter;
                // Button has its own button_set_text_color. Default to
                // the generic textSet path — works on Text and is a no-op
                // on widgets that ignore it.
                let (r, g, b, a) = lower_color_with_runtime_fallback(ctx, val)?;
                ctx.pending_declares.push((
                    "perry_ui_text_set_color".to_string(),
                    VOID,
                    vec![I64, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
                ));
                ctx.block().call_void(
                    "perry_ui_text_set_color",
                    &[
                        (I64, handle),
                        (DOUBLE, &r),
                        (DOUBLE, &g),
                        (DOUBLE, &b),
                        (DOUBLE, &a),
                    ],
                );
            }
            "borderColor" => {
                let (r, g, b, a) = lower_color_with_runtime_fallback(ctx, val)?;
                ctx.pending_declares.push((
                    "perry_ui_widget_set_border_color".to_string(),
                    VOID,
                    vec![I64, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
                ));
                ctx.block().call_void(
                    "perry_ui_widget_set_border_color",
                    &[
                        (I64, handle),
                        (DOUBLE, &r),
                        (DOUBLE, &g),
                        (DOUBLE, &b),
                        (DOUBLE, &a),
                    ],
                );
            }
            "padding" => {
                let (top, right, bottom, left) = match val {
                    // Single number → all 4 sides. Match both `Number`
                    // (f64 literal) and `Integer` (i64 literal — Perry
                    // distinguishes them).
                    Expr::Number(_) | Expr::Integer(_) => {
                        let v = lower_expr(ctx, val)?;
                        (v.clone(), v.clone(), v.clone(), v)
                    }
                    // Per-side object literal.
                    other => match extract_padding_sides(ctx, other)? {
                        Some(sides) => sides,
                        // Any other value at run time: a number pads every
                        // side, else each side is read from it.
                        None => runtime_padding_sides(ctx, other)?,
                    },
                };
                ctx.pending_declares.push((
                    "perry_ui_widget_set_edge_insets".to_string(),
                    VOID,
                    vec![I64, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
                ));
                ctx.block().call_void(
                    "perry_ui_widget_set_edge_insets",
                    &[
                        (I64, handle),
                        (DOUBLE, &top),
                        // The cross-platform FFI ABI follows the public
                        // setPadding order: top, left, bottom, right.
                        (DOUBLE, &left),
                        (DOUBLE, &bottom),
                        (DOUBLE, &right),
                    ],
                );
            }
            "shadow" => {
                let (cr, cg, cb, ca, blur, dx, dy) = shadow_obj(ctx, val)?;
                ctx.pending_declares.push((
                    "perry_ui_widget_set_shadow".to_string(),
                    VOID,
                    vec![I64, DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
                ));
                ctx.block().call_void(
                    "perry_ui_widget_set_shadow",
                    &[
                        (I64, handle),
                        (DOUBLE, &cr),
                        (DOUBLE, &cg),
                        (DOUBLE, &cb),
                        (DOUBLE, &ca),
                        (DOUBLE, &blur),
                        (DOUBLE, &dx),
                        (DOUBLE, &dy),
                    ],
                );
            }
            "textDecoration" => {
                // 0=none, 1=underline, 2=strikethrough — TS surface uses
                // string literals, map them at HIR time.
                let n_str = match val {
                    Expr::String(s) if s == "underline" => "1".to_string(),
                    Expr::String(s) if s == "strikethrough" => "2".to_string(),
                    Expr::String(_) => "0".to_string(),
                    // A value known at run time only is compared then.
                    _ => {
                        let is = |ctx: &mut FnCtx<'_>, s: &str| -> Result<String> {
                            let test = Expr::Compare {
                                op: perry_hir::CompareOp::Eq,
                                left: Box::new(val.clone()),
                                right: Box::new(Expr::String(s.to_string())),
                                byte_offset: 0,
                            };
                            Ok(crate::lower_conditional::lower_expr_with_truthy(ctx, &test)?.1)
                        };
                        let under = is(ctx, "underline")?;
                        let strike = is(ctx, "strikethrough")?;
                        let blk = ctx.block();
                        let rest = blk.select(I1, &strike, I64, "2", "0");
                        blk.select(I1, &under, I64, "1", &rest)
                    }
                };
                ctx.pending_declares.push((
                    "perry_ui_text_set_decoration".to_string(),
                    VOID,
                    vec![I64, I64],
                ));
                ctx.block().call_void(
                    "perry_ui_text_set_decoration",
                    &[(I64, handle), (I64, &n_str)],
                );
            }
            "gradient" => {
                // `{ angle, stops: [c1, c2] }` follows CSS `linear-gradient(<angle>deg, ..)`.
                // The runtime FFI is 2-color only; if more stops are passed, we use the
                // first two. A page draws the exact angle. Every other backend has the
                // two axes of `widgetSetBackgroundGradient`, so the angle, which may be
                // a runtime value, is reduced by `perry_ui_gradient_axis` to a direction
                // and, for a gradient that runs bottom to top or right to left, a swap
                // of the stops.
                {
                    let (angle, c1, c2) = gradient_obj(ctx, val)?;
                    let page = ctx.target_triple.starts_with("wasm32");
                    let (symbol, c1, c2, last) = if page {
                        (
                            "perry_ui_widget_set_background_gradient_angle",
                            c1,
                            c2,
                            angle,
                        )
                    } else {
                        ctx.pending_declares.push((
                            "perry_ui_gradient_axis".to_string(),
                            DOUBLE,
                            vec![DOUBLE],
                        ));
                        let blk = ctx.block();
                        let code = blk.call(DOUBLE, "perry_ui_gradient_axis", &[(DOUBLE, &angle)]);
                        let direction = blk.frem(&code, "2.0");
                        let swap = blk.fcmp("oge", &code, "2.0");
                        let mut pick = |first: &str, second: &str| {
                            blk.select(I1, &swap, DOUBLE, second, first)
                        };
                        let (r1, r2) = (pick(&c1.0, &c2.0), pick(&c2.0, &c1.0));
                        let (g1, g2) = (pick(&c1.1, &c2.1), pick(&c2.1, &c1.1));
                        let (b1, b2) = (pick(&c1.2, &c2.2), pick(&c2.2, &c1.2));
                        let (a1, a2) = (pick(&c1.3, &c2.3), pick(&c2.3, &c1.3));
                        (
                            "perry_ui_widget_set_background_gradient",
                            (r1, g1, b1, a1),
                            (r2, g2, b2, a2),
                            direction,
                        )
                    };
                    let (r1, g1, b1, a1) = c1;
                    let (r2, g2, b2, a2) = c2;
                    ctx.pending_declares.push((
                        symbol.to_string(),
                        VOID,
                        vec![
                            I64, DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE,
                            DOUBLE,
                        ],
                    ));
                    ctx.block().call_void(
                        symbol,
                        &[
                            (I64, handle),
                            (DOUBLE, &r1),
                            (DOUBLE, &g1),
                            (DOUBLE, &b1),
                            (DOUBLE, &a1),
                            (DOUBLE, &r2),
                            (DOUBLE, &g2),
                            (DOUBLE, &b2),
                            (DOUBLE, &a2),
                            (DOUBLE, &last),
                        ],
                    );
                }
            }
            _ => {
                // Unknown / not-yet-supported key (runtime expressions
                // for color, or other dynamic shapes). Lower for side
                // effects but skip setter emission.
                let _ = lower_expr(ctx, val)?;
            }
        }
    }
    Ok(())
}

/// The four sides of a padding value known at run time only: a number pads
/// every side; any other value is read `top`, `right`, `bottom`, `left`
/// ([[Get]]), an absent side being 0.
fn runtime_padding_sides(
    ctx: &mut FnCtx<'_>,
    val: &Expr,
) -> Result<(String, String, String, String)> {
    let v = lower_expr(ctx, val)?;
    crate::rooting::with_scoped_values(ctx, &[(v.as_str(), None)], |ctx, obj| {
        let obj = obj[0].clone();
        let number = config_typeof_is(ctx, &obj, "number")?;
        let sides = branch_values(
            ctx,
            &number,
            &[DOUBLE; 4],
            |ctx| {
                let n = lower_expr(ctx, &obj)?;
                Ok(vec![n.clone(), n.clone(), n.clone(), n])
            },
            |ctx| {
                config_reads_of(ctx, &obj, &["top", "right", "bottom", "left"], |ctx, s| {
                    s.iter().map(|side| config_or(ctx, side, "0.0")).collect()
                })
            },
        )?;
        Ok((
            sides[0].clone(),
            sides[1].clone(),
            sides[2].clone(),
            sides[3].clone(),
        ))
    })
}

/// A color value known at run time only: an object is read `r`, `g`, `b`,
/// `a` ([[Get]]; absent channels 0, 0, 0, 1), `undefined` is `default`, any
/// other value is parsed as a CSS color string.
fn runtime_color(
    ctx: &mut FnCtx<'_>,
    val: &Expr,
    default: (&str, &str, &str, &str),
) -> Result<(String, String, String, String)> {
    let v = lower_expr(ctx, val)?;
    crate::rooting::with_scoped_values(ctx, &[(v.as_str(), None)], |ctx, c| {
        let c = c[0].clone();
        let object = config_typeof_is(ctx, &c, "object")?;
        let rgba = branch_values(
            ctx,
            &object,
            &[DOUBLE; 4],
            |ctx| {
                config_reads_of(ctx, &c, &["r", "g", "b", "a"], |ctx, ch| {
                    let mut out = Vec::with_capacity(4);
                    for (i, d) in ["0.0", "0.0", "0.0", "1.0"].iter().enumerate() {
                        out.push(config_or(ctx, &ch[i], d)?);
                    }
                    Ok(out)
                })
            },
            |ctx| {
                let defined = config_defined(ctx, &c)?;
                branch_values(
                    ctx,
                    &defined,
                    &[DOUBLE; 4],
                    |ctx| {
                        let (r, g, b, a) = parse_color_channels(ctx, &c)?;
                        Ok(vec![r, g, b, a])
                    },
                    |_| {
                        Ok(vec![
                            default.0.to_string(),
                            default.1.to_string(),
                            default.2.to_string(),
                            default.3.to_string(),
                        ])
                    },
                )
            },
        )?;
        Ok((
            rgba[0].clone(),
            rgba[1].clone(),
            rgba[2].clone(),
            rgba[3].clone(),
        ))
    })
}

/// Extract a `PerryColor` object literal `{r, g, b, a?}` into 4 lowered
/// expression strings. Returns `None` if `val` isn't an object literal
/// (e.g., a string color or runtime expression — those go through the
/// step-4 runtime parseColor path).
fn extract_perry_color(
    ctx: &mut FnCtx<'_>,
    val: &Expr,
) -> Result<Option<(String, String, String, String)>> {
    // Issue #185 Phase C step 6: string-literal color parsing at HIR
    // time. Hex (#RGB / #RGBA / #RRGGBB / #RRGGBBAA) and a few common
    // named colors lower directly to 4 baked-in float literals — no
    // runtime cost. Runtime expressions still fall through to step-7
    // territory.
    if let Expr::String(s) = val {
        if let Some(rgba) = parse_color_string(s) {
            return Ok(Some(rgba));
        }
        return Ok(None);
    }

    let Some(props) = extract_literal_options(ctx, val) else {
        return Ok(None);
    };
    let mut r = "0.0".to_string();
    let mut g = "0.0".to_string();
    let mut b = "0.0".to_string();
    let mut a = "1.0".to_string();
    for (key, v) in &props {
        let lowered = lower_expr(ctx, v)?;
        match key.as_str() {
            "r" => r = lowered,
            "g" => g = lowered,
            "b" => b = lowered,
            "a" => a = lowered,
            _ => {}
        }
    }
    Ok(Some((r, g, b, a)))
}

/// Parse a CSS color string at compile time (issue #185 Phase C step 6).
/// Supports `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA` hex forms + a small
/// set of named colors. Returns 4 channel values as f64-formatted
/// strings ready for direct emission in LLVM IR.
fn parse_color_string(s: &str) -> Option<(String, String, String, String)> {
    let lower = s.trim().to_ascii_lowercase();
    let named = match lower.as_str() {
        "white" => Some((1.0, 1.0, 1.0, 1.0)),
        "black" => Some((0.0, 0.0, 0.0, 1.0)),
        "red" => Some((1.0, 0.0, 0.0, 1.0)),
        "green" => Some((0.0, 0.502, 0.0, 1.0)),
        "blue" => Some((0.0, 0.0, 1.0, 1.0)),
        "yellow" => Some((1.0, 1.0, 0.0, 1.0)),
        "cyan" => Some((0.0, 1.0, 1.0, 1.0)),
        "magenta" => Some((1.0, 0.0, 1.0, 1.0)),
        "gray" | "grey" => Some((0.502, 0.502, 0.502, 1.0)),
        "transparent" => Some((0.0, 0.0, 0.0, 0.0)),
        _ => None,
    };
    if let Some((r, g, b, a)) = named {
        return Some((fmt_float(r), fmt_float(g), fmt_float(b), fmt_float(a)));
    }
    if let Some(hex) = lower.strip_prefix('#') {
        let parse_pair = |s: &str| u8::from_str_radix(s, 16).ok().map(|b| b as f64 / 255.0);
        let parse_nibble = |c: char| c.to_digit(16).map(|n| (n as f64) * 17.0 / 255.0);
        match hex.len() {
            3 => {
                let chs: Vec<char> = hex.chars().collect();
                let r = parse_nibble(chs[0])?;
                let g = parse_nibble(chs[1])?;
                let b = parse_nibble(chs[2])?;
                return Some((fmt_float(r), fmt_float(g), fmt_float(b), "1.0".to_string()));
            }
            4 => {
                // #RGBA shorthand — each nibble doubled, 4 channels.
                let chs: Vec<char> = hex.chars().collect();
                let r = parse_nibble(chs[0])?;
                let g = parse_nibble(chs[1])?;
                let b = parse_nibble(chs[2])?;
                let a = parse_nibble(chs[3])?;
                return Some((fmt_float(r), fmt_float(g), fmt_float(b), fmt_float(a)));
            }
            6 => {
                let r = parse_pair(&hex[0..2])?;
                let g = parse_pair(&hex[2..4])?;
                let b = parse_pair(&hex[4..6])?;
                return Some((fmt_float(r), fmt_float(g), fmt_float(b), "1.0".to_string()));
            }
            8 => {
                let r = parse_pair(&hex[0..2])?;
                let g = parse_pair(&hex[2..4])?;
                let b = parse_pair(&hex[4..6])?;
                let a = parse_pair(&hex[6..8])?;
                return Some((fmt_float(r), fmt_float(g), fmt_float(b), fmt_float(a)));
            }
            _ => {}
        }
    }
    None
}

/// Format an f64 as an LLVM-IR-compatible literal (always at least one
/// digit after the decimal point).
fn fmt_float(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{:.1}", x)
    } else {
        format!("{}", x)
    }
}

/// Lower a color expression to 4 channel values, with a runtime
/// fallback for non-literal inputs (issue #185 Phase C step 7).
///
/// Tries `extract_perry_color` first — that handles compile-time hex
/// strings, named colors, and `{r, g, b, a}` object literals. If that
/// returns `None`, the value is a runtime expression (e.g.,
/// `backgroundColor: someStringVar`); we lower the value once, then
/// emit 4 `js_color_parse_channel` calls (one per channel) against
/// it. The runtime parses the string per call (slight redundancy)
/// but keeps the LLVM IR trivial — single function call per channel,
/// no stack-alloca-of-array machinery needed.
fn lower_color_with_runtime_fallback(
    ctx: &mut FnCtx<'_>,
    val: &Expr,
) -> Result<(String, String, String, String)> {
    color_or(ctx, val, ("0.0", "0.0", "0.0", "1.0"))
}

/// A color: a literal by [`extract_perry_color`], a string literal it does
/// not parse by the run-time parse, any other value by [`runtime_color`]
/// (`default` when `undefined`).
fn color_or(
    ctx: &mut FnCtx<'_>,
    val: &Expr,
    default: (&str, &str, &str, &str),
) -> Result<(String, String, String, String)> {
    if let Some(rgba) = extract_perry_color(ctx, val)? {
        return Ok(rgba);
    }
    if let Expr::String(_) = val {
        return parse_color_channels(ctx, val);
    }
    runtime_color(ctx, val, default)
}

/// A CSS color string parsed at run time: `val` lowered once, then one
/// `js_color_parse_channel` call per channel.
fn parse_color_channels(
    ctx: &mut FnCtx<'_>,
    val: &Expr,
) -> Result<(String, String, String, String)> {
    let value = lower_expr(ctx, val)?;
    ctx.pending_declares.push((
        "js_color_parse_channel".to_string(),
        DOUBLE,
        vec![DOUBLE, I32],
    ));
    let mut ch = Vec::with_capacity(4);
    for i in ["0", "1", "2", "3"] {
        ch.push(ctx.block().call(
            DOUBLE,
            "js_color_parse_channel",
            &[(DOUBLE, &value), (I32, i)],
        ));
    }
    Ok((ch[0].clone(), ch[1].clone(), ch[2].clone(), ch[3].clone()))
}

/// Extract a per-side padding object `{top?, right?, bottom?, left?}`
/// into the 4 sides (defaulting missing sides to 0). Returns `None` if
/// not an object literal.
fn extract_padding_sides(
    ctx: &mut FnCtx<'_>,
    val: &Expr,
) -> Result<Option<(String, String, String, String)>> {
    let Some(props) = extract_literal_options(ctx, val) else {
        return Ok(None);
    };
    let mut top = "0.0".to_string();
    let mut right = "0.0".to_string();
    let mut bottom = "0.0".to_string();
    let mut left = "0.0".to_string();
    for (key, v) in &props {
        let lowered = lower_expr(ctx, v)?;
        match key.as_str() {
            "top" => top = lowered,
            "right" => right = lowered,
            "bottom" => bottom = lowered,
            "left" => left = lowered,
            _ => {}
        }
    }
    Ok(Some((top, right, bottom, left)))
}

/// A shadow `{color?, blur?, offsetX?, offsetY?}` as the 7 args
/// `widget_set_shadow` takes. Defaults: black 25% opacity, blur 0, offset
/// (0, 0). A literal's values are read as they are; any other value is read
/// at run time, key by key ([[Get]]).
fn shadow_obj(
    ctx: &mut FnCtx<'_>,
    val: &Expr,
) -> Result<(String, String, String, String, String, String, String)> {
    const BLACK25: (&str, &str, &str, &str) = ("0.0", "0.0", "0.0", "0.25");
    let Some(props) = extract_literal_options(ctx, val) else {
        return with_config_reads(
            ctx,
            val,
            &["color", "blur", "offsetX", "offsetY"],
            |ctx, v| {
                let (cr, cg, cb, ca) = runtime_color(ctx, &v[0], BLACK25)?;
                let blur = config_or(ctx, &v[1], "0.0")?;
                let dx = config_or(ctx, &v[2], "0.0")?;
                let dy = config_or(ctx, &v[3], "0.0")?;
                Ok((cr, cg, cb, ca, blur, dx, dy))
            },
        );
    };
    let mut cr = "0.0".to_string();
    let mut cg = "0.0".to_string();
    let mut cb = "0.0".to_string();
    let mut ca = "0.25".to_string();
    let mut blur = "0.0".to_string();
    let mut dx = "0.0".to_string();
    let mut dy = "0.0".to_string();
    for (key, v) in &props {
        match key.as_str() {
            "color" => (cr, cg, cb, ca) = color_or(ctx, v, BLACK25)?,
            "blur" => blur = lower_expr(ctx, v)?,
            "offsetX" => dx = lower_expr(ctx, v)?,
            "offsetY" => dy = lower_expr(ctx, v)?,
            _ => {
                let _ = lower_expr(ctx, v)?;
            }
        }
    }
    Ok((cr, cg, cb, ca, blur, dx, dy))
}

type Rgba = (String, String, String, String);

/// A gradient `{ angle, stops: [c1, c2, ...] }` as `(angle, c1, c2)`. The
/// runtime FFI is 2-color only; extra stops are ignored. Missing stops are
/// fully transparent black. A literal's values are read as they are; any
/// other gradient, or `stops` value, is read at run time ([[Get]]).
fn gradient_obj(ctx: &mut FnCtx<'_>, val: &Expr) -> Result<(String, Rgba, Rgba)> {
    let Some(props) = extract_literal_options(ctx, val) else {
        return with_config_reads(ctx, val, &["angle", "stops"], |ctx, v| {
            let angle = config_or(ctx, &v[0], "0.0")?;
            let (c1, c2) = runtime_stops(ctx, &v[1])?;
            Ok((angle, c1, c2))
        });
    };
    let mut angle = "0.0".to_string();
    let mut c1 = transparent();
    let mut c2 = transparent();
    for (key, v) in &props {
        match key.as_str() {
            "angle" => angle = lower_expr(ctx, v)?,
            "stops" => match v {
                Expr::Array(elems, _) => {
                    let clear = ("0.0", "0.0", "0.0", "0.0");
                    for (i, e) in elems.iter().enumerate() {
                        match i {
                            0 => c1 = color_or(ctx, e, clear)?,
                            1 => c2 = color_or(ctx, e, clear)?,
                            _ => {
                                let _ = lower_expr(ctx, e)?;
                            }
                        }
                    }
                }
                _ => (c1, c2) = runtime_stops(ctx, v)?,
            },
            _ => {
                let _ = lower_expr(ctx, v)?;
            }
        }
    }
    Ok((angle, c1, c2))
}

fn transparent() -> Rgba {
    (
        "0.0".to_string(),
        "0.0".to_string(),
        "0.0".to_string(),
        "0.0".to_string(),
    )
}

/// The first two stops of a gradient's `stops` value known at run time
/// only: `stops[0]` and `stops[1]` ([[Get]]) when it is not nullish, each a
/// color by [`runtime_color`]; a missing stop is transparent.
fn runtime_stops(ctx: &mut FnCtx<'_>, stops: &Expr) -> Result<(Rgba, Rgba)> {
    let v = lower_expr(ctx, stops)?;
    crate::rooting::with_scoped_values(ctx, &[(v.as_str(), None)], |ctx, st| {
        let st = st[0].clone();
        let test = Expr::Compare {
            op: perry_hir::CompareOp::LooseNe,
            left: Box::new(st.clone()),
            right: Box::new(Expr::Null),
            byte_offset: 0,
        };
        let present = crate::lower_conditional::lower_expr_with_truthy(ctx, &test)?.1;
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        let at = |i: i64| Expr::IndexGet {
            object: Box::new(st.clone()),
            index: Box::new(Expr::Integer(i)),
            byte_offset: 0,
            byte_end: 0,
            element_offset: 0,
        };
        let first = branch_values(
            ctx,
            &present,
            &[DOUBLE],
            |ctx| Ok(vec![lower_expr(ctx, &at(0))?]),
            |_| Ok(vec![undef.clone()]),
        )?;
        crate::rooting::with_scoped_values(ctx, &[(first[0].as_str(), None)], |ctx, f| {
            let present = crate::lower_conditional::lower_expr_with_truthy(ctx, &test)?.1;
            let second = branch_values(
                ctx,
                &present,
                &[DOUBLE],
                |ctx| Ok(vec![lower_expr(ctx, &at(1))?]),
                |_| Ok(vec![undef.clone()]),
            )?;
            crate::rooting::with_scoped_values(ctx, &[(second[0].as_str(), None)], |ctx, s2| {
                let clear = ("0.0", "0.0", "0.0", "0.0");
                let c1 = runtime_color(ctx, &f[0], clear)?;
                let c2 = runtime_color(ctx, &s2[0], clear)?;
                Ok((c1, c2))
            })
        })
    })
}
