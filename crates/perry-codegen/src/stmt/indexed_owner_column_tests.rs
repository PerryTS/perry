//! Column loops and page searches of source functions with declared
//! typed-array parameters: R-REGION-SCALE, R-REGION-SUM, R-REGION-DOWN,
//! R-REGION-BISECT and the entry costs around them. What the driver's facts
//! decide is tested in `crates/perry/tests/page_functions.rs`. Each off
//! switch is checked by rerunning the test it guards in a child process, where
//! it must fail.
use crate::{compile_module, CompileOptions};

pub(super) fn ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "column.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "column", "column.ts").unwrap();
    // A target that emits stack checks (a Windows host emits none).
    let opts = CompileOptions {
        target: Some("aarch64-apple-darwin".into()),
        ..crate::expr::class_field_barrier_tests::ir_opts()
    };
    String::from_utf8(compile_module(&hir, opts).expect("module compiles")).expect("UTF-8 IR")
}

/// The body of the typed entry (`$sig`, else `$spec`, else `$generic`) of
/// the source function `name`.
pub(super) fn func<'a>(ir: &'a str, name: &str) -> &'a str {
    let at = ["$sig", "$spec", "$generic", "("]
        .iter()
        .map(|s| format!("@perry_fn_column__{name}{s}"))
        .find_map(|head| {
            ir.match_indices("\ndefine ")
                .map(|(i, _)| i + 1)
                .find(|&i| ir[i..].lines().next().is_some_and(|l| l.contains(&head)))
        })
        .unwrap_or_else(|| {
            let defs: Vec<&str> = ir.lines().filter(|l| l.starts_with("define ")).collect();
            panic!("no definition of {name}:\n{}", defs.join("\n"))
        });
    let end = ir[at..].find("\n}\n").map_or(ir.len(), |e| at + e + 3);
    &ir[at..end]
}

/// Labels defined in `f` that are `prefix.` followed by a number.
pub(super) fn labels(f: &str, prefix: &str) -> usize {
    f.lines()
        .filter(|l| {
            l.strip_prefix(prefix)
                .and_then(|r| r.strip_prefix('.'))
                .and_then(|r| r.strip_suffix(':'))
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
        })
        .count()
}

/// The lines of every block whose label is `prefix.<number>`.
pub(super) fn blocks(f: &str, prefix: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for l in f.lines() {
        if let Some(label) = l.strip_suffix(':').filter(|l| !l.contains(' ')) {
            inside = label
                .strip_prefix(prefix)
                .and_then(|r| r.strip_prefix('.'))
                .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
        }
        if inside {
            out.push_str(l);
            out.push('\n');
        }
    }
    out
}

fn rerun_with(test: &str, var: &str, value: &str) {
    rerun_in("column_tests", test, var, value);
}

/// `test` of the region's test module `module` must fail under `var=value`.
pub(super) fn rerun_in(module: &str, test: &str, var: &str, value: &str) {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("stmt::indexed_owner_loop::{module}::{test}"),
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

const FILTER: &str = r#"
export function filter(col: Uint32Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const base = (i & 1023) << 10;
    let acc = 0;
    for (let j = 0; j < 1024; j++) {
      const v = col[base + j];
      if (v > 2048) acc += v;
    }
    s += acc;
  }
  return s;
}
"#;

const PAGE: &str = r#"
export function shift(pages: Uint32Array, g: number, pos: number, k: number): void {
  const cnt = pages[g + 1];
  for (let j = cnt; j > pos; j--) {
    pages[g + 4 + 2 * j] = pages[g + 4 + 2 * (j - 1)];
    pages[g + 5 + 2 * j] = pages[g + 5 + 2 * (j - 1)];
  }
  pages[g + 4 + 2 * pos] = k;
}
export function lower(pages: Uint32Array, g: number, k: number): number {
  let lo = 0, hi = pages[g + 1];
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if (pages[g + 4 + 2 * m] < k) lo = m + 1;
    else hi = m;
  }
  return lo;
}
"#;

