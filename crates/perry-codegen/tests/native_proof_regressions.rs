// See native_proof_buffer_views.rs — shared HIR builder toolkit, each file in
// this family drives a different subset.
//
// LOWERING (#7493): this suite is overwhelmingly lowering-INDEPENDENT and
// deliberately unpinned. The exceptions are named at the tests themselves:
// three here pin `NativeRootsPin::shadow()` because they assert on the
// shadow-frame slot's own emission, and fifteen in `invalidation` pin
// `NativeRootsPin::native()` because their module-wide "no inbounds GEP" proxy
// collides with the shadow lowering's inline slot addressing (see that file's
// header).
// EVERY typed-entry guard and unbox is now inline, and the Number lane is
// two-tiered (`codegen::typed_entry`): tier 1 admits plain doubles with one
// signed compare, tier 2 converts an INT32 box, and the clone is called from a
// single phi-joined site. The `guards_*_arg` / `unboxes_*_arg` predicates below
// pin each lane's inline contract where assertions used to pin
// `call i32 @js_typed_<rep>_arg_guard` / `call .. @js_typed_<rep>_arg_to_raw`
// (and, for the Number lane, the earlier one-tier band test's `, 32761`).
// They are line-precise on purpose: a bare substring such as `, 32761` also
// appears in the string-tag and i32-range tests, so matching the opcode and its
// operand on ONE line is what keeps these as strict as the calls they replaced.
// `js_typed_string_arg_to_raw` is deliberately NOT here: materializing a short
// string needs the runtime allocator, so that one is still a call.
//
// Unrelated emitters keep their runtime helpers and their original assertions:
// the Map/Set number-key guards (`key_guard=js_typed_f64_arg_guard`) are
// call-site key specialization, not a typed public entry.
use perry_codegen::testing::NativeRootsPin;
use perry_codegen::{compile_module, AppMetadata, CompileOptions};
use perry_hir::types::{ObjectType, PropertyInfo, Type, TypeParam};
use perry_hir::{
    monomorphize_module, ArgumentsObjectMeta, BinaryOp, CallArg, Class, ClassComputedMember,
    ClassComputedMemberKind, ClassField, CompareOp, Expr, Function, LogicalOp, Module,
    ModuleInitKind, Param, Stmt, UnaryOp, UpdateOp, TYPED_ARRAY_KIND_UINT8,
};

#[path = "native_proof_support/mod.rs"]
mod native_proof_support;
use native_proof_support::{
    artifact_env_lock, artifact_for_module, assert_native_buffer_element_access, probe_body,
    NativeRepsEnv,
};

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
        imported_enums: Vec::new(),
        type_aliases: Default::default(),
        imported_func_param_counts: std::collections::HashMap::new(),
        imported_func_has_rest: std::collections::HashSet::new(),
        imported_func_synthetic_arguments: std::collections::HashSet::new(),
        imported_func_rest_and_arguments: std::collections::HashSet::new(),
        imported_func_return_types: std::collections::HashMap::new(),
        imported_vars: std::collections::HashSet::new(),
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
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
        module_graph_has_tla: false,
        is_dynamic_import_target: false,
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

/// `opts` with the quiet-site facts the whole-program solve gives a
/// `for (let i = 0; i < arr.length; i++)` loop over a local Array literal
/// whose body reads and stores `arr[i]` (`perry compile`,
/// `PERRY_FACTS_DUMP`: `arr.length` a quiet read with a primitive value,
/// every `arr[…]` a quiet element site with a primitive value). The legacy
/// length hoist keeps `arr.length` only on that word (#14537,
/// `perry_codegen` `quiet`) and a unit test runs no solve: a test whose
/// subject hangs on the hoisted length (the bounded index tiers, the
/// versioned slow clone) states the facts it relies on. The HIR builders
/// here put offset 0 at every site, so the facts are keyed by 0: every
/// `length` read and element site of the module is quiet, as in the real
/// program, where the Array is a local literal.
fn with_quiet_sites(opts: CompileOptions) -> CompileOptions {
    let mut elision = (*opts.program_facts.elision).clone();
    elision.quiet_reads.insert((0, "length".to_string()));
    elision.primitive_reads.insert((0, "length".to_string()));
    elision.quiet_elements.insert(0);
    elision.primitive_elements.insert(0);
    CompileOptions {
        program_facts: perry_codegen::ProgramFactsView {
            elision: std::sync::Arc::new(elision),
            ..opts.program_facts
        },
        ..opts
    }
}

fn compile_ir_quiet(name: &str, body: Vec<Stmt>) -> String {
    compile_ir_with_opts(name, body, with_quiet_sites(empty_opts()))
}

fn module_with_classes_and_params(
    name: &str,
    classes: Vec<Class>,
    params: Vec<Param>,
    return_type: Type,
    body: Vec<Stmt>,
) -> Module {
    Module {
        byte_offset: 0,
        name: name.to_string(),
        classes,
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![Function {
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
        }],
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        widgets: Vec::new(),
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        ..Module::new("")
    }
}

/// #9459: the same module, with `probe` (and module init) STRICT.
///
/// `module_with_classes_and_params` hard-codes `is_strict: false`, which used to
/// be invisible: `Expr::PropertySet` carried no strictness and every store took
/// one lowering. It now takes the assignment's own `Throw` flag from
/// `FnCtx::is_strict_fn`, so a test whose subject is the STRICT store lane has
/// to say so — the same expectation move #9458 made across the codegen test
/// files when `Module::init_is_strict` was introduced.
fn strict_module_with_classes_and_params(
    name: &str,
    classes: Vec<Class>,
    params: Vec<Param>,
    return_type: Type,
    body: Vec<Stmt>,
) -> Module {
    let mut module = module_with_classes_and_params(name, classes, params, return_type, body);
    module.init_is_strict = true;
    for function in &mut module.functions {
        function.is_strict = true;
    }
    module
}

fn compile_ir(name: &str, body: Vec<Stmt>) -> String {
    compile_ir_with_opts(name, body, empty_opts())
}

fn compile_ir_with_opts(name: &str, body: Vec<Stmt>, opts: CompileOptions) -> String {
    String::from_utf8(compile_module(&module(name, body), opts).unwrap()).unwrap()
}

fn compile_ir_for_module_with_opts(module: Module, opts: CompileOptions) -> anyhow::Result<String> {
    Ok(String::from_utf8(compile_module(&module, opts)?)?)
}

#[test]
fn generic_strict_equality_does_not_read_unverified_pointer_headers() {
    let module = module_with_classes_and_params(
        "generic_strict_equality_pointer_safety.ts",
        Vec::new(),
        vec![param(1, "left", Type::Any), param(2, "right", Type::Any)],
        Type::Boolean,
        vec![Stmt::Return(
            Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Eq,
                left: Box::new(local(1)),
                right: Box::new(local(2)),
            }),
            0,
        )],
    );
    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();

    assert!(
        ir.contains("anyeq.slow") && ir.contains("call i64 @js_eq"),
        "distinct generic pointer values need the registry-aware runtime fallback:\n{ir}"
    );
    assert!(
        !ir.contains("anyeq.fwd"),
        "generic equality must not read a GC header after only a pointer-tag/magnitude check:\n{ir}"
    );
}

fn contains_inline_direct_method_shape_guard(ir: &str) -> bool {
    ir.contains("method_direct.inline_deref") && ir.contains("method_direct.inline_deref")
}

fn compile_artifact_json(name: &str, body: Vec<Stmt>) -> serde_json::Value {
    compile_artifact_json_for_module(module(name, body))
}

fn compile_artifact_json_quiet(name: &str, body: Vec<Stmt>) -> serde_json::Value {
    compile_artifact_json_for_module_with_opts(module(name, body), with_quiet_sites(empty_opts()))
}

fn compile_artifact_json_for_module(module: Module) -> serde_json::Value {
    compile_artifact_json_for_module_with_opts(module, empty_opts())
}

fn compile_artifact_json_for_module_with_opts(
    module: Module,
    opts: CompileOptions,
) -> serde_json::Value {
    compile_artifact_json_for_module_with_opts_and_clone_rejections(module, opts, false)
}

fn compile_artifact_json_for_module_with_opts_and_clone_rejections(
    module: Module,
    opts: CompileOptions,
    all_typed_clone_rejections: bool,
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
        // Dropped — and so restored — before ANY fallible step below, and on
        // an unwind out of `compile_module` itself.
        let _env = NativeRepsEnv::install(&dir, all_typed_clone_rejections);
        compile_module(&module, opts)
    };

    compile_result.unwrap();
    artifact_for_module(&dir, &name)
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

fn class_with_computed_member(id: u32, name: &str, fields: Vec<ClassField>) -> Class {
    let mut class = class(id, name, fields);
    class.computed_members.push(ClassComputedMember {
        key_expr: Expr::String("dynamicKey".to_string()),
        function: Function {
            byte_offset: 0,
            id: id + 10_000,
            name: "__computed_dummy".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Number,
            body: vec![Stmt::Return(Some(int(0)), 0)],
            is_async: false,
            is_generator: false,
            is_strict: false,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        },
        is_static: false,
        kind: ClassComputedMemberKind::Method,
        source_order: 0,
        names_declaration: false,
    });
    class
}

/// A class with an instance getter whose key is evaluated at run time
/// (`get ["dyn" + "amicKey"]()`): the compiler cannot name it, so it may be
/// the accessor of any key and intercepts a named read or store.
fn class_with_evaluated_accessor(id: u32, name: &str, fields: Vec<ClassField>) -> Class {
    let mut class = class_with_computed_member(id, name, fields);
    let member = &mut class.computed_members[0];
    member.key_expr = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(Expr::String("dyn".to_string())),
        right: Box::new(Expr::String("amicKey".to_string())),
    };
    member.kind = ClassComputedMemberKind::Getter;
    class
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

fn pod_view_type(record_ty: Type) -> Type {
    Type::Generic {
        base: "PerryPodView".to_string(),
        type_args: vec![record_ty],
    }
}

fn manifest_pod_abi(
    name: Option<&str>,
    fields: Vec<(&str, perry_api_manifest::NativeAbiType)>,
) -> perry_api_manifest::NativeAbiType {
    perry_api_manifest::NativeAbiType::Pod(perry_api_manifest::NativePodAbi {
        name: name.map(str::to_string),
        fields: fields
            .into_iter()
            .map(|(name, ty)| perry_api_manifest::NativePodFieldAbi {
                name: name.to_string(),
                ty,
            })
            .collect(),
    })
}

fn manifest_pod_view_abi(
    name: Option<&str>,
    fields: Vec<(&str, perry_api_manifest::NativeAbiType)>,
) -> perry_api_manifest::NativeAbiType {
    match manifest_pod_abi(name, fields) {
        perry_api_manifest::NativeAbiType::Pod(pod) => {
            perry_api_manifest::NativeAbiType::PodAndCount(pod)
        }
        other => unreachable!("manifest_pod_abi must return pod, got {other:?}"),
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

fn string_let(id: u32, name: &str, value: &str) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::String,
        mutable: false,
        init: Some(Expr::String(value.to_string())),
    }
}

fn map_type(key: Type, value: Type) -> Type {
    Type::Generic {
        base: "Map".to_string(),
        type_args: vec![key, value],
    }
}

fn set_type(value: Type) -> Type {
    Type::Generic {
        base: "Set".to_string(),
        type_args: vec![value],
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

#[test]
fn uint8array_computed_string_key_uses_complete_set_dispatch() {
    let body = vec![
        typed_array_let(1, "u8", "Uint8Array", TYPED_ARRAY_KIND_UINT8, int(4)),
        // The computed string key is not statically numeric. It must take the
        // canonical receiver-aware setter, and its assigned value remains
        // available to the enclosing expression.
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "assigned".to_string(),
            ty: Type::Number,
            mutable: false,
            init: Some(Expr::Uint8ArraySet {
                array: Box::new(local(1)),
                index: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::String("p".to_string())),
                    right: Box::new(local(2)),
                }),
                value: Box::new(int(10)),
            }),
        },
        // A proven numeric index keeps its existing byte-store fast path.
        Stmt::Expr(Expr::Uint8ArraySet {
            array: Box::new(local(1)),
            index: Box::new(int(1)),
            value: Box::new(int(11)),
        }),
        Stmt::Expr(Expr::Uint8ArraySet {
            array: Box::new(local(1)),
            index: Box::new(Expr::String("0".to_string())),
            value: Box::new(int(12)),
        }),
        Stmt::Return(Some(int(0)), 0),
    ];
    let module = module_with_classes_and_params(
        "uint8array_computed_string_key.ts",
        Vec::new(),
        vec![param(2, "k", Type::Number)],
        Type::Number,
        body,
    );
    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        ir.contains("call double @js_put_value_set("),
        "computed Uint8Array key must use the canonical property setter:\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_object_set_index_polymorphic("),
        "computed string key must not be sent to the numeric-index setter:\n{ir}"
    );
    assert!(
        ir.contains("call void @js_uint8array_set("),
        "numeric Uint8Array assignment should retain the element fast path:\n{ir}"
    );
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

fn native_pod_view_let(
    id: u32,
    name: &str,
    ty: Type,
    owner_id: u32,
    byte_offset: Expr,
    count: Expr,
) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        mutable: false,
        init: Some(Expr::NativePodView {
            owner: Box::new(local(owner_id)),
            byte_offset: Box::new(byte_offset),
            count: Box::new(count),
            view_type: None,
        }),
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

fn int32_array_let(id: u32, name: &str, values: Vec<i64>) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Array(Box::new(Type::Int32)),
        mutable: true,
        init: Some(Expr::Array(values.into_iter().map(int).collect(), None)),
    }
}

fn u32_array_let(id: u32, name: &str, values: Vec<i64>) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Array(Box::new(Type::Named("PerryU32".to_string()))),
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

fn ushr_zero(value: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::UShr,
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
        buffer: Box::new(local(buffer_id)),
        index: Box::new(index),
        value: Box::new(int(1)),
    })
}

#[allow(dead_code)] // shared HIR-builder vocabulary retained for sibling regressions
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
    Expr::index_get_at(Box::new(local(object_id)), Box::new(index), 0)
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

fn native_library_opts_typed(
    functions: Vec<(
        &str,
        Vec<perry_api_manifest::NativeAbiType>,
        perry_api_manifest::NativeAbiType,
    )>,
) -> CompileOptions {
    let mut opts = empty_opts();
    opts.native_library_functions = functions
        .into_iter()
        .map(|(name, params, ret)| (name.to_string(), params, ret))
        .collect();
    opts
}

fn array_set(array_id: u32, index: Expr, value: Expr) -> Stmt {
    Stmt::Expr(Expr::index_set_at(
        Box::new(local(array_id)),
        Box::new(index),
        Box::new(value),
        0,
    ))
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

// `assert_buffer_store_uses_dynamic_fallback` lives in `native_proof_support`
// since #7505 — it used to prove "no native buffer GEP" with a MODULE-WIDE
// `!ir.contains("getelementptr inbounds i8")`, which any unrelated `inbounds
// i8` in the module satisfied.
use native_proof_support::assert_buffer_store_uses_dynamic_fallback;

fn truthiness_probe(condition: Expr) -> Stmt {
    Stmt::Expr(Expr::Conditional {
        byte_offset: 0,
        condition: Box::new(condition),
        then_expr: Box::new(int(1)),
        else_expr: Box::new(int(0)),
    })
}

#[test]
fn local_type_hints_never_answer_truthiness() {
    let body = vec![
        // Erased declarations can lie at the initializer without any later
        // LocalSet for the reassignment collector to find.
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "declared_number_holds_string".to_string(),
            ty: Type::Number,
            mutable: false,
            init: Some(Expr::String("truthy".to_string())),
        },
        truthiness_probe(local(1)),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 2,
            name: "declared_boolean_holds_number".to_string(),
            ty: Type::Boolean,
            mutable: false,
            init: Some(int(7)),
        },
        truthiness_probe(local(2)),
        // Initializer refinement is equally stale after a write.
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "refined_number_reassigned".to_string(),
            ty: Type::Any,
            mutable: true,
            init: Some(int(0)),
        },
        Stmt::Expr(Expr::LocalSet(
            3,
            Box::new(Expr::String("truthy after write".to_string())),
        )),
        truthiness_probe(local(3)),
        Stmt::Return(Some(int(0)), 0),
    ];
    let ir = compile_ir("local_binding_truthiness_7846.ts", body);

    assert_eq!(
        ir.matches("call i32 @js_is_truthy(").count(),
        3,
        "declared and initializer-refined local types may select only the total runtime truthiness predicate:\n{ir}"
    );
}

#[test]
fn array_isarray_reassigned_local_uses_runtime_predicate() {
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "number_to_array".to_string(),
            ty: Type::Any,
            mutable: true,
            init: Some(int(0)),
        },
        Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::Array(vec![int(1)], None)))),
        Stmt::Expr(Expr::ArrayIsArray(Box::new(local(1)))),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 2,
            name: "array_to_number".to_string(),
            ty: Type::Any,
            mutable: true,
            init: Some(Expr::Array(vec![int(1)], None)),
        },
        Stmt::Expr(Expr::LocalSet(2, Box::new(int(0)))),
        Stmt::Expr(Expr::ArrayIsArray(Box::new(local(2)))),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "unchanged_array".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Array(vec![int(1)], None)),
        },
        Stmt::Expr(Expr::ArrayIsArray(Box::new(local(3)))),
        Stmt::Return(Some(int(0)), 0),
    ];
    let ir = String::from_utf8(
        compile_module(
            &module("array_isarray_reassignment_7844.ts", body),
            empty_opts(),
        )
        .unwrap(),
    )
    .unwrap();

    assert_eq!(
        ir.matches("call double @js_array_is_array(").count(),
        2,
        "both reassigned locals must use the runtime predicate, while the unchanged array may \
         retain its compile-time true fold:\n{ir}"
    );
}

#[test]
fn artifact_schema_v6_records_consumed_native_facts_for_buffer_region() {
    let body = vec![
        buffer_let(1, "src", int(8)),
        buffer_let(2, "dst", int(8)),
        for_loop(3, length(2), vec![buffer_set(2, local(3))]),
        Stmt::Return(Some(int(0)), 0),
    ];

    let artifact = compile_artifact_json("artifact_positive_buffer_region.ts", body);
    assert_eq!(artifact["schema_version"], 16);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["access_mode"] == "unchecked_native"
                && record["consumed_facts"]
                    .as_array()
                    .is_some_and(|facts| facts.iter().any(|fact| fact["kind"] == "bounds"))
                && record["consumed_facts"]
                    .as_array()
                    .is_some_and(|facts| facts.iter().any(|fact| fact["kind"] == "alias_noalias"))
        }),
        "expected native buffer record with consumed bounds and noalias facts:\n{artifact:#}"
    );
}

#[test]
fn artifact_schema_v6_records_rejected_facts_for_buffer_fallback() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        for_loop(
            2,
            length(1),
            vec![
                number_let(3, "j", true, bit_or_zero(local(2))),
                Stmt::Expr(Expr::LocalSet(3, Box::new(int(16)))),
                buffer_set(1, local(3)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let artifact = compile_artifact_json("artifact_rejected_buffer_region.ts", body);
    assert_eq!(artifact["schema_version"], 16);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["access_mode"] == "dynamic_fallback"
                && !record["fallback_reason"].is_null()
                && record["rejected_facts"]
                    .as_array()
                    .is_some_and(|facts| !facts.is_empty())
        }),
        "expected fallback record with rejected facts:\n{artifact:#}"
    );
}

#[test]
fn artifact_schema_v6_records_c_layout_pod_manifest() {
    let packet_ty = pod_type(&[
        ("tag", Type::Named("PerryU32".to_string())),
        ("gain", Type::Named("PerryF32".to_string())),
        ("total", Type::Number),
        ("count", Type::Named("PerryBufferLen".to_string())),
    ]);
    let body = vec![
        pod_let(
            1,
            "packet",
            packet_ty,
            vec![
                ("tag", int(7)),
                ("gain", number(1.5)),
                ("total", number(2.25)),
                ("count", int(4)),
            ],
        ),
        Stmt::Expr(Expr::PropertySet {
            object: Box::new(local(1)),
            property: "tag".to_string(),
            value: Box::new(int(9)),
            byte_offset: 0,
            byte_end: 0,
        }),
        Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(local(1)),
                property: "gain".to_string(),
            }),
            0,
        ),
    ];

    let artifact = compile_artifact_json("artifact_c_layout_pod_record.ts", body);
    assert_eq!(artifact["schema_version"], 16);
    assert_eq!(artifact["summary"]["pod_layout_count"], 1);
    assert_eq!(artifact["summary"]["pod_record_count"], 1);
    let layouts = artifact["pod_layouts"].as_array().unwrap();
    assert_eq!(layouts.len(), 1);
    let layout = &layouts[0];
    assert_eq!(layout["endian"], "native");
    assert_eq!(layout["packing"], "c");
    assert_eq!(layout["size"], 24);
    assert_eq!(layout["alignment"], 8);
    assert_eq!(layout["tail_padding"], 4);
    let fields = layout["fields"].as_array().unwrap();
    let observed: Vec<_> = fields
        .iter()
        .map(|field| {
            (
                field["name"].as_str().unwrap(),
                field["native_rep_name"].as_str().unwrap(),
                field["offset"].as_u64().unwrap(),
                field["size"].as_u64().unwrap(),
                field["alignment"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        observed,
        vec![
            ("tag", "u32", 0, 4, 4),
            ("gain", "f32", 4, 4, 4),
            ("total", "f64", 8, 8, 8),
            ("count", "buffer_len", 16, 4, 4),
        ]
    );
    assert!(
        artifact["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|record| {
                record["native_rep_name"] == "pod_record"
                    && !record["pod_layout"].is_null()
                    && record["consumer"] == "pod_record_stack_alloc"
            }),
        "expected pod_record stack allocation record:\n{artifact:#}"
    );
}

fn pod_layout_constant_opts() -> CompileOptions {
    let header_ty = pod_type(&[
        ("code", Type::Named("PerryU32".to_string())),
        ("flags", Type::Named("PerryU32".to_string())),
    ]);
    let packet_ty = pod_type(&[
        ("tag", Type::Named("PerryU32".to_string())),
        ("header", header_ty),
        ("total", Type::Number),
        ("count", Type::Named("PerryU32".to_string())),
    ]);
    let mut opts = empty_opts();
    std::sync::Arc::make_mut(&mut opts.type_aliases).insert("Packet".to_string(), packet_ty);
    opts
}

fn compile_pod_layout_constant(expr: Expr) -> anyhow::Result<String> {
    compile_ir_for_module_with_opts(
        module("pod_layout_constants.ts", vec![Stmt::Return(Some(expr), 0)]),
        pod_layout_constant_opts(),
    )
}

fn pod_layout_specialization_opts() -> CompileOptions {
    let tiny_ty = pod_type(&[
        ("tag", Type::Named("PerryU32".to_string())),
        ("payload", Type::Named("PerryU32".to_string())),
    ]);
    let wide_ty = pod_type(&[
        ("tag", Type::Named("PerryU32".to_string())),
        ("payload", Type::Number),
    ]);
    let mut opts = empty_opts();
    std::sync::Arc::make_mut(&mut opts.type_aliases).insert("Tiny".to_string(), tiny_ty);
    std::sync::Arc::make_mut(&mut opts.type_aliases).insert("Wide".to_string(), wide_ty);
    opts
}

fn pod_layout_metric_expr(ty: Type) -> Expr {
    add(
        add(
            add(
                Expr::PodLayoutSizeOf { ty: ty.clone() },
                Expr::PodLayoutAlignOf { ty: ty.clone() },
            ),
            Expr::PodLayoutOffsetOf {
                ty,
                field_path: vec!["payload".to_string()],
            },
        ),
        number(0.5),
    )
}

fn pod_layout_specialization_module() -> Module {
    let mut module = Module::new("pod_layout_specialization.ts");
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "layout".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: Some(Box::new(Type::Generic {
                base: "PerryPod".to_string(),
                type_args: vec![Type::Any],
            })),
            default: None,
        }],
        params: vec![],
        return_type: Type::Number,
        body: vec![Stmt::Return(
            Some(pod_layout_metric_expr(Type::TypeVar("T".to_string()))),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![],
        type_args: vec![Type::Named("Tiny".to_string())],
        byte_offset: 0,
        callee_text: None,
    }));
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![],
        type_args: vec![Type::Named("Wide".to_string())],
        byte_offset: 0,
        callee_text: None,
    }));
    module
}

fn native_pod_view_specialization_module() -> Module {
    let generic_view_ty = Type::Generic {
        base: "PerryPodView".to_string(),
        type_args: vec![Type::TypeVar("T".to_string())],
    };
    let mut module = Module::new("native_pod_view_specialization.ts");
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "view".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![param(0, "arena", Type::Named("NativeArena".to_string()))],
        return_type: generic_view_ty.clone(),
        body: vec![Stmt::Return(
            Some(Expr::NativePodView {
                owner: Box::new(local(0)),
                byte_offset: Box::new(int(0)),
                count: Box::new(int(4)),
                view_type: Some(generic_view_ty),
            }),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::NativeArenaAlloc(Box::new(int(4096)))],
        type_args: vec![Type::Named("Tiny".to_string())],
        byte_offset: 0,
        callee_text: None,
    }));
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::NativeArenaAlloc(Box::new(int(4096)))],
        type_args: vec![Type::Named("Wide".to_string())],
        byte_offset: 0,
        callee_text: None,
    }));
    module
}

/// Whether ONE line of `ir` carries every needle — an opcode together with its
/// operand, so a constant that also appears in an unrelated test cannot satisfy
/// a guard assertion on its own.
fn ir_line_with(ir: impl AsRef<str>, needles: &[&str]) -> bool {
    ir.as_ref()
        .lines()
        .any(|line| needles.iter().all(|needle| line.contains(needle)))
}

/// Number lane, tier 1 (`emit_plain_number_test`): the sign-closed magnitude
/// compare `(bits & 0x7FFF_FFFF_FFFF_FFFF) <=u 0x7FF8_FFFF_FFFF_FFFF`. (A
/// one-sided signed compare would admit `HANDLE_TAG`, a negative NaN: #12540.)
/// Replaces the one-tier band test's `, 32761`, and before that
/// `call i32 @js_typed_f64_arg_guard(`.
fn guards_number_arg(ir: impl AsRef<str>) -> bool {
    let ir = ir.as_ref();
    ir_line_with(ir, &["and i64 %", ", 9223372036854775807"])
        && ir_line_with(ir, &["icmp ule i64 %", ", 9221401712017801215"])
}

/// The one-tier Number guard (`emit_typed_f64_guard`): `is_number`, decided
/// by the sign-closed magnitude compare
/// `(bits & 0x7FFF_FFFF_FFFF_FFFF) <u 0x7FF9_0000_0000_0000`. Two-tiering is a PUBLIC ENTRY transform, so a direct call site
/// still proves its arguments this way; the strict `<u` form distinguishes it
/// from the public entry's tier-1 `<=u` compare, with the neighbouring opcode
/// so the constant alone cannot satisfy it.
fn guards_number_arg_banded(ir: impl AsRef<str>) -> bool {
    let ir = ir.as_ref();
    ir_line_with(ir, &["and i64 %", ", 9223372036854775807"])
        && ir_line_with(ir, &["icmp ult i64 %", ", 9221401712017801216"])
}

/// A test of the 0x7FFE word. A Number has one encoding, the plain double, so
/// a Number lane passes its guarded argument as it is: no INT32 identity test
/// and no decode. Replaces the assertions of
/// `call double @js_typed_f64_arg_to_raw` and of the inline INT32 decode.
fn tests_int32_tag(ir: impl AsRef<str>) -> bool {
    ir_line_with(ir.as_ref(), &["icmp eq i64 %", ", 9222809086901354496"])
}

/// Boolean lane (`emit_typed_i1_guard`): `bits - TAG_FALSE <u 2`, the adjacent
/// pair of boolean tags. Replaces `call i32 @js_typed_i1_arg_guard`.
fn guards_bool_arg(ir: impl AsRef<str>) -> bool {
    let ir = ir.as_ref();
    ir_line_with(ir, &["sub i64 %", ", 9222246136947933187"])
        && ir_line_with(ir, &["icmp ult i64 %", ", 2"])
}

/// Boolean unbox: tag identity against TAG_TRUE. Replaces
/// `call i32 @js_typed_i1_arg_to_raw`. The result-boxing `select` carries the
/// same constant but no `icmp`, so this stays specific to the unbox.
fn unboxes_bool_arg(ir: impl AsRef<str>) -> bool {
    ir_line_with(ir, &["icmp eq i64 %", ", 9222246136947933188"])
}

/// The SSA definitions of `ir`, register -> right-hand side.
fn ssa_defs(ir: &str) -> std::collections::HashMap<&str, &str> {
    ir.lines()
        .map(str::trim)
        .filter(|line| line.starts_with('%'))
        .filter_map(|line| line.split_once(" = "))
        .map(|(reg, def)| (reg.trim(), def.trim()))
        .collect()
}

/// The block an edge to `label` reaches past a call-site stack check. The
/// stack guard (`expr::stack_guard`, 36a74ffa6a) retargets every edge into a
/// calling block to a `stack_guard.call.*` check whose overflow arm calls
/// `js_stack_overflow` and rejoins, so the check has exactly one successor
/// outside itself: the original target. A label that is no check is itself.
fn through_stack_check(fn_ir: &str, label: &str) -> String {
    if !label.starts_with("stack_guard.call.") {
        return label.to_string();
    }
    let block = |l: &str| -> &str {
        let marker = format!("\n{l}:\n");
        let start = fn_ir
            .find(&marker)
            .unwrap_or_else(|| panic!("block `{l}` not found:\n{fn_ir}"))
            + marker.len();
        let rest = &fn_ir[start..];
        &rest[..rest.find("\n\n").unwrap_or(rest.len())]
    };
    let mut seen = std::collections::HashSet::new();
    let mut work = vec![label.to_string()];
    let mut out = std::collections::BTreeSet::new();
    while let Some(l) = work.pop() {
        if !seen.insert(l.clone()) {
            continue;
        }
        if !l.starts_with("stack_guard.") {
            out.insert(l);
            continue;
        }
        for succ in block(&l).split("label %").skip(1) {
            work.push(
                succ.split([',', ' ', '\n', ']'])
                    .next()
                    .unwrap()
                    .to_string(),
            );
        }
    }
    assert_eq!(
        out.len(),
        1,
        "the stack check `{label}` must rejoin exactly one target: {out:?}\n{fn_ir}"
    );
    out.into_iter().next().unwrap()
}

/// Int32 lane (`emit_typed_i32_plain_guard_and_raw`, P3 since #14353 /
/// 09454cd509): a Number is a plain double, so the value admits when it
/// round-trips the SATURATING conversion exactly (`%raw = fptosi.sat(%v)`,
/// `sitofp %raw == %v`; every NaN-boxed tag converts to 0 and compares
/// unequal) and its bits are not `-0`'s. Followed through the data flow: the
/// round trip compares the converted value with the SAME `%v`, and the `-0`
/// test reads `%v`'s bits, and the two are `and`ed into one predicate.
/// Replaced the INT32-tag identity test plus range bounds, and before that
/// `call i32 @js_typed_i32_arg_guard`.
fn guards_i32_arg(ir: impl AsRef<str>) -> bool {
    let ir = ir.as_ref();
    let defs = ssa_defs(ir);
    let def_of = |rhs: &str| -> Vec<&str> {
        defs.iter()
            .filter(|(_, d)| **d == rhs)
            .map(|(r, _)| *r)
            .collect()
    };
    defs.iter().any(|(raw, def)| {
        let Some(v) = def
            .strip_prefix("call i32 @llvm.fptosi.sat.i32.f64(double ")
            .and_then(|rest| rest.strip_suffix(')'))
        else {
            return false;
        };
        let round_trips: Vec<&str> = def_of(&format!("sitofp i32 {raw} to double"))
            .into_iter()
            .flat_map(|rt| {
                let mut eq = def_of(&format!("fcmp oeq double {rt}, {v}"));
                eq.extend(def_of(&format!("fcmp oeq double {v}, {rt}")));
                eq
            })
            .collect();
        let not_negative_zero: Vec<&str> = def_of(&format!("bitcast double {v} to i64"))
            .into_iter()
            .flat_map(|b| def_of(&format!("icmp ne i64 {b}, -9223372036854775808")))
            .collect();
        // Both tests decide the one predicate: they are `and`ed together.
        round_trips.iter().any(|eq| {
            not_negative_zero.iter().any(|nz| {
                defs.values().any(|d| {
                    *d == format!("and i1 {eq}, {nz}").as_str()
                        || *d == format!("and i1 {nz}, {eq}").as_str()
                })
            })
        })
    })
}

/// Int32 unbox: the raw `i32` lane of a guarded value. Behind the guard it is
/// one conversion, `fptosi double %v to i32`
/// (`emit_typed_i32_raw_assuming_guarded`), or the guard's own saturating
/// conversion. Replaces the INT32-tag low lane + converted double selected
/// into one `i32`, and before that `call i32 @js_typed_i32_arg_to_raw`.
fn unboxes_i32_arg(ir: impl AsRef<str>) -> bool {
    let ir = ir.as_ref();
    ir_line_with(ir, &["fptosi double %", " to i32"])
        || ir_line_with(ir, &["call i32 @llvm.fptosi.sat.i32.f64(double %"])
}

/// The raw `i32` result of a call of `callee` is boxed at the ABI edge as the
/// canonical double (`sitofp i32 %r to double`): a Number has one encoding
/// (P3), so this replaces the INT32 tag the result was boxed with before.
fn boxes_i32_result(ir: impl AsRef<str>, callee: &str) -> bool {
    let ir = ir.as_ref();
    let call = format!("call i32 @{callee}(");
    let defs = ssa_defs(ir);
    defs.iter().any(|(r, def)| {
        def.starts_with(&call)
            && defs
                .values()
                .any(|d| *d == format!("sitofp i32 {r} to double").as_str())
    })
}

/// String lane (`emit_typed_string_guard`): heap STRING_TAG or inline
/// SHORT_STRING_TAG, decided on the top 16 bits.
/// Replaces `call i32 @js_typed_string_arg_guard`.
fn guards_string_arg(ir: impl AsRef<str>) -> bool {
    let ir = ir.as_ref();
    ir_line_with(ir, &["lshr i64 %", ", 48"])
        && ir_line_with(ir, &["icmp eq i64 %", ", 32767"])
        && ir_line_with(ir, &["icmp eq i64 %", ", 32761"])
}

/// The guard predicates above replaced `call i32 @js_typed_*_arg_guard`
/// assertions, and a substring predicate is exactly the kind that rots into a
/// tautology. Pin that each one REJECTS the IR it must reject: an unguarded
/// entry, and the neighbouring lane's markers. Without this, an emitter change
/// that dropped a guard would leave every assertion above still green.
#[test]
fn inline_typed_guard_predicates_reject_unguarded_and_neighbouring_lanes() {
    let unguarded = "define double @f(double %arg1) {\nentry.0:\n  ret double %arg1\n}\n";
    for (name, matched) in [
        ("number", guards_number_arg(unguarded)),
        ("number_banded", guards_number_arg_banded(unguarded)),
        ("int32_tag", tests_int32_tag(unguarded)),
        ("bool", guards_bool_arg(unguarded)),
        ("bool_unbox", unboxes_bool_arg(unguarded)),
        ("i32", guards_i32_arg(unguarded)),
        ("i32_unbox", unboxes_i32_arg(unguarded)),
        ("string", guards_string_arg(unguarded)),
    ] {
        assert!(!matched, "{name} predicate accepted an unguarded entry");
    }

    // The boolean lane's tags and the Number tier-1 bound are distinct
    // constants; neither lane may satisfy the other's predicate.
    let bool_guard = "  %r2 = sub i64 %r1, 9222246136947933187\n  %r3 = icmp ult i64 %r2, 2\n";
    assert!(guards_bool_arg(bool_guard));
    assert!(!guards_number_arg(bool_guard));
    assert!(!guards_i32_arg(bool_guard));
    assert!(!guards_string_arg(bool_guard));

    let number_tier1 =
        "  %r3 = and i64 %r1, 9223372036854775807\n  %r2 = icmp ule i64 %r3, 9221401712017801215\n";
    assert!(guards_number_arg(number_tier1));
    // Tier 1 is a public-entry shape; a direct call site keeps the band guard,
    // so the two must not be interchangeable.
    assert!(!guards_number_arg_banded(number_tier1));
    assert!(!guards_bool_arg(number_tier1));

    // The int32 lane: the round trip and the -0 test on the same value. A
    // round trip against another value, or no -0 test, is no guard.
    let i32_guard = "  %r1 = bitcast double %arg1 to i64\n  %r2 = call i32 @llvm.fptosi.sat.i32.f64(double %arg1)\n  %r3 = sitofp i32 %r2 to double\n  %r4 = fcmp oeq double %r3, %arg1\n  %r5 = icmp ne i64 %r1, -9223372036854775808\n  %r6 = and i1 %r4, %r5\n";
    assert!(guards_i32_arg(i32_guard));
    assert!(unboxes_i32_arg(i32_guard));
    assert!(!guards_number_arg(i32_guard));
    assert!(!guards_i32_arg(
        i32_guard.replace("double %r3, %arg1", "double %r3, %arg2")
    ));
    assert!(!guards_i32_arg(i32_guard.replace(
        "icmp ne i64 %r1, -9223372036854775808",
        "add i64 %r1, 0"
    )));
    assert!(!guards_i32_arg(
        i32_guard.replace("and i1 %r4, %r5", "or i1 %r4, %r5")
    ));
    assert!(!guards_i32_arg(number_tier1));

    // The constant alone must not satisfy a guard: the opcode has to match too.
    let constant_only = "  %r2 = add i64 %r1, 9221401712017801215\n";
    assert!(!guards_number_arg(constant_only));
}

/// A guarded numeric-array READ: the inline receiver/length/backing guard
/// (`arr.guard.*`, or `bidx.num.guard.*` for a numeric-array read) with the number test on the loaded word, and the shared cold
/// read (`perry_array_read_cold_shared`) on any guard miss. (The registered
/// `js_typed_feedback_numeric_array_index_get_guard` call is the profile-replay
/// form, not the default lowering.)
fn guards_array_read_inline(ir: &str) -> bool {
    (ir.contains("\narr.guard.deref.") || ir.contains("\nbidx.num.guard.deref."))
        && ir.contains("call double @perry_array_read_cold_shared(")
}

/// #12986 selects validated shape/slot memos where getters are reachable.
/// Both variants retain a complete [[Get]] miss; selected memo entrances must
/// pass the same site storage to that miss.
/// The layout probe with the complete `[[Get]]` behind it: the leaf
/// (`perry_probe_get*`, which answers data and accessor slots from the shape)
/// and a collecting exit, either the receiver's slow entry or the shared
/// boxed-receiver refusal. A named read owns no shape/slot storage.
fn is_layout_probe_read(body: &str) -> bool {
    body.contains("call double @perry_probe_get")
        && (body.contains("call double @js_object_get_field_slow(")
            || body.contains("call double @js_object_get_field_value("))
        && !body.contains("_read_shape_slots")
}

/// Whether `ir` births a HEAP receiver object. A class instance is born by the
/// inline nursery bump (`alloc.fast`/`alloc.slow` blocks, the outlined
/// `perry_birth_class` or stamped allocator behind them); `js_object_alloc*`
/// remains for literals. Absence of all of these is what "scalar-replaced, no
/// allocation" means.
fn births_heap_object(ir: &str) -> bool {
    ir.contains("call i64 @js_object_alloc")
        || ir.contains("\nalloc.fast.")
        || ir.contains("@perry_birth_class(")
        || ir.contains("call ptr @js_inline_arena_slow_alloc")
}

/// Whether `symbol`'s address is materialised (`ptrtoint`) anywhere that could
/// register it as a callable entry. The function-name metadata (the `$info`
/// constants that name `$generic` / `$spec_*` clones for `Error.stack`, and
/// `symbol`'s own `$fnrec` record that lets the link keep it with its body)
/// takes clone addresses by design: it holds them as names to resolve a return
/// address, never as entries a caller can reach, so those lines do not count.
/// Matching is exact (`@sym to`), so `@sym$info` is not mistaken for `@sym`.
fn address_taken_outside_name_metadata(ir: &str, symbol: &str) -> bool {
    let tokens = [
        format!("ptrtoint (ptr @{symbol} to"),
        format!("ptrtoint ptr @{symbol} to"),
    ];
    // The record's definition, ELF and Mach-O spellings; another body's record still counts.
    let own_record = [
        format!("@{symbol}$fnrec = "),
        format!("@\"\\01l_{symbol}$fnrec\" = "),
    ];
    ir.lines()
        .filter(|line| !line.contains("$info = "))
        .filter(|line| !own_record.iter().any(|r| line.starts_with(r.as_str())))
        .any(|line| tokens.iter().any(|t| line.contains(t.as_str())))
}

#[test]
fn address_taken_outside_name_metadata_skips_only_the_bodys_own_record() {
    let take =
        |sym: &str| format!("i32 trunc (i64 sub (i64 ptrtoint (ptr @{sym} to i64), i64 0) to i32)");
    for own in ["@f$generic$fnrec", "@\"\\01l_f$generic$fnrec\""] {
        let ir = format!(
            "{own} = internal constant {{ i32, i32 }} {{ {} }}\n",
            take("f$generic")
        );
        assert!(
            !address_taken_outside_name_metadata(&ir, "f$generic"),
            "{ir}"
        );
    }
    for other in [
        "@g$fnrec = internal constant",
        "@__perry_class_decl_members_C = constant",
    ] {
        let ir = format!("{other} {{ {} }}\n", take("f$generic"));
        assert!(
            address_taken_outside_name_metadata(&ir, "f$generic"),
            "{ir}"
        );
    }
}

fn function_ir_section<'a>(ir: &'a str, symbol: &str) -> &'a str {
    let needle = format!("define double @{}(", symbol);
    let start = ir
        .find(&needle)
        .unwrap_or_else(|| panic!("function `{}` not found in IR:\n{}", symbol, ir));
    let rest = &ir[start..];
    let end = rest.find("\n}\n").map(|idx| idx + 3).unwrap_or(rest.len());
    &rest[..end]
}

fn defined_function_ir_section<'a>(ir: &'a str, symbol: &str) -> &'a str {
    let needle = format!("@{}(", symbol);
    let mut search_start = 0;
    let start = loop {
        let Some(rel_pos) = ir[search_start..].find(&needle) else {
            panic!("function `{}` definition not found in IR:\n{}", symbol, ir);
        };
        let symbol_pos = search_start + rel_pos;
        let line_start = ir[..symbol_pos].rfind('\n').map(|idx| idx + 1).unwrap_or(0);
        if ir[line_start..symbol_pos]
            .trim_start()
            .starts_with("define ")
        {
            break line_start;
        }
        search_start = symbol_pos + needle.len();
    };
    let rest = &ir[start..];
    let end = rest.find("\n}\n").map(|idx| idx + 3).unwrap_or(rest.len());
    &rest[..end]
}

/// What `!ir.contains("$generic")` used to mean.
///
/// Before #8094 the `$generic` suffix had exactly one producer — the typed-ABI
/// trampoline — so its absence was a sound way to say "this function was not
/// split onto a raw ABI". #8094 added a second, unrelated producer: a
/// guard-eligible function keeps its public name for a routing trampoline and
/// moves its body to `$generic`. So the bare suffix no longer discriminates,
/// and this restores the negative it stood for: every split present must be
/// the guarded route, i.e. have a `$spec_*` sibling that its public entry
/// reaches only after a runtime argument guard.
fn assert_only_guarded_generic_splits(ir: &str, case: &str) {
    for line in ir.lines().filter(|line| line.starts_with("define ")) {
        let Some(at) = line.find('@') else { continue };
        let Some(open) = line[at..].find('(') else {
            continue;
        };
        let name = &line[at + 1..at + open];
        let Some(base) = name.strip_suffix("$generic") else {
            continue;
        };
        assert!(
            ir.contains(&format!("@{base}$spec_")),
            "{case}: `{base}` was split onto a non-guarded ABI:\n{ir}"
        );
        let entry = function_ir_section(ir, base);
        // The negative this stands for is "no clone is reached UNGUARDED". An
        // entry that reaches no clone at all — the forwarder emitted when a
        // clone consumes no proof, which is the whole point of dropping that
        // clone's guard — claims no proof and satisfies it trivially.
        let reaches_clone =
            entry.contains(&format!("@{base}$spec_")) || entry.contains(&format!("@{base}$typed_"));
        assert!(
            !reaches_clone
                || entry.contains("call i32 @js_param_type_guard(")
                || entry.contains("_arg_guard(double ")
                // Inline lane guards; each is the exact predicate its removed
                // `js_typed_<rep>_arg_guard` call ran.
                || guards_number_arg(&entry)
                || guards_bool_arg(&entry)
                || guards_i32_arg(&entry)
                || guards_string_arg(&entry),
            "{case}: `{base}`'s public entry reaches a clone without guarding:\n{entry}"
        );
    }
}

/// The IR of `symbol`'s BODY.
///
/// #8094 can split a guard-eligible module-level function into three symbols:
/// a `noinline` routing trampoline that keeps the public name and the JSValue
/// ABI, an unchanged `$generic` body, and a `$spec_*` clone that carries the
/// post-guard parameter proofs. A test whose subject is what the BODY lowers
/// to must follow the body; a test whose subject is the public entry (the
/// typed-ABI wrapper, for instance) keeps using `function_ir_section`.
///
/// The split is pure relocation EXCEPT where a parameter's guard establishes a
/// proof the body did not already have. That is measured, not assumed: across
/// the 24 `$generic`/`$spec_*` pairs the callers of this helper produce, the
/// clone makes the same set of runtime calls as its sibling in 19, and the
/// five that differ each pin the difference themselves rather than leaning on
/// this helper —
///
/// - `map_string_int32_param_without_native_i32_proof_uses_f64_helper`
/// - `set_int32_param_without_native_i32_proof_uses_generic_helpers`
/// - `compiler_private_async_iter_result_annotated_numeric_payload_stays_generic`
/// - `compiler_private_async_iter_result_annotated_i32_payload_stays_generic`
///   (the four above: the clone gains a raw slot the unproven body must not have)
/// - `scalar_method_boolean_predicate_guards_public_numeric_argument_expressions`
///   (the clone only LOSES calls — proven parameters need no argument guard —
///   so its subject, block order on the unproven path, lives in the body)
fn body_ir_section<'a>(ir: &'a str, symbol: &str) -> &'a str {
    let generic = format!("{symbol}$generic");
    if ir.contains(&format!("@{generic}(")) {
        defined_function_ir_section(ir, &generic)
    } else {
        defined_function_ir_section(ir, symbol)
    }
}

/// The IR of the `$spec_*` clone #8094 emitted for `symbol`, if there is one.
fn spec_clone_ir_section<'a>(ir: &'a str, symbol: &str) -> Option<&'a str> {
    // The clone's DEFINITION line: its address is also named in the function
    // metadata (`ptrtoint (ptr @sym$spec_.. to i64)`), where the first `(` is
    // not the parameter list.
    let prefix = format!("@{symbol}$spec_");
    let line = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains(&prefix))?;
    let at = line.find(&prefix)?;
    let end = line[at..].find('(')? + at;
    let name = line[at + 1..end].to_string();
    Some(defined_function_ir_section(ir, &name))
}

fn error_chain(err: &anyhow::Error) -> String {
    err.chain()
        .map(|cause| cause.to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn pod_layout_constants_emit_layout_numbers() {
    let ty = Type::Named("Packet".to_string());

    let size_ir = compile_pod_layout_constant(Expr::PodLayoutSizeOf { ty: ty.clone() }).unwrap();
    assert!(
        size_ir.contains("ret double 32.0"),
        "sizeof<Packet>() should emit the POD size constant:\n{size_ir}"
    );

    let align_ir = compile_pod_layout_constant(Expr::PodLayoutAlignOf { ty: ty.clone() }).unwrap();
    assert!(
        align_ir.contains("ret double 8.0"),
        "alignof<Packet>() should emit the POD alignment constant:\n{align_ir}"
    );

    let offset_ir = compile_pod_layout_constant(Expr::PodLayoutOffsetOf {
        ty,
        field_path: vec!["header".to_string(), "flags".to_string()],
    })
    .unwrap();
    assert!(
        offset_ir.contains("ret double 8.0"),
        "offsetof<Packet>(\"header.flags\") should emit the flattened field offset:\n{offset_ir}"
    );
}

#[test]
fn pod_layout_constants_specialize_generic_layout_type_params() {
    let mut module = pod_layout_specialization_module();
    monomorphize_module(&mut module);

    assert!(
        module.functions.iter().any(|f| f.name == "layout$Tiny"),
        "expected Tiny specialization: {:?}",
        module
            .functions
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        module.functions.iter().any(|f| f.name == "layout$Wide"),
        "expected Wide specialization: {:?}",
        module
            .functions
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
    );

    module.functions.retain(|func| func.type_params.is_empty());
    module.init.clear();
    let ir = compile_ir_for_module_with_opts(module, pod_layout_specialization_opts()).unwrap();
    let tiny_ir = function_ir_section(&ir, "perry_fn_pod_layout_specialization_ts__layout.u24Tiny");
    let wide_ir = function_ir_section(&ir, "perry_fn_pod_layout_specialization_ts__layout.u24Wide");

    assert!(
        tiny_ir.contains("8.0") && tiny_ir.contains("4.0") && !tiny_ir.contains("16.0"),
        "Tiny specialization should use size 8, align 4, offset 4:\n{tiny_ir}"
    );
    assert!(
        wide_ir.contains("16.0") && wide_ir.contains("8.0") && !wide_ir.contains("4.0"),
        "Wide specialization should use size 16, align 8, offset 8:\n{wide_ir}"
    );
}

#[test]
fn native_pod_view_specializes_generic_layout_type_params() {
    let mut module = native_pod_view_specialization_module();
    monomorphize_module(&mut module);

    assert!(
        module.functions.iter().any(|f| f.name == "view$Tiny"),
        "expected Tiny specialization: {:?}",
        module
            .functions
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        module.functions.iter().any(|f| f.name == "view$Wide"),
        "expected Wide specialization: {:?}",
        module
            .functions
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
    );

    module.functions.retain(|func| func.type_params.is_empty());
    module.init.clear();
    let ir = compile_ir_for_module_with_opts(module, pod_layout_specialization_opts()).unwrap();
    let tiny_ir = function_ir_section(
        &ir,
        "perry_fn_native_pod_view_specialization_ts__view.u24Tiny",
    );
    let wide_ir = function_ir_section(
        &ir,
        "perry_fn_native_pod_view_specialization_ts__view.u24Wide",
    );

    assert!(
        tiny_ir.contains("call i64 @js_native_pod_view") && tiny_ir.contains("i64 8, i64 4"),
        "Tiny specialization should use stride 8 and alignment 4:\n{tiny_ir}"
    );
    assert!(
        wide_ir.contains("call i64 @js_native_pod_view") && wide_ir.contains("i64 16, i64 8"),
        "Wide specialization should use stride 16 and alignment 8:\n{wide_ir}"
    );
}

#[test]
fn pod_layout_constants_reject_non_pod_type() {
    let err = compile_pod_layout_constant(Expr::PodLayoutSizeOf { ty: Type::Number })
        .expect_err("non-POD type should fail codegen");
    let chain = error_chain(&err);

    assert!(
        chain.contains("sizeof<T>() requires T to resolve to PerryPod<...>"),
        "unexpected error: {chain}"
    );
}

#[test]
fn pod_layout_constants_reject_missing_field_path() {
    let err = compile_pod_layout_constant(Expr::PodLayoutOffsetOf {
        ty: Type::Named("Packet".to_string()),
        field_path: vec!["header".to_string(), "missing".to_string()],
    })
    .expect_err("unknown offsetof path should fail codegen");
    let chain = error_chain(&err);

    assert!(
        chain.contains("offsetof<T>(\"header.missing\") could not find that field path"),
        "unexpected error: {chain}"
    );
}

#[test]
fn native_memory_fill_u32_zero_uses_memset_fast_path() {
    let body = vec![
        native_arena_owner_let(1, "arena", int(64), false),
        native_arena_view_let(
            2,
            "words",
            1,
            "Uint32Array",
            perry_hir::TYPED_ARRAY_KIND_UINT32,
            int(0),
            int(16),
        ),
        Stmt::Expr(Expr::NativeMemoryFillU32 {
            view: Box::new(local(2)),
            value: Box::new(int(0)),
        }),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("native_memory_fill_u32_zero.ts", body.clone());
    assert!(
        ir.contains("call void @llvm.memset.p0.i64"),
        "NativeMemory.fillU32(words, 0) should lower to llvm.memset:\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_native_memory_fill_u32"),
        "proven local Uint32Array view should not use runtime fallback:\n{ir}"
    );

    let artifact = compile_artifact_json("artifact_native_memory_fill_u32_zero.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "NativeMemoryFillU32"
                && record["consumer"] == "NativeMemoryFillU32.memset_zero"
                && record["native_rep_name"] == "buffer_view"
                && record["access_mode"] == "checked_native"
        }),
        "expected NativeMemoryFillU32 buffer_view record:\n{artifact:#}"
    );
}

#[test]
fn native_memory_copy_uses_memmove_fast_path() {
    let body = vec![
        native_arena_owner_let(1, "arena", int(128), false),
        native_arena_view_let(
            2,
            "src",
            1,
            "Uint32Array",
            perry_hir::TYPED_ARRAY_KIND_UINT32,
            int(0),
            int(16),
        ),
        native_arena_view_let(
            3,
            "dst",
            1,
            "Uint32Array",
            perry_hir::TYPED_ARRAY_KIND_UINT32,
            int(64),
            int(16),
        ),
        Stmt::Expr(Expr::NativeMemoryCopy {
            dst: Box::new(local(3)),
            src: Box::new(local(2)),
        }),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("native_memory_copy.ts", body.clone());
    assert!(
        ir.contains("call void @llvm.memmove.p0.p0.i64"),
        "NativeMemory.copy(dst, src) should lower to llvm.memmove:\n{ir}"
    );
    assert!(
        !ir.contains("call void @js_native_memory_copy"),
        "proven local typed views should not use runtime fallback:\n{ir}"
    );

    let artifact = compile_artifact_json("artifact_native_memory_copy.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "NativeMemoryCopy"
                && record["consumer"] == "NativeMemoryCopy.dst.memmove"
                && record["native_rep_name"] == "buffer_view"
        }) && records.iter().any(|record| {
            record["expr_kind"] == "NativeMemoryCopy"
                && record["consumer"] == "NativeMemoryCopy.src.memmove"
                && record["native_rep_name"] == "buffer_view"
        }),
        "expected NativeMemoryCopy dst/src buffer_view records:\n{artifact:#}"
    );
}

#[test]
fn artifact_schema_v6_records_pod_dynamic_write_fallback() {
    let packet_ty = pod_type(&[
        ("tag", Type::Named("PerryU32".to_string())),
        ("gain", Type::Named("PerryF32".to_string())),
    ]);
    let body = vec![
        pod_let(
            1,
            "packet",
            packet_ty,
            vec![("tag", int(7)), ("gain", number(1.5))],
        ),
        Stmt::Expr(Expr::PropertySet {
            object: Box::new(local(1)),
            property: "tag".to_string(),
            value: Box::new(Expr::String("x".to_string())),
            byte_offset: 0,
            byte_end: 0,
        }),
        Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(local(1)),
                property: "tag".to_string(),
            }),
            0,
        ),
    ];

    let artifact = compile_artifact_json("artifact_c_layout_pod_dynamic_write.ts", body);
    assert_eq!(artifact["schema_version"], 16);
    assert!(
        artifact["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|record| {
                record["consumer"] == "pod_record_field_set_dynamic_value"
                    && record["access_mode"] == "dynamic_fallback"
                    && record["materialization_reason"] == "pod_dynamic_mutation"
                    && record["fallback_reason"] == "pod_dynamic_mutation"
                    && record["notes"].as_array().is_some_and(|notes| {
                        notes.iter().any(|note| {
                            note.as_str()
                                .is_some_and(|note| note == "rhs_not_scalar_compatible")
                        })
                    })
            }),
        "expected explicit POD dynamic write fallback record:\n{artifact:#}"
    );
}

#[test]
fn pod_field_read_after_dynamic_materialization_uses_dynamic_numeric_sub() {
    let packet_ty = pod_type(&[
        ("tag", Type::Named("PerryU32".to_string())),
        ("gain", Type::Named("PerryF32".to_string())),
    ]);
    let body = vec![
        pod_let(
            1,
            "packet",
            packet_ty,
            vec![("tag", int(7)), ("gain", number(1.5))],
        ),
        Stmt::Expr(Expr::PropertySet {
            object: Box::new(local(1)),
            property: "tag".to_string(),
            value: Box::new(Expr::String("x".to_string())),
            byte_offset: 0,
            byte_end: 0,
        }),
        Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Sub,
                left: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "tag".to_string(),
                }),
                right: Box::new(int(1)),
            }),
            0,
        ),
    ];

    let ir = compile_ir("pod_dynamic_materialized_read_coerce.ts", body);
    assert!(
        ir.contains("call double @js_object_get_field_by_name_f64"),
        "materialized POD field reads must preserve boxed JSValue bits:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_dynamic_sub"),
        "materialized POD field reads must use coercing dynamic arithmetic:\n{ir}"
    );
    // The `fsub` may appear, but only downstream of a runtime tag test: since
    // the guarded-arithmetic change, `-` emits a diamond whose cold arm is the
    // `js_dynamic_sub` asserted above. What must never happen — boxed bits
    // reaching raw arithmetic on a static claim alone — is what is asserted.
    assert!(
        !ir.contains("fsub double") || ir.contains("guarded_arith.numeric"),
        "materialized POD field reads must not feed boxed JSValue bits into UNGUARDED raw arithmetic:\n{ir}"
    );
}

#[test]
fn number_coerce_of_proven_numeric_loop_expression_skips_runtime_call() {
    let body = vec![
        number_let(1, "sum", true, int(0)),
        Stmt::For {
            init: Some(Box::new(number_let(2, "i", true, int(0)))),
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Lt,
                left: Box::new(local(2)),
                right: Box::new(int(64)),
            }),
            update: Some(increment(2)),
            body: vec![Stmt::Expr(Expr::LocalSet(
                1,
                Box::new(add(
                    local(1),
                    Expr::NumberCoerce(Box::new(add(local(2), number(0.5)))),
                )),
            ))],
        },
        Stmt::Return(Some(local(1)), 0),
    ];

    let ir = compile_ir("number_coerce_numeric_loop_no_runtime_call.ts", body);
    assert!(
        !ir.contains("call double @js_number_from_value"),
        "Number(i + 0.5) with a proven integer loop counter is already a primitive number:\n{ir}"
    );
}

#[test]
fn number_coerce_of_numeric_array_fallback_keeps_runtime_call() {
    let module = module_with_classes_and_params(
        "number_coerce_numeric_array_fallback.ts",
        Vec::new(),
        vec![param(1, "values", Type::Array(Box::new(Type::Number)))],
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::NumberCoerce(Box::new(Expr::index_get_at(
                Box::new(local(1)),
                Box::new(int(0)),
                0,
            )))),
            0,
        )],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        ir.contains("call double @js_number_from_value"),
        "Number(values[0]) must still coerce boxed numeric-array fallback values:\n{ir}"
    );
}

#[test]
fn typed_array_f64_store_coerces_annotation_only_numeric_value() {
    let module = module_with_classes_and_params(
        "typed_array_f64_store_coerces_annotation_only_value.ts",
        Vec::new(),
        vec![param(3, "value", Type::Number)],
        Type::Number,
        vec![
            native_arena_owner_let(1, "arena", int(64), false),
            native_arena_view_let(
                2,
                "out",
                1,
                "Float64Array",
                perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                int(0),
                int(8),
            ),
            Stmt::Expr(Expr::index_set_at(
                Box::new(local(2)),
                Box::new(int(0)),
                Box::new(local(3)),
                0,
            )),
            Stmt::Return(Some(int(0)), 0),
        ],
    );
    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        ir.contains("call double @js_number_coerce"),
        "Float64Array native stores must coerce annotation-only numeric values before raw storage:\n{ir}"
    );
    assert!(
        ir.contains("store double"),
        "test must exercise the raw Float64Array store path:\n{ir}"
    );
}

#[test]
fn scalar_replaced_raw_f64_field_store_keeps_numeric_array_fallback_boxed() {
    let mut properties = std::collections::HashMap::new();
    properties.insert("gain".to_string(), prop(Type::Number));
    let packet_ty = Type::Object(ObjectType {
        name: None,
        properties,
        property_order: Some(vec!["gain".to_string()]),
        index_signature: None,
    });
    let module = module_with_classes_and_params(
        "scalar_field_store_keeps_numeric_array_fallback_boxed.ts",
        Vec::new(),
        vec![param(3, "values", Type::Array(Box::new(Type::Number)))],
        Type::Number,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "packet".to_string(),
                ty: packet_ty,
                mutable: true,
                init: Some(Expr::Object(
                    vec![("gain".to_string(), number(0.0))]
                        .into_iter()
                        .collect(),
                )),
            },
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(local(2)),
                property: "gain".to_string(),
                value: Box::new(Expr::index_get_at(Box::new(local(3)), Box::new(int(0)), 0)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(2)),
                    property: "gain".to_string(),
                }),
                0,
            ),
        ],
    );
    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        ir.contains("call double @perry_array_read_cold_shared("),
        "test must exercise a numeric-array get with a boxed fallback arm:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_array_numeric_value_to_raw_f64"),
        "scalar raw-f64 fields must not canonicalize a possibly boxed fallback value into raw storage:\n{ir}"
    );
}

#[test]
fn artifact_schema_v8_rejects_inexact_pod_initializer_values() {
    let packet_ty = pod_type(&[
        ("tag", Type::Named("PerryU32".to_string())),
        ("gain", Type::Named("PerryF32".to_string())),
        ("count", Type::Named("PerryBufferLen".to_string())),
    ]);
    let body = vec![
        pod_let(
            1,
            "packet",
            packet_ty,
            vec![
                ("tag", int(-1)),
                ("gain", number(1.1)),
                ("count", Expr::String("x".to_string())),
            ],
        ),
        Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(local(1)),
                property: "tag".to_string(),
            }),
            0,
        ),
    ];

    let artifact = compile_artifact_json("artifact_c_layout_pod_init_reject.ts", body);
    assert_eq!(artifact["schema_version"], 16);
    assert_eq!(artifact["summary"]["pod_layout_count"], 0);
    assert_eq!(artifact["summary"]["pod_record_count"], 0);
    assert!(artifact["pod_layouts"].as_array().unwrap().is_empty());
    assert!(
        !artifact["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|record| record["native_rep_name"] == "pod_record"),
        "inexact POD initializer must not emit pod_record storage:\n{artifact:#}"
    );
    assert!(
        artifact["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|record| {
                record["expr_kind"] == "PodRecordRejected"
                    && record["fallback_reason"] == "pod_unsupported"
                    && record["notes"].as_array().is_some_and(|notes| {
                        notes.iter().any(|note| {
                            note.as_str()
                                .is_some_and(|note| note.contains("inexact_or_dynamic_initializer"))
                        })
                    })
            }),
        "expected explicit POD initializer rejection record:\n{artifact:#}"
    );
}

#[test]
fn artifact_schema_v6_records_pod_pointerful_field_rejection() {
    let invalid_ty = pod_type(&[
        ("tag", Type::Named("PerryU32".to_string())),
        ("name", Type::String),
    ]);
    let body = vec![
        pod_let(
            1,
            "packet",
            invalid_ty,
            vec![("tag", int(7)), ("name", Expr::String("x".to_string()))],
        ),
        Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(local(1)),
                property: "tag".to_string(),
            }),
            0,
        ),
    ];

    let artifact = compile_artifact_json("artifact_c_layout_pod_reject.ts", body);
    assert_eq!(artifact["schema_version"], 16);
    assert_eq!(artifact["summary"]["pod_layout_count"], 0);
    assert!(artifact["pod_layouts"].as_array().unwrap().is_empty());
    assert!(
        artifact["records"]
            .as_array()
            .unwrap()
            .iter()
            .any(|record| {
                record["expr_kind"] == "PodRecordRejected"
                    && record["fallback_reason"] == "pod_unsupported"
                    && record["notes"].as_array().is_some_and(|notes| {
                        notes.iter().any(|note| {
                            note.as_str()
                                .is_some_and(|note| note.contains("field:name"))
                        })
                    })
            }),
        "expected explicit pointerful POD rejection record:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_buffer_length_as_buffer_len_and_unsigned_materialization() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        Stmt::Return(Some(length(1)), 0),
    ];

    let artifact = compile_artifact_json("artifact_buffer_length.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Buffer.length"
                && record["consumer"] == "Buffer.length.native_buffer_len"
                && record["native_rep_name"] == "buffer_len"
                && record["llvm_ty"] == "i32"
                && record["native_value_state"] == "region_local"
        }),
        "expected region-local BufferLen record for Buffer.length:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_js_value"
                && record["native_abi_transition"]["from_native_rep"] == "buffer_len"
                && record["native_abi_transition"]["to_native_rep"] == "js_value"
                && record["native_abi_transition"]["op"] == "unsigned_int_to_float"
                && record["native_abi_transition"]["lossy"] == false
        }),
        "expected unsigned BufferLen JS materialization record:\n{artifact:#}"
    );
}

/// #8150 flips exactly ONE of this test's expectations, and leaves the
/// soundness guard it was really protecting untouched.
///
/// Unchanged: a reassignment still drops the DECLARATION-derived proof — the
/// `LocalSet` f64 record is still absent. `ty: Type::Number` is not a runtime
/// fact and Perry does no runtime type validation (#7773: a wrong-typed value
/// passes through arithmetic unchanged), so that negative must keep holding
/// and it does.
///
/// Changed: `binary_f64_count` is no longer 0. The local below is seeded from
/// a literal and reassigned only from `local + literal`, making it a Number
/// **by construction** — a fact about the values actually written, not about
/// what the declaration claims. #8150 proves that separately and lets the
/// reads lower to raw `fmul`/`fadd` instead of `js_dynamic_*` (-87.6%
/// instructions on `15_mandelbrot`).
///
/// The limit is pinned elsewhere, not here: a local seeded from a PARAMETER,
/// or written from a STRING, still keeps the dynamic helper — see
/// `a_reassigned_local_seeded_from_a_parameter_keeps_the_dynamic_helper` and
/// `a_reassigned_local_written_from_a_string_keeps_the_dynamic_helper` in
/// `type_analysis/numeric/tests.rs`.
#[test]
fn representation_first_numeric_reassignment_keeps_a_by_construction_f64_proof() {
    let add_total = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(local(1)),
        right: Box::new(number(2.25)),
    };
    let scaled = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Mul,
        left: Box::new(local(1)),
        right: Box::new(number(3.0)),
    };
    let returned = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Sub,
        left: Box::new(local(2)),
        right: Box::new(number(0.75)),
    };
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "total".to_string(),
            ty: Type::Number,
            mutable: true,
            init: Some(number(1.5)),
        },
        Stmt::Expr(Expr::LocalSet(1, Box::new(add_total))),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 2,
            name: "scaled".to_string(),
            ty: Type::Number,
            mutable: false,
            init: Some(scaled),
        },
        Stmt::Return(Some(returned), 0),
    ];

    let artifact = compile_artifact_json("representation_first_numeric_locals.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Let"
                && record["consumer"] == "ordinary_expr_value.let_init_f64"
                && record["local_id"] == 1
                && record["native_rep_name"] == "f64"
                && record["native_value_state"] == "region_local"
        }),
        "expected numeric let init to stay region-local f64:\n{artifact:#}"
    );
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "LocalSet"
                && record["consumer"] == "ordinary_expr_value.local_set_f64"
                && record["local_id"] == 1
                && record["native_rep_name"] == "f64"
                && record["native_value_state"] == "region_local"
        }),
        "a reassignment must drop the declaration-derived local f64 proof:\n{artifact:#}"
    );
    let binary_f64_count = records
        .iter()
        .filter(|record| {
            record["expr_kind"] == "Binary"
                && record["consumer"] == "ordinary_expr_value.numeric_binary_f64"
                && record["native_rep_name"] == "f64"
                && record["native_value_state"] == "region_local"
        })
        .count();
    assert!(
        binary_f64_count > 0,
        "operations reading a by-construction numeric local must lower to raw \
         f64 rather than the dynamic helper — this is #8150's win (-87.6% \
         instructions on 15_mandelbrot):\n{artifact:#}"
    );
    let materialized: Vec<_> = records
        .iter()
        .filter(|record| record["native_value_state"] == "materialized")
        .collect();
    assert!(
        materialized.iter().any(|record| {
            record["consumer"] == "materialize_js_value"
                && record["materialization_reason"] == "runtime_api"
                && record["native_abi_transition"]["from_native_rep"] == "f64"
                && record["native_abi_transition"]["to_native_rep"] == "js_value"
        }),
        "the conservative dynamic path should materialize literal operands at its runtime boundary:\n{artifact:#}"
    );
}

#[test]
fn representation_first_boolean_reassignment_drops_local_i1_proof() {
    let not_flag = Expr::Unary {
        op: UnaryOp::Not,
        operand: Box::new(local(1)),
    };
    let numeric_cmp = Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Lt,
        left: Box::new(number(1.0)),
        right: Box::new(number(2.0)),
    };
    let bool_cmp = Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Eq,
        left: Box::new(local(1)),
        right: Box::new(Expr::Bool(false)),
    };
    let returned = Expr::Unary {
        op: UnaryOp::Not,
        operand: Box::new(local(3)),
    };
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "flag".to_string(),
            ty: Type::Boolean,
            mutable: true,
            init: Some(Expr::Bool(true)),
        },
        Stmt::Expr(Expr::LocalSet(1, Box::new(not_flag))),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 2,
            name: "cmp".to_string(),
            ty: Type::Boolean,
            mutable: false,
            init: Some(numeric_cmp),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 3,
            name: "same".to_string(),
            ty: Type::Boolean,
            mutable: false,
            init: Some(bool_cmp),
        },
        Stmt::Return(Some(returned), 0),
    ];

    let artifact = compile_artifact_json_for_module(module_with_classes_and_params(
        "representation_first_boolean_locals.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        body,
    ));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Let"
                && record["consumer"] == "ordinary_expr_value.let_init_i1"
                && record["local_id"] == 1
                && record["native_rep_name"] == "i1"
                && record["llvm_ty"] == "i1"
                && record["native_value_state"] == "region_local"
        }),
        "expected boolean let init to stay region-local i1:\n{artifact:#}"
    );
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "LocalSet"
                && record["consumer"] == "ordinary_expr_value.local_set_i1"
                && record["local_id"] == 1
                && record["native_rep_name"] == "i1"
                && record["llvm_ty"] == "i1"
                && record["native_value_state"] == "region_local"
        }),
        "a reassignment must drop the declaration-derived local i1 proof:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Compare"
                && record["consumer"] == "ordinary_expr_value.numeric_compare_i1"
                && record["native_rep_name"] == "i1"
                && record["llvm_ty"] == "i1"
                && record["native_value_state"] == "region_local"
        }),
        "expected numeric comparison to produce region-local i1:\n{artifact:#}"
    );
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "Compare"
                && record["consumer"] == "ordinary_expr_value.boolean_compare_i1"
                && record["native_rep_name"] == "i1"
                && record["llvm_ty"] == "i1"
                && record["native_value_state"] == "region_local"
        }),
        "a comparison that reads the reassigned local must stay off raw i1 lowering:\n{artifact:#}"
    );
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "Unary"
                && record["consumer"] == "ordinary_expr_value.boolean_not_i1"
                && record["native_rep_name"] == "i1"
                && record["llvm_ty"] == "i1"
                && record["native_value_state"] == "region_local"
        }),
        "a boolean operation derived from the reassigned local must stay off raw i1 lowering:\n{artifact:#}"
    );
    let materialized: Vec<_> = records
        .iter()
        .filter(|record| record["native_value_state"] == "materialized")
        .collect();
    assert!(
        materialized.iter().any(|record| {
            record["consumer"] == "materialize_js_value"
                && record["materialization_reason"] == "runtime_api"
                && record["native_abi_transition"]["from_native_rep"] == "i1"
                && record["native_abi_transition"]["op"] == "bool_to_js_value"
        }),
        "the conservative truthiness path should materialize the boolean at its runtime boundary:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_uint8array_buffer_alloc_length_as_native_buffer_len() {
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "bytes".to_string(),
            ty: Type::Named("Uint8Array".to_string()),
            mutable: false,
            init: Some(Expr::BufferAlloc {
                size: Box::new(int(8)),
                fill: None,
                encoding: None,
            }),
        },
        Stmt::Return(Some(length(1)), 0),
    ];

    let ir = compile_ir("artifact_uint8array_buffer_alloc_length.ts", body.clone());
    assert!(
        !ir.contains("call double @js_value_length_f64"),
        "native buffer-view length should not use the typed-array runtime length helper:\n{ir}"
    );

    let artifact = compile_artifact_json("artifact_uint8array_buffer_alloc_length.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Buffer.length"
                && record["consumer"] == "Buffer.length.native_buffer_len"
                && record["native_rep_name"] == "buffer_len"
                && record["llvm_ty"] == "i32"
        }),
        "expected Uint8Array-typed BufferAlloc length to use native BufferLen record:\n{artifact:#}"
    );
}

fn record_has_raw_f64_layout_fact(record: &serde_json::Value, list: &str, state: &str) -> bool {
    record[list].as_array().is_some_and(|facts| {
        facts
            .iter()
            .any(|fact| fact["kind"] == "raw_f64_layout" && fact["state"] == state)
    })
}

fn record_has_array_kind_fact(
    record: &serde_json::Value,
    list: &str,
    state: &str,
    detail: &str,
) -> bool {
    record[list].as_array().is_some_and(|facts| {
        facts.iter().any(|fact| {
            fact["kind"] == "array_kind"
                && fact["state"] == state
                && fact["fact_id"]
                    .as_str()
                    .is_some_and(|fact_id| fact_id.ends_with(detail))
        })
    })
}

fn record_has_scalar_method_summary_fact(
    record: &serde_json::Value,
    list: &str,
    state: &str,
) -> bool {
    record[list].as_array().is_some_and(|facts| {
        facts
            .iter()
            .any(|fact| fact["kind"] == "scalar_method_summary" && fact["state"] == state)
    })
}

fn record_has_scalar_method_summary_detail(
    record: &serde_json::Value,
    list: &str,
    state: &str,
    detail: &str,
) -> bool {
    record[list].as_array().is_some_and(|facts| {
        facts.iter().any(|fact| {
            fact["kind"] == "scalar_method_summary"
                && fact["state"] == state
                && fact["detail"] == detail
        })
    })
}

fn record_has_type_fact(
    record: &serde_json::Value,
    list: &str,
    fact_id: &str,
    state: &str,
) -> bool {
    record[list].as_array().is_some_and(|facts| {
        facts.iter().any(|fact| {
            fact["kind"] == "type_fact" && fact["fact_id"] == fact_id && fact["state"] == state
        })
    })
}

fn record_has_note(record: &serde_json::Value, expected: &str) -> bool {
    record["notes"]
        .as_array()
        .is_some_and(|notes| notes.iter().any(|note| note.as_str() == Some(expected)))
}

#[test]
fn artifact_records_native_module_handle_and_promise_boundary_boxing() {
    let body = vec![
        Stmt::Expr(native_module_call("net", "Socket", Vec::new())),
        Stmt::Return(
            Some(native_module_call(
                "perry/ads",
                "js_ads_interstitial_show",
                Vec::new(),
            )),
            0,
        ),
    ];

    let artifact = compile_artifact_json("artifact_native_module_abi_boundaries.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "NativeModuleReturn"
                && record["consumer"] == "native_module.raw_handle"
                && record["native_rep_name"] == "native_handle"
                && record["llvm_ty"] == "i64"
                && record["native_value_state"] == "region_local"
        }),
        "expected raw native-module handle record before boxing:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_native_handle"
                && record["native_value_state"] == "materialized"
                && record["native_abi_transition"]["from_native_rep"] == "native_handle"
                && record["native_abi_transition"]["to_native_rep"] == "js_value"
                && record["native_abi_transition"]["op"] == "pointer_box"
                && record["native_abi_transition"]["lossy"] == false
        }),
        "expected native-module handle pointer-box transition:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "NativeModuleReturn"
                && record["consumer"] == "native_module.raw_promise"
                && record["native_rep_name"] == "promise_boundary"
                && record["llvm_ty"] == "i64"
                && record["native_value_state"] == "region_local"
        }),
        "expected raw native-module promise-boundary record before boxing:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_promise_boundary"
                && record["native_value_state"] == "materialized"
                && record["native_abi_transition"]["from_native_rep"] == "promise_boundary"
                && record["native_abi_transition"]["to_native_rep"] == "js_value"
                && record["native_abi_transition"]["op"] == "promise_box"
                && record["native_abi_transition"]["lossy"] == false
        }),
        "expected native-module promise-boundary box transition:\n{artifact:#}"
    );
}

#[path = "native_proof_regressions/native_library.rs"]
mod native_library;

#[path = "native_proof_regressions/artifact_records.rs"]
mod artifact_records;
#[path = "native_proof_regressions/pod_manifest.rs"]
mod pod_manifest;

/// Regression: a named/value-form import of a node-core native-module
/// function (`import { realpathSync } from "fs"; realpathSync(p)`) reaches
/// codegen as a receiver-less `NativeMethodCall { module: "fs", object: None,
/// method: "realpathSync" }` with no static `NATIVE_MODULE_TABLE` row.
/// Pre-fix this hit the receiver-less fall-through and emitted a TAG_UNDEFINED
/// sentinel, so the call returned `undefined` even though the member form
/// (`fs.realpathSync(p)`) works. The fix bridges value-form calls of modules
/// that own a runtime dispatch bucket onto the same runtime by-name dispatcher
/// the member form uses (`js_native_call_method` on the module namespace). This
/// asserts the bridge fires (real dispatch call emitted) for an fs method that
/// has no dedicated table row / HIR fast-path.
#[test]
fn named_import_native_fn_routes_to_runtime_dispatch() {
    let body = vec![
        Stmt::Expr(native_module_call(
            "fs",
            "realpathSync",
            vec![Expr::String("/tmp".to_string())],
        )),
        Stmt::Return(Some(int(0)), 0),
    ];
    let ir = compile_ir("named_import_native_fn_dispatch.ts", body);
    // The value-form call must reach the runtime by-name dispatcher (the same
    // path the member form `fs.realpathSync(...)` uses), not the dead-end
    // TAG_UNDEFINED sentinel.
    assert!(
        ir.contains("@js_native_call_method"),
        "named-import native fn must route through js_native_call_method:\n{ir}"
    );
    // It must also install the fs dispatch bucket via the module-namespace
    // receiver synthesis so the method actually resolves at runtime.
    assert!(
        ir.contains("@js_nm_install_fs") || ir.contains("@js_create_native_module_namespace"),
        "fs module namespace receiver must be synthesized:\n{ir}"
    );
}

#[test]
fn small_bigint_literal_stays_i128_until_js_boundary() {
    let body = vec![Stmt::Return(
        Some(Expr::BigInt("0x7fff_ffff_ffff_ffffn".to_string())),
        0,
    )];
    let module = module_with_classes_and_params(
        "artifact_small_bigint_literal.ts",
        Vec::new(),
        Vec::new(),
        Type::BigInt,
        body,
    );
    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        ir.contains("call i64 @js_bigint_from_i128_parts")
            && !ir.contains("call i64 @js_bigint_from_string"),
        "small BigInt literals should allocate from native i128 parts, not parse strings:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "BigInt"
                && record["consumer"] == "ordinary_expr_value.small_bigint_literal_i128"
                && record["native_rep_name"] == "small_bigint"
                && record["llvm_ty"] == "i128"
                && record["native_value_state"] == "region_local"
                && record_has_note(record, "proof=bigint_literal_fits_i128")
        }),
        "expected small BigInt literal to be recorded as region-local i128:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_small_bigint"
                && record["native_value_state"] == "materialized"
                && record["native_abi_transition"]["from_native_rep"] == "small_bigint"
                && record["native_abi_transition"]["to_native_rep"] == "js_value"
                && record["native_abi_transition"]["op"] == "bigint_box"
                && record["native_abi_transition"]["lossy"] == false
        }),
        "expected small BigInt literal to box only at JS boundary:\n{artifact:#}"
    );
}

#[test]
fn bigint_binary_result_live_across_collection_keeps_a_precise_root() {
    let _pin = NativeRootsPin::shadow();
    let module = module_with_classes_and_params(
        "bigint_binary_root_across_collection.ts",
        Vec::new(),
        Vec::new(),
        Type::BigInt,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 10,
                name: "value".to_string(),
                ty: Type::BigInt,
                mutable: false,
                init: Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Mul,
                    left: Box::new(Expr::BigInt("1n".to_string())),
                    right: Box::new(Expr::BigInt("2n".to_string())),
                }),
            },
            Stmt::Expr(native_module_call(
                "console",
                "log",
                vec![Expr::String("collection point".to_string())],
            )),
            Stmt::Return(Some(local(10)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe = defined_function_ir_section(
        &ir,
        "perry_fn_bigint_binary_root_across_collection_ts__probe",
    );
    let collection = probe
        .find("call void @js_console_log_spread")
        .expect("fixture should contain a collection-capable console call");
    assert!(
        probe[..collection].contains("call void @js_shadow_slot_bind"),
        "the BigInt result local must be bound as a precise root before the collection point:\n{probe}"
    );
    assert_eq!(
        probe.matches("call void @js_shadow_slot_bind").count(),
        1,
        "the fixture has exactly one pointer-bearing frame local, so its root must be the BigInt result:\n{probe}"
    );
    assert!(
        probe[collection..].contains("load double, ptr "),
        "the returned BigInt must be reloaded from its rooted slot after the collection point:\n{probe}"
    );
}

#[test]
fn oversized_bigint_literal_records_small_bigint_rejection_and_falls_back() {
    let too_wide = format!("0x1{}n", "0".repeat(32));
    let body = vec![Stmt::Return(Some(Expr::BigInt(too_wide)), 0)];
    let module = module_with_classes_and_params(
        "artifact_oversized_bigint_literal.ts",
        Vec::new(),
        Vec::new(),
        Type::BigInt,
        body,
    );
    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        ir.contains("call i64 @js_bigint_from_string"),
        "oversized BigInt literals must keep the arbitrary-precision parser fallback:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "BigInt"
                && record["consumer"] == "ordinary_expr_value.small_bigint_literal_rejected"
                && record["access_mode"] == "dynamic_fallback"
                && record_has_note(
                    record,
                    "small_bigint_rejected=literal_outside_i128_or_invalid",
                )
                && record_has_note(record, "fallback=js_bigint_from_string")
        }),
        "expected oversized BigInt literal rejection evidence before fallback:\n{artifact:#}"
    );
}

/// `probe()`: `const delta = 0.5; let values: number[] = [1, 2, 3]; for (let i = 0; i < values.length; i++) values[i] = values[i] + delta; return delta`.
fn packed_f64_store_update_module() -> Module {
    module_with_classes_and_params(
        "packed_f64_store_update_side_exit.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            number_let(2, "delta", false, number(0.5)),
            number_array_let(1, "values", vec![1, 2, 3]),
            for_loop(
                4,
                length(1),
                vec![array_set(
                    1,
                    local(4),
                    add(index_get(1, local(4)), local(2)),
                )],
            ),
            Stmt::Return(Some(local(2)), 0),
        ],
    )
}

#[test]
fn packed_f64_loop_store_update_versions_with_side_exit() {
    let module = packed_f64_store_update_module();
    let ir =
        compile_ir_for_module_with_opts(module.clone(), with_quiet_sites(empty_opts())).unwrap();
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "safe store-update loop should get a packed-f64 loop guard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_f64_fast") && ir.contains("for.packed_f64_slow"),
        "safe store-update loop should emit fast and slow clones:\n{ir}"
    );
    // The fast clone's store is the inline range store: a nanbox tag check on
    // the RHS value plus a raw `store double` — NO per-store runtime call. The
    // per-iteration `js_typed_feedback_numeric_array_index_set_guard` (and the
    // `js_array_numeric_value_to_raw_f64` canonicalization call) it used to
    // keep made the "fast" clone slower than the plain per-store diamond
    // (9.1 vs 3.3 ns/store); every check the guard performed is proven by the
    // loop-entry guard + the loop bound (`i < arr.length`, offset-0 index).
    let fast_start = ir
        .find("for.packed_f64_fast")
        .expect("expected packed-f64 fast clone");
    let fast_end = ir
        .find("for.packed_f64_slow")
        .expect("expected packed-f64 slow clone");
    let fast_clone = &ir[fast_start..fast_end];
    assert!(
        !fast_clone.contains("call i32 @js_typed_feedback_numeric_array_index_set_guard"),
        "packed fast clone must not keep a per-store runtime guard call:\n{fast_clone}\n\n{ir}"
    );
    assert!(
        !fast_clone.contains("call double @js_array_numeric_value_to_raw_f64"),
        "packed fast clone must not canonicalize per store — boxed values side-exit:\n{fast_clone}\n\n{ir}"
    );
    assert!(
        fast_clone.contains("packed_f64_range_store.fast"),
        "packed fast clone should store through the inline range-store block:\n{fast_clone}\n\n{ir}"
    );

    let fallback_start = ir
        .find("\npacked_f64_range_store.side_exit.")
        .map(|pos| pos + 1)
        .expect("expected packed-f64 store side-exit block");
    let fallback_tail = &ir[fallback_start..];
    let fallback_end = fallback_tail
        .find("\n\n")
        .map(|offset| fallback_start + offset)
        .unwrap_or(ir.len());
    let fallback_block = &ir[fallback_start..fallback_end];
    assert!(
        fallback_block.contains("br label %packed_f64.loop.slow.preheader."),
        "packed store value-check failure must side-exit to the slow clone preheader:\n{fallback_block}\n\n{ir}"
    );
    assert!(
        !fallback_block.contains("js_typed_feedback_array_index_set_fallback_boxed"),
        "packed fast clone must not perform a boxed fallback before side-exiting:\n{fallback_block}\n\n{ir}"
    );
    let slow_start = ir
        .find("\nfor.packed_f64_slow.")
        .map(|pos| pos + 1)
        .expect("expected packed-f64 slow-clone block");
    let slow_tail = &ir[slow_start..];
    let slow_end = slow_tail
        .find("\n}\n")
        .map(|offset| slow_start + offset)
        .expect("expected packed-f64 slow-clone function boundary");
    let slow_clone = &ir[slow_start..slow_end];
    // (#8094) `const values = [1, 2, 3]` is a CONSTRUCTION proof now, not an
    // annotation, so the slow clone lowers its store the same way the fast one
    // does — a runtime numeric/layout guard with an out-of-line boxed arm —
    // instead of unconditionally inlining the boxed store. The subject is
    // unchanged: the side exit must still end in a COMPLETE store, never a
    // dropped one, and a value the guard rejects must still be stored. So this
    // pins both arms. The layout and write-barrier bookkeeping the inlined
    // store used to carry is now inside
    // `js_typed_feedback_array_index_set_fallback_boxed`, which stores through
    // `js_array_set_index_or_string`.
    assert!(
        slow_clone.contains("call i32 @js_typed_feedback_numeric_array_index_set_guard")
            && slow_clone.contains("idxset.bounded_numeric_fallback")
            && slow_clone.contains("call double @js_typed_feedback_array_index_set_fallback_boxed"),
        "packed store side exit must preserve a complete guarded store with a boxed fallback arm in the slow clone:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedF64LoopLoad"
                && record["consumer"] == "packed_f64_loop_load"
                && record["access_mode"] == "checked_native"
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
        }),
        "RHS arr[i] should use a packed raw-f64 loop load:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedF64RangeLoopStore"
                && record["consumer"] == "packed_f64_range_loop_store"
                && record["access_mode"] == "checked_native"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "store_guard_failure=side_exit_slow_restart")
                })
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
        }),
        "expected checked packed raw-f64 range-store record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedF64RangeLoopStore"
                && record["consumer"] == "packed_f64_range_loop_store_side_exit"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == "runtime_api"
                && record["fallback_reason"] == "runtime_api"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "store_guard_failure=side_exit_slow_restart")
                })
                && record_has_raw_f64_layout_fact(record, "rejected_facts", "rejected")
        }),
        "expected packed store side-exit fallback evidence:\n{artifact:#}"
    );
}

/// `const a = new Array(400)` as HIR records it: an `Array` binding with NO
/// type argument, i.e. `Array<any>`. The store tier admits exactly this
/// ordinary untyped-JavaScript binding on the strength of its loop-entry
/// guard; a declared `number[]` array literal is declined earlier, at
/// `store_not_fact_eligible`, so it cannot carry this regression.
fn untyped_array_let(id: u32, name: &str, len: i64) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Generic {
            base: "Array".to_string(),
            type_args: Vec::new(),
        },
        mutable: false,
        init: Some(Expr::New {
            byte_end: 0,
            class_name: "Array".to_string(),
            args: vec![int(len)],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        }),
    }
}

/// #10743: `a[i] += 1` reaches the classic range tier.
///
/// HIR's `hoist_compound_member_assign` lowers a compound member assignment
/// into two immutable alias `Let`s plus the store, so the base and the key are
/// each evaluated exactly once and before the right-hand side. The classic
/// range matcher admits exactly ONE statement, so the idiomatic spelling could
/// never reach the tier that makes the expanded `a[i] = a[i] + 1` fast: 277
/// instructions per element against 24 for the expanded form on the same
/// array, and a `number[]` annotation changed nothing, because the obstacle is
/// the statement count.
///
/// The temporaries cannot be removed in the lowering -- an RHS call can
/// reassign the bindings they were read from, and the store must still land at
/// the index evaluated before it ran -- so the fold lives in the matcher and
/// applies to the GUARDED CLONES only.
///
/// This body is transcribed from a `--print-hir` dump of the source, not
/// guessed.
fn compound_alias_body(array_id: u32, counter_id: u32, base_temp: u32, key_temp: u32) -> Vec<Stmt> {
    let alias = |id: u32, name: &str, init: Expr| Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Number,
        mutable: false,
        init: Some(init),
    };
    vec![
        alias(base_temp, "__cmpd_base_5", local(array_id)),
        alias(key_temp, "__cmpd_key_6", local(counter_id)),
        Stmt::Expr(Expr::index_set_at(
            Box::new(local(base_temp)),
            Box::new(local(key_temp)),
            Box::new(add(
                Expr::index_get_at(Box::new(local(base_temp)), Box::new(local(key_temp)), 0),
                int(1),
            )),
            0,
        )),
    ]
}

#[test]
fn compound_assign_alias_body_reaches_the_range_tier() {
    let module = module_with_classes_and_params(
        "compound_alias_fold.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            untyped_array_let(1, "values", 400),
            Stmt::For {
                init: Some(Box::new(number_let(4, "i", true, int(0)))),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(local(4)),
                    right: Box::new(int(400)),
                }),
                update: Some(increment(4)),
                body: compound_alias_body(1, 4, 5, 6),
            },
            Stmt::Return(Some(index_get(1, int(0))), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_range_loop_guard("),
        "the compound-assign body should earn the classic range guard:\n{ir}"
    );
    // Exactly one versioned loop exists in this module, so the clone below is
    // unambiguously the compound-assign loop's. Counting the GUARD CALL, not
    // the block label: every block of the fast copy carries the loop's label
    // prefix, so a label count says four for one loop.
    assert_eq!(
        ir.matches("call i32 @js_typed_feedback_packed_f64_range_loop_guard(")
            .count(),
        1,
        "expected exactly one versioned range loop in this module:\n{ir}"
    );
    let fast_start = ir
        .find("\nfor.packed_f64_range_fast")
        .map(|pos| pos + 1)
        .expect("expected a range fast clone");
    let fast_end = ir[fast_start..]
        .find("\nfor.packed_f64_range_slow")
        .map(|off| fast_start + off)
        .expect("expected a range slow clone");
    let fast_clone = &ir[fast_start..fast_end];
    // The point of the whole exercise: the fast clone's read and write are the
    // inline packed pair, not the generic OBJECT property path the compound
    // spelling used to fall to.
    for forbidden in [
        "js_object_get_index_polymorphic",
        "js_object_set_index_polymorphic",
        "js_dyn_index_set_strict",
    ] {
        assert!(
            !fast_clone.contains(forbidden),
            "compound fast clone must not call {forbidden}:\n{fast_clone}"
        );
    }
    assert!(
        fast_clone.contains("store double"),
        "compound fast clone should store a raw double inline:\n{fast_clone}"
    );
    // ... and the SLOW clone still lowers the statements as written, so a
    // failed guard executes the specified evaluation order.
    let slow = &ir[fast_end..];
    assert!(
        slow.contains("for.packed_f64_range_slow"),
        "expected the slow clone to survive:\n{ir}"
    );
}

#[test]
fn a_mutable_leading_binding_is_not_folded() {
    // The fold's argument is that these are the compiler's own immutable
    // compound-assign spills. Flip `mutable` and the loop must stay on the
    // generic path -- this is the test that goes red if that condition is
    // deleted.
    let mut body = compound_alias_body(1, 4, 5, 6);
    if let Stmt::Let { mutable, .. } = &mut body[0] {
        *mutable = true;
    }
    let module = module_with_classes_and_params(
        "compound_alias_mutable.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            untyped_array_let(1, "values", 400),
            Stmt::For {
                init: Some(Box::new(number_let(4, "i", true, int(0)))),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(local(4)),
                    right: Box::new(int(400)),
                }),
                update: Some(increment(4)),
                body,
            },
            Stmt::Return(Some(index_get(1, int(0))), 0),
        ],
    );
    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        !ir.contains("\nfor.packed_f64_range_fast"),
        "a mutable leading binding must not reach the range tier:\n{ir}"
    );
}

#[test]
fn masked_window_dense_store_inlines_raw_store_without_calls() {
    // `for (let i = 0; i < 64; i++) a[i & 7] = i` — a masked static-window
    // store whose RHS is the canonical-i32 counter. The dense range loop must
    // admit it: ONE f64 dense guard at entry (never the i32 tier — a store
    // could break its all-slots-i32 loading proof), and a fast clone whose
    // store is a bare in-window `store double` with NO per-store runtime
    // call, no value check, no barrier.
    let bitand = |left: Expr, right: Expr| Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitAnd,
        left: Box::new(left),
        right: Box::new(right),
    };
    let module = module_with_classes_and_params(
        "masked_window_dense_store.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            number_array_let(1, "values", vec![1, 2, 3, 4, 5, 6, 7, 8]),
            for_loop(
                4,
                int(64),
                vec![array_set(1, bitand(local(4), int(7)), local(4))],
            ),
            Stmt::Return(Some(index_get(1, int(0))), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_range_loop_guard_dense"),
        "masked store loop should get the f64 dense range guard:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_f64_range_loop_guard_dense_i32"),
        "a store-admitting dense loop must skip the i32 guard tier:\n{ir}"
    );
    // Line-anchored: label REFERENCES (`br label %for.packed_f64_range_fast...`)
    // appear mid-line long before the block definitions, which start at
    // column 0.
    let fast_start = ir
        .find("\nfor.packed_f64_range_fast")
        .map(|pos| pos + 1)
        .expect("expected dense fast clone");
    let fast_region_end = ir[fast_start..]
        .find("\nfor.packed_f64_range_slow")
        .map(|off| fast_start + off)
        .unwrap_or(ir.len());
    let fast_clone = &ir[fast_start..fast_region_end];
    for forbidden in [
        "js_typed_feedback_numeric_array_index_set_guard",
        "js_typed_feedback_array_set_f64_extend",
        "js_array_numeric_value_to_raw_f64",
        "js_dyn_index_set_strict",
        "js_write_barrier",
    ] {
        assert!(
            !fast_clone.contains(forbidden),
            "dense fast clone must not call {forbidden}:\n{fast_clone}\n\n{ir}"
        );
    }
    assert!(
        fast_clone.contains("store double"),
        "dense fast clone should store raw doubles inline:\n{fast_clone}\n\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MaskedWindowStore"
                && record["consumer"] == "packed_f64_masked_window_store"
                && record["access_mode"] == "checked_native"
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
        }),
        "expected a checked masked-window store record:\n{artifact:#}"
    );
}

#[test]
fn masked_window_dense_store_admits_float_arithmetic_rhs() {
    // `a[i & 7] = a[(i + 1) & 7] + 0.5` — arithmetic over admitted operands
    // (an in-window masked load and a literal). The fast clone must stay
    // call-free: the RHS lowers to a raw in-window load plus a bare `fadd`,
    // and the store stays the inline range store. This pins the predicate's
    // central claim — that admitted arithmetic never routes through a
    // boxed-result helper.
    let bitand = |left: Expr, right: Expr| Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitAnd,
        left: Box::new(left),
        right: Box::new(right),
    };
    let module = module_with_classes_and_params(
        "masked_window_dense_store_arith.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            number_array_let(1, "values", vec![1, 2, 3, 4, 5, 6, 7, 8]),
            for_loop(
                4,
                int(64),
                vec![array_set(
                    1,
                    bitand(local(4), int(7)),
                    add(
                        index_get(1, bitand(add(local(4), int(1)), int(7))),
                        number(0.5),
                    ),
                )],
            ),
            Stmt::Return(Some(index_get(1, int(0))), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_range_loop_guard_dense"),
        "arith masked store loop should get the f64 dense range guard:\n{ir}"
    );
    let fast_start = ir
        .find("\nfor.packed_f64_range_fast")
        .map(|pos| pos + 1)
        .expect("expected dense fast clone");
    let fast_region_end = ir[fast_start..]
        .find("\nfor.packed_f64_range_slow")
        .map(|off| fast_start + off)
        .unwrap_or(ir.len());
    let fast_clone = &ir[fast_start..fast_region_end];
    for forbidden in [
        "js_typed_feedback_numeric_array_index_set_guard",
        "js_typed_feedback_array_set_f64_extend",
        "js_add",
        "js_dyn_index_set_strict",
    ] {
        assert!(
            !fast_clone.contains(forbidden),
            "arith dense fast clone must not call {forbidden}:\n{fast_clone}\n\n{ir}"
        );
    }
    assert!(
        fast_clone.contains("fadd double") && fast_clone.contains("store double"),
        "arith dense fast clone should be a raw load + fadd + raw store:\n{fast_clone}\n\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MaskedWindowStore"
                && record["consumer"] == "packed_f64_masked_window_store"
                && record["access_mode"] == "checked_native"
        }),
        "expected a checked masked-window store record for the arith RHS:\n{artifact:#}"
    );
}

#[test]
fn masked_window_dense_store_rejects_unproven_rhs() {
    // Same loop, but the RHS is a plain number PARAMETER — numeric by type
    // yet potentially INT32-boxed at runtime, and dense mode has no side
    // exits to catch that. The matcher must refuse the store (no
    // masked-store record, no dense store admission); the store keeps a
    // guarded/generic lowering instead.
    let bitand = |left: Expr, right: Expr| Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitAnd,
        left: Box::new(left),
        right: Box::new(right),
    };
    let module = module_with_classes_and_params(
        "masked_window_dense_store_reject.ts",
        Vec::new(),
        vec![Param {
            byte_offset: 0,
            id: 9,
            name: "v".to_string(),
            ty: Type::Number,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        }],
        Type::Number,
        vec![
            number_array_let(1, "values", vec![1, 2, 3, 4, 5, 6, 7, 8]),
            for_loop(
                4,
                int(64),
                vec![array_set(1, bitand(local(4), int(7)), local(9))],
            ),
            Stmt::Return(Some(index_get(1, int(0))), 0),
        ],
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records
            .iter()
            .any(|record| record["expr_kind"] == "MaskedWindowStore"),
        "an unproven RHS must not reach the masked-window raw store:\n{artifact:#}"
    );
}

#[test]
fn packed_i32_loop_read_materializes_integer_native_load_with_fallback() {
    let module = module_with_classes_and_params(
        "packed_i32_loop_read.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            int32_array_let(1, "values", vec![1, 2, 3]),
            number_let(3, "sum", true, int(0)),
            for_loop(
                4,
                length(1),
                vec![Stmt::Expr(Expr::LocalSet(
                    3,
                    Box::new(bit_or_zero(add(local(3), index_get(1, local(4))))),
                ))],
            ),
            Stmt::Return(Some(local(3)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_i32_array_loop_guard"),
        "packed-i32 loop should use the i32-specific raw numeric layout guard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_i32_fast") && ir.contains("for.packed_i32_slow"),
        "packed-i32 loop should emit fast and slow clones:\n{ir}"
    );
    assert!(
        !ir.contains("for.packed_f64_fast"),
        "Int32[] read loop should be tagged as packed-i32, not packed-f64:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedI32LoopGuard"
                && record["consumer"] == "packed_i32_loop_guard"
                && record["access_mode"] == "checked_native"
                && record_has_array_kind_fact(record, "consumed_facts", "consumed", "packed_i32")
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
        }),
        "expected packed-i32 guard proof record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedI32LoopGuard"
                && record["consumer"] == "packed_i32_loop_fallback"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == "runtime_api"
                && record_has_array_kind_fact(record, "rejected_facts", "rejected", "packed_i32")
                && record_has_raw_f64_layout_fact(record, "rejected_facts", "invalidated")
        }),
        "expected packed-i32 generic fallback evidence:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedI32LoopLoad"
                && record["consumer"] == "packed_i32_loop_load"
                && record["native_rep_name"] == "i32"
                && record["llvm_ty"] == "i32"
                && record["access_mode"] == "checked_native"
                && record_has_array_kind_fact(record, "consumed_facts", "consumed", "packed_i32")
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
                && record_has_note(record, "integer_materialization=fptosi_guarded_packed_i32")
        }),
        "expected packed-i32 loop load to materialize an i32 native value:\n{artifact:#}"
    );
}

#[test]
fn packed_u32_loop_read_materializes_unsigned_native_load_with_fallback() {
    let module = module_with_classes_and_params(
        "packed_u32_loop_read.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            u32_array_let(1, "values", vec![0, 4_000_000_000]),
            number_let(3, "word", true, ushr_zero(int(0))),
            for_loop(
                4,
                length(1),
                vec![Stmt::Expr(Expr::LocalSet(
                    3,
                    Box::new(ushr_zero(index_get(1, local(4)))),
                ))],
            ),
            Stmt::Return(Some(local(3)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_u32_array_loop_guard"),
        "packed-u32 loop should use the u32-specific raw numeric layout guard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_u32_fast") && ir.contains("for.packed_u32_slow"),
        "packed-u32 loop should emit fast and slow clones:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_i32_array_loop_guard")
            && !ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "PerryU32[] read loop should not reuse signed-i32 or f64 loop guards:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedU32LoopGuard"
                && record["consumer"] == "packed_u32_loop_guard"
                && record["access_mode"] == "checked_native"
                && record_has_array_kind_fact(record, "consumed_facts", "consumed", "packed_u32")
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
        }),
        "expected packed-u32 guard proof record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedU32LoopGuard"
                && record["consumer"] == "packed_u32_loop_fallback"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == "runtime_api"
                && record_has_array_kind_fact(record, "rejected_facts", "rejected", "packed_u32")
                && record_has_raw_f64_layout_fact(record, "rejected_facts", "invalidated")
        }),
        "expected packed-u32 generic fallback evidence:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedU32LoopLoad"
                && record["consumer"] == "packed_u32_loop_load"
                && record["native_rep_name"] == "u32"
                && record["llvm_ty"] == "i32"
                && record["access_mode"] == "checked_native"
                && record_has_array_kind_fact(record, "consumed_facts", "consumed", "packed_u32")
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
                && record_has_note(record, "integer_materialization=fptoui_guarded_packed_u32")
        }),
        "expected packed-u32 loop load to materialize a u32 native value:\n{artifact:#}"
    );
}

#[test]
fn packed_i32_loop_store_update_versions_with_side_exit() {
    let module = module_with_classes_and_params(
        "packed_i32_store_update_side_exit.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            int32_array_let(1, "values", vec![1, 2, 3]),
            for_loop(
                4,
                length(1),
                vec![array_set(
                    1,
                    local(4),
                    bit_or_zero(add(index_get(1, local(4)), int(1))),
                )],
            ),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_i32_array_loop_guard"),
        "safe Int32[] store-update loop should get a packed-i32 loop guard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_i32_fast") && ir.contains("for.packed_i32_slow"),
        "safe Int32[] store-update loop should emit fast and slow clones:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "Int32[] store-update loop should not use the packed-f64 loop guard:\n{ir}"
    );
    let fast_start = ir
        .find("for.packed_i32_fast.body")
        .expect("expected packed-i32 fast body");
    let fast_tail = &ir[fast_start..];
    let fast_end = fast_tail
        .find("for.packed_i32_fast.update")
        .map(|offset| fast_start + offset)
        .unwrap_or(ir.len());
    let fast_body = &ir[fast_start..fast_end];
    assert!(
        fast_body.contains("fptosi double") && fast_body.contains("add i32"),
        "packed-i32 store RHS should stay in the i32 lane before the store guard:\n{fast_body}\n\n{ir}"
    );
    assert!(
        !fast_body.contains("js_array_numeric_value_to_raw_f64"),
        "packed-i32 loop body should not canonicalize through the f64 numeric store helper:\n{fast_body}"
    );
    let store_fast_start = ir
        .find("\npacked_i32_loop_store.fast.")
        .map(|pos| pos + 1)
        .expect("expected packed-i32 store fast block");
    let store_fast_tail = &ir[store_fast_start..];
    let store_fast_end = store_fast_tail
        .find("\npacked_i32_loop_store.fallback.")
        .map(|offset| store_fast_start + offset)
        .unwrap_or(ir.len());
    let store_fast = &ir[store_fast_start..store_fast_end];
    assert!(
        store_fast.contains("store double") && !store_fast.contains("js_array_numeric_value_to_raw_f64"),
        "packed-i32 fast store should write the exact f64 slot without f64 canonicalization:\n{store_fast}"
    );

    let fallback_start = ir
        .find("\npacked_i32_loop_store.fallback.")
        .map(|pos| pos + 1)
        .expect("expected packed-i32 store fallback block");
    let fallback_tail = &ir[fallback_start..];
    let fallback_end = fallback_tail
        .find("\n\n")
        .map(|offset| fallback_start + offset)
        .unwrap_or(ir.len());
    let fallback_block = &ir[fallback_start..fallback_end];
    assert!(
        fallback_block.contains("br label %packed_i32.loop.slow.preheader."),
        "packed-i32 store guard failure must side-exit to the slow clone preheader:\n{fallback_block}\n\n{ir}"
    );
    assert!(
        !fallback_block.contains("js_typed_feedback_array_index_set_fallback_boxed"),
        "packed-i32 fast clone must not perform boxed fallback before side-exiting:\n{fallback_block}\n\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedI32LoopStore"
                && record["consumer"] == "packed_i32_loop_store"
                && record["native_rep_name"] == "i32"
                && record["llvm_ty"] == "i32"
                && record["access_mode"] == "checked_native"
                && record_has_array_kind_fact(record, "consumed_facts", "consumed", "packed_i32")
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
                && record_has_note(record, "rhs_i32_store=sitofp_i32_to_raw_f64_slot")
                && record_has_note(record, "store_guard_failure=side_exit_slow_restart")
        }),
        "expected checked packed-i32 loop store record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedI32LoopStore"
                && record["consumer"] == "packed_i32_loop_store_side_exit"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == "runtime_api"
                && record_has_array_kind_fact(record, "rejected_facts", "rejected", "packed_i32")
                && record_has_raw_f64_layout_fact(record, "rejected_facts", "invalidated")
        }),
        "expected packed-i32 store side-exit fallback evidence:\n{artifact:#}"
    );
}

#[test]
fn packed_i32_loop_store_rejects_fractional_number_rhs() {
    let module = module_with_classes_and_params(
        "packed_i32_store_fractional_rhs_rejected.ts",
        Vec::new(),
        vec![param(2, "delta", Type::Number)],
        Type::Number,
        vec![
            int32_array_let(1, "values", vec![1, 2, 3]),
            for_loop(
                4,
                length(1),
                vec![array_set(
                    1,
                    local(4),
                    add(index_get(1, local(4)), local(2)),
                )],
            ),
            Stmt::Return(Some(local(2)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_i32_array_loop_guard"),
        "fractional-capable number RHS must not get a packed-i32 store clone:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "fractional-capable Int32[] store RHS must not fall back to the packed-f64 store clone:\n{ir}"
    );
    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            matches!(
                record["expr_kind"].as_str(),
                Some(
                    "PackedI32LoopStore"
                        | "PackedI32LoopGuard"
                        | "PackedF64LoopStore"
                        | "PackedF64LoopGuard"
                )
            )
        }),
        "fractional-capable Int32[] store should not record packed loop store facts:\n{artifact:#}"
    );
}

/// #5464 follow-up: `PerryU32[]` stores have NO packed-u32 store fast path —
/// the IndexSet lowering routes U32 facts to the generic array-store path
/// (full-value F64 store; every uint32 is exactly representable in f64), and
/// the defensive U32 arm in `lower_packed_numeric_loop_store_value` degrades
/// to the same full-value store instead of `bail!`ing. This pins the fast/slow
/// round-trip equivalence for the unsigned lane: whichever loop clone runs,
/// the stored element is the exact ToUint32 value (`(v + 1) >>> 0`), so a
/// wrap-range update (`4_000_000_000 + 1`) reads back identically — it must
/// never detour through the SIGNED packed-i32 lane, whose `fptosi` would flip
/// values above `i32::MAX` negative.
#[test]
fn packed_u32_loop_store_routes_to_generic_full_value_store() {
    let module = module_with_classes_and_params(
        "packed_u32_store_generic_routing.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            u32_array_let(1, "values", vec![0, 4_000_000_000]),
            for_loop(
                4,
                length(1),
                vec![array_set(
                    1,
                    local(4),
                    ushr_zero(add(index_get(1, local(4)), int(1))),
                )],
            ),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        !ir.contains("packed_u32_loop_store."),
        "PerryU32[] store must not emit a packed-u32 store block (no such fast path):\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_i32_array_loop_guard"),
        "PerryU32[] store loop must not claim the signed packed-i32 guard:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "PackedU32LoopStore"
                || record["consumer"] == "packed_u32_loop_store"
        }),
        "PerryU32[] stores must route to the generic array-store path, not a packed-u32 store:\n{artifact:#}"
    );
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("PackedI32Loop"))
        }),
        "PerryU32[] store loop must not record signed packed-i32 loop facts:\n{artifact:#}"
    );
}

/// `probe()`: `let values: number[] = [-1, 2, -3]; for (let i = 0; i < values.length; i++) values[i] = Math.abs(values[i]); return 0`.
fn packed_f64_unary_math_store_module() -> Module {
    module_with_classes_and_params(
        "packed_f64_unary_math_store_side_exit.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            number_array_let(1, "values", vec![-1, 2, -3]),
            for_loop(
                4,
                length(1),
                vec![array_set(
                    1,
                    local(4),
                    Expr::MathAbs(Box::new(index_get(1, local(4)))),
                )],
            ),
            Stmt::Return(Some(int(0)), 0),
        ],
    )
}

#[test]
fn packed_f64_loop_unary_math_store_versions_with_side_exit() {
    let module = packed_f64_unary_math_store_module();
    let ir =
        compile_ir_for_module_with_opts(module.clone(), with_quiet_sites(empty_opts())).unwrap();
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "unary numeric math store loop should get a packed-f64 loop guard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_f64_fast") && ir.contains("for.packed_f64_slow"),
        "unary numeric math store loop should emit fast and slow clones:\n{ir}"
    );
    assert!(
        ir.contains("call double @llvm.fabs.f64"),
        "fast RHS should lower Math.abs over arr[i] as native f64 math:\n{ir}"
    );
    let fast_body_start = ir
        .find("for.packed_f64_fast.body")
        .expect("expected packed-f64 fast body");
    let fast_body_tail = &ir[fast_body_start..];
    let fast_body_end = fast_body_tail
        .find("for.packed_f64_fast.update")
        .map(|offset| fast_body_start + offset)
        .unwrap_or(ir.len());
    let fast_body = &ir[fast_body_start..fast_body_end];
    assert!(
        !fast_body.contains("js_number_coerce"),
        "packed fast body must not route Math.abs(arr[i]) through JSValue ToNumber:\n{fast_body}\n\n{ir}"
    );
    // The fast clone stores through the inline range store (see the
    // store-update twin above): no per-store guard call remains in it.
    let fast_start = ir
        .find("for.packed_f64_fast")
        .expect("expected packed-f64 fast clone");
    let fast_end = ir
        .find("for.packed_f64_slow")
        .expect("expected packed-f64 slow clone");
    let fast_clone = &ir[fast_start..fast_end];
    assert!(
        !fast_clone.contains("call i32 @js_typed_feedback_numeric_array_index_set_guard"),
        "unary math packed fast clone must not keep a per-store runtime guard call:\n{fast_clone}\n\n{ir}"
    );
    assert!(
        fast_clone.contains("packed_f64_range_store.fast"),
        "unary math packed fast clone should store through the inline range-store block:\n{fast_clone}\n\n{ir}"
    );

    let fallback_start = ir
        .find("\npacked_f64_range_store.side_exit.")
        .map(|pos| pos + 1)
        .expect("expected packed-f64 store side-exit block");
    let fallback_tail = &ir[fallback_start..];
    let fallback_end = fallback_tail
        .find("\n\n")
        .map(|offset| fallback_start + offset)
        .unwrap_or(ir.len());
    let fallback_block = &ir[fallback_start..fallback_end];
    assert!(
        fallback_block.contains("br label %packed_f64.loop.slow.preheader."),
        "unary math packed store guard failure must side-exit to the slow clone preheader:\n{fallback_block}\n\n{ir}"
    );
    assert!(
        !fallback_block.contains("js_typed_feedback_array_index_set_fallback_boxed"),
        "unary math packed fast clone must not perform a boxed fallback before side-exiting:\n{fallback_block}\n\n{ir}"
    );
    let slow_start = ir
        .find("for.packed_f64_slow")
        .expect("expected packed-f64 slow clone");
    assert!(
        ir[slow_start..].contains("call double @js_number_coerce"),
        "unary math packed store side exit must restart in the slow clone that preserves ToNumber semantics:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedF64LoopLoad"
                && record["consumer"] == "packed_f64_loop_load"
                && record["access_mode"] == "checked_native"
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
        }),
        "Math.abs operand arr[i] should use a packed raw-f64 loop load:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedF64RangeLoopStore"
                && record["consumer"] == "packed_f64_range_loop_store"
                && record["access_mode"] == "checked_native"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "store_guard_failure=side_exit_slow_restart")
                        && notes
                            .iter()
                            .any(|note| note == "rhs_unary_math=llvm.fabs.f64")
                })
                && record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
        }),
        "expected checked packed raw-f64 range-store record for unary math RHS:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PackedF64RangeLoopStore"
                && record["consumer"] == "packed_f64_range_loop_store_side_exit"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == "runtime_api"
                && record["fallback_reason"] == "runtime_api"
                && record_has_raw_f64_layout_fact(record, "rejected_facts", "rejected")
        }),
        "expected unary math packed store side-exit fallback evidence:\n{artifact:#}"
    );
}

#[test]
fn packed_f64_loop_rejects_coercive_unary_math_store_rhs() {
    let module = module_with_classes_and_params(
        "packed_f64_unary_math_store_coercion_rejected.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            number_array_let(1, "values", vec![1, 2, 3]),
            for_loop(
                4,
                length(1),
                vec![array_set(
                    1,
                    local(4),
                    Expr::MathAbs(Box::new(Expr::String("2".to_string()))),
                )],
            ),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "Math.abs over a coercive JSValue operand must not get a packed-f64 fast clone:\n{ir}"
    );
    assert!(
        !ir.contains("for.packed_f64_fast"),
        "coercive unary math store body must stay out of the packed-f64 fast clone:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_number_coerce"),
        "negative case must exercise the generic ToNumber-preserving math path:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            matches!(
                record["expr_kind"].as_str(),
                Some(
                    "PackedF64LoopGuard"
                        | "PackedF64LoopStore"
                        | "PackedF64RangeLoopStore"
                        | "PackedF64LoopLoad"
                )
            )
        }),
        "coercive unary math store loop should not record packed-f64 loop facts:\n{artifact:#}"
    );
}

#[test]
fn map_string_number_set_has_use_string_key_specialization() {
    let module = module_with_classes_and_params(
        "map_string_number_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            string_let(2, "key", "key"),
            number_let(3, "value", false, number(7.0)),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Number),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::If {
                condition: Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                },
                then_branch: vec![Stmt::Return(
                    Some(Expr::MapGet {
                        map: Box::new(local(1)),
                        key: Box::new(local(2)),
                    }),
                    0,
                )],
                else_branch: Some(vec![Stmt::Return(Some(Expr::Number(0.0)), 0)]),
            },
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_map_string_number_specialization_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_number"),
        "Map<string, number>.set should lower through the string-key/f64 helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_i32"),
        "Map<string, number>.set should not use the narrower int32 value helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_u32"),
        "Map<string, number>.set should not use the narrower uint32 value helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_f32"),
        "Map<string, number>.set should not use the narrower float32 value helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_map_has_string_key"),
        "Map<string, number>.has should lower through the string-key helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call double @js_map_get_string_key"),
        "Map<string, number>.get should lower through the string-key helper while keeping boxed miss semantics:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set("),
        "specialized map.set path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call double @js_map_get("),
        "specialized map.get path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_map_has("),
        "specialized map.has path should not call the generic helper:\n{probe_ir}"
    );
}

#[test]
fn map_number_key_set_get_has_delete_use_guarded_number_key_specialization() {
    let module = module_with_classes_and_params(
        "map_number_key_specialization.ts",
        Vec::new(),
        vec![
            param(2, "key", Type::Number),
            param(3, "value", Type::Boolean),
        ],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::Number, Type::Boolean),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 4,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::MapGet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
            }),
            Stmt::Expr(Expr::MapDelete {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(4)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = body_ir_section(&ir, "perry_fn_map_number_key_specialization_ts__probe");
    assert!(
        probe_ir.contains("call i32 @js_typed_f64_arg_guard(")
            && probe_ir.contains("call double @js_typed_f64_arg_to_raw("),
        "Map<number, V> specialization should guard then unbox the key to raw f64:\n{probe_ir}"
    );
    for helper in [
        "call i64 @js_map_set_number_key",
        "call i32 @js_map_has_number_key",
        "call double @js_map_get_number_key",
        "call i32 @js_map_delete_number_key",
    ] {
        assert!(
            probe_ir.contains(helper),
            "Map<number, V> should use guarded numeric-key helper {helper}:\n{probe_ir}"
        );
    }
    for fallback in [
        "call i64 @js_map_set(",
        "call i32 @js_map_has(",
        "call double @js_map_get(",
        "call i32 @js_map_delete(",
    ] {
        assert!(
            probe_ir.contains(fallback),
            "numeric-key guard failure must preserve generic fallback {fallback}:\n{probe_ir}"
        );
    }
    for string_helper in [
        "@js_map_set_string_key",
        "@js_map_set_string_bool",
        "@js_map_has_string_key",
        "@js_map_delete_string_key",
    ] {
        assert!(
            !probe_ir.contains(string_helper),
            "numeric-key map lowering must not use string-key helper {string_helper}:\n{probe_ir}"
        );
    }
}

#[test]
fn map_number_key_string_value_set_uses_string_ref_until_slot() {
    let module = module_with_classes_and_params(
        "map_number_string_value_specialization.ts",
        Vec::new(),
        vec![param(2, "key", Type::Number)],
        Type::Boolean,
        vec![
            string_let(3, "value", "value"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::Number, Type::String),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    let probe_ir = body_ir_section(
        &ir,
        "perry_fn_map_number_string_value_specialization_ts__probe",
    );
    assert!(
        probe_ir.contains("call i32 @js_typed_f64_arg_guard(")
            && probe_ir.contains("call double @js_typed_f64_arg_to_raw("),
        "Map<number, string>.set should keep the existing guarded numeric-key path:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i64 @js_get_string_pointer_unified"),
        "proven string values should be unboxed to a raw string handle before the map slot boundary:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i64 @js_map_set_number_key"),
        "Map<number, string>.set should still use the numeric-key helper at the slot boundary:\n{probe_ir}"
    );
    for string_key_helper in [
        "@js_map_set_string_key",
        "@js_map_set_string_string",
        "@js_map_has_string_key",
    ] {
        assert!(
            !probe_ir.contains(string_key_helper),
            "numeric-key string-value lowering must not use string-key helper {string_key_helper}:\n{probe_ir}"
        );
    }

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_typed_value.map_set_number_string"
                && record["native_rep_name"] == "string_ref"
                && record["llvm_ty"] == "i64"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_value_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_set_number_key")
                && record_has_note(record, "value_rep=string_ref")
                && record_has_note(record, "boxed_value_avoided_until_map_slot=true")
        }),
        "expected Map<number, string>.set typed string-value selection record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_number_key.map_set"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.number_key_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_set_number_key")
        }),
        "expected Map<number, string>.set numeric-key selection record:\n{artifact:#}"
    );
}

#[test]
fn map_number_key_string_value_rejects_unproven_value() {
    let module = module_with_classes_and_params(
        "map_number_string_value_rejection.ts",
        Vec::new(),
        vec![param(2, "key", Type::Number), param(3, "value", Type::Any)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::Number, Type::String),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    let probe_ir = body_ir_section(&ir, "perry_fn_map_number_string_value_rejection_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_map_set_number_key"),
        "unproven string values should preserve the guarded numeric-key helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_get_string_pointer_unified"),
        "unproven values must not be unboxed as string refs:\n{probe_ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_typed_value.map_set_number_string_generic"
                && record["native_rep_name"] == "js_value"
                && record_has_type_fact(
                    record,
                    "rejected_facts",
                    "map.string_value_helper",
                    "rejected",
                )
                && record_has_note(record, "generic_helper=js_map_set_number_key")
                && record_has_note(
                    record,
                    "typed_collection_rejected=value_expr_not_definitely_string",
                )
                && record_has_note(record, "value_rep=js_value")
        }),
        "expected Map<number, string>.set unproven string-value rejection record:\n{artifact:#}"
    );
}

#[test]
fn map_string_key_has_delete_specialize_independent_of_value_type() {
    let module = module_with_classes_and_params(
        "map_string_boolean_delete_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Boolean),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Bool(true)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 4,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::MapDelete {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(4)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(
        &ir,
        "perry_fn_map_string_boolean_delete_specialization_ts__probe",
    );
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_bool"),
        "Map<string, boolean>.set should lower through the typed boolean string-key helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_map_has_string_key"),
        "Map<string, boolean>.has should lower through the string-key helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_map_delete_string_key"),
        "Map<string, boolean>.delete should lower through the string-key helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set("),
        "specialized string-key map.set path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_key"),
        "typed boolean string-key map.set path should not call the generic-value string-key helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_map_has("),
        "specialized string-key map.has path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_map_delete("),
        "specialized string-key map.delete path should not call the generic helper:\n{probe_ir}"
    );
}

#[test]
fn map_string_boolean_param_without_native_i1_proof_uses_generic_value_helper() {
    let module = module_with_classes_and_params(
        "map_string_boolean_param_fallback.ts",
        Vec::new(),
        vec![param(3, "value", Type::Boolean)],
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Boolean),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = body_ir_section(&ir, "perry_fn_map_string_boolean_param_fallback_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_key"),
        "annotation-only boolean map values should keep the generic-value string-key helper until a native-i1 proof exists:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_bool"),
        "annotation-only boolean map values must not use the raw bool helper without proof:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set("),
        "static string-key map.set should still avoid the fully generic helper:\n{probe_ir}"
    );
}

#[test]
fn map_string_int32_set_uses_typed_i32_value_helper() {
    let module = module_with_classes_and_params(
        "map_string_int32_value_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Int32),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Integer(42)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(
        &ir,
        "perry_fn_map_string_int32_value_specialization_ts__probe",
    );
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_i32"),
        "Map<string, Int32>.set should lower through the typed int32-value helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_number"),
        "typed int32-value map.set should avoid the f64 number helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set("),
        "typed int32-value map.set should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_key"),
        "typed int32-value map.set should not call the generic-value string-key helper:\n{probe_ir}"
    );
}

#[test]
fn map_string_int32_param_without_native_i32_proof_uses_f64_helper() {
    let module = module_with_classes_and_params(
        "map_string_int32_param_fallback.ts",
        Vec::new(),
        vec![param(3, "value", Type::Int32)],
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Int32),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let symbol = "perry_fn_map_string_int32_param_fallback_ts__probe";
    let probe_ir = body_ir_section(&ir, symbol);
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_number"),
        "annotation-only Int32 values should keep the f64 helper until a native-i32 proof or guard exists:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_i32"),
        "annotation-only Int32 values must not use the raw i32 helper without proof:\n{probe_ir}"
    );

    // (#8094) The annotation is still not a proof — but the guarded entry now
    // supplies one. This is one of the four fixtures named on `body_ir_section`
    // whose `$spec_*` clone lowers differently from its `$generic` sibling, so
    // it carries its own discriminating negative rather than leaning on that
    // helper: the raw i32 helper is admitted ONLY inside a clone whose sole
    // entry ran `js_typed_i32_arg_guard` and passed the argument as a raw
    // `i32`.
    let clone_ir = spec_clone_ir_section(&ir, symbol).expect("guarded clone");
    assert!(
        clone_ir.starts_with(&format!("define internal double @{symbol}$spec_i32(i32 %")),
        "the guarded clone must take the value in a raw i32 slot:\n{clone_ir}"
    );
    assert!(
        clone_ir.contains("call i64 @js_map_set_string_i32")
            && !clone_ir.contains("call i64 @js_map_set_string_number"),
        "the guarded clone should consume its raw i32 proof:\n{clone_ir}"
    );
    let entry_ir = function_ir_section(&ir, symbol);
    assert!(
        guards_i32_arg(&entry_ir)
            && entry_ir.contains(&format!("@{symbol}$spec_i32(i32 "))
            && entry_ir.contains(&format!("@{symbol}$generic(double ")),
        "the public entry must guard before the clone and keep the generic fallback:\n{entry_ir}"
    );
}

#[test]
fn map_string_u32_set_uses_typed_u32_value_helper() {
    let module = module_with_classes_and_params(
        "map_string_u32_value_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Named("PerryU32".to_string())),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Integer(4_000_000_000)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(
        &ir,
        "perry_fn_map_string_u32_value_specialization_ts__probe",
    );
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_u32"),
        "Map<string, PerryU32>.set should lower through the typed uint32-value helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_number"),
        "typed uint32-value map.set should avoid the f64 number helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set("),
        "typed uint32-value map.set should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_key"),
        "typed uint32-value map.set should not call the generic-value string-key helper:\n{probe_ir}"
    );
}

#[test]
fn map_string_u32_param_without_native_u32_proof_uses_generic_value_helper() {
    let module = module_with_classes_and_params(
        "map_string_u32_param_fallback.ts",
        Vec::new(),
        vec![param(3, "value", Type::Named("PerryU32".to_string()))],
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Named("PerryU32".to_string())),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_map_string_u32_param_fallback_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_key"),
        "annotation-only PerryU32 values should keep the generic-value string-key helper until a native-u32 proof or guard exists:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_u32"),
        "annotation-only PerryU32 values must not use the raw u32 helper without proof:\n{probe_ir}"
    );
}

#[test]
fn map_string_f32_set_uses_typed_f32_value_helper() {
    let module = module_with_classes_and_params(
        "map_string_f32_value_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Named("PerryF32".to_string())),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Number(1.5)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(
        &ir,
        "perry_fn_map_string_f32_value_specialization_ts__probe",
    );
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_f32"),
        "Map<string, PerryF32>.set should lower through the typed float32-value helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_number"),
        "typed float32-value map.set should avoid the f64 number helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set("),
        "typed float32-value map.set should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_key"),
        "typed float32-value map.set should not call the generic-value string-key helper:\n{probe_ir}"
    );
}

#[test]
fn map_string_f32_param_without_native_f32_proof_uses_generic_value_helper() {
    let module = module_with_classes_and_params(
        "map_string_f32_param_fallback.ts",
        Vec::new(),
        vec![param(3, "value", Type::Named("PerryF32".to_string()))],
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Named("PerryF32".to_string())),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_map_string_f32_param_fallback_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_key"),
        "annotation-only PerryF32 values should keep the generic-value string-key helper until a native-f32 proof or guard exists:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_f32"),
        "annotation-only PerryF32 values must not use the raw f32 helper without proof:\n{probe_ir}"
    );
}

#[test]
fn map_string_string_set_uses_typed_string_value_helper() {
    let module = module_with_classes_and_params(
        "map_string_string_value_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            string_let(3, "value", "value"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::String),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(
        &ir,
        "perry_fn_map_string_string_value_specialization_ts__probe",
    );
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_string"),
        "Map<string, string>.set should lower through the typed string-value helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set("),
        "specialized string-value map.set path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_key"),
        "typed string-value map.set path should not call the generic-value string-key helper:\n{probe_ir}"
    );
}

#[test]
fn map_string_any_set_uses_generic_value_string_key_helper() {
    let module = module_with_classes_and_params(
        "map_string_any_value_specialization.ts",
        Vec::new(),
        vec![param(3, "value", Type::Any)],
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Any),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(
        &ir,
        "perry_fn_map_string_any_value_specialization_ts__probe",
    );
    assert!(
        probe_ir.contains("call i64 @js_map_set_string_key"),
        "Map<string, any>.set should keep the generic-value string-key helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_string"),
        "unproven string values must not use the typed string-value helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_bool"),
        "unproven values must not use the typed boolean helper:\n{probe_ir}"
    );
}

#[test]
fn map_unproven_number_key_keeps_generic_fallback() {
    let module = module_with_classes_and_params(
        "map_number_unproven_key_generic.ts",
        Vec::new(),
        vec![param(2, "key", Type::Any), param(3, "value", Type::Boolean)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::Number, Type::Boolean),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 4,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::MapDelete {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(4)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = body_ir_section(&ir, "perry_fn_map_number_unproven_key_generic_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_map_set("),
        "Map<number, boolean>.set with an unproven key should keep the generic helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_map_has("),
        "Map<number, boolean>.has with an unproven key should keep the generic helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_map_delete("),
        "Map<number, boolean>.delete with an unproven key should keep the generic helper:\n{probe_ir}"
    );
    for number_helper in [
        "@js_map_set_number_key",
        "@js_map_has_number_key",
        "@js_map_get_number_key",
        "@js_map_delete_number_key",
    ] {
        assert!(
            !probe_ir.contains(number_helper),
            "unproven numeric map keys must not use helper {number_helper}:\n{probe_ir}"
        );
    }
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_bool"),
        "non-string map.set must not use the string-key boolean helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_map_set_string_key"),
        "non-string map.set must not use the string-key helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_map_has_string_key"),
        "non-string map.has must not use the string-key helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_map_delete_string_key"),
        "non-string map.delete must not use the string-key helper:\n{probe_ir}"
    );
}

#[test]
fn artifact_records_map_string_key_helper_selection_and_rejection() {
    let selected_module = module_with_classes_and_params(
        "artifact_map_string_key_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Boolean),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Bool(true)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 4,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::MapDelete {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(4)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(selected_module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapHas"
                && record["consumer"] == "collection_string_key.map_has"
                && record["native_rep_name"] == "string_ref"
                && record["llvm_ty"] == "i64"
                && record["native_value_state"] == "region_local"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_key_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_has_string_key")
                && record_has_note(record, "boxed_key_avoided=true")
        }),
        "expected map.has string-key helper selection record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapDelete"
                && record["consumer"] == "collection_string_key.map_delete"
                && record["native_rep_name"] == "string_ref"
                && record["llvm_ty"] == "i64"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_key_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_delete_string_key")
        }),
        "expected map.delete string-key helper selection record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_bool"
                && record["native_rep_name"] == "i1"
                && record["llvm_ty"] == "i1"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_key_helper",
                    "consumed",
                )
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.boolean_value_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_set_string_bool")
                && record_has_note(record, "value_rep=i1")
                && record_has_note(record, "boxed_key_avoided=true")
                && record_has_note(record, "boxed_value_avoided_until_map_slot=true")
        }),
        "expected map.set typed-boolean string-key helper selection record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_bool_key"
                && record["native_rep_name"] == "string_ref"
                && record_has_note(record, "selected_helper=js_map_set_string_bool")
        }),
        "expected map.set typed-boolean string-key helper key record:\n{artifact:#}"
    );

    let boolean_fallback_module = module_with_classes_and_params(
        "artifact_map_string_boolean_value_rejection.ts",
        Vec::new(),
        vec![param(3, "value", Type::Boolean)],
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Boolean),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );
    let boolean_fallback_artifact = compile_artifact_json_for_module(boolean_fallback_module);
    let boolean_fallback_records = boolean_fallback_artifact["records"].as_array().unwrap();
    assert!(
        boolean_fallback_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_key"
                && record["native_rep_name"] == "string_ref"
                && record_has_note(record, "selected_helper=js_map_set_string_key")
                && record_has_note(record, "boxed_key_avoided=true")
        }),
        "expected annotation-only boolean map.set to use generic-value string-key helper:\n{boolean_fallback_artifact:#}"
    );
    assert!(
        boolean_fallback_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_typed_value.map_set_string_bool_generic"
                && record["native_rep_name"] == "js_value"
                && record_has_type_fact(
                    record,
                    "rejected_facts",
                    "map.boolean_value_helper",
                    "rejected",
                )
                && record_has_note(record, "generic_helper=js_map_set_string_key")
                && record_has_note(record, "typed_collection_rejected=value_expr_not_native_i1")
                && record_has_note(record, "value_rep=js_value")
        }),
        "expected annotation-only boolean map.set typed-value rejection record:\n{boolean_fallback_artifact:#}"
    );

    let selected_i32_value_module = module_with_classes_and_params(
        "artifact_map_string_i32_value_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Int32),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Integer(42)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );
    let i32_value_artifact = compile_artifact_json_for_module(selected_i32_value_module);
    let i32_value_records = i32_value_artifact["records"].as_array().unwrap();
    assert!(
        i32_value_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_i32"
                && record["native_rep_name"] == "i32"
                && record["llvm_ty"] == "i32"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_key_helper",
                    "consumed",
                )
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.int32_value_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_set_string_i32")
                && record_has_note(record, "value_rep=i32")
                && record_has_note(record, "boxed_key_avoided=true")
                && record_has_note(record, "boxed_value_avoided_until_map_slot=true")
        }),
        "expected map.set typed-int32 string-key helper value record:\n{i32_value_artifact:#}"
    );
    assert!(
        i32_value_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_i32_key"
                && record["native_rep_name"] == "string_ref"
                && record_has_note(record, "selected_helper=js_map_set_string_i32")
        }),
        "expected map.set typed-int32 string-key helper key record:\n{i32_value_artifact:#}"
    );

    let selected_u32_value_module = module_with_classes_and_params(
        "artifact_map_string_u32_value_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Named("PerryU32".to_string())),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Integer(4_000_000_000)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );
    let u32_value_artifact = compile_artifact_json_for_module(selected_u32_value_module);
    let u32_value_records = u32_value_artifact["records"].as_array().unwrap();
    assert!(
        u32_value_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_u32"
                && record["native_rep_name"] == "u32"
                && record["llvm_ty"] == "i32"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_key_helper",
                    "consumed",
                )
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.uint32_value_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_set_string_u32")
                && record_has_note(record, "value_rep=u32")
                && record_has_note(record, "boxed_key_avoided=true")
                && record_has_note(record, "boxed_value_avoided_until_map_slot=true")
        }),
        "expected map.set typed-uint32 string-key helper value record:\n{u32_value_artifact:#}"
    );
    assert!(
        u32_value_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_u32_key"
                && record["native_rep_name"] == "string_ref"
                && record_has_note(record, "selected_helper=js_map_set_string_u32")
        }),
        "expected map.set typed-uint32 string-key helper key record:\n{u32_value_artifact:#}"
    );

    let selected_f32_value_module = module_with_classes_and_params(
        "artifact_map_string_f32_value_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Named("PerryF32".to_string())),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Number(1.5)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );
    let f32_value_artifact = compile_artifact_json_for_module(selected_f32_value_module);
    let f32_value_records = f32_value_artifact["records"].as_array().unwrap();
    assert!(
        f32_value_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_f32"
                && record["native_rep_name"] == "f32"
                && record["llvm_ty"] == "float"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_key_helper",
                    "consumed",
                )
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.float32_value_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_set_string_f32")
                && record_has_note(record, "value_rep=f32")
                && record_has_note(record, "boxed_key_avoided=true")
                && record_has_note(record, "boxed_value_avoided_until_map_slot=true")
        }),
        "expected map.set typed-float32 string-key helper value record:\n{f32_value_artifact:#}"
    );
    assert!(
        f32_value_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_f32_key"
                && record["native_rep_name"] == "string_ref"
                && record_has_note(record, "selected_helper=js_map_set_string_f32")
        }),
        "expected map.set typed-float32 string-key helper key record:\n{f32_value_artifact:#}"
    );

    let selected_string_value_module = module_with_classes_and_params(
        "artifact_map_string_value_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            string_let(3, "value", "value"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::String),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );
    let string_value_artifact = compile_artifact_json_for_module(selected_string_value_module);
    let string_value_records = string_value_artifact["records"].as_array().unwrap();
    assert!(
        string_value_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_string"
                && record["native_rep_name"] == "string_ref"
                && record["llvm_ty"] == "i64"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_key_helper",
                    "consumed",
                )
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_value_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_set_string_string")
                && record_has_note(record, "value_rep=string_ref")
                && record_has_note(record, "boxed_key_avoided=true")
                && record_has_note(record, "boxed_value_avoided_until_map_slot=true")
        }),
        "expected map.set typed-string string-key helper value record:\n{string_value_artifact:#}"
    );
    assert!(
        string_value_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_string_key"
                && record["native_rep_name"] == "string_ref"
                && record_has_note(record, "selected_helper=js_map_set_string_string")
        }),
        "expected map.set typed-string string-key helper key record:\n{string_value_artifact:#}"
    );

    let generic_value_module = module_with_classes_and_params(
        "artifact_map_string_any_value_selection.ts",
        Vec::new(),
        vec![param(3, "value", Type::Any)],
        Type::Boolean,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Any),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );
    let generic_value_artifact = compile_artifact_json_for_module(generic_value_module);
    let generic_value_records = generic_value_artifact["records"].as_array().unwrap();
    assert!(
        generic_value_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_string_key"
                && record["native_rep_name"] == "string_ref"
                && record_has_note(record, "selected_helper=js_map_set_string_key")
                && record_has_note(record, "boxed_key_avoided=true")
        }),
        "expected map.set generic-value string-key helper record:\n{generic_value_artifact:#}"
    );

    let selected_get_module = module_with_classes_and_params(
        "artifact_map_string_get_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            string_let(2, "key", "key"),
            number_let(3, "value", false, number(7.0)),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::String, Type::Number),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::If {
                condition: Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                },
                then_branch: vec![Stmt::Return(
                    Some(Expr::MapGet {
                        map: Box::new(local(1)),
                        key: Box::new(local(2)),
                    }),
                    0,
                )],
                else_branch: Some(vec![Stmt::Return(Some(Expr::Number(0.0)), 0)]),
            },
        ],
    );
    let get_artifact = compile_artifact_json_for_module(selected_get_module);
    let get_records = get_artifact["records"].as_array().unwrap();
    assert!(
        get_records.iter().any(|record| {
            record["expr_kind"] == "MapGet"
                && record["consumer"] == "collection_string_key.map_get"
                && record["native_rep_name"] == "string_ref"
                && record["llvm_ty"] == "i64"
                && record_has_type_fact(
                    record,
                    "consumed_facts",
                    "map.string_key_helper",
                    "consumed",
                )
                && record_has_note(record, "selected_helper=js_map_get_string_key")
                && record_has_note(record, "boxed_key_avoided=true")
        }),
        "expected map.get string-key helper selection record:\n{get_artifact:#}"
    );

    let fallback_module = module_with_classes_and_params(
        "artifact_map_non_string_non_number_key_rejection.ts",
        Vec::new(),
        vec![
            param(2, "key", Type::Boolean),
            param(3, "value", Type::Boolean),
        ],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::Boolean, Type::Boolean),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 4,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::MapDelete {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(4)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(fallback_module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_generic"
                && record["native_rep_name"] == "js_value"
                && record_has_type_fact(
                    record,
                    "rejected_facts",
                    "map.string_key_helper",
                    "rejected",
                )
                && record_has_note(record, "generic_helper=js_map_set")
                && record_has_note(
                    record,
                    "typed_collection_rejected=receiver_or_key_not_static_string",
                )
        }),
        "expected map.set non-string-key rejection record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapHas"
                && record["consumer"] == "collection_string_key.map_has_generic"
                && record["native_rep_name"] == "js_value"
                && record_has_type_fact(
                    record,
                    "rejected_facts",
                    "map.string_key_helper",
                    "rejected",
                )
                && record_has_note(record, "generic_helper=js_map_has")
                && record_has_note(
                    record,
                    "typed_collection_rejected=receiver_or_key_not_static_string",
                )
        }),
        "expected map.has non-string-key rejection record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MapDelete"
                && record["consumer"] == "collection_string_key.map_delete_generic"
                && record["native_rep_name"] == "js_value"
                && record_has_type_fact(
                    record,
                    "rejected_facts",
                    "map.string_key_helper",
                    "rejected",
                )
                && record_has_note(record, "generic_helper=js_map_delete")
        }),
        "expected map.delete non-string-key rejection record:\n{artifact:#}"
    );

    let fallback_get_module = module_with_classes_and_params(
        "artifact_map_non_string_non_number_get_rejection.ts",
        Vec::new(),
        vec![
            param(2, "key", Type::Boolean),
            param(3, "value", Type::Number),
        ],
        Type::Number,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::Boolean, Type::Number),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(local(3)),
            }),
            Stmt::If {
                condition: Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                },
                then_branch: vec![Stmt::Return(
                    Some(Expr::MapGet {
                        map: Box::new(local(1)),
                        key: Box::new(local(2)),
                    }),
                    0,
                )],
                else_branch: Some(vec![Stmt::Return(Some(Expr::Number(0.0)), 0)]),
            },
        ],
    );
    let get_artifact = compile_artifact_json_for_module(fallback_get_module);
    let get_records = get_artifact["records"].as_array().unwrap();
    assert!(
        get_records.iter().any(|record| {
            record["expr_kind"] == "MapGet"
                && record["consumer"] == "collection_string_key.map_get_generic"
                && record["native_rep_name"] == "js_value"
                && record_has_type_fact(
                    record,
                    "rejected_facts",
                    "map.string_key_helper",
                    "rejected",
                )
                && record_has_note(record, "generic_helper=js_map_get")
                && record_has_note(
                    record,
                    "typed_collection_rejected=receiver_or_key_not_static_string",
                )
        }),
        "expected map.get non-string-key rejection record:\n{get_artifact:#}"
    );
}

#[test]
fn artifact_records_map_number_key_helper_selection_and_rejection() {
    let selected_module = module_with_classes_and_params(
        "artifact_map_number_key_selection.ts",
        Vec::new(),
        vec![param(2, "key", Type::Number)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::Number, Type::Boolean),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Bool(true)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 4,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::MapDelete {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(4)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(selected_module);
    let records = artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "MapSet",
            "collection_number_key.map_set",
            "js_map_set_number_key",
        ),
        (
            "MapHas",
            "collection_number_key.map_has",
            "js_map_has_number_key",
        ),
        (
            "MapDelete",
            "collection_number_key.map_delete",
            "js_map_delete_number_key",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "f64"
                    && record["llvm_ty"] == "double"
                    && record_has_type_fact(
                        record,
                        "consumed_facts",
                        "map.number_key_helper",
                        "consumed",
                    )
                    && record_has_note(record, &format!("selected_helper={helper}"))
                    && record_has_note(record, "key_rep=raw_f64")
                    && record_has_note(record, "key_guard=js_typed_f64_arg_guard")
            }),
            "expected map numeric-key helper selection record {consumer}:\n{artifact:#}"
        );
    }
    for (expr_kind, consumer, helper) in [
        (
            "MapSet",
            "collection_number_key.map_set_generic",
            "js_map_set",
        ),
        (
            "MapHas",
            "collection_number_key.map_has_generic",
            "js_map_has",
        ),
        (
            "MapDelete",
            "collection_number_key.map_delete_generic",
            "js_map_delete",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "js_value"
                    && record_has_type_fact(
                        record,
                        "rejected_facts",
                        "map.number_key_helper",
                        "rejected",
                    )
                    && record_has_note(record, &format!("generic_helper={helper}"))
                    && record_has_note(record, "typed_collection_rejected=runtime_key_guard_failed")
                    && record_has_note(record, "key_rep=js_value")
            }),
            "expected map numeric-key guarded fallback record {consumer}:\n{artifact:#}"
        );
    }

    let rejected_module = module_with_classes_and_params(
        "artifact_map_number_key_rejection.ts",
        Vec::new(),
        vec![param(2, "key", Type::Any)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "m".to_string(),
                ty: map_type(Type::Number, Type::Boolean),
                mutable: true,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(Expr::Bool(true)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(local(1)),
                    key: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );
    let rejected_artifact = compile_artifact_json_for_module(rejected_module);
    let rejected_records = rejected_artifact["records"].as_array().unwrap();
    assert!(
        rejected_records.iter().any(|record| {
            record["expr_kind"] == "MapSet"
                && record["consumer"] == "collection_string_key.map_set_generic"
                && record_has_note(record, "generic_helper=js_map_set")
                && record_has_note(record, "typed_collection_rejected=receiver_or_key_not_static_string")
        }),
        "unproven numeric-key map path should still record generic fallback evidence:\n{rejected_artifact:#}"
    );
}

#[test]
fn set_string_add_has_delete_use_string_specialization() {
    let module = module_with_classes_and_params(
        "set_string_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "value", "value"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::String),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_set_string_specialization_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_set_add_string"),
        "Set<string>.add should lower through the string helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_has_string"),
        "Set<string>.has should lower through the string helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_delete_string"),
        "Set<string>.delete should lower through the string helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i64 @js_get_string_pointer_unified"),
        "Set<string> selected path should lower proven values to raw StringRef handles before helper calls:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_set_add("),
        "specialized set.add path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_has("),
        "specialized set.has path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_delete("),
        "specialized set.delete path should not call the generic helper:\n{probe_ir}"
    );
}

#[test]
fn set_number_add_has_delete_use_guarded_number_specialization() {
    let module = module_with_classes_and_params(
        "set_number_specialization.ts",
        Vec::new(),
        vec![param(2, "value", Type::Number)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Number),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = body_ir_section(&ir, "perry_fn_set_number_specialization_ts__probe");
    assert!(
        probe_ir.contains("call i32 @js_typed_f64_arg_guard(")
            && probe_ir.contains("call double @js_typed_f64_arg_to_raw("),
        "Set<number> specialization should guard then unbox the value to raw f64:\n{probe_ir}"
    );
    for helper in [
        "call i64 @js_set_add_number",
        "call i32 @js_set_has_number",
        "call i32 @js_set_delete_number",
    ] {
        assert!(
            probe_ir.contains(helper),
            "Set<number> should use guarded numeric helper {helper}:\n{probe_ir}"
        );
    }
    for fallback in [
        "call i64 @js_set_add(",
        "call i32 @js_set_has(",
        "call i32 @js_set_delete(",
    ] {
        assert!(
            probe_ir.contains(fallback),
            "numeric Set guard failure must preserve generic fallback {fallback}:\n{probe_ir}"
        );
    }
}

#[test]
fn set_number_specialization_rejects_unproven_value() {
    let module = module_with_classes_and_params(
        "set_number_unproven.ts",
        Vec::new(),
        vec![param(2, "value", Type::Any)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Number),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Return(
                Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_set_number_unproven_ts__probe");
    for helper in [
        "@js_set_add_number",
        "@js_set_has_number",
        "@js_set_delete_number",
    ] {
        assert!(
            !probe_ir.contains(helper),
            "unproven Set<number> values must not use helper {helper}:\n{probe_ir}"
        );
    }
    assert!(
        probe_ir.contains("call i64 @js_set_add(") && probe_ir.contains("call i32 @js_set_has("),
        "unproven value path should call generic Set helpers:\n{probe_ir}"
    );
}

#[test]
fn set_int32_add_has_delete_use_i32_specialization() {
    let module = module_with_classes_and_params(
        "set_int32_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Int32),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(Expr::Integer(42)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(Expr::Integer(42)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(Expr::Integer(42)),
            }),
            Stmt::Return(Some(local(2)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_set_int32_specialization_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_set_add_i32"),
        "Set<Int32>.add should lower through the raw int32 helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_has_i32"),
        "Set<Int32>.has should lower through the raw int32 helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_delete_i32"),
        "Set<Int32>.delete should lower through the raw int32 helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_set_add("),
        "specialized int32 set.add path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_has("),
        "specialized int32 set.has path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_delete("),
        "specialized int32 set.delete path should not call the generic helper:\n{probe_ir}"
    );
}

#[test]
fn set_int32_param_without_native_i32_proof_uses_generic_helpers() {
    let module = module_with_classes_and_params(
        "set_int32_param_fallback.ts",
        Vec::new(),
        vec![param(2, "value", Type::Int32)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Int32),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let symbol = "perry_fn_set_int32_param_fallback_ts__probe";
    let probe_ir = body_ir_section(&ir, symbol);
    assert!(
        probe_ir.contains("call i64 @js_set_add("),
        "annotation-only Int32 Set.add should keep the generic helper until a native-i32 proof exists:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_has("),
        "annotation-only Int32 Set.has should keep the generic helper until a native-i32 proof exists:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_delete("),
        "annotation-only Int32 Set.delete should keep the generic helper until a native-i32 proof exists:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_set_add_i32"),
        "annotation-only Int32 Set.add must not use the raw int32 helper without proof:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_has_i32"),
        "annotation-only Int32 Set.has must not use the raw int32 helper without proof:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_delete_i32"),
        "annotation-only Int32 Set.delete must not use the raw int32 helper without proof:\n{probe_ir}"
    );

    // (#8094) The annotation is still not a proof — the guarded entry is.
    // Another of the four fixtures named on `body_ir_section`, and it pins the
    // limit: the raw int32 Set helpers are admitted ONLY inside a clone whose
    // sole entry ran `js_typed_i32_arg_guard` and handed over a raw `i32`.
    let clone_ir = spec_clone_ir_section(&ir, symbol).expect("guarded clone");
    assert!(
        clone_ir.starts_with(&format!("define internal double @{symbol}$spec_i32(i32 %")),
        "the guarded clone must take the value in a raw i32 slot:\n{clone_ir}"
    );
    for (raw, generic) in [
        ("call i64 @js_set_add_i32", "call i64 @js_set_add("),
        ("call i32 @js_set_has_i32", "call i32 @js_set_has("),
        ("call i32 @js_set_delete_i32", "call i32 @js_set_delete("),
    ] {
        assert!(
            clone_ir.contains(raw) && !clone_ir.contains(generic),
            "the guarded clone should consume its raw i32 proof for {raw}:\n{clone_ir}"
        );
    }
    let entry_ir = function_ir_section(&ir, symbol);
    assert!(
        guards_i32_arg(&entry_ir)
            && entry_ir.contains(&format!("@{symbol}$spec_i32(i32 "))
            && entry_ir.contains(&format!("@{symbol}$generic(double ")),
        "the public entry must guard before the clone and keep the generic fallback:\n{entry_ir}"
    );
}

#[test]
fn set_u32_add_has_delete_use_u32_specialization() {
    let module = module_with_classes_and_params(
        "set_u32_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Named("PerryU32".to_string())),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(Expr::Integer(4_000_000_000)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(Expr::Integer(4_000_000_000)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(Expr::Integer(4_000_000_000)),
            }),
            Stmt::Return(Some(local(2)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_set_u32_specialization_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_set_add_u32"),
        "Set<PerryU32>.add should lower through the raw uint32 helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_has_u32"),
        "Set<PerryU32>.has should lower through the raw uint32 helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_delete_u32"),
        "Set<PerryU32>.delete should lower through the raw uint32 helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_set_add("),
        "specialized uint32 set.add path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_has("),
        "specialized uint32 set.has path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_delete("),
        "specialized uint32 set.delete path should not call the generic helper:\n{probe_ir}"
    );
}

#[test]
fn set_u32_param_without_native_u32_proof_uses_generic_helpers() {
    let module = module_with_classes_and_params(
        "set_u32_param_fallback.ts",
        Vec::new(),
        vec![param(2, "value", Type::Named("PerryU32".to_string()))],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Named("PerryU32".to_string())),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_set_u32_param_fallback_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_set_add("),
        "annotation-only PerryU32 Set.add should keep the generic helper until a native-u32 proof exists:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_has("),
        "annotation-only PerryU32 Set.has should keep the generic helper until a native-u32 proof exists:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_delete("),
        "annotation-only PerryU32 Set.delete should keep the generic helper until a native-u32 proof exists:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_set_add_u32"),
        "annotation-only PerryU32 Set.add must not use the raw u32 helper without proof:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_has_u32"),
        "annotation-only PerryU32 Set.has must not use the raw u32 helper without proof:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_delete_u32"),
        "annotation-only PerryU32 Set.delete must not use the raw u32 helper without proof:\n{probe_ir}"
    );
}

#[test]
fn set_f32_add_has_delete_use_f32_specialization() {
    let module = module_with_classes_and_params(
        "set_f32_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Named("PerryF32".to_string())),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(Expr::Number(1.5)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(Expr::Number(1.5)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(Expr::Number(1.5)),
            }),
            Stmt::Return(Some(local(2)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_set_f32_specialization_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_set_add_f32"),
        "Set<PerryF32>.add should lower through the raw float32 helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_has_f32"),
        "Set<PerryF32>.has should lower through the raw float32 helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_delete_f32"),
        "Set<PerryF32>.delete should lower through the raw float32 helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_set_add("),
        "specialized float32 set.add path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_has("),
        "specialized float32 set.has path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_delete("),
        "specialized float32 set.delete path should not call the generic helper:\n{probe_ir}"
    );
}

#[test]
fn set_f32_param_without_native_f32_proof_uses_generic_helpers() {
    let module = module_with_classes_and_params(
        "set_f32_param_fallback.ts",
        Vec::new(),
        vec![param(2, "value", Type::Named("PerryF32".to_string()))],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Named("PerryF32".to_string())),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_set_f32_param_fallback_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_set_add("),
        "annotation-only PerryF32 Set.add should keep the generic helper until a native-f32 proof exists:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_has("),
        "annotation-only PerryF32 Set.has should keep the generic helper until a native-f32 proof exists:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_delete("),
        "annotation-only PerryF32 Set.delete should keep the generic helper until a native-f32 proof exists:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_set_add_f32"),
        "annotation-only PerryF32 Set.add must not use the raw f32 helper without proof:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_has_f32"),
        "annotation-only PerryF32 Set.has must not use the raw f32 helper without proof:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_delete_f32"),
        "annotation-only PerryF32 Set.delete must not use the raw f32 helper without proof:\n{probe_ir}"
    );
}

#[test]
fn set_boolean_add_has_delete_use_bool_specialization() {
    let module = module_with_classes_and_params(
        "set_boolean_specialization.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Boolean),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(Expr::Bool(true)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(Expr::Bool(true)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(Expr::Bool(true)),
            }),
            Stmt::Return(Some(local(2)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_set_boolean_specialization_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_set_add_bool"),
        "Set<boolean>.add should lower through the raw boolean helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_has_bool"),
        "Set<boolean>.has should lower through the raw boolean helper:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_delete_bool"),
        "Set<boolean>.delete should lower through the raw boolean helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_set_add("),
        "specialized boolean set.add path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_has("),
        "specialized boolean set.has path should not call the generic helper:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_delete("),
        "specialized boolean set.delete path should not call the generic helper:\n{probe_ir}"
    );
}

#[test]
fn set_boolean_param_without_native_i1_proof_uses_generic_helpers() {
    let module = module_with_classes_and_params(
        "set_boolean_param_fallback.ts",
        Vec::new(),
        vec![param(2, "value", Type::Boolean)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Boolean),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let probe_ir = body_ir_section(&ir, "perry_fn_set_boolean_param_fallback_ts__probe");
    assert!(
        probe_ir.contains("call i64 @js_set_add("),
        "annotation-only boolean Set.add should keep the generic helper until a native-i1 proof exists:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_has("),
        "annotation-only boolean Set.has should keep the generic helper until a native-i1 proof exists:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("call i32 @js_set_delete("),
        "annotation-only boolean Set.delete should keep the generic helper until a native-i1 proof exists:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i64 @js_set_add_bool"),
        "annotation-only boolean Set.add must not use the raw bool helper without proof:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_has_bool"),
        "annotation-only boolean Set.has must not use the raw bool helper without proof:\n{probe_ir}"
    );
    assert!(
        !probe_ir.contains("call i32 @js_set_delete_bool"),
        "annotation-only boolean Set.delete must not use the raw bool helper without proof:\n{probe_ir}"
    );
}

#[test]
fn artifact_records_set_string_key_helper_selection_and_rejection() {
    let selected_module = module_with_classes_and_params(
        "artifact_set_string_key_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            string_let(2, "value", "value"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::String),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(selected_module);
    let records = artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_string_key.set_add",
            "js_set_add_string",
        ),
        (
            "SetHas",
            "collection_string_key.set_has",
            "js_set_has_string",
        ),
        (
            "SetDelete",
            "collection_string_key.set_delete",
            "js_set_delete_string",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "string_ref"
                    && record["llvm_ty"] == "i64"
                    && record_has_type_fact(
                        record,
                        "consumed_facts",
                        "set.string_key_helper",
                        "consumed",
                    )
                    && record_has_note(record, &format!("selected_helper={helper}"))
                    && record_has_note(record, "boxed_key_avoided=true")
            }),
            "expected {consumer} string-key helper selection record:\n{artifact:#}"
        );
    }
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_typed_value.set_add_string",
            "js_set_add_string",
        ),
        (
            "SetHas",
            "collection_typed_value.set_has_string",
            "js_set_has_string",
        ),
        (
            "SetDelete",
            "collection_typed_value.set_delete_string",
            "js_set_delete_string",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "string_ref"
                    && record["llvm_ty"] == "i64"
                    && record_has_type_fact(
                        record,
                        "consumed_facts",
                        "set.string_value_helper",
                        "consumed",
                    )
                    && record_has_note(record, &format!("selected_helper={helper}"))
                    && record_has_note(record, "value_rep=string_ref")
                    && record_has_note(record, "boxed_value_avoided_until_set_slot=true")
            }),
            "expected {consumer} string-value helper selection record:\n{artifact:#}"
        );
    }

    let fallback_module = module_with_classes_and_params(
        "artifact_set_non_string_key_rejection.ts",
        Vec::new(),
        vec![param(2, "value", Type::Number)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Any),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(fallback_module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "SetHas"
                && record["consumer"] == "collection_string_key.set_has_generic"
                && record["native_rep_name"] == "js_value"
                && record_has_type_fact(
                    record,
                    "rejected_facts",
                    "set.string_key_helper",
                    "rejected",
                )
                && record_has_note(record, "generic_helper=js_set_has")
                && record_has_note(
                    record,
                    "typed_collection_rejected=receiver_or_value_not_static_string",
                )
        }),
        "expected set.has non-string rejection record:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "SetDelete"
                && record["consumer"] == "collection_string_key.set_delete_generic"
                && record["native_rep_name"] == "js_value"
                && record_has_type_fact(
                    record,
                    "rejected_facts",
                    "set.string_key_helper",
                    "rejected",
                )
                && record_has_note(record, "generic_helper=js_set_delete")
        }),
        "expected set.delete non-string rejection record:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_set_number_value_helper_selection_and_rejection() {
    let selected_module = module_with_classes_and_params(
        "artifact_set_number_value_selection.ts",
        Vec::new(),
        vec![param(2, "value", Type::Number)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Number),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(selected_module);
    let records = artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_number_value.set_add",
            "js_set_add_number",
        ),
        (
            "SetHas",
            "collection_number_value.set_has",
            "js_set_has_number",
        ),
        (
            "SetDelete",
            "collection_number_value.set_delete",
            "js_set_delete_number",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "f64"
                    && record["llvm_ty"] == "double"
                    && record_has_type_fact(
                        record,
                        "consumed_facts",
                        "set.number_value_helper",
                        "consumed",
                    )
                    && record_has_note(record, &format!("selected_helper={helper}"))
                    && record_has_note(record, "value_rep=raw_f64")
                    && record_has_note(record, "value_guard=js_typed_f64_arg_guard")
            }),
            "expected Set<number> helper selection record {consumer}:\n{artifact:#}"
        );
    }
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_number_value.set_add_generic",
            "js_set_add",
        ),
        (
            "SetHas",
            "collection_number_value.set_has_generic",
            "js_set_has",
        ),
        (
            "SetDelete",
            "collection_number_value.set_delete_generic",
            "js_set_delete",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "js_value"
                    && record_has_type_fact(
                        record,
                        "rejected_facts",
                        "set.number_value_helper",
                        "rejected",
                    )
                    && record_has_note(record, &format!("generic_helper={helper}"))
                    && record_has_note(
                        record,
                        "typed_collection_rejected=runtime_value_guard_failed",
                    )
                    && record_has_note(record, "value_rep=js_value")
            }),
            "expected Set<number> guarded fallback record {consumer}:\n{artifact:#}"
        );
    }

    let rejected_module = module_with_classes_and_params(
        "artifact_set_number_value_rejection.ts",
        Vec::new(),
        vec![param(2, "value", Type::Any)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Number),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Return(
                Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
                0,
            ),
        ],
    );
    let rejected_artifact = compile_artifact_json_for_module(rejected_module);
    let rejected_records = rejected_artifact["records"].as_array().unwrap();
    assert!(
        rejected_records.iter().any(|record| {
            record["expr_kind"] == "SetAdd"
                && record["consumer"] == "collection_number_value.set_add_generic"
                && record["native_rep_name"] == "js_value"
                && record_has_type_fact(
                    record,
                    "rejected_facts",
                    "set.number_value_helper",
                    "rejected",
                )
                && record_has_note(record, "generic_helper=js_set_add")
                && record_has_note(record, "typed_collection_rejected=value_expr_not_numeric")
        }),
        "expected unproven Set<number> value rejection record:\n{rejected_artifact:#}"
    );
}

#[test]
fn artifact_records_set_int32_value_helper_selection_and_rejection() {
    let selected_module = module_with_classes_and_params(
        "artifact_set_int32_value_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Int32),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(Expr::Integer(7)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(Expr::Integer(7)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(Expr::Integer(7)),
            }),
            Stmt::Return(Some(local(2)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(selected_module);
    let records = artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_typed_value.set_add_i32",
            "js_set_add_i32",
        ),
        (
            "SetHas",
            "collection_typed_value.set_has_i32",
            "js_set_has_i32",
        ),
        (
            "SetDelete",
            "collection_typed_value.set_delete_i32",
            "js_set_delete_i32",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "i32"
                    && record["llvm_ty"] == "i32"
                    && record_has_type_fact(
                        record,
                        "consumed_facts",
                        "set.int32_value_helper",
                        "consumed",
                    )
                    && record_has_note(record, &format!("selected_helper={helper}"))
                    && record_has_note(record, "value_rep=i32")
                    && record_has_note(record, "boxed_value_avoided_until_set_slot=true")
            }),
            "expected {consumer} int32-value helper selection record:\n{artifact:#}"
        );
    }

    let fallback_module = module_with_classes_and_params(
        "artifact_set_int32_value_rejection.ts",
        Vec::new(),
        vec![param(2, "value", Type::Int32)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Int32),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );
    let fallback_artifact = compile_artifact_json_for_module(fallback_module);
    let fallback_records = fallback_artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_typed_value.set_add_generic",
            "js_set_add",
        ),
        (
            "SetHas",
            "collection_typed_value.set_has_generic",
            "js_set_has",
        ),
        (
            "SetDelete",
            "collection_typed_value.set_delete_generic",
            "js_set_delete",
        ),
    ] {
        assert!(
            fallback_records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "js_value"
                    && record_has_type_fact(
                        record,
                        "rejected_facts",
                        "set.int32_value_helper",
                        "rejected",
                    )
                    && record_has_note(record, &format!("generic_helper={helper}"))
                    && record_has_note(
                        record,
                        "typed_collection_rejected=value_expr_not_native_i32",
                    )
                    && record_has_note(record, "value_rep=js_value")
            }),
            "expected {consumer} int32-value helper rejection record:\n{fallback_artifact:#}"
        );
    }
}

#[test]
fn artifact_records_set_u32_value_helper_selection_and_rejection() {
    let selected_module = module_with_classes_and_params(
        "artifact_set_u32_value_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Named("PerryU32".to_string())),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(Expr::Integer(4_000_000_000)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(Expr::Integer(4_000_000_000)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(Expr::Integer(4_000_000_000)),
            }),
            Stmt::Return(Some(local(2)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(selected_module);
    let records = artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_typed_value.set_add_u32",
            "js_set_add_u32",
        ),
        (
            "SetHas",
            "collection_typed_value.set_has_u32",
            "js_set_has_u32",
        ),
        (
            "SetDelete",
            "collection_typed_value.set_delete_u32",
            "js_set_delete_u32",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "u32"
                    && record["llvm_ty"] == "i32"
                    && record_has_type_fact(
                        record,
                        "consumed_facts",
                        "set.uint32_value_helper",
                        "consumed",
                    )
                    && record_has_note(record, &format!("selected_helper={helper}"))
                    && record_has_note(record, "value_rep=u32")
                    && record_has_note(record, "boxed_value_avoided_until_set_slot=true")
            }),
            "expected {consumer} uint32-value helper selection record:\n{artifact:#}"
        );
    }

    let fallback_module = module_with_classes_and_params(
        "artifact_set_u32_value_rejection.ts",
        Vec::new(),
        vec![param(2, "value", Type::Named("PerryU32".to_string()))],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Named("PerryU32".to_string())),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );
    let fallback_artifact = compile_artifact_json_for_module(fallback_module);
    let fallback_records = fallback_artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_typed_value.set_add_generic",
            "js_set_add",
        ),
        (
            "SetHas",
            "collection_typed_value.set_has_generic",
            "js_set_has",
        ),
        (
            "SetDelete",
            "collection_typed_value.set_delete_generic",
            "js_set_delete",
        ),
    ] {
        assert!(
            fallback_records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "js_value"
                    && record_has_type_fact(
                        record,
                        "rejected_facts",
                        "set.uint32_value_helper",
                        "rejected",
                    )
                    && record_has_note(record, &format!("generic_helper={helper}"))
                    && record_has_note(
                        record,
                        "typed_collection_rejected=value_expr_not_native_u32",
                    )
                    && record_has_note(record, "value_rep=js_value")
            }),
            "expected {consumer} uint32-value helper rejection record:\n{fallback_artifact:#}"
        );
    }
}

#[test]
fn artifact_records_set_f32_value_helper_selection_and_rejection() {
    let selected_module = module_with_classes_and_params(
        "artifact_set_f32_value_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Named("PerryF32".to_string())),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(Expr::Number(1.5)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(Expr::Number(1.5)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(Expr::Number(1.5)),
            }),
            Stmt::Return(Some(local(2)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(selected_module);
    let records = artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_typed_value.set_add_f32",
            "js_set_add_f32",
        ),
        (
            "SetHas",
            "collection_typed_value.set_has_f32",
            "js_set_has_f32",
        ),
        (
            "SetDelete",
            "collection_typed_value.set_delete_f32",
            "js_set_delete_f32",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "f32"
                    && record["llvm_ty"] == "float"
                    && record_has_type_fact(
                        record,
                        "consumed_facts",
                        "set.float32_value_helper",
                        "consumed",
                    )
                    && record_has_note(record, &format!("selected_helper={helper}"))
                    && record_has_note(record, "value_rep=f32")
                    && record_has_note(record, "boxed_value_avoided_until_set_slot=true")
            }),
            "expected {consumer} float32-value helper selection record:\n{artifact:#}"
        );
    }

    let fallback_module = module_with_classes_and_params(
        "artifact_set_f32_value_rejection.ts",
        Vec::new(),
        vec![param(2, "value", Type::Named("PerryF32".to_string()))],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Named("PerryF32".to_string())),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );
    let fallback_artifact = compile_artifact_json_for_module(fallback_module);
    let fallback_records = fallback_artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_typed_value.set_add_generic",
            "js_set_add",
        ),
        (
            "SetHas",
            "collection_typed_value.set_has_generic",
            "js_set_has",
        ),
        (
            "SetDelete",
            "collection_typed_value.set_delete_generic",
            "js_set_delete",
        ),
    ] {
        assert!(
            fallback_records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "js_value"
                    && record_has_type_fact(
                        record,
                        "rejected_facts",
                        "set.float32_value_helper",
                        "rejected",
                    )
                    && record_has_note(record, &format!("generic_helper={helper}"))
                    && record_has_note(
                        record,
                        "typed_collection_rejected=value_expr_not_native_f32",
                    )
                    && record_has_note(record, "value_rep=js_value")
            }),
            "expected {consumer} float32-value helper rejection record:\n{fallback_artifact:#}"
        );
    }
}

#[test]
fn artifact_records_set_boolean_value_helper_selection_and_rejection() {
    let selected_module = module_with_classes_and_params(
        "artifact_set_boolean_value_selection.ts",
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Boolean),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(Expr::Bool(true)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(Expr::Bool(true)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(Expr::Bool(true)),
            }),
            Stmt::Return(Some(local(2)), 0),
        ],
    );
    let artifact = compile_artifact_json_for_module(selected_module);
    let records = artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_typed_value.set_add_bool",
            "js_set_add_bool",
        ),
        (
            "SetHas",
            "collection_typed_value.set_has_bool",
            "js_set_has_bool",
        ),
        (
            "SetDelete",
            "collection_typed_value.set_delete_bool",
            "js_set_delete_bool",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "i1"
                    && record["llvm_ty"] == "i1"
                    && record_has_type_fact(
                        record,
                        "consumed_facts",
                        "set.boolean_value_helper",
                        "consumed",
                    )
                    && record_has_note(record, &format!("selected_helper={helper}"))
                    && record_has_note(record, "value_rep=i1")
                    && record_has_note(record, "boxed_value_avoided_until_set_slot=true")
            }),
            "expected {consumer} boolean-value helper selection record:\n{artifact:#}"
        );
    }

    let fallback_module = module_with_classes_and_params(
        "artifact_set_boolean_value_rejection.ts",
        Vec::new(),
        vec![param(2, "value", Type::Boolean)],
        Type::Boolean,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "s".to_string(),
                ty: set_type(Type::Boolean),
                mutable: true,
                init: Some(Expr::SetNew),
            },
            Stmt::Expr(Expr::SetAdd {
                set_id: 1,
                value: Box::new(local(2)),
            }),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "present".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::SetHas {
                    set: Box::new(local(1)),
                    value: Box::new(local(2)),
                }),
            },
            Stmt::Expr(Expr::SetDelete {
                set: Box::new(local(1)),
                value: Box::new(local(2)),
            }),
            Stmt::Return(Some(local(3)), 0),
        ],
    );
    let fallback_artifact = compile_artifact_json_for_module(fallback_module);
    let fallback_records = fallback_artifact["records"].as_array().unwrap();
    for (expr_kind, consumer, helper) in [
        (
            "SetAdd",
            "collection_typed_value.set_add_generic",
            "js_set_add",
        ),
        (
            "SetHas",
            "collection_typed_value.set_has_generic",
            "js_set_has",
        ),
        (
            "SetDelete",
            "collection_typed_value.set_delete_generic",
            "js_set_delete",
        ),
    ] {
        assert!(
            fallback_records.iter().any(|record| {
                record["expr_kind"] == expr_kind
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == "js_value"
                    && record_has_type_fact(
                        record,
                        "rejected_facts",
                        "set.boolean_value_helper",
                        "rejected",
                    )
                    && record_has_note(record, &format!("generic_helper={helper}"))
                    && record_has_note(record, "typed_collection_rejected=value_expr_not_native_i1")
                    && record_has_note(record, "value_rep=js_value")
            }),
            "expected {consumer} boolean-value helper rejection record:\n{fallback_artifact:#}"
        );
    }
}

#[test]
fn packed_f64_loop_rejects_nonnumeric_store_then_later_read() {
    let module = module_with_classes_and_params(
        "packed_f64_nonnumeric_store_then_read.ts",
        Vec::new(),
        Vec::new(),
        Type::Number,
        vec![
            number_array_let(1, "values", vec![1, 2, 3]),
            for_loop(
                4,
                length(1),
                vec![
                    array_set(1, local(4), Expr::String("x".to_string())),
                    Stmt::Expr(index_get(1, local(4))),
                ],
            ),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "nonnumeric store before a later read must not get a packed-f64 clone:\n{ir}"
    );
    assert!(
        !ir.contains("for.packed_f64_fast"),
        "nonnumeric store/read body must not be emitted under the packed-f64 fast clone:\n{ir}"
    );
    // The guarded store's F64-kind cold arm notes through
    // `js_array_note_numeric_write_value` (the note and the stored value).
    assert!(
        ir.contains("call void @js_array_note_numeric_write(")
            || ir.contains("call double @js_array_note_numeric_write_value("),
        "nonnumeric store into a numeric array must invalidate the raw-f64 layout:\n{ir}"
    );
    assert!(
        guards_array_read_inline(&ir),
        "later numeric-array read should be guarded independently after the layout-changing store:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            matches!(
                record["expr_kind"].as_str(),
                Some(
                    "PackedF64LoopGuard"
                        | "PackedF64LoopStore"
                        | "PackedF64RangeLoopStore"
                        | "PackedF64LoopLoad"
                )
            )
        }),
        "nonnumeric store/read loop should not record packed-f64 loop facts:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "NumericArrayIndexGet"
                && record["consumer"] == "js_array_numeric_get_f64_unboxed"
                && record["access_mode"] == "checked_native"
        }),
        "later read should use its own guarded numeric-array get, not a packed-loop raw load:\n{artifact:#}"
    );
}

#[test]
fn packed_f64_loop_rejects_store_then_read_invalidation_shape() {
    let module = module_with_classes_and_params(
        "packed_f64_store_fallback_then_read.ts",
        Vec::new(),
        vec![param(2, "value", Type::Number)],
        Type::Number,
        vec![
            number_array_let(1, "values", vec![1, 2, 3]),
            number_let(3, "sum", true, int(0)),
            for_loop(
                4,
                length(1),
                vec![
                    array_set(1, local(4), local(2)),
                    Stmt::Expr(Expr::LocalSet(
                        3,
                        Box::new(add(local(3), index_get(1, local(4)))),
                    )),
                ],
            ),
            Stmt::Return(Some(local(3)), 0),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module.clone(), empty_opts()).unwrap();
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "store-then-read loops must not get a packed-f64 clone whose store fallback could invalidate later raw loads:\n{ir}"
    );
    assert!(
        !ir.contains("for.packed_f64_fast"),
        "unsafe store-then-read loop body must not be emitted under the packed-f64 fast clone:\n{ir}"
    );
    assert!(
        ir.contains("call i32 @js_typed_feedback_numeric_array_index_set_guard"),
        "test must exercise the guarded numeric array store path:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_typed_feedback_array_index_set_fallback_boxed"),
        "numeric store must retain the boxed fallback that invalidates raw-f64 layout:\n{ir}"
    );
    assert!(
        guards_array_read_inline(&ir),
        "later read should be guarded independently after the fallback-capable store:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            matches!(
                record["expr_kind"].as_str(),
                Some(
                    "PackedF64LoopGuard"
                        | "PackedF64LoopStore"
                        | "PackedF64RangeLoopStore"
                        | "PackedF64LoopLoad"
                )
            )
        }),
        "store-bearing loop should not record packed-f64 loop facts:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "NumericArrayIndexSet"
                && record["consumer"] == "js_typed_feedback_array_index_set_fallback_boxed"
                && record["access_mode"] == "dynamic_fallback"
                && record_has_raw_f64_layout_fact(record, "rejected_facts", "invalidated")
        }),
        "numeric store fallback must invalidate raw-f64 layout:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "NumericArrayIndexGet"
                && record["consumer"] == "js_array_numeric_get_f64_unboxed"
                && record["access_mode"] == "checked_native"
        }),
        "later read should use its own guarded numeric-array get, not a packed-loop raw load:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_array_push_value_bits_before_slot_store() {
    let module = module_with_classes_and_params(
        "artifact_array_push_slot_js_value_bits.ts",
        Vec::new(),
        vec![
            param(1, "xs", Type::Array(Box::new(Type::Any))),
            param(2, "value", Type::Any),
        ],
        Type::Number,
        vec![
            Stmt::Expr(Expr::ArrayPush {
                array_id: 1,
                value: Box::new(local(2)),
                field_writeback: None,
            }),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ArrayPush"
                && record["consumer"] == "array_push.slot_value_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["llvm_ty"] == "i64"
                && record["access_mode"].is_null()
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str()
                            == Some("boxed_at=array_push_slot_or_runtime_helper_edge")
                    })
                })
        }),
        "expected array.push slot store to consume js_value_bits before boxing at the helper edge:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "lower_expr_native_js_value_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["llvm_ty"] == "i64"
                && record["native_abi_type"].is_null()
        }),
        "expected array.push value to be selected through the js_value_bits native lowering lane:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_dynamic_property_set_value_bits_before_helper() {
    // #9459: STRICT. The subject is a representation invariant -- the RHS stays
    // in `js_value_bits` until the runtime helper edge boxes it -- and it is
    // asserted here on the strict tail. The sloppy tail is a different runtime
    // entry (`js_put_value_set(..., 0)`, so a rejected sloppy `[[Set]]` is a
    // silent no-op) and gets its own twin below, because a representation
    // invariant that holds on only one of two tails is not an invariant.
    let module = strict_module_with_classes_and_params(
        "artifact_property_set_slot_js_value_bits.ts",
        Vec::new(),
        vec![param(1, "obj", Type::Any), param(2, "value", Type::Any)],
        Type::Number,
        vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(local(1)),
                property: "field".to_string(),
                value: Box::new(local(2)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PropertySet"
                && record["consumer"] == "property_set.dynamic_value_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["llvm_ty"] == "i64"
                && record["native_value_state"] == "region_local"
                && record["access_mode"].is_null()
                && record_has_note(record, "boxed_at=dynamic_property_set_helper_edge")
        }),
        "expected dynamic property-set RHS to stay as js_value_bits before the helper edge:\n{artifact:#}"
    );
}

/// #9459: the sloppy twin of the test above.
///
/// Same module, `is_strict: false`. The representation contract is identical --
/// the RHS is lowered by `lower_value_for_dynamic_property_set` and stays
/// `js_value_bits` until the helper edge. #9495: the two modes share one tail
/// (`js_put_value_set` with the assignment's own `Throw` flag), so the labels
/// are the same too; the twin stays so that the invariant is asserted on both
/// values of the flag rather than on one.
#[test]
fn artifact_records_sloppy_dynamic_property_set_value_bits_before_helper() {
    let module = module_with_classes_and_params(
        "artifact_property_set_slot_js_value_bits_sloppy.ts",
        Vec::new(),
        vec![param(1, "obj", Type::Any), param(2, "value", Type::Any)],
        Type::Number,
        vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(local(1)),
                property: "field".to_string(),
                value: Box::new(local(2)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "PropertySet"
                && record["consumer"] == "property_set.dynamic_value_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["llvm_ty"] == "i64"
                && record["native_value_state"] == "region_local"
                && record["access_mode"].is_null()
                && record_has_note(record, "boxed_at=dynamic_property_set_helper_edge")
        }),
        "expected sloppy dynamic property-set RHS to stay as js_value_bits before the helper edge:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_dynamic_index_set_value_bits_before_helper() {
    let module = module_with_classes_and_params(
        "artifact_index_set_slot_js_value_bits.ts",
        Vec::new(),
        vec![
            param(1, "obj", Type::Any),
            param(2, "key", Type::Any),
            param(3, "value", Type::Any),
        ],
        Type::Number,
        vec![
            Stmt::Expr(Expr::index_set_at(
                Box::new(local(1)),
                Box::new(local(2)),
                Box::new(local(3)),
                0,
            )),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "IndexSet"
                && record["consumer"] == "index_set.dynamic_value_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["llvm_ty"] == "i64"
                && record["native_value_state"] == "region_local"
                && record["access_mode"].is_null()
                && record_has_note(record, "boxed_at=polymorphic_index_set_helper_edge")
        }),
        "expected dynamic index-set RHS to stay as js_value_bits before the polymorphic helper edge:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_array_runtime_key_index_set_value_bits_before_helper() {
    let module = module_with_classes_and_params(
        "artifact_array_runtime_key_index_set_js_value_bits.ts",
        Vec::new(),
        vec![
            param(1, "xs", Type::Array(Box::new(Type::Any))),
            param(3, "value", Type::Any),
        ],
        Type::Number,
        vec![
            number_let(2, "key", false, number(1.5)),
            Stmt::Expr(Expr::index_set_at(
                Box::new(local(1)),
                Box::new(local(2)),
                Box::new(local(3)),
                0,
            )),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "IndexSet"
                && record["consumer"] == "index_set.array_runtime_key_value_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["llvm_ty"] == "i64"
                && record["native_value_state"] == "region_local"
                && record_has_note(record, "boxed_at=array_runtime_key_set_helper_edge")
        }),
        "expected array runtime-key index-set RHS to stay as js_value_bits before the helper edge:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_direct_f64_to_js_value_bits_for_write_barrier() {
    let module = module_with_classes_and_params(
        "artifact_write_barrier_f64_to_js_value_bits.ts",
        Vec::new(),
        vec![param(1, "xs", Type::Array(Box::new(Type::Any)))],
        Type::Number,
        vec![
            string_let(2, "key", "key"),
            number_let(3, "value", false, number(1.5)),
            Stmt::Expr(Expr::index_set_at(
                Box::new(local(1)),
                Box::new(local(2)),
                Box::new(local(3)),
                0,
            )),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_js_value_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["native_abi_transition"]["from_native_rep"] == "f64"
                && record["native_abi_transition"]["to_native_rep"] == "js_value_bits"
                && record["native_abi_transition"]["op"] == "none"
                && record["native_abi_transition"]["lossy"] == false
        }),
        "expected direct f64 -> js_value_bits materialization for write barrier:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "write_barrier.child_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["native_value_state"] == "region_local"
        }),
        "expected write barrier to consume js_value_bits:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_direct_i1_to_js_value_bits_for_write_barrier() {
    let module = module_with_classes_and_params(
        "artifact_write_barrier_i1_to_js_value_bits.ts",
        Vec::new(),
        vec![param(1, "xs", Type::Array(Box::new(Type::Any)))],
        Type::Number,
        vec![
            string_let(2, "key", "key"),
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "value".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::Bool(true)),
            },
            Stmt::Expr(Expr::index_set_at(
                Box::new(local(1)),
                Box::new(local(2)),
                Box::new(local(3)),
                0,
            )),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "materialize_js_value_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["native_abi_transition"]["from_native_rep"] == "i1"
                && record["native_abi_transition"]["to_native_rep"] == "js_value_bits"
                && record["native_abi_transition"]["op"] == "bool_to_js_value"
                && record["native_abi_transition"]["lossy"] == false
        }),
        "expected direct i1 -> js_value_bits materialization for write barrier:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "write_barrier.child_bits"
                && record["native_rep_name"] == "js_value_bits"
                && record["native_value_state"] == "region_local"
        }),
        "expected write barrier to consume js_value_bits:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_static_write_barrier_elision_for_primitive_array_store() {
    let module = module_with_classes_and_params(
        "artifact_write_barrier_elided_primitive.ts",
        Vec::new(),
        vec![param(1, "xs", Type::Array(Box::new(Type::Any)))],
        Type::Number,
        vec![
            string_let(2, "key", "key"),
            Stmt::Expr(Expr::index_set_at(
                Box::new(local(1)),
                Box::new(local(2)),
                Box::new(Expr::Bool(true)),
                0,
            )),
            Stmt::Return(Some(int(0)), 0),
        ],
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "WriteBarrierElided"
                && record["consumer"] == "write_barrier.elided_non_pointer_child"
                && record["native_rep_name"] == "js_value"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note.as_str() == Some("reason=statically_non_pointer_child"))
                })
        }),
        "expected static primitive write-barrier elision record:\n{artifact:#}"
    );
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "WriteBarrier"
                && record["consumer"] == "write_barrier.child_bits"
        }),
        "primitive child store should not emit a write-barrier child-bits record:\n{artifact:#}"
    );
    assert_eq!(
        artifact["summary"]["write_barrier_elided_count"]
            .as_u64()
            .unwrap_or(0),
        1,
        "expected write-barrier elision summary count:\n{artifact:#}"
    );
}

fn boxed_local_capture_module(name: &str) -> Module {
    module(
        name,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 10,
                name: "cell".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 11,
                name: "writer".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Closure {
                    type_params: Vec::new(),
                    byte_offset: 0,
                    func_id: 30,
                    params: Vec::new(),
                    return_type: Type::Any,
                    body: vec![
                        Stmt::Expr(Expr::LocalSet(10, Box::new(Expr::Array(Vec::new(), None)))),
                        Stmt::Return(Some(local(10)), 0),
                    ],
                    captures: vec![10],
                    mutable_captures: vec![10],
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
            Stmt::Return(Some(local(11)), 0),
        ],
    )
}

fn boxed_local_storage_module(name: &str, init: Expr, replacement: Expr) -> Module {
    module(
        name,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 10,
                name: "cell".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(init),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 11,
                name: "writer".to_string(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::Closure {
                    type_params: Vec::new(),
                    byte_offset: 0,
                    func_id: 30,
                    params: Vec::new(),
                    return_type: Type::Any,
                    body: vec![
                        Stmt::Expr(Expr::LocalSet(10, Box::new(replacement))),
                        Stmt::Return(Some(local(10)), 0),
                    ],
                    captures: vec![10],
                    mutable_captures: vec![10],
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
            Stmt::Return(Some(local(11)), 0),
        ],
    )
}

/// A derived-from-builtin class whose constructor never calls `super()`:
/// `new AbruptDerived()` is statically abrupt. Lowering emits `js_throw_reference_error_this_before_super`
/// followed by `unreachable`, ending the current block.
fn abrupt_derived_classes() -> Vec<Class> {
    // A builtin base keeps the constructor inline at the `new` site (see
    // `force_ctor_call` in `lower_call/new.rs`), so the no-`super()` throw
    // lands in the caller's block rather than in a separate constructor
    // function.
    let mut derived = class(91, "AbruptDerived", Vec::new());
    derived.extends_name = Some("Map".to_string());
    derived.constructor = Some(Function {
        byte_offset: 0,
        id: 92,
        name: "AbruptDerived_constructor".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body: Vec::new(),
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    vec![derived]
}

fn abrupt_operand() -> Expr {
    Expr::New {
        byte_end: 0,
        class_name: "AbruptDerived".to_string(),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        cap_args_appended: 0,
    }
}

#[test]
fn abrupt_captured_local_assignment_does_not_emit_orphan_write_barrier() {
    // A statically abrupt operand (`new` of a derived class that never calls
    // `super()`) lowers to a runtime throw followed by `unreachable`.  The enclosing LocalSet must not create its post-store
    // write-barrier blocks after that terminator: the store and its SSA inputs
    // were never emitted, so such a block is unreachable *and* refers to
    // undefined registers (the Pi agent bundle exposed this at LLVM parse
    // time).
    let replacement = abrupt_operand();
    let mut module = boxed_local_storage_module(
        "abrupt_captured_local_set_barrier.ts",
        Expr::Array(Vec::new(), None),
        replacement,
    );
    module.classes = abrupt_derived_classes();
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    let throw = ir
        .find("call double @js_throw_reference_error_this_before_super")
        .expect("the abrupt operand should lower to its runtime throw");
    let function_tail = &ir[throw..];
    let function_end = function_tail
        .find("\n}\n")
        .expect("throwing closure should have a complete definition");
    let throwing_body = &function_tail[..function_end];

    assert!(
        throwing_body.contains("\n  unreachable"),
        "fixture should terminate the assignment before its store:\n{throwing_body}"
    );
    // #11450: the store after the throw is lowered into a predecessor-less
    // block (dead code), so whatever it emits must be well-formed IR rather
    // than a barrier naming registers dropped from the terminated block.
    assert_code_after_abrupt_operand_is_dead(throwing_body);
    perry_codegen::testing::verify_ir(&ir, "abrupt_captured_local_set_barrier")
        .unwrap_or_else(|e| panic!("LLVM verifier rejected the module: {e}\n{ir}"));
}

/// Everything lowered after an abrupt operand's `unreachable` sits in a
/// predecessor-less continuation block (`ctor.return.after*` for the inlined
/// no-`super()` constructor used here), which no branch targets (#11450).
///
/// #10812's entry-level stack-guard check creates its `stack_guard.ok` block
/// *before* the function body (including the throw) is lowered into it, and
/// creates the paired `stack_guard.overflow` block right after — so that
/// live, unrelated block can now render, by block-creation order, textually
/// between the throw's `unreachable` and the dead `ctor.return.after`
/// block below it. That is harmless (it is reached from the guard's
/// fast-path branch, not from anything after the throw), so the check below
/// only looks at the throw's *own* block — the text up to the next block
/// label, whatever that label turns out to be — rather than assuming the
/// dead block is textually adjacent.
fn assert_code_after_abrupt_operand_is_dead(after_throw: &str) {
    let throw_block_tail: String = after_throw
        .lines()
        .skip(1) // the `call double @js_throw_reference_error_this_before_super()` line itself
        .take_while(|l| !(l.ends_with(':') && !l.starts_with(' ')))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        throw_block_tail.trim_end().ends_with("unreachable"),
        "the throw's own block must terminate in `unreachable`:\n{after_throw}"
    );
    let dead_label = after_throw
        .lines()
        .find_map(|l| {
            l.strip_suffix(':')
                .filter(|l| l.starts_with("ctor.return.after"))
        })
        .unwrap_or_else(|| panic!("no dead continuation block after the throw:\n{after_throw}"));
    assert!(
        !after_throw.contains(&format!("label %{dead_label}")),
        "the dead continuation block must have no predecessors:\n{after_throw}"
    );
}

#[test]
fn abrupt_constructor_argument_stops_anonymous_object_construction() {
    // Closed object literals are `new __AnonShape_*(field0, field1, ...)` by
    // the time codegen sees them.  Claude Code returns an object whose first
    // field constructs a statically abrupt operand and whose second field
    // constructs an Int32Array.  The operand emits throw + unreachable, so the
    // later field, allocation and constructor diamond must not be emitted:
    // their definitions would be dropped from the terminated block while the
    // newly-created blocks still used their registers.
    let mut record = class(
        80,
        "__AnonShape_abrupt_constructor_arg",
        vec![
            class_field("worker", Type::Any),
            class_field("stamp", Type::Any),
        ],
    );
    record.constructor = Some(Function {
        byte_offset: 0,
        id: 81,
        name: "__AnonShape_abrupt_constructor_arg_constructor".to_string(),
        type_params: Vec::new(),
        params: vec![
            param(82, "worker", Type::Any),
            param(83, "stamp", Type::Any),
        ],
        return_type: Type::Any,
        body: vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "worker".to_string(),
                value: Box::new(local(82)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "stamp".to_string(),
                value: Box::new(local(83)),
                byte_offset: 0,
                byte_end: 0,
            }),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let module = module_with_classes_and_params(
        "abrupt_anonymous_object_constructor_arg.ts",
        {
            let mut classes = abrupt_derived_classes();
            classes.push(record);
            classes
        },
        vec![param(99, "filename", Type::Any)],
        Type::Any,
        vec![Stmt::Return(
            Some(Expr::New {
                byte_end: 0,
                class_name: "__AnonShape_abrupt_constructor_arg".to_string(),
                args: vec![abrupt_operand(), Expr::Array(Vec::new(), None)],
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
            }),
            0,
        )],
    );
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    let body = probe_body(&ir);
    let throw = body
        .find("call double @js_throw_reference_error_this_before_super")
        .expect("the abrupt operand should emit its runtime throw");
    let after_throw = &body[throw..];

    assert!(
        after_throw.contains("\n  unreachable"),
        "the dynamic Worker fallback must terminate the path:\n{after_throw}"
    );
    // #11450: the later field, allocation and constructor diamond are lowered
    // into a predecessor-less block after the throw. They are dead, and the
    // module must verify: none of them may name a register dropped from the
    // terminated block.
    assert_code_after_abrupt_operand_is_dead(after_throw);
    perry_codegen::testing::verify_ir(&ir, "abrupt_anonymous_object_constructor_arg")
        .unwrap_or_else(|e| panic!("LLVM verifier rejected the module: {e}\n{ir}"));
}

fn boxed_param_capture_module(name: &str) -> Module {
    module_with_classes_and_params(
        name,
        Vec::new(),
        vec![
            param(20, "cell", Type::Any),
            Param {
                byte_offset: 0,
                id: 22,
                name: "arguments".to_string(),
                ty: Type::Any,
                default: None,
                decorators: Vec::new(),
                is_rest: true,
                arguments_object: Some(ArgumentsObjectMeta {
                    strict: false,
                    simple_parameters: true,
                    mapped_parameter_ids: vec![(0, 20)],
                    restricted_callee: false,
                }),
            },
        ],
        Type::Any,
        vec![Stmt::Return(Some(local(22)), 0)],
    )
}

/// A boxed local read in its declaring function is decided inline from the
/// cell: a range test (the slot's entry sentinels fail it), one header-word
/// compare (box kind, unforwarded, one payload word) and the value load. The
/// checked accessor stays only on the cold arm, which a failed test or a TDZ
/// sentinel reaches. Sabotage: lowering the read straight to
/// `js_box_get_bits` again drops every `local_box.*` block.
#[test]
fn boxed_local_read_loads_the_cell_inline_and_keeps_the_accessor_cold() {
    // The declaring function reads `cell` after the closure that writes it.
    let mut module = boxed_local_capture_module("boxed_local_inline_read_ir.ts");
    *module.functions[0].body.last_mut().unwrap() = Stmt::Return(Some(local(10)), 0);
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    let block = |label: &str| -> String {
        let start = ir
            .find(&format!("\n{label}"))
            .unwrap_or_else(|| panic!("missing block {label}:\n{ir}"));
        let body = &ir[start + 1..];
        let end = body.find("\n\n").unwrap_or(body.len());
        body[..end].to_string()
    };
    let cell = block("local_box.cell");
    let box_word =
        ((perry_abi::GC_HEADER_SIZE as u64 + 8) << 32) | u64::from(perry_abi::GC_TYPE_BOX);
    let mask =
        (0xFFFF_FFFF_0000_0000u64 | (u64::from(perry_abi::GC_FLAG_FORWARDED) << 8) | 0xFF) as i64;
    assert!(cell.contains("load i64, ptr"), "{cell}");
    assert!(cell.contains(&mask.to_string()), "{cell}");
    assert!(cell.contains(&box_word.to_string()), "{cell}");
    let value = block("local_box.value");
    assert!(value.contains("load i64, ptr"), "{value}");
    assert!(
        value.contains(perry_codegen::nanbox::TAG_TDZ_I64),
        "{value}"
    );
    assert!(!value.contains("@js_box_get_bits"), "{value}");
    let checked = block("local_box.checked");
    assert!(checked.contains("@js_box_get_bits"), "{checked}");
}

#[test]
fn boxed_local_slot_uses_i64_js_value_bits_until_helper_edges() {
    // Asserts the SHADOW-STACK spelling of the box-pointer slot: a plain
    // `store i64 <bits>, ptr %slot`. Under native roots the same slot is a
    // `ptr addrspace(1)` alloca and the store is `store ptr addrspace(1)
    // %rs4gc.sN` — the identical root, a different lowering (#7493).
    let _pin = NativeRootsPin::shadow();
    let module = boxed_local_capture_module("boxed_local_js_value_bits_ir.ts");
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    let box_alloc = ir
        .find("call i64 @js_box_alloc_bits")
        .expect("fixture should allocate a mutable-capture box");
    // The initializer's array literal is born by the inline nursery bump
    // (`arena_state.*` / `arrlit.*` blocks) or, outlined, `js_array_alloc`:
    // whichever begins first ends the box-slot initialization.
    let first_array_alloc = [
        "call i64 @js_array_alloc",
        "call ptr @js_inline_arena_state",
        "\narena_state.",
        "\narrlit.",
    ]
    .iter()
    .filter_map(|marker| ir[box_alloc..].find(marker))
    .min()
    .map(|offset| box_alloc + offset)
    .expect("fixture should lower the initializer after storing the box pointer");
    let slot_init = &ir[box_alloc..first_array_alloc];

    assert!(
        slot_init.contains("store i64 "),
        "box pointer slot should be stored as i64 before helper edges:\n{slot_init}\n\n{ir}"
    );
    assert!(
        !slot_init.contains("store double "),
        "box pointer slot init must not materialize as a double store:\n{slot_init}\n\n{ir}"
    );
    assert!(
        !slot_init.contains("bitcast i64"),
        "box pointer slot init should not bitcast to double before storage:\n{slot_init}\n\n{ir}"
    );
    assert!(
        ir.contains(" = alloca i64"),
        "boxed local should allocate an i64 slot:\n{ir}"
    );
    assert!(
        ir.contains(" = load i64, ptr "),
        "boxed local reads should load the box pointer as i64:\n{ir}"
    );
    assert!(
        ir.contains("call void @js_box_set_bits(i64 ")
            && ir.contains("call i64 @js_box_get_bits(i64 "),
        "runtime box helpers should use i64 JSValueBits payload edges:\n{ir}"
    );
    for old_helper in [
        "call i64 @js_box_alloc(double",
        "call void @js_box_set(i64 ",
        "call double @js_box_get(i64 ",
    ] {
        assert!(
            !ir.contains(old_helper),
            "boxed local storage should not use old f64 helper edge {old_helper}:\n{ir}"
        );
    }
    // Payloads crossing the box-bits ABI must be i64 JSValueBits, never a raw
    // `double`. A value coming from the `lower_expr` double ABI is bitcast to
    // bits before it reaches the helper; a value already in i64 form — a raw
    // pointer/handle, or a constant that lowering folds straight to bits (e.g.
    // the `undefined` slot default `0x7FFC000000000001`) — needs no bitcast.
    // Either way, no `double`-typed operand may reach a bits helper. (The
    // explicit `bitcast double ... to i64` this previously required is elided
    // when the source is already bits — main's constant/pointer lowering now
    // emits the slot default directly as i64, so we assert the invariant
    // instead of one particular instruction sequence.)
    let box_bits_payloads_are_i64 = ir
        .lines()
        .filter(|line| line.contains("@js_box_set_bits(") || line.contains("@js_box_alloc_bits("))
        .all(|line| !line.contains("double"));
    assert!(
        box_bits_payloads_are_i64,
        "box-bits ABI payloads must be i64 JSValueBits, never a raw double:\n{ir}"
    );
    assert!(
        ir.contains("bitcast i64 ") && ir.contains(" to double"),
        "boxed reads should bitcast JSValueBits back to the lower_expr double ABI:\n{ir}"
    );
    assert!(
        ir.contains("call i64 @js_closure_get_capture_bits")
            && ir.contains("call i64 @js_closure_alloc_small"),
        "generated boxed capture traffic should bulk initialize exact i64 box capture slots:\n{ir}"
    );
    for old_helper in [
        "call void @js_closure_set_capture_f64",
        "call double @js_closure_get_capture_f64",
    ] {
        assert!(
            !ir.contains(old_helper),
            "generated boxed capture traffic should not use old f64 helper edge {old_helper}:\n{ir}"
        );
    }
}

#[test]
fn tdz_numeric_const_read_is_not_constant_folded() {
    let mut fixture = module("tdz_numeric_const.ts", Vec::new());
    fixture.init = vec![
        Stmt::PreallocateTdzBoxes(vec![9]),
        Stmt::Expr(Expr::LocalGet(9)),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 9,
            name: "value".to_string(),
            ty: Type::Number,
            mutable: false,
            init: Some(Expr::Number(42.0)),
        },
    ];

    let ir = String::from_utf8(compile_module(&fixture, empty_opts()).unwrap()).unwrap();
    // The property under test is that the read goes through a BOX — which is
    // what carries the TDZ check — not which helper spells it. #9721 added
    // `js_box_get_bits_named`, which additionally passes the binding name so
    // the thrown ReferenceError can identify it. Both variants perform the same
    // check, so pinning only the older spelling made a strictly better error
    // message look like a lost guard.
    // A preallocated binding lives in a scope object: the read is an inline
    // slot load whose TDZ sentinel compare branches to the trusted accessor.
    assert!(
        ir.contains("call i64 @js_box_get_bits(i64 ")
            || ir.contains("call i64 @js_box_get_bits_named(i64 ")
            || ir.contains("call i64 @js_box_get_bits_trusted(i64 ")
            || ir.contains("call i64 @js_box_get_bits_trusted_named(i64 "),
        "the pre-declaration read must retain the TDZ box check:\n{ir}"
    );
    // And the read must not be folded to the value the later `Let` installs.
    assert!(
        !ir.contains("double 4.200000e+01"),
        "the pre-declaration read must NOT be constant-folded to its later value:\n{ir}"
    );
}

/// #11826: a module-level TDZ check reads the binding's global, which starts
/// out as the TDZ sentinel. Neither the global's initial value nor the
/// checked operand may be the constant the declarator installs later (the
/// lesson of the #9762 revert above), or a read before the declaration would
/// pass the check and see 42.
#[test]
fn module_tdz_check_reads_the_sentinel_seeded_global_not_the_folded_constant() {
    let body = vec![Stmt::Return(
        Some(Expr::Sequence(vec![
            perry_hir::tdz_check::check(9, "value", 0),
            Expr::LocalGet(9),
        ])),
        0,
    )];
    let mut fixture = module("module_tdz_check.ts", body);
    fixture.init = vec![Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 9,
        name: "value".to_string(),
        ty: Type::Number,
        mutable: false,
        init: Some(Expr::Number(42.0)),
    }];
    let ir = String::from_utf8(compile_module(&fixture, empty_opts()).unwrap()).unwrap();
    let global = ir
        .lines()
        .find(|line| line.starts_with("@perry_global_") && line.contains("__9 ="))
        .unwrap_or_else(|| panic!("the checked binding must live in a module global:\n{ir}"));
    assert!(
        global.to_ascii_uppercase().contains("7FFC000000000011"),
        "the checked binding's global must start as TAG_TDZ, not undefined or 42: {global}"
    );
    assert!(
        ir.contains("icmp eq i64 %") && ir.contains("9222246136947933201"),
        "the check compares the global's bits with TAG_TDZ:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_throw_reference_error_tdz(double"),
        "a dead-zone read raises the TDZ ReferenceError:\n{ir}"
    );
}

#[test]
fn boxed_param_home_preserves_jsvalue_before_cell_pointer() {
    // Asserts the SHADOW-STACK spelling of the box-pointer slot: a plain
    // `store i64 <bits>, ptr %slot`. Under native roots the same slot is a
    // `ptr addrspace(1)` alloca and the store is `store ptr addrspace(1)
    // %rs4gc.sN` — the identical root, a different lowering (#7493).
    let _pin = NativeRootsPin::shadow();
    let module = boxed_param_capture_module("boxed_param_js_value_bits_ir.ts");
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    let box_alloc = ir
        .find("call i64 @js_box_alloc_bits(i64 ")
        .expect("fixture should allocate a mutable-capture param box");
    let store_i64 = ir[box_alloc..]
        .find("store i64 ")
        .map(|offset| box_alloc + offset)
        .expect("fixture should store the param box pointer as i64");
    let param_slot = &ir[box_alloc..store_i64];

    assert!(
        ir[..box_alloc].contains(" = alloca i64"),
        "boxed param should allocate an i64 slot before js_box_alloc_bits:\n{ir}"
    );
    assert!(
        !param_slot.contains("store double ") && !param_slot.contains("bitcast i64"),
        "boxed param slot setup must not materialize the box pointer as double:\n{param_slot}\n\n{ir}"
    );
    let home = ir[..box_alloc]
        .lines()
        .find_map(|line| line.trim().strip_prefix("store double %arg20, ptr "))
        .expect("the incoming parameter must retain its JSValue encoding in the root home");
    let reload = ir[..box_alloc]
        .lines()
        .find(|line| line.ends_with(&format!(" = load double, ptr {home}")))
        .expect("boxing must reread the JSValue home after earlier allocations");
    let reload_value = reload.trim().split(" = ").next().unwrap();
    assert!(
        ir[..box_alloc].contains(&format!("bitcast double {reload_value} to i64")),
        "the reloaded JSValue becomes bits only at the box-value helper edge"
    );
    assert!(
        ir[store_i64..]
            .lines()
            .next()
            .unwrap()
            .ends_with(&format!(", ptr {home}")),
        "the raw cell pointer replaces the value in the same root home"
    );
    assert!(
        !ir.contains("call i64 @js_box_alloc(double"),
        "boxed param allocation should not use old f64 payload helper:\n{ir}"
    );
}

#[test]
fn boxed_jsvalue_storage_uses_bits_helpers_for_strings_objects_and_tags() {
    let short_string_expr = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(Expr::String("a".to_string())),
        right: Box::new(Expr::String("b".to_string())),
    };
    let cases = [
        (
            "heap_string",
            boxed_local_storage_module(
                "boxed_heap_string_bits.ts",
                Expr::String("captured".to_string()),
                Expr::String("replacement".to_string()),
            ),
            "js_string_from_bytes",
        ),
        (
            "short_string_candidate",
            boxed_local_storage_module(
                "boxed_short_string_bits.ts",
                short_string_expr.clone(),
                short_string_expr,
            ),
            "js_string_concat_box",
        ),
        (
            "object",
            boxed_local_storage_module(
                "boxed_object_bits.ts",
                Expr::Object(vec![(
                    "kind".to_string(),
                    Expr::String("object".to_string()),
                )]),
                Expr::Object(vec![("next".to_string(), Expr::Bool(true))]),
            ),
            "js_object_alloc",
        ),
        (
            "tagged_primitive",
            boxed_local_storage_module(
                "boxed_tagged_primitive_bits.ts",
                Expr::Null,
                Expr::Bool(true),
            ),
            "bitcast double 0x7FFC000000000002 to i64",
        ),
    ];

    for (label, module, marker) in cases {
        let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
        assert!(
            ir.contains(marker),
            "fixture {label} should exercise marker {marker}:\n{ir}"
        );
        for helper in [
            "call i64 @js_box_alloc_bits(i64 ",
            "call void @js_box_set_bits(i64 ",
            "call i64 @js_box_get_bits(i64 ",
        ] {
            assert!(
                ir.contains(helper),
                "boxed {label} storage should use bits helper {helper}:\n{ir}"
            );
        }
        for old_helper in [
            "call i64 @js_box_alloc(double",
            "call void @js_box_set(i64 ",
            "call double @js_box_get(i64 ",
        ] {
            assert!(
                !ir.contains(old_helper),
                "boxed {label} storage should not use old f64 helper edge {old_helper}:\n{ir}"
            );
        }
    }
}

#[test]
fn artifact_records_boxed_local_slot_as_js_value_bits() {
    let artifact = compile_artifact_json_for_module(boxed_local_capture_module(
        "artifact_boxed_local_bits.ts",
    ));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "BoxedLocalSlot"
                && record["consumer"] == "boxed_let.box_ptr_slot"
                && record["local_id"] == 10
                && record["native_rep_name"] == "js_value_bits"
                && record["llvm_ty"] == "i64"
                && record["native_value_state"] == "region_local"
                && record["materialization_reason"].is_null()
                && record["native_abi_type"].is_null()
        }),
        "expected boxed local slot js_value_bits artifact record:\n{artifact:#}"
    );
    assert!(
        artifact["summary"]["js_value_bits_count"]
            .as_u64()
            .unwrap_or(0)
            >= 1,
        "expected boxed local slot to contribute to js_value_bits summary:\n{artifact:#}"
    );
}

fn compiler_private_async_control_body() -> Vec<Stmt> {
    vec![
        Stmt::PreallocateBoxes(vec![10, 11, 12]),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 10,
            name: "__gen_state".to_string(),
            ty: Type::Number,
            mutable: true,
            init: Some(Expr::Number(0.0)),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 11,
            name: "__gen_done".to_string(),
            ty: Type::Boolean,
            mutable: true,
            init: Some(Expr::Bool(false)),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 12,
            name: "__gen_executing".to_string(),
            ty: Type::Boolean,
            mutable: true,
            init: Some(Expr::Bool(false)),
        },
        Stmt::If {
            condition: Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Eq,
                left: Box::new(Expr::LocalGet(10)),
                right: Box::new(Expr::Number(0.0)),
            },
            then_branch: vec![
                Stmt::Expr(Expr::LocalSet(10, Box::new(Expr::Number(1.0)))),
                Stmt::Expr(Expr::LocalSet(11, Box::new(Expr::Bool(true)))),
            ],
            else_branch: None,
        },
        Stmt::If {
            condition: Expr::LocalGet(11),
            then_branch: vec![Stmt::Expr(Expr::LocalSet(12, Box::new(Expr::Bool(true))))],
            else_branch: None,
        },
        Stmt::Return(Some(Expr::Number(0.0)), 0),
    ]
}

fn compiler_private_async_iter_result_f64_body() -> Vec<Stmt> {
    vec![
        Stmt::Expr(Expr::IterResultSet(Box::new(Expr::Number(41.5)), false)),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 20,
            name: "__step_value".to_string(),
            ty: Type::Number,
            mutable: false,
            init: Some(Expr::IterResultGetValue),
        },
        Stmt::Return(Some(Expr::LocalGet(20)), 0),
    ]
}

fn compiler_private_async_iter_result_i1_body() -> Vec<Stmt> {
    vec![
        Stmt::Expr(Expr::IterResultSet(Box::new(Expr::Bool(true)), false)),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 21,
            name: "__step_bool".to_string(),
            ty: Type::Boolean,
            mutable: false,
            init: Some(Expr::BooleanCoerce(Box::new(Expr::IterResultGetValue))),
        },
        Stmt::Return(Some(Expr::LocalGet(21)), 0),
    ]
}

fn compiler_private_async_iter_result_i32_body() -> Vec<Stmt> {
    vec![
        Stmt::Expr(Expr::IterResultSet(
            Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::BitOr,
                left: Box::new(Expr::Integer(17)),
                right: Box::new(Expr::Integer(0)),
            }),
            false,
        )),
        Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::BitOr,
                left: Box::new(Expr::IterResultGetValue),
                right: Box::new(Expr::Integer(0)),
            }),
            0,
        ),
    ]
}

fn compiler_private_async_iter_result_generic_body() -> Vec<Stmt> {
    vec![
        Stmt::Expr(Expr::IterResultSet(
            Box::new(Expr::String("generic".to_string())),
            false,
        )),
        Stmt::Return(Some(Expr::IterResultGetValue), 0),
    ]
}

fn compiler_private_async_iter_result_annotated_numeric_param_body() -> Vec<Stmt> {
    vec![
        Stmt::Expr(Expr::IterResultSet(Box::new(Expr::LocalGet(30)), false)),
        Stmt::Return(Some(Expr::IterResultGetValue), 0),
    ]
}

fn compiler_private_async_iter_result_annotated_boolean_param_body() -> Vec<Stmt> {
    vec![
        Stmt::Expr(Expr::IterResultSet(Box::new(Expr::LocalGet(31)), false)),
        Stmt::Return(Some(Expr::IterResultGetValue), 0),
    ]
}

fn compiler_private_async_iter_result_annotated_i32_param_body() -> Vec<Stmt> {
    vec![
        Stmt::Expr(Expr::IterResultSet(Box::new(Expr::LocalGet(32)), false)),
        Stmt::Return(Some(Expr::IterResultGetValue), 0),
    ]
}

#[test]
fn compiler_private_async_control_cells_use_primitive_heap_boxes() {
    let ir = compile_ir(
        "compiler_private_async_control_cells.ts",
        compiler_private_async_control_body(),
    );

    // The control words share the activation's scope object: its slots are
    // seeded with the INT32 tag and the non-pointer special tag, and the
    // typed loads/stores below touch only their low bytes.
    for symbol in [
        "call i64 @js_scope_alloc(",
        "store i64 9222809086901354496, ptr",
        "store i64 9222246136947933184, ptr",
    ] {
        assert!(
            ir.contains(symbol),
            "expected compiler-private control lowering to emit {symbol}:\n{ir}"
        );
    }
    for checked_access in [
        "call i32 @js_i32_box_get",
        "call void @js_i32_box_set",
        "call i32 @js_bool_box_get",
        "call void @js_bool_box_set",
    ] {
        assert!(
            !ir.contains(checked_access),
            "proven compiler-private control cells must bypass checked box access ({checked_access}):\n{ir}"
        );
    }
    assert!(
        ir.contains("inttoptr i64")
            && ir.contains("load i32, ptr")
            && ir.contains("store i32")
            && ir.contains("load i1, ptr")
            && ir.contains("store i1"),
        "compiler-private controls should use direct typed cell loads/stores:\n{ir}"
    );
    assert!(
        ir.contains("icmp eq i32"),
        "__gen_state constant comparisons should stay as i32 compares:\n{ir}"
    );
    for generic_box_call in [
        "call i64 @js_box_alloc",
        "call double @js_box_get",
        "call void @js_box_set",
    ] {
        assert!(
            !ir.contains(generic_box_call),
            "compiler-private control cells must not use generic JSValue boxes ({generic_box_call}):\n{ir}"
        );
    }
}

#[test]
fn compiler_private_async_iter_result_f64_slot_uses_typed_handoff() {
    let ir = compile_ir(
        "compiler_private_async_iter_result_f64.ts",
        compiler_private_async_iter_result_f64_body(),
    );

    assert!(
        ir.contains("call double @js_iter_result_set_f64"),
        "numeric async iter-result payload should use the raw f64 setter:\n{ir}"
    );
    // The CONSUMER reads through the representation-agnostic getter, NOT the
    // raw `js_iter_result_get_value_f64`. The typed getter was previously
    // applied speculatively (via `lower_expr_value`) to every
    // `IterResultGetValue`, but that getter coerces a non-raw-f64 slot with
    // `js_number_coerce` — so any `await`/`for await` of a non-numeric value
    // (object/string/array, or the promise threaded by `AsyncStepChain`) was
    // turned into a number. The generic getter still reads the raw-f64 slot
    // correctly (the value is unchanged), so the numeric payload stays exact
    // while non-numeric awaits are no longer corrupted.
    assert!(
        ir.contains("call double @js_iter_result_get_value("),
        "async iter-result consumer should use the representation-agnostic getter:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_iter_result_get_value_f64"),
        "async iter-result consumer must not speculatively use the coercing f64 getter:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_iter_result_set("),
        "numeric async iter-result payload should avoid the generic JSValue setter:\n{ir}"
    );
}

#[test]
fn compiler_private_async_iter_result_i1_slot_uses_typed_handoff() {
    let ir = compile_ir(
        "compiler_private_async_iter_result_i1.ts",
        compiler_private_async_iter_result_i1_body(),
    );

    assert!(
        ir.contains("call double @js_iter_result_set_i1"),
        "proven boolean async iter-result payload should use the raw i1 setter:\n{ir}"
    );
    assert!(
        ir.contains("call i32 @js_iter_result_get_value_i1"),
        "proven boolean async iter-result consumer should use the raw i1 getter:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_iter_result_set("),
        "proven boolean async iter-result payload should avoid the generic JSValue setter:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_is_truthy"),
        "raw i1 async iter-result consumers should not re-enter generic truthiness in generated IR:\n{ir}"
    );
}

#[test]
fn compiler_private_async_iter_result_i32_slot_uses_typed_handoff() {
    let ir = compile_ir(
        "compiler_private_async_iter_result_i32.ts",
        compiler_private_async_iter_result_i32_body(),
    );

    assert!(
        ir.contains("call double @js_iter_result_set_i32"),
        "proven Int32 async iter-result payload should use the raw i32 setter:\n{ir}"
    );
    assert!(
        ir.contains("call i32 @js_iter_result_get_value_i32"),
        "Int32 async iter-result consumer should use the raw i32 getter:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_iter_result_set("),
        "proven Int32 async iter-result payload should avoid the generic JSValue setter:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_iter_result_set_f64"),
        "proven Int32 async iter-result payload should not widen through the raw f64 setter:\n{ir}"
    );
}

#[test]
fn compiler_private_async_iter_result_annotated_numeric_payload_stays_generic() {
    let ir = compile_ir_for_module_with_opts(
        module_with_classes_and_params(
            "compiler_private_async_iter_result_annotated_numeric_param.ts",
            Vec::new(),
            vec![param(30, "value", Type::Number)],
            Type::Number,
            compiler_private_async_iter_result_annotated_numeric_param_body(),
        ),
        empty_opts(),
    )
    .unwrap();

    // The subject is the word "unguarded". An annotation is still not a proof:
    // the body reached by an unvalidated caller must keep the live JSValue.
    // (#8094) A guarded clone may hold a raw slot, but only behind the entry
    // guard that established it, so the negative moves from "nowhere in the
    // module" to "nowhere on the unguarded path" — and gains a positive that
    // pins where the raw slot IS allowed to appear.
    let symbol = "perry_fn_compiler_private_async_iter_result_annotated_numeric_param_ts__probe";
    let body = body_ir_section(&ir, symbol);
    assert!(
        body.contains("call double @js_iter_result_set("),
        "annotation-only numeric async payloads must preserve the live JSValue:\n{body}"
    );
    assert!(
        !body.contains("call double @js_iter_result_set_f64"),
        "annotation-only numeric async payloads must not use the unguarded raw-f64 slot:\n{body}"
    );
    let clone = spec_clone_ir_section(&ir, symbol).expect("guarded clone");
    assert!(
        clone.contains("call double @js_iter_result_set_f64")
            && !clone.contains("call double @js_iter_result_set("),
        "the guarded clone should consume its descriptor proof:\n{clone}"
    );
    let entry = function_ir_section(&ir, symbol);
    // (#8079) A scalar (Number) descriptor is decided by the typed-abi leaf
    // guard — same predicate as the validator's OP_NUMBER, no interpretive
    // per-call cost. The invariant is unchanged: the raw-f64 clone is only
    // reachable through the entry guard, with the generic body as fallback.
    assert!(
        guards_number_arg(&entry)
            && !entry.contains("call i32 @js_param_type_guard(")
            && entry.contains(&format!("@{symbol}$generic(")),
        "the raw-f64 clone must be reachable only through the entry guard, with the generic body as fallback:\n{entry}"
    );
}

#[test]
fn compiler_private_async_iter_result_annotated_boolean_payload_stays_generic() {
    let ir = compile_ir_for_module_with_opts(
        module_with_classes_and_params(
            "compiler_private_async_iter_result_annotated_boolean_param.ts",
            Vec::new(),
            vec![param(31, "value", Type::Boolean)],
            Type::Boolean,
            compiler_private_async_iter_result_annotated_boolean_param_body(),
        ),
        empty_opts(),
    )
    .unwrap();

    assert!(
        ir.contains("call double @js_iter_result_set("),
        "annotation-only boolean async payloads must preserve the runtime JSValue:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_iter_result_set_i1"),
        "annotation-only boolean async payloads must not be narrowed to raw i1:\n{ir}"
    );
}

#[test]
fn compiler_private_async_iter_result_annotated_i32_payload_stays_generic() {
    let ir = compile_ir_for_module_with_opts(
        module_with_classes_and_params(
            "compiler_private_async_iter_result_annotated_i32_param.ts",
            Vec::new(),
            vec![param(32, "value", Type::Int32)],
            Type::Int32,
            compiler_private_async_iter_result_annotated_i32_param_body(),
        ),
        empty_opts(),
    )
    .unwrap();

    // "without proof" is the operative phrase — see the numeric sibling above.
    // (#8094) The declared Int32 becomes a raw `i32` parameter slot only inside
    // the clone the public entry enters after `js_typed_i32_arg_guard`; every
    // unvalidated caller still reaches a body that keeps the runtime JSValue.
    let symbol = "perry_fn_compiler_private_async_iter_result_annotated_i32_param_ts__probe";
    let body = body_ir_section(&ir, symbol);
    assert!(
        !body.contains("call double @js_iter_result_set_i32"),
        "annotation-only Int32 async payloads must not use the raw i32 slot without proof:\n{body}"
    );
    assert!(
        body.contains("call double @js_iter_result_set("),
        "annotation-only Int32 async payloads must preserve the runtime JSValue:\n{body}"
    );
    assert!(
        !body.contains("call double @js_iter_result_set_f64"),
        "annotation-only Int32 async payloads must not use the raw f64 slot without proof:\n{body}"
    );
    let clone = spec_clone_ir_section(&ir, symbol).expect("guarded clone");
    assert!(
        clone.starts_with(&format!("define internal double @{symbol}$spec_i32(i32 %"))
            && clone.contains("call double @js_iter_result_set_i32")
            && !clone.contains("call double @js_iter_result_set("),
        "the guarded clone should consume its raw i32 slot:\n{clone}"
    );
    let entry = function_ir_section(&ir, symbol);
    assert!(
        guards_i32_arg(&entry)
            && entry.contains(&format!("@{symbol}$generic(double ")),
        "the raw-i32 clone must be reachable only through the entry guard, with the generic body as fallback:\n{entry}"
    );
}

#[test]
fn compiler_private_async_iter_result_non_numeric_payload_stays_generic() {
    let ir = compile_ir(
        "compiler_private_async_iter_result_generic.ts",
        compiler_private_async_iter_result_generic_body(),
    );

    assert!(
        ir.contains("call double @js_iter_result_set("),
        "non-numeric async iter-result payload should use the generic JSValue setter:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_iter_result_set_f64"),
        "non-numeric async iter-result payload must not use the raw f64 setter:\n{ir}"
    );
}

#[test]
fn artifact_records_compiler_private_async_iter_result_f64_handoff() {
    let artifact = compile_artifact_json(
        "artifact_compiler_private_async_iter_result_f64.ts",
        compiler_private_async_iter_result_f64_body(),
    );
    let records = artifact["records"].as_array().unwrap();
    // Only the SETTER side records a raw-f64 handoff: a proven-numeric payload
    // is stored via `js_iter_result_set_f64`. The CONSUMER reads through the
    // representation-agnostic getter (no typed record) — the previously-recorded
    // `compiler_private_async_iter_result_get_f64` typed getter was unsound when
    // applied speculatively (it coerced non-raw-f64 slots, corrupting
    // `await`/`for await` of non-numeric values), so it is no longer emitted.
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "compiler_private_async_iter_result_set_f64"
                && record["native_rep_name"] == "f64"
                && record["llvm_ty"] == "double"
        }),
        "expected async iter-result f64 setter artifact record:\n{artifact:#}"
    );
    assert!(
        !records
            .iter()
            .any(|record| { record["consumer"] == "compiler_private_async_iter_result_get_f64" }),
        "async iter-result consumer must not record a speculative f64 getter:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_compiler_private_async_iter_result_i32_handoff() {
    let artifact = compile_artifact_json(
        "artifact_compiler_private_async_iter_result_i32.ts",
        compiler_private_async_iter_result_i32_body(),
    );
    let records = artifact["records"].as_array().unwrap();
    for consumer in [
        "compiler_private_async_iter_result_set_i32",
        "compiler_private_async_iter_result_get_i32",
    ] {
        assert!(
            records.iter().any(|record| {
                record["consumer"] == consumer
                    && record["native_rep_name"] == "i32"
                    && record["llvm_ty"] == "i32"
            }),
            "expected async iter-result i32 artifact record {consumer}:\n{artifact:#}"
        );
    }
}

#[test]
fn artifact_records_compiler_private_async_iter_result_i1_handoff() {
    let artifact = compile_artifact_json(
        "artifact_compiler_private_async_iter_result_i1.ts",
        compiler_private_async_iter_result_i1_body(),
    );
    let records = artifact["records"].as_array().unwrap();
    for consumer in [
        "compiler_private_async_iter_result_set_i1",
        "compiler_private_async_iter_result_get_i1",
    ] {
        assert!(
            records.iter().any(|record| {
                record["consumer"] == consumer
                    && record["native_rep_name"] == "i1"
                    && record["llvm_ty"] == "i1"
            }),
            "expected async iter-result i1 artifact record {consumer}:\n{artifact:#}"
        );
    }
}

#[test]
fn artifact_records_compiler_private_async_control_cells() {
    let artifact = compile_artifact_json(
        "artifact_compiler_private_async_control_cells.ts",
        compiler_private_async_control_body(),
    );
    let records = artifact["records"].as_array().unwrap();
    for (local_id, consumer, native_rep, llvm_ty) in [
        (10, "primitive_i32_control_cell", "js_value_bits", "i64"),
        (11, "primitive_i1_control_cell", "js_value_bits", "i64"),
        (12, "primitive_i1_control_cell", "js_value_bits", "i64"),
        (
            10,
            "compiler_private_async_control.local_set_i32",
            "i32",
            "i32",
        ),
        (11, "compiler_private_async_control.local_i1", "i1", "i1"),
        (
            12,
            "compiler_private_async_control.local_set_i1",
            "i1",
            "i1",
        ),
    ] {
        assert!(
            records.iter().any(|record| {
                record["local_id"] == local_id
                    && record["consumer"] == consumer
                    && record["native_rep_name"] == native_rep
                    && record["llvm_ty"] == llvm_ty
            }),
            "expected async control artifact record {consumer}/{native_rep}/{llvm_ty} for local {local_id}:\n{artifact:#}"
        );
    }
    assert!(
        records.iter().any(|record| {
            record["local_id"] == 10
                && record["consumer"] == "compiler_private_async_control.i32_compare"
                && record["native_rep_name"] == "i1"
                && record["llvm_ty"] == "i1"
        }),
        "expected __gen_state comparison artifact to stay native i1:\n{artifact:#}"
    );
}

fn typed_f64_clone_test_module(use_any_param: bool) -> Module {
    let add_param_ty = if use_any_param {
        Type::Any
    } else {
        Type::Number
    };
    Module {
        byte_offset: 0,
        name: "typed_f64_function_abi.ts".to_string(),
        classes: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![
            Function {
                byte_offset: 0,
                id: 1,
                name: "add".to_string(),
                type_params: Vec::new(),
                params: vec![
                    param(1, "a", add_param_ty.clone()),
                    param(2, "b", Type::Number),
                ],
                return_type: Type::Number,
                body: vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 5,
                        name: "denom".to_string(),
                        ty: Type::Number,
                        mutable: false,
                        init: Some(Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::Add,
                            left: Box::new(local(2)),
                            right: Box::new(number(0.5)),
                        }),
                    },
                    Stmt::Return(
                        Some(Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::Div,
                            left: Box::new(local(1)),
                            right: Box::new(local(5)),
                        }),
                        0,
                    ),
                ],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
            Function {
                byte_offset: 0,
                id: 2,
                name: "caller".to_string(),
                type_params: Vec::new(),
                params: vec![param(3, "x", Type::Number), param(4, "y", Type::Number)],
                return_type: Type::Number,
                body: vec![Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::FuncRef(1)),
                        args: vec![local(3), local(4)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                )],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
        ],
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        widgets: Vec::new(),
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        ..Module::new("")
    }
}

/// `function add(a: number, b: number): number { return a + b; }` — the
/// simplest shape the removed i64 specializer claimed (#7238).
fn number_add_module() -> Module {
    let mut module = typed_f64_clone_test_module(false);
    module.functions[0].body = vec![Stmt::Return(
        Some(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(local(1)),
            right: Box::new(local(2)),
        }),
        0,
    )];
    module
}

fn typed_f64_rejected_signature_module(case: &str) -> Module {
    let mut module = typed_f64_clone_test_module(false);
    match case {
        "any" => module.functions[0].params[0].ty = Type::Any,
        "mixed" => module.functions[0].params[1].ty = Type::Boolean,
        other => panic!("unknown typed-f64 negative signature fixture: {other}"),
    }
    module
}

fn typed_f64_mixed_clone_test_module() -> Module {
    let mut module = typed_f64_clone_test_module(false);
    module.name = "typed_f64_mixed_function_abi.ts".to_string();
    module.functions[0].params = vec![
        param(1, "a", Type::Number),
        param(2, "b", Type::Int32),
        param(6, "flag", Type::Boolean),
    ];
    module.functions[0].body = vec![Stmt::Return(
        Some(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(local(1)),
            right: Box::new(local(2)),
        }),
        0,
    )];
    module.functions[1].params = vec![
        param(3, "x", Type::Number),
        param(4, "y", Type::Int32),
        param(7, "flag", Type::Boolean),
    ];
    module.functions[1].body = vec![Stmt::Return(
        Some(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![local(3), local(4), local(7)],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
        0,
    )];
    module
}

fn typed_f64_i32_local_clone_test_module() -> Module {
    let mut module = typed_f64_clone_test_module(false);
    module.name = "typed_f64_i32_local_function_abi.ts".to_string();
    module.functions[0].params = vec![param(1, "a", Type::Number), param(2, "b", Type::Int32)];
    module.functions[0].body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 5,
            name: "mask".to_string(),
            ty: Type::Int32,
            mutable: false,
            init: Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::BitOr,
                left: Box::new(local(2)),
                right: Box::new(int(1)),
            }),
        },
        Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(local(1)),
                right: Box::new(local(5)),
            }),
            0,
        ),
    ];
    module.functions[1].params = vec![param(3, "x", Type::Number), param(4, "y", Type::Int32)];
    module.functions[1].body = vec![Stmt::Return(
        Some(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![local(3), local(4)],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
        0,
    )];
    module
}

fn typed_i1_clone_test_module() -> Module {
    typed_i1_clone_test_module_named("typed_i1_function_abi.ts")
}

fn typed_i1_clone_test_module_named(name: &str) -> Module {
    Module {
        byte_offset: 0,
        name: name.to_string(),
        classes: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![
            Function {
                byte_offset: 0,
                id: 1,
                name: "both".to_string(),
                type_params: Vec::new(),
                params: vec![param(1, "a", Type::Boolean), param(2, "b", Type::Boolean)],
                return_type: Type::Boolean,
                body: vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 5,
                        name: "not_b".to_string(),
                        ty: Type::Boolean,
                        mutable: false,
                        init: Some(Expr::Unary {
                            op: perry_hir::UnaryOp::Not,
                            operand: Box::new(local(2)),
                        }),
                    },
                    Stmt::Return(
                        Some(Expr::Logical {
                            byte_offset: 0,
                            op: LogicalOp::And,
                            left: Box::new(local(1)),
                            right: Box::new(local(5)),
                        }),
                        0,
                    ),
                ],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
            Function {
                byte_offset: 0,
                id: 2,
                name: "caller".to_string(),
                type_params: Vec::new(),
                params: vec![param(3, "x", Type::Boolean), param(4, "y", Type::Boolean)],
                return_type: Type::Boolean,
                body: vec![Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::FuncRef(1)),
                        args: vec![local(3), local(4)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                )],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
        ],
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        widgets: Vec::new(),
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        ..Module::new("")
    }
}

fn typed_i1_rejected_signature_module(case: &str) -> Module {
    let mut module = typed_i1_clone_test_module();
    match case {
        "any" => module.functions[0].params[0].ty = Type::Any,
        "mixed" => module.functions[0].params[1].ty = Type::Number,
        other => panic!("unknown typed-i1 negative signature fixture: {other}"),
    }
    module
}

fn typed_string_clone_test_module(case: &str) -> Module {
    let mut module = Module {
        byte_offset: 0,
        name: "typed_string_function_abi.ts".to_string(),
        classes: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![
            Function {
                byte_offset: 0,
                id: 1,
                name: "id".to_string(),
                type_params: Vec::new(),
                params: vec![param(1, "s", Type::String)],
                return_type: Type::String,
                body: vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 5,
                        name: "copy".to_string(),
                        ty: Type::String,
                        mutable: false,
                        init: Some(local(1)),
                    },
                    Stmt::Return(Some(local(5)), 0),
                ],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
            Function {
                byte_offset: 0,
                id: 2,
                name: "caller".to_string(),
                type_params: Vec::new(),
                params: vec![param(2, "x", Type::String)],
                return_type: Type::String,
                body: vec![Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::FuncRef(1)),
                        args: vec![local(2)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                )],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
        ],
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        widgets: Vec::new(),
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        ..Module::new("")
    };
    match case {
        "positive" => {}
        "any_param" => module.functions[0].params[0].ty = Type::Any,
        "number_param" => module.functions[0].params[0].ty = Type::Number,
        "default_param" => {
            module.functions[0].params[0].default = Some(Expr::String("fallback".to_string()))
        }
        "rest_param" => module.functions[0].params[0].is_rest = true,
        "concat_body" => {
            module.functions[0].body = vec![Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(local(1)),
                    right: Box::new(local(1)),
                }),
                0,
            )];
        }
        other => panic!("unknown typed-string fixture case: {other}"),
    }
    module
}

fn typed_i1_mixed_callsite_module() -> Module {
    let mut module = typed_i1_clone_test_module();
    module.functions[1].params[0].ty = Type::Any;
    module
}

fn typed_i1_numeric_predicate_module() -> Module {
    Module {
        byte_offset: 0,
        name: "typed_i1_numeric_predicate.ts".to_string(),
        classes: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![
            Function {
                byte_offset: 0,
                id: 1,
                name: "above".to_string(),
                type_params: Vec::new(),
                params: vec![param(1, "a", Type::Number), param(2, "b", Type::Number)],
                return_type: Type::Boolean,
                body: vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 5,
                        name: "delta".to_string(),
                        ty: Type::Number,
                        mutable: false,
                        init: Some(Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::Sub,
                            left: Box::new(local(1)),
                            right: Box::new(local(2)),
                        }),
                    },
                    Stmt::Return(
                        Some(Expr::Compare {
                            byte_offset: 0,
                            op: CompareOp::Gt,
                            left: Box::new(local(5)),
                            right: Box::new(number(0.0)),
                        }),
                        0,
                    ),
                ],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
            Function {
                byte_offset: 0,
                id: 2,
                name: "caller".to_string(),
                type_params: Vec::new(),
                params: vec![param(3, "x", Type::Number), param(4, "y", Type::Number)],
                return_type: Type::Boolean,
                body: vec![Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::FuncRef(1)),
                        args: vec![local(3), local(4)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                )],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
        ],
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        widgets: Vec::new(),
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        ..Module::new("")
    }
}

fn typed_i1_i32_predicate_module() -> Module {
    Module {
        byte_offset: 0,
        name: "typed_i1_i32_predicate.ts".to_string(),
        classes: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![
            Function {
                byte_offset: 0,
                id: 1,
                name: "above_i32".to_string(),
                type_params: Vec::new(),
                params: vec![param(1, "a", Type::Int32), param(2, "b", Type::Int32)],
                return_type: Type::Boolean,
                body: vec![Stmt::Return(
                    Some(Expr::Compare {
                        byte_offset: 0,
                        op: CompareOp::Gt,
                        left: Box::new(local(1)),
                        right: Box::new(local(2)),
                    }),
                    0,
                )],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
            Function {
                byte_offset: 0,
                id: 2,
                name: "caller".to_string(),
                type_params: Vec::new(),
                params: vec![param(3, "x", Type::Int32), param(4, "y", Type::Int32)],
                return_type: Type::Boolean,
                body: vec![Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::FuncRef(1)),
                        args: vec![local(3), local(4)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                )],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
        ],
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        widgets: Vec::new(),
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        ..Module::new("")
    }
}

fn typed_i32_return_module(case: &str) -> Module {
    let (params, return_type, body) = match case {
        "positive" => (
            vec![param(1, "a", Type::Int32), param(2, "b", Type::Int32)],
            Type::Int32,
            vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 5,
                    name: "mixed".to_string(),
                    ty: Type::Int32,
                    mutable: false,
                    init: Some(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::BitXor,
                        left: Box::new(local(1)),
                        right: Box::new(local(2)),
                    }),
                },
                Stmt::Return(
                    Some(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::BitOr,
                        left: Box::new(local(5)),
                        right: Box::new(Expr::Integer(7)),
                    }),
                    0,
                ),
            ],
        ),
        "number_param" => (
            vec![param(1, "a", Type::Number), param(2, "b", Type::Int32)],
            Type::Int32,
            vec![Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::BitXor,
                    left: Box::new(local(1)),
                    right: Box::new(local(2)),
                }),
                0,
            )],
        ),
        "number_return" => (
            vec![param(1, "a", Type::Int32), param(2, "b", Type::Int32)],
            Type::Number,
            vec![Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::BitXor,
                    left: Box::new(local(1)),
                    right: Box::new(local(2)),
                }),
                0,
            )],
        ),
        "unsafe_add" => (
            vec![param(1, "a", Type::Int32), param(2, "b", Type::Int32)],
            Type::Int32,
            vec![Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(local(1)),
                    right: Box::new(local(2)),
                }),
                0,
            )],
        ),
        other => panic!("unknown typed-i32 return fixture: {other}"),
    };

    Module {
        byte_offset: 0,
        name: format!("typed_i32_return_{case}.ts"),
        classes: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: vec![
            Function {
                byte_offset: 0,
                id: 1,
                name: "mix_i32".to_string(),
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
            },
            Function {
                byte_offset: 0,
                id: 2,
                name: "caller".to_string(),
                type_params: Vec::new(),
                params: vec![param(3, "x", Type::Int32), param(4, "y", Type::Int32)],
                return_type: Type::Int32,
                body: vec![Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::FuncRef(1)),
                        args: vec![local(3), local(4)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                )],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            },
        ],
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        widgets: Vec::new(),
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        ..Module::new("")
    }
}

fn typed_parse_spec_clone_rodata_module() -> Module {
    let properties = [
        (
            "a".to_string(),
            PropertyInfo {
                ty: Type::String,
                optional: false,
                readonly: false,
            },
        ),
        (
            "b".to_string(),
            PropertyInfo {
                ty: Type::String,
                optional: false,
                readonly: false,
            },
        ),
    ]
    .into_iter()
    .collect();
    let record_type = Type::Object(ObjectType {
        name: None,
        properties,
        property_order: Some(vec!["a".to_string(), "b".to_string()]),
        index_signature: None,
    });
    let return_type = Type::Array(Box::new(record_type.clone()));
    let mut module = module_with_classes_and_params(
        "typed_parse_spec_clone_rodata.ts",
        Vec::new(),
        vec![param(1, "n", Type::Number)],
        return_type.clone(),
        vec![Stmt::Return(
            Some(Expr::JsonParseTyped {
                text: Box::new(Expr::String("[{\"a\":\"x\",\"b\":\"y\"}]".to_string())),
                ty: return_type,
                ordered_keys: Some(vec!["a".to_string(), "b".to_string()]),
            }),
            0,
        )],
    );
    module.functions[0].name = "parse_records".to_string();
    // The integer argument selects a full-body `$spec_i32` entry while the
    // ordinary boxed body remains present. Both lower the typed parse site.
    module.init = vec![Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::Integer(1)],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    })];
    module
}

fn typed_f64_method_clone_module() -> Module {
    let mut calc = class(201, "Calc", Vec::new());
    calc.methods.push(Function {
        byte_offset: 0,
        id: 200,
        name: "mix".to_string(),
        type_params: Vec::new(),
        params: vec![param(21, "a", Type::Number), param(22, "b", Type::Number)],
        return_type: Type::Number,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 25,
                name: "denom".to_string(),
                ty: Type::Number,
                mutable: false,
                init: Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(local(22)),
                    right: Box::new(number(0.5)),
                }),
            },
            Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Div,
                    left: Box::new(local(21)),
                    right: Box::new(local(25)),
                }),
                0,
            ),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });

    module_with_classes_and_params(
        "typed_f64_method_abi.ts",
        vec![calc],
        vec![
            param(1, "receiver", Type::Named("Calc".to_string())),
            param(2, "x", Type::Number),
            param(3, "y", Type::Number),
        ],
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "mix".to_string(),
                }),
                args: vec![local(2), local(3)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
    )
}

fn typed_f64_i32_local_method_clone_module() -> Module {
    let mut calc = class(203, "Calc", Vec::new());
    calc.methods.push(Function {
        byte_offset: 0,
        id: 204,
        name: "mix".to_string(),
        type_params: Vec::new(),
        params: vec![param(21, "a", Type::Number), param(22, "b", Type::Int32)],
        return_type: Type::Number,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 25,
                name: "mask".to_string(),
                ty: Type::Int32,
                mutable: false,
                init: Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::BitOr,
                    left: Box::new(local(22)),
                    right: Box::new(int(1)),
                }),
            },
            Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(local(21)),
                    right: Box::new(local(25)),
                }),
                0,
            ),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });

    module_with_classes_and_params(
        "typed_f64_i32_local_method_abi.ts",
        vec![calc],
        vec![
            param(1, "receiver", Type::Named("Calc".to_string())),
            param(2, "x", Type::Number),
            param(3, "y", Type::Int32),
        ],
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "mix".to_string(),
                }),
                args: vec![local(2), local(3)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
    )
}

fn typed_f64_method_negative_module(case: &str) -> Module {
    let mut calc = class(202, "Calc", vec![class_field("x", Type::Number)]);
    let mut params = vec![param(21, "a", Type::Number), param(22, "b", Type::Number)];
    let mut body = vec![Stmt::Return(
        Some(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(local(21)),
            right: Box::new(local(22)),
        }),
        0,
    )];
    match case {
        "this" => {
            body = vec![Stmt::Return(Some(Expr::This), 0)];
        }
        "default" => {
            params[0].default = Some(number(1.0));
        }
        "rest" => {
            params[1].is_rest = true;
        }
        "any" => {
            params[0].ty = Type::Any;
        }
        other => panic!("unknown negative typed-f64 method fixture: {other}"),
    }
    calc.methods.push(Function {
        byte_offset: 0,
        id: 201,
        name: "mix".to_string(),
        type_params: Vec::new(),
        params,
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
    });

    module_with_classes_and_params(
        &format!("typed_f64_method_reject_{case}.ts"),
        vec![calc],
        vec![
            param(1, "receiver", Type::Named("Calc".to_string())),
            param(2, "x", Type::Number),
            param(3, "y", Type::Number),
        ],
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "mix".to_string(),
                }),
                args: vec![local(2), local(3)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
    )
}

fn this_field(name: &str) -> Expr {
    Expr::PropertyGet {
        byte_end: 0,
        byte_offset: 0,
        object: Box::new(Expr::This),
        property: name.to_string(),
    }
}

fn typed_f64_receiver_method_function(id: u32, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: "score".to_string(),
        type_params: Vec::new(),
        params: vec![param(21, "scale", Type::Number)],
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
    }
}

fn typed_f64_receiver_method_positive_module() -> Module {
    let mut point = class(
        211,
        "Point",
        // Real classes write their number fields at construction; a field
        // never written there is `undefined` at birth and so not an F64 lane.
        vec![
            ClassField {
                init: Some(Expr::Number(0.0)),
                ..class_field("x", Type::Number)
            },
            ClassField {
                init: Some(Expr::Number(0.0)),
                ..class_field("y", Type::Number)
            },
        ],
    );
    point.methods.push(typed_f64_receiver_method_function(
        2110,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 25,
                name: "sum".to_string(),
                ty: Type::Number,
                mutable: false,
                init: Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(this_field("x")),
                    right: Box::new(this_field("y")),
                }),
            },
            Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Mul,
                    left: Box::new(local(25)),
                    right: Box::new(local(21)),
                }),
                0,
            ),
        ],
    ));

    module_with_classes_and_params(
        "typed_f64_receiver_method.ts",
        vec![point],
        vec![
            param(1, "receiver", Type::Named("Point".to_string())),
            param(2, "scale", Type::Number),
        ],
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "score".to_string(),
                }),
                args: vec![local(2)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
    )
}

fn typed_f64_receiver_method_negative_module(case: &str) -> Module {
    let mut point = class(
        212,
        "Point",
        vec![class_field(
            "x",
            if case == "non_numeric_field" {
                Type::String
            } else {
                Type::Number
            },
        )],
    );
    let mut receiver_ty = Type::Named("Point".to_string());
    let mut method_body = vec![Stmt::Return(Some(this_field("x")), 0)];

    match case {
        "this_escape" => {
            method_body = vec![Stmt::Return(Some(Expr::This), 0)];
        }
        "field_mutation" => {
            method_body = vec![
                Stmt::Expr(Expr::PropertySet {
                    object: Box::new(Expr::This),
                    property: "x".to_string(),
                    value: Box::new(number(1.0)),
                    byte_offset: 0,
                    byte_end: 0,
                }),
                Stmt::Return(Some(this_field("x")), 0),
            ];
        }
        "nested_call" => {
            method_body = vec![Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::This),
                        property: "other".to_string(),
                    }),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            )];
        }
        "computed_member" => {
            point = class_with_computed_member(212, "Point", vec![class_field("x", Type::Number)]);
        }
        "accessor" => {
            point.getters.push((
                "x".to_string(),
                Function {
                    byte_offset: 0,
                    id: 2121,
                    name: "__get_x".to_string(),
                    type_params: Vec::new(),
                    params: Vec::new(),
                    return_type: Type::Number,
                    body: vec![Stmt::Return(Some(number(1.0)), 0)],
                    is_async: false,
                    is_generator: false,
                    is_strict: false,
                    is_exported: false,
                    captures: Vec::new(),
                    decorators: Vec::new(),
                    was_plain_async: false,
                    was_unrolled: false,
                    construct_only: false,
                },
            ));
        }
        "dynamic_receiver" => {
            receiver_ty = Type::Any;
        }
        "inherited_receiver" => {
            let mut base = class(212, "BasePoint", vec![class_field("x", Type::Number)]);
            base.methods
                .push(typed_f64_receiver_method_function(2120, method_body));
            let mut child = class(213, "Point", Vec::new());
            child.extends_name = Some("BasePoint".to_string());
            return module_with_classes_and_params(
                "typed_f64_receiver_method_reject_inherited_receiver.ts",
                vec![base, child],
                vec![
                    param(1, "receiver", Type::Named("Point".to_string())),
                    param(2, "scale", Type::Number),
                ],
                Type::Number,
                vec![Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: 0,
                            object: Box::new(local(1)),
                            property: "score".to_string(),
                        }),
                        args: vec![local(2)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                )],
            );
        }
        "non_numeric_field" => {}
        other => panic!("unknown negative typed-f64 receiver method fixture: {other}"),
    }

    point
        .methods
        .push(typed_f64_receiver_method_function(2120, method_body));
    module_with_classes_and_params(
        &format!("typed_f64_receiver_method_reject_{case}.ts"),
        vec![point],
        vec![
            param(1, "receiver", receiver_ty),
            param(2, "scale", Type::Number),
        ],
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "score".to_string(),
                }),
                args: vec![local(2)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
    )
}

fn typed_f64_closure_clone_module(case: &str) -> Module {
    let mut params = vec![param(31, "a", Type::Number), param(32, "b", Type::Number)];
    let mut prefix = Vec::new();
    let mut captures = Vec::new();
    let mut mutable_captures = Vec::new();
    let mut body_expr = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(local(31)),
        right: Box::new(local(32)),
    };
    match case {
        "eligible" => {}
        "any" => {
            params[0].ty = Type::Any;
        }
        "capture" => {
            prefix.push(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 30,
                name: "scale".to_string(),
                ty: Type::Number,
                mutable: false,
                init: Some(number(1.5)),
            });
            captures.push(30);
            body_expr = Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(body_expr),
                right: Box::new(local(30)),
            };
        }
        "mutable_capture" => {
            prefix.push(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 30,
                name: "scale".to_string(),
                ty: Type::Number,
                mutable: true,
                init: Some(number(1.5)),
            });
            captures.push(30);
            mutable_captures.push(30);
            body_expr = Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(body_expr),
                right: Box::new(local(30)),
            };
        }
        other => panic!("unknown typed-f64 closure fixture: {other}"),
    }

    let mut body = prefix;
    body.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 10,
            name: "adder".to_string(),
            ty: Type::Function(perry_hir::types::FunctionType {
                params: vec![
                    ("a".to_string(), Type::Number, false),
                    ("b".to_string(), Type::Number, false),
                ],
                return_type: Box::new(Type::Number),
                is_async: false,
                is_generator: false,
            }),
            mutable: false,
            init: Some(Expr::Closure {
                type_params: Vec::new(),
                byte_offset: 0,
                func_id: 300,
                params,
                return_type: Type::Number,
                body: vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 33,
                        name: "sum".to_string(),
                        ty: Type::Number,
                        mutable: false,
                        init: Some(body_expr),
                    },
                    Stmt::Return(
                        Some(Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::Mul,
                            left: Box::new(local(33)),
                            right: Box::new(number(2.0)),
                        }),
                        0,
                    ),
                ],
                captures,
                mutable_captures,
                captures_this: false,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: None,
                is_arrow: true,
                is_async: false,
                is_generator: false,
                is_strict: false,
            }),
        },
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(local(10)),
                args: vec![number(2.0), number(3.0)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ]);

    module("typed_f64_closure_abi.ts", body)
}

fn typed_i32_closure_clone_module(case: &str) -> Module {
    let mut params = vec![param(31, "a", Type::Int32), param(32, "b", Type::Int32)];
    let mut prefix = Vec::new();
    let mut captures = Vec::new();
    let mut mutable_captures = Vec::new();
    let mut local_ty = Type::Function(perry_hir::types::FunctionType {
        params: vec![
            ("a".to_string(), Type::Int32, false),
            ("b".to_string(), Type::Int32, false),
        ],
        return_type: Box::new(Type::Int32),
        is_async: false,
        is_generator: false,
    });
    let mut return_type = Type::Int32;
    let mut first_let_ty = Type::Int32;
    let mut body_expr = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitXor,
        left: Box::new(local(31)),
        right: Box::new(local(32)),
    };
    let mut return_expr = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitOr,
        left: Box::new(local(33)),
        right: Box::new(int(7)),
    };
    match case {
        "eligible" => {}
        "capture" => {
            prefix.push(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 30,
                name: "mask".to_string(),
                ty: Type::Int32,
                mutable: false,
                init: Some(int(3)),
            });
            captures.push(30);
            return_expr = Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::BitAnd,
                left: Box::new(return_expr),
                right: Box::new(local(30)),
            };
        }
        "number_param" => {
            params[0].ty = Type::Number;
            local_ty = Type::Function(perry_hir::types::FunctionType {
                params: vec![
                    ("a".to_string(), Type::Number, false),
                    ("b".to_string(), Type::Int32, false),
                ],
                return_type: Box::new(Type::Int32),
                is_async: false,
                is_generator: false,
            });
        }
        "number_return" => {
            return_type = Type::Number;
            local_ty = Type::Function(perry_hir::types::FunctionType {
                params: vec![
                    ("a".to_string(), Type::Int32, false),
                    ("b".to_string(), Type::Int32, false),
                ],
                return_type: Box::new(Type::Number),
                is_async: false,
                is_generator: false,
            });
        }
        "unsafe_add" => {
            first_let_ty = Type::Int32;
            body_expr = Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(local(31)),
                right: Box::new(local(32)),
            };
        }
        "mutable_capture" => {
            prefix.push(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 30,
                name: "mask".to_string(),
                ty: Type::Int32,
                mutable: true,
                init: Some(int(3)),
            });
            captures.push(30);
            mutable_captures.push(30);
            return_expr = Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::BitAnd,
                left: Box::new(return_expr),
                right: Box::new(local(30)),
            };
        }
        "dynamic" => {
            local_ty = Type::Any;
        }
        other => panic!("unknown typed-i32 closure fixture: {other}"),
    }

    let mut body = prefix;
    body.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 10,
            name: "mix_i32".to_string(),
            ty: local_ty,
            mutable: false,
            init: Some(Expr::Closure {
                type_params: Vec::new(),
                byte_offset: 0,
                func_id: 303,
                params,
                return_type: return_type.clone(),
                body: vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 33,
                        name: "mixed".to_string(),
                        ty: first_let_ty,
                        mutable: false,
                        init: Some(body_expr),
                    },
                    Stmt::Return(Some(return_expr), 0),
                ],
                captures,
                mutable_captures,
                captures_this: false,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: None,
                is_arrow: true,
                is_async: false,
                is_generator: false,
                is_strict: false,
            }),
        },
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(local(10)),
                args: vec![int(11), int(5)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ]);

    module_with_classes_and_params(
        &format!("typed_i32_closure_{case}.ts"),
        Vec::new(),
        Vec::new(),
        return_type,
        body,
    )
}

fn typed_i1_method_clone_module(case: &str) -> Module {
    let mut switch = class(203, "Switch", Vec::new());
    let mut params = vec![param(21, "a", Type::Boolean), param(22, "b", Type::Boolean)];
    let mut receiver_ty = Type::Named("Switch".to_string());
    match case {
        "eligible" => {}
        "any" => {
            params[0].ty = Type::Any;
        }
        "mixed" => {
            params[1].ty = Type::Number;
        }
        "dynamic" => {
            receiver_ty = Type::Any;
        }
        other => panic!("unknown typed-i1 method fixture: {other}"),
    }
    switch.methods.push(Function {
        byte_offset: 0,
        id: 210,
        name: "check".to_string(),
        type_params: Vec::new(),
        params,
        return_type: Type::Boolean,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 25,
                name: "not_b".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::Unary {
                    op: perry_hir::UnaryOp::Not,
                    operand: Box::new(local(22)),
                }),
            },
            Stmt::Return(
                Some(Expr::Logical {
                    byte_offset: 0,
                    op: LogicalOp::Or,
                    left: Box::new(local(21)),
                    right: Box::new(local(25)),
                }),
                0,
            ),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });

    module_with_classes_and_params(
        &format!("typed_i1_method_{case}.ts"),
        vec![switch],
        vec![
            param(1, "receiver", receiver_ty),
            param(2, "x", Type::Boolean),
            param(3, "y", Type::Boolean),
        ],
        Type::Boolean,
        vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "check".to_string(),
                }),
                args: vec![local(2), local(3)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
    )
}

fn typed_i32_method_clone_module(case: &str) -> Module {
    let mut bits = class(205, "Bits", Vec::new());
    let mut params = vec![param(21, "a", Type::Int32), param(22, "b", Type::Int32)];
    let mut return_type = Type::Int32;
    let mut first_let_ty = Type::Int32;
    let mut first_expr = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitXor,
        left: Box::new(local(21)),
        right: Box::new(local(22)),
    };
    let mut return_expr = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitOr,
        left: Box::new(local(25)),
        right: Box::new(int(7)),
    };
    match case {
        "eligible" => {}
        "number_param" => {
            params[0].ty = Type::Number;
        }
        "number_return" => {
            return_type = Type::Number;
            first_let_ty = Type::Number;
            first_expr = Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(local(21)),
                right: Box::new(local(22)),
            };
            return_expr = local(25);
        }
        "unsafe_add" => {
            first_expr = Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(local(21)),
                right: Box::new(local(22)),
            };
        }
        other => panic!("unknown typed-i32 method fixture: {other}"),
    }
    bits.methods.push(Function {
        byte_offset: 0,
        id: 230,
        name: "mix_i32".to_string(),
        type_params: Vec::new(),
        params,
        return_type,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 25,
                name: "mixed".to_string(),
                ty: first_let_ty,
                mutable: false,
                init: Some(first_expr),
            },
            Stmt::Return(Some(return_expr), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });

    let (arg2_ty, arg3_ty) = if case == "number_param" || case == "number_return" {
        (Type::Number, Type::Int32)
    } else {
        (Type::Int32, Type::Int32)
    };
    module_with_classes_and_params(
        &format!("typed_i32_method_{case}.ts"),
        vec![bits],
        vec![
            param(1, "receiver", Type::Named("Bits".to_string())),
            param(2, "x", arg2_ty),
            param(3, "y", arg3_ty),
        ],
        if case == "number_return" {
            Type::Number
        } else {
            Type::Int32
        },
        vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "mix_i32".to_string(),
                }),
                args: vec![local(2), local(3)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
    )
}

fn typed_string_method_clone_module(case: &str) -> Module {
    let mut labeler = class(206, "Labeler", Vec::new());
    let mut params = vec![param(21, "s", Type::String)];
    let mut return_type = Type::String;
    let mut body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 25,
            name: "copy".to_string(),
            ty: Type::String,
            mutable: false,
            init: Some(local(21)),
        },
        Stmt::Return(Some(local(25)), 0),
    ];
    let mut receiver_ty = Type::Named("Labeler".to_string());
    match case {
        "eligible" => {}
        "any_param" => {
            params[0].ty = Type::Any;
        }
        "number_param" => {
            params[0].ty = Type::Number;
            return_type = Type::Number;
            body = vec![Stmt::Return(Some(number(1.0)), 0)];
        }
        "default_param" => {
            params[0].default = Some(Expr::String("fallback".to_string()));
        }
        "rest_param" => {
            params[0].is_rest = true;
        }
        "concat_body" => {
            body = vec![Stmt::Return(
                Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(local(21)),
                    right: Box::new(local(21)),
                }),
                0,
            )];
        }
        "dynamic_receiver" => {
            receiver_ty = Type::Any;
        }
        other => panic!("unknown typed-string method fixture: {other}"),
    }
    labeler.methods.push(Function {
        byte_offset: 0,
        id: 240,
        name: "pick".to_string(),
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
    });

    module_with_classes_and_params(
        &format!("typed_string_method_{case}.ts"),
        vec![labeler],
        vec![
            param(1, "receiver", receiver_ty),
            param(2, "x", Type::String),
        ],
        Type::String,
        vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "pick".to_string(),
                }),
                args: vec![local(2)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
    )
}

fn typed_i1_numeric_predicate_method_module() -> Module {
    let mut meter = class(204, "Meter", Vec::new());
    meter.methods.push(Function {
        byte_offset: 0,
        id: 220,
        name: "above".to_string(),
        type_params: Vec::new(),
        params: vec![param(21, "a", Type::Number), param(22, "b", Type::Number)],
        return_type: Type::Boolean,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 25,
                name: "delta".to_string(),
                ty: Type::Number,
                mutable: false,
                init: Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Sub,
                    left: Box::new(local(21)),
                    right: Box::new(local(22)),
                }),
            },
            Stmt::Return(
                Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Gt,
                    left: Box::new(local(25)),
                    right: Box::new(number(0.0)),
                }),
                0,
            ),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });

    module_with_classes_and_params(
        "typed_i1_numeric_method.ts",
        vec![meter],
        vec![
            param(1, "receiver", Type::Named("Meter".to_string())),
            param(2, "x", Type::Number),
            param(3, "y", Type::Number),
        ],
        Type::Boolean,
        vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "above".to_string(),
                }),
                args: vec![local(2), local(3)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        )],
    )
}

fn typed_i1_closure_clone_module(case: &str) -> Module {
    let mut params = vec![param(31, "a", Type::Boolean), param(32, "b", Type::Boolean)];
    let mut prefix = Vec::new();
    let mut captures = Vec::new();
    let mut mutable_captures = Vec::new();
    let mut call_args = vec![Expr::Bool(true), Expr::Bool(false)];
    let mut local_ty = Type::Function(perry_hir::types::FunctionType {
        params: vec![
            ("a".to_string(), Type::Boolean, false),
            ("b".to_string(), Type::Boolean, false),
        ],
        return_type: Box::new(Type::Boolean),
        is_async: false,
        is_generator: false,
    });
    let mut body_expr = Expr::Logical {
        byte_offset: 0,
        op: LogicalOp::And,
        left: Box::new(local(31)),
        right: Box::new(Expr::Unary {
            op: perry_hir::UnaryOp::Not,
            operand: Box::new(local(32)),
        }),
    };
    match case {
        "eligible" => {}
        "any" => {
            params[0].ty = Type::Any;
        }
        "mixed" => {
            params[1].ty = Type::Number;
        }
        "numeric_predicate" => {
            params = vec![param(31, "a", Type::Number), param(32, "b", Type::Number)];
            local_ty = Type::Function(perry_hir::types::FunctionType {
                params: vec![
                    ("a".to_string(), Type::Number, false),
                    ("b".to_string(), Type::Number, false),
                ],
                return_type: Box::new(Type::Boolean),
                is_async: false,
                is_generator: false,
            });
            body_expr = Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Gt,
                left: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Sub,
                    left: Box::new(local(31)),
                    right: Box::new(local(32)),
                }),
                right: Box::new(number(0.0)),
            };
            call_args = vec![number(7.0), number(3.0)];
        }
        "capture" => {
            prefix.push(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 30,
                name: "enabled".to_string(),
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::Bool(true)),
            });
            captures.push(30);
            body_expr = Expr::Logical {
                byte_offset: 0,
                op: LogicalOp::And,
                left: Box::new(body_expr),
                right: Box::new(local(30)),
            };
        }
        "mutable_capture" => {
            prefix.push(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 30,
                name: "enabled".to_string(),
                ty: Type::Boolean,
                mutable: true,
                init: Some(Expr::Bool(true)),
            });
            captures.push(30);
            mutable_captures.push(30);
            body_expr = Expr::Logical {
                byte_offset: 0,
                op: LogicalOp::And,
                left: Box::new(body_expr),
                right: Box::new(local(30)),
            };
        }
        "dynamic" => {
            local_ty = Type::Any;
        }
        other => panic!("unknown typed-i1 closure fixture: {other}"),
    }

    let mut body = prefix;
    body.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 10,
            name: "pred".to_string(),
            ty: local_ty,
            mutable: false,
            init: Some(Expr::Closure {
                type_params: Vec::new(),
                byte_offset: 0,
                func_id: 301,
                params,
                return_type: Type::Boolean,
                body: vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 33,
                        name: "pred_base".to_string(),
                        ty: Type::Boolean,
                        mutable: false,
                        init: Some(body_expr),
                    },
                    Stmt::Return(Some(local(33)), 0),
                ],
                captures,
                mutable_captures,
                captures_this: false,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: None,
                is_arrow: true,
                is_async: false,
                is_generator: false,
                is_strict: false,
            }),
        },
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(local(10)),
                args: call_args,
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ]);

    module_with_classes_and_params(
        &format!("typed_i1_closure_{case}.ts"),
        Vec::new(),
        Vec::new(),
        Type::Boolean,
        body,
    )
}

fn typed_string_closure_clone_module(case: &str) -> Module {
    let mut params = vec![param(31, "s", Type::String)];
    let mut prefix = Vec::new();
    let mut captures = Vec::new();
    let mut mutable_captures = Vec::new();
    let mut local_ty = Type::Function(perry_hir::types::FunctionType {
        params: vec![("s".to_string(), Type::String, false)],
        return_type: Box::new(Type::String),
        is_async: false,
        is_generator: false,
    });
    let mut body_expr = local(31);
    match case {
        "eligible" => {}
        "any" => {
            params[0].ty = Type::Any;
        }
        "capture" => {
            prefix.push(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 30,
                name: "captured".to_string(),
                ty: Type::String,
                mutable: false,
                init: Some(Expr::String("captured".to_string())),
            });
            captures.push(30);
            body_expr = local(30);
        }
        "mutable_capture" => {
            prefix.push(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 30,
                name: "captured".to_string(),
                ty: Type::String,
                mutable: true,
                init: Some(Expr::String("captured".to_string())),
            });
            captures.push(30);
            mutable_captures.push(30);
            body_expr = local(30);
        }
        "dynamic" => {
            local_ty = Type::Any;
        }
        other => panic!("unknown typed-string closure fixture: {other}"),
    }

    let mut body = prefix;
    body.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 10,
            name: "id".to_string(),
            ty: local_ty,
            mutable: false,
            init: Some(Expr::Closure {
                type_params: Vec::new(),
                byte_offset: 0,
                func_id: 302,
                params,
                return_type: Type::String,
                body: vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: 33,
                        name: "copy".to_string(),
                        ty: Type::String,
                        mutable: false,
                        init: Some(body_expr),
                    },
                    Stmt::Return(Some(local(33)), 0),
                ],
                captures,
                mutable_captures,
                captures_this: false,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: None,
                is_arrow: true,
                is_async: false,
                is_generator: false,
                is_strict: false,
            }),
        },
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(local(10)),
                args: vec![Expr::String("input".to_string())],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ]);

    module_with_classes_and_params(
        &format!("typed_string_closure_{case}.ts"),
        Vec::new(),
        Vec::new(),
        Type::String,
        body,
    )
}

fn scalar_method_summary_module() -> Module {
    let mut point = class(
        101,
        "Point",
        vec![
            class_field("x", Type::Number),
            class_field("y", Type::Number),
        ],
    );
    point.constructor = Some(Function {
        byte_offset: 0,
        id: 100,
        name: "Point_constructor".to_string(),
        type_params: Vec::new(),
        params: vec![param(10, "x", Type::Number), param(11, "y", Type::Number)],
        return_type: Type::Any,
        body: vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "x".to_string(),
                value: Box::new(local(10)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "y".to_string(),
                value: Box::new(local(11)),
                byte_offset: 0,
                byte_end: 0,
            }),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    point.methods.push(Function {
        byte_offset: 0,
        id: 101,
        name: "sum".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
        body: vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::This),
                    property: "x".to_string(),
                }),
                right: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::This),
                    property: "y".to_string(),
                }),
            }),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });

    module_with_classes_and_params(
        "scalar_method_summary.ts",
        vec![point],
        Vec::new(),
        Type::Number,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 20,
                name: "p".to_string(),
                ty: Type::Named("Point".to_string()),
                mutable: false,
                init: Some(Expr::New {
                    byte_end: 0,
                    class_name: "Point".to_string(),
                    args: vec![number(1.25), number(2.75)],
                    type_args: Vec::new(),
                    byte_offset: 0,
                    cap_args_appended: 0,
                }),
            },
            Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(local(20)),
                        property: "sum".to_string(),
                    }),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            ),
        ],
    )
}

fn scalar_field_initializer_module() -> Module {
    let mut value_field = class_field("value", Type::Number);
    value_field.init = Some(number(42.0));
    let holder = class(109, "Holder", vec![value_field]);

    module_with_classes_and_params(
        "scalar_field_initializer.ts",
        vec![holder],
        Vec::new(),
        Type::Number,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 20,
                name: "holder".to_string(),
                ty: Type::Named("Holder".to_string()),
                mutable: false,
                init: Some(Expr::New {
                    byte_end: 0,
                    class_name: "Holder".to_string(),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: 0,
                    cap_args_appended: 0,
                }),
            },
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(20)),
                    property: "value".to_string(),
                }),
                0,
            ),
        ],
    )
}

fn scalar_method_field_write_module() -> Module {
    let mut counter = class(111, "Counter", vec![class_field("value", Type::Number)]);
    counter.constructor = Some(Function {
        byte_offset: 0,
        id: 110,
        name: "Counter_constructor".to_string(),
        type_params: Vec::new(),
        params: vec![param(10, "value", Type::Number)],
        return_type: Type::Any,
        body: vec![Stmt::Expr(Expr::PropertySet {
            object: Box::new(Expr::This),
            property: "value".to_string(),
            value: Box::new(local(10)),
            byte_offset: 0,
            byte_end: 0,
        })],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    counter.methods.push(Function {
        byte_offset: 0,
        id: 111,
        name: "bump".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
        body: vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "value".to_string(),
                value: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::This),
                        property: "value".to_string(),
                    }),
                    right: Box::new(int(1)),
                }),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::This),
                    property: "value".to_string(),
                }),
                0,
            ),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });

    let bump = || Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: Box::new(local(20)),
            property: "bump".to_string(),
        }),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    };
    module_with_classes_and_params(
        "scalar_method_field_write.ts",
        vec![counter],
        Vec::new(),
        Type::Number,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 20,
                name: "counter".to_string(),
                ty: Type::Named("Counter".to_string()),
                mutable: false,
                init: Some(Expr::New {
                    byte_end: 0,
                    class_name: "Counter".to_string(),
                    args: vec![number(40.0)],
                    type_args: Vec::new(),
                    byte_offset: 0,
                    cap_args_appended: 0,
                }),
            },
            Stmt::Expr(bump()),
            Stmt::Return(Some(bump()), 0),
        ],
    )
}

fn scalar_method_parameterized_field_write_module() -> Module {
    let mut module = scalar_method_field_write_module();
    module.name = "scalar_method_parameterized_field_write.ts".to_string();
    let method = &mut module.classes[0].methods[0];
    method.params = vec![param(12, "delta", Type::Number)];
    let Stmt::Expr(Expr::PropertySet { value, .. }) = &mut method.body[0] else {
        panic!("unexpected scalar field-write fixture method body");
    };
    let Expr::Binary { right, .. } = value.as_mut() else {
        panic!("unexpected scalar field-write fixture assignment");
    };
    **right = local(12);
    for stmt in &mut module.functions[0].body {
        let call = match stmt {
            Stmt::Expr(Expr::Call { args, .. })
            | Stmt::Return(Some(Expr::Call { args, .. }), _) => args,
            _ => continue,
        };
        call.push(number(1.0));
    }
    module
}

fn scalar_method_shadowed_by_field_module() -> Module {
    let mut module = scalar_method_summary_module();
    module.name = "scalar_method_shadowed_by_field.ts".to_string();
    module.classes[0]
        .fields
        .push(class_field("sum", Type::Number));
    module
}

fn scalar_method_numeric_local_temp_module(case: &str, mutable_temp: bool) -> Module {
    let mut module = scalar_method_summary_module();
    module.name = format!("scalar_method_numeric_local_temp_{case}.ts");
    module.classes[0].methods.clear();
    module.classes[0].methods.push(Function {
        byte_offset: 0,
        id: 103,
        name: "weighted".to_string(),
        type_params: Vec::new(),
        params: vec![param(12, "scale", Type::Number)],
        return_type: Type::Number,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 130,
                name: "shifted".to_string(),
                ty: Type::Number,
                mutable: mutable_temp,
                init: Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::This),
                        property: "x".to_string(),
                    }),
                    right: Box::new(local(12)),
                }),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 131,
                name: "scaled".to_string(),
                ty: Type::Number,
                mutable: false,
                init: Some(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Mul,
                    left: Box::new(local(130)),
                    right: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::This),
                        property: "y".to_string(),
                    }),
                }),
            },
            Stmt::Return(Some(local(131)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    module.functions[0].body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 20,
            name: "p".to_string(),
            ty: Type::Named("Point".to_string()),
            mutable: false,
            init: Some(Expr::New {
                byte_end: 0,
                class_name: "Point".to_string(),
                args: vec![number(1.25), number(2.75)],
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
            }),
        },
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(20)),
                    property: "weighted".to_string(),
                }),
                args: vec![number(3.0)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ];
    module
}

fn scalar_predicate_method_body(field: &str) -> Expr {
    Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Gt,
        left: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: Box::new(Expr::This),
            property: field.to_string(),
        }),
        right: Box::new(local(12)),
    }
}

fn scalar_method_boolean_predicate_module() -> Module {
    let mut module = scalar_method_summary_module();
    module.name = "scalar_method_boolean_predicate.ts".to_string();
    module.functions[0].return_type = Type::Boolean;
    module.functions[0].body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 20,
            name: "p".to_string(),
            ty: Type::Named("Point".to_string()),
            mutable: false,
            init: Some(Expr::New {
                byte_end: 0,
                class_name: "Point".to_string(),
                args: vec![number(4.0), number(2.0)],
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
            }),
        },
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(20)),
                    property: "isAbove".to_string(),
                }),
                args: vec![number(3.0)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ];
    module.classes[0].methods.clear();
    module.classes[0].methods.push(Function {
        byte_offset: 0,
        id: 102,
        name: "isAbove".to_string(),
        type_params: Vec::new(),
        params: vec![param(12, "limit", Type::Number)],
        return_type: Type::Boolean,
        body: vec![Stmt::Return(Some(scalar_predicate_method_body("x")), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    module
}

fn scalar_method_boolean_public_numeric_arg_module(case: &str, arg_ty: Type) -> Module {
    let mut module = scalar_method_boolean_predicate_module();
    module.name = format!("scalar_method_boolean_guarded_{case}_arg.ts");
    module.functions[0].params = vec![param(70, "limit", arg_ty)];
    module.functions[0].body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 20,
            name: "p".to_string(),
            ty: Type::Named("Point".to_string()),
            mutable: false,
            init: Some(Expr::New {
                byte_end: 0,
                class_name: "Point".to_string(),
                args: vec![number(4.0), number(2.0)],
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
            }),
        },
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(20)),
                    property: "isAbove".to_string(),
                }),
                args: vec![local(70)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ];
    module
}

fn scalar_method_boolean_public_numeric_expr_arg_module() -> Module {
    let mut module = scalar_method_boolean_predicate_module();
    module.name = "scalar_method_boolean_guarded_expr_arg.ts".to_string();
    module.functions[0].params = vec![
        param(70, "limit", Type::Number),
        param(71, "delta", Type::Int32),
    ];
    module.functions[0].body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 20,
            name: "p".to_string(),
            ty: Type::Named("Point".to_string()),
            mutable: false,
            init: Some(Expr::New {
                byte_end: 0,
                class_name: "Point".to_string(),
                args: vec![number(4.0), number(2.0)],
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
            }),
        },
        Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(20)),
                    property: "isAbove".to_string(),
                }),
                args: vec![Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(local(70)),
                    right: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Mul,
                        left: Box::new(local(71)),
                        right: Box::new(int(2)),
                    }),
                }],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            }),
            0,
        ),
    ];
    module
}

fn scalar_method_int32_bitwise_module(case: &str, field_ty: Type, arg_ty: Type) -> Module {
    let mut flags = class(
        111,
        "Flags",
        vec![
            class_field("mask", field_ty.clone()),
            class_field("salt", field_ty),
        ],
    );
    flags.constructor = Some(Function {
        byte_offset: 0,
        id: 110,
        name: "Flags_constructor".to_string(),
        type_params: Vec::new(),
        params: vec![
            param(10, "mask", Type::Int32),
            param(11, "salt", Type::Int32),
        ],
        return_type: Type::Any,
        body: vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "mask".to_string(),
                value: Box::new(local(10)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::This),
                property: "salt".to_string(),
                value: Box::new(local(11)),
                byte_offset: 0,
                byte_end: 0,
            }),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    flags.methods.push(Function {
        byte_offset: 0,
        id: 111,
        name: "mix".to_string(),
        type_params: Vec::new(),
        params: vec![param(12, "extra", arg_ty.clone())],
        return_type: Type::Int32,
        body: vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::BitAnd,
                left: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::BitOr,
                    left: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::BitXor,
                        left: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: 0,
                            object: Box::new(Expr::This),
                            property: "mask".to_string(),
                        }),
                        right: Box::new(local(12)),
                    }),
                    right: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::This),
                        property: "salt".to_string(),
                    }),
                }),
                right: Box::new(int(255)),
            }),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });

    let arg_is_any = matches!(&arg_ty, Type::Any);
    let call_arg = if arg_is_any { local(70) } else { int(12) };
    let params = if arg_is_any {
        vec![param(70, "extra", Type::Any)]
    } else {
        Vec::new()
    };
    module_with_classes_and_params(
        &format!("scalar_method_int32_bitwise_{case}.ts"),
        vec![flags],
        params,
        Type::Int32,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 20,
                name: "flags".to_string(),
                ty: Type::Named("Flags".to_string()),
                mutable: false,
                init: Some(Expr::New {
                    byte_end: 0,
                    class_name: "Flags".to_string(),
                    args: vec![int(42), int(7)],
                    type_args: Vec::new(),
                    byte_offset: 0,
                    cap_args_appended: 0,
                }),
            },
            Stmt::Return(
                Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(local(20)),
                        property: "mix".to_string(),
                    }),
                    args: vec![call_arg],
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                }),
                0,
            ),
        ],
    )
}

fn scalar_method_int32_bitwise_public_arg_module() -> Module {
    let mut module = scalar_method_int32_bitwise_module("guarded_arg", Type::Int32, Type::Int32);
    module.functions[0].params = vec![param(70, "extra", Type::Int32)];
    if let Stmt::Return(Some(Expr::Call { args, .. }), _) = &mut module.functions[0].body[1] {
        args[0] = local(70);
    } else {
        panic!("unexpected int32 bitwise scalar method fixture body");
    }
    module
}

fn scalar_method_int32_unsigned_shift_module() -> Module {
    let mut module = scalar_method_int32_bitwise_module("unsigned_shift", Type::Int32, Type::Int32);
    module.classes[0].methods[0].body = vec![Stmt::Return(
        Some(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::UShr,
            left: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::This),
                property: "mask".to_string(),
            }),
            right: Box::new(int(0)),
        }),
        0,
    )];
    module
}

fn scalar_method_int32_bitwise_local_temp_module() -> Module {
    let mut module = scalar_method_int32_bitwise_module("local_temp", Type::Int32, Type::Int32);
    module.classes[0].methods[0].body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 130,
            name: "mixed".to_string(),
            ty: Type::Int32,
            mutable: false,
            init: Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::BitXor,
                left: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::This),
                    property: "mask".to_string(),
                }),
                right: Box::new(local(12)),
            }),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 131,
            name: "shifted".to_string(),
            ty: Type::Int32,
            mutable: false,
            init: Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Shl,
                left: Box::new(local(130)),
                right: Box::new(int(1)),
            }),
        },
        Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::BitOr,
                left: Box::new(local(131)),
                right: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::This),
                    property: "salt".to_string(),
                }),
            }),
            0,
        ),
    ];
    module
}

fn scalar_method_boolean_negative_module(case: &str) -> Module {
    let mut module = scalar_method_boolean_predicate_module();
    module.name = format!("scalar_method_boolean_reject_{case}.ts");
    let method_idx = module.classes[0]
        .methods
        .iter()
        .position(|method| method.name == "isAbove")
        .unwrap();
    match case {
        "mutation" => {
            module.classes[0].methods[method_idx].body = vec![
                Stmt::Expr(Expr::PropertySet {
                    object: Box::new(Expr::This),
                    property: "x".to_string(),
                    value: Box::new(local(12)),
                    byte_offset: 0,
                    byte_end: 0,
                }),
                Stmt::Return(Some(scalar_predicate_method_body("x")), 0),
            ];
        }
        "unknown_call" => {
            module.classes[0].methods.push(Function {
                byte_offset: 0,
                id: 103,
                name: "readX".to_string(),
                type_params: Vec::new(),
                params: Vec::new(),
                return_type: Type::Number,
                body: vec![Stmt::Return(
                    Some(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: 0,
                        object: Box::new(Expr::This),
                        property: "x".to_string(),
                    }),
                    0,
                )],
                is_async: false,
                is_generator: false,
                is_strict: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            });
            module.classes[0].methods[method_idx].body = vec![Stmt::Return(
                Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Gt,
                    left: Box::new(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: 0,
                            object: Box::new(Expr::This),
                            property: "readX".to_string(),
                        }),
                        args: Vec::new(),
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    right: Box::new(local(12)),
                }),
                0,
            )];
        }
        "accessor" => {
            module.classes[0].getters.push((
                "score".to_string(),
                Function {
                    byte_offset: 0,
                    id: 104,
                    name: "get_score".to_string(),
                    type_params: Vec::new(),
                    params: Vec::new(),
                    return_type: Type::Number,
                    body: vec![Stmt::Return(
                        Some(Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: 0,
                            object: Box::new(Expr::This),
                            property: "x".to_string(),
                        }),
                        0,
                    )],
                    is_async: false,
                    is_generator: false,
                    is_strict: false,
                    is_exported: false,
                    captures: Vec::new(),
                    decorators: Vec::new(),
                    was_plain_async: false,
                    was_unrolled: false,
                    construct_only: false,
                },
            ));
            module.classes[0].methods[method_idx].body =
                vec![Stmt::Return(Some(scalar_predicate_method_body("score")), 0)];
        }
        "dynamic_property" => {
            module.classes[0].methods[method_idx].body = vec![Stmt::Return(
                Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Gt,
                    left: Box::new(Expr::index_get_at(
                        Box::new(Expr::This),
                        Box::new(Expr::String("x".to_string())),
                        0,
                    )),
                    right: Box::new(local(12)),
                }),
                0,
            )];
        }
        "computed_member_collision" => {
            module.classes[0]
                .computed_members
                .push(ClassComputedMember {
                    key_expr: Expr::String("isAbove".to_string()),
                    function: Function {
                        byte_offset: 0,
                        id: 105,
                        name: "__computed_isAbove".to_string(),
                        type_params: Vec::new(),
                        params: Vec::new(),
                        return_type: Type::Number,
                        body: vec![Stmt::Return(Some(number(1.0)), 0)],
                        is_async: false,
                        is_generator: false,
                        is_strict: false,
                        is_exported: false,
                        captures: Vec::new(),
                        decorators: Vec::new(),
                        was_plain_async: false,
                        was_unrolled: false,
                        construct_only: false,
                    },
                    is_static: false,
                    kind: ClassComputedMemberKind::Method,
                    source_order: 0,
                    names_declaration: false,
                });
        }
        "inherited_field_shadow" => {
            let base = class(99, "BasePoint", vec![class_field("isAbove", Type::Number)]);
            module.classes[0].extends_name = Some("BasePoint".to_string());
            module.classes.insert(0, base);
        }
        "any_arg" => {
            module.functions[0].params = vec![param(70, "limit", Type::Any)];
            module.functions[0].body = vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 20,
                    name: "p".to_string(),
                    ty: Type::Named("Point".to_string()),
                    mutable: false,
                    init: Some(Expr::New {
                        byte_end: 0,
                        class_name: "Point".to_string(),
                        args: vec![number(4.0), number(2.0)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        cap_args_appended: 0,
                    }),
                },
                Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: 0,
                            object: Box::new(local(20)),
                            property: "isAbove".to_string(),
                        }),
                        args: vec![local(70)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                ),
            ];
        }
        "any_arg_expr" => {
            module.functions[0].params = vec![param(70, "limit", Type::Any)];
            module.functions[0].body = vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 20,
                    name: "p".to_string(),
                    ty: Type::Named("Point".to_string()),
                    mutable: false,
                    init: Some(Expr::New {
                        byte_end: 0,
                        class_name: "Point".to_string(),
                        args: vec![number(4.0), number(2.0)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        cap_args_appended: 0,
                    }),
                },
                Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: 0,
                            object: Box::new(local(20)),
                            property: "isAbove".to_string(),
                        }),
                        args: vec![Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::Add,
                            left: Box::new(local(70)),
                            right: Box::new(int(1)),
                        }],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                ),
            ];
        }
        other => panic!("unknown scalar method predicate negative fixture: {other}"),
    }
    module
}

fn artifact_has_scalar_method_inline(artifact: &serde_json::Value, method: &str) -> bool {
    let method_note = format!("method={method}");
    artifact["records"]
        .as_array()
        .unwrap()
        .iter()
        .any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_inline"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note.as_str() == Some(method_note.as_str()))
                        && notes.iter().any(|note| note == "receiver=scalar_replaced")
                })
        })
}

#[test]
fn typed_f64_function_clone_emits_internal_clone_and_guarded_call() {
    let ir = String::from_utf8(
        compile_module(&typed_f64_clone_test_module(false), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_fn_typed_f64_function_abi_ts__add";
    let typed = "perry_fn_typed_f64_function_abi_ts__add$typed_f64";
    let generic_body = "perry_fn_typed_f64_function_abi_ts__add$generic";
    assert!(
        ir.contains(&format!("define internal double @{typed}")),
        "{ir}"
    );
    assert!(ir.contains(&format!("define double @{public}")), "{ir}");
    assert!(
        ir.contains(&format!("define internal double @{generic_body}")),
        "{ir}"
    );
    // Whole-module: at least one public entry guards a Number argument and
    // converts an INT32 box. `, 32761` alone no longer says that — the string
    // and i32 lanes carry the same constant.
    assert!(guards_number_arg(&ir), "{ir}");
    assert!(!tests_int32_tag(&ir), "{ir}");
    assert!(ir.contains(&format!("call double @{typed}")), "{ir}");
    assert!(
        ir.contains(&format!("call double @{generic_body}(")),
        "generic body fallback should remain present:\n{ir}"
    );
}

#[test]
fn typed_f64_public_trampoline_dispatches_before_generic_body() {
    let ir = String::from_utf8(
        compile_module(&typed_f64_clone_test_module(false), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_fn_typed_f64_function_abi_ts__add";
    let typed = "perry_fn_typed_f64_function_abi_ts__add$typed_f64";
    let generic_body = "perry_fn_typed_f64_function_abi_ts__add$generic";
    let wrapper_ir = function_ir_section(&ir, public);

    assert!(
        ir.contains(&format!("define internal double @{generic_body}")),
        "typed function should keep a separate generic body:\n{ir}"
    );
    assert!(
        guards_number_arg(&wrapper_ir) && !tests_int32_tag(&wrapper_ir),
        "public wrapper should guard and unbox numeric JSValue args:\n{wrapper_ir}"
    );
    let typed_call = wrapper_ir
        .find(&format!("call double @{typed}("))
        .unwrap_or_else(|| panic!("public wrapper should call typed clone:\n{wrapper_ir}"));
    let fallback_call = wrapper_ir
        .find(&format!("call double @{generic_body}("))
        .unwrap_or_else(|| {
            panic!("public wrapper should call generic body fallback:\n{wrapper_ir}")
        });
    assert!(
        typed_call < fallback_call,
        "public wrapper should dispatch to typed clone before the generic body fallback:\n{wrapper_ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(")),
        "public wrapper must not recursively call itself:\n{wrapper_ir}"
    );

    let artifact = compile_artifact_json_for_module(typed_f64_clone_test_module(false));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_f64_func_ref_call"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(&format!("typed_clone={typed}"))
                                && text.contains(&format!("generic_body={generic_body}"))
                        })
                    })
                })
        }),
        "expected direct-call artifact to record generic body fallback:\n{artifact:#}"
    );
}

/// #7238: the whole-function i64 specializer used to claim this shape (`a + b`
/// over two `number` params) and, in claiming it, suppress both the ordinary
/// f64 body and every typed-ABI clone. It was removed because neither half of
/// its contract — integral arguments, `|intermediate| <= 2^53` — is statically
/// provable for a `number` signature. The coverage it displaced is what must
/// now be present.
#[test]
fn number_add_function_takes_the_typed_f64_clone_not_an_i64_body() {
    let ir =
        String::from_utf8(compile_module(&number_add_module(), empty_opts()).unwrap()).unwrap();
    assert!(
        !ir.contains("perry_fn_typed_f64_function_abi_ts__add_i64"),
        "a `number` body must not be re-emitted in i64 registers:\n{ir}"
    );
    // Scoped to the public body and matched on the opcode alone, so neither a
    // parameter rename nor an unrelated `fptosi` elsewhere in the module can
    // make this vacuous. `a + b` has no reason to narrow a double to an
    // integer.
    let public = function_ir_section(&ir, "perry_fn_typed_f64_function_abi_ts__add");
    assert!(
        !public.contains("fptosi"),
        "a `number` function must not truncate its arguments on entry:\n{public}"
    );
    assert!(
        ir.contains("$typed_f64"),
        "the typed-f64 clone must be reachable once the i64 pass no longer \
         suppresses it:\n{ir}"
    );
}

#[test]
fn typed_string_function_clone_emits_internal_clone_and_guarded_wrapper() {
    let ir = String::from_utf8(
        compile_module(&typed_string_clone_test_module("positive"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_fn_typed_string_function_abi_ts__id";
    let typed = "perry_fn_typed_string_function_abi_ts__id$typed_string";
    let generic_body = "perry_fn_typed_string_function_abi_ts__id$generic";
    let caller = "perry_fn_typed_string_function_abi_ts__caller";
    let wrapper_ir = function_ir_section(&ir, public);
    let caller_ir = body_ir_section(&ir, caller);

    assert!(
        ir.contains(&format!("define internal i64 @{typed}(i64 %arg1)")),
        "typed string clone should use raw i64 StringHeader handles:\n{ir}"
    );
    assert!(
        ir.contains(&format!("define double @{public}(double %arg1)")),
        "public JSValue ABI wrapper must remain emitted:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define internal double @{generic_body}(double %arg1)"
        )),
        "generic JSValue ABI body must remain emitted separately:\n{ir}"
    );
    assert!(
        guards_string_arg(&wrapper_ir),
        "public wrapper should guard string JSValue args:\n{wrapper_ir}"
    );
    assert!(
        wrapper_ir.contains("call i64 @js_typed_string_arg_to_raw"),
        "public wrapper should unbox string args to raw handles:\n{wrapper_ir}"
    );
    assert!(
        wrapper_ir.contains(&format!("call i64 @{typed}(i64 ")),
        "public wrapper should call the raw string clone:\n{wrapper_ir}"
    );
    assert!(
        wrapper_ir.contains("call double @js_nanbox_string(i64 "),
        "typed string result should box at the public ABI boundary:\n{wrapper_ir}"
    );
    assert!(
        wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "string-guard failure should keep a generic body fallback:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("typed_string_call.fast")
            && caller_ir.contains("typed_string_call.fallback")
            && guards_string_arg(&caller_ir)
            && caller_ir.contains("call i64 @js_typed_string_arg_to_raw")
            && caller_ir.contains(&format!("call i64 @{typed}(i64 "))
            && caller_ir.contains("call double @js_nanbox_string(i64 "),
        "same-module direct string call should guard/unbox, call the raw clone, and box at the call boundary:\n{caller_ir}"
    );
    assert!(
        caller_ir.contains(&format!("call double @{generic_body}(double ")),
        "direct string-call guard failure should target the internal generic body:\n{caller_ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call double @{public}(double ")),
        "direct string-call guard failure must not recurse through the public wrapper:\n{caller_ir}"
    );
}

#[test]
fn typed_string_function_clone_rejects_unsupported_string_shapes() {
    for case in [
        "any_param",
        "number_param",
        "default_param",
        "rest_param",
        "concat_body",
    ] {
        let ir = String::from_utf8(
            compile_module(&typed_string_clone_test_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_string"),
            "{case} must stay on the ordinary JSValue ABI:\n{ir}"
        );
        assert_only_guarded_generic_splits(&ir, case);
    }
}

#[test]
fn artifact_records_typed_string_direct_call_selection() {
    let artifact = compile_artifact_json_for_module(typed_string_clone_test_module("positive"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_string_func_ref_call"
                && record["native_rep_name"] == "js_value"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_fn_typed_string_function_abi_ts__id$typed_string",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "generic_body=perry_fn_typed_string_function_abi_ts__id$generic",
                            )
                        })
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_signature=string(i64, ...)->string")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected typed-string direct-call artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_f64_function_clone_accepts_mixed_raw_signature_and_direct_call() {
    let ir = String::from_utf8(
        compile_module(&typed_f64_mixed_clone_test_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_fn_typed_f64_mixed_function_abi_ts__add";
    let typed = "perry_fn_typed_f64_mixed_function_abi_ts__add$typed_f64";
    let generic_body = "perry_fn_typed_f64_mixed_function_abi_ts__add$generic";
    let caller = "perry_fn_typed_f64_mixed_function_abi_ts__caller";
    let wrapper_ir = function_ir_section(&ir, public);
    let typed_ir = defined_function_ir_section(&ir, typed);
    let caller_ir = body_ir_section(&ir, caller);

    assert!(
        ir.contains(&format!(
            "define internal double @{typed}(double %arg1, i32 %arg2, i1 %arg6)"
        )),
        "typed f64 clone should carry mixed raw params internally:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define double @{public}(double %arg1, double %arg2, double %arg6)"
        )),
        "public wrapper must preserve the JSValue ABI:\n{ir}"
    );
    assert!(
        typed_ir.contains("sitofp i32 %arg2 to double")
            && typed_ir.contains("fadd double")
            && !tests_int32_tag(&typed_ir)
            && !typed_ir.contains("js_nanbox"),
        "typed clone body should avoid JSValue traffic on the hot path:\n{typed_ir}"
    );
    assert!(
        guards_number_arg(&wrapper_ir)
            && guards_i32_arg(&wrapper_ir)
            && guards_bool_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call double @{typed}(double %"))
            && wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "public wrapper should guard mixed JSValue args and keep generic fallback:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("typed_f64_call.fast")
            && unboxes_i32_arg(&caller_ir)
            && unboxes_bool_arg(&caller_ir)
            && caller_ir.contains(&format!("call double @{typed}(double "))
            && caller_ir.contains(&format!("call double @{generic_body}("))
            && !caller_ir.contains(&format!("call double @{public}(")),
        "same-module direct call should use the mixed raw clone plus generic body fallback, not the public wrapper:\n{caller_ir}"
    );

    let artifact = compile_artifact_json_for_module(typed_f64_mixed_clone_test_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_f64_func_ref_call"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(&format!("typed_clone={typed}"))
                                && text.contains(&format!("generic_body={generic_body}"))
                        })
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_signature=f64(f64, ...)->f64")
                })
        }),
        "expected mixed typed-f64 direct call artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_f64_function_clone_keeps_i32_locals_raw_until_f64_use() {
    let ir = String::from_utf8(
        compile_module(&typed_f64_i32_local_clone_test_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_fn_typed_f64_i32_local_function_abi_ts__add";
    let typed = "perry_fn_typed_f64_i32_local_function_abi_ts__add$typed_f64";
    let generic_body = "perry_fn_typed_f64_i32_local_function_abi_ts__add$generic";
    let caller = "perry_fn_typed_f64_i32_local_function_abi_ts__caller";
    let wrapper_ir = function_ir_section(&ir, public);
    let typed_ir = defined_function_ir_section(&ir, typed);
    let caller_ir = body_ir_section(&ir, caller);

    assert!(
        ir.contains(&format!(
            "define internal double @{typed}(double %arg1, i32 %arg2)"
        )),
        "typed f64 clone should accept the raw i32 parameter:\n{ir}"
    );
    assert!(
        typed_ir.contains(" or i32 %arg2, 1")
            && typed_ir.contains("sitofp i32 ")
            && typed_ir.contains(" fadd double")
            && !unboxes_i32_arg(&typed_ir)
            && !typed_ir.contains("js_nanbox"),
        "typed f64 clone should keep the Int32 local raw until it flows into f64 arithmetic:\n{typed_ir}"
    );
    assert!(
        guards_i32_arg(&wrapper_ir)
            && unboxes_i32_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call double @{typed}(double "))
            && wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "public wrapper should guard/unbox the Int32 ABI arg and keep the generic fallback:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("typed_f64_call.fast")
            && guards_i32_arg(&caller_ir)
            && unboxes_i32_arg(&caller_ir)
            && caller_ir.contains(&format!("call double @{typed}(double "))
            && caller_ir.contains(&format!("call double @{generic_body}("))
            && !caller_ir.contains(&format!("call double @{public}(")),
        "same-module direct call should target the mixed raw clone with generic-body fallback:\n{caller_ir}"
    );

    let artifact = compile_artifact_json_for_module(typed_f64_i32_local_clone_test_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_f64_func_ref_call"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(&format!("typed_clone={typed}"))
                                && text.contains(&format!("generic_body={generic_body}"))
                        })
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_signature=f64(f64, ...)->f64")
                })
        }),
        "expected typed-f64 direct-call artifact for raw i32 local clone:\n{artifact:#}"
    );
}

#[test]
fn typed_f64_function_clone_rejects_any_and_unsafe_mixed_parameter_signatures() {
    for case in ["any", "mixed"] {
        let ir = String::from_utf8(
            compile_module(&typed_f64_rejected_signature_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_f64"),
            "{case} unsafe ABI surface must stay generic:\n{ir}"
        );
        assert_only_guarded_generic_splits(&ir, case);
    }
}

#[test]
fn artifact_records_typed_clone_rejection_reasons() {
    let artifact = compile_artifact_json_for_module(typed_f64_rejected_signature_module("any"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "TypedCloneDecision"
                && record["consumer"] == "typed_f64_function_clone_decision"
                && record["native_rep_name"] == "js_value"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "typed_clone_rejected=param_not_f64")
                        && notes
                            .iter()
                            .any(|note| note == "typed_clone_kind=typed_f64_function")
                        && notes.iter().any(|note| note == "function_id=1")
                })
        }),
        "expected typed-f64 function rejection artifact:\n{artifact:#}"
    );

    let artifact = compile_artifact_json_for_module(typed_i1_method_clone_module("any"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "TypedCloneDecision"
                && record["consumer"] == "typed_i1_method_clone_decision"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "typed_clone_rejected=param_not_i1")
                        && notes
                            .iter()
                            .any(|note| note == "typed_clone_kind=typed_i1_method")
                        && notes.iter().any(|note| note == "method=check")
                })
        }),
        "expected typed-i1 method rejection artifact:\n{artifact:#}"
    );

    let artifact = compile_artifact_json_for_module(typed_string_clone_test_module("any_param"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "TypedCloneDecision"
                && record["consumer"] == "typed_string_function_clone_decision"
                && record["native_rep_name"] == "js_value"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "typed_clone_rejected=param_not_string")
                        && notes
                            .iter()
                            .any(|note| note == "typed_clone_kind=typed_string_function")
                        && notes.iter().any(|note| note == "function_id=1")
                })
        }),
        "expected typed-string function rejection artifact:\n{artifact:#}"
    );

    let artifact =
        compile_artifact_json_for_module(typed_f64_closure_clone_module("mutable_capture"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "TypedCloneDecision"
                && record["consumer"] == "typed_f64_closure_clone_decision"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "typed_clone_rejected=captures")
                        && notes
                            .iter()
                            .any(|note| note == "typed_clone_kind=typed_f64_closure")
                        && notes.iter().any(|note| note == "closure_func_id=300")
                })
        }),
        "expected typed-f64 mutable-capture rejection artifact:\n{artifact:#}"
    );

    let artifact =
        compile_artifact_json_for_module(typed_string_closure_clone_module("mutable_capture"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "TypedCloneDecision"
                && record["consumer"] == "typed_string_closure_clone_decision"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "typed_clone_rejected=captures")
                        && notes
                            .iter()
                            .any(|note| note == "typed_clone_kind=typed_string_closure")
                        && notes.iter().any(|note| note == "closure_func_id=302")
                })
        }),
        "expected typed-string mutable-capture rejection artifact:\n{artifact:#}"
    );
}

#[test]
fn explain_lowering_mode_records_broad_typed_clone_rejection_reasons() {
    let default_artifact = compile_artifact_json_for_module(typed_i1_clone_test_module());
    let default_records = default_artifact["records"].as_array().unwrap();
    assert!(
        !default_records.iter().any(|record| {
            record["expr_kind"] == "TypedCloneDecision"
                && record["consumer"] == "typed_f64_function_clone_decision"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "typed_clone_rejected=return_type_not_f64")
                })
        }),
        "default artifact mode should keep broad clone-family mismatch noise suppressed:\n{default_artifact:#}"
    );

    let explain_artifact = compile_artifact_json_for_module_with_opts_and_clone_rejections(
        typed_i1_clone_test_module_named("typed_i1_explain_rejections.ts"),
        empty_opts(),
        true,
    );
    let explain_records = explain_artifact["records"].as_array().unwrap();
    assert!(
        explain_records.iter().any(|record| {
            record["expr_kind"] == "TypedCloneDecision"
                && record["consumer"] == "typed_f64_function_clone_decision"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "typed_clone_rejected=return_type_not_f64")
                        && notes
                            .iter()
                            .any(|note| note == "typed_clone_kind=typed_f64_function")
                })
        }),
        "explain-lowering artifact mode should record broad clone rejection reasons:\n{explain_artifact:#}"
    );
}

#[test]
fn artifact_records_typed_f64_function_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_f64_clone_test_module(false));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_f64_func_ref_call"
                && record["native_rep_name"] == "f64"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_fn_typed_f64_function_abi_ts__add$typed_f64",
                            )
                        })
                    })
                })
        }),
        "expected typed-f64 clone selection artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_i1_function_clone_emits_internal_clone_and_guarded_call() {
    let ir =
        String::from_utf8(compile_module(&typed_i1_clone_test_module(), empty_opts()).unwrap())
            .unwrap();
    let generic = "perry_fn_typed_i1_function_abi_ts__both";
    let typed = "perry_fn_typed_i1_function_abi_ts__both$typed_i1";
    let generic_body = "perry_fn_typed_i1_function_abi_ts__both$generic";
    assert!(
        ir.contains(&format!("define internal i1 @{typed}(i1 %arg1, i1 %arg2)")),
        "typed bool clone should use i1 formal params and i1 return:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define double @{generic}(double %arg1, double %arg2)"
        )),
        "public JSValue ABI wrapper must remain emitted:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define internal double @{generic_body}(double %arg1, double %arg2)"
        )),
        "generic JSValue ABI body must remain emitted separately:\n{ir}"
    );
    assert!(guards_bool_arg(&ir), "{ir}");
    assert!(unboxes_bool_arg(&ir), "{ir}");
    assert!(
        ir.contains(&format!("call i1 @{typed}(i1 ")),
        "direct bool call should target the typed-i1 clone:\n{ir}"
    );
    assert!(
        ir.contains("zext i1"),
        "typed-i1 result should be converted for JSValue boxing at the call boundary:\n{ir}"
    );
    assert!(
        ir.contains("9222246136947933188") && ir.contains("9222246136947933187"),
        "typed-i1 result should box back to TAG_TRUE/TAG_FALSE:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call double @{generic_body}(")),
        "boolean-guard failure should keep a generic body fallback:\n{ir}"
    );
}

#[test]
fn typed_i1_public_trampoline_dispatches_before_generic_body() {
    let ir =
        String::from_utf8(compile_module(&typed_i1_clone_test_module(), empty_opts()).unwrap())
            .unwrap();
    let public = "perry_fn_typed_i1_function_abi_ts__both";
    let typed = "perry_fn_typed_i1_function_abi_ts__both$typed_i1";
    let generic_body = "perry_fn_typed_i1_function_abi_ts__both$generic";
    let wrapper_ir = function_ir_section(&ir, public);

    assert!(
        ir.contains(&format!("define internal double @{generic_body}")),
        "typed-i1 function should keep a separate generic body:\n{ir}"
    );
    assert!(
        guards_bool_arg(&wrapper_ir) && unboxes_bool_arg(&wrapper_ir),
        "public wrapper should guard and unbox boolean JSValue args:\n{wrapper_ir}"
    );
    let typed_call = wrapper_ir
        .find(&format!("call i1 @{typed}("))
        .unwrap_or_else(|| panic!("public wrapper should call typed-i1 clone:\n{wrapper_ir}"));
    let fallback_call = wrapper_ir
        .find(&format!("call double @{generic_body}("))
        .unwrap_or_else(|| {
            panic!("public wrapper should call generic body fallback:\n{wrapper_ir}")
        });
    assert!(
        typed_call < fallback_call,
        "public wrapper should dispatch to typed clone before the generic body fallback:\n{wrapper_ir}"
    );
    assert!(
        wrapper_ir.contains("zext i1")
            && wrapper_ir.contains("9222246136947933188")
            && wrapper_ir.contains("9222246136947933187"),
        "public wrapper should box the typed-i1 result at the ABI edge:\n{wrapper_ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(")),
        "public wrapper must not recursively call itself:\n{wrapper_ir}"
    );

    let artifact = compile_artifact_json_for_module(typed_i1_clone_test_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_i1_func_ref_call"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(&format!("typed_clone={typed}"))
                                && text.contains(&format!("generic_body={generic_body}"))
                        })
                    }) && notes
                        .iter()
                        .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected direct-call artifact to record generic body fallback:\n{artifact:#}"
    );
}

#[test]
fn artifact_records_typed_i1_function_clone_selection() {
    let artifact =
        compile_artifact_json_for_module(typed_i1_clone_test_module_named("typed_i1_artifact.ts"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_i1_func_ref_call"
                && record["native_rep_name"] == "js_value"
                && record["llvm_ty"] == "double"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_fn_typed_i1_artifact_ts__both$typed_i1",
                            )
                        })
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_signature=i1(i1, ...)->i1")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected typed-i1 clone selection artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_i1_function_clone_rejects_any_and_mixed_parameter_signatures() {
    for case in ["any", "mixed"] {
        let ir = String::from_utf8(
            compile_module(&typed_i1_rejected_signature_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_i1"),
            "{case} boolean ABI surface must stay generic:\n{ir}"
        );
        assert_only_guarded_generic_splits(&ir, case);
    }
}

#[test]
fn typed_i1_function_clone_rejects_mixed_direct_call_inputs() {
    let ir =
        String::from_utf8(compile_module(&typed_i1_mixed_callsite_module(), empty_opts()).unwrap())
            .unwrap();
    let generic = "perry_fn_typed_i1_function_abi_ts__both";
    let typed = "perry_fn_typed_i1_function_abi_ts__both$typed_i1";
    let caller = "perry_fn_typed_i1_function_abi_ts__caller";
    let caller_ir = body_ir_section(&ir, caller);
    assert!(
        ir.contains(&format!("define internal i1 @{typed}")),
        "callee should still have an eligible typed-i1 clone:\n{ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call i1 @{typed}(")),
        "call site with any/mixed inputs must not use the typed-i1 clone:\n{ir}"
    );
    assert!(
        !guards_bool_arg(&caller_ir),
        "call site with any/mixed inputs should stay on the generic call path:\n{ir}"
    );
    assert!(
        caller_ir.contains(&format!("call double @{generic}(")),
        "mixed direct call input should retain generic fallback call:\n{ir}"
    );
}

#[test]
fn typed_i1_numeric_predicate_function_uses_f64_params_and_public_wrapper() {
    let ir = String::from_utf8(
        compile_module(&typed_i1_numeric_predicate_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_fn_typed_i1_numeric_predicate_ts__above";
    let typed = "perry_fn_typed_i1_numeric_predicate_ts__above$typed_i1";
    let generic_body = "perry_fn_typed_i1_numeric_predicate_ts__above$generic";
    let caller = "perry_fn_typed_i1_numeric_predicate_ts__caller";
    let wrapper_ir = function_ir_section(&ir, public);
    let typed_ir = defined_function_ir_section(&ir, typed);
    let caller_ir = body_ir_section(&ir, caller);

    assert!(
        ir.contains(&format!(
            "define internal i1 @{typed}(double %arg1, double %arg2)"
        )),
        "numeric predicate clone should use f64 params and i1 return:\n{ir}"
    );
    assert!(
        typed_ir.contains(" fsub ") && typed_ir.contains("fcmp ogt double"),
        "numeric predicate body should stay in native f64/i1 SSA:\n{typed_ir}"
    );
    assert!(
        guards_number_arg(&wrapper_ir)
            && !tests_int32_tag(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i1 @{typed}(double ")),
        "public wrapper should guard/unbox f64 args before the i1 clone:\n{wrapper_ir}"
    );
    assert!(
        wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "public wrapper should retain a generic JSValue fallback:\n{wrapper_ir}"
    );
    assert!(
        guards_number_arg_banded(&caller_ir) && !tests_int32_tag(&caller_ir)
            && caller_ir.contains(&format!("call i1 @{typed}(double ")),
        "direct FuncRef lowering should use the mixed-signature typed-i1 clone after f64 guards:\n{caller_ir}"
    );
    assert!(
        caller_ir.contains(&format!("call double @{generic_body}(")),
        "direct caller should retain the generic body fallback on guard failure:\n{caller_ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call double @{public}(")),
        "same-module direct caller should not bounce through the public JSValue wrapper once mixed direct-call metadata exists:\n{caller_ir}"
    );

    let artifact = compile_artifact_json_for_module(typed_i1_numeric_predicate_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_i1_func_ref_call"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(&format!("typed_clone={typed}"))
                                && text.contains(&format!("generic_body={generic_body}"))
                        })
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_signature=i1(f64, ...)->i1")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected numeric-predicate direct call artifact to record f64 typed signature:\n{artifact:#}"
    );
}

#[test]
fn typed_i1_i32_predicate_function_uses_i32_params_and_public_wrapper() {
    let ir =
        String::from_utf8(compile_module(&typed_i1_i32_predicate_module(), empty_opts()).unwrap())
            .unwrap();
    let public = "perry_fn_typed_i1_i32_predicate_ts__above_i32";
    let typed = "perry_fn_typed_i1_i32_predicate_ts__above_i32$typed_i1";
    let generic_body = "perry_fn_typed_i1_i32_predicate_ts__above_i32$generic";
    let caller = "perry_fn_typed_i1_i32_predicate_ts__caller";
    let wrapper_ir = function_ir_section(&ir, public);
    let typed_ir = defined_function_ir_section(&ir, typed);
    let caller_ir = body_ir_section(&ir, caller);

    assert!(
        ir.contains(&format!(
            "define internal i1 @{typed}(i32 %arg1, i32 %arg2)"
        )),
        "Int32 predicate clone should use raw i32 params and i1 return:\n{ir}"
    );
    assert!(
        typed_ir.contains("icmp sgt i32 %arg1, %arg2") && !typed_ir.contains("fcmp "),
        "Int32 predicate body should stay in native i32/i1 SSA:\n{typed_ir}"
    );
    assert!(
        guards_i32_arg(&wrapper_ir)
            && unboxes_i32_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i1 @{typed}(i32 ")),
        "public wrapper should guard/unbox Int32 args before the i1 clone:\n{wrapper_ir}"
    );
    assert!(
        wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "public wrapper should retain a generic JSValue fallback:\n{wrapper_ir}"
    );
    assert!(
        guards_i32_arg(&caller_ir)
            && unboxes_i32_arg(&caller_ir)
            && caller_ir.contains(&format!("call i1 @{typed}(i32 ")),
        "direct FuncRef lowering should use the i32 typed-i1 clone after Int32 guards:\n{caller_ir}"
    );
    assert!(
        caller_ir.contains(&format!("call double @{generic_body}(")),
        "direct caller should retain the generic body fallback on guard failure:\n{caller_ir}"
    );

    let artifact = compile_artifact_json_for_module(typed_i1_i32_predicate_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_i1_func_ref_call"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(&format!("typed_clone={typed}"))
                                && text.contains(&format!("generic_body={generic_body}"))
                        })
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_signature=i1(i32, ...)->i1")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected Int32 predicate direct call artifact to record i32 typed signature:\n{artifact:#}"
    );
}

#[test]
fn typed_i32_return_function_uses_i32_params_return_and_public_wrapper() {
    let ir = String::from_utf8(
        compile_module(&typed_i32_return_module("positive"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_fn_typed_i32_return_positive_ts__mix_i32";
    let typed = "perry_fn_typed_i32_return_positive_ts__mix_i32$typed_i32";
    let generic_body = "perry_fn_typed_i32_return_positive_ts__mix_i32$generic";
    let caller = "perry_fn_typed_i32_return_positive_ts__caller";
    let wrapper_ir = function_ir_section(&ir, public);
    let typed_ir = defined_function_ir_section(&ir, typed);
    let caller_ir = body_ir_section(&ir, caller);

    assert!(
        ir.contains(&format!(
            "define internal i32 @{typed}(i32 %arg1, i32 %arg2)"
        )),
        "typed-i32 clone should use raw i32 params and i32 return:\n{ir}"
    );
    assert!(
        typed_ir.contains(" xor i32 %arg1, %arg2")
            && typed_ir.contains(" or i32 ")
            && !typed_ir.contains(" fadd ")
            && !typed_ir.contains(" sitofp "),
        "typed-i32 body should stay in native i32 SSA:\n{typed_ir}"
    );
    assert!(
        guards_i32_arg(&wrapper_ir)
            && unboxes_i32_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i32 @{typed}(i32 "))
            && boxes_i32_result(&wrapper_ir, typed),
        "public wrapper should guard/unbox Int32 args and box raw i32 at the ABI edge:\n{wrapper_ir}"
    );
    assert!(
        wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "public wrapper should retain a generic JSValue fallback:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("typed_i32_call.fast")
            && caller_ir.contains("typed_i32_call.fallback")
            && guards_i32_arg(&caller_ir)
            && unboxes_i32_arg(&caller_ir)
            && caller_ir.contains(&format!("call i32 @{typed}(i32 "))
            && boxes_i32_result(&caller_ir, typed),
        "direct FuncRef lowering should use the raw i32 clone after guards and box at the call boundary:\n{caller_ir}"
    );
    assert!(
        caller_ir.contains(&format!("call double @{generic_body}(")),
        "direct caller should retain the generic body fallback on guard failure:\n{caller_ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call double @{public}(")),
        "same-module direct caller should not bounce through the public JSValue wrapper:\n{caller_ir}"
    );
}

#[test]
fn typed_parse_rodata_names_are_unique_across_spec_and_boxed_bodies() {
    let ir = String::from_utf8(
        compile_module(&typed_parse_spec_clone_rodata_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    assert!(
        ir.contains("perry_fn_typed_parse_spec_clone_rodata_ts__parse_records$spec_i32"),
        "fixture must exercise the specialised and boxed body pair:\n{ir}"
    );

    let globals: Vec<&str> = ir
        .lines()
        .filter(|line| line.starts_with("@perry_typed_parse_keys_"))
        .collect();
    assert_eq!(
        globals.len(),
        2,
        "both function bodies must materialise their parse schema:\n{ir}"
    );
    let names: std::collections::HashSet<&str> = globals
        .iter()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert_eq!(
        names.len(),
        globals.len(),
        "module-level LLVM globals must not be redefined:\n{}",
        globals.join("\n")
    );
}

#[test]
fn artifact_records_typed_i32_function_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_i32_return_module("positive"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "Call"
                && record["consumer"] == "typed_i32_func_ref_call"
                && record["native_rep_name"] == "js_value"
                && record["llvm_ty"] == "double"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_fn_typed_i32_return_positive_ts__mix_i32$typed_i32",
                            )
                        })
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_signature=i32(i32, ...)->i32")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected typed-i32 direct-call artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_i32_return_function_rejects_annotation_only_or_unsafe_shapes() {
    for case in ["number_param", "number_return", "unsafe_add"] {
        let ir = String::from_utf8(
            compile_module(&typed_i32_return_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_i32"),
            "{case} must stay on the ordinary JSValue ABI:\n{ir}"
        );
        assert_only_guarded_generic_splits(&ir, case);
    }
}

#[test]
fn typed_i32_method_clone_emits_internal_clone_and_guarded_direct_call() {
    let ir = String::from_utf8(
        compile_module(&typed_i32_method_clone_module("eligible"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_i32_method_eligible_ts__Bits__mix_i32";
    let typed = "perry_method_typed_i32_method_eligible_ts__Bits__mix_i32$typed_i32";
    let generic_body = "perry_method_typed_i32_method_eligible_ts__Bits__mix_i32$generic";
    let wrapper_ir = function_ir_section(&ir, public);
    let typed_ir = defined_function_ir_section(&ir, typed);
    let caller_ir = body_ir_section(&ir, "perry_fn_typed_i32_method_eligible_ts__probe");

    assert!(
        ir.contains(&format!(
            "define internal i32 @{typed}(i32 %arg21, i32 %arg22)"
        )),
        "typed-i32 method clone should use raw i32 params and i32 return:\n{ir}"
    );
    assert!(
        typed_ir.contains(" xor i32 %arg21, %arg22")
            && typed_ir.contains(" or i32 ")
            && !typed_ir.contains(" fadd ")
            && !typed_ir.contains(" sitofp "),
        "typed-i32 method body should stay in native i32 SSA:\n{typed_ir}"
    );
    assert!(
        ir.contains(&format!(
            "define double @{public}(double %this_arg, double %arg21, double %arg22)"
        )) && ir.contains(&format!(
            "define internal double @{generic_body}(double %this_arg, double %arg21, double %arg22)"
        )),
        "typed-i32 method should expose a public JSValue wrapper and keep an internal generic body:\n{ir}"
    );
    assert!(
        guards_i32_arg(&wrapper_ir)
            && unboxes_i32_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i32 @{typed}(i32 "))
            && boxes_i32_result(&wrapper_ir, typed),
        "public method wrapper should guard/unbox Int32 args and box raw i32 at the ABI edge:\n{wrapper_ir}"
    );
    assert!(
        contains_inline_direct_method_shape_guard(caller_ir)
            && caller_ir.contains("typed_i32_method.fast")
            && caller_ir.contains("typed_i32_method.generic")
            && guards_i32_arg(&caller_ir)
            && unboxes_i32_arg(&caller_ir)
            && caller_ir.contains(&format!("call i32 @{typed}(i32 "))
            && boxes_i32_result(&caller_ir, typed),
        "exact direct method call should guard receiver/method identity, then guard/unbox Int32 args and call the clone:\n{caller_ir}"
    );
    assert!(
        caller_ir.contains(&format!("call double @{generic_body}(")),
        "direct typed-i32 guard failure should target the internal generic method body:\n{caller_ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call double @{public}(")),
        "direct typed-i32 guard failure must not recurse through the public wrapper:\n{caller_ir}"
    );
    assert!(
        !address_taken_outside_name_metadata(&ir, typed)
            && !address_taken_outside_name_metadata(&ir, generic_body),
        "runtime vtable must register the public wrapper, not internal typed/generic bodies:\n{ir}"
    );
}

#[test]
fn typed_i32_method_public_trampoline_dispatches_before_generic_body() {
    let ir = String::from_utf8(
        compile_module(&typed_i32_method_clone_module("eligible"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_i32_method_eligible_ts__Bits__mix_i32";
    let typed = "perry_method_typed_i32_method_eligible_ts__Bits__mix_i32$typed_i32";
    let generic_body = "perry_method_typed_i32_method_eligible_ts__Bits__mix_i32$generic";
    let wrapper_ir = function_ir_section(&ir, public);

    let typed_call = wrapper_ir
        .find(&format!("call i32 @{typed}("))
        .unwrap_or_else(|| {
            panic!("public method wrapper should call typed-i32 clone:\n{wrapper_ir}")
        });
    let fallback_call = wrapper_ir
        .find(&format!("call double @{generic_body}("))
        .unwrap_or_else(|| {
            panic!("public method wrapper should call generic body fallback:\n{wrapper_ir}")
        });
    assert!(
        typed_call < fallback_call,
        "public method wrapper should dispatch to typed clone before generic fallback:\n{wrapper_ir}"
    );
    assert!(
        guards_i32_arg(&wrapper_ir) && unboxes_i32_arg(&wrapper_ir),
        "public method wrapper should guard and unbox Int32 JSValue args:\n{wrapper_ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(")),
        "public method wrapper must not recursively call itself:\n{wrapper_ir}"
    );
}

#[test]
fn artifact_records_typed_i32_method_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_i32_method_clone_module("eligible"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MethodCall"
                && record["consumer"] == "typed_i32_method_direct_call"
                && record["native_rep_name"] == "js_value"
                && record["llvm_ty"] == "double"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_method_typed_i32_method_eligible_ts__Bits__mix_i32$typed_i32",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note
                            == "generic_method=perry_method_typed_i32_method_eligible_ts__Bits__mix_i32$generic"
                    }) && notes.iter().any(|note| note == "receiver_class=Bits")
                        && notes.iter().any(|note| note == "method=mix_i32")
                        && notes
                            .iter()
                            .any(|note| note == "typed_signature=i32(i32, ...)->i32")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected typed-i32 method direct-call artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_i32_method_clone_rejects_number_param_number_return_and_unsafe_add() {
    for case in ["number_param", "number_return", "unsafe_add"] {
        let ir = String::from_utf8(
            compile_module(&typed_i32_method_clone_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_i32"),
            "{case} method must stay off the typed-i32 method ABI:\n{ir}"
        );
    }
}

#[test]
fn typed_f64_method_clone_keeps_i32_locals_raw_until_f64_use() {
    let ir = String::from_utf8(
        compile_module(&typed_f64_i32_local_method_clone_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_f64_i32_local_method_abi_ts__Calc__mix";
    let typed = "perry_method_typed_f64_i32_local_method_abi_ts__Calc__mix$typed_f64";
    let generic_body = "perry_method_typed_f64_i32_local_method_abi_ts__Calc__mix$generic";
    let wrapper_ir = function_ir_section(&ir, public);
    let typed_ir = defined_function_ir_section(&ir, typed);
    let caller_ir = body_ir_section(&ir, "perry_fn_typed_f64_i32_local_method_abi_ts__probe");

    assert!(
        ir.contains(&format!(
            "define internal double @{typed}(double %arg21, i32 %arg22)"
        )),
        "typed f64 method clone should accept the raw i32 parameter:\n{ir}"
    );
    assert!(
        typed_ir.contains(" or i32 %arg22, 1")
            && typed_ir.contains("sitofp i32 ")
            && typed_ir.contains(" fadd double")
            && !unboxes_i32_arg(&typed_ir)
            && !typed_ir.contains("js_nanbox"),
        "typed f64 method clone should keep the Int32 local raw until f64 arithmetic:\n{typed_ir}"
    );
    assert!(
        guards_i32_arg(&wrapper_ir)
            && unboxes_i32_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call double @{typed}(double "))
            && wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "public method wrapper should guard/unbox the Int32 ABI arg and keep fallback:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("typed_f64_method.fast")
            && caller_ir.contains("typed_f64_method.generic")
            && guards_i32_arg(&caller_ir)
            && unboxes_i32_arg(&caller_ir)
            && caller_ir.contains(&format!("call double @{typed}(double "))
            && caller_ir.contains(&format!("call double @{generic_body}(")),
        "exact direct method call should use the raw clone with generic-body fallback:\n{caller_ir}"
    );
}

#[test]
fn typed_string_method_clone_emits_internal_clone_and_guarded_direct_call() {
    let ir = String::from_utf8(
        compile_module(&typed_string_method_clone_module("eligible"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_string_method_eligible_ts__Labeler__pick";
    let typed = "perry_method_typed_string_method_eligible_ts__Labeler__pick$typed_string";
    let generic_body = "perry_method_typed_string_method_eligible_ts__Labeler__pick$generic";
    let caller = "perry_fn_typed_string_method_eligible_ts__probe";
    let wrapper_ir = function_ir_section(&ir, public);
    let caller_ir = body_ir_section(&ir, caller);

    assert!(
        ir.contains(&format!("define internal i64 @{typed}(i64 %arg21)")),
        "typed-string method clone should use raw i64 StringHeader handles:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define double @{public}(double %this_arg, double %arg21)"
        )) && ir.contains(&format!(
            "define internal double @{generic_body}(double %this_arg, double %arg21)"
        )),
        "typed-string method should expose a public JSValue wrapper and keep an internal generic body:\n{ir}"
    );
    assert!(
        guards_string_arg(&wrapper_ir)
            && wrapper_ir.contains("call i64 @js_typed_string_arg_to_raw")
            && wrapper_ir.contains(&format!("call i64 @{typed}(i64 "))
            && wrapper_ir.contains("call double @js_nanbox_string(i64 ")
            && wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "public method wrapper should guard/unbox string args, call the raw clone, box the result, and keep generic fallback:\n{wrapper_ir}"
    );
    assert!(
        contains_inline_direct_method_shape_guard(caller_ir)
            && caller_ir.contains("typed_string_method.fast")
            && caller_ir.contains("typed_string_method.generic")
            && guards_string_arg(&caller_ir)
            && caller_ir.contains("call i64 @js_typed_string_arg_to_raw")
            && caller_ir.contains(&format!("call i64 @{typed}(i64 "))
            && caller_ir.contains("call double @js_nanbox_string(i64 "),
        "exact direct method call should guard receiver/method identity, then guard/unbox string args and call the raw clone:\n{caller_ir}"
    );
    assert!(
        caller_ir.contains(&format!("call double @{generic_body}(")),
        "direct typed-string guard failure should target the internal generic method body:\n{caller_ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call double @{public}(")),
        "direct typed-string guard failure must not recurse through the public wrapper:\n{caller_ir}"
    );
    assert!(
        !address_taken_outside_name_metadata(&ir, typed)
            && !address_taken_outside_name_metadata(&ir, generic_body),
        "runtime vtable must register the public wrapper, not internal typed/generic bodies:\n{ir}"
    );
}

#[test]
fn artifact_records_typed_string_method_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_string_method_clone_module("eligible"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MethodCall"
                && record["consumer"] == "typed_string_method_direct_call"
                && record["native_rep_name"] == "js_value"
                && record["llvm_ty"] == "double"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_method_typed_string_method_eligible_ts__Labeler__pick$typed_string",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note
                            == "generic_method=perry_method_typed_string_method_eligible_ts__Labeler__pick$generic"
                    }) && notes.iter().any(|note| note == "receiver_class=Labeler")
                        && notes.iter().any(|note| note == "method=pick")
                        && notes
                            .iter()
                            .any(|note| note == "typed_signature=string(string)->string")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected typed-string method direct-call artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_string_method_clone_rejects_unsupported_string_shapes() {
    for case in [
        "any_param",
        "number_param",
        "default_param",
        "rest_param",
        "concat_body",
    ] {
        let ir = String::from_utf8(
            compile_module(&typed_string_method_clone_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_string") && !ir.contains("typed_string_method.fast"),
            "{case} method must stay off the typed-string method ABI:\n{ir}"
        );
    }
}

#[test]
fn artifact_records_typed_string_method_clone_rejection_reason() {
    let artifact = compile_artifact_json_for_module(typed_string_method_clone_module("any_param"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "typed_string_method_clone_decision"
                && record["expr_kind"] == "TypedCloneDecision"
                && record["native_rep_name"] == "js_value"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes
                        .iter()
                        .any(|note| note == "typed_clone_rejected=param_not_string")
                        && notes
                            .iter()
                            .any(|note| note == "typed_clone_kind=typed_string_method")
                        && notes.iter().any(|note| note == "class=Labeler")
                        && notes.iter().any(|note| note == "method=pick")
                })
        }),
        "expected typed-string method rejection artifact for unsupported param:\n{artifact:#}"
    );
}

#[test]
fn typed_string_method_clone_rejects_dynamic_receiver_direct_call_site() {
    let ir = String::from_utf8(
        compile_module(
            &typed_string_method_clone_module("dynamic_receiver"),
            empty_opts(),
        )
        .unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_string_method_dynamic_receiver_ts__Labeler__pick";
    let typed = "perry_method_typed_string_method_dynamic_receiver_ts__Labeler__pick$typed_string";
    let caller_ir = defined_function_ir_section(
        &ir,
        "perry_fn_typed_string_method_dynamic_receiver_ts__probe",
    );

    assert!(
        ir.contains(&format!("define internal i64 @{typed}(i64 %arg21)"))
            && ir.contains(&format!("define double @{public}(")),
        "eligible method should still expose its public wrapper even when this call site is dynamic:\n{ir}"
    );
    assert!(
        !caller_ir.contains("typed_string_method.fast")
            && !caller_ir.contains(&format!("call i64 @{typed}(")),
        "dynamic receiver call site must not route directly to the typed-string method clone:\n{caller_ir}"
    );
}

#[test]
fn typed_i1_method_clone_emits_internal_clone_and_guarded_direct_call() {
    let ir = String::from_utf8(
        compile_module(&typed_i1_method_clone_module("eligible"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_i1_method_eligible_ts__Switch__check";
    let generic_body = "perry_method_typed_i1_method_eligible_ts__Switch__check$generic";
    let typed = "perry_method_typed_i1_method_eligible_ts__Switch__check$typed_i1";
    assert!(
        ir.contains(&format!(
            "define internal i1 @{typed}(i1 %arg21, i1 %arg22)"
        )),
        "typed method clone should use i1 formal params and i1 return:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define double @{public}(double %this_arg, double %arg21, double %arg22)"
        )),
        "public method ABI wrapper must remain emitted:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define internal double @{generic_body}(double %this_arg, double %arg21, double %arg22)"
        )),
        "generic method ABI body must remain emitted separately:\n{ir}"
    );
    assert!(contains_inline_direct_method_shape_guard(&ir), "{ir}");
    assert!(guards_bool_arg(&ir), "{ir}");
    assert!(unboxes_bool_arg(&ir), "{ir}");
    assert!(
        ir.contains(&format!("call i1 @{typed}(i1 ")),
        "typed direct call should target the clone:\n{ir}"
    );
    assert!(
        ir.contains("zext i1"),
        "typed-i1 method result should be converted for JSValue boxing:\n{ir}"
    );
    assert!(
        ir.contains("9222246136947933188") && ir.contains("9222246136947933187"),
        "typed-i1 method result should box back to TAG_TRUE/TAG_FALSE:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call double @{generic_body}(")),
        "boolean-guard failure should keep a generic method fallback:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_native_call_method"),
        "receiver/method guard failure should keep the dynamic generic fallback:\n{ir}"
    );
    assert!(
        !address_taken_outside_name_metadata(&ir, typed),
        "typed clone must not be registered in the runtime vtable:\n{ir}"
    );
    assert!(
        !address_taken_outside_name_metadata(&ir, generic_body),
        "generic body must not be registered in the runtime vtable:\n{ir}"
    );
}

#[test]
fn typed_i1_method_public_trampoline_dispatches_before_generic_body() {
    let ir = String::from_utf8(
        compile_module(&typed_i1_method_clone_module("eligible"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_i1_method_eligible_ts__Switch__check";
    let typed = "perry_method_typed_i1_method_eligible_ts__Switch__check$typed_i1";
    let generic_body = "perry_method_typed_i1_method_eligible_ts__Switch__check$generic";
    let wrapper_ir = function_ir_section(&ir, public);

    assert!(
        guards_bool_arg(&wrapper_ir) && unboxes_bool_arg(&wrapper_ir),
        "public method wrapper should guard and unbox boolean JSValue args:\n{wrapper_ir}"
    );
    let typed_call = wrapper_ir
        .find(&format!("call i1 @{typed}("))
        .unwrap_or_else(|| panic!("public method wrapper should call typed clone:\n{wrapper_ir}"));
    let fallback_call = wrapper_ir
        .find(&format!("call double @{generic_body}("))
        .unwrap_or_else(|| {
            panic!("public method wrapper should call generic body fallback:\n{wrapper_ir}")
        });
    assert!(
        typed_call < fallback_call,
        "public method wrapper should dispatch to typed clone before generic fallback:\n{wrapper_ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(")),
        "public method wrapper must not recursively call itself:\n{wrapper_ir}"
    );
    assert!(
        wrapper_ir.contains("zext i1")
            && wrapper_ir.contains("9222246136947933188")
            && wrapper_ir.contains("9222246136947933187"),
        "public typed-i1 method wrapper should box the i1 result at the ABI boundary:\n{wrapper_ir}"
    );
}

#[test]
fn artifact_records_typed_i1_method_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_i1_method_clone_module("eligible"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MethodCall"
                && record["consumer"] == "typed_i1_method_direct_call"
                && record["native_rep_name"] == "js_value"
                && record["llvm_ty"] == "double"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_method_typed_i1_method_eligible_ts__Switch__check$typed_i1",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "generic_method=perry_method_typed_i1_method_eligible_ts__Switch__check$generic",
                            )
                        })
                    }) && notes.iter().any(|note| note == "method=check")
                        && notes
                            .iter()
                        .any(|note| note == "typed_signature=i1(i1, ...)->i1")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected typed-i1 method clone selection artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_i1_numeric_predicate_method_uses_f64_params_and_guarded_direct_call() {
    let ir = String::from_utf8(
        compile_module(&typed_i1_numeric_predicate_method_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_i1_numeric_method_ts__Meter__above";
    let generic_body = "perry_method_typed_i1_numeric_method_ts__Meter__above$generic";
    let typed = "perry_method_typed_i1_numeric_method_ts__Meter__above$typed_i1";
    let caller = "perry_fn_typed_i1_numeric_method_ts__probe";
    let wrapper_ir = function_ir_section(&ir, public);
    let typed_ir = defined_function_ir_section(&ir, typed);
    let caller_ir = body_ir_section(&ir, caller);

    assert!(
        ir.contains(&format!(
            "define internal i1 @{typed}(double %arg21, double %arg22)"
        )),
        "numeric predicate method clone should use f64 params and i1 return:\n{ir}"
    );
    assert!(
        typed_ir.contains(" fsub ") && typed_ir.contains("fcmp ogt double"),
        "numeric predicate method body should stay in native f64/i1 SSA:\n{typed_ir}"
    );
    assert!(
        guards_number_arg(&wrapper_ir)
            && !tests_int32_tag(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i1 @{typed}(double ")),
        "public method wrapper should guard/unbox f64 args before the i1 clone:\n{wrapper_ir}"
    );
    assert!(
        contains_inline_direct_method_shape_guard(caller_ir)
            && guards_number_arg_banded(&caller_ir) && !tests_int32_tag(&caller_ir)
            && caller_ir.contains(&format!("call i1 @{typed}(double ")),
        "exact direct method call should use the mixed-signature typed-i1 clone after f64 guards:\n{caller_ir}"
    );
    assert!(
        caller_ir.contains(&format!("call double @{generic_body}(")),
        "direct method call should retain generic body fallback on typed guard failure:\n{caller_ir}"
    );
    assert!(
        caller_ir.contains("call double @js_native_call_method"),
        "receiver/method guard failure should keep the dynamic generic fallback:\n{caller_ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call double @{public}(")),
        "exact same-module direct method call should not bounce through the public JSValue wrapper:\n{caller_ir}"
    );

    let artifact = compile_artifact_json_for_module(typed_i1_numeric_predicate_method_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MethodCall"
                && record["consumer"] == "typed_i1_method_direct_call"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(&format!("typed_clone={typed}"))
                        })
                    }) && notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(&format!("generic_method={generic_body}"))
                        })
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_signature=i1(f64, ...)->i1")
                        && notes.iter().any(|note| note == "method=above")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected numeric-predicate method direct call artifact to record f64 typed signature:\n{artifact:#}"
    );
}

#[test]
fn typed_i1_method_clone_rejects_any_and_mixed_parameter_signatures() {
    for case in ["any", "mixed"] {
        let ir = String::from_utf8(
            compile_module(&typed_i1_method_clone_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_i1"),
            "{case} method must stay on the generic method ABI:\n{ir}"
        );
    }
}

#[test]
fn typed_i1_method_clone_rejects_dynamic_receiver_call_site() {
    let ir = String::from_utf8(
        compile_module(&typed_i1_method_clone_module("dynamic"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_i1_method_dynamic_ts__Switch__check";
    let typed = "perry_method_typed_i1_method_dynamic_ts__Switch__check$typed_i1";
    assert!(
        ir.contains(&format!("define internal i1 @{typed}")),
        "eligible method should still have an internal typed-i1 clone:\n{ir}"
    );
    let wrapper_ir = function_ir_section(&ir, public);
    let non_wrapper_ir = ir.replace(wrapper_ir, "");
    assert!(
        wrapper_ir.contains(&format!("call i1 @{typed}(")),
        "dynamic dispatch should be able to reach the public typed method wrapper:\n{wrapper_ir}"
    );
    assert!(
        !non_wrapper_ir.contains(&format!("call i1 @{typed}(")),
        "dynamic receiver call must not use the direct typed-i1 method clone path:\n{ir}"
    );
    // The generic arm of a class-dispatch site is the universal slow method
    // call (`js_method_call_slow`).
    assert!(
        non_wrapper_ir.contains("call double @js_method_call_slow("),
        "dynamic receiver call should dispatch through the generic method site:\n{ir}"
    );
}

#[test]
fn typed_f64_method_clone_emits_internal_clone_and_guarded_direct_call() {
    let ir =
        String::from_utf8(compile_module(&typed_f64_method_clone_module(), empty_opts()).unwrap())
            .unwrap();
    let public = "perry_method_typed_f64_method_abi_ts__Calc__mix";
    let generic_body = "perry_method_typed_f64_method_abi_ts__Calc__mix$generic";
    let typed = "perry_method_typed_f64_method_abi_ts__Calc__mix$typed_f64";
    assert!(
        ir.contains(&format!(
            "define internal double @{typed}(double %arg21, double %arg22)"
        )),
        "typed method clone should use only f64 formal params and f64 return:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define double @{public}(double %this_arg, double %arg21, double %arg22)"
        )),
        "public method ABI wrapper must remain emitted:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define internal double @{generic_body}(double %this_arg, double %arg21, double %arg22)"
        )),
        "generic method ABI body must remain emitted separately:\n{ir}"
    );
    assert!(contains_inline_direct_method_shape_guard(&ir), "{ir}");
    // Whole-module: at least one public entry guards a Number argument and
    // converts an INT32 box. `, 32761` alone no longer says that — the string
    // and i32 lanes carry the same constant.
    assert!(guards_number_arg(&ir), "{ir}");
    assert!(!tests_int32_tag(&ir), "{ir}");
    assert!(
        ir.contains(&format!("call double @{typed}(double ")),
        "typed direct call should target the clone:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call double @{generic_body}(")),
        "numeric-guard failure should keep a generic method fallback:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_native_call_method"),
        "receiver/method guard failure should keep the dynamic generic fallback:\n{ir}"
    );
    assert!(
        !address_taken_outside_name_metadata(&ir, typed),
        "typed clone must not be registered in the runtime vtable:\n{ir}"
    );
    assert!(
        !address_taken_outside_name_metadata(&ir, generic_body),
        "generic body must not be registered in the runtime vtable:\n{ir}"
    );
}

#[test]
fn typed_f64_method_public_trampoline_dispatches_before_generic_body() {
    let ir =
        String::from_utf8(compile_module(&typed_f64_method_clone_module(), empty_opts()).unwrap())
            .unwrap();
    let public = "perry_method_typed_f64_method_abi_ts__Calc__mix";
    let typed = "perry_method_typed_f64_method_abi_ts__Calc__mix$typed_f64";
    let generic_body = "perry_method_typed_f64_method_abi_ts__Calc__mix$generic";
    let wrapper_ir = function_ir_section(&ir, public);

    assert!(
        guards_number_arg(&wrapper_ir) && !tests_int32_tag(&wrapper_ir),
        "public method wrapper should guard and unbox numeric JSValue args:\n{wrapper_ir}"
    );
    let typed_call = wrapper_ir
        .find(&format!("call double @{typed}("))
        .unwrap_or_else(|| panic!("public method wrapper should call typed clone:\n{wrapper_ir}"));
    let fallback_call = wrapper_ir
        .find(&format!("call double @{generic_body}("))
        .unwrap_or_else(|| {
            panic!("public method wrapper should call generic body fallback:\n{wrapper_ir}")
        });
    assert!(
        typed_call < fallback_call,
        "public method wrapper should dispatch to typed clone before generic fallback:\n{wrapper_ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(")),
        "public method wrapper must not recursively call itself:\n{wrapper_ir}"
    );
}

#[test]
fn artifact_records_typed_f64_method_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_f64_method_clone_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MethodCall"
                && record["consumer"] == "typed_f64_method_direct_call"
                && record["native_rep_name"] == "f64"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_method_typed_f64_method_abi_ts__Calc__mix$typed_f64",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "generic_method=perry_method_typed_f64_method_abi_ts__Calc__mix$generic",
                            )
                        })
                    }) && notes.iter().any(|note| note == "method=mix")
                })
        }),
        "expected typed-f64 method clone selection artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_f64_method_clone_rejects_this_default_rest_and_any() {
    for case in ["this", "default", "rest", "any"] {
        let ir = String::from_utf8(
            compile_module(&typed_f64_method_negative_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_f64"),
            "{case} method must stay on the generic method ABI:\n{ir}"
        );
    }
}

#[test]
fn typed_f64_receiver_method_clone_raw_loads_after_composed_guards() {
    // NOT pinned, deliberately (#7493). #7493's sweep listed this among the
    // failures `PERRY_RS4GC=0` heals; run alone it fails under BOTH lowerings,
    // so that reading was an artifact of whole-suite ordering. It is a plain
    // drifted assertion — the caller no longer emits a `$generic` call on guard
    // failure — and is tracked in #7506, not here.
    let ir = String::from_utf8(
        compile_module(&typed_f64_receiver_method_positive_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_method_typed_f64_receiver_method_ts__Point__score";
    let generic_body = "perry_method_typed_f64_receiver_method_ts__Point__score$generic";
    let typed = "perry_method_typed_f64_receiver_method_ts__Point__score$typed_f64_recv";
    let pshape_body = "perry_method_typed_f64_receiver_method_ts__Point__score$pshape";
    let caller = "perry_fn_typed_f64_receiver_method_ts__probe";
    let typed_ir = defined_function_ir_section(&ir, typed);
    let caller_ir = body_ir_section(&ir, caller);

    assert!(
        ir.contains(&format!(
            "define internal double @{typed}(i64 %this_obj, double %arg21)"
        )),
        "receiver method clone should take a raw receiver handle plus raw f64 args:\n{ir}"
    );
    assert!(
        ir.contains(&format!(
            "define double @{public}(double %this_arg, double %arg21)"
        )),
        "public method ABI must stay boxed:\n{ir}"
    );
    assert!(
        typed_ir.contains("inttoptr i64 %this_obj to ptr")
            && typed_ir.contains("getelementptr i8, ptr")
            && typed_ir.matches("load double").count() >= 2
            && typed_ir.contains(" fadd ")
            && typed_ir.contains(" fmul ")
            && !typed_ir.contains("js_number_coerce")
            && !typed_ir.contains("js_dynamic_string_or_number_add"),
        "typed receiver clone should raw-load receiver fields and stay in f64 SSA:\n{typed_ir}"
    );
    let method_guard = caller_ir
        .find("call i32 @js_typed_feedback_method_direct_call_guard")
        .unwrap_or_else(|| panic!("caller should use the full method-direct guard:\n{caller_ir}"));
    // The method-direct PROOF that dominates the fast arm is the inline
    // shape probe (its first block loads the prototype-override latch) —
    // the runtime guard is that probe's miss edge and is emitted after the
    // fast arm in text order. Either form is the same proof; take whichever
    // comes first so the ordering assertion below is about the proof, not
    // about which emission shape carried it.
    let inline_probe = caller_ir.find("method_direct.inline_deref");
    let method_proof = inline_probe.map_or(method_guard, |p| p.min(method_guard));
    // The method-override receiver-clone gate calls the field guard
    // directly; what this assertion is about is that a field proof exists and
    // dominates the typed call. (A class-field READ is a shape-site read with
    // no guard of its own, #12483.)
    let field_guard = caller_ir
        .find("call i32 @js_typed_feedback_class_field_get_guard")
        .unwrap_or_else(|| panic!("caller should guard raw-f64 receiver fields:\n{caller_ir}"));
    // Same for the raw-f64 FIELD proof: one inline class-field precheck
    // (the field-GET sites' form, first mentioned by its `deref` block in the
    // branch that enters it) dominates the typed call, and the per-field
    // runtime guard is that precheck's miss edge.
    let inline_field_precheck = caller_ir.find("class_field_inline.deref");
    let field_proof = inline_field_precheck.map_or(field_guard, |p| p.min(field_guard));
    let typed_call = caller_ir
        .find(&format!("call double @{typed}(i64 "))
        .unwrap_or_else(|| panic!("caller should call the receiver clone:\n{caller_ir}"));
    assert!(
        method_proof < field_proof && field_proof < typed_call,
        "receiver clone must run only after method-direct and raw-f64 field guards:\n{caller_ir}"
    );
    // #7506: this used to assert the guard-failure edge calls `$generic` BY
    // NAME, and it drifted — the edge now calls `$pshape`, a Ptr<Shape> clone.
    // That is a refinement, not a miscompile, but only for a reason a
    // symbol-presence check cannot express, so the assertion is re-pointed at
    // the PROPERTY the composition has to preserve (the #7492 shape).
    //
    // The three outcomes must stay three:
    //
    //   1. method-direct guard fails  -> fully dynamic `js_native_call_method_by_id`
    //   2. raw-f64 field guard passes -> `$typed_f64_recv`, which raw-loads the
    //      receiver's slots with NO coercion
    //   3. raw-f64 field guard FAILS  -> a clone that may use the shape's slot
    //      offsets but must NOT assume the slots hold canonical raw f64
    //
    // What makes (3) sound is not which symbol it is, it is that the callee
    // preserves coercion semantics after loading. `$pshape` may use
    // `inttoptr` + `getelementptr` + `load double` because the shape guarantees
    // the OFFSETS, but it must tag-dispatch the `+` and then ToNumber that
    // possibly boxed result before the following multiply. `$generic` is also
    // acceptable here; what must never appear on this edge is
    // `$typed_f64_recv`, whose whole premise is the guard that just failed.
    let field_guard_branch = caller_ir[field_guard..]
        .lines()
        .find(|line| line.trim_start().starts_with("br i1 "))
        .unwrap_or_else(|| panic!("field guards should feed a conditional branch:\n{caller_ir}"));
    let mut field_guard_successors = field_guard_branch
        .split("label %")
        .skip(1)
        .map(|part| part.split([',', ' ']).next().unwrap());
    let success_label = field_guard_successors.next().unwrap_or_else(|| {
        panic!("field-guard branch should have a success edge: {field_guard_branch}")
    });
    let failure_label = field_guard_successors.next().unwrap_or_else(|| {
        panic!("field-guard branch should have a failure edge: {field_guard_branch}")
    });
    let basic_block = |label: &str| {
        let marker = format!("\n{label}:\n");
        let start = caller_ir
            .find(&marker)
            .unwrap_or_else(|| panic!("basic block `{label}` not found:\n{caller_ir}"))
            + marker.len();
        let rest = &caller_ir[start..];
        &rest[..rest.find("\n\n").unwrap_or(rest.len())]
    };
    // Either edge may enter a call-site stack check first (36a74ffa6a), which
    // rejoins the edge's own target.
    let success_label = through_stack_check(caller_ir, success_label);
    let failure_label = through_stack_check(caller_ir, failure_label);
    let success_block = basic_block(&success_label);
    let failure_block = basic_block(&failure_label);
    assert!(
        success_block.contains(&format!("call double @{typed}(i64 ")),
        "the raw-f64 field-guard success edge must call the raw-f64 receiver clone:\n\
         {success_block}"
    );
    assert!(
        !failure_block.contains(&format!("call double @{typed}(")),
        "the raw-f64 field-guard failure edge must not call the raw-f64 receiver clone:\n\
         {failure_block}"
    );
    let failure_edge_callee = [generic_body, pshape_body]
        .into_iter()
        .find(|sym| failure_block.contains(&format!("call double @{sym}(")))
        .unwrap_or_else(|| {
            panic!(
                "raw-f64 field guard failure must reach a clone that does not \
                 assume raw-f64 slots (`$generic` or `$pshape`):\n{failure_block}"
            )
        });
    if failure_edge_callee == pshape_body {
        let pshape_ir = defined_function_ir_section(&ir, pshape_body);
        let dynamic_add = pshape_ir
            .find("call double @js_dynamic_string_or_number_add(")
            .unwrap_or_else(|| {
                panic!("the Ptr<Shape> clone must tag-dispatch declared-only `+`:\n{pshape_ir}")
            });
        let multiply = pshape_ir
            .find("call double @js_dynamic_mul(")
            .unwrap_or_else(|| {
                panic!(
                    "the Ptr<Shape> clone must dynamically coerce the possibly boxed `+` result and annotation-only argument:\n\
                     {pshape_ir}"
                )
            });
        assert!(
            dynamic_add < multiply,
            "the Ptr<Shape> clone reached on raw-f64 guard FAILURE must \
             keep the possibly boxed `+` result on semantically dynamic multiplication:\n\
             {pshape_ir}"
        );
        // Annotation-only operands still must not reach raw multiplication on
        // the strength of the annotation. They may reach it after a runtime
        // tag test, which is the same standard `+` has held since #9159 and
        // which `*` now shares: the diamond's cold arm keeps `js_dynamic_mul`.
        assert!(
            !pshape_ir.contains(" fmul ") || pshape_ir.contains("guarded_arith.numeric"),
            "annotation-only operands must not reach UNGUARDED raw f64 multiplication in `$pshape`:\n{pshape_ir}"
        );
    }
    assert!(
        caller_ir.contains("call double @js_native_call_method_by_id"),
        "method-direct guard failure should retain dynamic method fallback:\n{caller_ir}"
    );
    assert!(
        !ir.contains(&format!("define internal double @{}$typed_f64(", public)),
        "field-reading receiver methods should not use the receiver-less typed method ABI:\n{ir}"
    );
}

#[test]
fn artifact_records_typed_f64_receiver_method_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_f64_receiver_method_positive_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "MethodCall"
                && record["consumer"] == "typed_f64_receiver_method_direct_call"
                && record["native_rep_name"] == "f64"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_method_typed_f64_receiver_method_ts__Point__score$typed_f64_recv",
                            )
                        })
                    }) && notes.iter().any(|note| note == "receiver_arg=i64")
                        && notes
                            .iter()
                            .any(|note| note == "raw_f64_field_guard=required")
                })
        }),
        "expected typed-f64 receiver method clone artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_f64_receiver_method_clone_rejects_unsafe_cases() {
    for case in [
        "this_escape",
        "field_mutation",
        "nested_call",
        "non_numeric_field",
        "computed_member",
        "accessor",
    ] {
        let ir = String::from_utf8(
            compile_module(
                &typed_f64_receiver_method_negative_module(case),
                empty_opts(),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_f64_recv"),
            "{case} receiver method must not get a raw receiver clone:\n{ir}"
        );
    }
}

#[test]
fn typed_f64_receiver_method_clone_rejects_inherited_and_dynamic_call_sites() {
    for case in ["inherited_receiver", "dynamic_receiver"] {
        let ir = String::from_utf8(
            compile_module(
                &typed_f64_receiver_method_negative_module(case),
                empty_opts(),
            )
            .unwrap(),
        )
        .unwrap();
        let caller = format!("perry_fn_typed_f64_receiver_method_reject_{case}_ts__probe");
        let caller_ir = defined_function_ir_section(&ir, &caller);
        assert!(
            !caller_ir.contains("$typed_f64_recv"),
            "{case} call site must not use the raw receiver clone:\n{caller_ir}"
        );
    }
}

#[test]
fn typed_f64_closure_clone_emits_internal_clone_and_guarded_direct_call() {
    let ir = String::from_utf8(
        compile_module(&typed_f64_closure_clone_module("eligible"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_closure_typed_f64_closure_abi_ts__300";
    let generic_body = "perry_closure_typed_f64_closure_abi_ts__300$generic";
    let typed = "perry_closure_typed_f64_closure_abi_ts__300$typed_f64";
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        ir.contains(&format!(
            "define internal double @{typed}(i64 %this_closure, double %arg31, double %arg32)"
        )),
        "typed closure clone should carry the closure handle plus f64 formal params and f64 return:\n{ir}"
    );
    assert!(
        ir.contains(&format!("define double @{public}(i64 %this_closure"))
            && ir.contains(&format!(
                "define internal double @{generic_body}(i64 %this_closure"
            )),
        "typed closure should expose a public wrapper and keep an internal generic body:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call i64 @js_closure_alloc_empty(ptr @{public}")),
        "closure allocation must keep storing the public wrapper pointer:\n{ir}"
    );
    assert!(
        ir.contains("call i32 @js_typed_feedback_closure_direct_call_guard"),
        "{ir}"
    );
    assert!(
        guards_number_arg(&wrapper_ir) && !tests_int32_tag(&wrapper_ir),
        "public closure wrapper should guard and unbox numeric JSValue args:\n{wrapper_ir}"
    );
    assert!(
        ir.contains(&format!("call double @{typed}(i64 ")),
        "typed direct closure call should target the clone:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call double @{generic_body}(i64 ")),
        "numeric-guard failure should target the internal generic closure body:\n{ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(i64 ")),
        "typed guard failure must not recursively call the public closure wrapper:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_closure_call2"),
        "closure identity/arity guard failure should keep runtime dispatch fallback:\n{ir}"
    );
}

#[test]
fn artifact_records_typed_f64_closure_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_f64_closure_clone_module("eligible"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ClosureCall"
                && record["consumer"] == "typed_f64_closure_direct_call"
                && record["native_rep_name"] == "f64"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_closure_typed_f64_closure_abi_ts__300$typed_f64",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note == "generic_closure=perry_closure_typed_f64_closure_abi_ts__300$generic"
                    }) && notes.iter().any(|note| note == "closure_func_id=300")
                })
        }),
        "expected typed-f64 closure clone selection artifact:\n{artifact:#}"
    );
}

/// The running closure's capture word `index`, read at entry by one inline
/// load from the closure handle (`add i64 %this_closure, <header + 8*index>`,
/// `inttoptr`, `load i64`): the body's own layout puts the index in range, so
/// no checked `js_closure_get_capture_bits` call. The closure header is 24
/// bytes on every 64-bit target.
fn loads_entry_capture_word(ir: &str, index: u64) -> bool {
    let add = format!("= add i64 %this_closure, {}", 24 + 8 * index);
    let mut lines = ir.lines();
    while let Some(line) = lines.next() {
        if line.contains(&add) {
            let reg = line
                .trim()
                .split(' ')
                .next()
                .unwrap_or_default()
                .to_string();
            let cast = lines.next().unwrap_or_default();
            let load = lines.next().unwrap_or_default();
            return cast.contains(&format!("inttoptr i64 {reg} to ptr"))
                && load.contains("load i64, ptr");
        }
    }
    false
}

#[test]
fn typed_f64_closure_clone_accepts_immutable_numeric_capture() {
    let ir = String::from_utf8(
        compile_module(&typed_f64_closure_clone_module("capture"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_closure_typed_f64_closure_abi_ts__300";
    let generic_body = "perry_closure_typed_f64_closure_abi_ts__300$generic";
    let typed = "perry_closure_typed_f64_closure_abi_ts__300$typed_f64";
    let caller_ir = defined_function_ir_section(&ir, "perry_fn_typed_f64_closure_abi_ts__probe");
    let typed_ir = defined_function_ir_section(&ir, typed);
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        loads_entry_capture_word(typed_ir, 0)
            && typed_ir.contains("bitcast i64")
            && !tests_int32_tag(&typed_ir),
        "typed-f64 captured closure should load immutable numeric capture as JSValue bits inline from the closure handle:\n{typed_ir}"
    );
    assert!(
        loads_entry_capture_word(wrapper_ir, 0)
            && guards_number_arg(&wrapper_ir),
        "public typed-f64 wrapper must validate capture bits before entering the raw clone:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("closure_direct.typed_f64")
            && caller_ir.contains("call i64 @js_closure_get_capture_bits")
            && guards_number_arg_banded(&caller_ir)
            && caller_ir.contains(&format!("call double @{generic_body}(i64 ")),
        "direct typed-f64 calls must guard captures and retain their generic branch:\n{caller_ir}"
    );
    assert!(
        ir.contains(&format!("call double @{typed}(i64 ")),
        "typed direct call should pass the closure handle to the captured clone:\n{ir}"
    );
}

#[test]
fn typed_f64_closure_clone_rejects_any_parameter_and_mutable_capture() {
    for case in ["any", "mutable_capture"] {
        let ir = String::from_utf8(
            compile_module(&typed_f64_closure_clone_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_f64"),
            "{case} closure must stay on the generic closure ABI:\n{ir}"
        );
    }
}

#[test]
fn typed_i32_closure_clone_emits_internal_clone_and_guarded_direct_call() {
    let ir = String::from_utf8(
        compile_module(&typed_i32_closure_clone_module("eligible"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_closure_typed_i32_closure_eligible_ts__303";
    let generic_body = "perry_closure_typed_i32_closure_eligible_ts__303$generic";
    let typed = "perry_closure_typed_i32_closure_eligible_ts__303$typed_i32";
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        ir.contains(&format!(
            "define internal i32 @{typed}(i64 %this_closure, i32 %arg31, i32 %arg32)"
        )),
        "typed-i32 closure clone should carry the closure handle plus i32 params and i32 return:\n{ir}"
    );
    assert!(
        ir.contains(&format!("define double @{public}(i64 %this_closure"))
            && ir.contains(&format!(
                "define internal double @{generic_body}(i64 %this_closure"
            )),
        "typed-i32 closure should expose a public wrapper and keep an internal generic body:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call i64 @js_closure_alloc_empty(ptr @{public}")),
        "closure allocation must keep storing the public wrapper pointer:\n{ir}"
    );
    assert!(
        guards_i32_arg(&wrapper_ir)
            && unboxes_i32_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i32 @{typed}(i64 %this_closure")),
        "public closure wrapper should guard/unbox Int32 JSValue args and call the typed clone:\n{wrapper_ir}"
    );
    assert!(
        ir.contains("call i32 @js_typed_feedback_closure_direct_call_guard"),
        "{ir}"
    );
    assert!(
        ir.contains("closure_direct.typed_i32")
            && guards_i32_arg(&ir)
            && unboxes_i32_arg(&ir)
            && ir.contains(&format!("call i32 @{typed}(i64 ")),
        "direct local closure call should guard/unbox Int32 args and call the raw clone:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call double @{generic_body}(i64 ")),
        "Int32-guard failure should target the internal generic closure body:\n{ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(i64 ")),
        "typed guard failure must not recursively call the public closure wrapper:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_closure_call2"),
        "closure identity/arity guard failure should keep runtime dispatch fallback:\n{ir}"
    );
}

#[test]
fn artifact_records_typed_i32_closure_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_i32_closure_clone_module("eligible"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ClosureCall"
                && record["consumer"] == "typed_i32_closure_direct_call"
                && record["native_rep_name"] == "js_value"
                && record["llvm_ty"] == "double"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_closure_typed_i32_closure_eligible_ts__303$typed_i32",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note == "generic_closure=perry_closure_typed_i32_closure_eligible_ts__303$generic"
                    }) && notes.iter().any(|note| note == "closure_func_id=303")
                        && notes
                            .iter()
                            .any(|note| note == "typed_signature=i32(i64 closure, i32, ...)->i32")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected typed-i32 closure clone selection artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_i32_closure_clone_accepts_immutable_i32_capture() {
    let ir = String::from_utf8(
        compile_module(&typed_i32_closure_clone_module("capture"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_closure_typed_i32_closure_capture_ts__303";
    let generic_body = "perry_closure_typed_i32_closure_capture_ts__303$generic";
    let typed = "perry_closure_typed_i32_closure_capture_ts__303$typed_i32";
    let caller_ir =
        defined_function_ir_section(&ir, "perry_fn_typed_i32_closure_capture_ts__probe");
    let typed_ir = defined_function_ir_section(&ir, typed);
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        loads_entry_capture_word(typed_ir, 0)
            && typed_ir.contains("bitcast i64")
            && unboxes_i32_arg(&typed_ir),
        "typed-i32 captured closure should load immutable Int32 capture through the closure handle:\n{typed_ir}"
    );
    assert!(
        loads_entry_capture_word(wrapper_ir, 0)
            && guards_i32_arg(&wrapper_ir),
        "public typed-i32 wrapper must validate capture bits before entering the raw clone:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("closure_direct.typed_i32")
            && caller_ir.contains("call i64 @js_closure_get_capture_bits")
            && guards_i32_arg(&caller_ir)
            && caller_ir.contains(&format!("call double @{generic_body}(i64 ")),
        "direct typed-i32 calls must guard captures and retain their generic branch:\n{caller_ir}"
    );
    assert!(
        ir.contains(&format!("call i32 @{typed}(i64 ")),
        "typed direct call should pass the closure handle to the captured clone:\n{ir}"
    );
}

#[test]
fn typed_i32_closure_clone_rejects_annotation_unsafe_and_mutable_capture() {
    for case in [
        "number_param",
        "number_return",
        "unsafe_add",
        "mutable_capture",
    ] {
        let ir = String::from_utf8(
            compile_module(&typed_i32_closure_clone_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_i32"),
            "{case} closure must stay on the generic closure ABI:\n{ir}"
        );
    }

    let artifact = compile_artifact_json_for_module(typed_i32_closure_clone_module("unsafe_add"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "typed_i32_closure_clone_decision"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note == "typed_clone_rejected=return_expr_not_typed_i32_safe"
                            || note == "typed_clone_rejected=body_not_straight_line_typed"
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_clone_kind=typed_i32_closure")
                })
        }),
        "expected typed-i32 closure rejection artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_i32_closure_clone_rejects_dynamic_callee_call_site() {
    let ir = String::from_utf8(
        compile_module(&typed_i32_closure_clone_module("dynamic"), empty_opts()).unwrap(),
    )
    .unwrap();
    let caller = "perry_fn_typed_i32_closure_dynamic_ts__probe";
    let public = "perry_closure_typed_i32_closure_dynamic_ts__303";
    let generic_body = "perry_closure_typed_i32_closure_dynamic_ts__303$generic";
    let typed = "perry_closure_typed_i32_closure_dynamic_ts__303$typed_i32";
    let caller_ir = body_ir_section(&ir, caller);
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        ir.contains(&format!("define internal i32 @{typed}(i64 %this_closure")),
        "eligible closure should still have an internal typed-i32 clone:\n{ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call i32 @{typed}(")) && !guards_i32_arg(&caller_ir),
        "dynamic closure callee must not direct-call the typed-i32 clone:\n{caller_ir}"
    );
    assert!(
        guards_i32_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i32 @{typed}("))
            && wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "dynamic runtime dispatch should enter the public closure wrapper, which owns typed-i32 guards:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("call double @js_closure_call2"),
        "dynamic closure callee should dispatch through the generic closure fallback:\n{ir}"
    );
}

#[test]
fn typed_i1_closure_clone_emits_internal_clone_and_guarded_direct_call() {
    let ir = String::from_utf8(
        compile_module(&typed_i1_closure_clone_module("eligible"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_closure_typed_i1_closure_eligible_ts__301";
    let generic_body = "perry_closure_typed_i1_closure_eligible_ts__301$generic";
    let typed = "perry_closure_typed_i1_closure_eligible_ts__301$typed_i1";
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        ir.contains(&format!(
            "define internal i1 @{typed}(i64 %this_closure, i1 %arg31, i1 %arg32)"
        )),
        "typed closure clone should carry the closure handle plus i1 formal params and i1 return:\n{ir}"
    );
    assert!(
        ir.contains(&format!("define double @{public}(i64 %this_closure"))
            && ir.contains(&format!(
                "define internal double @{generic_body}(i64 %this_closure"
            )),
        "typed closure should expose a public wrapper and keep an internal generic body:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call i64 @js_closure_alloc_empty(ptr @{public}")),
        "closure allocation must keep storing the public wrapper pointer:\n{ir}"
    );
    assert!(
        ir.contains("call i32 @js_typed_feedback_closure_direct_call_guard"),
        "{ir}"
    );
    assert!(
        guards_bool_arg(&wrapper_ir) && unboxes_bool_arg(&wrapper_ir),
        "public closure wrapper should guard and unbox boolean JSValue args:\n{wrapper_ir}"
    );
    assert!(
        ir.contains(&format!("call i1 @{typed}(i64 ")),
        "typed direct closure call should target the clone:\n{ir}"
    );
    assert!(
        ir.contains("zext i1"),
        "typed-i1 closure result should be converted for JSValue boxing:\n{ir}"
    );
    assert!(
        ir.contains("9222246136947933188") && ir.contains("9222246136947933187"),
        "typed-i1 closure result should box back to TAG_TRUE/TAG_FALSE:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call double @{generic_body}(i64 ")),
        "boolean-guard failure should target the internal generic closure body:\n{ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(i64 ")),
        "typed guard failure must not recursively call the public closure wrapper:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_closure_call2"),
        "closure identity/arity guard failure should keep runtime dispatch fallback:\n{ir}"
    );
}

#[test]
fn artifact_records_typed_i1_closure_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_i1_closure_clone_module("eligible"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ClosureCall"
                && record["consumer"] == "typed_i1_closure_direct_call"
                && record["native_rep_name"] == "js_value"
                && record["llvm_ty"] == "double"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_closure_typed_i1_closure_eligible_ts__301$typed_i1",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note == "generic_closure=perry_closure_typed_i1_closure_eligible_ts__301$generic"
                    }) && notes.iter().any(|note| note == "closure_func_id=301")
                        && notes
                            .iter()
                            .any(|note| note == "typed_signature=i1(i64 closure, i1, ...)->i1")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected typed-i1 closure clone selection artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_i1_numeric_predicate_closure_uses_f64_params_and_guarded_direct_call() {
    let ir = String::from_utf8(
        compile_module(
            &typed_i1_closure_clone_module("numeric_predicate"),
            empty_opts(),
        )
        .unwrap(),
    )
    .unwrap();
    let public = "perry_closure_typed_i1_closure_numeric_predicate_ts__301";
    let generic_body = "perry_closure_typed_i1_closure_numeric_predicate_ts__301$generic";
    let typed = "perry_closure_typed_i1_closure_numeric_predicate_ts__301$typed_i1";
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        ir.contains(&format!(
            "define internal i1 @{typed}(i64 %this_closure, double %arg31, double %arg32)"
        )),
        "numeric-predicate typed closure clone should use f64 params and i1 return:\n{ir}"
    );
    assert!(
        guards_number_arg(&wrapper_ir) && !tests_int32_tag(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i1 @{typed}(i64 %this_closure")),
        "public closure wrapper should guard/unbox numeric JSValue args and call the typed clone:\n{wrapper_ir}"
    );
    assert!(
        ir.contains("call i32 @js_typed_feedback_closure_direct_call_guard"),
        "{ir}"
    );
    assert!(
        ir.contains(&format!("call i1 @{typed}(i64 "))
            && guards_number_arg_banded(&ir)
            && !tests_int32_tag(&ir),
        "direct local closure call should guard/unbox numeric args and call the typed clone:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call double @{generic_body}(i64 ")),
        "numeric-guard failure should target the internal generic closure body:\n{ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(i64 ")),
        "typed guard failure must not recursively call the public closure wrapper:\n{ir}"
    );

    let artifact =
        compile_artifact_json_for_module(typed_i1_closure_clone_module("numeric_predicate"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ClosureCall"
                && record["consumer"] == "typed_i1_closure_direct_call"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_closure_typed_i1_closure_numeric_predicate_ts__301$typed_i1",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note == "generic_closure=perry_closure_typed_i1_closure_numeric_predicate_ts__301$generic"
                    }) && notes
                        .iter()
                        .any(|note| note == "typed_signature=i1(i64 closure, f64, ...)->i1")
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected numeric-predicate typed-i1 closure direct-call artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_i1_closure_clone_accepts_immutable_boolean_capture() {
    let ir = String::from_utf8(
        compile_module(&typed_i1_closure_clone_module("capture"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_closure_typed_i1_closure_capture_ts__301";
    let generic_body = "perry_closure_typed_i1_closure_capture_ts__301$generic";
    let typed = "perry_closure_typed_i1_closure_capture_ts__301$typed_i1";
    let caller_ir = defined_function_ir_section(&ir, "perry_fn_typed_i1_closure_capture_ts__probe");
    let typed_ir = defined_function_ir_section(&ir, typed);
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        loads_entry_capture_word(typed_ir, 0)
            && typed_ir.contains("bitcast i64")
            && unboxes_bool_arg(&typed_ir),
        "typed-i1 captured closure should load immutable boolean capture as JSValue bits through the closure handle:\n{typed_ir}"
    );
    assert!(
        loads_entry_capture_word(wrapper_ir, 0)
            && guards_bool_arg(&wrapper_ir),
        "public typed-i1 wrapper must validate capture bits before entering the raw clone:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("closure_direct.typed_i1")
            && caller_ir.contains("call i64 @js_closure_get_capture_bits")
            && guards_bool_arg(&caller_ir)
            && caller_ir.contains(&format!("call double @{generic_body}(i64 ")),
        "direct typed-i1 calls must guard captures and retain their generic branch:\n{caller_ir}"
    );
    assert!(
        ir.contains(&format!("call i1 @{typed}(i64 ")),
        "typed direct call should pass the closure handle to the captured clone:\n{ir}"
    );
}

#[test]
fn typed_i1_closure_clone_rejects_any_mixed_and_mutable_capture() {
    for case in ["any", "mixed", "mutable_capture"] {
        let ir = String::from_utf8(
            compile_module(&typed_i1_closure_clone_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_i1"),
            "{case} closure must stay on the generic closure ABI:\n{ir}"
        );
    }
}

#[test]
fn typed_i1_closure_clone_rejects_dynamic_callee_call_site() {
    let ir = String::from_utf8(
        compile_module(&typed_i1_closure_clone_module("dynamic"), empty_opts()).unwrap(),
    )
    .unwrap();
    let caller = "perry_fn_typed_i1_closure_dynamic_ts__probe";
    let public = "perry_closure_typed_i1_closure_dynamic_ts__301";
    let generic_body = "perry_closure_typed_i1_closure_dynamic_ts__301$generic";
    let typed = "perry_closure_typed_i1_closure_dynamic_ts__301$typed_i1";
    let caller_ir = body_ir_section(&ir, caller);
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        ir.contains(&format!("define internal i1 @{typed}(i64 %this_closure")),
        "eligible closure should still have an internal typed-i1 clone:\n{ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call i1 @{typed}(")) && !guards_bool_arg(&caller_ir),
        "dynamic closure callee must not direct-call the typed-i1 clone:\n{caller_ir}"
    );
    assert!(
        guards_bool_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i1 @{typed}("))
            && wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "dynamic runtime dispatch should enter the public closure wrapper, which owns typed guards:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("call double @js_closure_call2"),
        "dynamic closure callee should dispatch through the generic closure fallback:\n{ir}"
    );
}

#[test]
fn typed_string_closure_clone_emits_internal_clone_and_guarded_direct_call() {
    let ir = String::from_utf8(
        compile_module(&typed_string_closure_clone_module("eligible"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_closure_typed_string_closure_eligible_ts__302";
    let generic_body = "perry_closure_typed_string_closure_eligible_ts__302$generic";
    let typed = "perry_closure_typed_string_closure_eligible_ts__302$typed_string";
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        ir.contains(&format!(
            "define internal i64 @{typed}(i64 %this_closure, i64 %arg31)"
        )),
        "typed string closure clone should carry the closure handle plus raw string handles:\n{ir}"
    );
    assert!(
        ir.contains(&format!("define double @{public}(i64 %this_closure"))
            && ir.contains(&format!(
                "define internal double @{generic_body}(i64 %this_closure"
            )),
        "typed string closure should expose a public wrapper and keep an internal generic body:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call i64 @js_closure_alloc_empty(ptr @{public}")),
        "closure allocation must keep storing the public wrapper pointer:\n{ir}"
    );
    assert!(
        guards_string_arg(&wrapper_ir)
            && wrapper_ir.contains("call i64 @js_typed_string_arg_to_raw")
            && wrapper_ir.contains(&format!("call i64 @{typed}(i64 %this_closure"))
            && wrapper_ir.contains("call double @js_nanbox_string"),
        "public closure wrapper should guard/unbox string JSValue args, call the raw clone, and box at the boundary:\n{wrapper_ir}"
    );
    assert!(
        ir.contains("call i32 @js_typed_feedback_closure_direct_call_guard"),
        "{ir}"
    );
    assert!(
        ir.contains("closure_direct.typed_string")
            && guards_string_arg(&ir)
            && ir.contains("call i64 @js_typed_string_arg_to_raw")
            && ir.contains(&format!("call i64 @{typed}(i64 "))
            && ir.contains("call double @js_nanbox_string"),
        "direct local closure call should guard/unbox string args and call the raw clone:\n{ir}"
    );
    assert!(
        ir.contains(&format!("call double @{generic_body}(i64 ")),
        "string-guard failure should target the internal generic closure body:\n{ir}"
    );
    assert!(
        !wrapper_ir.contains(&format!("call double @{public}(i64 ")),
        "typed guard failure must not recursively call the public closure wrapper:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_closure_call1"),
        "closure identity/arity guard failure should keep runtime dispatch fallback:\n{ir}"
    );
}

#[test]
fn typed_string_closure_clone_accepts_immutable_string_capture() {
    let ir = String::from_utf8(
        compile_module(&typed_string_closure_clone_module("capture"), empty_opts()).unwrap(),
    )
    .unwrap();
    let public = "perry_closure_typed_string_closure_capture_ts__302";
    let generic_body = "perry_closure_typed_string_closure_capture_ts__302$generic";
    let typed = "perry_closure_typed_string_closure_capture_ts__302$typed_string";
    let typed_ir = defined_function_ir_section(&ir, typed);
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        loads_entry_capture_word(typed_ir, 0)
            && typed_ir.contains("bitcast i64")
            && typed_ir.contains("call i64 @js_typed_string_arg_to_raw"),
        "typed-string captured closure should load immutable string capture as guarded JSValue bits through the closure handle:\n{typed_ir}"
    );
    assert!(
        loads_entry_capture_word(wrapper_ir, 0)
            && guards_string_arg(&wrapper_ir),
        "public typed-string closure wrapper should guard immutable string captures before entering the raw clone:\n{wrapper_ir}"
    );
    assert!(
        ir.contains("closure_direct.typed_string")
            && ir.contains("call i64 @js_closure_get_capture_bits")
            && guards_string_arg(&ir)
            && ir.contains(&format!("call i64 @{typed}(i64 "))
            && ir.contains(&format!("call double @{generic_body}(i64 ")),
        "direct local call should guard string captures, call the raw clone on success, and keep a generic fallback:\n{ir}"
    );
}

#[test]
fn artifact_records_typed_string_closure_clone_selection() {
    let artifact = compile_artifact_json_for_module(typed_string_closure_clone_module("eligible"));
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ClosureCall"
                && record["consumer"] == "typed_string_closure_direct_call"
                && record["native_rep_name"] == "js_value"
                && record["llvm_ty"] == "double"
                && record["native_value_state"] == "region_local"
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| {
                        note.as_str().is_some_and(|text| {
                            text.contains(
                                "typed_clone=perry_closure_typed_string_closure_eligible_ts__302$typed_string",
                            )
                        })
                    }) && notes.iter().any(|note| {
                        note == "generic_closure=perry_closure_typed_string_closure_eligible_ts__302$generic"
                    }) && notes.iter().any(|note| note == "closure_func_id=302")
                        && notes.iter().any(|note| {
                            note == "typed_signature=string(i64 closure, string)->string"
                        })
                        && notes
                            .iter()
                            .any(|note| note == "boxed_result_at=direct_call_boundary")
                })
        }),
        "expected typed-string closure clone selection artifact:\n{artifact:#}"
    );
}

#[test]
fn typed_string_closure_clone_rejects_any_and_mutable_capture() {
    for case in ["any", "mutable_capture"] {
        let ir = String::from_utf8(
            compile_module(&typed_string_closure_clone_module(case), empty_opts()).unwrap(),
        )
        .unwrap();
        assert!(
            !ir.contains("$typed_string"),
            "{case} closure must stay on the generic closure ABI:\n{ir}"
        );
    }
}

#[test]
fn typed_string_closure_clone_rejects_dynamic_callee_call_site() {
    let ir = String::from_utf8(
        compile_module(&typed_string_closure_clone_module("dynamic"), empty_opts()).unwrap(),
    )
    .unwrap();
    let caller = "perry_fn_typed_string_closure_dynamic_ts__probe";
    let public = "perry_closure_typed_string_closure_dynamic_ts__302";
    let generic_body = "perry_closure_typed_string_closure_dynamic_ts__302$generic";
    let typed = "perry_closure_typed_string_closure_dynamic_ts__302$typed_string";
    let caller_ir = body_ir_section(&ir, caller);
    let wrapper_ir = function_ir_section(&ir, public);
    assert!(
        ir.contains(&format!("define internal i64 @{typed}(i64 %this_closure")),
        "eligible closure should still have an internal typed-string clone:\n{ir}"
    );
    assert!(
        !caller_ir.contains(&format!("call i64 @{typed}(")) && !guards_string_arg(&caller_ir),
        "dynamic closure callee must not direct-call the typed-string clone:\n{caller_ir}"
    );
    assert!(
        guards_string_arg(&wrapper_ir)
            && wrapper_ir.contains(&format!("call i64 @{typed}("))
            && wrapper_ir.contains("call double @js_nanbox_string")
            && wrapper_ir.contains(&format!("call double @{generic_body}(")),
        "dynamic runtime dispatch should enter the public closure wrapper, which owns typed string guards:\n{wrapper_ir}"
    );
    assert!(
        caller_ir.contains("call double @js_closure_call1"),
        "dynamic closure callee should dispatch through the generic closure fallback:\n{ir}"
    );
}

#[test]
fn scalar_replaced_simple_method_call_inlines_summary_without_dispatch() {
    let ir =
        String::from_utf8(compile_module(&scalar_method_summary_module(), empty_opts()).unwrap())
            .unwrap();
    assert!(
        !ir.contains("call double @js_native_call_method"),
        "scalar-replaced summarized method call should not dispatch dynamically:\n{ir}"
    );
    assert!(
        !ir.contains("call double @perry_method_scalar_method_summary_ts__Point_sum"),
        "scalar-replaced summarized method call should inline the method body:\n{ir}"
    );
}

#[test]
fn scalar_replaced_class_field_initializer_uses_its_field_slot() {
    let ir = String::from_utf8(
        compile_module(&scalar_field_initializer_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_scalar_field_initializer_ts__probe");
    assert!(
        !probe_ir.contains("call double @js_class_field_add"),
        "a scalar-replaced construction has no receiver for DefineField:\n{probe_ir}"
    );
    assert!(
        probe_ir.contains("store double 42.0"),
        "the initializer must populate the scalar field slot:\n{probe_ir}"
    );
}

#[test]
fn artifact_records_scalar_replaced_method_summary_inline() {
    let artifact = compile_artifact_json_for_module(scalar_method_summary_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_inline"
                && record["local_id"] == 20
                && record["native_value_state"] == "region_local"
                && record_has_scalar_method_summary_fact(record, "consumed_facts", "consumed")
                && record_has_scalar_method_summary_detail(
                    record,
                    "consumed_facts",
                    "consumed",
                    "exact_receiver_summary",
                )
                && record["notes"].as_array().is_some_and(|notes| {
                    notes.iter().any(|note| note == "class=Point")
                        && notes.iter().any(|note| note == "method=sum")
                        && notes.iter().any(|note| note == "receiver=scalar_replaced")
                })
        }),
        "expected scalar method summary inline artifact:\n{artifact:#}"
    );
}

#[test]
fn scalar_replaced_field_write_method_updates_slot_without_dispatch_or_allocation() {
    let ir = String::from_utf8(
        compile_module(&scalar_method_field_write_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    let probe_ir = function_ir_section(&ir, "perry_fn_scalar_method_field_write_ts__probe");
    assert!(
        !probe_ir.contains("call double @js_native_call_method")
            && !probe_ir
                .contains("call double @perry_method_scalar_method_field_write_ts__Counter__bump"),
        "scalar-replaced field-write method should inline without dispatch:\n{probe_ir}"
    );
    assert!(
        !births_heap_object(probe_ir),
        "scalar-replaced field-write receiver should not heap-allocate:\n{probe_ir}"
    );
    assert!(
        probe_ir.matches("fadd double").count() >= 2,
        "both field updates should remain scalar numeric arithmetic:\n{probe_ir}"
    );
}

#[test]
fn artifact_records_scalar_replaced_field_write_effect() {
    let artifact = compile_artifact_json_for_module(scalar_method_field_write_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records
            .iter()
            .filter(|record| {
                record["expr_kind"] == "ScalarMethodCall"
                    && record["consumer"] == "scalar_method_summary_inline"
                    && record["local_id"] == 20
                    && record_has_scalar_method_summary_fact(record, "consumed_facts", "consumed")
                    && record_has_note(record, "method=bump")
                    && record_has_note(record, "summary_effect=field_write")
                    && record_has_note(record, "summary_write_field=value")
                    && record["consumed_facts"].as_array().is_some_and(|facts| {
                        facts.iter().any(|fact| {
                            fact["kind"] == "effect"
                                && fact["state"] == "consumed"
                                && fact["detail"] == "scalar_method_field_write:Counter.value"
                        })
                    })
            })
            .count()
            == 2,
        "both inlined calls should record the consumed field-write effect:\n{artifact:#}"
    );
    assert!(
        records
            .iter()
            .filter(|record| {
                record["expr_kind"] == "ScalarThisFieldSet"
                    && record["consumer"] == "scalar_object_field_store.raw_f64"
                    && record["local_id"] == 20
                    && record_has_note(record, "field=value")
                    && record_has_note(record, "raw_f64_field=1")
            })
            .count()
            >= 2,
        "the inlined field writes should retain raw-f64 scalar-slot evidence:\n{artifact:#}"
    );
}

#[test]
fn scalar_method_field_write_rejects_parameterized_fallback_shape() {
    let module = scalar_method_parameterized_field_write_module();
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    let probe_ir = function_ir_section(
        &ir,
        "perry_fn_scalar_method_parameterized_field_write_ts__probe",
    );
    assert!(
        births_heap_object(probe_ir),
        "parameterized mutation must keep a heap receiver because a guarded fallback could stale scalar slots:\n{probe_ir}"
    );
    let artifact = compile_artifact_json_for_module(module);
    assert!(
        !artifact_has_scalar_method_inline(&artifact, "bump"),
        "parameterized mutation must not claim scalar method effect-summary consumption:\n{artifact:#}"
    );
}

#[test]
fn scalar_method_summary_rejects_own_property_shadow() {
    let artifact = compile_artifact_json_for_module(scalar_method_shadowed_by_field_module());
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_inline"
        }),
        "own data property shadowing the method must block scalar method inlining:\n{artifact:#}"
    );
}

#[test]
fn scalar_replaced_numeric_method_with_local_temps_inlines_without_dispatch_or_allocation() {
    let module = scalar_method_numeric_local_temp_module("inline", false);
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    assert!(
        !ir.contains("call double @js_native_call_method"),
        "scalar-replaced numeric method with local temps should not dispatch dynamically:\n{ir}"
    );
    assert!(
        !births_heap_object(&ir),
        "scalar-replaced numeric method with local temps should not materialize the receiver:\n{ir}"
    );
    assert!(
        ir.contains("fadd double") && ir.contains("fmul double"),
        "numeric local temp summary should rebuild native arithmetic in the inlined body:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_inline"
                && record_has_scalar_method_summary_fact(record, "consumed_facts", "consumed")
                && record_has_scalar_method_summary_detail(
                    record,
                    "consumed_facts",
                    "consumed",
                    "exact_receiver_summary",
                )
                && record_has_note(record, "method=weighted")
                && record_has_note(record, "summary_return=number")
        }),
        "expected scalar numeric local-temp summary inline artifact:\n{artifact:#}"
    );
}

#[test]
fn scalar_method_local_temp_rejects_mutable_binding() {
    let module = scalar_method_numeric_local_temp_module("mutable", true);
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    // The scalar-method summary must reject the mutable temp (no inline —
    // asserted on the artifact below). Representation-selection Phase 3b may
    // still lower the call as a DIRECT dispatch to the resolved method on the
    // shape-proven heap receiver; either dispatch form is a real method call.
    assert!(
        ir.contains("call double @js_native_call_method")
            || ir.contains("call double @perry_method_"),
        "mutable local temp must dispatch to the real method (dynamic tower or direct):\n{ir}"
    );
    assert!(
        births_heap_object(&ir),
        "mutable local temp must materialize the scalar receiver for fallback:\n{ir}"
    );
    let artifact = compile_artifact_json_for_module(module);
    assert!(
        !artifact_has_scalar_method_inline(&artifact, "weighted"),
        "mutable local temp must not record a scalar method summary inline:\n{artifact:#}"
    );
}

#[test]
fn scalar_replaced_boolean_method_predicate_inlines_without_dispatch_or_allocation() {
    let ir = String::from_utf8(
        compile_module(&scalar_method_boolean_predicate_module(), empty_opts()).unwrap(),
    )
    .unwrap();
    assert!(
        !ir.contains("call double @js_native_call_method"),
        "scalar-replaced boolean predicate should not dispatch dynamically:\n{ir}"
    );
    assert!(
        !ir.contains("call double @perry_method_scalar_method_boolean_predicate_ts__Point_isAbove"),
        "scalar-replaced boolean predicate should inline the method body:\n{ir}"
    );
    assert!(
        !births_heap_object(&ir),
        "scalar-replaced boolean predicate receiver should not heap-allocate:\n{ir}"
    );
    assert!(
        !births_heap_object(&ir),
        "scalar-replaced boolean predicate receiver should not use inline heap allocation:\n{ir}"
    );
}

#[test]
fn artifact_records_scalar_replaced_boolean_method_predicate_inline() {
    let artifact = compile_artifact_json_for_module(scalar_method_boolean_predicate_module());
    assert!(
        artifact_has_scalar_method_inline(&artifact, "isAbove"),
        "expected scalar boolean method predicate summary inline artifact:\n{artifact:#}"
    );
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_inline"
                && record_has_scalar_method_summary_fact(record, "consumed_facts", "consumed")
                && record_has_scalar_method_summary_detail(
                    record,
                    "consumed_facts",
                    "consumed",
                    "exact_receiver_summary",
                )
                && record_has_note(record, "method=isAbove")
        }),
        "expected scalar boolean method predicate inline record to consume the scalar method summary fact:\n{artifact:#}"
    );
}

#[test]
fn scalar_method_boolean_predicate_rejects_mutation_call_accessor_and_dynamic_property() {
    for case in [
        "mutation",
        "unknown_call",
        "accessor",
        "dynamic_property",
        "computed_member_collision",
        "inherited_field_shadow",
    ] {
        let module = scalar_method_boolean_negative_module(case);
        let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
        if case == "mutation" {
            // Representation-selection Phase 3b: a method that WRITES a
            // declared `this` field is (correctly) rejected by the
            // scalar-method summary — this test's original point — but is
            // legal for a shape-proven Ptr<Shape> receiver, so the call now
            // lowers to a DIRECT dispatch to the resolved method on the
            // still-heap-allocated receiver (no dynamic tower, no shape
            // guard). The receiver must stay heap-allocated either way.
            assert!(
                ir.contains(
                    "call double @perry_method_scalar_method_boolean_reject_mutation_ts__Point__isAbove"
                ),
                "mutation must dispatch directly to the resolved method on the heap receiver:\n{ir}"
            );
        } else if case == "inherited_field_shadow" {
            // A declared field on the base class is an own property on the
            // constructed child. The safe fallback therefore probes the own
            // slot and invokes its value, rather than entering the prototype
            // method dispatcher that would skip the shadow.
            assert!(
                ir.contains("call double @perry_probe_own_method(")
                    && ir.contains("call double @js_native_call_value"),
                "inherited field shadow must probe and dispatch the own method value:\n{ir}"
            );
        } else {
            assert!(
                ir.contains("call double @js_native_call_method"),
                "{case} must keep dynamic method dispatch fallback:\n{ir}"
            );
        }
        assert!(
            births_heap_object(&ir),
            "{case} must keep heap allocation fallback for the receiver:\n{ir}"
        );

        let artifact = compile_artifact_json_for_module(module);
        assert!(
            !artifact_has_scalar_method_inline(&artifact, "isAbove"),
            "{case} must not record a scalar method summary inline:\n{artifact:#}"
        );
    }
}

#[test]
fn scalar_method_boolean_predicate_rejects_unproven_numeric_arguments() {
    let module = scalar_method_boolean_negative_module("any_arg");
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    assert!(
        ir.contains("call double @js_native_call_method_by_id"),
        "any arg must keep generic method dispatch:\n{ir}"
    );
    assert!(
        ir.contains("call i64 @js_object_alloc_class_inline_keys"),
        "any arg fallback must materialize the scalar receiver with stable class keys before dispatch:\n{ir}"
    );
    assert!(
        !ir.contains("js_gc_init_typed_shape_layout"),
        "charter step 5: the class ShapeId carries the lanes; no per-object layout install:\n{ir}"
    );
    let fallback_block = {
        let start = ir
            .find("call i64 @js_object_alloc_class_inline_keys")
            .unwrap_or_else(|| panic!("missing scalar receiver materialization call:\n{ir}"));
        let end = ir[start..]
            .find("call double @js_native_call_method_by_id")
            .map(|offset| start + offset)
            .unwrap_or_else(|| {
                panic!("missing scalar method by-id dispatch after fallback:\n{ir}")
            });
        &ir[start..end]
    };
    assert!(
        !fallback_block.contains("call void @js_object_set_field_by_name"),
        "stable scalar receiver materialization should restore known fields with direct slots, not named dynamic stores:\n{fallback_block}"
    );
    assert!(
        !ir.contains("scalar_method_arg_guard.fast"),
        "any arg must not use the guarded scalar inline path:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    assert!(
        !artifact_has_scalar_method_inline(&artifact, "isAbove"),
        "any arg must not record a scalar method summary inline:\n{artifact:#}"
    );
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().filter(|record| {
            record["expr_kind"] == "ScalarReceiverMaterializeField"
                && record["consumer"] == "scalar_receiver_materialize.direct_field_store"
                && record["local_id"] == 20
                && record["access_mode"] == "checked_native"
                && record["materialization_reason"] == "runtime_api"
                && record_has_note(record, "receiver_materialization=direct_slot")
                && record_has_note(record, "field_layout=fixed_slot_array")
                && record_has_note(record, "raw_f64_field=1")
                && record_has_note(record, "pointer_bitmap=non_pointer")
        }).count() == 2,
        "fallback materialization should restore both scalar numeric fields through direct fixed slots:\n{artifact:#}"
    );
    assert!(
        records.iter().filter(|record| {
            record["expr_kind"] == "WriteBarrierElided"
                && record["consumer"] == "write_barrier.elided_scalar_receiver_materialize_raw_f64"
                && record["local_id"] == 20
                && record_has_note(record, "reason=scalar_receiver_raw_f64_field_pointer_free")
                && record_has_note(record, "pointer_bitmap=non_pointer")
        }).count() == 2,
        "fallback materialization should record raw-f64 pointer-free barrier elision for both fields:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_materialized_fallback"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == "runtime_api"
                && record_has_scalar_method_summary_fact(record, "rejected_facts", "generic_arg")
                && record_has_scalar_method_summary_detail(
                    record,
                    "rejected_facts",
                    "generic_arg",
                    "generic_argument",
                )
                && record_has_note(record, "scalar_method_fallback=generic_arg")
                && record_has_note(record, "method=isAbove")
        }),
        "any arg fallback should record rejected scalar method summary evidence:\n{artifact:#}"
    );
}

#[test]
fn scalar_method_boolean_predicate_rejects_unproven_numeric_argument_expressions() {
    let module = scalar_method_boolean_negative_module("any_arg_expr");
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    assert!(
        ir.contains("call double @js_native_call_method_by_id"),
        "any arg expression must keep generic method dispatch:\n{ir}"
    );
    assert!(
        births_heap_object(&ir),
        "any arg expression fallback must materialize the scalar receiver before dispatch:\n{ir}"
    );
    assert!(
        !ir.contains("scalar_method_arg_guard.fast"),
        "any arg expression must not use the guarded scalar inline path:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    assert!(
        !artifact_has_scalar_method_inline(&artifact, "isAbove"),
        "any arg expression must not record a scalar method summary inline:\n{artifact:#}"
    );
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_materialized_fallback"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == "runtime_api"
                && record_has_scalar_method_summary_fact(record, "rejected_facts", "generic_arg")
                && record_has_scalar_method_summary_detail(
                    record,
                    "rejected_facts",
                    "generic_arg",
                    "generic_argument",
                )
                && record_has_note(record, "scalar_method_fallback=generic_arg")
                && record_has_note(record, "method=isAbove")
        }),
        "any arg expression fallback should record rejected scalar method summary evidence:\n{artifact:#}"
    );
}

#[test]
fn scalar_method_boolean_predicate_guards_public_numeric_arguments() {
    for (case, arg_ty) in [("number", Type::Number), ("int32", Type::Int32)] {
        let module = scalar_method_boolean_public_numeric_arg_module(case, arg_ty);
        let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
        assert!(
            ir.contains("scalar_method_arg_guard.fast")
                && ir.contains("scalar_method_arg_guard.fallback")
                && guards_number_arg(&ir)
                && !tests_int32_tag(&ir),
            "{case} public numeric arg should guard before scalar inline:\n{ir}"
        );
        assert!(
            ir.contains("call double @js_native_call_method_by_id"),
            "{case} public numeric arg should keep a generic fallback:\n{ir}"
        );
        let materialize = ir
            .find("call i64 @js_object_alloc")
            .unwrap_or_else(|| panic!("{case} fallback should materialize receiver:\n{ir}"));
        let dispatch = ir
            .find("call double @js_native_call_method_by_id")
            .unwrap_or_else(|| panic!("{case} fallback should dispatch generically:\n{ir}"));
        assert!(
            materialize < dispatch,
            "{case} fallback must materialize before generic dispatch:\n{ir}"
        );

        let artifact = compile_artifact_json_for_module(module);
        assert!(
            artifact_has_scalar_method_inline(&artifact, "isAbove"),
            "{case} public numeric arg should still record scalar inline fast path:\n{artifact:#}"
        );
        let records = artifact["records"].as_array().unwrap();
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == "ScalarMethodCall"
                    && record["consumer"] == "scalar_method_summary_inline"
                    && record_has_scalar_method_summary_fact(record, "consumed_facts", "consumed")
                    && record_has_scalar_method_summary_detail(
                        record,
                        "consumed_facts",
                        "consumed",
                        "guarded_numeric_args_fast_path",
                    )
                    && record_has_note(record, "arg_guard=js_typed_f64_arg_guard")
                    && record_has_note(record, "method=isAbove")
            }),
            "{case} public numeric arg should record guarded scalar inline summary evidence:\n{artifact:#}"
        );
        assert!(
            records.iter().any(|record| {
                record["expr_kind"] == "ScalarMethodCall"
                    && record["consumer"] == "scalar_method_summary_materialized_fallback"
                    && record["access_mode"] == "dynamic_fallback"
                    && record["materialization_reason"] == "runtime_api"
                    && record_has_scalar_method_summary_fact(
                        record,
                        "rejected_facts",
                        "arg_guard_failed",
                    )
                    && record_has_scalar_method_summary_detail(
                        record,
                        "rejected_facts",
                        "arg_guard_failed",
                        "guarded_numeric_args_fallback",
                    )
                    && record_has_note(record, "scalar_method_fallback=arg_guard_failed")
                    && record_has_note(record, "arg_guard=js_typed_f64_arg_guard")
                    && record_has_note(record, "method=isAbove")
            }),
            "{case} public numeric arg should record guarded scalar fallback summary evidence:\n{artifact:#}"
        );
    }
}

#[test]
fn scalar_method_boolean_predicate_guards_public_numeric_argument_expressions() {
    let module = scalar_method_boolean_public_numeric_expr_arg_module();
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    // (#8094) `probe(limit: number, delta: int32)` is guard-eligible, so the
    // module now holds more than one lowering of this body. Block ORDER is a
    // property of ONE function, so scope the search to the unproven body —
    // the context these expectations were written for.
    let ir = body_ir_section(
        &ir,
        "perry_fn_scalar_method_boolean_guarded_expr_arg_ts__probe",
    );
    assert!(
        ir.contains("scalar_method_arg_guard.fast")
            && ir.contains("scalar_method_arg_guard.fallback")
            && ir.matches(", 9221401712017801215").count() >= 2
            && !tests_int32_tag(&ir)
            && ir.contains("fmul double")
            && ir.contains("fadd double"),
        "public numeric arg expression should guard locals and rebuild arithmetic as raw f64 before scalar inline:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_native_call_method_by_id"),
        "public numeric arg expression should keep a generic fallback:\n{ir}"
    );
    let fast = ir
        .find("scalar_method_arg_guard.fast")
        .unwrap_or_else(|| panic!("missing guarded fast block:\n{ir}"));
    let fallback = ir
        .find("scalar_method_arg_guard.fallback")
        .unwrap_or_else(|| panic!("missing guarded fallback block:\n{ir}"));
    let materialize = ir
        .find("call i64 @js_object_alloc")
        .unwrap_or_else(|| panic!("fallback should materialize receiver:\n{ir}"));
    let dispatch = ir
        .find("call double @js_native_call_method_by_id")
        .unwrap_or_else(|| panic!("fallback should dispatch generically:\n{ir}"));
    assert!(
        fast < fallback && fallback < materialize && materialize < dispatch,
        "guarded expression fast path must precede materialized generic fallback:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    assert!(
        artifact_has_scalar_method_inline(&artifact, "isAbove"),
        "public numeric arg expression should record scalar inline fast path:\n{artifact:#}"
    );
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_inline"
                && record_has_scalar_method_summary_fact(record, "consumed_facts", "consumed")
                && record_has_scalar_method_summary_detail(
                    record,
                    "consumed_facts",
                    "consumed",
                    "guarded_numeric_args_fast_path",
                )
                && record_has_note(record, "method=isAbove")
                && record_has_note(record, "receiver=scalar_replaced")
                && record_has_note(record, "arg_guard=public_numeric_expr")
                && record_has_note(record, "guarded_arg_count=1")
        }),
        "public numeric arg expression should record guarded scalar inline summary evidence:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_materialized_fallback"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == "runtime_api"
                && record_has_scalar_method_summary_fact(record, "rejected_facts", "arg_guard_failed")
                && record_has_scalar_method_summary_detail(
                    record,
                    "rejected_facts",
                    "arg_guard_failed",
                    "guarded_numeric_args_fallback",
                )
                && record_has_note(record, "scalar_method_fallback=arg_guard_failed")
                && record_has_note(record, "arg_guard=public_numeric_expr")
                && record_has_note(record, "method=isAbove")
        }),
        "public numeric arg expression should record guarded scalar fallback summary evidence:\n{artifact:#}"
    );
}

#[test]
fn scalar_replaced_int32_bitwise_method_inlines_without_dispatch_or_allocation() {
    let module = scalar_method_int32_bitwise_module("inline", Type::Int32, Type::Int32);
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    assert!(
        !ir.contains("call double @js_native_call_method"),
        "scalar-replaced Int32 bitwise method should not dispatch dynamically:\n{ir}"
    );
    assert!(
        !ir.contains("call double @perry_method_scalar_method_int32_bitwise_inline_ts__Flags_mix"),
        "scalar-replaced Int32 bitwise method should inline the method body:\n{ir}"
    );
    assert!(
        !births_heap_object(&ir),
        "scalar-replaced Int32 bitwise receiver should not heap-allocate:\n{ir}"
    );
    assert!(
        ir.contains("xor i32") && ir.contains("or i32") && ir.contains("and i32"),
        "Int32 bitwise summary should lower to native i32 operators in the inlined body:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_inline"
                && record["local_id"] == 20
                && record_has_scalar_method_summary_fact(record, "consumed_facts", "consumed")
                && record_has_scalar_method_summary_detail(
                    record,
                    "consumed_facts",
                    "consumed",
                    "exact_receiver_summary",
                )
                && record_has_note(record, "class=Flags")
                && record_has_note(record, "method=mix")
                && record_has_note(record, "receiver=scalar_replaced")
                && record_has_note(record, "summary_return=int32")
        }),
        "expected Int32 scalar method summary inline artifact:\n{artifact:#}"
    );
}

#[test]
fn scalar_method_int32_bitwise_guards_public_int32_argument_and_preserves_fallback() {
    let module = scalar_method_int32_bitwise_public_arg_module();
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    assert!(
        ir.contains("scalar_method_arg_guard.fast")
            && ir.contains("scalar_method_arg_guard.fallback")
            && ir.contains("call i32 @js_typed_i32_arg_guard")
            && ir.contains("call i32 @js_typed_i32_arg_to_raw"),
        "public Int32 arg should guard/unbox before scalar Int32 summary inline:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_native_call_method_by_id"),
        "public Int32 arg should keep a generic by-ID fallback:\n{ir}"
    );
    let materialize = ir
        .find("call i64 @js_object_alloc")
        .unwrap_or_else(|| panic!("fallback should materialize receiver:\n{ir}"));
    let dispatch = ir
        .find("call double @js_native_call_method_by_id")
        .unwrap_or_else(|| panic!("fallback should dispatch generically:\n{ir}"));
    assert!(
        materialize < dispatch,
        "fallback must materialize before generic dispatch:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_inline"
                && record_has_scalar_method_summary_fact(record, "consumed_facts", "consumed")
                && record_has_scalar_method_summary_detail(
                    record,
                    "consumed_facts",
                    "consumed",
                    "guarded_numeric_args_fast_path",
                )
                && record_has_note(record, "method=mix")
                && record_has_note(record, "summary_return=int32")
                && record_has_note(record, "arg_guard=js_typed_i32_arg_guard")
                && record_has_note(record, "guarded_arg_count=1")
        }),
        "guarded public Int32 arg should record scalar inline fast path:\n{artifact:#}"
    );
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_materialized_fallback"
                && record["access_mode"] == "dynamic_fallback"
                && record["materialization_reason"] == "runtime_api"
                && record_has_scalar_method_summary_fact(
                    record,
                    "rejected_facts",
                    "arg_guard_failed",
                )
                && record_has_scalar_method_summary_detail(
                    record,
                    "rejected_facts",
                    "arg_guard_failed",
                    "guarded_numeric_args_fallback",
                )
                && record_has_note(record, "scalar_method_fallback=arg_guard_failed")
                && record_has_note(record, "arg_guard=js_typed_i32_arg_guard")
                && record_has_note(record, "method=mix")
        }),
        "guarded public Int32 arg should record scalar fallback evidence:\n{artifact:#}"
    );
}

#[test]
fn scalar_replaced_int32_bitwise_method_with_local_temps_inlines_without_dispatch() {
    let module = scalar_method_int32_bitwise_local_temp_module();
    let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
    assert!(
        !ir.contains("call double @js_native_call_method"),
        "scalar-replaced Int32 local-temp method should not dispatch dynamically:\n{ir}"
    );
    assert!(
        !births_heap_object(&ir),
        "scalar-replaced Int32 local-temp method should not materialize the receiver:\n{ir}"
    );
    assert!(
        ir.contains("xor i32") && ir.contains("shl i32") && ir.contains("or i32"),
        "Int32 local temp summary should keep bitwise temps in native i32:\n{ir}"
    );

    let artifact = compile_artifact_json_for_module(module);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["expr_kind"] == "ScalarMethodCall"
                && record["consumer"] == "scalar_method_summary_inline"
                && record_has_scalar_method_summary_fact(record, "consumed_facts", "consumed")
                && record_has_scalar_method_summary_detail(
                    record,
                    "consumed_facts",
                    "consumed",
                    "exact_receiver_summary",
                )
                && record_has_note(record, "method=mix")
                && record_has_note(record, "summary_return=int32")
        }),
        "expected Int32 local-temp scalar method summary inline artifact:\n{artifact:#}"
    );
}

#[test]
fn scalar_method_int32_bitwise_rejects_unproven_or_unsigned_shapes() {
    for (case, module) in [
        (
            "number_field",
            scalar_method_int32_bitwise_module("number_field", Type::Number, Type::Int32),
        ),
        (
            "unsigned_shift",
            scalar_method_int32_unsigned_shift_module(),
        ),
        (
            "any_arg",
            scalar_method_int32_bitwise_module("any_arg", Type::Int32, Type::Any),
        ),
    ] {
        let ir = String::from_utf8(compile_module(&module, empty_opts()).unwrap()).unwrap();
        // Same Phase 3b caveat as the mutable-temp test: the scalar Int32
        // summary must reject (artifact assert below), but the call may
        // lower as a direct resolved-method dispatch on the heap receiver.
        assert!(
            ir.contains("call double @js_native_call_method")
                || ir.contains("call double @perry_method_"),
            "{case} must dispatch to the real method (dynamic tower or direct):\n{ir}"
        );
        assert!(
            births_heap_object(&ir),
            "{case} must keep heap allocation fallback for the receiver:\n{ir}"
        );

        let artifact = compile_artifact_json_for_module(module);
        assert!(
            !artifact_has_scalar_method_inline(&artifact, "mix"),
            "{case} must not record a scalar Int32 method summary inline:\n{artifact:#}"
        );
    }
}

#[test]
fn static_property_access_on_computed_class_uses_property_id_wrappers() {
    // #9459: STRICT. The property-id store ABI
    // (`js_object_set_field_by_property_id` -> `js_object_set_field_by_name`)
    // rejects a non-writable slot by throwing, which is correct only for a
    // strict `PutValue`; the sloppy tail is asserted by the twin below. The
    // READ side is strictness-independent and is asserted in both.
    let dynamic = class_with_evaluated_accessor(141, "DynamicShape", vec![]);
    let module = strict_module_with_classes_and_params(
        "property_id_static_access.ts",
        vec![dynamic],
        vec![
            param(1, "obj", Type::Named("DynamicShape".to_string())),
            param(2, "value", Type::Number),
        ],
        Type::Number,
        vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(local(1)),
                property: "score".to_string(),
                value: Box::new(local(2)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "score".to_string(),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        ir.contains("call void @js_object_set_field_by_property_id"),
        "computed-member class static property stores should use property-id ABI:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_object_get_field_by_property_id_f64"),
        "computed-member class static property reads should use property-id ABI:\n{ir}"
    );
}

/// #9459: the sloppy twin of the test above.
///
/// A sloppy store must NOT take the property-id ABI: that route ends in
/// `js_object_set_field_by_name`, which has no `strict` parameter and throws on
/// a rejected `[[Set]]`. It goes to `js_put_value_set(..., 0)` instead. The READ
/// keeps the property-id ABI in both modes -- strictness is a property of
/// `PutValue`, not of `GetValue` -- and asserting it here is what keeps this
/// test from passing on an empty program.
#[test]
fn sloppy_static_property_store_on_computed_class_avoids_property_id_setter() {
    let dynamic = class_with_evaluated_accessor(141, "DynamicShape", vec![]);
    let module = module_with_classes_and_params(
        "property_id_static_access_sloppy.ts",
        vec![dynamic],
        vec![
            param(1, "obj", Type::Named("DynamicShape".to_string())),
            param(2, "value", Type::Number),
        ],
        Type::Number,
        vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(local(1)),
                property: "score".to_string(),
                value: Box::new(local(2)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "score".to_string(),
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        !ir.contains("call void @js_object_set_field_by_property_id"),
        "a sloppy store must not reach the throwing property-id setter:\n{ir}"
    );
    // The CALL, not the symbol -- every runtime entry is `declare`d in every
    // module, so matching the bare name would pass on a program with no store.
    // The static-key store site's one miss entry is `js_put_value_set` with
    // the assignment's own strictness (sloppy here: Throw = 0), reached only
    // after `perry_probe_set` declines.
    assert!(
        ir.contains("call double @perry_store_or_put(")
            && ir
                .lines()
                .any(|l| l.contains("call double @perry_store_or_put(") && l.ends_with(", i32 0)")),
        "a sloppy store should reach the strictness-aware [[Set]]:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_object_get_field_by_property_id_f64"),
        "computed-member class static property reads keep the property-id ABI in \
         sloppy code too:\n{ir}"
    );
}

#[test]
fn static_name_method_fallback_uses_rodata_method_id_wrapper() {
    let module = module_with_classes_and_params(
        "method_id_static_name_fallback.ts",
        Vec::new(),
        vec![param(1, "obj", Type::Any), param(2, "arg", Type::Number)],
        Type::Number,
        vec![Stmt::Return(
            Some(call(
                Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "score".to_string(),
                },
                vec![local(2)],
            )),
            0,
        )],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    // The method site's miss (`js_method_call_slow`) takes the same method id
    // and forwards a non-object receiver to the universal dispatch.
    assert!(
        (ir.contains("call double @js_typed_feedback_native_call_method_by_id")
            || ir.contains("call double @js_method_call_slow(")),
        "static-name dynamic method fallback should use typed-feedback method-id ABI:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_typed_feedback_native_call_method(i64"),
        "static-name dynamic method fallback should not pass raw name bytes:\n{ir}"
    );
    assert!(
        ir.contains(".dispatch = private unnamed_addr constant { i32, i32, i64, ptr }"),
        "static method ids should be immutable rodata descriptors:\n{ir}"
    );
    assert!(
        ir.contains(".dispatch to i64"),
        "method-id lowering should tag the descriptor address, not load a GC string handle:\n{ir}"
    );
}

#[test]
fn static_name_spread_method_fallback_uses_method_id_wrapper() {
    let module = module_with_classes_and_params(
        "method_id_spread_static_name_fallback.ts",
        Vec::new(),
        vec![
            param(1, "obj", Type::Any),
            param(2, "args", Type::Array(Box::new(Type::Any))),
        ],
        Type::Number,
        vec![Stmt::Return(
            Some(Expr::CallSpread {
                byte_offset: 0,
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "score".to_string(),
                }),
                args: vec![CallArg::Spread(local(2))],
                type_args: Vec::new(),
                callee_text: None,
            }),
            0,
        )],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        ir.contains("call double @js_native_call_method_apply_by_id"),
        "static-name spread fallback should use method-id apply ABI:\n{ir}"
    );
}

/// The text of the `define` block whose signature line contains `marker`,
/// through to the start of the next one. A guarded function (#8094) puts its
/// public trampoline, its specialized clone and its generic sibling in one
/// module, and the assertions below differ per body.
fn ir_function_body<'a>(ir: &'a str, marker: &str) -> &'a str {
    let start = ir
        .match_indices("define ")
        .find(|(index, _)| {
            let line_end = ir[*index..]
                .find('\n')
                .map(|offset| index + offset)
                .unwrap_or(ir.len());
            ir[*index..line_end].contains(marker)
        })
        .map(|(index, _)| index)
        .unwrap_or_else(|| panic!("no `define` line containing {marker:?} in:\n{ir}"));
    let rest = &ir[start..];
    let end = rest[1..]
        .find("\ndefine ")
        .map(|offset| offset + 1)
        .unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn this_method_value_is_the_canonical_method_not_a_receiver_snapshot() {
    let mut snapshot = class(8955, "Snapshot", Vec::new());
    snapshot.methods.push(Function {
        byte_offset: 0,
        id: 89550,
        name: "capture".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::This),
                property: "method".to_string(),
            }),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    snapshot.methods.push(Function {
        byte_offset: 0,
        id: 89551,
        name: "method".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
        body: vec![Stmt::Return(Some(number(1.0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let module = module_with_classes_and_params(
        "issue_8955_this_method_snapshot.ts",
        vec![snapshot],
        Vec::new(),
        Type::Any,
        vec![Stmt::Return(Some(Expr::Undefined), 0)],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    let capture = ir_function_body(&ir, "Snapshot__capture(");
    // `this.method` is an ordinary [[Get]] of an inherited method: the class's
    // one canonical value, as for any other receiver. A per-read receiver
    // snapshot allocated and named a bound closure on every read.
    assert!(
        is_layout_probe_read(capture),
        "a this.method value read must load the live shape's method slot:\n{capture}"
    );
    assert!(
        !capture.contains("call double @js_class_method_bind_by_id")
            && !capture.contains("js_class_method_snapshot_bind"),
        "a this.method value read must not build a receiver snapshot:\n{capture}"
    );
}

#[test]
fn annotated_class_method_value_uses_generic_lookup() {
    let mut calc = class(209, "Calc", Vec::new());
    calc.methods.push(Function {
        byte_offset: 0,
        id: 2090,
        name: "score".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
        body: vec![Stmt::Return(Some(number(1.0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let module = module_with_classes_and_params(
        "method_id_class_method_value.ts",
        vec![calc],
        vec![param(1, "obj", Type::Named("Calc".to_string()))],
        Type::Any,
        vec![Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(local(1)),
                property: "score".to_string(),
            }),
            0,
        )],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    // (#8033) An erased annotation is never a proof, so the body reachable
    // WITHOUT a validated argument must keep generic lookup. (#8099) A
    // class-typed parameter is additionally admitted into the #8094 guarded
    // clone. #12016: class identity does not prove a method's property value;
    // both bodies must validate the receiver's live shape on each read.
    let generic = ir_function_body(&ir, "__probe$generic(");
    assert!(
        // This assertion is about the unguarded body keeping GENERIC lookup
        // (the layout probe with the complete [[Get]] behind it), not about
        // which symbol serves it.
        is_layout_probe_read(generic),
        "an annotation-only class receiver must preserve generic property \
         lookup in the unguarded body:\n{generic}"
    );
    assert!(
        !generic.contains("call double @js_class_method_bind_by_id")
            && !generic.contains("call double @js_class_method_bind(double"),
        "the unguarded body must not select a direct class-method bind ABI:\n{generic}"
    );
    let specialized = ir_function_body(&ir, "__probe$spec_b(");
    assert!(
        is_layout_probe_read(specialized)
            && !specialized.contains("call double @js_class_method_bind_by_id"),
        "the guarded clone must still read the live shape's slot:\n{specialized}"
    );
}

#[test]
fn raw_numeric_class_field_rejects_unknown_or_dynamic_shape_receiver() {
    let dynamic_receiver_module = module_with_classes_and_params(
        "artifact_raw_numeric_class_field_unknown_receiver.ts",
        vec![class(102, "Point", vec![class_field("x", Type::Number)])],
        vec![param(1, "p", Type::Any)],
        Type::Number,
        vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(local(1)),
                property: "x".to_string(),
                value: Box::new(number(7.0)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "x".to_string(),
                }),
                0,
            ),
        ],
    );
    let computed_shape_module = module_with_classes_and_params(
        "artifact_raw_numeric_class_field_computed_shape.ts",
        vec![class_with_computed_member(
            103,
            "Point",
            vec![class_field("x", Type::Number)],
        )],
        vec![param(1, "p", Type::Named("Point".to_string()))],
        Type::Number,
        vec![
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(local(1)),
                property: "x".to_string(),
                value: Box::new(number(7.0)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(
                Some(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(local(1)),
                    property: "x".to_string(),
                }),
                0,
            ),
        ],
    );

    for module in [dynamic_receiver_module, computed_shape_module] {
        let artifact = compile_artifact_json_for_module(module);
        let records = artifact["records"].as_array().unwrap();
        assert!(
            !records.iter().any(|record| {
                record["source_function"] == "probe"
                    && (record["consumer"] == "class_field_set.raw_f64_store"
                        || record["consumer"] == "class_field_get.raw_f64_load"
                        || record["consumer"] == "class_field_get.raw_f64_number_context"
                        || record["consumer"] == "write_barrier.elided_raw_f64_class_field")
            }),
            "unknown/dynamic-shape receivers must not claim raw class-field access or pointer-free barrier elision:\n{artifact:#}"
        );
    }
}

/// #6299: a numeric array that arrives as a call's return value must still get
/// the guarded numeric array-index fast path.
///
/// `arr[i] = arr[i] + 1` only lowers to `Expr::IndexSet` when the receiver is a
/// statically-known local array; for a call-returned array the lowerer emits the
/// spec-compliant `Expr::PutValueSet` instead. `collect_index_used_locals` had no
/// arm for that variant (it fell into a `_ => {}` catch-all), so the loop counter
/// never joined `index_used_locals`, lost its i32 shadow slot, and every `arr[i]`
/// in the loop fell back from `js_typed_feedback_numeric_array_index_{get,set}_guard`
/// to the generic `js_array_get_index_or_string` path — a 6.8x cliff.
///
/// Asserting on the emitted helper (rather than wall-clock time) pins the actual
/// codegen decision and stays meaningful under any optimization level.
#[test]
fn put_value_set_index_keeps_the_numeric_array_fast_path() {
    // for (let i = 0; i < arr.length; i++) arr[i] = arr[i] + 1;
    // with `arr: number[]` written through the generic PutValue form.
    let arr = 1u32;
    let i = 2u32;
    let read_arr_i = Expr::index_get_at(
        Box::new(Expr::LocalGet(arr)),
        Box::new(Expr::LocalGet(i)),
        0,
    );
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: arr,
            name: "arr".to_string(),
            ty: Type::Array(Box::new(Type::Number)),
            mutable: false,
            init: Some(Expr::Array(vec![], None)),
        },
        // The array escapes into a call — this is what `const arr = build()`
        // lowers to (the callee fills the array through a return slot). It is
        // load-bearing for the repro: an array that stays local is still
        // hoistable, so `stmt/loops.rs` hands the counter an i32 slot from the
        // length-hoist path and the fast path survives even with the collector
        // blind spot. Once the array escapes, that path bails and the counter's
        // only route to an i32 slot is `index_used_locals` — the set this fix
        // repairs.
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![Expr::LocalGet(arr)],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
        Stmt::For {
            init: Some(Box::new(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: i,
                name: "i".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Integer(0)),
            })),
            condition: Some(Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Lt,
                left: Box::new(Expr::LocalGet(i)),
                right: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::LocalGet(arr)),
                    property: "length".to_string(),
                }),
            }),
            update: Some(Expr::Update {
                id: i,
                op: UpdateOp::Increment,
                prefix: false,
            }),
            body: vec![Stmt::Expr(Expr::PutValueSet {
                target: Box::new(Expr::LocalGet(arr)),
                key: Box::new(Expr::LocalGet(i)),
                value: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(read_arr_i),
                    right: Box::new(Expr::Integer(1)),
                }),
                receiver: Box::new(Expr::LocalGet(arr)),
                strict: false,
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            })],
        },
    ];

    let ir = compile_ir("put_value_set_fast_path", body);

    // The loop counter must keep its i32 shadow slot: that is what lets the
    // guarded helpers take a native i32 index.
    assert!(
        ir.contains("alloca i32"),
        "the `arr[i]` loop counter lost its i32 shadow slot — `index_used_locals` \
         no longer sees the PutValueSet key (#6299):\n{ir}"
    );
    assert!(
        ir.contains("@js_typed_feedback_numeric_array_index_get_guard"),
        "`arr[i]` read through PutValueSet's value subtree must keep the guarded \
         numeric fast path, not fall back to js_array_get_index_or_string (#6299):\n{ir}"
    );
    assert!(
        ir.contains("@js_typed_feedback_numeric_array_index_set_guard"),
        "`arr[i] = ...` through PutValueSet must keep the guarded numeric store \
         fast path (#6299):\n{ir}"
    );
}

/// A static-key `PutValue` is ONE `perry_store_or_put` call over the
/// receiver's layout: the store probe (an own plain writable slot is stored
/// by the runtime, which owns the barrier) and, only when the probe declines,
/// the complete receiver-aware `[[Set]]`, both out of line. A key the
/// compiler cannot prove constant never reaches the probe
/// (`js_put_value_set_dynamic`).
fn assert_static_key_store_site(ir: &str, what: &str) {
    assert!(
        ir.contains("call double @perry_store_or_put("),
        "{what} must be the layout store probe:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @perry_probe_set(") && !ir.contains("put.pic.merge"),
        "{what}: the probe and its miss are one out-of-line call, not an inline branch:\n{ir}"
    );
    assert!(
        !ir.contains("call double @js_put_value_set_dynamic(")
            && !ir.contains("call double @js_put_value_set_dyn_ic("),
        "{what} must not take the dynamic-key path:\n{ir}"
    );
}

#[test]
fn static_put_value_uses_write_pic_for_call_free_rhs() {
    let object = 1u32;
    let left = 2u32;
    let right = 3u32;
    let module = module_with_classes_and_params(
        "static_put_value_write_pic",
        Vec::new(),
        vec![param(object, "object", Type::Any)],
        Type::Any,
        vec![
            number_let(left, "left", false, number(1.0)),
            number_let(right, "right", false, number(2.0)),
            Stmt::Return(
                Some(Expr::PutValueSet {
                    target: Box::new(Expr::LocalGet(object)),
                    key: Box::new(Expr::String("x".to_string())),
                    value: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Add,
                        left: Box::new(Expr::LocalGet(left)),
                        right: Box::new(Expr::LocalGet(right)),
                    }),
                    receiver: Box::new(Expr::LocalGet(object)),
                    strict: false,
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert_static_key_store_site(&ir, "a static-key write");
    // The site holds no learned state: no site record, no way/add-memo blocks
    // and none of the retired PIC entries.
    for gone in [
        "put.pic.token",
        "put.pic.hit.store",
        "put.pic.way.",
        "put.add.",
        "_packed_set = private global",
        "js_put_value_set_packed_miss",
        "js_put_value_set_ic_miss",
        "js_put_value_set_ic_poly_tail",
        "js_put_value_set_ic_overflow_store",
    ] {
        assert!(
            !ir.contains(gone),
            "the retired write-PIC form `{gone}` must not be emitted:\n{ir}"
        );
    }
}

#[test]
fn immutable_string_key_reuses_static_write_pic() {
    let object = 1u32;
    let key = 2u32;
    let value = 3u32;
    let module = module_with_classes_and_params(
        "immutable_string_key_write_pic",
        Vec::new(),
        vec![
            param(object, "object", Type::Any),
            param(value, "value", Type::Number),
        ],
        Type::Any,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: key,
                name: "key".to_string(),
                ty: Type::String,
                mutable: false,
                init: Some(Expr::String("x".to_string())),
            },
            Stmt::Return(
                Some(Expr::PutValueSet {
                    target: Box::new(Expr::LocalGet(object)),
                    key: Box::new(Expr::LocalGet(key)),
                    value: Box::new(Expr::LocalGet(value)),
                    receiver: Box::new(Expr::LocalGet(object)),
                    strict: false,
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    // An immutable string key is a constant key: the probe site, not the
    // dynamic PropertyKey path.
    assert_static_key_store_site(&ir, "an immutable string key store");
}

#[test]
fn module_global_immutable_string_key_reuses_static_write_pic() {
    let key = 2u32;
    let object = 3u32;
    let mut module = module_with_classes_and_params(
        "module_global_immutable_string_key_write_pic",
        Vec::new(),
        Vec::new(),
        Type::String,
        vec![Stmt::Return(Some(Expr::LocalGet(key)), 0)],
    );
    module.init = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: key,
            name: "key".to_string(),
            ty: Type::String,
            mutable: false,
            init: Some(Expr::String("x".to_string())),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: object,
            name: "object".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Object(vec![("x".to_string(), Expr::Integer(0))])),
        },
        Stmt::Expr(Expr::PutValueSet {
            target: Box::new(Expr::LocalGet(object)),
            key: Box::new(Expr::LocalGet(key)),
            value: Box::new(Expr::Integer(1)),
            receiver: Box::new(Expr::LocalGet(object)),
            strict: false,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        }),
    ];

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert_static_key_store_site(
        &ir,
        "an immutable string key promoted to module-global storage",
    );
}

#[test]
fn mutable_string_key_rejects_static_write_pic() {
    let object = 1u32;
    let key = 2u32;
    let value = 3u32;
    let module = module_with_classes_and_params(
        "mutable_string_key_write_pic",
        Vec::new(),
        vec![
            param(object, "object", Type::Any),
            param(value, "value", Type::Number),
        ],
        Type::Any,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: key,
                name: "key".to_string(),
                ty: Type::String,
                mutable: true,
                init: Some(Expr::String("x".to_string())),
            },
            Stmt::Return(
                Some(Expr::PutValueSet {
                    target: Box::new(Expr::LocalGet(object)),
                    key: Box::new(Expr::LocalGet(key)),
                    value: Box::new(Expr::LocalGet(value)),
                    receiver: Box::new(Expr::LocalGet(object)),
                    strict: false,
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                }),
                0,
            ),
        ],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert!(
        !ir.contains("call double @perry_store_or_put("),
        "a mutable key must retain dynamic PropertyKey semantics, not a constant-key probe:\n{ir}"
    );
    assert!(
        ir.contains("call double @js_put_value_set_dynamic("),
        "a mutable key must use the dynamic-key PutValue path:\n{ir}"
    );
}

/// An RHS that allocates (a collection point) used to disqualify the static
/// PIC: the receiver sat in an unrooted register across it. The static-key
/// store IC roots the receiver across the RHS and reads its ShapeId after it,
/// so an allocating RHS keeps the one inline path.
#[test]
fn static_put_value_keeps_the_inline_store_when_rhs_can_allocate() {
    let object = 1u32;
    let module = module_with_classes_and_params(
        "allocating_rhs_put_value_write_pic",
        Vec::new(),
        vec![param(object, "object", Type::Any)],
        Type::Any,
        vec![Stmt::Return(
            Some(Expr::PutValueSet {
                target: Box::new(Expr::LocalGet(object)),
                key: Box::new(Expr::String("x".to_string())),
                value: Box::new(Expr::Object(vec![("value".to_string(), Expr::Integer(1))])),
                receiver: Box::new(Expr::LocalGet(object)),
                strict: false,
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            }),
            0,
        )],
    );

    let ir = compile_ir_for_module_with_opts(module, empty_opts()).unwrap();
    assert_static_key_store_site(&ir, "a store with an allocating RHS");
}

// #8185: `dyn_ic_inline_store_barriers_a_reference_value` and
// `dyn_ic_inline_store_keeps_its_semantic_fallback_for_reference_values` moved
// to `crates/perry-codegen/src/expr/write_pic_barrier_tests.rs`. Nothing in
// this file runs on a pull request (`cargo-test` is `--lib --bins`), and a
// write-barrier IR assertion is the ONLY detector for a deleted barrier — so
// it has to live where the next PR to move that store will run it.

/// The static-key store-site entries (`perry_store_or_put`) of `module`'s IR, counted per
/// literal key `0..keys` (the key operand traced back to the load of
/// `@<module>_.str.K.handle`). A miss entry whose key is not such a literal
/// fails the test.
fn put_miss_entries_per_key(ir: &str, module: &str, keys: usize) -> Vec<usize> {
    let handle = format!("{module}_.str.");
    let mut key_of: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut counts = vec![0; keys];
    for line in ir.lines() {
        let line = line.trim();
        let Some((lhs, rhs)) = line.split_once(" = ") else {
            continue;
        };
        let traced = |v: Option<&str>| v.and_then(|v| key_of.get(v.trim())).copied();
        let key = if let Some(rest) = rhs.strip_prefix("load double, ptr @") {
            rest.strip_prefix(handle.as_str())
                .and_then(|r| r.strip_suffix(".handle"))
                .and_then(|k| k.parse::<usize>().ok())
        } else if let Some(rest) = rhs
            .strip_prefix("bitcast double ")
            .or_else(|| rhs.strip_prefix("bitcast i64 "))
        {
            traced(rest.split(' ').next())
        } else if let Some(rest) = rhs.strip_prefix("and i64 ") {
            traced(rest.split(',').next())
        } else if let Some(args) = rhs.strip_prefix("call double @perry_store_or_put(") {
            // `(ptr dir, i64 target, i64 key, i64 hash, double value, i32 strict)`
            match traced(args.split(", ").nth(2).and_then(|a| a.strip_prefix("i64 "))) {
                Some(k) if k < keys => counts[k] += 1,
                _ => panic!("a miss entry whose key is not a literal key handle: {line}\n{ir}"),
            }
            None
        } else {
            None
        };
        if let Some(k) = key {
            key_of.insert(lhs.to_string(), k);
        }
    }
    counts
}

#[test]
fn nested_same_shape_object_writes_version_one_through_four_fields() {
    let objects = 1u32;
    let outer = 2u32;
    let inner = 3u32;
    let object = 4u32;
    let store = |property: &str, op: BinaryOp| {
        Stmt::Expr(Expr::PutValueSet {
            target: Box::new(Expr::LocalGet(object)),
            key: Box::new(Expr::String(property.to_string())),
            value: Box::new(Expr::Binary {
                byte_offset: 0,
                op,
                left: Box::new(Expr::LocalGet(outer)),
                right: Box::new(Expr::LocalGet(inner)),
            }),
            receiver: Box::new(Expr::LocalGet(object)),
            strict: false,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })
    };

    let loop_body = |field_count: usize| {
        let mut inner_body = vec![Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: object,
            name: "object".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::index_get_at(
                Box::new(Expr::LocalGet(objects)),
                Box::new(Expr::LocalGet(inner)),
                0,
            )),
        }];
        for (index, property) in ["a", "b", "c", "d", "e"]
            .into_iter()
            .take(field_count)
            .enumerate()
        {
            inner_body.push(store(
                property,
                if index & 1 == 0 {
                    BinaryOp::Add
                } else {
                    BinaryOp::Sub
                },
            ));
        }
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: objects,
                name: "objects".to_string(),
                ty: Type::Array(Box::new(Type::Any)),
                mutable: false,
                init: Some(Expr::Array(vec![], None)),
            },
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: outer,
                    name: "outer".to_string(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(outer)),
                    right: Box::new(Expr::Integer(20)),
                }),
                update: Some(Expr::Update {
                    id: outer,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::For {
                    init: Some(Box::new(Stmt::Let {
                        lexical: false,
                        byte_offset: 0,
                        id: inner,
                        name: "inner".to_string(),
                        ty: Type::Number,
                        mutable: true,
                        init: Some(Expr::Integer(0)),
                    })),
                    condition: Some(Expr::Compare {
                        byte_offset: 0,
                        op: CompareOp::Lt,
                        left: Box::new(Expr::LocalGet(inner)),
                        right: Box::new(Expr::Integer(10)),
                    }),
                    update: Some(Expr::Update {
                        id: inner,
                        op: UpdateOp::Increment,
                        prefix: false,
                    }),
                    body: inner_body,
                }],
            },
        ]
    };

    for field_count in [1usize, 2, 4] {
        let ir = compile_ir(
            &format!("nested_object_write{field_count}_loop"),
            loop_body(field_count),
        );
        assert_eq!(
            ir.matches("call i64 @js_object_array_numeric_write_guard")
                .count(),
            1,
            "{field_count} fields must run one complete receiver/shape/slot scan:\n{ir}"
        );
        assert!(
            ir.contains("object_array_write.loop.fast.outer.cond")
                && ir.contains("object_array_write.loop.fast.inner.body")
                && ir.contains("object_array_write.loop.slow.preheader"),
            "the proof must retain distinct call-free and semantic fallback clones:\n{ir}"
        );
        // Collect EVERY basic block of the fast clone rather than slicing the
        // single `fast.inner.body` block. #6812's spill lanes made the inner
        // body end in a `br` to `fast.store.spill.*` / `fast.store.inline.*`
        // successors, so the numeric stores no longer live in the block the
        // old `inner.body`..`inner.exit` slice captured — the assertions below
        // then read a store-free body and failed even though the emitted code
        // was correct. Keying on the `object_array_write.loop.fast.` label
        // prefix keeps both invariants (call-free, N direct stores) checked
        // across the whole fast region and is stable under block reordering.
        let fast_body = {
            let mut collected = String::new();
            let mut in_fast_block = false;
            for line in ir.lines() {
                if let Some(label) = line.strip_suffix(':') {
                    if !label.starts_with(char::is_whitespace) && !label.contains(' ') {
                        in_fast_block = label.starts_with("object_array_write.loop.fast.");
                        continue;
                    }
                }
                if in_fast_block {
                    collected.push_str(line);
                    collected.push('\n');
                }
            }
            assert!(
                !collected.is_empty(),
                "expected at least one object_array_write.loop.fast.* block:\n{ir}"
            );
            collected
        };
        let fast_body = fast_body.as_str();
        // #9499's root-reload launder (`%x.rs4o = call i64 asm "", "=r,0"(...)
        // "gc-leaf-function"`) is an empty inline-asm register copy, not a
        // runtime call and not a GC transition — the "call/GC-free" invariant
        // this proof guards is about real calls, so launder lines are exempt.
        let real_calls: Vec<&str> = fast_body
            .lines()
            .filter(|l| l.contains("call ") && !l.contains(r#"call i64 asm "", "=r,0""#))
            .collect();
        assert!(
            real_calls.is_empty(),
            "the successful raw-pointer clone must stay call/GC-free:\n{real_calls:?}\n{fast_body}"
        );
        assert!(
            fast_body.matches("store double").count() >= field_count
                && fast_body.contains("getelementptr inbounds i64"),
            "the fast clone should contain {field_count} direct numeric field stores:\n{fast_body}"
        );
        assert!(
            ir.matches("call double @perry_store_or_put(").count() >= field_count,
            "a failed whole-array proof must retain every original PutValue site:\n{ir}"
        );
        if field_count == 4 {
            assert!(
                ir.contains("lshr i64") && ir.contains(", 48"),
                "the fourth 16-bit result lane must be decoded from the guard:\n{ir}"
            );
        }
    }

    let mut nonzero_start_body = loop_body(2);
    let Stmt::For {
        body: outer_body, ..
    } = &mut nonzero_start_body[1]
    else {
        panic!("expected outer loop");
    };
    let Stmt::For { init, .. } = &mut outer_body[0] else {
        panic!("expected inner loop");
    };
    let Some(inner_init) = init else {
        panic!("expected inner loop initializer");
    };
    let Stmt::Let {
        init: Some(start), ..
    } = inner_init.as_mut()
    else {
        panic!("expected inner counter binding");
    };
    *start = Expr::Integer(5);

    let nonzero_start = compile_ir("nested_object_write_nonzero_start_loop", nonzero_start_body);
    assert_eq!(
        nonzero_start
            .matches("call i64 @js_object_array_numeric_write_range_guard")
            .count(),
        1,
        "a non-zero start must perform one proof over exactly its active receiver range:\n{nonzero_start}"
    );
    assert!(
        nonzero_start.contains("[ 5, %object_array_write.loop.fast.inner.preheader"),
        "the fast inner-counter phi must preserve the source start value:\n{nonzero_start}"
    );
    assert!(
        nonzero_start.contains("for.object_array_write_peel"),
        "the semantic peel must prime typed-layout state for the same suffix the range guard proves:\n{nonzero_start}"
    );
    assert!(
        nonzero_start.contains("object_array_write.loop.slow.preheader")
            && nonzero_start
                .matches("call double @perry_store_or_put(")
                .count()
                >= 2,
        "guard failure must retain both original semantic PutValue sites:\n{nonzero_start}"
    );

    let mut nonzero_dynamic_bound_body = loop_body(1);
    let Stmt::For {
        body: outer_body, ..
    } = &mut nonzero_dynamic_bound_body[1]
    else {
        panic!("expected outer loop");
    };
    let Stmt::For {
        init, condition, ..
    } = &mut outer_body[0]
    else {
        panic!("expected inner loop");
    };
    let Some(inner_init) = init else {
        panic!("expected inner loop initializer");
    };
    let Stmt::Let {
        init: Some(start), ..
    } = inner_init.as_mut()
    else {
        panic!("expected inner counter binding");
    };
    *start = Expr::Integer(5);
    let Some(Expr::Compare { right, .. }) = condition else {
        panic!("expected inner loop condition");
    };
    *right = Box::new(length(objects));

    let nonzero_dynamic_bound = compile_ir(
        "nested_object_write_nonzero_dynamic_bound_loop",
        nonzero_dynamic_bound_body,
    );
    assert!(
        !nonzero_dynamic_bound.contains("call i64 @js_object_array_numeric_write_guard")
            && !nonzero_dynamic_bound
                .contains("call i64 @js_object_array_numeric_write_range_guard")
            && !nonzero_dynamic_bound.contains("object_array_write.loop.fast"),
        "a runtime bound below the start has distinct final-counter semantics and must remain on the semantic loop:\n{nonzero_dynamic_bound}"
    );
    assert!(
        nonzero_dynamic_bound.contains("call double @perry_store_or_put("),
        "the rejected dynamic-bound form must retain its original PutValue site:\n{nonzero_dynamic_bound}"
    );

    let rejected = compile_ir("nested_object_write5_loop", loop_body(5));
    assert!(
        !rejected.contains("call i64 @js_object_array_numeric_write_guard")
            && !rejected.contains("object_array_write.loop.fast"),
        "five fields must remain outside the bounded clone:\n{rejected}"
    );
    // `const object = objects[inner]` is an element receiver, so a loop
    // region versions the rejected loop and the five sites are lowered once
    // per generic copy of the body. Every copy must keep each site's miss
    // entry: the entries come in whole sets, the same count for every key.
    let per_key = put_miss_entries_per_key(&rejected, "nested_object_write5_loop", 5);
    assert!(
        per_key[0] >= 1 && per_key.iter().all(|c| *c == per_key[0]),
        "the bounded rejection must preserve the miss entry of each of the five semantic write sites in every copy (entries per key: {per_key:?}):\n{rejected}"
    );

    let mut nonfinite_body = loop_body(1);
    let Stmt::For {
        body: outer_body, ..
    } = &mut nonfinite_body[1]
    else {
        panic!("expected outer loop");
    };
    let Stmt::For {
        body: inner_body, ..
    } = &mut outer_body[0]
    else {
        panic!("expected inner loop");
    };
    let Stmt::Expr(Expr::PutValueSet { value, .. }) = &mut inner_body[1] else {
        panic!("expected object field write");
    };
    *value = Box::new(Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(Expr::Number(f64::MAX)),
        right: Box::new(Expr::Number(f64::MAX)),
    });
    let nonfinite = compile_ir("nested_object_write_nonfinite_loop", nonfinite_body);
    assert!(
        !nonfinite.contains("call i64 @js_object_array_numeric_write_guard")
            && nonfinite.contains("call double @perry_store_or_put("),
        "a potentially infinite/NaN result must retain ordinary boxed-number semantics:\n{nonfinite}"
    );
}

/// #7396: `arr[i] = arr[j]` must take the INLINE numeric-store guard tier, not
/// an out-of-line `js_typed_feedback_numeric_array_index_set_guard` call per
/// element.
///
/// The inline tier (Repsel 4a.1) existed but was gated on
/// `expr_produces_canonical_raw_f64(value)`. A guarded array READ lowers to a
/// phi over `{raw slot load, boxed fallback}`, which is not statically
/// canonical, so element-to-element stores — the most common numeric store
/// there is — fell out of the tier. `bench_array_ops` paid the call 10.5M
/// times; it was the largest single non-generated profile frame.
///
/// This asserts the codegen decision rather than wall-clock time, so it stays
/// meaningful under any optimization level. Critically it asserts the tier is
/// **live** (the deref block and the runtime numeric-bits test are present),
/// not merely that nothing threw — a guard that silently stops firing is
/// exactly the regression this pins.
#[test]
fn element_to_element_numeric_store_takes_the_inline_guard_tier() {
    // const arr: number[] = [1, 2, 3];
    // arr[0] = arr[2];
    let arr = 1u32;
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: arr,
            name: "arr".to_string(),
            ty: Type::Array(Box::new(Type::Number)),
            mutable: false,
            init: Some(Expr::Array(vec![int(1), int(2), int(3)], None)),
        },
        array_set(arr, int(0), index_get(arr, int(2))),
    ];

    let ir = compile_ir("element_to_element_numeric_store", body);

    assert!(
        ir.contains("idxset.guard.deref"),
        "`arr[i] = arr[j]` must enter the INLINE numeric-store guard tier; a \
         non-statically-canonical RHS must no longer gate it off (#7396):\n{ir}"
    );
    // The `is_numeric_value_bits` leg, inlined: reject the whole
    // `0x7FF9..=0x7FFF` NaN-box tag range in one unsigned range compare.
    // Load-bearing — a hole/OOB read yields `undefined` into a `number[]`.
    assert!(
        ir.contains("icmp ult i64 %") && ir.contains(", 9221401712017801216"),
        "the inline tier must runtime-test that the stored value is numeric \
         when it is not statically canonical raw f64 (#7396):\n{ir}"
    );
    // `is_valid_obj_ptr`'s upper bound, which `gc_header_for_user_addr` applies
    // before the out-of-line guard dereferences anything.
    // The band test measures from the 2 MiB handle band, so the ceiling reads
    // 2^47 - 2 MiB.
    assert!(
        ir.contains("140737486258176"),
        "the inline tier must bound the receiver address from ABOVE before \
         dereferencing it for a store (#7396):\n{ir}"
    );
    // The helper stays as the cold arm: its first-touch path rebuilds an
    // unmarked-but-numeric array into raw-f64 layout.
    assert!(
        ir.contains("call i32 @js_typed_feedback_numeric_array_index_set_guard"),
        "the out-of-line guard must remain as the cold fallback arm (#7396):\n{ir}"
    );
    // …but no longer dominates the store: it must sit in the cold block.
    let cold = ir
        .find("idxset.guard.cold")
        .expect("inline tier must create a cold guard block");
    let guard_call = ir
        .find("call i32 @js_typed_feedback_numeric_array_index_set_guard")
        .expect("cold arm must still call the guard");
    assert!(
        guard_call > cold,
        "the guard call must sit INSIDE the cold arm, not ahead of the inline \
         tier — otherwise the call is still paid per element (#7396):\n{ir}"
    );
}

/// #7288: a SLOPPY-mode `obj.f = <number>` on a declared `number` field of a
/// known class must take the inline class-field raw store, not a per-write
/// inline-cache miss.
///
/// The strict/sloppy split is invisible in the source and comes from an upward
/// walk for the nearest `package.json`: `"type": "module"` makes the file ESM,
/// hence strict. So the identical `.ts` file compiled inside the Perry checkout
/// (whose root `package.json` is `"type": "module"`) took the fast arm at 83 ms,
/// and compiled in a user's scratch directory took the slow arm at 3.8 s — a
/// 46x cliff with no diagnosable cause, and the reason
/// `benchmarks/results/public-node-bun-v1.json` reported 79 ms for
/// `09_method_calls` while a user running the same file saw 3.4 s.
///
/// Asserts the codegen decision, not wall-clock time, and asserts the arm is
/// LIVE (the fast block exists) rather than merely that nothing threw. The
/// sloppy-correct miss path is asserted too: `js_put_value_set` takes a
/// `strict` operand and must receive 0, so a rejected write stays a silent
/// no-op instead of throwing the way the strict route's
/// `js_object_set_field_by_name` fallback would.
#[test]
fn sloppy_class_field_number_store_takes_the_inline_raw_store() {
    // The synthetic `Counter` constructor legitimately emits the STRICT
    // class-field store (class bodies are always strict), so every assertion
    // below is scoped to the probe function that holds the store under test.
    fn probe_body(ir: &str) -> &str {
        let start = ir
            .find("define double @perry_fn_sloppy_class_field_store_ts__probe")
            .expect("probe function must be emitted");
        let rest = &ir[start..];
        let end = rest[1..]
            .find("\ndefine ")
            .map(|offset| offset + 1)
            .unwrap_or(rest.len());
        &rest[..end]
    }

    fn ir_for(strict: bool) -> String {
        // `value = 0`: a number field is an F64 birth lane only when the
        // construction writes it, as real classes do.
        let counter = class(
            217,
            "Counter",
            vec![ClassField {
                init: Some(Expr::Number(0.0)),
                ..class_field("value", Type::Number)
            }],
        );
        let module = module_with_classes_and_params(
            "sloppy_class_field_store.ts",
            vec![counter],
            vec![param(1, "counter", Type::Named("Counter".to_string()))],
            Type::Number,
            vec![
                Stmt::Expr(Expr::PutValueSet {
                    target: Box::new(local(1)),
                    key: Box::new(Expr::String("value".to_string())),
                    value: Box::new(Expr::Number(7.0)),
                    receiver: Box::new(local(1)),
                    strict,
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                }),
                Stmt::Return(Some(int(0)), 0),
            ],
        );
        compile_ir_for_module_with_opts(module, empty_opts()).unwrap()
    }

    // #12483: a class-field store is the static-key store site in BOTH
    // modes, so sloppy code takes exactly the probe strict code takes: one
    // `perry_probe_set` over the receiver's layout, and only a declined probe
    // reaches the receiver-aware `[[Set]]` with the assignment's own `Throw`
    // flag.
    for strict in [false, true] {
        let module = ir_for(strict);
        let body = probe_body(&module);
        assert!(
            body.contains("call double @perry_store_or_put("),
            "strict={strict}: a number-field store must reach the store probe;              the #6542 `!strict` bail was wider than the hazard it guarded              (#7288):\n{body}"
        );
        assert!(
            !body.contains("class_field_sloppy_set") && !body.contains("class_field_set."),
            "strict={strict}: no class store guard may be emitted (#12483):\n{body}"
        );
        // Matched on the CALL, not the module's extern `declare` line.
        let miss_call = body
            .lines()
            .find(|line| line.contains("call double @perry_store_or_put("))
            .unwrap_or_else(|| panic!("strict={strict}: the store must CALL its miss:\n{body}"));
        let flag = if strict { "i32 1)" } else { "i32 0)" };
        assert!(
            miss_call.ends_with(flag),
            "strict={strict}: the miss must pass the assignment's own strictness, \
             so a rejected sloppy write is a silent no-op (#7288):\n  {miss_call}"
        );
        assert!(
            !body.contains("call void @js_class_field_set_fallback"),
            "strict={strict}: the store must not CALL the throwing by-name \
             fallback (#7288):\n{body}"
        );
    }
}

/// P1 (#5094): the sibling of the test above for a POINTER-typed field.
///
/// #7288 took only the raw-f64 slots, so `node.next = other` in a sloppy script
/// — the shape of every linked structure — stayed on the `PutValue` write IC
/// whose miss is `js_put_value_set` → `js_object_set_field_by_name`: by-name
/// dispatch and a `RuntimeHandleScope` for a store whose slot index is a
/// compile-time constant.
///
/// Asserts the codegen decision AND that the GC bookkeeping survived, because
/// that is the half where a mistake is a use-after-free rather than a slowdown:
/// a pointer store into a boxed slot must still reach the write barrier. The
/// value here is an opaque parameter read, so none of the three value-side
/// elisions (`expr_produces_non_pointer_bits_by_construction` and friends) can
/// fire and the emitted bookkeeping block must be present.
#[test]
fn sloppy_class_field_pointer_store_takes_the_inline_boxed_store() {
    fn probe_body(ir: &str) -> &str {
        let start = ir
            .find("define double @perry_fn_sloppy_class_field_ptr_store_ts__probe")
            .expect("probe function must be emitted");
        let rest = &ir[start..];
        let end = rest[1..]
            .find("\ndefine ")
            .map(|offset| offset + 1)
            .unwrap_or(rest.len());
        &rest[..end]
    }

    fn ir_for(strict: bool) -> String {
        let node = class(
            218,
            "LNode",
            vec![class_field("next", Type::Named("LNode".to_string()))],
        );
        let module = module_with_classes_and_params(
            "sloppy_class_field_ptr_store.ts",
            vec![node],
            vec![
                param(1, "node", Type::Named("LNode".to_string())),
                param(2, "other", Type::Named("LNode".to_string())),
            ],
            Type::Number,
            vec![
                Stmt::Expr(Expr::PutValueSet {
                    target: Box::new(local(1)),
                    key: Box::new(Expr::String("next".to_string())),
                    value: Box::new(local(2)),
                    receiver: Box::new(local(1)),
                    strict,
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                }),
                Stmt::Return(Some(int(0)), 0),
            ],
        );
        compile_ir_for_module_with_opts(module, empty_opts()).unwrap()
    }

    for strict in [false, true] {
        let module = ir_for(strict);
        let body = probe_body(&module);
        assert!(
            body.contains("call double @perry_store_or_put(")
                && !body.contains("class_field_sloppy_set"),
            "strict={strict}: a pointer-field store must reach the store probe \
             (#5094 P1, #12483):\n{body}"
        );
        let miss_call = body
            .lines()
            .find(|line| line.contains("call double @perry_store_or_put("))
            .unwrap_or_else(|| panic!("strict={strict}: the store must CALL its miss:\n{body}"));
        let flag = if strict { "i32 1)" } else { "i32 0)" };
        assert!(
            miss_call.ends_with(flag),
            "strict={strict}: the miss must pass the assignment's strictness:\n  {miss_call}"
        );
        // The GC half. An opaque parameter can carry a heap pointer, so the
        // pointer-tested bookkeeping (write barrier into the remembered set)
        // must happen for it. Under the probe design that bookkeeping is the
        // runtime's, inside `perry_store_or_put` (the probe and the `[[Set]]` miss); the
        // site must therefore pass the VALUE to the probe and must not store
        // it into the slot itself, or a barrier-free store would be possible.
        let probe = body
            .lines()
            .find(|line| line.contains("call double @perry_store_or_put("))
            .unwrap();
        assert!(
            probe.ends_with(", double %arg2)") || probe.contains(", double %"),
            "strict={strict}: the stored value must be passed to the probe:\n  {probe}"
        );
        assert!(
            !body.contains("store double"),
            "strict={strict}: the site must not store the pointer slot itself \
             (that would bypass the runtime's write barrier):\n{body}"
        );
        assert!(
            !body.contains("call void @js_class_field_set_fallback"),
            "strict={strict}: the store must not CALL the throwing fallback:\n{body}"
        );
    }
}

#[path = "native_proof_regressions/invalidation.rs"]
mod invalidation;

#[path = "native_proof_regressions/integer_modulo.rs"]
mod integer_modulo;

#[path = "native_proof_regressions/math_mul_fastpath.rs"]
mod math_mul_fastpath;

// `sum = sum + arr[i] + arr[j]` in a nested counted loop (suite
// `10_nested_loops`): the inner clone reads `arr` at its own counter AND at the
// outer loop's. The foreign read used to fall to the typed-feedback tier — a
// registered guard CALL plus a boxed fallback per element — while the sibling
// read beside it was a raw slot load. It now takes the same raw load behind one
// inline bounds check, exiting to the clone's existing side exit when it fails.
#[test]
fn packed_clone_reads_a_foreign_counter_without_the_feedback_call() {
    let add = |left: Expr, right: Expr| Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
    };
    let body = vec![
        number_array_let(1, "arr", vec![1, 2, 3, 4, 5, 6, 7, 8]),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 2,
            name: "sum".to_string(),
            ty: Type::Number,
            mutable: true,
            init: Some(Expr::Number(0.0)),
        },
        for_loop(
            3,
            length(1),
            vec![for_loop(
                4,
                length(1),
                vec![Stmt::Expr(Expr::LocalSet(
                    2,
                    Box::new(add(
                        add(local(2), index_get(1, local(3))),
                        index_get(1, local(4)),
                    )),
                ))],
            )],
        ),
        Stmt::Return(Some(local(2)), 0),
    ];
    let ir = compile_ir("packed_clone_foreign_read.ts", body);
    assert!(
        ir.contains("packed_f64_loop.foreign.inbounds"),
        "the foreign-counter read should take the bounds-checked clone load:\n{ir}"
    );
}
#[test]
fn static_method_shape_guard_retains_canonical_layout_clone() {
    let mut fixture = typed_i32_method_clone_module("eligible");
    fixture.name = "static_certificate.ts".to_string();
    // Receiver-reading body: its exact layout clone must remain reachable.
    fixture.classes[0].fields.push(ClassField {
        byte_offset: 0,
        name: "scale".to_string(),
        ty: Type::Any,
        init: None,
        origin: perry_hir::ClassFieldOrigin::Definition,
        key_expr: None,
        is_private: false,
        is_readonly: false,
        decorators: Vec::new(),
    });
    fixture.classes[0].methods[0].body = vec![Stmt::Return(
        Some(Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Mul,
            left: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::This),
                property: "scale".to_string(),
            }),
            right: Box::new(local(21)),
        }),
        0,
    )];
    fixture.classes[0].methods[0].return_type = Type::Number;
    let mut derived = fixture.classes[0].clone();
    derived.id = 206;
    derived.name = "DerivedBits".to_string();
    derived.extends = Some(fixture.classes[0].id);
    derived.extends_name = Some("Bits".to_string());
    derived.fields.clear();
    derived.methods[0].id = 231;
    fixture.classes.push(derived);
    let mut opts = empty_opts();
    let incomplete = String::from_utf8(compile_module(&fixture, opts.clone()).unwrap()).unwrap();
    let incomplete_caller = body_ir_section(&incomplete, "perry_fn_static_certificate_ts__probe");
    assert!(
        !incomplete_caller.contains("pconst.")
            && incomplete_caller.contains("icmp ult i32")
            && incomplete_caller.contains("method_direct.fallback."),
        "an unassigned layout must be guarded by the runtime ShapeId domain: {incomplete_caller}"
    );
    let births = perry_codegen::module_birth_shapes(&fixture, opts.clone()).unwrap();
    opts.static_shape_ids = perry_codegen::assign_static_shape_ids(births.iter().map(|b| &b.shape))
        .into_iter()
        .collect();
    let ir = String::from_utf8(compile_module(&fixture, opts).unwrap()).unwrap();
    let caller = body_ir_section(&ir, "perry_fn_static_certificate_ts__probe");
    // The single-class arm uses the exact live (class, ShapeId) word guard,
    // not the polymorphic pconst switch. Both retain the canonical-layout body.
    let deref: String = caller
        .lines()
        .skip_while(|line| !line.starts_with("method_direct.inline_deref."))
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with(' '))
        .collect::<Vec<_>>()
        .join("\n");
    // The guard's two edges may enter a call-site stack check first
    // (`stack_guard.call.*`, 36a74ffa6a: the entry check moves to the
    // calling blocks); the check rejoins the edge's own target.
    let edges: Vec<String> = deref
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("br i1 "))
        .map(|br| {
            br.split("label %")
                .skip(1)
                .map(|l| through_stack_check(caller, l.split([',', ' ']).next().unwrap()))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        deref.contains("load i64")
            && deref.contains("icmp eq i64")
            && deref.contains("icmp ult i32")
            && edges.len() == 2
            && edges[0].starts_with("method_direct.fast.")
            && edges[1].starts_with("method_direct.fallback."),
        "the canonical receiver word and ShapeId domain must guard the fast arm \
         (edges {edges:?}): {deref}\n{caller}"
    );
    assert!(
        caller.contains("call double @perry_method_static_certificate_ts__Bits__mix_i32$pshape(")
            && caller.contains("call double @js_native_call_method_by_id("),
        "the guarded layout clone and complete miss must both remain live: {caller}"
    );
    let public = function_ir_section(&ir, "perry_fn_static_certificate_ts__probe");
    // The method-direct guard and both arms stay in the one shared body. The
    // public entry is only the routing trampoline (argument guard, then the
    // specialized clone or `$generic`): out of line, or since 36a74ffa6a a
    // small one is `alwaysinline` (`PERRY_SPEC_INLINE`), which still holds no
    // copy of the layout guard.
    assert!(
        !public.contains("method_direct.")
            && public.contains("call double @perry_fn_static_certificate_ts__probe$generic(")
            && public.contains("call double @perry_fn_static_certificate_ts__probe$spec_")
            && (public.contains(") noinline") || public.contains(") alwaysinline")),
        "the public wrapper stays a shared routing trampoline: {public}"
    );
    assert!(
        caller.contains("call ptr @perry_class_value_dir_cell("),
        "the prototype holder must be checked from its live descriptor: {caller}"
    );
    assert!(
        !caller.contains("@PERRY_PROTO_VALIDITY")
            && !caller.contains("certify")
            && !caller.contains("js_native_call_method_by_id_learn"),
        "a detached validity/learned proof must not replace live shape authority: {caller}"
    );
}

/// `value <op> 3840`, where `value` is a number local that is reassigned
/// (statically numeric, but read as a JS value: a loop counter such as `x` in
/// `x < W`) or an unknown parameter.
fn literal_compare_materializations(numeric: bool, op: CompareOp) -> Vec<serde_json::Value> {
    let compare = Stmt::Return(
        Some(Expr::Compare {
            byte_offset: 0,
            op,
            left: Box::new(local(1)),
            right: Box::new(int(3840)),
        }),
        0,
    );
    let (params, body) = if numeric {
        let step = Stmt::Expr(Expr::LocalSet(
            1,
            Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(local(1)),
                right: Box::new(int(1)),
            }),
        ));
        (
            Vec::new(),
            vec![number_let(1, "value", true, int(0)), step, compare],
        )
    } else {
        (vec![param(1, "value", Type::Any)], vec![compare])
    };
    let module = module_with_classes_and_params(
        "literal_compare_boundary.ts",
        Vec::new(),
        params,
        Type::Boolean,
        body,
    );
    let artifact = compile_artifact_json_for_module(module);
    artifact["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|record| {
            record["consumer"] == "materialize_js_value"
                && record["native_value_state"] == "materialized"
                && record["native_abi_transition"]["from_native_rep"] == "f64"
                && record["native_abi_transition"]["to_native_rep"] == "js_value"
        })
        .cloned()
        .collect()
}

#[test]
fn a_literal_compared_with_a_number_by_fcmp_is_not_materialized() {
    for op in [CompareOp::Lt, CompareOp::Le, CompareOp::Eq, CompareOp::Ne] {
        let materialized = literal_compare_materializations(true, op);
        assert!(
            materialized.is_empty(),
            "`value {op:?} 3840` on a number is a bare fcmp of the literal's own \
             constant; no JS-value materialization crosses a boundary:\n{materialized:#?}"
        );
    }
}

#[test]
fn a_literal_compared_through_a_runtime_helper_is_materialized_at_that_boundary() {
    for op in [CompareOp::Lt, CompareOp::Eq] {
        let materialized = literal_compare_materializations(false, op);
        assert!(
            materialized
                .iter()
                .any(|record| record["materialization_reason"] == "runtime_api"),
            "`value {op:?} 3840` on an unknown value can reach a runtime compare \
             helper, so the literal's boxing records its runtime_api boundary:\n{materialized:#?}"
        );
    }
}

/// The versioned packed-f64 loop without the quiet-site facts. Its fast
/// clone is entered only when no call survived in its emitted blocks, and
/// that scan, not the length hoist's walker, is its proof: the clone is not
/// asked (#14537) and keeps its inline range store with the side exit. The
/// slow clone is an ordinary loop: without the facts' word on its sites the
/// hoist is refused and its condition reads `values.length` at every step.
fn assert_facts_less_packed_loop_keeps_the_fast_clone(ir: &str) {
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "the packed-f64 loop guard does not hang on the quiet-site facts:\n{ir}"
    );
    let body = ir
        .find("\nfor.packed_f64_fast.body.")
        .map(|at| &ir[at + 1..])
        .map(|rest| &rest[..rest.find("\n\n").unwrap_or(rest.len())])
        .unwrap_or_else(|| panic!("expected the packed-f64 fast body:\n{ir}"));
    assert!(
        body.contains("label %packed_f64_range_store.fast.")
            && body.contains("label %packed_f64_range_store.side_exit."),
        "the fast clone stores through the inline range store with its side exit:\n{body}\n\n{ir}"
    );
    let slow_cond = ir
        .find("\nfor.packed_f64_slow.cond.")
        .map(|at| &ir[at + 1..])
        .map(|rest| &rest[..rest.find("\n\n").unwrap_or(rest.len())])
        .unwrap_or_else(|| panic!("expected the packed-f64 slow condition:\n{ir}"));
    assert!(
        slow_cond.contains("label %plen."),
        "without the facts the slow clone reads its length at every step:\n{slow_cond}\n\n{ir}"
    );
}

#[test]
fn packed_f64_loop_store_update_without_quiet_facts_keeps_the_fast_clone() {
    let ir =
        compile_ir_for_module_with_opts(packed_f64_store_update_module(), empty_opts()).unwrap();
    assert_facts_less_packed_loop_keeps_the_fast_clone(&ir);
}

#[test]
fn packed_f64_loop_unary_math_store_without_quiet_facts_keeps_the_fast_clone() {
    let ir = compile_ir_for_module_with_opts(packed_f64_unary_math_store_module(), empty_opts())
        .unwrap();
    assert_facts_less_packed_loop_keeps_the_fast_clone(&ir);
}
