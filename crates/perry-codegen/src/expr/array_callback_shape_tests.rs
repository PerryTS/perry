//! #8103: a proven local array's direct inline callback inherits the exact
//! element shape in the separately emitted closure function.

use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{Class, ClassField, Expr, Function, Module, ModuleInitKind, Param, Stmt};

const ARRAY_ID: u32 = 1;
const ELEMENT_ID: u32 = 2;
const INDEX_ID: u32 = 3;
const SOURCE_ID: u32 = 4;
const CLOSURE_ID: u32 = 99;

fn row_class() -> Class {
    Class {
        id: 1,
        name: "Row".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: vec![ClassField {
            byte_offset: 0,
            origin: perry_hir::ClassFieldOrigin::Definition,
            name: "value".to_string(),
            key_expr: None,
            ty: Type::Number,
            init: None,
            is_private: false,
            is_readonly: false,
            decorators: Vec::new(),
        }],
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

fn module_with_callback(declare_source_array_param: bool) -> Module {
    let mut callback_params = vec![
        param(ELEMENT_ID, "row", Type::Named("Row".to_string())),
        param(INDEX_ID, "index", Type::Number),
    ];
    if declare_source_array_param {
        callback_params.push(param(
            SOURCE_ID,
            "source",
            Type::Array(Box::new(Type::Named("Row".to_string()))),
        ));
    }

    let callback = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: CLOSURE_ID,
        params: callback_params,
        return_type: Type::Number,
        body: vec![Stmt::Return(
            Some(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::LocalGet(ELEMENT_ID)),
                property: "value".to_string(),
                byte_offset: 0,
            }),
            0,
        )],
        captures: Vec::new(),
        mutable_captures: Vec::new(),
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        is_strict: false,
    };

    let mut module = Module::new("array_callback_shape.ts");
    module.classes = vec![row_class()];
    module.init = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: ARRAY_ID,
            name: "rows".to_string(),
            ty: Type::Array(Box::new(Type::Named("Row".to_string()))),
            mutable: false,
            init: Some(Expr::Array(Vec::new(), None)),
        },
        Stmt::Expr(Expr::ArrayPush {
            array_id: ARRAY_ID,
            value: Box::new(Expr::New {
                byte_end: 0,
                class_name: "Row".to_string(),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: 0,
                cap_args_appended: 0,
            }),
            field_writeback: None,
        }),
        Stmt::Expr(Expr::ArrayForEach {
            array: Box::new(Expr::LocalGet(ARRAY_ID)),
            callback: Box::new(callback),
        }),
    ];
    module.init_kind = ModuleInitKind::Eager;
    module
}

fn emit(module: &Module) -> String {
    String::from_utf8(
        compile_module(module, super::class_field_barrier_tests::ir_opts())
            .expect("callback-shape fixture compiles"),
    )
    .expect("LLVM IR is UTF-8")
}

fn callback_body<'a>(ir: &'a str, module: &Module) -> &'a str {
    let symbol = crate::module_names::ModuleNames::of(module).closure(CLOSURE_ID);
    let start = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains(&format!("@{symbol}(")))
        .and_then(|line| ir.find(line))
        .expect("closure definition is emitted");
    let tail = &ir[start..];
    let end = tail.find("\n}\n").expect("closure definition terminates") + 3;
    &tail[..end]
}

#[test]
fn inline_array_callback_field_read_has_no_shape_guard() {
    let module = module_with_callback(false);
    let ir = emit(&module);
    let callback = callback_body(&ir, &module);
    // A guarded read is a shape-site read (#12483), so the site's `_packed_get`
    // word is the current witness that one was emitted; without it this
    // negative assertion would pass on a callback that is still guarded.
    assert!(
        !callback.contains("js_typed_feedback_class_field_get_guard")
            && !callback.contains("_packed_get")
            && !callback.contains("pget.class.token")
            && !callback.contains("js_object_get_field_by_name_f64"),
        "the proven element parameter must use a direct fixed-offset load:\n{callback}"
    );
    assert!(
        callback.contains("getelementptr"),
        "the test must observe a real direct field load:\n{callback}"
    );
}

