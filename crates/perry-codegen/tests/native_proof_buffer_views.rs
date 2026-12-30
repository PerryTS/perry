// The `native_proof_*` integration tests share one hand-written HIR builder
// toolkit, and each file drives a different subset of it. Per-file pruning
// would make the next test in this family re-add the builder it needs, so the
// toolkit stays whole.
//
// LOWERING (#7493): one test here — `loop_length_bound_does_not_prove_
// multibyte_buffer_read_inbounds` — pins `NativeRootsPin::native()`. It proves
// the absence of a native buffer GEP with a module-wide
// `!ir.contains("getelementptr inbounds i8")`, and the shadow-stack lowering's
// own inline slot addressing emits that instruction for unrelated reasons, so
// under that lowering it reports a proof leak that is not there. Same shape,
// same reasoning and the same durable fix as the `invalidation` module: #7505.
#![allow(dead_code)]

use perry_codegen::testing::NativeRootsPin;
use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::{FunctionType, ObjectType, PropertyInfo, Type};
use perry_hir::{
    BinaryOp, Class, ClassField, CompareOp, Expr, Function, Module, Param, Stmt, UpdateOp,
};

#[path = "native_proof_support/mod.rs"]
mod native_proof_support;
use native_proof_support::{
    NativeRepsEnv, artifact_env_lock, artifact_for_module, assert_no_native_buffer_element_access,
    probe_body,
};

#[path = "native_proof_buffer_views/runtime_fallback.rs"]
mod runtime_fallback;

#[path = "native_proof_buffer_views/pointer_lifetime.rs"]
mod pointer_lifetime;

#[path = "native_proof_buffer_views/prototype_guard.rs"]
mod prototype_guard;

#[path = "native_proof_buffer_views/equals.rs"]
mod equals;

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
    module_with_classes_and_params(name, Vec::new(), Vec::new(), Type::Number, body)
}

fn module_with_classes_and_params(
    name: &str,
    classes: Vec<Class>,
    params: Vec<Param>,
    return_type: Type,
    body: Vec<Stmt>,
) -> Module {
    let mut module = Module::new(name);
    module.classes = classes;
    module.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params,
        return_type,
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
    }];
    module
}

fn compile_ir(name: &str, body: Vec<Stmt>) -> String {
    compile_ir_for_module_with_opts(module(name, body), empty_opts())
}

fn compile_ir_with_opts(name: &str, body: Vec<Stmt>, opts: CompileOptions) -> String {
    compile_ir_for_module_with_opts(module(name, body), opts)
}

fn compile_ir_for_module_with_opts(module: Module, opts: CompileOptions) -> String {
    String::from_utf8(compile_module(&module, opts).unwrap()).unwrap()
}

fn compile_artifact_json(name: &str, body: Vec<Stmt>) -> serde_json::Value {
    compile_artifact_json_for_module(module(name, body))
}

fn compile_artifact_json_for_module(module: Module) -> serde_json::Value {
    compile_artifact_json_for_module_with_opts(module, empty_opts())
}

fn compile_artifact_json_for_module_with_opts(
    module: Module,
    opts: CompileOptions,
) -> serde_json::Value {
    let name = module.name.clone();
    let _guard = artifact_env_lock();
    let dir = std::env::temp_dir().join(format!(
        "perry_native_reps_test_{}_{}",
        std::process::id(),
        name.replace(|c: char| !c.is_ascii_alphanumeric(), "_")
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let compile_result = {
        // Restored before any fallible step below, and on an unwind out of
        // `compile_module` itself.
        let _env = NativeRepsEnv::install(&dir, false);
        compile_module(&module, opts)
    };

    compile_result.unwrap();
    artifact_for_module(&dir, &name)
}

fn assert_typed_array_get_fallback_reason(artifact: &serde_json::Value, reason: &str) {
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "TypedArrayGet"
                && record["consumer"] == "TypedArrayGet.slow_path"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == reason
                && record["fallback_reason"] == reason
        }),
        "expected typed-array get fallback reason {reason}:\n{artifact:#}"
    );
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "TypedArrayGet" && record["access_mode"] == "unchecked_native"
        }),
        "final typed-array get must not use unchecked native access:\n{artifact:#}"
    );
}

fn param(id: u32, name: &str, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn class_field(name: &str, ty: Type) -> ClassField {
    ClassField {
        byte_offset: 0,
        origin: perry_hir::ClassFieldOrigin::Definition,
        name: name.to_string(),
        key_expr: None,
        ty,
        init: None,
        is_private: false,
        is_readonly: false,
        decorators: Vec::new(),
    }
}

fn class(id: u32, name: &str, fields: Vec<ClassField>) -> Class {
    Class {
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields,
        constructor: None,
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        computed_members: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

fn local(id: u32) -> Expr {
    Expr::LocalGet(id)
}

fn int(value: i64) -> Expr {
    Expr::Integer(value)
}

fn number(value: f64) -> Expr {
    Expr::Number(value)
}

fn prop(ty: Type) -> PropertyInfo {
    PropertyInfo {
        ty,
        optional: false,
        readonly: false,
    }
}

fn pod_type(fields: &[(&str, Type)]) -> Type {
    let mut properties = std::collections::HashMap::new();
    let mut property_order = Vec::new();
    for (name, ty) in fields {
        properties.insert((*name).to_string(), prop(ty.clone()));
        property_order.push((*name).to_string());
    }
    Type::Generic {
        base: "PerryPod".to_string(),
        type_args: vec![Type::Object(ObjectType {
            name: None,
            properties,
            property_order: Some(property_order),
            index_signature: None,
        })],
    }
}

fn pod_let(id: u32, name: &str, ty: Type, fields: Vec<(&str, Expr)>) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        mutable: true,
        init: Some(Expr::Object(
            fields
                .into_iter()
                .map(|(name, value)| (name.to_string(), value))
                .collect(),
        )),
    }
}

fn number_let(id: u32, name: &str, mutable: bool, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Number,
        mutable,
        init: Some(init),
    }
}

fn buffer_let(id: u32, name: &str, size: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Named("Buffer".to_string()),
        mutable: false,
        init: Some(Expr::BufferAlloc {
            size: Box::new(size),
            fill: None,
            encoding: None,
        }),
    }
}

fn typed_array_let(id: u32, name: &str, class_name: &str, kind: u8, length: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Named(class_name.to_string()),
        mutable: false,
        init: Some(Expr::TypedArrayNew {
            kind,
            arg: Some(Box::new(length)),
        }),
    }
}

