//! Where the value an async function settles with lives: in the step's own
//! rooted cell, as the JS value, with no call and no conversion.
use crate::expr::class_field_barrier_tests::ir_opts;

/// The IR of a module whose async function `f(a, i)` returns `result`.
fn ir(result: &str) -> String {
    let source = format!(
        "async function f(a: number[], i: number) {{\n\
           await null;\n\
           const own = [10, 20, 30];\n\
           return {result};\n\
         }}\n\
         f([1], 0).then((v) => console.log(v));\n"
    );
    let ast = perry_parser::parse_typescript(&source, "main.ts").unwrap();
    let mut m = perry_hir::lower_module(&ast, "main.ts", "main.ts").unwrap();
    perry_transform::transform_async_to_generator(&mut m);
    perry_transform::transform_generators(&mut m);
    String::from_utf8(crate::compile_module(&m, ir_opts()).unwrap()).expect("LLVM IR is UTF-8")
}

#[test]
fn the_step_keeps_its_result_in_its_own_activation() {
    for result in ["own[5]", "a[i] || a[i + 1]", "Math.sqrt(i)", "1.5"] {
        let ir = ir(result);
        for helper in [
            "@js_iter_result_set",
            "@js_iter_result_get",
            "@js_get_current_step_closure(",
        ] {
            assert!(
                !ir.lines()
                    .any(|l| l.contains(" call ") && l.contains(helper)),
                "{result} calls {helper}:\n{ir}"
            );
        }
    }
}

#[test]
fn a_proven_number_settles_as_a_raw_double_with_no_conversion() {
    let ir = ir("Math.sqrt(i)");
    let step = ir
        .split("\ndefine ")
        .find(|f| f.contains("@llvm.sqrt.f64(double %"))
        .and_then(|f| f.split("\n}").next())
        .unwrap_or_else(|| panic!("a native square root:\n{ir}"));
    // The one conversion of the step is that of the operand `i`.
    assert_eq!(step.matches("@js_number_coerce(").count(), 1, "{step}");
}
