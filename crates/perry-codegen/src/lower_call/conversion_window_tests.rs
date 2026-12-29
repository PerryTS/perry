//! IR-level regression coverage for #11830: the CONVERSION window of a call.
//!
//! #11789 / #11829 rooted every call argument across the evaluation of the
//! arguments after it. What it left was the second window inside a call that
//! takes RAW string pointers: turning an argument into its ABI pointer is itself
//! a collecting step (a value that is not already a heap string is
//! materialised, formatted, or `JSON.stringify`d through a user `toJSON`), so
//! converting the arguments in order stranded each earlier raw pointer one
//! collection from stale.
//!
//! Every test makes the FIRST operand a freshly built object (a non-literal
//! operand, so it needs a conversion) and the SECOND another one, then asks
//! [`assert_rooted_across`] to prove the first operand's CONVERTED pointer was
//! parked in a rooted slot before the second conversion ran, and that the
//! consuming call read it back out of that slot. The runtime witnesses are
//! `node-suite/http/gc/native-str-args`; this file covers the sites a Linux gap test cannot
//! reach (`perry/ui` and `perry/system` tables, the FFI manifest, the i18n
//! params) and pins the rest at the IR level.

use crate::testing::temp_slots::{assert_rooted_across, first_call_result};
use crate::{CompileOptions, compile_module};
use perry_api_manifest::NativeAbiType;
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, Stmt};

fn object(key: &str) -> Expr {
    Expr::Object(vec![(key.to_string(), Expr::String("pem".to_string()))])
}

fn compile_stmt(stmt: Expr, opts: CompileOptions) -> String {
    let mut module = Module::new("conversion_window_test.ts");
    module.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "build".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![Stmt::Expr(stmt)],
        is_async: false,
        is_generator: false,
        is_strict: true,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
    });
    let ir = String::from_utf8(
        compile_module(
            &module,
            CompileOptions {
                emit_ir_only: true,
                ..opts
            },
        )
        .expect("fixture compiles"),
    )
    .expect("LLVM IR is UTF-8");
    let start = ir
        .find("define double @perry_fn_conversion_window_test_ts__build(")
        .unwrap_or_else(|| panic!("build function was not emitted:\n{ir}"));
    let tail = &ir[start..];
    let end = tail
        .find("\n}\n")
        .unwrap_or_else(|| panic!("build function was not terminated:\n{tail}"));
    tail[..end + 3].to_string()
}

fn native(
    module: &str,
    class: Option<&str>,
    object: Option<Expr>,
    method: &str,
    args: Vec<Expr>,
) -> Expr {
    Expr::NativeMethodCall {
        byte_offset: 0,
        module: module.to_string(),
        class_name: class.map(str::to_string),
        object: object.map(Box::new),
        method: method.to_string(),
        args,
    }
}

/// The first conversion's pointer must be parked and re-read by the consumer.
fn assert_first_pointer_rooted(ir: &str, converter: &str, consumer: &str, what: &str) {
    let first = first_call_result(ir, converter)
        .unwrap_or_else(|| panic!("{what}: no call to @{converter}:\n{ir}"));
    assert_rooted_across(ir, &first, consumer, what);
}

#[test]
fn ui_table_call_roots_first_string_pointer_across_second_conversion() {
    // U4: `lower_ui_args_by_kind` took `js_get_string_pointer_unified` of each
    // `Str` argument in order.
    let ir = compile_stmt(
        native(
            "perry/system",
            None,
            None,
            "keychainSave",
            vec![object("key"), object("value")],
        ),
        CompileOptions::default(),
    );
    assert_first_pointer_rooted(
        &ir,
        "js_get_string_pointer_unified",
        "perry_system_keychain_save",
        "perry/system keychainSave first string pointer",
    );
}

