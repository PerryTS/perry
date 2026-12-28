use super::*;
use perry_hir::infer_expr_type;
use std::collections::{HashMap, HashSet};

#[test]
fn imported_native_constructor_proof_recovers_canonical_alias() {
    let aliased_sources = HashMap::from([("Sk".to_string(), "net".to_string())]);
    let aliased_names = HashMap::from([("Sk".to_string(), "Socket".to_string())]);
    assert!(is_imported_native_constructor_class(
        &aliased_sources,
        &aliased_names,
        "Socket"
    ));

    let direct_sources = HashMap::from([("Socket".to_string(), "node:net".to_string())]);
    assert!(is_imported_native_constructor_class(
        &direct_sources,
        &HashMap::new(),
        "Socket"
    ));
}

#[test]
fn imported_native_constructor_proof_rejects_non_native_or_non_class_imports() {
    let local_sources = HashMap::from([("Sk".to_string(), "./dep".to_string())]);
    let socket_alias = HashMap::from([("Sk".to_string(), "Socket".to_string())]);
    assert!(!is_imported_native_constructor_class(
        &local_sources,
        &socket_alias,
        "Socket"
    ));

    let net_sources = HashMap::from([("c".to_string(), "net".to_string())]);
    let function_alias = HashMap::from([("c".to_string(), "connect".to_string())]);
    assert!(!is_imported_native_constructor_class(
        &net_sources,
        &function_alias,
        "connect"
    ));

    let ambiguous_sources = HashMap::from([
        ("Sk".to_string(), "net".to_string()),
        ("LocalSocket".to_string(), "./dep".to_string()),
    ]);
    let ambiguous_aliases = HashMap::from([
        ("Sk".to_string(), "Socket".to_string()),
        ("LocalSocket".to_string(), "Socket".to_string()),
    ]);
    assert!(!is_imported_native_constructor_class(
        &ambiguous_sources,
        &ambiguous_aliases,
        "Socket"
    ));
}

#[test]
fn hir_inferred_refinable_type_reuses_codegen_local_types() {
    let mut local_types = HashMap::new();
    local_types.insert(7, HirType::String);

    assert_eq!(
        hir_inferred_refinable_type_from_locals(&local_types, &Expr::LocalGet(7)),
        Some(HirType::String)
    );
}

#[test]
fn hir_inferred_refinable_type_filters_escape_hatch_types() {
    let local_types = HashMap::new();

    assert_eq!(
        hir_inferred_refinable_type_from_locals(&local_types, &Expr::LocalGet(99)),
        None
    );
    assert_eq!(
        hir_inferred_refinable_type_from_locals(&local_types, &Expr::Undefined),
        None
    );
    assert_eq!(
        hir_inferred_refinable_type_from_locals(&local_types, &Expr::ProcessExit(None)),
        None
    );
}

#[test]
fn hir_inferred_refinable_type_keeps_path_to_namespaced_path_conservative() {
    let mut local_types = HashMap::new();
    local_types.insert(1, HirType::String);
    local_types.insert(2, HirType::Number);

    assert_eq!(
        hir_inferred_refinable_type_from_locals(
            &local_types,
            &Expr::PathToNamespacedPath(Box::new(Expr::LocalGet(1))),
        ),
        Some(HirType::String)
    );
    assert_eq!(
        hir_inferred_refinable_type_from_locals(
            &local_types,
            &Expr::PathToNamespacedPath(Box::new(Expr::LocalGet(2))),
        ),
        None
    );
}

#[test]
fn hir_inferred_static_type_provides_codegen_fallback_facts() {
    let mut local_types = HashMap::new();
    local_types.insert(1, HirType::Array(Box::new(HirType::String)));

    assert_eq!(
        hir_inferred_static_type_from_locals(&local_types, &Expr::ProcessArgv),
        Some(HirType::Array(Box::new(HirType::String)))
    );
    assert_eq!(
        hir_inferred_static_type_from_locals(
            &local_types,
            &Expr::New {
                byte_end: 0,
                class_name: "Array".to_string(),
                args: vec![Expr::Integer(4)],
                type_args: vec![],
                byte_offset: 0,
                cap_args_appended: 0,
            },
        ),
        Some(HirType::Array(Box::new(HirType::Any)))
    );
    assert_eq!(
        hir_inferred_static_type_from_locals(
            &local_types,
            &Expr::IndexGet {
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(Expr::Integer(0)),
            },
        ),
        Some(HirType::String)
    );
    assert_eq!(
        hir_inferred_static_type_from_locals(
            &local_types,
            &Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::Object(vec![(
                    "answer".to_string(),
                    Expr::Number(1.0)
                )])),
                property: "answer".to_string(),
            },
        ),
        Some(HirType::Number)
    );
    assert_eq!(
        hir_inferred_refinable_type_from_locals(
            &local_types,
            &Expr::MapNewFromArray(Box::new(Expr::Array(
                vec![Expr::Array(
                    vec![Expr::String("answer".to_string()), Expr::Number(1.0),],
                    None
                )],
                None
            ))),
        ),
        Some(HirType::Generic {
            base: "Map".to_string(),
            type_args: vec![HirType::String, HirType::Number]
        })
    );
}