/// A filter over rows picked by `base + j` runs in a region with its inner
/// loop, and sums in exact integers.
#[test]
fn a_nested_filter_sums_in_integers() {
    let ir = ir(FILTER);
    let f = func(&ir, "filter");
    assert!(labels(f, "indexed.owner.fast") >= 1, "a region:\n{f}");
    // The first of them; the ordinary loop behind the region has a region of
    // its own over the inner loop, which adds to a carried double.
    let body = blocks(f, "indexed.owner.if");
    let body = body.split("\n\n").next().unwrap();
    assert!(
        body.contains("= add i64 ") && !body.contains("fadd double"),
        "the row is added to an i64:\n{body}"
    );
    let nested = blocks(f, "indexed.owner.nested");
    assert!(
        nested.contains("icmp ult i32 2048, ") && !nested.contains("fcmp ogt"),
        "the row is compared as an integer:\n{nested}"
    );
}

#[test]
fn the_filter_switches_restore_the_double_loop() {
    for var in [
        "PERRY_REGION_SUM",
        "PERRY_REGION_INT_CMP",
        "PERRY_REGION_SCALE",
    ] {
        rerun_with("a_nested_filter_sums_in_integers", var, "0");
    }
}

/// A sum that can pass 2^53, or that can hold a fraction, stays a double.
#[test]
fn a_sum_that_may_round_stays_a_double() {
    for (what, from, to) in [
        ("a wide product", "acc += v", "acc += v * v"),
        ("a fraction", "acc += v", "acc += v * 0.5"),
        (
            "a start past 2^53",
            "let acc = 0",
            "let acc = 9007199254740992",
        ),
    ] {
        let source = FILTER.replace(from, to);
        assert_ne!(source, FILTER);
        let ir = ir(&source);
        let f = func(&ir, "filter");
        let body = blocks(f, "indexed.owner.if");
        assert!(!body.contains("= add i64 "), "{what}:\n{body}");
    }
}

/// `for (let j = cnt; j > pos; j--)` over scaled indices runs in a region,
/// and its ordinary loop stays behind it.
#[test]
fn a_descending_scaled_copy_runs_in_a_region() {
    let ir = ir(PAGE);
    let f = func(&ir, "shift");
    assert_eq!(labels(f, "indexed.owner.fast"), 1, "a region:\n{f}");
    assert_eq!(labels(f, "indexed.owner.slow"), 1, "a miss path:\n{f}");
    let fast = blocks(f, "indexed.owner.fast") + &blocks(f, "indexed.owner.shared");
    assert!(
        !fast.contains(" call ") && !fast.contains("itofp") && !fast.contains("fadd"),
        "no call, no element or counter in a double:\n{fast}"
    );
}

#[test]
fn the_copy_switches_restore_the_ordinary_loop() {
    for var in ["PERRY_REGION_SCALE", "PERRY_REGION_DOWN"] {
        rerun_with("a_descending_scaled_copy_runs_in_a_region", var, "0");
    }
}

/// A bisection of a page keeps `lo`, `hi` and the element in integers.
#[test]
fn a_page_bisection_runs_in_integers() {
    let ir = ir(PAGE);
    let f = func(&ir, "lower");
    assert_eq!(labels(f, "indexed.owner.bisect"), 1, "a region:\n{f}");
    let step = blocks(f, "indexed.owner.bisect");
    assert!(
        !step.contains("@js_") && !step.contains("itofp") && !step.contains("fcmp olt"),
        "no runtime call, no bound or element in a double:\n{step}"
    );
}

#[test]
fn the_bisection_switch_restores_the_ordinary_loop() {
    rerun_with(
        "a_page_bisection_runs_in_integers",
        "PERRY_REGION_BISECT",
        "0",
    );
}

/// The region proves its receiver through the function's hoisted proof.
#[test]
fn a_region_reuses_the_hoisted_receiver_proof() {
    let ir = ir(PAGE);
    let f = func(&ir, "lower");
    assert!(labels(f, "bytes.proven.access") >= 1, "{f}");
}

#[test]
fn the_proof_switch_proves_the_receiver_again() {
    rerun_with(
        "a_region_reuses_the_hoisted_receiver_proof",
        "PERRY_REGION_PROOF",
        "0",
    );
}

