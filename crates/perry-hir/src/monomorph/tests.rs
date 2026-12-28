use super::*;
use crate::types::TypeParam;

#[test]
fn test_mangle_type() {
    assert_eq!(mangle_type(&Type::Number), "num");
    assert_eq!(mangle_type(&Type::String), "str");
    assert_eq!(mangle_type(&Type::Array(Box::new(Type::Number))), "arr_num");
}

#[test]
fn test_generate_specialized_name() {
    assert_eq!(
        generate_specialized_name("identity", &[Type::Number]),
        "identity$num"
    );
    assert_eq!(
        generate_specialized_name("pair", &[Type::Number, Type::String]),
        "pair$num_str"
    );
}

#[test]
fn test_substitute_type() {
    let mut subs = HashMap::new();
    subs.insert("T".to_string(), Type::Number);

    assert_eq!(
        substitute_type(&Type::TypeVar("T".to_string()), &subs),
        Type::Number
    );
    assert_eq!(
        substitute_type(
            &Type::Array(Box::new(Type::TypeVar("T".to_string()))),
            &subs
        ),
        Type::Array(Box::new(Type::Number))
    );
}

#[test]
fn test_monomorphize_substitutes_pod_layout_type_vars() {
    let type_var_t = Type::TypeVar("T".to_string());
    let packet_ty = Type::Named("Packet".to_string());
    let layout_func = Function {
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
        body: vec![
            Stmt::Expr(Expr::PodLayoutSizeOf {
                ty: type_var_t.clone(),
            }),
            Stmt::Expr(Expr::PodLayoutAlignOf {
                ty: type_var_t.clone(),
            }),
            Stmt::Return(
                Some(Expr::PodLayoutOffsetOf {
                    ty: type_var_t,
                    field_path: vec!["payload".to_string()],
                }),
                0,
            ),
        ],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    };

    let mut module = Module::new("test");
    module.functions.push(layout_func);
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![],
        type_args: vec![packet_ty.clone()],
        byte_offset: 0,
        callee_text: None,
    }));

    monomorphize_module(&mut module);

    let specialized = module
        .functions
        .iter()
        .find(|f| f.name == "layout$Packet")
        .expect("Specialized function layout$Packet should exist");

    assert!(matches!(
        &specialized.body[0],
        Stmt::Expr(Expr::PodLayoutSizeOf { ty }) if ty == &packet_ty
    ));
    assert!(matches!(
        &specialized.body[1],
        Stmt::Expr(Expr::PodLayoutAlignOf { ty }) if ty == &packet_ty
    ));
    assert!(matches!(
        &specialized.body[2],
        Stmt::Return(Some(Expr::PodLayoutOffsetOf { ty, field_path }), _)
            if ty == &packet_ty && field_path == &vec!["payload".to_string()]
    ));
}

