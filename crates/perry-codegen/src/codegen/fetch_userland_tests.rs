//! A local typed as a fetch `Response` may hold a userland object (a
//! replaced global `fetch`): its Response members test the value before
//! taking the native FFI.

use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, ModuleInitKind, Param, Stmt};

fn ir_opts() -> CompileOptions {
    CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        ..CompileOptions::default()
    }
}

fn response_member_fn(id: u32, name: &str, member: Expr) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 10,
            name: "r".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(member), 0)],
        is_async: false,
        is_generator: false,
        is_strict: true,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
    }
}

fn native(module: &str, object: Expr, method: &str, args: Vec<Expr>) -> Expr {
    Expr::NativeMethodCall {
        module: module.to_string(),
        class_name: None,
        object: Some(Box::new(object)),
        method: method.to_string(),
        args,
        byte_offset: 0,
    }
}

fn module_with(functions: Vec<Function>) -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: "fetch_userland.ts".to_string(),
        imports: Vec::new(),
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions,
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        module_lexical_ids: Default::default(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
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
    }
}

fn function_body<'a>(ir: &'a str, name: &str) -> &'a str {
    let needle = format!("@{name}(");
    let start = ir
        .match_indices("define")
        .find(|(i, _)| {
            let line_end = ir[*i..].find('\n').map(|n| i + n).unwrap_or(ir.len());
            ir[*i..line_end].contains(&needle)
        })
        .map(|(i, _)| i)
        .unwrap_or_else(|| panic!("no define for @{name} in module IR"));
    let end = ir[start..].find("\n}").expect("unterminated function") + start;
    &ir[start..end]
}

#[test]
fn response_members_on_a_local_test_for_a_userland_object() {
    let headers = native("fetch", Expr::LocalGet(10), "headers", Vec::new());
    let clone = native("fetch", Expr::LocalGet(10), "clone", Vec::new());
    let ir = String::from_utf8(
        compile_module(
            &module_with(vec![
                response_member_fn(
                    1,
                    "json",
                    native("fetch", Expr::LocalGet(10), "json", Vec::new()),
                ),
                response_member_fn(
                    2,
                    "ok",
                    native("fetch", Expr::LocalGet(10), "ok", Vec::new()),
                ),
                response_member_fn(
                    3,
                    "header",
                    native("Headers", headers, "get", vec![Expr::String("x".into())]),
                ),
                response_member_fn(4, "clone_json", native("fetch", clone, "json", Vec::new())),
            ]),
            ir_opts(),
        )
        .unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    for (name, ffi) in [
        ("json", "js_fetch_response_json"),
        ("ok", "js_fetch_response_ok"),
        ("header", "js_headers_get"),
        ("clone_json", "js_fetch_response_json"),
    ] {
        let body = function_body(&ir, &format!("perry_fn_fetch_userland_ts__{name}"));
        assert!(
            body.contains("@js_fetch_is_userland_object("),
            "{name}: no userland test in\n{body}"
        );
        assert!(
            body.contains(&format!("@{ffi}(")),
            "{name}: native path lost"
        );
    }
}
