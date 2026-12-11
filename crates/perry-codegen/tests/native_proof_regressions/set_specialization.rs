use super::*;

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