#[test]
fn native_table_call_roots_first_string_pointer_across_second_conversion() {
    // U2: `lower_native_module_dispatch` took `js_value_to_str_ptr_for_ffi` of
    // each `StrPtr` argument in order. The fixture needs a signature with TWO
    // `StrPtr` arguments: `Transpiler.transformSync`.
    let sig = super::native_module_lookup("bun", true, "transformSync", Some("Transpiler"))
        .expect("bun.Transpiler.transformSync resolves");
    let ir = compile_stmt(
        native(
            "bun",
            Some("Transpiler"),
            Some(object("recv")),
            "transformSync",
            vec![object("code"), object("loader")],
        ),
        CompileOptions::default(),
    );
    assert_first_pointer_rooted(
        &ir,
        "js_value_to_str_ptr_for_ffi",
        sig.runtime,
        "native-table first StrPtr",
    );
}

#[test]
fn ffi_manifest_call_roots_first_string_pointer_across_second_conversion() {
    // U3: the FFI manifest `string` parameter took
    // `js_native_abi_check_string_ptr` of each argument in order.
    let ir = compile_stmt(
        Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: "probe_ffi_strings".to_string(),
                param_types: Vec::new(),
                return_type: Type::Void,
            }),
            args: vec![object("first"), object("second")],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        },
        CompileOptions {
            native_library_functions: vec![(
                "probe_ffi_strings".to_string(),
                vec![NativeAbiType::String, NativeAbiType::String],
                NativeAbiType::Void,
            )],
            ..Default::default()
        },
    );
    assert_first_pointer_rooted(
        &ir,
        "js_native_abi_check_string_ptr",
        "probe_ffi_strings",
        "FFI manifest first string parameter",
    );
}

/// A call of a function the program declares itself, with an argument whose
/// type is not proven, as in the general body of a function that takes it.
fn declared_call(name: &str, param_types: Vec<Type>) -> String {
    call_with(name, param_types, vec![object("number"), object("text")])
}

fn call_with(name: &str, param_types: Vec<Type>, args: Vec<Expr>) -> String {
    compile_stmt(
        Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: name.to_string(),
                param_types,
                return_type: Type::Void,
            }),
            args,
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        },
        CompileOptions::default(),
    )
}

fn call_line<'a>(ir: &'a str, callee: &str) -> &'a str {
    ir.lines()
        .find(|line| line.contains(&format!("@{callee}(")))
        .unwrap_or_else(|| panic!("no call to @{callee}:\n{ir}"))
}

#[test]
fn a_declared_text_parameter_is_a_pointer_whatever_the_argument_is_proven_to_be() {
    let optional = Type::Union(vec![Type::String, Type::Void]);
    for text in [Type::String, optional] {
        let ir = declared_call("vendor_label", vec![Type::Number, text]);
        assert!(ir.contains("@js_get_string_pointer_unified("), "{ir}");
        let call = call_line(&ir, "vendor_label");
        assert!(
            call.contains("(double ") && call.contains(", ptr "),
            "{call}"
        );
    }
    let ir = declared_call("vendor_label", vec![Type::Number, Type::Any]);
    let call = call_line(&ir, "vendor_label");
    assert!(!call.contains("ptr "), "{call}");
}

#[test]
fn a_declared_array_parameter_is_its_elements_whatever_the_argument_is_proven_to_be() {
    let array = Type::Array(Box::new(Type::Number));
    let optional = Type::Union(vec![array.clone(), Type::Void]);
    let proven = Expr::Array(vec![Expr::Integer(1)], None);
    for declared in [array, optional, Type::Named("Float64Array".to_string())] {
        for argument in [object("array"), proven.clone()] {
            let params = vec![declared.clone(), Type::String];
            let ir = call_with("vendor_sum", params, vec![argument, object("text")]);
            // The elements are taken after the text's conversion, which collects.
            let text = ir.find("call i64 @js_get_string_pointer_unified(");
            let elements = ir.find("call ptr @js_native_declared_array_data(");
            assert!(text.is_some() && text < elements, "{ir}");
            let call = call_line(&ir, "vendor_sum");
            assert!(call.contains("(ptr ") && call.contains(", ptr "), "{call}");
        }
    }
}

