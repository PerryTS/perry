//! R-STEP-CARRIED: a local stepped only by `++` in a counted loop rides the
//! integer copy behind one entry headroom test.
use crate::expr::class_field_barrier_tests::ir_opts;

fn ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "main.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "main.ts", "main.ts").unwrap();
    String::from_utf8(crate::compile_module(&m, ir_opts()).unwrap()).expect("LLVM IR is UTF-8")
}

fn headroom_tests(body: &str) -> usize {
    body.lines()
        .filter(|l| l.contains("icmp sle i64") && l.ends_with(", 2147483647"))
        .count()
}

fn run(body: &str) -> String {
    ir(&format!(
        "function f(buf: Uint8Array, p: number, d: Uint8Array): number {{\n  const len = d.length;\n{body}\n  return p;\n}}\nconsole.log(f(new Uint8Array(8), 0, new Uint8Array(4)));\n"
    ))
}

#[test]
fn a_local_stepped_once_per_iteration_gets_one_headroom_test() {
    let ir = run("  for (let i = 0; i < len; i++) buf[p++] = d[i];");
    assert!(headroom_tests(&ir) >= 1, "{ir}");
}

#[test]
fn steps_in_branches_and_cases_are_counted_into_the_same_test() {
    let ir = run(
        "  for (let i = 0; i < len; i++) {\n    buf[p++] = d[i];\n    if (d[i] > 3) buf[p++] = 0;\n  }",
    );
    assert!(headroom_tests(&ir) >= 1, "{ir}");
    assert!(
        ir.lines()
            .any(|l| l.contains("mul i64") && l.ends_with(", 2")),
        "two step sites scale the span by 2: {ir}"
    );
}

#[test]
fn other_writes_keep_the_local_a_double() {
    for body in [
        // A decrement can leave int32 downward.
        "  for (let i = 0; i < len; i++) { buf[p++] = d[i]; p--; }",
        // A step inside a nested loop runs an unbounded number of times.
        "  for (let i = 0; i < len; i++) { let j = 0; while (j < 2) { p++; j++; } }",
        // Any assignment.
        "  for (let i = 0; i < len; i++) { buf[p++] = d[i]; if (i === 2) p = 0.5; }",
    ] {
        let ir = run(body);
        assert_eq!(headroom_tests(&ir), 0, "{body}\n{ir}");
    }
}