fn native_arena_owner_let(id: u32, name: &str, byte_length: Expr, mutable: bool) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        mutable,
        init: Some(Expr::NativeArenaAlloc(Box::new(byte_length))),
    }
}

fn native_arena_view_let(
    id: u32,
    name: &str,
    owner_id: u32,
    class_name: &str,
    kind: u8,
    byte_offset: Expr,
    length: Expr,
) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Named(class_name.to_string()),
        mutable: false,
        init: Some(Expr::NativeArenaView {
            owner: Box::new(local(owner_id)),
            kind,
            byte_offset: Box::new(byte_offset),
            length: Box::new(length),
        }),
    }
}

fn native_arena_owner_alias_let(id: u32, name: &str, owner_id: u32, mutable: bool) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        mutable,
        init: Some(local(owner_id)),
    }
}

fn runtime_condition(cond_id: u32) -> Expr {
    Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Ne,
        left: Box::new(local(cond_id)),
        right: Box::new(int(0)),
    }
}

fn closure_type(return_type: Type) -> Type {
    Type::Function(FunctionType {
        params: Vec::new(),
        return_type: Box::new(return_type),
        is_async: false,
        is_generator: false,
    })
}

fn number_array_let(id: u32, name: &str, values: Vec<i64>) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Array(Box::new(Type::Number)),
        mutable: true,
        init: Some(Expr::Array(values.into_iter().map(int).collect(), None)),
    }
}

fn bit_or_zero(value: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitOr,
        left: Box::new(value),
        right: Box::new(int(0)),
    }
}

fn div(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Div,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn length(local_id: u32) -> Expr {
    Expr::PropertyGet {
        byte_end: 0,
        byte_offset: 0,
        object: Box::new(local(local_id)),
        property: "length".to_string(),
    }
}

fn buffer_set(buffer_id: u32, index: Expr) -> Stmt {
    Stmt::Expr(Expr::BufferIndexSet {
        element_offset: 0,
        buffer: Box::new(local(buffer_id)),
        index: Box::new(index),
        value: Box::new(int(1)),
    })
}

/// The callee-read offset of a Buffer reader site the tests compile as
/// proven: a whole-program solve gives such a site (a `Buffer.alloc`
/// receiver, no write onto `Buffer.prototype`) the NativeMember verdict
/// (perry-wpfacts `native_member` tests), and the driver passes it to the
/// module as `ElisionFacts::native_member_calls`. perry-codegen runs no
/// solve, so the tests pass that verdict the way the driver does.
const PROVEN_SITE: u32 = 41;

fn proven_opts() -> CompileOptions {
    let elision = perry_codegen::ElisionFacts {
        native_member_calls: [PROVEN_SITE].into_iter().collect(),
        ..Default::default()
    };
    CompileOptions {
        program_facts: perry_codegen::ProgramFactsView {
            elision: std::sync::Arc::new(elision),
            ..Default::default()
        },
        ..empty_opts()
    }
}

/// A Buffer reader call at [`PROVEN_SITE`].
fn proven_buffer_read(buffer_id: u32, method: &str, index: Expr) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: PROVEN_SITE,
            object: Box::new(local(buffer_id)),
            property: method.to_string(),
        }),
        args: vec![index],
        type_args: Vec::new(),
        byte_offset: PROVEN_SITE,
        callee_text: None,
    }
}

fn proven_ir(name: &str, body: Vec<Stmt>) -> String {
    compile_ir_with_opts(name, body, proven_opts())
}

fn proven_artifact_json(name: &str, body: Vec<Stmt>) -> serde_json::Value {
    compile_artifact_json_for_module_with_opts(module(name, body), proven_opts())
}

fn buffer_read(buffer_id: u32, method: &str, index: Expr) -> Expr {
    call(
        Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: Box::new(local(buffer_id)),
            property: method.to_string(),
        },
        vec![index],
    )
}

fn index_get(object_id: u32, index: Expr) -> Expr {
    Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(local(object_id)),
        index: Box::new(index),
    }
}

fn call(callee: Expr, args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(callee),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}

fn native_module_call(module: &str, method: &str, args: Vec<Expr>) -> Expr {
    Expr::NativeMethodCall {
        byte_offset: 0,
        module: module.to_string(),
        class_name: None,
        object: None,
        method: method.to_string(),
        args,
    }
}

fn extern_call(name: &str, args: Vec<Expr>, return_type: Type) -> Expr {
    let param_types = args.iter().map(|_| Type::Number).collect();
    call(
        Expr::ExternFuncRef {
            name: name.to_string(),
            param_types,
            return_type,
        },
        args,
    )
}

fn extern_func_ref(name: &str, return_type: Type) -> Expr {
    Expr::ExternFuncRef {
        name: name.to_string(),
        param_types: Vec::new(),
        return_type,
    }
}

fn native_library_opts(functions: Vec<(&str, Vec<&str>, &str)>) -> CompileOptions {
    let mut opts = empty_opts();
    opts.native_library_functions = functions
        .into_iter()
        .map(|(name, params, ret)| {
            (
                name.to_string(),
                params
                    .into_iter()
                    .map(|param| perry_api_manifest::NativeAbiType::parse_str(param).unwrap())
                    .collect(),
                perry_api_manifest::NativeAbiType::parse_str(ret).unwrap(),
            )
        })
        .collect();
    opts
}

fn array_set(array_id: u32, index: Expr, value: Expr) -> Stmt {
    Stmt::Expr(Expr::IndexSet {
        object: Box::new(local(array_id)),
        index: Box::new(index),
        value: Box::new(value),
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
    })
}

fn increment(id: u32) -> Expr {
    Expr::Update {
        id,
        op: UpdateOp::Increment,
        prefix: false,
    }
}

fn decrement(id: u32) -> Expr {
    Expr::Update {
        id,
        op: UpdateOp::Decrement,
        prefix: false,
    }
}

fn for_loop_with_start_and_update(
    counter_id: u32,
    start: Expr,
    bound: Expr,
    update: Option<Expr>,
    body: Vec<Stmt>,
) -> Stmt {
    for_loop_with_op_start_and_update(counter_id, start, CompareOp::Lt, bound, update, body)
}

fn for_loop_with_op_start_and_update(
    counter_id: u32,
    start: Expr,
    op: CompareOp,
    bound: Expr,
    update: Option<Expr>,
    body: Vec<Stmt>,
) -> Stmt {
    Stmt::For {
        init: Some(Box::new(number_let(counter_id, "i", true, start))),
        condition: Some(Expr::Compare {
            byte_offset: 0,
            op,
            left: Box::new(local(counter_id)),
            right: Box::new(bound),
        }),
        update,
        body,
    }
}

