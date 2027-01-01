//! Regression test: `App({...})` launcher-style window config keys.
//!
//! `frameless`, `level`, `transparent`, `vibrancy`, and `activationPolicy` must reach the
//! window, not be lowered for side effects only. These tests pin the wiring at the IR
//! level: each present key must emit a call to its
//! `perry_ui_app_set_*` FFI setter, and omitted keys must emit nothing.

use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, ModuleInitKind, Stmt};

fn empty_opts() -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: None,
        is_entry_module: false,
        non_entry_module_prefixes: Vec::new(),
        thread_literal_module_prefixes: Vec::new(),
        import_function_prefixes: std::collections::HashMap::new(),
        import_function_ffi_aliases: std::collections::HashMap::new(),
        import_function_origin_names: std::collections::HashMap::new(),
        import_function_v8_specifiers: std::collections::HashMap::new(),
        import_function_node_submodule: std::collections::HashMap::new(),
        namespace_node_submodules: std::collections::HashMap::new(),
        namespace_v8_specifiers: std::collections::HashMap::new(),
        namespace_member_prefixes: std::collections::HashMap::new(),
        namespace_source_prefixes: Default::default(),
        namespace_member_origin_names: std::collections::HashMap::new(),
        emit_ir_only: true,
        verify_native_regions: false,
        disable_buffer_fast_path: false,
        namespace_imports: Vec::new(),
        namespace_member_nested: Vec::new(),
        cjs_interop_namespaces: Vec::new(),
        constructor_param_counts: Default::default(),
        imported_classes: Vec::new(),
        object_literal_method_candidates: std::sync::Arc::default(),
        imported_enums: Default::default(),
        type_aliases: Default::default(),
        imported_func_param_counts: std::collections::HashMap::new(),
        imported_func_has_rest: std::collections::HashSet::new(),
        imported_func_synthetic_arguments: std::collections::HashSet::new(),
        imported_func_rest_and_arguments: std::collections::HashSet::new(),
        imported_func_receivers: std::collections::HashMap::new(),
        imported_func_return_types: std::collections::HashMap::new(),
        imported_vars: std::collections::HashSet::new(),
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        program_has_worker: false,
        program_has_thread_agents: false,
        needs_stdlib: false,
        program_is_synchronous: true,
        needs_ui: false,
        needs_geisterhand: false,
        geisterhand_port: 7676,
        enabled_features: Vec::new(),
        native_module_init_names: Vec::new(),
        js_module_specifiers: Vec::new(),
        bundled_extensions: Vec::new(),
        native_library_functions: Vec::new(),
        i18n_table: None,
        fast_math: false,
        fp_contract_mode: perry_codegen::FpContractMode::Off,
        app_metadata: AppMetadata::default(),
        namespace_entries: Vec::new(),
        dynamic_import_path_to_prefix: std::collections::HashMap::new(),
        nextjs_path_init_modules: Vec::new(),
        lazy_path_init_modules: Vec::new(),
        deferred_module_prefixes: Default::default(),
        module_init_deps: Vec::new(),
        program_has_tla: false,
        program_may_register_loader_hooks: false,
        performance_now_is_clock: false.into(),
        process_stdio_unlinked: false.into(),
        module_graph_has_tla: false,
        is_dynamic_import_target: false,
        is_import_call_target: false,
        namespace_adopts_cjs_exports: false,
        debug_locations: false,
        module_source: None,
        debug_source_line_offset: 0,
        ..Default::default()
    }
}

