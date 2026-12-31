//! Which function constructors arm a run of `this` stores when the `new` is
//! in another module (#15161): the bodies the program facts name.
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::{CompileOptions, compile_module};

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

/// The checks in a constructor that starts with `this.a = 1; this.b = 2;
/// this.c = 3;`, one run, and goes on with `rest`.
fn checks_after(rest: &str) -> usize {
    let src = format!(
        "export function Far(i) {{ this.a = 1; this.b = 2; this.c = 3; {rest} }}
         function g() {{ return 7; }}
         function act(o) {{ Object.freeze(o); return 1; }}"
    );
    ir(&src, true).matches(ADMITS).count() - 1
}

#[test]
fn a_run_goes_on_only_into_a_store_that_directly_follows() {
    for (rest, checks) in [
        // A value that is a call asks anew; the next store follows it.
        ("this.a = g(); this.b = 5;", 1),
        ("this.a = g(), this.b = 5;", 1),
        ("this.b = this.a = g();", 1),
        ("this.a = g(), this.c = this.b = null;", 1),
        // Code between two stores of one statement.
        ("this.a = g(), act(this), this.b = 5;", 2),
        ("this.a = g(), i.x, this.b = 5;", 2),
        ("this.a = g(), `${i}`, this.b = 5;", 2),
        ("this.a = g(), i && act(this), this.b = 5;", 2),
        ("this.a = g(), (act(this), this.b = 5);", 2),
        // A store that is not the step itself neither takes nor leaves a run.
        ("(this.a = g()) && act(this) && (this.b = 5);", 2),
        ("act((this.a = g(), 1), act(this), (this.b = 5, 1));", 2),
        ("this.c = (this.a = g(), act(this), this.b = 5);", 3),
        ("this.zz = act(this); this.b = 5;", 1),
        // The code between is a loop's, not a statement of the list. This loop
        // is lowered in two versions, each body with its own check.
        ("for (this.a = g(); act(this);) { this.b = 5; }", 3),
        (
            "x: { this.a = g(); if (act(this)) break x; } this.b = 5;",
            2,
        ),
    ] {
        assert_eq!(checks_after(rest), checks, "{rest}");
    }
}
