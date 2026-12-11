//! Emission pins for two compile-time facts: the truthiness of a value proven
//! to be a String is an inline emptiness test, and a captured `let` that is
//! only ever assigned Numbers types the closure's loop counter seeded from it.

use crate::{compile_module, CompileOptions};

fn module_ir(source: &str) -> String {
    let source = source.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&source, "truthy.ts", &mut cache)
                    .unwrap();
            let m = perry_hir::lower_module(&parsed.module, "truthy", "truthy.ts").unwrap();
            let opts = CompileOptions {
                emit_ir_only: true,
                ..Default::default()
            };
            String::from_utf8(compile_module(&m, opts).unwrap()).unwrap()
        })
        .unwrap()
        .join()
        .unwrap()
}

/// The body of the first function whose `define` line contains `symbol`.
fn body<'a>(ir: &'a str, symbol: &str) -> &'a str {
    let start = ir
        .lines()
        .position(|l| l.starts_with("define ") && l.contains(symbol))
        .unwrap_or_else(|| panic!("no function {symbol}:\n{ir}"));
    let lines: Vec<&str> = ir.lines().collect();
    let end = start + lines[start..].iter().position(|l| *l == "}").unwrap();
    let from = lines[..start].iter().map(|l| l.len() + 1).sum::<usize>();
    let to = from
        + lines[start..=end]
            .iter()
            .map(|l| l.len() + 1)
            .sum::<usize>();
    &ir[from..to]
}

const STRINGS: &str = r#"
function nonEmpty(a: string, b: string): boolean {
  if (!a) return false;
  return a !== b;
}
function anyTruthy(a: any): boolean {
  return !a;
}
const xs: any[] = ["q", "", "r", "ä", "😀", "a long heap string value"];
let n = 0;
for (let k = 0; k < xs.length; k++) if (nonEmpty(xs[k], "q")) n++;
console.log(n, anyTruthy(""), anyTruthy(0));
"#;

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_proven_string_tests_its_length_inline() {
    let ir = module_ir(STRINGS);
    // The specialized body's entry admitted only string tags: `!a` reads the
    // inline length byte or the heap header, with no runtime call.
    let spec = body(&ir, "@perry_fn_truthy__nonEmpty$spec_b_b(");
    assert!(spec.contains("strtruthy.heap"), "{spec}");
    assert!(!spec.contains("@js_is_truthy("), "{spec}");
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_value_that_may_be_no_string_keeps_the_runtime_predicate() {
    let ir = module_ir(STRINGS);
    // The generic body takes any value for `a`: `0`, `null`, an object.
    let generic = body(&ir, "@perry_fn_truthy__nonEmpty$generic(");
    assert!(!generic.contains("strtruthy"), "{generic}");
    assert!(generic.contains("@js_is_truthy("), "{generic}");
    let any = body(&ir, "@perry_fn_truthy__anyTruthy(");
    assert!(!any.contains("strtruthy"), "{any}");
    assert!(any.contains("@js_is_truthy("), "{any}");
}

fn name_matcher(extra_write: &str) -> String {
    format!(
        r#"
function match(ids: string[], scopes: string[]): boolean {{
  let lastIndex = 0;
  {extra_write}
  return ids.every(id => {{
    for (let i = lastIndex; i < scopes.length; i++) {{
      if (scopes[i] === id) {{ lastIndex = i + 1; return true; }}
    }}
    return false;
  }});
}}
console.log(match(["a", "c"], ["a", "b", "c"]));
"#
    )
}

/// The generic `i++` and `i + 1` arms of a counter that may hold a non-Number.
/// (`i < scopes.length` keeps its `js_rel_lt` arm here: `scopes` may be an
/// object whose `length` is no Number.)
const GENERIC_COUNTER: [&str; 3] = [
    "@js_to_numeric(",
    "@js_numeric_step(",
    "@js_dynamic_string_or_number_add(",
];

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_counter_seeded_from_a_number_only_capture_is_native() {
    let ir = module_ir(&name_matcher(""));
    let arrow = body(&ir, "@perry_closure_truthy__");
    for helper in GENERIC_COUNTER {
        assert!(!arrow.contains(helper), "{helper} in\n{arrow}");
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn a_capture_ever_assigned_a_string_keeps_the_generic_counter() {
    // Another closure writes a String into the captured binding.
    let ir = module_ir(&name_matcher(
        r#"const poison = () => { (lastIndex as any) = "1"; }; if (ids.length > 9) poison();"#,
    ));
    let arrow = ir
        .split("\ndefine ")
        .find(|f| f.contains("@perry_closure_truthy__") && f.contains("@js_numeric_step("))
        .unwrap_or_else(|| panic!("no closure keeps the generic counter:\n{ir}"));
    assert!(
        arrow.contains("@js_dynamic_string_or_number_add("),
        "{arrow}"
    );
}