fn for_loop(counter_id: u32, bound: Expr, body: Vec<Stmt>) -> Stmt {
    for_loop_with_start_and_update(counter_id, int(0), bound, Some(increment(counter_id)), body)
}

// `assert_buffer_store_uses_dynamic_fallback` lives in `native_proof_support` (#7505),
// where the one reader both suites share cannot drift between them.

#[test]
fn artifact_records_buffer_read_u32_and_unsigned_materialization() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: PROVEN_SITE,
                    object: Box::new(local(1)),
                    property: "readUInt32BE".to_string(),
                }),
                args: vec![int(0)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ];

    let artifact = proven_artifact_json("artifact_buffer_read_u32.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "BufferNumericRead"
                && record["consumer"] == "BufferNumericRead.native_u32"
                && record["native_rep_name"] == "u32"
                && record["llvm_ty"] == "i32"
                && record["native_value_state"] == "region_local"
                && record["buffer_view_pointer_state"]["state"] == "stable"
        }),
        "expected region-local u32 buffer numeric read record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_js_value"
                && record["native_value_state"] == "materialized"
                && record["native_abi_transition"]["from_native_rep"] == "u32"
                && record["native_abi_transition"]["to_native_rep"] == "js_value"
                && record["native_abi_transition"]["op"] == "unsigned_int_to_float"
                && record["native_abi_transition"]["lossy"] == false
        }),
        "expected unsigned u32 JS materialization record:\n{artifact:#}"
    );
    assert!(
        artifact["summary"]["native_abi_transition_count"]
            .as_u64()
            .is_some_and(|count| count >= 1)
            && artifact["summary"]["native_abi_transition_op_counts"]["unsigned_int_to_float"]
                .as_u64()
                .is_some_and(|count| count >= 1),
        "expected transition summary counts for unsigned materialization:\n{artifact:#}"
    );
}

/// `i < buf.length` proves a ONE-byte access; a `readUInt32BE` at the same
/// index reads four. The four-byte read must therefore stay checked.
///
/// LOWERING (#7505): unpinned. A module-wide `!ir.contains("getelementptr inbounds i8")`
/// would be satisfied by the shadow-stack lowering's own inline slot addressing for
/// reasons unrelated to any buffer, so this asks: is there an `inbounds` GEP off this
/// function's Buffer DATA slot? Asserted under both lowerings, and the
/// reader's ability to answer "yes" is proved in
/// `native_proof_regressions::invalidation::the_native_buffer_gep_detector_fires_on_a_proven_store`
/// plus this file's own `native_proof_support` self-tests.
#[test]
fn loop_length_bound_does_not_prove_multibyte_buffer_read_inbounds() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        for_loop(
            2,
            length(1),
            vec![Stmt::Expr(call(
                Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "readUInt32BE".to_string(),
                },
                vec![local(2)],
            ))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    for (pin_native, name) in [
        (true, "loop_bound_multibyte_buffer_read.ts"),
        (false, "loop_bound_multibyte_buffer_read_shadow.ts"),
    ] {
        let ir = {
            let _pin = if pin_native {
                NativeRootsPin::native()
            } else {
                NativeRootsPin::shadow()
            };
            compile_ir(name, body.clone())
        };
        assert_no_native_buffer_element_access(
            probe_body(&ir),
            "`i < buf.length` only proves a ONE-byte Buffer access; a \
             four-byte read must not consume it",
        );
    }

    let artifact = compile_artifact_json("artifact_loop_bound_multibyte_buffer_read.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "BufferNumericRead"
                && record["consumer"] == "BufferNumericRead.native_u32"
        }),
        "multi-byte Buffer read must not consume a one-byte loop proof:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_buffer_read_double_as_f64() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: PROVEN_SITE,
                    object: Box::new(local(1)),
                    property: "readDoubleLE".to_string(),
                }),
                args: vec![int(0)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ];

    let artifact = proven_artifact_json("artifact_buffer_read_double.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "BufferNumericRead"
                && record["consumer"] == "BufferNumericRead.native_f64"
                && record["native_rep_name"] == "f64"
                && record["llvm_ty"] == "double"
                && record["native_value_state"] == "region_local"
        }),
        "expected region-local f64 buffer numeric read record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_js_value"
                && record["native_abi_transition"]["from_native_rep"] == "f64"
                && record["native_abi_transition"]["op"] == "none"
                && record["native_abi_transition"]["lossy"] == false
        }),
        "expected no-op f64 JS materialization record:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_buffer_read_float_as_f32_and_float_extend_materialization() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        Stmt::Return(
            Some(call(
                Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: PROVEN_SITE,
                    object: Box::new(local(1)),
                    property: "readFloatLE".to_string(),
                },
                vec![int(0)],
            )),
            0,
        ),
    ];

    let artifact = proven_artifact_json("artifact_buffer_read_f32.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "BufferNumericRead"
                && record["consumer"] == "BufferNumericRead.native_f32"
                && record["native_rep_name"] == "f32"
                && record["llvm_ty"] == "float"
                && record["native_value_state"] == "region_local"
        }),
        "expected region-local f32 buffer numeric read record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_js_value"
                && record["native_value_state"] == "materialized"
                && record["native_abi_transition"]["from_native_rep"] == "f32"
                && record["native_abi_transition"]["to_native_rep"] == "js_value"
                && record["native_abi_transition"]["op"] == "float_extend"
                && record["native_abi_transition"]["lossy"] == false
        }),
        "expected explicit f32->double materialization record:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_width_aware_buffer_numeric_read_facts() {
    let reads = [
        ("readUInt16BE", 2, "big", false, false, "u32"),
        ("readUInt16LE", 2, "little", false, false, "u32"),
        ("readUInt32BE", 4, "big", false, false, "u32"),
        ("readUInt32LE", 4, "little", false, false, "u32"),
        ("readInt16BE", 2, "big", true, false, "i32"),
        ("readInt16LE", 2, "little", true, false, "i32"),
        ("readInt32BE", 4, "big", true, false, "i32"),
        ("readInt32LE", 4, "little", true, false, "i32"),
        ("readFloatBE", 4, "big", false, true, "f32"),
        ("readFloatLE", 4, "little", false, true, "f32"),
        ("readDoubleBE", 8, "big", false, true, "f64"),
        ("readDoubleLE", 8, "little", false, true, "f64"),
    ];
    let mut body = vec![buffer_let(1, "buf", int(16))];
    for (method, ..) in reads {
        body.push(Stmt::Expr(proven_buffer_read(1, method, int(0))));
    }
    body.push(Stmt::Return(Some(int(0)), 0));

    let artifact = proven_artifact_json("artifact_width_aware_buffer_reads.ts", body);
    let records = artifact["records"].as_array().unwrap();
    for (method, width, endian, signed, floating, native_rep) in reads {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == "BufferNumericRead"
                    && record["native_rep_name"] == native_rep
                    && record["buffer_access"]["access_width_bytes"] == width
                    && record["buffer_access"]["bounds_width_units"] == width
                    && record["buffer_access"]["index_unit"] == "byte"
                    && record["buffer_access"]["element_width_bytes"] == 1
                    && record["buffer_access"]["endian"] == endian
                    && record["buffer_access"]["signed"] == signed
                    && record["buffer_access"]["floating"] == floating
                    && record["notes"].as_array().is_some_and(|notes| {
                        notes.iter().any(|note| {
                            note.as_str()
                                .is_some_and(|note| note == format!("method={method}"))
                        })
                    })
            }),
            "expected structured buffer_access facts for {method}:\n{artifact:#}"
        );
    }
}

