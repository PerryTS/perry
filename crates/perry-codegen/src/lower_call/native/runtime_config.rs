//! perry/ui calls whose config is no literal codegen sees (a parameter, a
//! call result, a variable code writes): the config is read at run time,
//! key by key, with [[Get]] (`with_config_reads`), in the order of the
//! call's `PERRY_UI_HAND_TABLE` row. An absent key and an `undefined` one
//! are alike: the default, or no setter.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::{FnCtx, lower_expr, unbox_pointer_or_null, unbox_to_i64};
use crate::nanbox::double_literal;
use crate::types::{DOUBLE, I1, I32, I64, VOID};

use super::*;

/// The config keys of a hand-lowered perry/ui call, in its row's order.
fn row_keys(method: &str) -> Vec<&'static str> {
    match perry_dispatch::perry_ui_hand_lookup(method).map(|r| r.args.first()) {
        Some(Some(perry_dispatch::ArgKind::Config(keys))) => keys.iter().map(|(k, _)| *k).collect(),
        _ => unreachable!("perry/ui {method}: the hand row reads a config first"),
    }
}

/// A run-time string option as the raw string pointer the runtime takes, 0
/// when `undefined` (as an absent key of a literal).
fn string_or_null(ctx: &mut FnCtx<'_>, value: &Expr) -> Result<String> {
    let defined = config_defined(ctx, value)?;
    let v = lower_expr(ctx, value)?;
    let blk = ctx.block();
    let ptr = crate::expr::helpers::unbox_str_handle_or_null(blk, &v);
    Ok(blk.select(I1, &defined, I64, &ptr, "0"))
}

/// `Image(x)` with `x` no literal: a string is the URL (the positional
/// form), any other value a config read `url`, `alt`, `systemName`; a
/// `systemName` makes a symbol image.
pub(super) fn image(ctx: &mut FnCtx<'_>, arg: &Expr) -> Result<String> {
    let image_sig = perry_ui_table_lookup("Image").expect("perry/ui Image row");
    let symbol_sig = perry_ui_table_lookup("ImageSymbol").expect("perry/ui ImageSymbol row");
    let keys = row_keys("Image");
    let v = lower_expr(ctx, arg)?;
    crate::rooting::with_scoped_values(ctx, &[(v.as_str(), None)], |ctx, x| {
        let x = x[0].clone();
        let is_string = config_typeof_is(ctx, &x, "string")?;
        let h = branch_values(
            ctx,
            &is_string,
            &[DOUBLE],
            |ctx| {
                let positional = [x.clone(), Expr::String(String::new())];
                Ok(vec![lower_perry_ui_table_call(
                    ctx,
                    image_sig,
                    &positional,
                )?])
            },
            |ctx| {
                with_config_reads(ctx, &x, &keys, |ctx, r| {
                    let (url, alt, name) = (&r[0], &r[1], &r[2]);
                    let has_name = config_defined(ctx, name)?;
                    branch_values(
                        ctx,
                        &has_name,
                        &[DOUBLE],
                        |ctx| {
                            Ok(vec![lower_perry_ui_table_call(
                                ctx,
                                symbol_sig,
                                std::slice::from_ref(name),
                            )?])
                        },
                        |ctx| {
                            let alt = Expr::Conditional {
                                condition: Box::new(Expr::Compare {
                                    op: perry_hir::CompareOp::Eq,
                                    left: Box::new(alt.clone()),
                                    right: Box::new(Expr::Undefined),
                                    byte_offset: 0,
                                }),
                                then_expr: Box::new(Expr::String(String::new())),
                                else_expr: Box::new(alt.clone()),
                                byte_offset: 0,
                            };
                            let positional = [url.clone(), alt];
                            Ok(vec![lower_perry_ui_table_call(
                                ctx,
                                image_sig,
                                &positional,
                            )?])
                        },
                    )
                })
            },
        )?;
        Ok(h[0].clone())
    })
}

