//! A tagged-template call site keeps its template object in its own word of
//! the image's writable data, never in a runtime map keyed by a site id.

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, ModuleInitKind, Stmt};

fn function(body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "strings".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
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

fn compile(body: Vec<Stmt>) -> String {
    let mut module = Module::new("tagged_template_site_test.ts");
    module.functions = vec![function(body)];
    module.init_kind = ModuleInitKind::Eager;
    String::from_utf8(
        crate::compile_module(&module, super::class_field_barrier_tests::ir_opts())
            .expect("tagged template fixture compiles"),
    )
    .expect("LLVM IR is UTF-8")
}

fn strings(site_id: u64) -> Expr {
    Expr::TaggedTemplateStrings {
        site_id,
        cooked: vec![Expr::String("a".into())],
        raw: vec!["a".into()],
    }
}

/// Each site passes the address of its own zero-initialized word; the site id
/// is not an operand.
#[test]
fn each_site_passes_its_own_zero_initialized_word() {
    let ir = compile(vec![
        Stmt::Expr(strings(41)),
        Stmt::Return(Some(strings(42)), 0),
    ]);
    let words: Vec<&str> = ir
        .lines()
        .filter(|l| l.contains("_template = private global i64 0"))
        .collect();
    assert_eq!(words.len(), 2, "one word per site:\n{ir}");
    let calls: Vec<&str> = ir
        .lines()
        .filter(|l| l.contains("call i64 @js_tagged_template_get_or_init(ptr @"))
        .collect();
    assert_eq!(calls.len(), 2, "{ir}");
    for (word, call) in words.iter().zip(&calls) {
        let name = word.split_whitespace().next().unwrap();
        assert!(
            calls.iter().any(|c| c.contains(&format!("ptr {name},"))),
            "{name} is a site's operand: {call}"
        );
    }
    assert!(
        !ir.contains("@js_tagged_template_get_or_init(i64"),
        "no site id operand:\n{ir}"
    );
}