#[test]
fn each_argument_of_a_declared_rest_parameter_takes_the_form_of_one() {
    let rest = |of| Type::Generic {
        base: perry_hir::types::REST_PARAMETER.to_string(),
        type_args: vec![of],
    };
    let call = |of| {
        let args = vec![Expr::Integer(1), object("a"), object("b")];
        let ir = call_with("vendor_all", vec![Type::Number, rest(of)], args);
        let line = call_line(&ir, "vendor_all").to_string();
        (
            line.matches("ptr ").count(),
            line.matches("double ").count(),
        )
    };
    assert_eq!(call(Type::String), (2, 1));
    assert_eq!(call(Type::Number), (0, 3));
}

#[test]
fn a_declared_perry_call_may_leave_out_arguments() {
    let ir = call_with(
        "perry_background_register_task",
        vec![Type::String, Type::Any],
        vec![object("text")],
    );
    let call = call_line(&ir, "perry_background_register_task");
    assert!(
        call.contains("(i64 ") && call.contains(", double "),
        "{call}"
    );
}

#[test]
fn the_rows_a_declared_symbol_can_be_called_by_agree() {
    let mut rows = std::collections::HashMap::new();
    for row in super::ui_tables::declared_runtime_rows() {
        let shape = format!("{:?} {:?}", row.args, row.ret);
        let first = rows.entry(row.runtime).or_insert_with(|| shape.clone());
        assert_eq!(*first, shape, "{}", row.runtime);
    }
    assert!(rows.len() > 100);
}

#[test]
fn a_declared_perry_symbol_is_called_as_its_table_row_says() {
    let ir = declared_call(
        "perry_ui_text_set_font_family",
        vec![Type::Number, Type::String],
    );
    let call = call_line(&ir, "perry_ui_text_set_font_family");
    assert!(call.contains("(i64 ") && call.contains(", i64 "), "{call}");
}

#[test]
fn i18n_params_are_rooted_and_their_coercions_are_rooted() {
    // U1: the params of `t("{a} and {b}", { a, b })` were registers lowered up
    // front and read in every block of the locale / plural diamond, with
    // `js_string_coerce` (which can collect) between the reads.
    let opts = CompileOptions {
        i18n_table: Some(std::sync::Arc::new((
            vec!["{a} and {b}".to_string()],
            1,
            1,
            vec!["en".to_string()],
            0,
            Vec::new(),
        ))),
        ..Default::default()
    };
    let ir = compile_stmt(
        Expr::I18nString {
            key: "{a} and {b}".to_string(),
            string_idx: 0,
            params: vec![
                ("a".to_string(), Box::new(object("a"))),
                ("b".to_string(), Box::new(object("b"))),
            ],
            plural_forms: Vec::new(),
            plural_param: None,
        },
        opts,
    );
    // The first param reaches its coercion from its slot...
    let first_param = first_call_result(&ir, "js_object_alloc_with_shape")
        .or_else(|| first_call_result(&ir, "js_object_alloc"))
        .unwrap_or_else(|| panic!("the first param must allocate an object:\n{ir}"));
    let boxed = ir
        .lines()
        .find_map(|line| {
            let (register, definition) = line.trim().split_once(" = ")?;
            definition
                .starts_with(&format!("or i64 {first_param}, "))
                .then(|| register.to_string())
        })
        .unwrap_or_else(|| panic!("the first param must be NaN-boxed:\n{ir}"));
    assert_rooted_across(&ir, &boxed, "js_string_coerce", "i18n first param");
    // ...and its coerced string is rooted across the second param's coercion.
    assert_first_pointer_rooted(
        &ir,
        "js_string_coerce",
        "js_string_concat",
        "i18n first coerced placeholder",
    );
}