/// `WebView(config)` with a config that is no literal.
pub(super) fn webview(ctx: &mut FnCtx<'_>, config: &Expr) -> Result<String> {
    let keys = row_keys("WebView");
    with_config_reads(ctx, config, &keys, |ctx, r| {
        let get = |k: &str| {
            keys.iter()
                .position(|key| *key == k)
                .map(|i| r[i].clone())
                .unwrap()
        };
        for (name, params) in [
            ("perry_ui_webview_create", vec![I64, DOUBLE, DOUBLE, DOUBLE]),
            ("perry_ui_webview_set_user_agent", vec![I64, I64]),
            ("perry_ui_webview_set_allowed_domains", vec![I64, I64]),
            ("perry_ui_webview_set_on_should_navigate", vec![I64, DOUBLE]),
            ("perry_ui_webview_set_on_loaded", vec![I64, DOUBLE]),
            ("perry_ui_webview_set_on_error", vec![I64, DOUBLE]),
        ] {
            let ret = if name == "perry_ui_webview_create" {
                I64
            } else {
                VOID
            };
            ctx.pending_declares.push((name.to_string(), ret, params));
        }
        ctx.pending_declares
            .push(("js_is_truthy".to_string(), I32, vec![DOUBLE]));
        let width = config_or(ctx, &get("width"), "0.0")?;
        let height = config_or(ctx, &get("height"), "0.0")?;
        // `ephemeral` absent: 1.0 (ephemeral), else its truthiness.
        let eph = get("ephemeral");
        let eph_defined = config_defined(ctx, &eph)?;
        let eph_v = lower_expr(ctx, &eph)?;
        let blk = ctx.block();
        let truthy = blk.call(I32, "js_is_truthy", &[(DOUBLE, &eph_v)]);
        let truthy = blk.sitofp(I32, &truthy, DOUBLE);
        let eph_hint = blk.select(I1, &eph_defined, DOUBLE, &truthy, "1.0");
        let url = string_or_null(ctx, &get("url"))?;
        let handle = ctx.block().call(
            I64,
            "perry_ui_webview_create",
            &[
                (I64, &url),
                (DOUBLE, &width),
                (DOUBLE, &height),
                (DOUBLE, &eph_hint),
            ],
        );
        let ua = get("userAgent");
        if_config_defined(ctx, &ua, |ctx| {
            let v = lower_expr(ctx, &ua)?;
            let p = crate::expr::helpers::unbox_str_handle_or_null(ctx.block(), &v);
            ctx.block().call_void(
                "perry_ui_webview_set_user_agent",
                &[(I64, &handle), (I64, &p)],
            );
            Ok(())
        })?;
        let domains = get("allowedDomains");
        if_config_defined(ctx, &domains, |ctx| {
            let v = lower_expr(ctx, &domains)?;
            let blk = ctx.block();
            let d = unbox_pointer_or_null(blk, &v);
            blk.call_void(
                "perry_ui_webview_set_allowed_domains",
                &[(I64, &handle), (I64, &d)],
            );
            Ok(())
        })?;
        for (setter, key) in [
            (
                "perry_ui_webview_set_on_should_navigate",
                "onShouldNavigate",
            ),
            ("perry_ui_webview_set_on_loaded", "onLoaded"),
            ("perry_ui_webview_set_on_error", "onError"),
        ] {
            let cb = get(key);
            if_config_defined(ctx, &cb, |ctx| {
                let v = lower_expr(ctx, &cb)?;
                ctx.block()
                    .call_void(setter, &[(I64, &handle), (DOUBLE, &v)]);
                Ok(())
            })?;
        }
        Ok(crate::expr::nanbox_inline::nanbox_handle_inline(
            ctx.block(),
            &handle,
        ))
    })
}