#[test]
fn loop_bound_by_buffer_length_only_does_not_prove_wide_read() {
    let body = vec![
        buffer_let(1, "buf", int(16)),
        for_loop(
            2,
            length(1),
            vec![Stmt::Expr(buffer_read(1, "readUInt32BE", local(2)))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let artifact = compile_artifact_json("artifact_wide_read_needs_width_guard.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "BufferNumericRead"
                && record["consumer"] == "BufferNumericRead.native_u32"
                && record["buffer_access"]["access_width_bytes"] == 4
        }),
        "i < buf.length must not prove a 4-byte Buffer read:\n{artifact:#}"
    );
}

#[test]
fn explicit_width_guard_proves_wide_buffer_read() {
    let body = vec![
        buffer_let(1, "buf", int(16)),
        Stmt::For {
            init: Some(Box::new(number_let(2, "i", true, int(0)))),
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Le,
                left: Box::new(add(local(2), int(4))),
                right: Box::new(length(1)),
            }),
            update: Some(increment(2)),
            body: vec![Stmt::Expr(proven_buffer_read(1, "readUInt32BE", local(2)))],
        },
        Stmt::Return(Some(int(0)), 0),
    ];

    let artifact = proven_artifact_json("artifact_width_guard_buffer_read.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "BufferNumericRead"
                && record["consumer"] == "BufferNumericRead.native_u32"
                && record["bounds_state"]["proven"]["proof"] == "loop_guard"
                && record["buffer_access"]["access_width_bytes"] == 4
                && record["buffer_access"]["bounds_width_units"] == 4
        }),
        "expected i + 4 <= buf.length to prove a 4-byte native read:\n{artifact:#}"
    );
}

#[test]
fn proven_buffer_and_typed_array_reads_are_numeric_operands() {
    let body = vec![
        buffer_let(1, "buf", int(16)),
        number_let(2, "sum", true, int(0)),
        Stmt::For {
            init: Some(Box::new(number_let(3, "i", true, int(0)))),
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Le,
                left: Box::new(add(local(3), int(4))),
                right: Box::new(length(1)),
            }),
            update: Some(increment(3)),
            body: vec![Stmt::Expr(Expr::LocalSet(
                2,
                Box::new(add(
                    local(2),
                    proven_buffer_read(1, "readUInt32BE", local(3)),
                )),
            ))],
        },
        typed_array_let(
            4,
            "u16",
            "Uint16Array",
            perry_hir::TYPED_ARRAY_KIND_UINT16,
            int(8),
        ),
        for_loop(
            5,
            int(8),
            vec![Stmt::Expr(Expr::LocalSet(
                2,
                Box::new(add(local(2), index_get(4, local(5)))),
            ))],
        ),
        Stmt::Return(Some(local(2)), 0),
    ];

    let ir = proven_ir("numeric_buffer_typed_array_operands.ts", body);
    assert!(
        !ir.contains("call double @js_number_coerce"),
        "proven native numeric reads should not force JS number coercion:\n{ir}"
    );
    assert!(
        ir.contains("load i32, ptr") && ir.contains("align 1"),
        "byte-offset Buffer numeric reads must use unaligned-safe loads:\n{ir}"
    );
}

/// Spectral-norm's `u[j]` in `A(i, j) * u[j]`, `j < n` with `n` unrelated to
/// the view's length: the index is exact i32 but not proven in bounds, so the
/// read takes the proven-view CHECKED load, whose out-of-bounds arm yields the
/// `undefined` box. As a `*` operand that box must become NaN, and it did —
/// through a `js_number_coerce` call on EVERY element (12-17% of the program).
/// The only non-Number the load can yield is `undefined`, so the conversion is
/// one compare + select.
#[test]
fn unproven_bounds_typed_array_read_is_a_numeric_operand_without_a_call() {
    let body = vec![
        typed_array_let(
            1,
            "u",
            "Float64Array",
            perry_hir::TYPED_ARRAY_KIND_FLOAT64,
            int(8),
        ),
        number_let(2, "n", true, int(20)),
        number_let(3, "t", true, int(0)),
        for_loop(
            4,
            local(2),
            vec![Stmt::Expr(Expr::LocalSet(
                3,
                Box::new(add(
                    local(3),
                    Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Mul,
                        left: Box::new(number(0.5)),
                        right: Box::new(index_get(1, local(4))),
                    },
                )),
            ))],
        ),
        Stmt::Return(Some(local(3)), 0),
    ];

    let ir = compile_ir("unproven_bounds_typed_array_operand.ts", body);
    assert!(
        ir.contains("pview.get.load"),
        "the read must take the proven-view checked load (control):\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_number_coerce"),
        "the checked load's undefined arm needs no per-element coerce call:\n{ir}"
    );
    assert!(
        ir.contains("icmp eq i64") && ir.contains("0x7FF8000000000000"),
        "undefined must become NaN inline:\n{ir}"
    );
}

