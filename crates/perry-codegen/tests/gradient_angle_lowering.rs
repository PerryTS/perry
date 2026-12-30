//! `gradient: { angle }` with an angle that is only known at run time: native targets
//! reduce it through `perry_ui_gradient_axis`, a page draws the exact angle.

use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, Stmt};

fn options(target: Option<&str>) -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: target.map(str::to_string),
        is_entry_module: false,
        non_entry_module_prefixes: Vec::new(),
        thread_literal_module_prefixes: Vec::new(),
        import_function_prefixes: Default::default(),
        import_function_ffi_aliases: Default::default(),
        import_function_origin_names: Default::default(),
        import_function_v8_specifiers: Default::default(),
        import_function_node_submodule: Default::default(),
        namespace_node_submodules: Default::default(),
        namespace_v8_specifiers: Default::default(),
        namespace_member_prefixes: Default::default(),
        namespace_source_prefixes: Default::default(),
        namespace_member_origin_names: Default::default(),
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
        imported_func_param_counts: Default::default(),
        imported_func_has_rest: Default::default(),
        imported_func_synthetic_arguments: Default::default(),
        imported_func_rest_and_arguments: Default::default(),
        imported_func_receivers: Default::default(),
        imported_func_return_types: Default::default(),
        imported_vars: Default::default(),
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        program_has_worker: false,
        program_has_thread_agents: false,
        needs_stdlib: false,
        program_is_synchronous: false,
        needs_ui: true,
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
        dynamic_import_path_to_prefix: Default::default(),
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

fn probe() -> Module {
    let stops = Expr::Array(
        vec![
            Expr::String("#ff0000".to_string()),
            Expr::String("#0000ff".to_string()),
        ],
        None,
    );
    let gradient = Expr::Object(vec![
        ("angle".to_string(), Expr::MathRandom),
        ("stops".to_string(), stops),
    ]);
    let text = Expr::NativeMethodCall {
        byte_offset: 0,
        module: "perry/ui".to_string(),
        class_name: None,
        object: None,
        method: "Text".to_string(),
        args: vec![
            Expr::String("x".to_string()),
            Expr::Object(vec![("gradient".to_string(), gradient)]),
        ],
    };
    let mut module = Module::new("gradient_angle_probe");
    module.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
        body: vec![Stmt::Expr(text)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }];
    module
}

fn ir(target: &str) -> String {
    String::from_utf8(compile_module(&probe(), options(Some(target))).unwrap()).unwrap()
}

#[test]
fn a_native_target_reduces_a_runtime_angle_and_keeps_the_direction_function() {
    let ir = ir("aarch64-apple-darwin");
    assert!(ir.contains("call double @perry_ui_gradient_axis("), "{ir}");
    assert!(
        ir.contains("call void @perry_ui_widget_set_background_gradient("),
        "{ir}"
    );
    assert!(
        !ir.contains("perry_ui_widget_set_background_gradient_angle"),
        "{ir}"
    );
    // The code splits into the direction (`frem`, the last argument of the call) and
    // the swap of the two stops (`fcmp oge` against 2.0 steering eight selects).
    let line = |needle: &str| {
        ir.lines()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("no `{needle}` in {ir}"))
    };
    let name = |l: &str| l.trim().split(' ').next().unwrap().to_string();
    let code = name(line("call double @perry_ui_gradient_axis("));
    let direction = name(line("frem double"));
    let compare = line("fcmp oge double");
    assert!(compare.ends_with(&format!("double {code}, 2.0")), "{ir}");
    let swap = name(compare);
    let selects: Vec<(String, String, String)> = ir
        .lines()
        .filter(|l| l.contains("select i1") && l.contains(", double "))
        .map(|l| {
            let (cond, rest) = l.split_once("select i1 ").unwrap();
            let mut it = rest.split(", double ");
            let (c, on_true, on_false) =
                (it.next().unwrap(), it.next().unwrap(), it.next().unwrap());
            assert_eq!(c, swap, "{ir}");
            (name(cond), on_true.to_string(), on_false.to_string())
        })
        .collect();
    assert_eq!(selects.len(), 8, "{ir}");
    // Stops #ff0000 and #0000ff, channels r, g, b, a: the start takes the second stop
    // when swapped, the end the first.
    let first = ["1.0", "0.0", "0.0", "1.0"];
    let second = ["0.0", "0.0", "1.0", "1.0"];
    for (channel, (start, end)) in selects.chunks(2).map(|p| (&p[0], &p[1])).enumerate() {
        assert_eq!(
            (start.1.as_str(), start.2.as_str()),
            (second[channel], first[channel]),
            "start, channel {channel}: {ir}"
        );
        assert_eq!(
            (end.1.as_str(), end.2.as_str()),
            (first[channel], second[channel]),
            "end, channel {channel}: {ir}"
        );
    }
    let call = line("call void @perry_ui_widget_set_background_gradient(");
    let args: Vec<&str> = call
        .split_once('(')
        .unwrap()
        .1
        .trim_end_matches(')')
        .split(", ")
        .map(|a| a.rsplit(' ').next().unwrap())
        .collect();
    let starts_then_ends: Vec<&str> = selects
        .iter()
        .step_by(2)
        .chain(selects.iter().skip(1).step_by(2))
        .map(|s| s.0.as_str())
        .collect();
    assert_eq!(&args[1..9], &starts_then_ends[..], "{ir}");
    assert_eq!(args[9], direction, "{ir}");
}

#[cfg(feature = "target-wasi")]
#[test]
fn a_page_gets_the_exact_angle() {
    let ir = ir("wasm32-wasip1");
    assert!(
        ir.contains("call void @perry_ui_widget_set_background_gradient_angle("),
        "{ir}"
    );
    assert!(!ir.contains("perry_ui_gradient_axis"), "{ir}");
}