/// `App(config)` with a config that is no literal: the window, its
/// options, the body, then the event loop.
pub(super) fn app(ctx: &mut FnCtx<'_>, config: &Expr) -> Result<String> {
    let keys = row_keys("App");
    with_config_reads(ctx, config, &keys, |ctx, r| {
        let get = |k: &str| {
            keys.iter()
                .position(|key| *key == k)
                .map(|i| r[i].clone())
                .unwrap()
        };
        ctx.pending_declares.push((
            "perry_ui_app_create".to_string(),
            I64,
            vec![I64, DOUBLE, DOUBLE],
        ));
        for (name, params) in [
            ("perry_ui_app_set_icon", vec![I64]),
            ("perry_ui_app_set_window_state", vec![I64, I64]),
            ("perry_ui_app_set_frame_autosave_name", vec![I64, I64]),
            ("perry_ui_app_set_frameless", vec![I64, DOUBLE]),
            ("perry_ui_app_set_level", vec![I64, I64]),
            ("perry_ui_app_set_transparent", vec![I64, DOUBLE]),
            ("perry_ui_app_set_vibrancy", vec![I64, I64]),
            ("perry_ui_app_set_activation_policy", vec![I64, I64]),
            (
                "perry_ui_app_set_quit_on_last_window_close",
                vec![I64, DOUBLE],
            ),
            ("perry_ui_app_set_body", vec![I64, I64]),
            ("perry_ui_app_run", vec![I64]),
        ] {
            ctx.pending_declares.push((name.to_string(), VOID, params));
        }
        let width = config_or(ctx, &get("width"), "1024.0")?;
        let height = config_or(ctx, &get("height"), "768.0")?;
        let title = string_or_null(ctx, &get("title"))?;
        let app = ctx.block().call(
            I64,
            "perry_ui_app_create",
            &[(I64, &title), (DOUBLE, &width), (DOUBLE, &height)],
        );
        let icon = get("icon");
        if_config_defined(ctx, &icon, |ctx| {
            let v = lower_expr(ctx, &icon)?;
            let p = crate::expr::helpers::unbox_str_handle_or_null(ctx.block(), &v);
            ctx.block().call_void("perry_ui_app_set_icon", &[(I64, &p)]);
            Ok(())
        })?;
        // As the literal form: window properties before the body.
        for (setter, key, is_string) in [
            ("perry_ui_app_set_window_state", "windowState", true),
            ("perry_ui_app_set_frameless", "frameless", false),
            ("perry_ui_app_set_level", "level", true),
            ("perry_ui_app_set_transparent", "transparent", false),
            ("perry_ui_app_set_vibrancy", "vibrancy", true),
            (
                "perry_ui_app_set_activation_policy",
                "activationPolicy",
                true,
            ),
            (
                "perry_ui_app_set_quit_on_last_window_close",
                "quitOnLastWindowClose",
                false,
            ),
            (
                "perry_ui_app_set_frame_autosave_name",
                "frameAutosaveName",
                true,
            ),
        ] {
            let opt = get(key);
            if_config_defined(ctx, &opt, |ctx| {
                let v = lower_expr(ctx, &opt)?;
                let value = match is_string {
                    true => (
                        I64,
                        crate::expr::helpers::unbox_str_handle_or_null(ctx.block(), &v),
                    ),
                    false => (DOUBLE, v),
                };
                ctx.block()
                    .call_void(setter, &[(I64, &app), (value.0, &value.1)]);
                Ok(())
            })?;
        }
        let body = get("body");
        let body_defined = config_defined(ctx, &body)?;
        let b = lower_expr(ctx, &body)?;
        let blk = ctx.block();
        let b = unbox_to_i64(blk, &b);
        let b = blk.select(I1, &body_defined, I64, &b, "0");
        blk.call_void("perry_ui_app_set_body", &[(I64, &app), (I64, &b)]);
        blk.call_void("perry_ui_app_run", &[(I64, &app)]);
        Ok(double_literal(0.0))
    })
}

/// `Text(content, x)` with `x` no literal: a string `x` is the id of the
/// reactive text (`perry_ui_text_create_with_id`), any other value the
/// style of a plain text widget.
pub(super) fn text(ctx: &mut FnCtx<'_>, args: &[Expr]) -> Result<String> {
    let text_sig = perry_ui_table_lookup("Text").expect("perry/ui Text row");
    crate::rooting::with_scoped_arguments(ctx, args, |ctx, a| {
        let is_string = config_typeof_is(ctx, &a[1], "string")?;
        let h = branch_values(
            ctx,
            &is_string,
            &[DOUBLE],
            |ctx| {
                let text = lower_expr(ctx, &a[0])?;
                let text_ptr = crate::lower_call::raw_string_ptr_of(ctx, &text);
                let id = lower_expr(ctx, &a[1])?;
                let id_ptr = crate::lower_call::raw_string_ptr_of(ctx, &id);
                ctx.pending_declares.push((
                    "perry_ui_text_create_with_id".to_string(),
                    I64,
                    vec![I64, I64],
                ));
                let blk = ctx.block();
                let handle = blk.call(
                    I64,
                    "perry_ui_text_create_with_id",
                    &[(I64, &text_ptr), (I64, &id_ptr)],
                );
                Ok(vec![crate::expr::nanbox_inline::nanbox_handle_inline(
                    ctx.block(),
                    &handle,
                )])
            },
            |ctx| Ok(vec![lower_perry_ui_table_call(ctx, text_sig, a)?]),
        )?;
        Ok(h[0].clone())
    })
}