#[test]
fn hir_inferred_types_reuse_imported_function_return_facts() {
    let local_types = HashMap::new();
    let reassigned_locals = HashSet::new();
    let imported_func_return_types = HashMap::from([("readName".to_string(), HirType::String)]);
    let classes = HashMap::new();
    let interfaces = HashMap::new();
    let class_stack = Vec::new();
    let enums = crate::EnumTable::default();
    let facts = CodegenTypeFacts {
        proven_local_types: &local_types,
        reassigned_locals: &reassigned_locals,
        imported_func_return_types: &imported_func_return_types,
        classes: &classes,
        interfaces: &interfaces,
        class_stack: &class_stack,
        in_static_member: false,
        enums: &enums,
    };
    let call = Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: "readName".to_string(),
            param_types: vec![],
            return_type: HirType::Any,
        }),
        args: vec![],
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    };

    assert_eq!(
        hir_inferred_refinable_type_from_facts(&facts, &call),
        Some(HirType::String)
    );
    assert_eq!(infer_expr_type(&call, &facts), HirType::String);
}

#[test]
fn codegen_type_facts_invalidate_reassigned_local_hints() {
    use perry_hir::HirTypeFacts as _;

    let local_types = HashMap::from([(7, HirType::String)]);
    let reassigned_locals = HashSet::from([7]);
    let imported_func_return_types = HashMap::new();
    let classes = HashMap::new();
    let interfaces = HashMap::new();
    let class_stack = Vec::new();
    let enums = crate::EnumTable::default();
    let facts = CodegenTypeFacts {
        proven_local_types: &local_types,
        reassigned_locals: &reassigned_locals,
        imported_func_return_types: &imported_func_return_types,
        classes: &classes,
        interfaces: &interfaces,
        class_stack: &class_stack,
        in_static_member: false,
        enums: &enums,
    };

    assert_eq!(facts.local_type(7), None);
}

