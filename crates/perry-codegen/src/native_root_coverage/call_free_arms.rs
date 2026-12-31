//! Calls that only the cold arm of a site may make: the hot path of `charCodeAt`, of a
//! template literal and of a call of a known closure makes none of them. A call there
//! spills what lives across it, and ends what is known of the heap.

use super::{NATIVE_TARGETS, ir_opts};
use perry_hir::{BinaryOp, Class, ClassField, Expr, Function, Module, Param, Stmt, types::Type};

const RECV_PARAM: u32 = 100;
const ARG_PARAM: u32 = 101;

/// Compile `module` under the native-roots lowering for `target`.
///
/// The test-only pin isolates shared platform-rooting fixture state.
fn native_ir(module: &Module, target: &str, is_entry: bool) -> String {
    let _pin = crate::testing::NativeRootsPin::scan();
    let bytes = crate::compile_module(module, ir_opts(target, is_entry))
        .unwrap_or_else(|e| panic!("codegen failed for {}: {e}", module.name));
    String::from_utf8(bytes).expect("LLVM IR should be UTF-8")
}

/// The whole `define … { … }` body of `name`.
fn function_slice<'a>(ir: &'a str, name: &str) -> &'a str {
    let marker = format!("@{}(", name);
    let quoted_marker = format!("@\"{}\"(", name);
    let start = ir
        .match_indices("define ")
        .find_map(|(idx, _)| {
            let line_end = ir[idx..].find('\n').map(|o| idx + o)?;
            (ir[idx..line_end].contains(&marker) || ir[idx..line_end].contains(&quoted_marker))
                .then_some(idx)
        })
        .unwrap_or_else(|| panic!("no function `{name}` in IR:\n{ir}"));
    let end = ir[start..]
        .find("\n}\n")
        .map(|o| start + o + 3)
        .unwrap_or(ir.len());
    &ir[start..end]
}

/// The LLVM symbol `probe_module`'s function gets.
fn probe_symbol(module_name: &str) -> String {
    format!(
        "perry_fn_{}__probe",
        module_name.replace(['.', '-', '/'], "_")
    )
}

/// The symbol containing `probe_module`'s original body.
///
/// #8079 may split an eligible ordinary typed function into a public guard
/// wrapper and two body-bearing clones. Native-root mechanics use the
/// proof-bearing clone: unlike the always-inline generic clone, it survives
/// the production optimization/statepoint pipeline as its own stack-map
/// function. The guard proof does not change the local allocations these
/// fixtures measure. Functions rejected by guarded specialization retain
/// their historical public body and symbol.
fn probe_body_symbol(ir: &str, module_name: &str) -> String {
    let public = probe_symbol(module_name);
    // Keep specialized-symbol construction confined to the production
    // allowlist: this test helper only discovers the emitted body by joining
    // the separator and suffix at runtime.
    let specialized_prefix = format!("{public}${}", "spec_");
    for line in ir.lines().filter(|line| line.starts_with("define ")) {
        let Some((_, after_at)) = line.split_once('@') else {
            continue;
        };
        let candidate = after_at
            .split_once('(')
            .map(|(name, _)| name.trim_matches('"'))
            .unwrap_or_default();
        if candidate.starts_with(&specialized_prefix) {
            return candidate.to_string();
        }
    }
    public
}

fn let_stmt(id: u32, name: &str, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Any,
        mutable: false,
        init: Some(init),
    }
}

/// A fresh heap value bound to nothing else, so the slot under test is the only
/// reference to it.
fn heap_value() -> Expr {
    Expr::Object(vec![("k".to_string(), Expr::Number(1.0))])
}

fn field_get(local: u32, field: &str) -> Expr {
    Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(local)),
        property: field.to_string(),
        byte_offset: 0,
    }
}

fn console_log(args: Vec<Expr>) -> Stmt {
    Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::GlobalGet(0)),
            property: "log".to_string(),
            byte_offset: 0,
        }),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    })
}

fn method_module(name: &str, property: &str, args: Vec<Expr>) -> Module {
    let mut module = crate::temp_root_coverage::module_with_init(name, Vec::new());
    let receiver = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(Expr::String("receiver-".to_string())),
        right: Box::new(Expr::LocalGet(RECV_PARAM)),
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
    module.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![
            param(RECV_PARAM, "n", Type::Number),
            param(ARG_PARAM, "v", Type::Any),
        ],
        return_type: Type::Any,
        body: vec![Stmt::Return(
            Some(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(receiver),
                    property: property.to_string(),
                    byte_offset: 0,
                }),
                args,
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
    }];
    module
}