/// `value === undefined ? default : value`, as an expression.
pub(super) fn or_default(value: &Expr, default: Expr) -> Expr {
    Expr::Conditional {
        condition: Box::new(Expr::Compare {
            op: perry_hir::CompareOp::Eq,
            left: Box::new(value.clone()),
            right: Box::new(Expr::Undefined),
            byte_offset: 0,
        }),
        then_expr: Box::new(default),
        else_expr: Box::new(value.clone()),
        byte_offset: 0,
    }
}

/// The perry/tui `Text` options, in the order an options value that is no
/// literal is read at run time; a name and its alias are one option (the
/// name first: the alias counts when the name is absent).
const TUI_TEXT_KEYS: &[&str] = &[
    "fg",
    "color",
    "bg",
    "backgroundColor",
    "bold",
    "italic",
    "underline",
    "reverse",
    "inverse",
    "dimColor",
    "dim",
    "strikethrough",
];

/// perry/tui `Text(content, options)` with options that are no literal: the
/// colors and the style bits (each flag by its truthiness) at run time.
pub(super) fn tui_text(ctx: &mut FnCtx<'_>, args: &[Expr]) -> Result<String> {
    crate::rooting::with_scoped_arguments(ctx, args, |ctx, a| {
        config_reads_of(ctx, &a[1], TUI_TEXT_KEYS, |ctx, r| {
            let mut bits = "0.0".to_string();
            for (bit, aliases) in [
                (1.0, &[4usize][..]),
                (2.0, &[5][..]),
                (4.0, &[6][..]),
                (8.0, &[7, 8][..]),
                (16.0, &[9, 10][..]),
                (32.0, &[11][..]),
            ] {
                let mut any: Option<String> = None;
                for &i in aliases {
                    let t = crate::lower_conditional::lower_expr_with_truthy(ctx, &r[i])?.1;
                    any = Some(match any {
                        Some(prev) => ctx.block().or(I1, &prev, &t),
                        None => t,
                    });
                }
                let blk = ctx.block();
                let on = blk.select(
                    I1,
                    &any.expect("a flag"),
                    DOUBLE,
                    &double_literal(bit),
                    "0.0",
                );
                bits = blk.fadd(&bits, &on);
            }
            let fg = or_default(&r[0], or_default(&r[1], Expr::String(String::new())));
            let bg = or_default(&r[2], or_default(&r[3], Expr::String(String::new())));
            let operands: [&Expr; 3] = [&a[0], &fg, &bg];
            crate::rooting::with_operands_rooted(ctx, &operands, |ctx, vals| {
                let content_ptr = crate::lower_call::raw_string_ptr_of(ctx, &vals[0]);
                let fg_ptr = crate::lower_call::raw_string_ptr_of(ctx, &vals[1]);
                let bg_ptr = crate::lower_call::raw_string_ptr_of(ctx, &vals[2]);
                ctx.pending_declares.push((
                    "js_perry_tui_text_styled".to_string(),
                    I64,
                    vec![I64, I64, I64, DOUBLE],
                ));
                let handle = ctx.block().call(
                    I64,
                    "js_perry_tui_text_styled",
                    &[
                        (I64, &content_ptr),
                        (I64, &fg_ptr),
                        (I64, &bg_ptr),
                        (DOUBLE, &bits),
                    ],
                );
                Ok(nanbox_pointer_inline(ctx.block(), &handle))
            })
        })
    })
}
