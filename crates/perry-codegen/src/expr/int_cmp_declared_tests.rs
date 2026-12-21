//! R-INT-CMP-U8 on the emitted IR and on the emitted machine code of source
//! functions with declared typed-array parameters (no facts).
//! Negative control: `PERRY_INT_CMP_SABOTAGE=bounds|unsigned` must turn the
//! first test red.
use super::body;
use crate::{compile_module, CompileOptions};
use perry_hir::Module;

fn hir(source: &str) -> Module {
    let ast = perry_parser::parse_typescript(source, "intcmp.ts").unwrap();
    perry_hir::lower_module(&ast, "intcmp", "intcmp.ts").unwrap()
}

fn ir(source: &str) -> String {
    let opts = crate::expr::class_field_barrier_tests::ir_opts();
    String::from_utf8(compile_module(&hir(source), opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `br i1 %c, label %<then>.N, label %<miss>.M` lines.
fn guarded_edges(f: &str, then: &str, miss: &str) -> usize {
    f.lines()
        .filter(|l| {
            let l = l.trim();
            if !l.starts_with("br i1 ") {
                return false;
            }
            let targets: Vec<&str> = l
                .split("label %")
                .skip(1)
                .map(|t| {
                    t.split(|c: char| c == ',' || c.is_whitespace())
                        .next()
                        .unwrap_or("")
                })
                .collect();
            targets.len() == 2
                && !l.starts_with("br i1 true,")
                && targets[0].starts_with(&format!("{then}."))
                && targets[1].starts_with(&format!("{miss}."))
        })
        .count()
}

fn rerun_with(test: &str, var: &str, value: &str) {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("expr::typed_element_tests::int_cmp_declared::{test}"),
            "--nocapture",
        ])
        .env(var, value)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&child.stdout).contains("running 1 test"),
        "the rerun did not find {test}"
    );
    assert!(
        !child.status.success(),
        "{test} must fail under {var}={value}"
    );
}

const CMP: &str = r#"
export function bytes(a: Uint8Array, b: Uint8Array, p: number, q: number, k: number): number {
  if (a[p + k] < b[q + k]) return 1;
  if (a[p] === b[q - k]) return 2;
  if (a[p] >= 200) return 3;
  return 0;
}
export function signed(a: Int8Array, b: Int8Array, i: number): number {
  if (a[i] < b[i + 1]) return 1;
  return a[i] != b[i] ? 2 : 0;
}
export function wide(a: Uint32Array, b: Int32Array, i: number): boolean {
  return a[i] > b[i];
}
export function floats(a: Float64Array, b: Float32Array, i: number): boolean {
  return a[i] < b[i];
}
export function effects(a: Uint8Array, o: { k: number }, s: string): number {
  if (a[o.k] < a[o.k]) return 1;
  if (a[s + 1] < a[1]) return 2;
  return 0;
}
"#;

/// Declared reads of the integer kinds compare as one signed `icmp` of the
/// elements widened to i64. Each read keeps the declared tier's tests, and
/// each failing test goes to the compare's slow arm (the boxed compare).
#[test]
fn declared_integer_reads_compare_as_integers() {
    let ir = ir(CMP);
    let f = body(&ir, "bytes");
    for pred in ["icmp slt i64", "icmp eq i64", "icmp sge i64"] {
        assert!(f.contains(pred), "bytes: {pred}:\n{f}");
    }
    assert!(f.contains(", 200\n"), "bytes: the constant operand:\n{f}");
    // Five reads, each with its bounds test into the slow arm.
    assert_eq!(
        guarded_edges(f, "ta.read.storage", "tael.icmp.slow"),
        5,
        "bytes: bounds tests:\n{f}"
    );
    assert!(f.matches("zext i8").count() >= 5, "bytes: lanes:\n{f}");

    let f = body(&ir, "signed");
    assert!(
        f.contains("icmp slt i64") && f.contains("icmp ne i64"),
        "signed:\n{f}"
    );
    assert!(f.matches("sext i8").count() >= 4, "signed: lanes:\n{f}");
    assert_eq!(guarded_edges(f, "ta.read.storage", "tael.icmp.slow"), 4);

    // Uint32 elements are compared on i64 (zero-extended), against a
    // sign-extended Int32.
    let f = body(&ir, "wide");
    assert!(f.contains("icmp sgt i64"), "wide:\n{f}");
    assert!(
        f.contains("zext i32") && f.contains("sext i32"),
        "wide: lanes:\n{f}"
    );

    // Float kinds and keys whose second evaluation is observable keep the
    // existing lowering.
    for name in ["floats", "effects"] {
        assert!(
            !body(&ir, name).contains("tael.icmp."),
            "{name} must not take the rule:\n{}",
            body(&ir, name)
        );
    }
}

#[test]
fn declared_compare_without_its_bounds_test_goes_red() {
    rerun_with(
        "declared_integer_reads_compare_as_integers",
        "PERRY_INT_CMP_SABOTAGE",
        "bounds",
    );
}

#[test]
fn declared_compare_with_unsigned_predicates_goes_red() {
    rerun_with(
        "declared_integer_reads_compare_as_integers",
        "PERRY_INT_CMP_SABOTAGE",
        "unsigned",
    );
}