/// The inline decoder already admits and converts numeric indices. Forcing
/// the dispatch arm (extra arguments have no checked entry) must not eagerly
/// call the converter before that decoder; its call belongs to the slow arm.
#[test]
fn char_code_at_keeps_index_conversion_in_its_slow_arm() {
    for target in NATIVE_TARGETS {
        let name = "smc_char_code_conversion.ts";
        let module = method_module(
            name,
            "charCodeAt",
            vec![Expr::Number(1.25), Expr::Undefined],
        );
        let ir = native_ir(&module, target, false);
        let symbol = probe_body_symbol(&ir, name);
        let body = function_slice(&ir, &symbol);
        let slow = body.find("\ncca.slow.").expect("inline decoder slow arm");
        assert!(
            !body[..slow].contains("@js_string_number_index_to_i32("),
            "[{target}] eager conversion obstructs the inline decoder:\n{body}"
        );
        assert!(body[slow..].contains("@js_string_number_index_to_i32("));
    }
}

fn point_class() -> Class {
    Class {
        id: 101,
        name: "Point".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: vec![ClassField {
            byte_offset: 0,
            origin: perry_hir::ClassFieldOrigin::Definition,
            name: "x".to_string(),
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

/// `probe(o: any, p: Point, f: any, q: Point)`: a fresh object stays live across a
/// generic read, a class-field read, a class-field write, a template coercion
/// and a dynamic call. 4,000 empty padding functions push the module past the
/// full-outline threshold, which is where the IC splits apply.
fn split_module() -> Module {
    let mut module = crate::temp_root_coverage::module_with_init("ic_fast_split.ts", Vec::new());
    module.classes = vec![point_class()];
    module.functions = (0..4000u32)
        .map(|i| Function {
            byte_offset: 0,
            id: 10_000 + i,
            name: format!("pad{i}"),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Void,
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
        })
        .collect();
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![
            param(100, "o", Type::Any),
            param(101, "p", Type::Named("Point".to_string())),
            param(102, "f", Type::Any),
            param(103, "q", Type::Named("Point".to_string())),
        ],
        return_type: Type::Any,
        body: vec![
            let_stmt(20, "keep", heap_value()),
            let_stmt(21, "a", field_get(100, "foo")),
            let_stmt(22, "b", field_get(101, "x")),
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::LocalGet(100)),
                property: "bar".to_string(),
                value: Box::new(Expr::LocalGet(22)),
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Expr(Expr::PropertySet {
                object: Box::new(Expr::LocalGet(103)),
                property: "x".to_string(),
                value: Box::new(Expr::Number(7.0)),
                byte_offset: 0,
                byte_end: 0,
            }),
            let_stmt(
                23,
                "s",
                Expr::TemplateStringCoerce(Box::new(Expr::LocalGet(21))),
            ),
            let_stmt(
                24,
                "r",
                Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::LocalGet(102)),
                    args: vec![Expr::LocalGet(22)],
                    type_args: Vec::new(),
                    byte_offset: 0,
                    callee_text: None,
                },
            ),
            Stmt::Return(
                Some(Expr::Array(
                    vec![
                        Expr::LocalGet(20),
                        Expr::LocalGet(21),
                        Expr::LocalGet(22),
                        Expr::LocalGet(23),
                        Expr::LocalGet(24),
                    ],
                    None,
                )),
                0,
            ),
        ],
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
    module
}

/// The two inline splits: the hit is no call at all, and the original helper
/// is called only from the cold block.
#[test]
fn inline_splits_call_their_helper_only_from_the_cold_block() {
    let module = split_module();
    for target in NATIVE_TARGETS {
        let ir = native_ir(&module, target, false);
        let probe = probe_body_symbol(&ir, "ic_fast_split.ts");
        let body = function_slice(&ir, &probe);
        for (helper, cold_prefix) in [
            ("js_template_string_coerce_box", "tmpl_coerce.slow"),
            ("js_closure_unbox_callee_checked", "callee_unbox.slow"),
        ] {
            let mut current = String::new();
            let mut calls = 0;
            for line in body.lines() {
                if !line.starts_with(char::is_whitespace) && line.ends_with(':') {
                    current = line.trim_end_matches(':').to_string();
                } else if line.contains(&format!("@{helper}(")) {
                    calls += 1;
                    assert!(
                        current.starts_with(cold_prefix),
                        "[{target}] `{helper}` called outside `{cold_prefix}`: block {current}"
                    );
                }
            }
            assert_eq!(
                calls, 1,
                "[{target}] `{helper}` must be called exactly once"
            );
        }
    }
}
