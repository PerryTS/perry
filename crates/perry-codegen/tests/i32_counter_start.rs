//! R-I32-START: a counted loop's i32 copy (`stmt/loops/i32_counter.rs`)
//! admits a start that is not an int32 literal. The init has already stored
//! the start in the counter's Number slot when the copy is chosen, so one
//! bit-exact entry test (range, integral, not -0) seeds the i32 counter; any
//! other start takes the slow copy, which is the ordinary lowering. Runtime
//! behaviour at the edges (-0, NaN, fractions, 2^31) is pinned by
//! `tests/parity/i32_counter_start.ts`.

use perry_codegen::{compile_module, CompileOptions};
use perry_diagnostics::SourceCache;
use perry_hir::lower_module;
use perry_parser::parse_typescript_with_cache;

fn ir_of(source: &str) -> String {
    let mut cache = SourceCache::new();
    let parsed = parse_typescript_with_cache(source, "i32_counter_start.ts", &mut cache).unwrap();
    let module = lower_module(&parsed.module, "i32_counter_start", "i32_counter_start.ts").unwrap();
    let options = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".into(),
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, options).unwrap()).unwrap()
}

/// Every definition whose symbol contains `name` (the function and its
/// entry wrapper), joined.
fn function_ir(source: &str, name: &str) -> String {
    let ir = ir_of(source);
    let mut found = Vec::new();
    let mut lines = ir.lines();
    while let Some(line) = lines.next() {
        if line.starts_with("define ") && line.contains(name) {
            let mut body = String::from(line);
            for next in lines.by_ref() {
                body.push('\n');
                body.push_str(next);
                if next == "}" {
                    break;
                }
            }
            found.push(body);
        }
    }
    assert!(!found.is_empty(), "a definition of {name}");
    found.join("\n")
}

fn has_i32_copy(body: &str) -> bool {
    body.contains("for.iv.fast")
}

/// The entry test that admits a non-literal start rejects -0 bitwise.
fn has_negative_zero_test(body: &str) -> bool {
    negative_zero_tests(body) != 0
}

fn negative_zero_tests(body: &str) -> usize {
    body.lines()
        .filter(|l| l.contains("icmp ne i64") && l.contains("9223372036854775808"))
        .count()
}

/// The int32 copies of the loop: in each body, one in the call-free copy and
/// one in the ordinary loop a cut resumes.
fn i32_copies(body: &str) -> usize {
    body.lines()
        .filter(|l| l.starts_with("for.iv.fast.preheader."))
        .count()
}

#[test]
fn start_from_a_variable_takes_the_i32_copy() {
    let body = function_ir(
        r#"
export function fromLocal(a: number[], n: number): number {
  const s = n - 3;
  let c = 0;
  for (let i = s; i < n; i++) { c = c + a[i]; }
  return c;
}
"#,
        "fromLocal",
    );
    assert!(has_i32_copy(&body), "{body}");
    assert_eq!(i32_copies(&body), negative_zero_tests(&body), "{body}");
}

#[test]
fn start_from_a_parameter_takes_the_i32_copy() {
    let body = function_ir(
        r#"
export function fromParam(a: Uint32Array, b: Uint32Array, start: number, end: number): boolean {
  for (let at = start; at < end; at++) {
    if (a[at] !== b[at]) { return false; }
  }
  return true;
}
"#,
        "fromParam",
    );
    assert!(has_i32_copy(&body), "{body}");
    assert!(has_negative_zero_test(&body), "{body}");
}

#[test]
fn start_from_an_expression_takes_the_i32_copy() {
    let body = function_ir(
        r#"
export function fromExpr(a: number[], lo: number, n: number): number {
  let c = 0;
  for (let i = lo * 2 + 1; i < n; i++) { c = c + a[i]; }
  return c;
}
"#,
        "fromExpr",
    );
    assert!(has_i32_copy(&body), "{body}");
}

#[test]
fn a_literal_start_keeps_the_i32_copy_without_an_entry_test() {
    let body = function_ir(
        r#"
export function fromLiteral(a: number[], n: number): number {
  let c = 0;
  for (let i = 0; i < n; i++) { c = c + a[i]; }
  return c;
}
"#,
        "fromLiteral",
    );
    assert!(has_i32_copy(&body), "{body}");
    // Only the ordinary loop, which a cut enters mid-loop, tests its counter.
    assert_eq!(
        i32_copies(&body),
        2 * negative_zero_tests(&body),
        "the literal seeds the counter: {body}"
    );
}

#[test]
fn every_admitted_start_keeps_the_slow_copy_for_a_failed_entry() {
    // A start that is not int32 at run time (-0, NaN, 0.5, 2^31) fails the
    // entry flag; the slow copy is the ordinary lowering.
    let body = function_ir(
        r#"
export function slowCopy(a: number[], start: number, n: number): number {
  let c = 0;
  for (let i = start; i < n; i++) { c = c + a[i]; }
  return c;
}
"#,
        "slowCopy",
    );
    assert!(body.contains("for.iv.slow"), "{body}");
    assert!(
        body.contains("fcmp ole double") && body.contains("2147483647.0"),
        "the start is range-checked before fptosi: {body}"
    );
}

#[test]
fn a_counter_written_in_the_body_gets_no_i32_copy() {
    let body = function_ir(
        r#"
export function writtenInBody(a: number[], start: number, n: number): number {
  let c = 0;
  for (let i = start; i < n; i++) {
    c = c + a[i];
    if (c > 10) { i = i + 2; }
  }
  return c;
}
"#,
        "writtenInBody",
    );
    assert!(!has_i32_copy(&body), "{body}");
}

#[test]
fn an_inclusive_bound_gets_no_i32_copy() {
    // `<=` could step one past INT32_MAX; the copy proves no overflow only
    // for strict `<`, whatever the start.
    let body = function_ir(
        r#"
export function inclusive(a: number[], start: number, n: number): number {
  let c = 0;
  for (let i = start; i <= n; i++) { c = c + a[i]; }
  return c;
}
"#,
        "inclusive",
    );
    assert!(!has_i32_copy(&body), "{body}");
}