#[test]
fn artifact_records_tracked_typed_array_native_reads() {
    let arrays = [
        (
            1,
            "u16",
            "Uint16Array",
            perry_hir::TYPED_ARRAY_KIND_UINT16,
            "u32",
            2,
            false,
            false,
        ),
        (
            3,
            "i32s",
            "Int32Array",
            perry_hir::TYPED_ARRAY_KIND_INT32,
            "i32",
            4,
            true,
            false,
        ),
        (
            5,
            "u32s",
            "Uint32Array",
            perry_hir::TYPED_ARRAY_KIND_UINT32,
            "u32",
            4,
            false,
            false,
        ),
        (
            7,
            "f32s",
            "Float32Array",
            perry_hir::TYPED_ARRAY_KIND_FLOAT32,
            "f32",
            4,
            false,
            true,
        ),
        (
            9,
            "f64s",
            "Float64Array",
            perry_hir::TYPED_ARRAY_KIND_FLOAT64,
            "f64",
            8,
            false,
            true,
        ),
    ];
    let mut body = Vec::new();
    for (array_id, name, class_name, kind, ..) in arrays {
        body.push(typed_array_let(array_id, name, class_name, kind, int(8)));
        body.push(for_loop(
            array_id + 1,
            int(8),
            vec![Stmt::Expr(index_get(array_id, local(array_id + 1)))],
        ));
    }
    body.push(Stmt::Return(Some(int(0)), 0));

    let artifact = compile_artifact_json("artifact_tracked_typed_array_reads.ts", body);
    let records = artifact["records"].as_array().unwrap();
    for (_, name, _, _, native_rep, width, signed, floating) in arrays {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == "TypedArrayGet"
                    && record["native_rep_name"] == native_rep
                    && record["access_mode"] == "unchecked_native"
                    && record["buffer_access"]["index_unit"] == "element"
                    && record["buffer_access"]["access_width_bytes"] == width
                    && record["buffer_access"]["element_width_bytes"] == width
                    && record["buffer_access"]["bounds_width_units"] == 1
                    && record["buffer_access"]["signed"] == signed
                    && record["buffer_access"]["floating"] == floating
            }),
            "expected native typed-array read record for {name}:\n{artifact:#}"
        );
    }
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_js_value"
                && record["materialization_reason"] == "runtime_api"
        }) && !records.iter().any(|record| {
            record["consumer"] == "materialize_js_value"
                && record["materialization_reason"] == "unknown_bounds"
        }),
        "proven typed-array loads should materialize at a JSValue boundary, not as an unknown-bounds hazard:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_native_owned_typed_array_facts() {
    let body = vec![
        native_arena_owner_let(1, "owner", int(64), false),
        native_arena_view_let(
            2,
            "view",
            1,
            "Float64Array",
            perry_hir::TYPED_ARRAY_KIND_FLOAT64,
            int(0),
            int(8),
        ),
        for_loop(
            3,
            int(8),
            vec![array_set(2, local(3), add(local(3), number(0.5)))],
        ),
        for_loop(4, int(8), vec![Stmt::Expr(index_get(2, local(4)))]),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("native_owned_typed_array_fast_path.ts", body.clone());
    assert!(
        !ir.contains("call double @js_typed_array_get")
            && !ir.contains("call void @js_typed_array_set"),
        "native-owned typed-array hot loops should avoid typed-array runtime get/set:\n{ir}"
    );

    let artifact = compile_artifact_json("artifact_native_owned_typed_array.ts", body);
    let records = artifact["records"].as_array().unwrap();
    let native_record = records.iter().find(|record| {
        record["expr_kind"] == "TypedArrayGet"
            && record["consumer"] == "TypedArrayGet.native_f64"
            && record["access_mode"] == "unchecked_native"
            && !record["native_owned_view"].is_null()
    });
    let Some(record) = native_record else {
        panic!("expected native-owned f64 typed-array get record:\n{artifact:#}");
    };
    assert_eq!(record["native_owned_view"]["owner_local_id"], 1);
    assert_eq!(record["native_owned_view"]["owner_root_state"], "rooted");
    assert_eq!(record["native_owned_view"]["disposed_state"], "alive");
    assert_eq!(record["native_owned_view"]["byte_offset"], 0);
    assert_eq!(record["native_owned_view"]["byte_length"], 64);
    assert_eq!(record["native_owned_view"]["element_width_bytes"], 8);
    assert_eq!(record["native_owned_view"]["pointer_free_backing"], true);
    assert_eq!(record["alias_state"], "no_alias_proven");
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "TypedArraySet"
                && record["consumer"] == "f64_store"
                && record["access_mode"] == "unchecked_native"
                && record["alias_state"] == "no_alias_proven"
                && !record["native_owned_view"].is_null()
        }),
        "expected native-owned f64 typed-array store record:\n{artifact:#}"
    );
    // Each access records its view and its element: the store once, the read
    // once in each copy of its loop (generic and poll-free).
    assert_eq!(artifact["summary"]["native_owned_view_count"], 2 * (1 + 2));
}

#[test]
fn native_owned_view_identity_keeps_numeric_add_on_the_native_path() {
    let layout_ty = pod_type(&[("value", Type::Named("PerryU32".to_string()))]);
    let body = vec![
        native_arena_owner_let(1, "owner", int(64), false),
        native_arena_view_let(
            2,
            "view",
            1,
            "Float64Array",
            perry_hir::TYPED_ARRAY_KIND_FLOAT64,
            int(0),
            int(8),
        ),
        number_let(
            5,
            "layoutIndex",
            false,
            Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Div,
                left: Box::new(Expr::PodLayoutSizeOf {
                    ty: layout_ty.clone(),
                }),
                right: Box::new(Expr::PodLayoutSizeOf { ty: layout_ty }),
            },
        ),
        number_let(
            3,
            "sum",
            true,
            add(index_get(2, local(5)), index_get(2, int(1))),
        ),
        for_loop(
            4,
            int(8),
            vec![Stmt::Expr(Expr::LocalSet(
                3,
                Box::new(add(local(3), index_get(2, local(4)))),
            ))],
        ),
        Stmt::Expr(Expr::NativeArenaDispose(Box::new(local(1)))),
        Stmt::Return(Some(local(3)), 0),
    ];

    let ir = compile_ir("native_owned_view_numeric_add.ts", body);
    assert!(
        !ir.contains("call double @js_dynamic_string_or_number_add")
            && !ir.contains("call double @js_number_coerce"),
        "a compiler-owned typed view is a runtime type proof, not an erasable annotation:\n{ir}"
    );
}

#[test]
fn bigint_typed_view_addition_keeps_dynamic_bigint_dispatch() {
    for (class_name, kind) in [
        ("BigInt64Array", perry_hir::TYPED_ARRAY_KIND_BIGINT64),
        ("BigUint64Array", perry_hir::TYPED_ARRAY_KIND_BIGUINT64),
    ] {
        let module = module_with_classes_and_params(
            &format!("{}_addition.ts", class_name.to_ascii_lowercase()),
            Vec::new(),
            Vec::new(),
            Type::Any,
            vec![
                typed_array_let(1, "view", class_name, kind, int(1)),
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "sum".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(add(index_get(1, int(0)), int(1))),
                },
                Stmt::Return(Some(local(2)), 0),
            ],
        );
        let ir = compile_ir_for_module_with_opts(module, empty_opts());
        assert!(
            ir.contains("call double @js_dynamic_string_or_number_add"),
            "{class_name} indexed reads are BigInt values and must preserve mixed-addition TypeError semantics:\n{ir}"
        );
    }
}

