{
    // perry/ui Image({ url, alt? }) — issue #635. The positional form
    // `Image(url, alt?)` is picked up by the perry_ui table below; the
    // object-literal form is destructured here into the same call shape
    // by extracting the `url` and `alt` fields and forwarding to the
    // table. Anything else on the object (placeholder / contentMode in
    // the documented surface) is silently dropped — those fields are
    // post-v1.
    if module == "perry/ui" && method == "Image" && object.is_none() && args.len() == 1 {
        let Some(props) = extract_literal_options(ctx, &args[0]) else {
            // A string literal is the positional form below; any other value
            // is known at run time only.
            if !matches!(&args[0], Expr::String(_)) {
                return runtime_config::image(ctx, &args[0]);
            }
            return lower_perry_ui_table_call(
                ctx,
                perry_ui_table_lookup("Image").expect("perry/ui Image row"),
                &[args[0].clone(), Expr::String(String::new())],
            );
        };
        {
            let mut url_arg: Option<Expr> = None;
            let mut alt_arg: Option<Expr> = None;
            let mut system_name_arg: Option<Expr> = None;
            for (key, val) in &props {
                match key.as_str() {
                    "url" => url_arg = Some(val.clone()),
                    "alt" => alt_arg = Some(val.clone()),
                    // #1495: Image({ systemName }) -> SF-symbol image,
                    // routed to the same runtime as ImageSymbol(name).
                    "systemName" => system_name_arg = Some(val.clone()),
                    _ => {
                        // Lower for side effects so any nested closures
                        // are still collected.
                        let _ = lower_expr(ctx, val)?;
                    }
                }
            }
            if let Some(name) = system_name_arg
                && let Some(sig) = perry_ui_table_lookup("ImageSymbol")
            {
                return lower_perry_ui_table_call(ctx, sig, &[name]);
            }
            // No `url`: the URL image of `undefined`, as a config read at
            // run time gives.
            let positional = vec![
                url_arg.unwrap_or(Expr::Undefined),
                alt_arg.unwrap_or_else(|| Expr::String(String::new())),
            ];
            if let Some(sig) = perry_ui_table_lookup("Image") {
                return lower_perry_ui_table_call(ctx, sig, &positional);
            }
        }
    }

    // Positional `Image(url)` / `Image(url, alt)`. The widgets branch skips
    // "Image" (so the option-bag form above can destructure it), which left
    // the positional form with no lowering at all: the call fell through and
    // produced a constant handle 1 — the first widget the program created —
    // so adding the "image" to a container silently re-parented that widget.
    if module == "perry/ui"
        && method == "Image"
        && object.is_none()
        && (args.len() == 1 || args.len() == 2)
        && let Some(sig) = perry_ui_table_lookup("Image")
    {
        let mut positional: Vec<Expr> = args.to_vec();
        if positional.len() == 1 {
            positional.push(Expr::String(String::new()));
        }
        return lower_perry_ui_table_call(ctx, sig, &positional);
    }

    // perry/ui WebView({ url, allowedDomains?, userAgent?, ephemeral?,
    //                    onShouldNavigate?, onLoaded?, onError?,
    //                    width?, height? }) — issue #658 Phase 1.
    //
    // Single object-literal form. Codegen calls
    // `perry_ui_webview_create(url, w, h)` then for every other present
    // key emits a corresponding `perry_ui_webview_set_*` call against
    // the returned handle. Same shape as the App({...}) destructure
    // above. There's no positional `WebView(url, w, h)` overload —
    // option-bag is the only TS surface (every parameter is optional
    // except url, and named is much more readable for ~9 fields).
    if module == "perry/ui" && method == "WebView" && object.is_none() && args.len() == 1 {
        let Some(props) = extract_literal_options(ctx, &args[0]) else {
            return runtime_config::webview(ctx, &args[0]);
        };

        let mut web_roots = crate::rooting::open_rooted_group(props.len());
        let mut url: Option<usize> = None;
        let mut width_d: String = "0.0".to_string();
        let mut height_d: String = "0.0".to_string();
        let mut user_agent: Option<usize> = None;
        let mut allowed_domains: Option<usize> = None;
        let mut ephemeral_d: Option<String> = None;
        let mut on_should_navigate: Option<usize> = None;
        let mut on_loaded: Option<usize> = None;
        let mut on_error: Option<usize> = None;

        // All the values are lowered and rooted before the first is used, and stay rooted across
        // the calls below: each of those may collect, so a value is read again right before the
        // call that takes it.
        let mut prop_roots: Vec<usize> = Vec::with_capacity(props.len());
        for (_, val) in props.iter() {
            prop_roots.push(web_roots.lower(ctx, val, true)?);
        }
        for (i, (key, _)) in props.iter().enumerate() {
            match key.as_str() {
                "url" => url = Some(prop_roots[i]),
                "width" => {
                    width_d = web_roots.reread(ctx, prop_roots[i])?;
                }
                "height" => {
                    height_d = web_roots.reread(ctx, prop_roots[i])?;
                }
                "userAgent" => user_agent = Some(prop_roots[i]),
                "allowedDomains" => allowed_domains = Some(prop_roots[i]),
                "ephemeral" => {
                    // Boolean → JS truthy → i32 (1 = ephemeral).
                    let v = web_roots.reread(ctx, prop_roots[i])?;
                    let blk = ctx.block();
                    let truthy = blk.call(I32, "js_is_truthy", &[(DOUBLE, &v)]);
                    ephemeral_d = Some(truthy);
                }
                "onShouldNavigate" => on_should_navigate = Some(prop_roots[i]),
                "onLoaded" => on_loaded = Some(prop_roots[i]),
                "onError" => on_error = Some(prop_roots[i]),
                _ => {
                    // Unknown key — lower for side effects so any nested
                    // closures still get collected by the closure-conversion
                    // pass.
                    let _ = prop_roots[i];
                }
            }
        }

        ctx.pending_declares.push((
            "perry_ui_webview_create".to_string(),
            I64,
            // v2-B: 4th arg is `ephemeral_hint` (1.0 ephemeral / 0.0 persistent).
            vec![I64, DOUBLE, DOUBLE, DOUBLE],
        ));
        ctx.pending_declares.push((
            "perry_ui_webview_set_user_agent".to_string(),
            crate::types::VOID,
            vec![I64, I64],
        ));
        ctx.pending_declares.push((
            "perry_ui_webview_set_allowed_domains".to_string(),
            crate::types::VOID,
            vec![I64, I64],
        ));
        ctx.pending_declares.push((
            "perry_ui_webview_set_ephemeral".to_string(),
            crate::types::VOID,
            vec![I64, I64],
        ));
        ctx.pending_declares.push((
            "perry_ui_webview_set_on_should_navigate".to_string(),
            crate::types::VOID,
            vec![I64, DOUBLE],
        ));
        ctx.pending_declares.push((
            "perry_ui_webview_set_on_loaded".to_string(),
            crate::types::VOID,
            vec![I64, DOUBLE],
        ));
        ctx.pending_declares.push((
            "perry_ui_webview_set_on_error".to_string(),
            crate::types::VOID,
            vec![I64, DOUBLE],
        ));
        ctx.pending_declares
            .push(("js_is_truthy".to_string(), I32, vec![DOUBLE]));

        // v2-B: pass ephemeral as a creation-time arg so backends with
        // construction-time data-store choices (WebView2 userDataFolder,
        // WebKitGTK NetworkSession::new_ephemeral) honor it before the
        // first navigation. Default 1.0 = ephemeral when the user omits
        // the field. The truthy lowering above produces an i32 (0 / 1);
        // convert to a double via sitofp so the FFI sees an f64 hint.
        let blk = ctx.block();
        let eph_hint = if let Some(eph) = &ephemeral_d {
            blk.sitofp(I32, eph, DOUBLE)
        } else {
            double_literal(1.0)
        };

        let url_ptr = string_option(ctx, &web_roots, url)?;
        let handle = ctx.block().call(
            I64,
            "perry_ui_webview_create",
            &[
                (I64, &url_ptr),
                (DOUBLE, &width_d),
                (DOUBLE, &height_d),
                (DOUBLE, &eph_hint),
            ],
        );
        if user_agent.is_some() {
            let user_agent = string_option(ctx, &web_roots, user_agent)?;
            ctx.block().call_void(
                "perry_ui_webview_set_user_agent",
                &[(I64, &handle), (I64, &user_agent)],
            );
        }
        if let Some(root) = allowed_domains {
            let domains = web_roots.reread(ctx, root)?;
            let blk = ctx.block();
            let domains = unbox_pointer_or_null(blk, &domains);
            blk.call_void(
                "perry_ui_webview_set_allowed_domains",
                &[(I64, &handle), (I64, &domains)],
            );
        }
        for (setter, root) in [
            (
                "perry_ui_webview_set_on_should_navigate",
                on_should_navigate,
            ),
            ("perry_ui_webview_set_on_loaded", on_loaded),
            ("perry_ui_webview_set_on_error", on_error),
        ] {
            if let Some(root) = root {
                let callback = web_roots.reread(ctx, root)?;
                ctx.block()
                    .call_void(setter, &[(I64, &handle), (DOUBLE, &callback)]);
            }
        }

        // Return as a NaN-boxed widget handle (POINTER tag).
        let result = crate::expr::nanbox_inline::nanbox_handle_inline(ctx.block(), &handle);
        web_roots.release(ctx);
        return Ok(result);
    }

    if module == "perry/ui" && method == "App" && object.is_none() {
        if args.len() != 1 {
            bail!(
                "perry/ui: App(...) takes a single config object literal like \
                 `App({{ title, width, height, body }})`, got {} argument(s). \
                 There is no `App(title, builder)` callback form.",
                args.len()
            );
        }
        let Some(props) = extract_literal_options(ctx, &args[0]) else {
            return runtime_config::app(ctx, &args[0]);
        };
        return crate::rooting::with_rooted_group(ctx, 1, |ctx, frame_roots| {
            let mut title: Option<usize> = None;
            let mut width_d: String = "1024.0".to_string();
            let mut height_d: String = "768.0".to_string();
            let mut body_handle: String = "0".to_string();
            let mut icon: Option<usize> = None;
            let mut window_state: Option<usize> = None;
            let mut frame_autosave_name: Option<usize> = None;
            let mut frameless: Option<usize> = None;
            let mut level: Option<usize> = None;
            let mut transparent: Option<usize> = None;
            let mut vibrancy: Option<usize> = None;
            let mut activation_policy: Option<usize> = None;
            let mut quit_on_last_window_close: Option<usize> = None;
            // As in `WebView`: rooted across the other options and across the calls below.
            let mut prop_roots: Vec<usize> = Vec::with_capacity(props.len());
            for (_, val) in props.iter() {
                prop_roots.push(frame_roots.lower(ctx, val, true)?);
            }
            for (i, (key, _)) in props.iter().enumerate() {
                match key.as_str() {
                    "title" => title = Some(prop_roots[i]),
                    "width" => {
                        width_d = frame_roots.reread(ctx, prop_roots[i])?;
                    }
                    "height" => {
                        height_d = frame_roots.reread(ctx, prop_roots[i])?;
                    }
                    "body" => {
                        let v = frame_roots.reread(ctx, prop_roots[i])?;
                        let blk = ctx.block();
                        body_handle = unbox_to_i64(blk, &v);
                    }
                    "icon" => icon = Some(prop_roots[i]),
                    // Issue #1280 — `windowState: "normal" | "maximized" | "fullscreen"`.
                    // Forwarded to perry_ui_app_set_window_state; each platform
                    // backend applies the state at app_run time.
                    "windowState" => window_state = Some(prop_roots[i]),
                    "frameAutosaveName" => frame_autosave_name = Some(prop_roots[i]),
                    // Launcher-style window options. `frameless`
                    // and `transparent` are forwarded as the raw NaN-boxed value —
                    // every platform backend only acts when the bits equal
                    // TAG_TRUE.
                    "frameless" => frameless = Some(prop_roots[i]),
                    "transparent" => transparent = Some(prop_roots[i]),
                    // `level` / `vibrancy` / `activationPolicy` are strings. Route
                    // through the SSO-safe unbox (js_get_string_pointer_unified)
                    // rather than the raw pointer mask: short literals like
                    // "modal" or "menu" can arrive as inline SSO values whose low
                    // 48 bits are not a StringHeader pointer.
                    "level" => level = Some(prop_roots[i]),
                    "vibrancy" => vibrancy = Some(prop_roots[i]),
                    "activationPolicy" => activation_policy = Some(prop_roots[i]),
                    "quitOnLastWindowClose" => quit_on_last_window_close = Some(prop_roots[i]),
                    _ => {
                        let _ = prop_roots[i];
                    }
                }
            }
            ctx.pending_declares.push((
                "perry_ui_app_create".to_string(),
                I64,
                vec![I64, DOUBLE, DOUBLE],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_icon".to_string(),
                crate::types::VOID,
                vec![I64],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_window_state".to_string(),
                crate::types::VOID,
                vec![I64, I64],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_frame_autosave_name".to_string(),
                crate::types::VOID,
                vec![I64, I64],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_frameless".to_string(),
                crate::types::VOID,
                vec![I64, DOUBLE],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_level".to_string(),
                crate::types::VOID,
                vec![I64, I64],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_transparent".to_string(),
                crate::types::VOID,
                vec![I64, DOUBLE],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_vibrancy".to_string(),
                crate::types::VOID,
                vec![I64, I64],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_activation_policy".to_string(),
                crate::types::VOID,
                vec![I64, I64],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_quit_on_last_window_close".to_string(),
                crate::types::VOID,
                vec![I64, DOUBLE],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_set_body".to_string(),
                crate::types::VOID,
                vec![I64, I64],
            ));
            ctx.pending_declares.push((
                "perry_ui_app_run".to_string(),
                crate::types::VOID,
                vec![I64],
            ));
            let title_ptr = string_option(ctx, frame_roots, title)?;
            let app_handle = ctx.block().call(
                I64,
                "perry_ui_app_create",
                &[(I64, &title_ptr), (DOUBLE, &width_d), (DOUBLE, &height_d)],
            );
            if icon.is_some() {
                let icon = string_option(ctx, frame_roots, icon)?;
                ctx.block()
                    .call_void("perry_ui_app_set_icon", &[(I64, &icon)]);
            }
            // Window properties are applied before the body, so that vibrancy and frameless
            // reconfigure the window before the constraints of the body are installed.
            for (setter, option, is_string) in [
                ("perry_ui_app_set_window_state", window_state, true),
                ("perry_ui_app_set_frameless", frameless, false),
                ("perry_ui_app_set_level", level, true),
                ("perry_ui_app_set_transparent", transparent, false),
                ("perry_ui_app_set_vibrancy", vibrancy, true),
                (
                    "perry_ui_app_set_activation_policy",
                    activation_policy,
                    true,
                ),
                (
                    "perry_ui_app_set_quit_on_last_window_close",
                    quit_on_last_window_close,
                    false,
                ),
                (
                    "perry_ui_app_set_frame_autosave_name",
                    frame_autosave_name,
                    true,
                ),
            ] {
                let Some(root) = option else { continue };
                let value = if is_string {
                    (I64, string_option(ctx, frame_roots, option)?)
                } else {
                    (DOUBLE, frame_roots.reread(ctx, root)?)
                };
                ctx.block()
                    .call_void(setter, &[(I64, &app_handle), (value.0, &value.1)]);
            }
            let blk = ctx.block();
            blk.call_void(
                "perry_ui_app_set_body",
                &[(I64, &app_handle), (I64, &body_handle)],
            );
            blk.call_void("perry_ui_app_run", &[(I64, &app_handle)]);
            Ok(double_literal(0.0))
        });
    }
}