/// Only a region's miss path can run JS, so the stack check sits in front
/// of it and not at the entry. A body that calls outside the miss path, or
/// loops around the region, keeps its entry check.
#[test]
fn the_stack_check_of_a_region_moves_to_its_miss_path() {
    let source = format!(
        "{PAGE}
export function twice(pages: Uint32Array, g: number, k: number, f: () => void): number {{
  let s = 0;
  for (let i = 0; i < 3; i++) {{ f(); s += i; }}
  let lo = 0, hi = pages[g + 1];
  while (lo < hi) {{
    const m = (lo + hi) >>> 1;
    if (pages[g + 4 + 2 * m] < k) lo = m + 1;
    else hi = m;
  }}
  return lo + s;
}}
"
    );
    let ir = ir(&source);
    let f = func(&ir, "lower");
    assert!(labels(f, "stack_guard.call") >= 1, "{f}");
    // The miss path is entered through its check only.
    let slow = f
        .lines()
        .find(|l| l.starts_with("indexed.owner.slow."))
        .unwrap()
        .trim_end_matches(':');
    let target = format!("label %{slow}");
    let mut label = "";
    for l in f.lines() {
        if let Some(name) = l.strip_suffix(':').filter(|l| !l.contains(' ')) {
            label = name;
        }
        let entered = l
            .match_indices(&target)
            .any(|(i, t)| !l[i + t.len()..].starts_with(|c: char| c.is_ascii_digit()));
        assert!(
            !entered || label.starts_with("stack_guard."),
            "{label} enters {slow} past the check:\n{f}"
        );
    }
    let g = func(&ir, "twice");
    assert_eq!(labels(g, "stack_guard.call"), 0, "a loop that calls:\n{g}");
    assert!(g.contains("@js_stack_overflow"), "keeps its check:\n{g}");
}

#[test]
fn the_guard_switch_keeps_the_entry_check() {
    rerun_with(
        "the_stack_check_of_a_region_moves_to_its_miss_path",
        "PERRY_STACK_GUARD_REGIONS",
        "0",
    );
}

/// Page functions called with an array the caller made: a walk down a tree of
/// pages, whose every page number is an element of the page before.
fn tree() -> String {
    let page = PAGE.replace("export ", "");
    format!(
        "{page}
function walk(pages: Uint32Array, k: number): number {{
  let p = pages[0];
  for (;;) {{
    const g = p * 4096;
    if (pages[g] === 1) return p;
    p = pages[g + 5 + 2 * lower(pages, g, k)];
  }}
}}
function add(pages: Uint32Array, st: Uint32Array, k: number): void {{
  const g = st[1] * 4096;
  shift(pages, g, lower(pages, g, k), k);
  pages[g + 1]++;
}}
function run(n: number): number {{
  const pages = new Uint32Array(1 << 16), st = new Uint32Array(2);
  for (let i = 0; i < n; i++) add(pages, st, i);
  pages[0] = 1;
  return walk(pages, 3) + lower(pages, 0, 3);
}}
console.log(run(50));
"
    )
}

/// A specialized entry reads a typed-array parameter's data pointer from the
/// header its kind test already read.
#[test]
fn a_specialized_entry_reads_its_data_pointer_inline() {
    let ir = ir(&tree());
    let spec = ir
        .split("\ndefine ")
        .find(|d| d.lines().next().unwrap().contains("__walk$spec"))
        .expect("a typed-array entry");
    assert!(!spec.contains("@js_native_buffer_data_ptr("), "{spec}");
}

#[test]
fn the_entry_data_switch_asks_the_runtime() {
    rerun_with(
        "a_specialized_entry_reads_its_data_pointer_inline",
        "PERRY_SPEC_ENTRY_DATA",
        "0",
    );
}