#[test]
fn native_owned_typed_array_owner_alias_dispose_invalidates_views() {
    let dispose_through_alias = compile_artifact_json(
        "artifact_native_owned_dispose_through_alias.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            native_arena_owner_alias_let(3, "alias", 1, false),
            Stmt::Expr(Expr::NativeArenaDispose(Box::new(local(3)))),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert!(
        dispose_through_alias["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|record| {
                record["expr_kind"] == "TypedArrayGet"
                    && record["consumer"] == "TypedArrayGet.slow_path"
                    && record["access_mode"] == "dynamic_fallback"
                    && record["materialization_reason"] == "use_after_dispose"
                    && record["fallback_reason"] == "use_after_dispose"
            }),
        "expected dispose-through-alias to invalidate the native-owned view:\n{dispose_through_alias:#}"
    );

    let view_through_alias = compile_artifact_json(
        "artifact_native_owned_view_through_alias_dispose_owner.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_owner_alias_let(3, "alias", 1, false),
            native_arena_view_let(
                2,
                "view",
                3,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            Stmt::Expr(Expr::NativeArenaDispose(Box::new(local(1)))),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert!(
        view_through_alias["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|record| {
                record["expr_kind"] == "TypedArrayGet"
                    && record["consumer"] == "TypedArrayGet.slow_path"
                    && record["access_mode"] == "dynamic_fallback"
                    && record["materialization_reason"] == "use_after_dispose"
                    && record["fallback_reason"] == "use_after_dispose"
            }),
        "expected aliased owner view to share dispose invalidation with the owner:\n{view_through_alias:#}"
    );

    let reassigned_alias = compile_artifact_json(
        "artifact_native_owned_reassigned_alias_not_stale.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            native_arena_owner_alias_let(3, "alias", 1, true),
            Stmt::Expr(Expr::LocalSet(3, Box::new(int(0)))),
            Stmt::Expr(Expr::NativeArenaDispose(Box::new(local(3)))),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    let records = reassigned_alias["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "TypedArrayGet"
                && record["materialization_reason"] == "use_after_dispose"
        }),
        "reassigned owner alias should not keep a stale dispose link to the old owner:\n{reassigned_alias:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "TypedArrayGet"
                && record["consumer"] == "TypedArrayGet.native_f64"
                && record["access_mode"] == "unchecked_native"
        }),
        "live owner view should remain eligible for the unchecked native path:\n{reassigned_alias:#}"
    );
}

#[test]
fn native_owned_conditional_owner_alias_reassignment_invalidates_views() {
    let artifact = compile_artifact_json_for_module(module_with_classes_and_params(
        "artifact_native_owned_conditional_alias_reassignment.ts",
        Vec::new(),
        vec![param(10, "cond", Type::Number)],
        Type::Number,
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            native_arena_owner_alias_let(3, "alias", 1, true),
            native_arena_owner_let(4, "other", int(64), false),
            Stmt::If {
                condition: runtime_condition(10),
                then_branch: vec![Stmt::Expr(Expr::LocalSet(3, Box::new(local(4))))],
                else_branch: None,
            },
            Stmt::Expr(Expr::NativeArenaDispose(Box::new(local(3)))),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    ));
    assert_typed_array_get_fallback_reason(&artifact, "use_after_dispose");
}

#[test]
fn native_owned_branch_local_owner_alias_removal_invalidates_views() {
    let artifact = compile_artifact_json_for_module(module_with_classes_and_params(
        "artifact_native_owned_branch_local_alias_removal.ts",
        Vec::new(),
        vec![param(10, "cond", Type::Number)],
        Type::Number,
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            native_arena_owner_alias_let(3, "alias", 1, true),
            Stmt::If {
                condition: runtime_condition(10),
                then_branch: vec![Stmt::Expr(Expr::LocalSet(3, Box::new(int(0))))],
                else_branch: None,
            },
            Stmt::Expr(Expr::NativeArenaDispose(Box::new(local(3)))),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    ));
    assert_typed_array_get_fallback_reason(&artifact, "use_after_dispose");
}

#[test]
fn native_owned_unknown_call_escape_through_owner_alias_invalidates_views() {
    let artifact = compile_artifact_json(
        "artifact_native_owned_unknown_escape_through_alias.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            native_arena_owner_alias_let(3, "alias", 1, false),
            Stmt::Expr(extern_call(
                "unknown_owner_escape",
                vec![local(3)],
                Type::Number,
            )),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert_typed_array_get_fallback_reason(&artifact, "missing_owner_root");
}

#[test]
fn native_owned_unknown_call_escape_inside_aggregate_invalidates_views() {
    let artifact = compile_artifact_json(
        "artifact_native_owned_unknown_escape_inside_aggregate.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            Stmt::Expr(extern_call(
                "unknown_nested_escape",
                vec![Expr::Array(vec![local(2)], None)],
                Type::Number,
            )),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert_typed_array_get_fallback_reason(&artifact, "escaping_unowned_pointer");
}

#[test]
fn native_owned_call_spread_escape_invalidates_views() {
    let artifact = compile_artifact_json(
        "artifact_native_owned_call_spread_escape.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            Stmt::Expr(Expr::CallSpread {
                byte_offset: 0,
                byte_end: 0,
                callee: Box::new(Expr::ExternFuncRef {
                    name: "unknown_spread_escape".to_string(),
                    param_types: Vec::new(),
                    return_type: Type::Number,
                }),
                args: vec![perry_hir::CallArg::Spread(Expr::Array(
                    vec![local(2)],
                    None,
                ))],
                type_args: Vec::new(),
                callee_text: None,
            }),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert_typed_array_get_fallback_reason(&artifact, "escaping_unowned_pointer");
}

#[test]
fn native_owned_proxy_apply_escape_invalidates_views() {
    let artifact = compile_artifact_json(
        "artifact_native_owned_proxy_apply_escape.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            Stmt::Expr(Expr::ProxyApply {
                proxy: Box::new(extern_func_ref("unknown_proxy_apply_escape", Type::Any)),
                args: vec![Expr::Array(vec![local(2)], None)],
            }),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert_typed_array_get_fallback_reason(&artifact, "escaping_unowned_pointer");
}