/// A key declared `number` can hold an object through `any`, and its sum then
/// runs `valueOf`. Only a body whose key parts are raw doubles (its entry
/// admitted them as Numbers) takes the rule: there both evaluations of the
/// sum are a plain `fadd`. The body an object reaches keeps the single
/// evaluation it has.
#[test]
fn a_key_that_may_run_user_code_is_evaluated_once() {
    let ir = ir(r#"
export function keyed(a: Uint8Array, b: Uint8Array, p: number, q: number, k: number): boolean {
  return a[p + k] < b[q + k];
}
"#);
    let (mut with_rule, mut without) = (0, 0);
    for f in ir.split("\ndefine").skip(1) {
        let head = f.lines().next().unwrap();
        if !head.contains("__keyed") {
            continue;
        }
        let dynamic_adds = f.matches("@js_dynamic_string_or_number_add(").count();
        if f.contains("tael.icmp.") {
            with_rule += 1;
            assert_eq!(dynamic_adds, 0, "a sum that may run user code, twice:\n{f}");
            assert!(!f.contains("@js_number_coerce("), "a coercion, twice:\n{f}");
            assert_eq!(
                f.matches(" = fadd double ").count(),
                4,
                "two sums, twice:\n{f}"
            );
            assert!(
                !head.contains("$generic"),
                "only the admitted body:\n{head}"
            );
        } else if f.contains("ta.read.") {
            without += 1;
            assert!(
                head.contains("$generic"),
                "the body an object reaches:\n{head}"
            );
            assert_eq!(dynamic_adds, 2, "two sums, once:\n{f}");
        }
    }
    assert_eq!((with_rule, without), (1, 1), "the bodies of `keyed`:\n{ir}");
}

const DESCENT: &str = r#"
export function descend(data: Uint8Array, children: Int32Array, probe: number, depth: number): number {
  let cand = 0;
  let path = 1;
  while (cand >= 0 && depth-- > 0) {
    if (data[cand] < data[probe]) {
      path = path * 2 + 1;
      cand = children[2 * cand + 1];
    } else {
      path = path * 2;
      cand = children[2 * cand];
    }
  }
  return path;
}
"#;

fn assembly(source: &str, name: &str) -> String {
    let _roots = crate::codegen::helpers::NativeRootsPin::native();
    let ir = compile_module(
        &hir(source),
        CompileOptions {
            emit_ir_only: true,
            is_entry_module: false,
            target: Some("x86_64-unknown-linux-gnu".into()),
            ..CompileOptions::default()
        },
    )
    .unwrap();
    let context = inkwell::context::Context::create();
    let module =
        crate::inprocess::parse_ir_text(&context, std::str::from_utf8(&ir).unwrap(), "intcmp")
            .unwrap();
    let output = crate::inprocess::optimize_and_emit_module(
        &module,
        "x86_64-unknown-linux-gnu",
        &["-O3".into(), "-S".into()],
        true,
    )
    .unwrap();
    let output = String::from_utf8(crate::inprocess::single_piece(output)).unwrap();
    // The largest definition of the function (its specialized body).
    output
        .split("\n\t.type\t")
        .filter(|f| {
            f.lines().next().is_some_and(|head| {
                head.ends_with("@function")
                    && !head.contains("$generic")
                    && (head.contains(&format!("__{name},"))
                        || head.contains(&format!("__{name}$")))
            })
        })
        .max_by_key(|f| f.len())
        .unwrap_or_else(|| panic!("no function {name} in:\n{output}"))
        .to_string()
}

/// After optimization, in the machine code: a tree descent whose arms hold
/// bounds-checked reads compares the two bytes with one integer `cmp` and
/// chooses its arm with a conditional jump on that compare.
#[test]
fn descent_is_a_byte_compare_and_a_branch_in_the_machine_code() {
    let asm = assembly(DESCENT, "descend");
    let lines: Vec<&str> = asm.lines().map(str::trim).collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with("cmpb\t") && l.contains('(') && !l.contains('$'))
        .unwrap_or_else(|| panic!("one byte compare of two elements:\n{asm}"));
    // A `mov` keeps the flags: the register allocator may reload a constant
    // between the compare and its jump.
    let next = lines[at + 1..]
        .iter()
        .find(|l| !l.starts_with("mov"))
        .expect("the compare's use");
    assert!(
        next.starts_with('j') && !next.starts_with("jmp"),
        "the compare decides a conditional jump ({next}):\n{asm}"
    );
}

const RANGED: &str = r#"
export function ranged(a: Int32Array, x: number, i: number): number {
  const k = (x >>> 4) & 255;
  if (a[i] < k) return 1;
  return a[i] === k ? 2 : 0;
}
export function unranged(a: Int32Array, x: number, i: number): number {
  const k = x * 2;
  return a[i] < k ? 1 : 0;
}
"#;

/// A binding whose every value is an integer of a proven range (here
/// `0..=255`) is an integer operand: the element compares against it as one
/// signed `icmp`. A binding without a range keeps the double compare.
#[test]
fn a_ranged_binding_compares_as_an_integer() {
    let ir = ir(RANGED);
    let f = body(&ir, "ranged");
    assert!(
        f.contains("icmp slt i64") && f.contains("icmp eq i64"),
        "ranged:\n{f}"
    );
    assert!(f.matches("tael.icmp.done").count() >= 2, "ranged:\n{f}");
    assert!(
        !body(&ir, "unranged").contains("tael.icmp."),
        "unranged:\n{}",
        body(&ir, "unranged")
    );
}

#[test]
fn ranged_binding_off_switch_goes_red() {
    rerun_with(
        "a_ranged_binding_compares_as_an_integer",
        "PERRY_INT_CMP_RANGED",
        "0",
    );
}
