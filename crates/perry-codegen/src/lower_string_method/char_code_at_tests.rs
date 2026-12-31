use perry_hir::{CompareOp, Expr, Function, Module, Param, Stmt, UpdateOp, types::Type};

fn scanner_ir(receiver_type: Type) -> String {
    scanner_ir_with(receiver_type, vec![])
}

/// The scanner with `prelude` before its loop.
fn scanner_ir_with(receiver_type: Type, prelude: Vec<Stmt>) -> String {
    let mut m = Module::new("char_scanner");
    m.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "scan".into(),
        type_params: vec![],
        params: vec![Param {
            byte_offset: 0,
            id: 1,
            name: "s".into(),
            ty: receiver_type,
            default: None,
            decorators: vec![],
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: prelude
            .into_iter()
            .chain([Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "i".into(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(2)),
                    right: Box::new(Expr::Integer(20)),
                }),
                update: Some(Expr::Update {
                    id: 2,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(1)),
                        property: "charCodeAt".into(),
                        byte_offset: 0,
                    }),
                    args: vec![Expr::LocalGet(2)],
                    type_args: vec![],
                    byte_offset: 0,
                    callee_text: None,
                })],
            }])
            .collect(),
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    String::from_utf8(
        crate::compile_module(
            &m,
            crate::CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn untyped_scanner_uses_the_same_checked_character_load() {
    let ir = scanner_ir(Type::Any);
    assert!(
        ir.contains("cca.fast"),
        "tag-proven Any string did not use the existing emitter"
    );
    assert!(
        ir.contains("load i8"),
        "ASCII scanner has no direct payload load"
    );
    assert!(
        ir.contains("anystr.generic"),
        "non-string method dispatch must remain"
    );
    assert!(
        ir.contains("cca.slow"),
        "Unicode and coercing indices must keep the decoder"
    );
    assert!(ir.contains("call i32 @js_string_utf16_unit_at_cursor("));
    assert!(ir.contains("call double @js_string_m_charCodeAt1("));
    assert!(
        !ir.contains("\nmsite."),
        "guarded builtin miss duplicated an ordinary method cache"
    );
}

#[test]
fn declared_and_untyped_scanners_share_one_character_emitter() {
    for ty in [Type::String, Type::Any] {
        let ir = scanner_ir(ty);
        assert!(ir.contains("cca.hdr") && ir.contains("cca.sso_fast"));
        assert!(
            ir.contains("cca.oob"),
            "numeric misses must return NaN directly"
        );
        assert!(
            ir.contains("and i32") && ir.contains(", 4"),
            "equal header lengths require the producer's encoding proof"
        );
        assert!(
            ir.contains("icmp ult i32"),
            "heap read must remain bounds checked"
        );
        assert!(!ir.contains("STRING_CACHE") && !ir.contains("CHAR_CACHE"));
    }
}

#[test]
fn a_parameter_scan_reads_unicode_through_one_zeroed_cursor() {
    let ir = scanner_ir(Type::String);
    assert!(
        ir.contains("store [3 x i32] zeroinitializer"),
        "the cursor must read zero before its first use"
    );
    assert!(ir.contains("call i32 @js_string_utf16_unit_at_cursor"));
    assert!(
        ir.contains("cca.cursor_hit"),
        "a found unit must answer without the decoder"
    );
    assert!(
        ir.contains("cca.slow"),
        "a declined read keeps the complete charCodeAt"
    );
}

#[test]
fn a_rebound_parameter_has_no_cursor() {
    // `s = "x"` makes the parameter's slot hold a second string, which could
    // reuse the first one's offsets.
    let rebind = Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::String("x".into()))));
    let ir = scanner_ir_with(Type::String, vec![rebind]);
    assert!(!ir.contains("cca.cursor"), "{ir}");
    assert!(ir.contains("cca.slow"));
    // The integer copy of the loop has a cursor of its own. It writes no
    // string, and starts the cursor over each time the loop is entered.
    let entries = ir.split("\nfor.int_lane.preheader").skip(1);
    let mut seen = 0;
    for entry in entries {
        let entry = entry.split("\n\n").next().unwrap();
        assert!(entry.contains("store [3 x i32] zeroinitializer"), "{entry}");
        seen += 1;
    }
    let reads = ir
        .matches("call i32 @js_string_utf16_unit_at_cursor")
        .count();
    assert_eq!(reads, seen, "a decoder outside the integer copy\n{ir}");
}

/// `for (let i = 0; i < 20; i++) { const t = s + ""; [t = "x";] t.charCodeAt(i); }`:
/// the receiver is a local the loop body binds once per iteration.
fn local_scanner_ir(rebind: bool) -> String {
    let local_t = Stmt::Let {
        lexical: true,
        byte_offset: 0,
        id: 3,
        name: "t".into(),
        ty: Type::String,
        mutable: false,
        init: Some(Expr::LocalGet(1)),
    };
    let mut body = vec![local_t];
    if rebind {
        body.push(Stmt::Expr(Expr::LocalSet(
            3,
            Box::new(Expr::String("x".into())),
        )));
    }
    body.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(3)),
            property: "charCodeAt".into(),
            byte_offset: 0,
        }),
        args: vec![Expr::LocalGet(2)],
        type_args: vec![],
        byte_offset: 0,
        callee_text: None,
    }));
    // The parameter itself is rebound, so only the local can own a cursor.
    let rebind_param = Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::String("y".into()))));
    let mut m = Module::new("char_scanner_local");
    m.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "scan".into(),
        type_params: vec![],
        params: vec![Param {
            byte_offset: 0,
            id: 1,
            name: "s".into(),
            ty: Type::String,
            default: None,
            decorators: vec![],
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: vec![
            rebind_param,
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "i".into(),
                    ty: Type::Number,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(2)),
                    right: Box::new(Expr::Integer(20)),
                }),
                update: Some(Expr::Update {
                    id: 2,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body,
            },
        ],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    String::from_utf8(
        crate::compile_module(
            &m,
            crate::CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            },
        )
        .unwrap(),
    )
    .unwrap()
}

#[test]
fn a_loop_const_scan_uses_a_cursor_that_restarts_at_its_let() {
    let ir = local_scanner_ir(false);
    assert!(ir.contains("call i32 @js_string_utf16_unit_at_cursor"));
    // One zeroing at entry, one at the `Let` each iteration runs.
    assert!(
        ir.matches("store [3 x i32] zeroinitializer").count() >= 2,
        "the local's cursor must restart where its Let binds a new string"
    );
}

#[test]
fn a_written_local_has_no_cursor() {
    let ir = local_scanner_ir(true);
    assert!(!ir.contains("call i32 @js_string_utf16_unit_at_cursor"));
    assert!(ir.contains("cca.slow"));
}