#[test]
fn native_owned_proxy_construct_escape_invalidates_views() {
    let artifact = compile_artifact_json(
        "artifact_native_owned_proxy_construct_escape.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            Stmt::Expr(Expr::ProxyConstruct {
                proxy: Box::new(extern_func_ref("unknown_proxy_construct_escape", Type::Any)),
                args: vec![Expr::Array(vec![local(2)], None)],
            }),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert_typed_array_get_fallback_reason(&artifact, "escaping_unowned_pointer");
}

#[test]
fn native_owned_reflect_apply_escape_invalidates_views() {
    let artifact = compile_artifact_json(
        "artifact_native_owned_reflect_apply_escape.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            Stmt::Expr(Expr::ReflectApply {
                func: Box::new(extern_func_ref("unknown_reflect_apply_escape", Type::Any)),
                this_arg: Box::new(Expr::Undefined),
                args: Box::new(Expr::Array(vec![local(2)], None)),
            }),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert_typed_array_get_fallback_reason(&artifact, "escaping_unowned_pointer");
}

#[test]
fn native_owned_reflect_construct_escape_invalidates_views() {
    let artifact = compile_artifact_json(
        "artifact_native_owned_reflect_construct_escape.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            Stmt::Expr(Expr::ReflectConstruct {
                target: Box::new(extern_func_ref(
                    "unknown_reflect_construct_escape",
                    Type::Any,
                )),
                args: Box::new(Expr::Array(vec![local(2)], None)),
                new_target: Box::new(Expr::Undefined),
            }),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert_typed_array_get_fallback_reason(&artifact, "escaping_unowned_pointer");
}

#[test]
fn native_owned_js_call_value_escape_invalidates_views() {
    let artifact = compile_artifact_json(
        "artifact_native_owned_js_call_value_escape.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            Stmt::Expr(Expr::JsCallValue {
                callee: Box::new(extern_func_ref("unknown_js_call_value_escape", Type::Any)),
                args: vec![Expr::Array(vec![local(2)], None)],
            }),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert_typed_array_get_fallback_reason(&artifact, "escaping_unowned_pointer");
}

#[test]
fn native_owned_static_method_v8_escape_invalidates_views() {
    let mut opts = empty_opts();
    opts.namespace_imports.push("RemoteNs".to_string());
    opts.namespace_v8_specifiers
        .insert("RemoteNs".to_string(), "remote:v8".to_string());
    let artifact = compile_artifact_json_for_module_with_opts(
        module(
            "artifact_native_owned_static_method_v8_escape.ts",
            vec![
                native_arena_owner_let(1, "owner", int(64), false),
                native_arena_view_let(
                    2,
                    "view",
                    1,
                    "Float64Array",
                    perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                    int(0),
                    int(8),
                ),
                Stmt::Expr(Expr::StaticMethodCall {
                    byte_offset: 0,
                    callee_text: None,
                    class_name: "RemoteNs".to_string(),
                    method_name: "invoke".to_string(),
                    args: vec![Expr::Array(vec![local(2)], None)],
                }),
                Stmt::Return(Some(index_get(2, int(0))), 0),
            ],
        ),
        opts,
    );
    assert_typed_array_get_fallback_reason(&artifact, "escaping_unowned_pointer");
}

#[test]
fn native_owned_closure_capture_through_owner_alias_invalidates_views() {
    let artifact = compile_artifact_json(
        "artifact_native_owned_closure_capture_through_alias.ts",
        vec![
            native_arena_owner_let(1, "owner", int(64), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            native_arena_owner_alias_let(3, "alias", 1, false),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 4,
                name: "f".to_string(),
                ty: closure_type(Type::Number),
                mutable: false,
                init: Some(Expr::Closure {
                    type_params: Vec::new(),
                    byte_offset: 0,
                    func_id: 90,
                    params: Vec::new(),
                    return_type: Type::Number,
                    body: vec![
                        Stmt::Expr(Expr::NativeArenaDispose(Box::new(local(3)))),
                        Stmt::Return(Some(int(0)), 0),
                    ],
                    captures: vec![3],
                    mutable_captures: Vec::new(),
                    captures_this: false,
                    captures_new_target: false,
                    construct_only: false,
                    enclosing_class: None,
                    is_arrow: false,
                    is_async: false,
                    is_generator: false,
                    is_strict: false,
                }),
            },
            Stmt::Expr(call(local(4), Vec::new())),
            Stmt::Return(Some(index_get(2, int(0))), 0),
        ],
    );
    assert_typed_array_get_fallback_reason(&artifact, "closure_capture");
}

#[test]
fn native_owned_uint8array_get_fallback_uses_uint8array_helper() {
    let ir = compile_ir(
        "native_owned_uint8array_get_disposed_fallback.ts",
        vec![
            native_arena_owner_let(1, "owner", int(16), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Uint8Array",
                perry_hir::TYPED_ARRAY_KIND_UINT8,
                int(0),
                int(16),
            ),
            Stmt::Expr(Expr::NativeArenaDispose(Box::new(local(1)))),
            Stmt::Return(
                Some(Expr::Uint8ArrayGet {
                    element_offset: 0,
                    array: Box::new(local(2)),
                    index: Box::new(int(0)),
                }),
                0,
            ),
        ],
    );
    // Codegen migrated the disposed-view fallback from `js_uint8array_get`
    // to `js_uint8array_index_get_value` (#6088-era JS-value getter), which
    // validates the address against the typed-array kind registry before any
    // dereference and returns undefined for dead views — the memory-safety
    // property this test exists to pin. The suite was not CI-selected when
    // that landed, so the old helper name went stale here.
    assert!(
        ir.contains("call double @js_uint8array_index_get_value"),
        "disposed native Uint8Array fallback should call the registry-validating \
         js_uint8array_index_get_value:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_buffer_get"),
        "native Uint8Array fallback must not use BufferHeader layout:\n{ir}"
    );
}

#[test]
fn native_owned_uint8array_set_fallback_uses_uint8array_helper() {
    let ir = compile_ir(
        "native_owned_uint8array_set_disposed_fallback.ts",
        vec![
            native_arena_owner_let(1, "owner", int(16), false),
            native_arena_view_let(
                2,
                "view",
                1,
                "Uint8Array",
                perry_hir::TYPED_ARRAY_KIND_UINT8,
                int(0),
                int(16),
            ),
            Stmt::Expr(Expr::NativeArenaDispose(Box::new(local(1)))),
            Stmt::Expr(Expr::Uint8ArraySet {
                element_offset: 0,
                array: Box::new(local(2)),
                index: Box::new(int(0)),
                value: Box::new(int(7)),
            }),
            Stmt::Return(Some(int(0)), 0),
        ],
    );
    assert!(
        ir.contains("call void @js_uint8array_set"),
        "disposed native Uint8Array fallback should call js_uint8array_set:\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_buffer_set"),
        "native Uint8Array fallback must not use BufferHeader layout:\n{ir}"
    );
}

