//! `performance.now()` is the clock only when the program reads `performance`
//! no other way and links no perf_hooks family
//! (`CompileOptions::performance_now_is_clock`). Otherwise the call reads the
//! property, so a replaced `now` runs.

fn ir_of(source: &str, clock: bool) -> String {
    let ast = perry_parser::parse_typescript(source, "main.ts").expect("parses");
    let module = perry_hir::lower_module(&ast, "main", "main.ts").expect("lowers");
    String::from_utf8(
        crate::compile_module(
            &module,
            crate::CompileOptions {
                emit_ir_only: true,
                is_entry_module: true,
                target: Some("x86_64-unknown-linux-gnu".into()),
                performance_now_is_clock: clock.into(),
                ..Default::default()
            },
        )
        .expect("compiles"),
    )
    .expect("utf8")
}

fn calls_clock(ir: &str) -> bool {
    ir.lines().any(|l| {
        (l.contains("call ") || l.contains("invoke ")) && l.contains("@js_performance_now(")
    })
}

const SOURCE: &str = "const t = performance.now();\nconsole.log(t >= 0);\n";

#[test]
fn a_now_only_program_reads_the_clock() {
    let ir = ir_of(SOURCE, true);
    assert!(calls_clock(&ir), "{ir}");
}

#[test]
fn a_program_with_the_family_reads_the_property() {
    let ir = ir_of(SOURCE, false);
    assert!(!calls_clock(&ir), "{ir}");
}

#[test]
fn now_with_arguments_reads_the_property() {
    let ir = ir_of(
        "const t = performance.now(1);\nconsole.log(t >= 0);\n",
        true,
    );
    assert!(!calls_clock(&ir), "{ir}");
}