/// A `var` of the body outlives the loop: its last value is stored at the
/// region's exit.
#[test]
fn a_body_var_is_written_at_the_exit() {
    let ir = ir(r#"
export function last(a: Uint32Array, n: number): any {
  let s = 0;
  for (let i = 0; i < n; i++) { var v = a[i]; s += v; }
  return v;
}
"#);
    let f = func(&ir, "last");
    let exit = blocks(f, "indexed.owner.exit");
    let exit = exit.split("\n\n").next().unwrap();
    assert_eq!(
        exit.matches("fcmp uno double").count(),
        3,
        "s, v and i are stored:\n{exit}"
    );
}

const VAR_NEST: &str = r#"
export function nest(a: Uint32Array, n: number): any {
  let s = 0;
  for (var i = 0; i < n; i++) {
    const base = (i & 7) << 3;
    for (var j = 0; j < 8; j++) { var v = a[base + j]; s += v; }
  }
  return s + ":" + i + ":" + j + ":" + v;
}
"#;

/// A nested loop whose counter and row are `var`s read after the nest runs in
/// the region of the outer loop, whose exit stores them.
#[test]
fn a_nested_var_loop_runs_in_the_outer_region() {
    let ir = ir(VAR_NEST);
    let f = func(&ir, "nest");
    assert!(
        labels(f, "indexed.owner.nested") >= 1,
        "a nested copy:\n{f}"
    );
    // The first exit is the outer region's; the ordinary loop behind it has a
    // region of its own over the inner loop.
    let exit = blocks(f, "indexed.owner.exit");
    let exit = exit.split("\n\n").next().unwrap();
    assert_eq!(
        exit.matches("fcmp uno double").count(),
        4,
        "s, v, i and j are stored:\n{exit}"
    );
}

/// The filter written with `var` or `let` for every binding is the filter
/// written with `const`: a binding nothing else writes has one value.
#[test]
fn a_filter_of_vars_sums_in_integers() {
    for keyword in ["var ", "let "] {
        let mut source = FILTER.replace("return s;", "return s + base + acc + v + j;");
        for (from, name) in [
            ("const ", "base"),
            ("const ", "v"),
            ("let ", "acc"),
            ("let ", "j"),
        ] {
            source = source.replace(&format!("{from}{name} ="), &format!("{keyword}{name} ="));
        }
        if keyword == "let " {
            source = source.replace(" + base + acc + v + j", "");
        }
        let ir = ir(&source);
        let f = func(&ir, "filter");
        let body = blocks(f, "indexed.owner.if");
        let body = body.split("\n\n").next().unwrap();
        assert!(
            body.contains("= add i64 ") && !body.contains("fadd double"),
            "{keyword}: the row is added to an i64:\n{f}"
        );
    }
}

/// Under a bound the region cannot nest, the inner `var` loop has a region of
/// its own, which starts at the value the head left in the counter.
#[test]
fn a_var_loop_of_a_function_runs_in_a_region() {
    let source = VAR_NEST.replace("j < 8", "j < n");
    let ir = ir(&source);
    let f = func(&ir, "nest");
    assert_eq!(labels(f, "indexed.owner.nested"), 0, "{f}");
    assert!(labels(f, "indexed.owner.fast") >= 1, "a region:\n{f}");
}

#[test]
fn the_var_switch_restores_the_ordinary_loops() {
    for test in [
        "a_nested_var_loop_runs_in_the_outer_region",
        "a_var_loop_of_a_function_runs_in_a_region",
        "a_filter_of_vars_sums_in_integers",
    ] {
        rerun_with(test, "PERRY_REGION_VAR", "0");
    }
}

/// A `var` read where the region has no value for it keeps the outer loop
/// ordinary.
#[test]
fn a_nested_var_the_body_reads_elsewhere_stays_ordinary() {
    for (what, from, to) in [
        ("after its loop", "s += v; }\n", "s += v; }\n    s += j;\n"),
        (
            "before its loop",
            "    for (var j",
            "    s += j;\n    for (var j",
        ),
        (
            "as another loop's row",
            "s += v; }\n",
            "s += v; }\n    for (var k = 0; k < 4; k++) { var j = a[k]; s += j; }\n",
        ),
        (
            "under another bound",
            "s += v; }\n",
            "s += v; }\n    for (var j = 0; j < 4; j++) s += a[j];\n",
        ),
        (
            "in a closure",
            "  return s",
            "  const g = () => j; if (n > 5) return g;\n  return s",
        ),
        (
            "as the outer counter",
            "var j = 0; j < 8; j++",
            "var i = 0; i < 8; i++",
        ),
    ] {
        let source = VAR_NEST.replacen(from, to, 1);
        assert_ne!(source, VAR_NEST);
        let ir = ir(&source);
        let f = func(&ir, "nest");
        assert_eq!(labels(f, "indexed.owner.nested"), 0, "{what}:\n{f}");
    }
}