#[test]
fn test_monomorphize_substitutes_native_pod_view_type_vars() {
    let packet_ty = Type::Named("Packet".to_string());
    let generic_view_ty = Type::Generic {
        base: "PerryPodView".to_string(),
        type_args: vec![Type::TypeVar("T".to_string())],
    };
    let concrete_view_ty = Type::Generic {
        base: "PerryPodView".to_string(),
        type_args: vec![packet_ty.clone()],
    };
    let view_func = Function {
        byte_offset: 0,
        id: 1,
        name: "view".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![Param {
            byte_offset: 0,
            id: 0,
            name: "arena".to_string(),
            ty: Type::Named("NativeArena".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: generic_view_ty.clone(),
        body: vec![Stmt::Return(
            Some(Expr::NativePodView {
                owner: Box::new(Expr::LocalGet(0)),
                byte_offset: Box::new(Expr::Integer(0)),
                count: Box::new(Expr::Integer(1)),
                view_type: Some(generic_view_ty),
            }),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    };

    let mut module = Module::new("test");
    module.functions.push(view_func);
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::NativeArenaAlloc(Box::new(Expr::Integer(64)))],
        type_args: vec![packet_ty],
        byte_offset: 0,
        callee_text: None,
    }));

    monomorphize_module(&mut module);

    let specialized = module
        .functions
        .iter()
        .find(|f| f.name == "view$Packet")
        .expect("Specialized function view$Packet should exist");

    assert_eq!(specialized.return_type, concrete_view_ty);
    assert!(matches!(
        &specialized.body[0],
        Stmt::Return(Some(Expr::NativePodView { view_type, .. }), _)
            if view_type.as_ref() == Some(&concrete_view_ty)
    ));
}

#[test]
fn test_monomorphize_generic_function() {
    // Create a generic identity function: function identity<T>(x: T): T { return x; }
    let identity_func = Function {
        byte_offset: 0,
        id: 1,
        name: "identity".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![Param {
            byte_offset: 0,
            id: 0,
            name: "x".to_string(),
            ty: Type::TypeVar("T".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::TypeVar("T".to_string()),
        body: vec![Stmt::Return(Some(Expr::LocalGet(0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    };

    // Create a module with the generic function and a call to it with type args
    let mut module = Module::new("test");
    module.functions.push(identity_func);

    // Add init code that calls identity<number>(42)
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::Number(42.0)],
        type_args: vec![Type::Number],
        byte_offset: 0,
        callee_text: None,
    }));

    // Run monomorphization
    monomorphize_module(&mut module);

    // Verify that a specialized function was created
    assert_eq!(
        module.functions.len(),
        2,
        "Should have original + specialized function"
    );

    // Find the specialized function
    let specialized = module
        .functions
        .iter()
        .find(|f| f.name == "identity$num")
        .expect("Specialized function identity$num should exist");

    // Verify the specialized function has correct types
    assert!(
        specialized.type_params.is_empty(),
        "Specialized function should have no type params"
    );
    assert_eq!(
        specialized.params[0].ty,
        Type::Number,
        "Param should be Number"
    );
    assert_eq!(
        specialized.return_type,
        Type::Number,
        "Return type should be Number"
    );
}

#[test]
fn test_monomorphize_updates_call_sites() {
    // Create a generic function
    let identity_func = Function {
        byte_offset: 0,
        id: 1,
        name: "identity".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![Param {
            byte_offset: 0,
            id: 0,
            name: "x".to_string(),
            ty: Type::TypeVar("T".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::TypeVar("T".to_string()),
        body: vec![Stmt::Return(Some(Expr::LocalGet(0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    };

    let mut module = Module::new("test");
    module.functions.push(identity_func);

    // Add call to identity<string>("hello")
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::String("hello".to_string())],
        type_args: vec![Type::String],
        byte_offset: 0,
        callee_text: None,
    }));

    // Run monomorphization
    monomorphize_module(&mut module);

    // Check that the call site was updated to use the specialized function
    if let Stmt::Expr(Expr::Call {
        callee, type_args, ..
    }) = &module.init[0]
    {
        if let Expr::FuncRef(func_id) = callee.as_ref() {
            // The call should now reference the specialized function (id >= 1000)
            assert!(
                *func_id >= 1000,
                "Call should reference specialized function, got id {}",
                func_id
            );
            // Type args should be cleared
            assert!(
                type_args.is_empty(),
                "Type args should be cleared after monomorphization"
            );
        } else {
            panic!("Expected FuncRef callee");
        }
    } else {
        panic!("Expected Call expression");
    }
}

#[test]
fn test_monomorphize_instantiates_generic_calls_inside_native_method_calls() {
    // Create a generic function
    let identity_func = Function {
        byte_offset: 0,
        id: 1,
        name: "identity".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![Param {
            byte_offset: 0,
            id: 0,
            name: "x".to_string(),
            ty: Type::TypeVar("T".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::TypeVar("T".to_string()),
        body: vec![Stmt::Return(Some(Expr::LocalGet(0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    };

    let mut module = Module::new("test");
    module.functions.push(identity_func);

    // Add call to identity<string>("hello")
    // The generic call is only reachable as the argument of a native method call.
    module.init.push(Stmt::Expr(Expr::NativeMethodCall {
        byte_offset: 0,
        module: "console".to_string(),
        class_name: None,
        object: None,
        method: "log".to_string(),
        args: vec![Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![Expr::String("hello".to_string())],
            type_args: vec![Type::String],
            byte_offset: 0,
            callee_text: None,
        }],
    }));

    // Run monomorphization
    monomorphize_module(&mut module);

    // The nested call must reference a specialized function and carry no type args.
    let Stmt::Expr(Expr::NativeMethodCall { args, .. }) = &module.init[0] else {
        panic!("Expected NativeMethodCall");
    };
    let Expr::Call {
        callee, type_args, ..
    } = &args[0]
    else {
        panic!("Expected Call argument");
    };
    let Expr::FuncRef(func_id) = callee.as_ref() else {
        panic!("Expected FuncRef callee");
    };
    assert!(
        *func_id >= 1000,
        "nested call must reference the specialized function, got id {}",
        func_id
    );
    assert!(
        type_args.is_empty(),
        "type args are cleared after monomorphization"
    );
}

#[test]
fn test_monomorphize_updates_native_memory_copy_operand_generic_calls() {
    let packet_ty = Type::Named("Packet".to_string());
    let mut module = Module::new("test");
    module.functions.push(generic_view_function(1, "makeView"));
    module.functions.push(generic_view_function(2, "other"));

    module.init.push(Stmt::Expr(Expr::NativeMemoryCopy {
        dst: Box::new(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![],
            type_args: vec![packet_ty.clone()],
            byte_offset: 0,
            callee_text: None,
        }),
        src: Box::new(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(2)),
            args: vec![],
            type_args: vec![packet_ty],
            byte_offset: 0,
            callee_text: None,
        }),
    }));

    monomorphize_module(&mut module);

    assert!(module.functions.iter().any(|f| f.name == "makeView$Packet"));
    assert!(module.functions.iter().any(|f| f.name == "other$Packet"));

    let Stmt::Expr(Expr::NativeMemoryCopy { dst, src }) = &module.init[0] else {
        panic!("Expected NativeMemory.copy expression");
    };

    assert_specialized_call(dst, &module, "makeView$Packet");
    assert_specialized_call(src, &module, "other$Packet");
}

#[test]
fn test_monomorphize_updates_native_memory_fill_u32_operand_generic_calls() {
    let packet_ty = Type::Named("Packet".to_string());
    let mut module = Module::new("test");
    module.functions.push(generic_view_function(1, "makeView"));
    module.functions.push(generic_number_function(2, "value"));

    module.init.push(Stmt::Expr(Expr::NativeMemoryFillU32 {
        view: Box::new(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![],
            type_args: vec![packet_ty.clone()],
            byte_offset: 0,
            callee_text: None,
        }),
        value: Box::new(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(2)),
            args: vec![],
            type_args: vec![packet_ty],
            byte_offset: 0,
            callee_text: None,
        }),
    }));

    monomorphize_module(&mut module);

    assert!(module.functions.iter().any(|f| f.name == "makeView$Packet"));
    assert!(module.functions.iter().any(|f| f.name == "value$Packet"));

    let Stmt::Expr(Expr::NativeMemoryFillU32 { view, value }) = &module.init[0] else {
        panic!("Expected NativeMemory.fillU32 expression");
    };

    assert_specialized_call(view, &module, "makeView$Packet");
    assert_specialized_call(value, &module, "value$Packet");
}

#[test]
fn test_monomorphize_updates_native_arena_alloc_size_generic_call() {
    let packet_ty = Type::Named("Packet".to_string());
    let mut module = Module::new("test");
    module
        .functions
        .push(generic_number_function(1, "byteLength"));

    module
        .init
        .push(Stmt::Expr(Expr::NativeArenaAlloc(Box::new(generic_call(
            1, &packet_ty,
        )))));

    monomorphize_module(&mut module);

    assert!(
        module
            .functions
            .iter()
            .any(|f| f.name == "byteLength$Packet")
    );

    let Stmt::Expr(Expr::NativeArenaAlloc(size)) = &module.init[0] else {
        panic!("Expected NativeArena.alloc expression");
    };
    assert_specialized_call(size, &module, "byteLength$Packet");
}

#[test]
fn test_monomorphize_updates_native_arena_view_operand_generic_calls() {
    let packet_ty = Type::Named("Packet".to_string());
    let mut module = Module::new("test");
    module
        .functions
        .push(generic_arena_function(1, "makeArena"));
    module.functions.push(generic_number_function(2, "offset"));
    module.functions.push(generic_number_function(3, "length"));

    module.init.push(Stmt::Expr(Expr::NativeArenaView {
        owner: Box::new(generic_call(1, &packet_ty)),
        kind: 1,
        byte_offset: Box::new(generic_call(2, &packet_ty)),
        length: Box::new(generic_call(3, &packet_ty)),
    }));

    monomorphize_module(&mut module);

    assert!(
        module
            .functions
            .iter()
            .any(|f| f.name == "makeArena$Packet")
    );
    assert!(module.functions.iter().any(|f| f.name == "offset$Packet"));
    assert!(module.functions.iter().any(|f| f.name == "length$Packet"));

    let Stmt::Expr(Expr::NativeArenaView {
        owner,
        byte_offset,
        length,
        ..
    }) = &module.init[0]
    else {
        panic!("Expected NativeArena.view expression");
    };

    assert_specialized_call(owner, &module, "makeArena$Packet");
    assert_specialized_call(byte_offset, &module, "offset$Packet");
    assert_specialized_call(length, &module, "length$Packet");
}

#[test]
fn test_monomorphize_updates_native_pod_view_operand_generic_calls() {
    let packet_ty = Type::Named("Packet".to_string());
    let mut module = Module::new("test");
    module
        .functions
        .push(generic_arena_function(1, "makeArena"));
    module.functions.push(generic_number_function(2, "offset"));
    module.functions.push(generic_number_function(3, "count"));

    module.init.push(Stmt::Expr(Expr::NativePodView {
        owner: Box::new(generic_call(1, &packet_ty)),
        byte_offset: Box::new(generic_call(2, &packet_ty)),
        count: Box::new(generic_call(3, &packet_ty)),
        view_type: Some(Type::Generic {
            base: "PerryPodView".to_string(),
            type_args: vec![packet_ty.clone()],
        }),
    }));

    monomorphize_module(&mut module);

    assert!(
        module
            .functions
            .iter()
            .any(|f| f.name == "makeArena$Packet")
    );
    assert!(module.functions.iter().any(|f| f.name == "offset$Packet"));
    assert!(module.functions.iter().any(|f| f.name == "count$Packet"));

    let Stmt::Expr(Expr::NativePodView {
        owner,
        byte_offset,
        count,
        ..
    }) = &module.init[0]
    else {
        panic!("Expected NativeArena.podView expression");
    };

    assert_specialized_call(owner, &module, "makeArena$Packet");
    assert_specialized_call(byte_offset, &module, "offset$Packet");
    assert_specialized_call(count, &module, "count$Packet");
}

#[test]
fn test_monomorphize_updates_native_arena_dispose_owner_generic_call() {
    let packet_ty = Type::Named("Packet".to_string());
    let mut module = Module::new("test");
    module
        .functions
        .push(generic_arena_function(1, "makeArena"));

    module
        .init
        .push(Stmt::Expr(Expr::NativeArenaDispose(Box::new(
            generic_call(1, &packet_ty),
        ))));

    monomorphize_module(&mut module);

    assert!(
        module
            .functions
            .iter()
            .any(|f| f.name == "makeArena$Packet")
    );

    let Stmt::Expr(Expr::NativeArenaDispose(owner)) = &module.init[0] else {
        panic!("Expected NativeArena.dispose expression");
    };
    assert_specialized_call(owner, &module, "makeArena$Packet");
}

#[test]
fn test_type_inference_from_arguments() {
    // Create a generic identity function: function identity<T>(x: T): T { return x; }
    let identity_func = Function {
        byte_offset: 0,
        id: 1,
        name: "identity".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![Param {
            byte_offset: 0,
            id: 0,
            name: "x".to_string(),
            ty: Type::TypeVar("T".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::TypeVar("T".to_string()),
        body: vec![Stmt::Return(Some(Expr::LocalGet(0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    };

    let mut module = Module::new("test");
    module.functions.push(identity_func);

    // Add call to identity(42) WITHOUT explicit type args - should infer number
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::Number(42.0)],
        type_args: vec![], // Empty - should be inferred!
        byte_offset: 0,
        callee_text: None,
    }));

    // Run monomorphization
    monomorphize_module(&mut module);

    // Verify that a specialized function was created even without explicit type args
    assert_eq!(
        module.functions.len(),
        2,
        "Should have original + specialized function"
    );

    // Find the specialized function
    let specialized = module
        .functions
        .iter()
        .find(|f| f.name == "identity$num")
        .expect("Specialized function identity$num should exist (inferred from Number argument)");

    // Verify the specialized function has correct types
    assert!(
        specialized.type_params.is_empty(),
        "Specialized function should have no type params"
    );
    assert_eq!(
        specialized.params[0].ty,
        Type::Number,
        "Param should be Number"
    );
    assert_eq!(
        specialized.return_type,
        Type::Number,
        "Return type should be Number"
    );

    // Check that the call site was updated to use the specialized function
    if let Stmt::Expr(Expr::Call {
        callee, type_args, ..
    }) = &module.init[0]
    {
        if let Expr::FuncRef(func_id) = callee.as_ref() {
            // The call should now reference the specialized function (id >= 1000)
            assert!(
                *func_id >= 1000,
                "Call should reference specialized function, got id {}",
                func_id
            );
            // Type args should remain empty
            assert!(type_args.is_empty(), "Type args should be empty");
        } else {
            panic!("Expected FuncRef callee");
        }
    } else {
        panic!("Expected Call expression");
    }
}

#[test]
fn test_type_inference_string() {
    // Create a generic identity function
    let identity_func = Function {
        byte_offset: 0,
        id: 1,
        name: "identity".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![Param {
            byte_offset: 0,
            id: 0,
            name: "x".to_string(),
            ty: Type::TypeVar("T".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::TypeVar("T".to_string()),
        body: vec![Stmt::Return(Some(Expr::LocalGet(0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    };

    let mut module = Module::new("test");
    module.functions.push(identity_func);

    // Add call to identity("hello") WITHOUT explicit type args - should infer string
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::String("hello".to_string())],
        type_args: vec![], // Empty - should be inferred!
        byte_offset: 0,
        callee_text: None,
    }));

    // Run monomorphization
    monomorphize_module(&mut module);

    // Find the specialized function
    let specialized = module
        .functions
        .iter()
        .find(|f| f.name == "identity$str")
        .expect("Specialized function identity$str should exist (inferred from String argument)");

    // Verify the specialized function has correct types
    assert_eq!(
        specialized.params[0].ty,
        Type::String,
        "Param should be String"
    );
    assert_eq!(
        specialized.return_type,
        Type::String,
        "Return type should be String"
    );
}

#[test]
fn test_type_inference_rest_type_var_binds_tuple() {
    let collect_func = Function {
        byte_offset: 0,
        id: 1,
        name: "collect".to_string(),
        type_params: vec![TypeParam {
            name: "Params".to_string(),
            constraint: Some(Box::new(Type::Generic {
                base: "ReadonlyArray".to_string(),
                type_args: vec![Type::String],
            })),
            default: None,
        }],
        params: vec![Param {
            byte_offset: 0,
            id: 0,
            name: "params".to_string(),
            ty: Type::TypeVar("Params".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: true,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::TypeVar("Params".to_string()),
        body: vec![Stmt::Return(Some(Expr::LocalGet(0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    };

    let mut module = Module::new("test");
    module.functions.push(collect_func);
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![
            Expr::String("a".to_string()),
            Expr::String("b".to_string()),
            Expr::String("c".to_string()),
        ],
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    }));

    monomorphize_module(&mut module);

    let specialized = module
        .functions
        .iter()
        .find(|f| f.name == "collect$tup_str_str_str")
        .expect("rest type variable should specialize as the trailing tuple");

    assert!(specialized.params[0].is_rest);
    assert_eq!(
        specialized.params[0].ty,
        Type::Tuple(vec![Type::String, Type::String, Type::String])
    );
}

#[test]
fn test_type_inference_rest_array_binds_element_type() {
    let collect_func = Function {
        byte_offset: 0,
        id: 1,
        name: "collect".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![Param {
            byte_offset: 0,
            id: 0,
            name: "items".to_string(),
            ty: Type::Array(Box::new(Type::TypeVar("T".to_string()))),
            default: None,
            decorators: Vec::new(),
            is_rest: true,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Array(Box::new(Type::TypeVar("T".to_string()))),
        body: vec![Stmt::Return(Some(Expr::LocalGet(0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    };

    let mut module = Module::new("test");
    module.functions.push(collect_func);
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::String("a".to_string()), Expr::String("b".to_string())],
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    }));

    monomorphize_module(&mut module);

    let specialized = module
        .functions
        .iter()
        .find(|f| f.name == "collect$str")
        .expect("rest array should specialize by element type");

    assert!(specialized.params[0].is_rest);
    assert_eq!(
        specialized.params[0].ty,
        Type::Array(Box::new(Type::String))
    );
}

fn generic_view_function(id: FuncId, name: &str) -> Function {
    let view_ty = Type::Generic {
        base: "PerryPodView".to_string(),
        type_args: vec![Type::TypeVar("T".to_string())],
    };

    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![],
        return_type: view_ty.clone(),
        body: vec![Stmt::Return(
            Some(Expr::NativePodView {
                owner: Box::new(Expr::NativeArenaAlloc(Box::new(Expr::Integer(64)))),
                byte_offset: Box::new(Expr::Integer(0)),
                count: Box::new(Expr::Integer(1)),
                view_type: Some(view_ty),
            }),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    }
}

fn generic_number_function(id: FuncId, name: &str) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![],
        return_type: Type::Number,
        body: vec![Stmt::Return(Some(Expr::Number(1.0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    }
}

fn generic_arena_function(id: FuncId, name: &str) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![],
        return_type: Type::Named("NativeArena".to_string()),
        body: vec![Stmt::Return(
            Some(Expr::NativeArenaAlloc(Box::new(Expr::Integer(64)))),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
    }
}

fn generic_call(func_id: FuncId, ty: &Type) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(func_id)),
        args: vec![],
        type_args: vec![ty.clone()],
        byte_offset: 0,
        callee_text: None,
    }
}

fn assert_specialized_call(expr: &Expr, module: &Module, expected_name: &str) {
    let Expr::Call {
        callee, type_args, ..
    } = expr
    else {
        panic!("Expected Call expression");
    };

    let Expr::FuncRef(func_id) = callee.as_ref() else {
        panic!("Expected FuncRef callee");
    };

    let func = module
        .functions
        .iter()
        .find(|f| f.id == *func_id)
        .expect("Call should reference an existing function");

    assert_eq!(func.name, expected_name);
    assert!(
        type_args.is_empty(),
        "Type args should be cleared after monomorphization"
    );
}

/// #7632: a monomorphized class must report the GENERIC's name to user code.
///
/// `new Gen<number>()` constructs `Gen$num` (`generate_specialized_name`), and
/// the instance carries that class's id — so `instance.constructor.name` said
/// `Gen$num` where node says `Gen`. TypeScript erases type arguments; the
/// mangling is Perry's business and must not reach a user-visible name.
///
/// The fix registers the origin's display name against the specialization's
/// class id, which `codegen/string_pool.rs` already prefers over the
/// registration key when emitting named-class constants (the #5592 mechanism).
///
/// Unit, not just gap: the gap suite is tag-gated, so a regression there sits
/// red for days (#5960). This runs on every PR.
#[test]
fn a_specialized_class_reports_the_generics_display_name() {
    let mut module = Module::new("test");
    module.classes.push(generic_class(1, "Gen"));
    module.init.push(Stmt::Expr(Expr::New {
        byte_end: 0,
        class_name: "Gen".to_string(),
        args: vec![],
        type_args: vec![Type::Number],
        byte_offset: 0,
        cap_args_appended: 0,
    }));

    monomorphize_module(&mut module);

    let specialized = module
        .classes
        .iter()
        .find(|c| c.name == "Gen$num")
        .expect("`new Gen<number>()` must produce a `Gen$num` specialization");
    assert_eq!(
        specialized.specialized_from.as_deref(),
        Some("Gen"),
        "#7575's origin edge is the precondition for the display name"
    );
    assert_eq!(
        module
            .class_display_names
            .get(&specialized.id)
            .map(String::as_str),
        Some("Gen"),
        "the specialization must present the GENERIC's name to user code — \
         reporting `Gen$num` leaks the mangling into `constructor.name`, \
         `TypeError` text and stack frames"
    );
    // The generic itself is untouched: it never needed a display-name entry,
    // and adding one for it would change nothing but could mask a regression
    // in which the specialization's entry is written against the wrong id.
    assert_eq!(
        module.class_display_names.get(&1),
        None,
        "only the specialization gets an entry"
    );
}

/// #10484: a constructor that reads `arguments` must see the call site's own
/// argument count, so the default-fill pass may not pad its `new` sites.
#[test]
fn fill_defaults_skips_constructors_that_read_arguments() {
    fn class_with_ctor(name: &str, id: u32, reads_arguments: bool) -> Class {
        let mut params = vec![
            Param {
                byte_offset: 0,
                id: 1,
                name: "p".to_string(),
                ty: Type::Any,
                default: None,
                decorators: Vec::new(),
                is_rest: false,
                optional: false,
                arguments_object: None,
            },
            Param {
                byte_offset: 0,
                id: 2,
                name: "q".to_string(),
                ty: Type::Any,
                default: None,
                decorators: Vec::new(),
                is_rest: false,
                optional: false,
                arguments_object: None,
            },
        ];
        if reads_arguments {
            params.push(Param {
                byte_offset: 0,
                id: 3,
                name: "arguments".to_string(),
                ty: Type::Any,
                default: None,
                decorators: Vec::new(),
                is_rest: true,
                optional: false,
                arguments_object: Some(crate::ArgumentsObjectMeta {
                    strict: true,
                    simple_parameters: false,
                    mapped_parameter_ids: Vec::new(),
                    restricted_callee: true,
                }),
            });
        }
        Class {
            id,
            name: name.to_string(),
            type_params: Vec::new(),
            extends: None,
            extends_name: None,
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields: Vec::new(),
            constructor: Some(Function {
                byte_offset: 0,
                id: 100 + id,
                name: format!("{}_constructor", name),
                type_params: Vec::new(),
                params,
                return_type: Type::Void,
                body: Vec::new(),
                is_async: false,
                is_generator: false,
                is_strict: true,
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
                is_exported: false,
                captures: Vec::new(),
                decorators: Vec::new(),
            }),
            methods: Vec::new(),
            getters: Vec::new(),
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
        }
    }

    let mut module = Module::new("test");
    module.classes.push(class_with_ctor("Plain", 1, false));
    module.classes.push(class_with_ctor("Args", 2, true));
    for class_name in ["Plain", "Args"] {
        module.init.push(Stmt::Expr(Expr::New {
            byte_end: 0,
            class_name: class_name.to_string(),
            args: vec![Expr::String("x".to_string())],
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        }));
    }

    super::fill_default_arguments(&mut module);

    let arg_counts: Vec<usize> = module
        .init
        .iter()
        .map(|stmt| match stmt {
            Stmt::Expr(Expr::New { args, .. }) => args.len(),
            other => panic!("unexpected statement {:?}", other),
        })
        .collect();
    assert_eq!(
        arg_counts,
        vec![2, 1],
        "the plain constructor keeps its `undefined` padding; the one reading \
         `arguments` must observe exactly the argument the call site passed"
    );
}

/// #11229: a capturing class's `new` site appends its captured values after
/// the user arguments (`cap_args_appended`). When the call passes fewer
/// arguments than the constructor declares, the default-fill padding must go
/// BETWEEN the user args and those captures, and the synthesized
/// `__perry_cap_*` params never count toward the fill boundary.
#[test]
fn fill_defaults_pads_before_appended_class_captures() {
    let source = r#"
        function outer() {
            const K = { tag: "K" };
            class Doc {
                constructor(bson, offset = 0, isArray = false, elements) {
                    this.bson = bson; this.offset = offset; this.isArray = isArray;
                    this.elements = elements ?? [K.tag];
                }
                child(o) { return new Doc(this.bson, o); }
            }
            return Doc;
        }
    "#;
    let parsed = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    let mut module = crate::lower_module(&parsed, "t", "t.ts").expect("source lowers");
    crate::monomorph::monomorphize_module(&mut module);
    let doc = module
        .classes
        .iter()
        .find(|class| class.name == "Doc")
        .expect("Doc is lowered");
    let ctor_caps = doc
        .constructor
        .as_ref()
        .expect("Doc has a constructor")
        .params
        .iter()
        .filter(|p| crate::cap_fields::is_cap_field_name(&p.name))
        .count();
    assert!(ctor_caps > 0, "Doc must be a capturing class for this test");
    let child = doc
        .methods
        .iter()
        .find(|m| m.name == "child")
        .expect("child method");
    let mut found = None;
    fn find_new<'a>(stmts: &'a [Stmt], out: &mut Option<(&'a Vec<Expr>, u32)>) {
        // #11759 (c′): `outer` may run more than once, so `new Doc(...)` is
        // the static construction guarded on Doc's first evaluation
        // (recorded on the instance in a guarded class environment).
        fn construct<'a>(e: &'a Expr) -> Option<&'a Expr> {
            match e {
                Expr::Conditional {
                    condition,
                    then_expr,
                    ..
                } if matches!(condition.as_ref(), Expr::ClassIsFirstEvaluation { .. }) => {
                    construct(then_expr)
                }
                Expr::ClassEnvStamp { instance, .. } => construct(instance),
                Expr::New { .. } => Some(e),
                _ => None,
            }
        }
        for stmt in stmts {
            if let Stmt::Return(Some(ret), _) = stmt {
                if let Some(Expr::New {
                    class_name,
                    args,
                    cap_args_appended,
                    ..
                }) = construct(ret)
                {
                    if class_name == "Doc" {
                        *out = Some((args, *cap_args_appended));
                    }
                }
            }
        }
    }
    find_new(&child.body, &mut found);
    let (args, caps) = found.expect("child returns `new Doc(...)`");
    let caps = caps as usize;
    assert_eq!(caps, ctor_caps, "every capture is appended at the new site");
    assert_eq!(
        args.len(),
        4 + caps,
        "two user args, padded to the four user params, then the captures: {args:?}"
    );
    assert!(
        matches!(args[2], Expr::Undefined) && matches!(args[3], Expr::Undefined),
        "the padding must fill the omitted USER params: {args:?}"
    );
    assert!(
        args[4..].iter().all(|a| !matches!(a, Expr::Undefined)),
        "the trailing capture args must be the captured values, not padding: {args:?}"
    );
}

fn generic_class(id: u32, name: &str) -> Class {
    Class {
        id,
        name: name.to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: vec![],
        constructor: None,
        methods: vec![],
        getters: vec![],
        setters: vec![],
        static_accessor_names: vec![],
        static_accessor_fn_ids: vec![],
        static_fields: vec![],
        static_methods: vec![],
        computed_members: vec![],
        decorators: vec![],
        is_exported: false,
        aliases: vec![],
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

#[test]
fn specializations_do_not_reuse_other_modules_class_or_literal_ids() {
    let mut first = Module::new("first");
    first.classes.push(generic_class(1, "First"));
    let mut second = Module::new("second");
    second.classes.push(generic_class(2, "Second"));
    let mut literal = generic_class(1001, "__AnonShape_1001");
    literal.type_params.clear();
    second.classes.push(literal);
    let mut third = Module::new("third");
    let mut last_literal = generic_class(1100, "__AnonShape_1100");
    last_literal.type_params.clear();
    third.classes.push(last_literal);

    for (module, name) in [(&mut first, "First"), (&mut second, "Second")] {
        for ty in [Type::Number, Type::String] {
            module.init.push(Stmt::Expr(Expr::New {
                byte_end: 0,
                class_name: name.to_string(),
                args: vec![],
                type_args: vec![ty],
                byte_offset: 0,
                cap_args_appended: 0,
            }));
        }
    }
    monomorphize_modules([&mut first, &mut second, &mut third]);

    let mut ids = HashSet::new();
    let mut specializations = 0;
    for module in [&first, &second, &third] {
        for class in &module.classes {
            assert!(ids.insert(class.id), "duplicate class ID {}", class.id);
            if let Some(origin) = &class.specialized_from {
                specializations += 1;
                assert!(class.id > 1100, "specialization overlaps lowered IDs");
                assert_eq!(module.class_display_names.get(&class.id), Some(origin));
            }
        }
    }
    assert_eq!(specializations, 4);
    assert_eq!(ids.len(), 8);
}

/// A monomorphized clone is a copy of its generic body, so every property
/// read in it keeps the source offset of the read it copies. The facts are
/// keyed by that offset and join all copies of a site: a zeroed offset made
/// every clone site unprovable, so `JSON.parse` in `readJson$Config` kept the
/// generic `globalThis.JSON.parse(..)` arm and completed the whole realm.
#[test]
fn a_specialized_body_keeps_its_property_read_offsets() {
    // function g<T>(s: string, fb: T): T { return globalThis.JSON.parse(s) }
    let json_read = Expr::PropertyGet {
        byte_end: 48,
        byte_offset: 44,
        object: Box::new(Expr::GlobalThisExpr),
        property: "JSON".to_string(),
    };
    let parse_read = Expr::PropertyGet {
        byte_end: 54,
        byte_offset: 49,
        object: Box::new(json_read),
        property: "parse".to_string(),
    };
    let param = |id: u32, name: &str, ty: Type| Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    let generic = Function {
        byte_offset: 0,
        id: 1,
        name: "g".to_string(),
        type_params: vec![TypeParam {
            name: "T".to_string(),
            constraint: None,
            default: None,
        }],
        params: vec![
            param(0, "s", Type::String),
            param(1, "fb", Type::TypeVar("T".to_string())),
        ],
        return_type: Type::TypeVar("T".to_string()),
        body: vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 57,
                callee: Box::new(parse_read),
                args: vec![Expr::LocalGet(0)],
                type_args: vec![],
                byte_offset: 44,
                callee_text: None,
            }),
            37,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: false,
        captures: vec![],
        decorators: vec![],
    };

    let mut module = Module::new("test");
    module.functions.push(generic);
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::String("{}".to_string()), Expr::Object(vec![])],
        type_args: vec![Type::Named("Config".to_string())],
        byte_offset: 0,
        callee_text: None,
    }));

    monomorphize_module(&mut module);

    let clone = module
        .functions
        .iter()
        .find(|f| f.id != 1 && f.name.starts_with("g$"))
        .expect("`g<Config>(..)` must produce a specialization");
    let Stmt::Return(Some(Expr::Call { callee, .. }), _) = &clone.body[0] else {
        panic!(
            "the clone keeps the return of the call: {:?}",
            clone.body[0]
        );
    };
    let Expr::PropertyGet {
        object,
        property,
        byte_offset,
        byte_end,
    } = callee.as_ref()
    else {
        panic!("the callee stays a property read: {callee:?}");
    };
    assert_eq!(property, "parse");
    assert_eq!(
        (*byte_offset, *byte_end),
        (49, 54),
        "the copied `.parse` read keeps the source offset of the original"
    );
    let Expr::PropertyGet { byte_offset, .. } = object.as_ref() else {
        panic!("the receiver stays `globalThis.JSON`: {object:?}");
    };
    assert_eq!(*byte_offset, 44, "the copied `.JSON` read keeps its offset");
}