fn module(name: &str, body: Vec<Stmt>) -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: name.to_string(),
        imports: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![Function {
            byte_offset: 0,
            id: 1,
            name: "probe".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Number,
            body,
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        }],
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        module_lexical_ids: Default::default(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        widgets: Vec::new(),
        tools: Vec::new(),
        uses_fetch: false,
        uses_webassembly: false,
        extern_funcs: Vec::new(),
        init_was_unrolled: false,
        has_top_level_await: false,
        async_init_function: None,
        init_kind: ModuleInitKind::Eager,
        async_step_closures: std::collections::HashSet::new(),
        closure_display_names: std::collections::HashMap::new(),
        class_display_names: std::collections::HashMap::new(),
        non_constructor_funcs: Default::default(),
        closure_source_text: std::collections::HashMap::new(),
        class_source_text: std::collections::HashMap::new(),
        async_generator_funcs: std::collections::HashSet::new(),
        local_source_spans: std::collections::HashMap::new(),
        mixed_class_locals: std::collections::HashSet::new(),
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

fn app_call(config: Vec<(&str, Expr)>) -> Stmt {
    Stmt::Expr(Expr::NativeMethodCall {
        byte_offset: 0,
        module: "perry/ui".to_string(),
        class_name: None,
        object: None,
        method: "App".to_string(),
        args: vec![Expr::Object(
            config
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )],
    })
}

fn text_call(second_arg: Expr) -> Stmt {
    Stmt::Expr(Expr::NativeMethodCall {
        byte_offset: 0,
        module: "perry/ui".to_string(),
        class_name: None,
        object: None,
        method: "Text".to_string(),
        args: vec![Expr::String("hello".to_string()), second_arg],
    })
}

fn compile_ir(name: &str, body: Vec<Stmt>) -> String {
    String::from_utf8(compile_module(&module(name, body), empty_opts()).unwrap()).unwrap()
}

const WINDOW_OPTION_SETTERS: [&str; 7] = [
    "call void @perry_ui_app_set_frameless",
    "call void @perry_ui_app_set_level",
    "call void @perry_ui_app_set_transparent",
    "call void @perry_ui_app_set_vibrancy",
    "call void @perry_ui_app_set_activation_policy",
    "call void @perry_ui_app_set_frame_autosave_name",
    "call void @perry_ui_app_set_quit_on_last_window_close",
];

#[test]
fn app_config_window_options_emit_ffi_calls() {
    let ir = compile_ir(
        "app_window_opts_all",
        vec![app_call(vec![
            ("title", Expr::String("Launcher".to_string())),
            ("width", Expr::Number(600.0)),
            ("height", Expr::Number(80.0)),
            ("body", Expr::Number(0.0)),
            ("frameless", Expr::Bool(true)),
            ("level", Expr::String("floating".to_string())),
            ("transparent", Expr::Bool(true)),
            ("vibrancy", Expr::String("sidebar".to_string())),
            ("activationPolicy", Expr::String("accessory".to_string())),
            ("frameAutosaveName", Expr::String("launcher".to_string())),
            ("quitOnLastWindowClose", Expr::Bool(true)),
        ])],
    );
    for setter in WINDOW_OPTION_SETTERS {
        assert!(
            ir.contains(setter),
            "App() config key must lower to `{setter}` — the key was silently \
             dropped (Cranelift→LLVM migration regression). IR:\n{ir}"
        );
    }
    // Window options must be applied before the body is attached so
    // vibrancy/frameless reconfigure the window ahead of Auto Layout.
    let vibrancy_at = ir.find("call void @perry_ui_app_set_vibrancy").unwrap();
    let body_at = ir.find("call void @perry_ui_app_set_body").unwrap();
    let quit_at = ir
        .find("call void @perry_ui_app_set_quit_on_last_window_close")
        .unwrap();
    assert!(
        vibrancy_at < body_at && quit_at < body_at,
        "App() window options must be applied before perry_ui_app_set_body"
    );
}

/// The operand that passes `text` to a callee that takes the address of a string. A short string
/// lives inside its value and has none, so the runtime makes one; a longer literal has an image.
fn string_pointer(ir: &str, text: &str) -> String {
    let definition = match text.len() {
        0..=5 => {
            let mut bytes = [0; 8];
            bytes[..text.len()].copy_from_slice(text.as_bytes());
            let value =
                0x7FF9_0000_0000_0000 | (text.len() as u64) << 40 | u64::from_le_bytes(bytes);
            format!(" = call i64 @js_get_string_pointer_unified(double 0x{value:X})")
        }
        _ => {
            let hex: String = text.bytes().map(|b| format!("{b:02x}")).collect();
            format!(".image = getelementptr i8, ptr @perry_image_literal_0_{hex}, i64 8")
        }
    };
    ir.lines()
        .find_map(|line| line.trim().strip_suffix(&definition))
        .unwrap_or_else(|| panic!("no pointer to {text:?}:\n{ir}"))
        .to_string()
}

fn assert_passes_string(ir: &str, callee: &str, text: &str) {
    let pointer = format!(" {}", string_pointer(ir, text));
    let call = ir
        .lines()
        .find(|line| line.contains("call ") && line.contains(callee))
        .unwrap_or_else(|| panic!("no call of {callee}:\n{ir}"));
    assert!(
        call.split([',', '(', ')'])
            .any(|arg| arg.ends_with(&pointer)),
        "{text:?} is not passed as{pointer}: {call}"
    );
}

#[test]
fn string_options_are_passed_as_pointers() {
    let webview = |url: &str, agent: &str| {
        Stmt::Expr(Expr::NativeMethodCall {
            byte_offset: 0,
            module: "perry/ui".to_string(),
            class_name: None,
            object: None,
            method: "WebView".to_string(),
            args: vec![Expr::Object(vec![
                ("url".to_string(), Expr::String(url.to_string())),
                ("userAgent".to_string(), Expr::String(agent.to_string())),
            ])],
        })
    };
    for [url, agent, title, icon, state, level] in [
        ["a:b", "bot", "pump", "i.png", "full", "modal"],
        [
            "https://perryts.com",
            "a long agent",
            "A long title",
            "icon-long.png",
            "fullscreen",
            "floating",
        ],
    ] {
        let app = app_call(vec![
            ("title", Expr::String(title.to_string())),
            ("icon", Expr::String(icon.to_string())),
            ("windowState", Expr::String(state.to_string())),
            ("level", Expr::String(level.to_string())),
        ]);
        let ir = compile_ir("string_options", vec![webview(url, agent), app]);
        assert_passes_string(&ir, "@perry_ui_webview_create(", url);
        assert_passes_string(&ir, "@perry_ui_webview_set_user_agent(", agent);
        assert_passes_string(&ir, "@perry_ui_app_create(", title);
        assert_passes_string(&ir, "@perry_ui_app_set_icon(", icon);
        assert_passes_string(&ir, "@perry_ui_app_set_window_state(", state);
        assert_passes_string(&ir, "@perry_ui_app_set_level(", level);
    }
}

#[test]
fn named_frame_persistence_is_sso_safe_and_configured_before_run() {
    for name in ["main", "settings-window-with-a-long-name", ""] {
        for name_first in [true, false] {
            let name_field = ("frameAutosaveName", Expr::String(name.to_string()));
            let state_field = ("windowState", Expr::String("fullscreen".to_string()));
            let fields = if name_first {
                vec![name_field, state_field]
            } else {
                vec![state_field, name_field]
            };
            let ir = compile_ir("app_frame_persistence", vec![app_call(fields)]);
            let setter = "call void @perry_ui_app_set_frame_autosave_name";
            assert_eq!(ir.matches(setter).count(), 1, "IR:\n{ir}");
            assert_passes_string(&ir, "@perry_ui_app_set_frame_autosave_name(", name);
            let create = ir.find("call i64 @perry_ui_app_create").unwrap();
            let state = ir.find("call void @perry_ui_app_set_window_state").unwrap();
            let autosave = ir.find(setter).unwrap();
            let run = ir.find("call void @perry_ui_app_run").unwrap();
            assert!(
                create < state && state < autosave && autosave < run,
                "IR:\n{ir}"
            );
        }
    }
}

#[test]
fn app_config_without_window_options_emits_no_setter_calls() {
    let ir = compile_ir(
        "app_window_opts_none",
        vec![app_call(vec![
            ("title", Expr::String("Plain".to_string())),
            ("width", Expr::Number(1024.0)),
            ("height", Expr::Number(768.0)),
            ("body", Expr::Number(0.0)),
        ])],
    );
    for setter in WINDOW_OPTION_SETTERS {
        assert!(
            !ir.contains(setter),
            "omitted App() config key must not emit `{setter}`. IR:\n{ir}"
        );
    }
}

#[test]
fn text_options_object_routes_to_inline_style_not_reactive_id() {
    let ir = compile_ir(
        "text_inline_style_overload",
        vec![text_call(Expr::Object(vec![(
            "borderRadius".to_string(),
            Expr::Number(6.0),
        )]))],
    );

    assert!(
        ir.contains("call i64 @perry_ui_text_create("),
        "styled Text must use the regular one-string constructor; IR:\n{ir}"
    );
    assert!(
        ir.contains("call void @perry_ui_widget_set_corner_radius("),
        "styled Text must apply its inline-style setters; IR:\n{ir}"
    );
    assert!(
        !ir.contains("perry_ui_text_create_with_id"),
        "a style object must never be decoded as a reactive string id; IR:\n{ir}"
    );
}

#[test]
fn text_string_id_keeps_reactive_constructor_route() {
    let ir = compile_ir(
        "text_reactive_id_overload",
        vec![text_call(Expr::String("counter".to_string()))],
    );

    assert!(
        ir.contains("call i64 @perry_ui_text_create_with_id("),
        "Text(content, id) must keep registering its reactive id; IR:\n{ir}"
    );
    assert!(
        !ir.contains("call void @perry_ui_widget_set_corner_radius("),
        "a reactive string id must not be treated as an inline style; IR:\n{ir}"
    );
}
