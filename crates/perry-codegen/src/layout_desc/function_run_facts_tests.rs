//! Which function constructors arm a run of `this` stores when the `new` is
//! in another module (#15161): the bodies the program facts name.
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::{compile_module, CompileOptions};

const ADMITS: &str = "call i32 @perry_function_run_admits(";

const EXPORTED: &str = "export function Far(i) { this.a = i; this.b = 1; this.c = null; }";

fn ir(src: &str, constructed: bool) -> String {
    let parsed = perry_parser::parse_typescript(src, "far.ts").expect("parses");
    let hir = perry_hir::lower_module(&parsed, "far", "far.ts").expect("lowers");
    let id = hir.functions.iter().find(|f| f.name == "Far").unwrap().id;
    let mut facts = ElisionFacts::default();
    if constructed {
        facts.constructed.insert(id);
    }
    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        target: Some("x86_64-unknown-linux-gnu".to_string()),
        program_facts: ProgramFactsView {
            elision: std::sync::Arc::new(facts),
            ..Default::default()
        },
        ..Default::default()
    };
    String::from_utf8(compile_module(&hir, opts).expect("compiles")).expect("LLVM IR is UTF-8")
}

#[test]
fn a_constructor_only_another_module_constructs_arms_its_run() {
    // One check for the three stores; none without the fact, since this
    // module alone never constructs the function.
    assert_eq!(ir(EXPORTED, true).matches(ADMITS).count(), 1);
    assert_eq!(ir(EXPORTED, false).matches(ADMITS).count(), 0);
}

#[test]
fn a_constructor_with_a_suffixed_symbol_keeps_its_layout() {
    // `Far` names another export, so the function's symbol is `Far$dup1`, as
    // for CommonJS `function Far() {} exports.Far = Far`.
    let src = "function Far(i) { this.a = i; this.b = 1; this.c = null; }
        const other = new Far(1); export { other as Far };";
    let ir = ir(src, false);
    assert!(ir.contains("Far$dup1$ctor_layout"), "{ir}");
    assert_eq!(ir.matches(ADMITS).count(), 1);
}
