//! A loop copy uses the value of a `const` without a read of it, so it runs only
//! where the declaration has run: behind the declaration, or after a test in
//! front of the loop. The original loop reads the variable.

use std::sync::Arc;

use crate::codegen::{
    ElisionFacts, FactsBody, FactsNumericExpr, FactsNumericFunction, ProgramFactsView,
};
use crate::{CompileOptions, compile_module};
use perry_hir::{BinaryOp, Expr, Module, Stmt};

const TYPES: &str = "type Item = { x: number };\n\
    const c: Float64Array = new Float64Array(64);\n\
    const d: Float64Array = new Float64Array(64);\n\
    function double(value: number): number { return value * 2; }\n";

fn lower(src: String) -> Module {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed = perry_parser::parse_typescript_with_cache(&src, "lc.ts", &mut cache)
                .expect("parses");
            perry_hir::lower_module(&parsed.module, "lc", "lc.ts").expect("lowers")
        })
        .expect("spawn")
        .join()
        .expect("lowering thread")
}

/// The IR of a function with `statements`, where every variable `f` holds
/// `double`.
fn ir(statements: &str) -> String {
    let module = lower(format!(
        "{TYPES}export function test(op: number, items: Item[], a: Float64Array, b: Float64Array) {{\n\
           let sum = 0;\n{statements}\nreturn sum;\n}}\n"
    ));
    let double = module
        .functions
        .iter()
        .find(|f| f.name == "double")
        .expect("double");
    let value = double.params[0].id;
    let mut elision = ElisionFacts::default();
    let twice = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Mul,
        left: Box::new(Expr::LocalGet(value)),
        right: Box::new(Expr::Number(2.0)),
    };
    elision.numeric_functions.insert(
        double.id,
        FactsNumericFunction {
            params: vec![value],
            expression: FactsNumericExpr::from_hir(&twice).expect("a numeric body"),
        },
    );
    perry_hir::tdz_check::for_each_module_stmt_list(&module, &mut |list| {
        for stmt in list {
            match stmt {
                Stmt::Let { id, name, .. } if name == "f" => {
                    let body = FactsBody {
                        func_id: double.id,
                        closure: false,
                        params: 1,
                    };
                    elision.local_bodies.insert(*id, vec![body]);
                }
                _ => {}
            }
        }
    });
    let opts = CompileOptions {
        emit_ir_only: true,
        program_facts: ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, opts).expect("fixture compiles")).expect("UTF-8 IR")
}

const OUTER_BOUND: (&str, &str) = (
    "const ROUNDS = 50;",
    "for (let r = 0; r < ROUNDS; r++) for (let i = 0; i < 256; i++) { const o = items[i]; o.x = r + i; }",
);
const NESTED_BOUND: (&str, &str) = (
    "const WIDTH = 8;",
    "for (let i = 0; i < 8; i++) { for (let j = 0; j < WIDTH; j++) { sum += a[i * 8 + j]; } }",
);
const CALLEE: (&str, &str) = (
    "const f = double;",
    "for (let i = 0; i < 64; i++) { b[i] = f(a[i]); }",
);

fn in_another_case((declaration, used): (&str, &str)) -> String {
    ir(&format!(
        "switch (op) {{ case 0: {declaration} break; default: {used} }}"
    ))
}

#[test]
fn a_loop_behind_the_declaration_has_the_copy() {
    for ((declaration, used), copy) in [
        (OUTER_BOUND, "object_array_write.loop.fast"),
        (NESTED_BOUND, "indexed.owner.fast"),
        (CALLEE, "indexed.owner.fast"),
    ] {
        let name = declaration.split(' ').nth(1).expect("a name");
        for early in [String::new(), format!("const early = () => {name};")] {
            let ir = ir(&format!("{early} {declaration} {used}"));
            assert!(ir.contains(copy), "{early} {used}\n{ir}");
        }
    }
}

#[test]
fn an_outer_bound_that_can_throw_keeps_the_ordinary_store_loop() {
    let ir = in_another_case(OUTER_BOUND);
    assert!(!ir.contains("object_array_write.loop.fast"), "{ir}");
}

#[test]
fn an_element_loop_in_another_case_tests_the_declaration_once_in_front() {
    for form in [NESTED_BOUND, CALLEE] {
        let ir = in_another_case(form);
        let test = ir.find("= load i1, ptr").expect("the test");
        let copy = ir.find("\nindexed.owner.fast").expect("the copy");
        assert!(test < copy, "{ir}");
        let reads = ir.contains("_named(") || ir.contains("@js_throw_reference_error_tdz(");
        assert!(reads, "the original loop throws: {ir}");
    }
}

#[test]
fn an_element_loop_in_an_early_closure_tests_the_declaration() {
    let ir = ir(
        "const run = () => { for (let i = 0; i < 64; i++) { d[i] = f(c[i]); } }; \
         const f = double; run();",
    );
    let copy = ir
        .find("\nindexed.owner.fast")
        .unwrap_or_else(|| panic!("the copy: {ir}"));
    let tested = ir[..copy]
        .lines()
        .any(|l| l.contains("icmp ne i64") && l.ends_with(crate::nanbox::TAG_TDZ_I64));
    assert!(tested, "{ir}");
}