#[test]
fn hir_inferred_types_reuse_codegen_contextual_class_facts() {
    let mut local_types = HashMap::new();
    local_types.insert(1, HirType::Named("Widget".to_string()));
    let imported_func_return_types = HashMap::new();
    let class_stack = vec!["Widget".to_string()];
    let interfaces = HashMap::new();
    let enums = crate::EnumTable::of([(
        ("Mode".to_string(), "Auto".to_string()),
        perry_hir::EnumValue::String("auto".to_string()),
    )]);
    let base = perry_hir::Class {
        id: 2,
        name: "Base".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: Vec::new(),
        constructor: None,
        methods: vec![perry_hir::Function {
            byte_offset: 0,
            id: 4,
            name: "baseScore".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: HirType::Number,
            body: Vec::new(),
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
        getters: vec![(
            "baseLabel".to_string(),
            perry_hir::Function {
                byte_offset: 0,
                id: 5,
                name: "get_baseLabel".to_string(),
                type_params: Vec::new(),
                params: Vec::new(),
                return_type: HirType::String,
                body: Vec::new(),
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
        )],
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        computed_members: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
        aliases: Vec::new(),
    };
    let widget = perry_hir::Class {
        id: 1,
        name: "Widget".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: Some("Base".to_string()),
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: vec![perry_hir::ClassField {
            byte_offset: 0,
            origin: perry_hir::ClassFieldOrigin::Definition,
            name: "label".to_string(),
            key_expr: None,
            ty: HirType::String,
            init: None,
            is_private: false,
            is_readonly: false,
            decorators: Vec::new(),
        }],
        constructor: None,
        methods: vec![perry_hir::Function {
            byte_offset: 0,
            id: 3,
            name: "score".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: HirType::Number,
            body: Vec::new(),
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
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        static_fields: vec![perry_hir::ClassField {
            byte_offset: 0,
            origin: perry_hir::ClassFieldOrigin::Definition,
            name: "count".to_string(),
            key_expr: None,
            ty: HirType::Number,
            init: None,
            is_private: false,
            is_readonly: false,
            decorators: Vec::new(),
        }],
        static_methods: vec![perry_hir::Function {
            byte_offset: 0,
            id: 2,
            name: "make".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: HirType::Named("Widget".to_string()),
            body: Vec::new(),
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
        computed_members: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
        aliases: Vec::new(),
    };
    let classes = HashMap::from([("Base".to_string(), &base), ("Widget".to_string(), &widget)]);
    let reassigned_locals = HashSet::new();
    let facts = CodegenTypeFacts {
        proven_local_types: &local_types,
        reassigned_locals: &reassigned_locals,
        imported_func_return_types: &imported_func_return_types,
        classes: &classes,
        interfaces: &interfaces,
        class_stack: &class_stack,
        in_static_member: false,
        enums: &enums,
    };

    assert_eq!(
        infer_expr_type(&Expr::This, &facts),
        HirType::Named("Widget".to_string())
    );
    // #9404: the SAME class stack in a STATIC body must NOT infer an instance
    // type. `this` there is the class constructor, and every consumer of this
    // answer goes on to prove instance facts (field slots, shape ids, direct
    // method dispatch) that are false for it. `Any` is the honest answer —
    // and it must stay `Any` rather than becoming `Named("Widget")` again,
    // because static members are inherited, so a static body's `this` can be
    // any subclass of the class named on the stack.
    let static_facts = CodegenTypeFacts {
        proven_local_types: &local_types,
        reassigned_locals: &reassigned_locals,
        imported_func_return_types: &imported_func_return_types,
        classes: &classes,
        interfaces: &interfaces,
        class_stack: &class_stack,
        in_static_member: true,
        enums: &enums,
    };
    assert_eq!(infer_expr_type(&Expr::This, &static_facts), HirType::Any);
    assert_eq!(
        infer_expr_type(
            &Expr::EnumMember {
                enum_name: "Mode".to_string(),
                member_name: "Auto".to_string(),
            },
            &facts,
        ),
        HirType::String
    );
    assert_eq!(
        infer_expr_type(
            &Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::LocalGet(1)),
                property: "label".to_string(),
            },
            &facts,
        ),
        HirType::String
    );
    assert_eq!(
        infer_expr_type(
            &Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: 0,
                    object: Box::new(Expr::LocalGet(1)),
                    property: "score".to_string(),
                }),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            },
            &facts,
        ),
        HirType::Number
    );
    assert_eq!(
        infer_expr_type(
            &Expr::SuperMethodCall {
                method: "baseScore".to_string(),
                args: Vec::new(),
            },
            &facts,
        ),
        HirType::Number
    );
    assert_eq!(
        infer_expr_type(
            &Expr::SuperPropertyGet {
                property: "baseLabel".to_string(),
            },
            &facts,
        ),
        HirType::String
    );
    assert_eq!(
        infer_expr_type(
            &Expr::SuperPropertyGet {
                property: "baseScore".to_string(),
            },
            &facts,
        ),
        HirType::Function(perry_hir::types::FunctionType {
            params: Vec::new(),
            return_type: Box::new(HirType::Number),
            is_async: false,
            is_generator: false,
        })
    );
    assert_eq!(
        infer_expr_type(
            &Expr::StaticFieldGet {
                class_name: "Widget".to_string(),
                field_name: "count".to_string(),
            },
            &facts,
        ),
        HirType::Number
    );
    assert_eq!(
        infer_expr_type(
            &Expr::StaticMethodCall {
                byte_offset: 0,
                callee_text: None,
                class_name: "Widget".to_string(),
                method_name: "make".to_string(),
                args: Vec::new(),
            },
            &facts,
        ),
        HirType::Named("Widget".to_string())
    );
}

#[test]
fn function_return_type_is_conservative() {
    // Documents the deliberate `None`: codegen doesn't thread a local
    // function-return-type map, so direct `FuncRef` calls infer `Any` rather
    // than a declared type. If this is ever wired in, this test should be
    // updated alongside it.
    use perry_hir::HirTypeFacts as _;
    let local_types = HashMap::new();
    let reassigned_locals = HashSet::new();
    let imported_func_return_types = HashMap::new();
    let classes = HashMap::new();
    let interfaces = HashMap::new();
    let class_stack = Vec::new();
    let enums = crate::EnumTable::default();
    let facts = CodegenTypeFacts {
        proven_local_types: &local_types,
        reassigned_locals: &reassigned_locals,
        imported_func_return_types: &imported_func_return_types,
        classes: &classes,
        interfaces: &interfaces,
        class_stack: &class_stack,
        in_static_member: false,
        enums: &enums,
    };
    assert_eq!(facts.function_return_type(0), None);
}

#[test]
fn tuple_index_literal_only_accepts_nonneg_integers() {
    assert_eq!(tuple_index_literal(&Expr::Integer(2)), Some(2));
    assert_eq!(tuple_index_literal(&Expr::Number(1.0)), Some(1));
    // Negative, fractional, or non-literal indices aren't statically known.
    assert_eq!(tuple_index_literal(&Expr::Integer(-1)), None);
    assert_eq!(tuple_index_literal(&Expr::Number(1.5)), None);
    assert_eq!(tuple_index_literal(&Expr::LocalGet(0)), None);
}
