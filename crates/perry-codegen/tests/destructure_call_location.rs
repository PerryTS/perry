//! Regression test for #5247 (coverage gap): object destructuring of a
//! `null`/`undefined` source throws "Cannot convert undefined or null to
//! object" via the `requireObjectCoercible` runtime call. The throw must not render the
//! *stale* last-tracked call location (often in an unrelated module), so the
//! destructuring path marks its own line before the check.
//!
//! The HIR destructuring lowering carries the object-pattern's source byte
//! offset as a second literal argument to the `requireObjectCoercible` call;
//! under `--debug-symbols` codegen drops a line marker for it immediately before
//! `js_require_object_coercible` (CALLLOC1; it stored the location with
//! `js_set_call_location` before), so the thrown TypeError's `.stack` points at
//! the destructure.
//!
//! This asserts the codegen contract directly on the emitted LLVM IR: with a
//! debug-location context installed, the location call precedes the coercibility
//! check; with no `--debug-symbols` context, no location call is emitted (the
//! default build stays byte-identical / overhead-free).

use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::{Expr, Module, ModuleInitKind, Stmt};

fn base_opts() -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: None,
        is_entry_module: true,
        non_entry_module_prefixes: Vec::new(),
        thread_literal_module_prefixes: Vec::new(),
        nextjs_path_init_modules: Vec::new(),
        lazy_path_init_modules: Vec::new(),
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
        program_is_synchronous: false,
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

/// A module whose init evaluates `RequireObjectCoercible(undefined)` exactly as
/// the destructuring lowering emits it: a `__perry_runtime` NativeMethodCall
/// with the source `undefined` plus the object-pattern byte offset as a second
/// `Number` arg. Offset 8 sits on line 2 of the source below.
fn module_with_destructure_coercible() -> Module {
    let mut m = Module::new("destr.ts");
    m.init = vec![Stmt::Expr(Expr::NativeMethodCall {
        byte_offset: 0,
        module: "__perry_runtime".to_string(),
        class_name: None,
        object: None,
        method: "requireObjectCoercible".to_string(),
        // arg 0 = source value; arg 1 = object-pattern byte offset (1-based).
        // BytePos 8 → source index 7 ('a' on line 2) → line 2.
        args: vec![Expr::Undefined, Expr::Number(8.0)],
    })];
    m.init_kind = ModuleInitKind::Eager;
    m
}

#[test]
fn destructure_emits_call_location_before_coercible_check() {
    // CALLLOC1: on a target whose `Error` capture walks native frames nothing
    // is stored per call: the destructure's line marker precedes the check, so
    // the check's call instruction carries line 2 in the DWARF line table and
    // `.stack` reads it from the frame. A Windows program walks no frames and
    // stores the line.
    let marker = "; perrydbg 2 destr.ts";
    let store = "call void @js_set_call_location(";
    for (target, line, absent) in [
        ("x86_64-unknown-linux-gnu", marker, store),
        ("x86_64-pc-windows-msvc", store, "; perrydbg 2 "),
    ] {
        check_line_before_coercible(target, line, absent);
    }
}

fn check_line_before_coercible(target: &str, line: &str, absent: &str) {
    let mut opts = base_opts();
    opts.target = Some(target.to_string());
    opts.debug_locations = true;
    // "x();\nconst {a} = o;\n" — BytePos 8 lands on line 2.
    opts.module_source = Some("x();\nconst {a} = o;\n".to_string());

    let ir = String::from_utf8(compile_module(&module_with_destructure_coercible(), opts).unwrap())
        .expect("LLVM IR should be UTF-8");

    let at = ir
        .find(line)
        .unwrap_or_else(|| panic!("{target}: no `{line}` under --debug-symbols:\n{ir}"));
    let coercible = ir
        .find("call double @js_require_object_coercible")
        .expect("expected a js_require_object_coercible call in IR");
    assert!(
        at < coercible,
        "{target}: the line must precede js_require_object_coercible:\n{ir}"
    );
    assert!(!ir.contains(absent), "{target}: `{absent}` in\n{ir}");
}

#[test]
fn no_call_location_without_debug_symbols() {
    // Default build: debug_locations off → no per-destructure location call,
    // and the coercibility check is still emitted (behavior unchanged).
    let ir = String::from_utf8(
        compile_module(&module_with_destructure_coercible(), base_opts()).unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    assert!(
        ir.contains("call double @js_require_object_coercible"),
        "coercibility check must still be emitted by default:\n{ir}"
    );
    // `js_set_call_location` is always `declare`d in the runtime preamble; the
    // contract is that no CALL to it is emitted in the default build.
    assert!(
        !ir.contains("call void @js_set_call_location"),
        "no js_set_call_location CALL should be emitted without --debug-symbols:\n{ir}"
    );
}