#[test]
fn uint8array_const_local_length_uses_inline_byte_get_set() {
    let ir = compile_ir(
        "uint8array_const_local_length_inline_byte_access.ts",
        vec![
            number_let(1, "size", false, int(16)),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "buf".to_string(),
                ty: Type::Named("Uint8Array".to_string()),
                mutable: false,
                init: Some(Expr::Uint8ArrayNew(Some(Box::new(local(1))))),
            },
            for_loop(
                3,
                local(1),
                vec![Stmt::Expr(Expr::Uint8ArraySet {
                    element_offset: 0,
                    array: Box::new(local(2)),
                    index: Box::new(local(3)),
                    value: Box::new(local(3)),
                })],
            ),
            Stmt::Return(
                Some(Expr::Uint8ArrayGet {
                    element_offset: 0,
                    array: Box::new(local(2)),
                    index: Box::new(int(0)),
                }),
                0,
            ),
        ],
    );
    assert!(
        ir.contains("store i8"),
        "bounded Uint8Array set should lower to an inline byte store:\n{ir}"
    );
    assert!(
        ir.contains("load i8"),
        "bounded Uint8Array get should lower to an inline byte load:\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_uint8array_set"),
        "inline Uint8Array set should not call the runtime helper:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_uint8array_get"),
        "inline Uint8Array get should not call the runtime helper:\n{ir}"
    );
    // The JS-value getter is the other way this could fall back after
    // #6088/#6092; without naming it here the negative assertion above would
    // miss a regression that took the slow path.
    assert!(
        !ir.contains("call double @js_uint8array_index_get_value"),
        "inline Uint8Array get should not call the JS-value runtime helper:\n{ir}"
    );
}

#[test]
fn bounded_buffer_read_modify_write_keeps_inline_byte_store() {
    let read = Expr::Uint8ArrayGet {
        element_offset: 0,
        array: Box::new(local(1)),
        index: Box::new(local(2)),
    };
    let value = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitAnd,
        left: Box::new(add(read, int(1))),
        right: Box::new(int(255)),
    };
    let ir = compile_ir_for_module_with_opts(
        module_with_classes_and_params(
            "bounded_buffer_read_modify_write.ts",
            Vec::new(),
            vec![param(1, "buf", Type::Named("Buffer".to_string()))],
            Type::Number,
            vec![
                for_loop(
                    2,
                    length(1),
                    vec![Stmt::Expr(Expr::Uint8ArraySet {
                        element_offset: 0,
                        array: Box::new(local(1)),
                        index: Box::new(local(2)),
                        value: Box::new(value),
                    })],
                ),
                Stmt::Return(Some(int(0)), 0),
            ],
        ),
        empty_opts(),
    );
    assert!(
        ir.contains("load i8") && ir.contains("store i8"),
        "bounded read/modify/write should stay on native byte access:\n{ir}"
    );
    // A declared Buffer parameter can be a bagged/detached view at runtime.
    // Its common-header admission needs a cold fallback, while the admitted
    // RHS and store remain native. Do not revive the unchecked old preheader
    // just to eliminate that necessary fallback from the whole function.
    assert!(ir.contains("bytes.hoist.roots"), "{ir}");
    assert!(!ir.contains("call ptr @js_native_buffer_data_ptr"), "{ir}");
    assert!(ir.contains("bytes.hoisted.read"), "{ir}");
    // The loop has two copies. In the fast one, entered with the view
    // admitted, the read and the store are each one bounds test and one byte
    // access; the slow one admits per access.
    let fast_at = ir
        .find("\nfor.byte_view_fast.body.")
        .unwrap_or_else(|| panic!("missing the admitted loop copy:\n{ir}"));
    let slow_at = ir
        .find("\nfor.byte_view_slow.body.")
        .unwrap_or_else(|| panic!("missing the per-access loop copy:\n{ir}"));
    assert!(fast_at < slow_at, "{ir}");
    for (copy, label, access) in [
        (&ir[fast_at..slow_at], "bufacc.inbounds.", " = load i8, "),
        (&ir[fast_at..slow_at], "bufacc.inbounds.", "  store i8 "),
        // The backing store may be shared, so these are `unordered`.
        (&ir[slow_at..], "u8c.getv.load.", " = load atomic i8, "),
        (&ir[slow_at..], "u8c.set.store.", "  store atomic i8 "),
    ] {
        let block = copy
            .split("\n\n")
            .map(str::trim_start)
            .find(|block| block.starts_with(label) && block.contains(access))
            .unwrap_or_else(|| panic!("missing admitted {label} with {access:?}:\n{ir}"));
        assert!(
            !block.contains("call "),
            "admitted byte access calls a helper: {block}"
        );
    }
}

/// `(o: Uint8Array, k: any) => o[k] | 0`: the i32 consumer of a byte read
/// under an unproven key is the integer-indexed exotic [[Get]] (10.4.5.4),
/// the same keyed read the value consumer `o[k]` takes. `k = "length"` reads
/// the inherited %TypedArray%.prototype accessor (256 for a 256-byte array)
/// and `k = "5"` reads element 5. The numeric-key polymorphic helper answered
/// neither on a byte view, so `o[k] | 0` printed 0 while `o[k]` printed 256.
///
/// Sabotage: route the unproven-key arm of `lower_uint8array_get_i32` back to
/// `js_object_get_index_polymorphic` and this goes red.
#[test]
fn any_key_byte_read_in_int_context_takes_the_keyed_get() {
    let read = Expr::Uint8ArrayGet {
        element_offset: 0,
        array: Box::new(local(1)),
        index: Box::new(local(2)),
    };
    let ir = compile_ir_for_module_with_opts(
        module_with_classes_and_params(
            "any_key_byte_read_int_context.ts",
            Vec::new(),
            vec![
                param(1, "o", Type::Named("Uint8Array".to_string())),
                param(2, "k", Type::Any),
            ],
            Type::Number,
            vec![Stmt::Return(Some(bit_or_zero(read)), 0)],
        ),
        empty_opts(),
    );
    assert!(
        ir.contains("call double @js_dyn_index_get("),
        "an unproven key must take the keyed [[Get]]:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_object_get_index_polymorphic("),
        "the numeric-key helper does not answer the inherited accessors:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_uint8array_get"),
        "an unproven key must not be coerced to a byte index:\n{ir}"
    );
}