#[test]
fn callback_source_array_alias_keeps_the_shape_guard() {
    let module = module_with_callback(true);
    let ir = emit(&module);
    let callback = callback_body(&ir, &module);
    assert!(
        callback.contains("_packed_get")
            || callback.contains("pget.class.token")
            || callback.contains("js_typed_feedback_class_field_get_guard")
            || callback.contains("js_object_get_field_by_name_f64"),
        "declaring the source-array argument must deny the cross-boundary fact:\n{callback}"
    );
}

#[derive(Clone, Copy, PartialEq)]
enum Env {
    Captureless,
    LexicalThis,
    Local,
}

const CAPTURED_ID: u32 = 5;

/// `rows.<method>((row) => <body>)` with the callback's environment `env`.
fn module_with_loop(method: &str, env: Env, is_async: bool) -> Module {
    let callback = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: CLOSURE_ID,
        params: vec![param(ELEMENT_ID, "row", Type::Named("Row".to_string()))],
        return_type: Type::Boolean,
        body: vec![Stmt::Return(
            Some(match env {
                Env::Local => Expr::LocalGet(CAPTURED_ID),
                _ => Expr::Bool(true),
            }),
            0,
        )],
        captures: match env {
            Env::Local => vec![CAPTURED_ID],
            _ => Vec::new(),
        },
        mutable_captures: Vec::new(),
        captures_this: env == Env::LexicalThis,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_async,
        is_generator: false,
        is_strict: false,
    };
    let array = Box::new(Expr::LocalGet(ARRAY_ID));
    let callback = Box::new(callback);
    let mut module = Module::new("array_callback_loop.ts");
    module.classes = vec![row_class()];
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: ARRAY_ID,
            name: "rows".to_string(),
            ty: Type::Array(Box::new(Type::Named("Row".to_string()))),
            mutable: false,
            init: Some(Expr::Array(Vec::new(), None)),
        },
        Stmt::Expr(match method {
            "every" => Expr::ArrayEvery { array, callback },
            "some" => Expr::ArraySome { array, callback },
            "forEach" => Expr::ArrayForEach { array, callback },
            other => panic!("no callback loop for {other}"),
        }),
    ];
    module.functions = vec![Function {
        id: 7,
        byte_offset: 0,
        name: "run".to_string(),
        type_params: Vec::new(),
        params: vec![param(CAPTURED_ID, "answer", Type::Any)],
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        construct_only: false,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
    }];
    module
}

/// The direct call of the callback's body, up to its callee argument.
const BODY_CALL: &str = "call double @perry_closure_array_callback_loop_ts__.f.run.a0(i64 ";

#[test]
fn an_inline_arrow_runs_in_a_loop_that_calls_its_body() {
    for (method, entry) in [
        ("every", "call double @js_array_m_every1("),
        ("some", "call double @js_array_m_some1("),
        ("forEach", "call double @js_array_m_forEach1("),
    ] {
        for env in [Env::Captureless, Env::LexicalThis, Env::Local] {
            let ir = emit(&module_with_loop(method, env, false));
            assert!(
                ir.contains("arrcb.head") && ir.contains(BODY_CALL),
                "{method}: the loop calls the arrow's body:\n{ir}"
            );
            assert_eq!(
                ir.contains(&format!("{BODY_CALL}0,")),
                env == Env::Captureless,
                "{method}: only a captureless body runs without its closure:\n{ir}"
            );
            assert!(
                ir.contains(entry) && ir.contains("call double @js_array_callback_element("),
                "{method}: the checked entry takes the other receivers, the \
                 runtime the other elements:\n{ir}"
            );
            assert!(
                !ir.contains("js_validate_array_callback(double %")
                    && !ir.contains(&format!("call double @js_array_{method}(")),
                "{method}: an arrow literal needs no validation:\n{ir}"
            );
            assert_eq!(
                ir.contains("call i32 @js_is_truthy("),
                method != "forEach",
                "{method}: the result decides only where the method reads it:\n{ir}"
            );
        }
    }
}

#[test]
fn an_async_callback_keeps_the_checked_entry() {
    let ir = emit(&module_with_loop("every", Env::Captureless, true));
    assert!(
        !ir.contains("arrcb.head") && ir.contains("call double @js_array_m_every1("),
        "an async body is entered through its function object:\n{ir}"
    );
}
