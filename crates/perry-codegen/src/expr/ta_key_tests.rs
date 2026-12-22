//! R-TA-KEY-EXACT and R-IOM-KEY, checked on the emitted IR of source
//! functions whose element sites the facts prove one owner kind. Each switch
//! has a negative control: with it off, the test it belongs to is red.
use super::body;
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::compile_module;
use perry_hir::Expr;

const UINT32: u8 = 5;

/// `source` compiled with every element site, read or store, proven an owner
/// `Uint32Array`.
fn ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "takey.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "takey", "takey.ts").unwrap();
    let mut elision = ElisionFacts::default();
    for f in &m.functions {
        for stmt in &f.body {
            perry_hir::walker::stmt_any_expr(stmt, &mut |e: &Expr| {
                sites(e, &mut elision);
                false
            });
        }
    }
    assert!(!elision.ta_elements.is_empty(), "no element site");
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

fn sites(e: &Expr, elision: &mut ElisionFacts) {
    if let Expr::IndexGet { element_offset, .. }
    | Expr::IndexSet { element_offset, .. }
    | Expr::PutValueSet { element_offset, .. } = e
    {
        elision.ta_elements.insert(*element_offset, UINT32);
    }
    perry_hir::walker::walk_expr_children(e, &mut |c: &Expr| sites(c, elision));
}

/// `test` must fail when it runs with `switch=0`.
fn red_without(test: &str, switch: &str) {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("expr::typed_element_tests::ta_key::{test}"),
            "--nocapture",
        ])
        .env(switch, "0")
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&child.stdout).contains("running 1 test"),
        "the run with {switch}=0 did not find {test}"
    );
    assert!(!child.status.success(), "{test} must fail with {switch}=0");
}

const PRODUCT: &str = r#"
export function read(a: any, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s += a[i * 4096.5];
  return s;
}
"#;

/// A Number key: an i64 round trip decides it, and a key that names no
/// element is `undefined` without a call.
#[test]
fn a_number_key_misses_without_a_call() {
    let ir = ir(PRODUCT);
    let f = body(&ir, "read");
    assert!(f.contains("fptosi double") && f.contains("to i64"), "{f}");
    assert!(f.contains("load i32"), "{f}");
    assert_eq!(f.matches("@js_dyn_index_get(").count(), 0, "{f}");
}

#[test]
fn a_number_key_calls_with_the_switch_off() {
    red_without("a_number_key_misses_without_a_call", "PERRY_TA_KEY_EXACT");
}

const STORE: &str = r#"
export function write(a: any, n: number): void {
  for (let i = 0; i < n; i++) a[i * 4096.5] = i;
}
"#;

/// The same for a store of a Number: nothing is written, nothing is called.
#[test]
fn a_store_past_the_end_makes_no_call() {
    let ir = ir(STORE);
    let f = body(&ir, "write");
    assert!(f.contains("store i32"), "{f}");
    assert_eq!(f.matches("@js_dyn_index_set").count(), 0, "{f}");
}

#[test]
fn a_store_past_the_end_calls_with_the_switch_off() {
    red_without("a_store_past_the_end_makes_no_call", "PERRY_TA_KEY_EXACT");
}

const CHAIN: &str = r#"
export function chain(a: any): number {
  const p = a[0];
  const g = p * 4096;
  return a[g + 1];
}
"#;

/// A key over a read stays an integer and its miss bit: the sum is an i64
/// add, and no Number is made for the access.
#[test]
fn a_key_over_a_read_is_an_integer_and_a_miss() {
    let ir = ir(CHAIN);
    let f = body(&ir, "chain");
    assert!(f.contains("mul") && f.contains("i64"), "{f}");
    assert_eq!(f.matches("fptosi double").count(), 0, "{f}");
}

#[test]
fn a_key_over_a_read_is_a_number_with_the_switch_off() {
    red_without(
        "a_key_over_a_read_is_an_integer_and_a_miss",
        "PERRY_IOM_KEYS",
    );
}
