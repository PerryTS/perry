//! Native-host calls rooted at a global (`Math.min(a, b)`, `Object.entries(o)`,
//! DOM members): GetValue of the member first, then the arguments, then one
//! `js_native_language_call` with the arguments in place. Only a spread
//! argument builds the argument array for `js_reflect_apply`.
use crate::expr::class_field_barrier_tests::ir_opts;

fn ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "main.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "main", "main.ts").unwrap();
    let mut opts = ir_opts();
    opts.program_layouts = std::sync::Arc::new(crate::layout_families::compute(
        [("main.ts", &m)],
        true,
        &Default::default(),
    ));
    let births = crate::module_birth_shapes(&m, opts.clone()).unwrap();
    let ids = crate::assign_static_shape_ids(births.iter().map(|b| &b.shape));
    opts.static_shape_ids = ids.into_iter().collect();
    let ir = String::from_utf8(crate::compile_module(&m, opts).unwrap())
        .expect("LLVM IR should be UTF-8");
    let at = ir
        .find("@perry_fn_main__go(")
        .and_then(|p| {
            ir[..p]
                .rfind("define ")
                .filter(|d| !ir[*d..p].contains('\n'))
        })
        .unwrap_or_else(|| panic!("no body for go: {ir}"));
    let end = ir[at..].find("\n}\n").unwrap() + at;
    ir[at..end].to_string()
}

/// The call instructions of `body` that reach `symbol`.
fn calls<'a>(body: &'a str, symbol: &str) -> Vec<&'a str> {
    let needle = format!("@{symbol}(");
    body.lines()
        .filter(|line| line.contains("call ") && line.contains(&needle))
        .collect()
}

/// Calls that build an argument array.
fn array_builds(body: &str) -> Vec<&str> {
    body.lines()
        .filter(|line| line.contains("call ") && line.contains("@js_array_"))
        .filter(|line| line.contains("alloc") || line.contains("push"))
        .collect()
}

const FIXED: [(&str, &str, usize); 7] = [
    (
        "arity 0",
        "export function go() { return Math.random(); }",
        1,
    ),
    (
        "arity 2",
        "export function go(a: any, b: any) { return Math.min(a, b); }",
        1,
    ),
    (
        "arity 4",
        "export function go(a: any, b: any, c: any, d: any) { return Math.max(a, b, c, d); }",
        1,
    ),
    (
        "arity 7",
        "export function go(a: any) { return Math.max(a, a, a, a, a, a, a); }",
        1,
    ),
    (
        "namespace calls",
        "export function go(o: any) { return Array.isArray(Object.entries(o)); }",
        2,
    ),
    (
        "dom",
        "export function go(t: any) { return document.createElement(t); }",
        1,
    ),
    (
        "computed key, receiver chain",
        "export function go(k: any, x: any) { return globalThis.probe[k](x); }",
        1,
    ),
];

#[test]
fn fixed_arity_global_calls_build_no_argument_array() {
    for (label, source, expected) in FIXED {
        let body = ir(source);
        assert_eq!(
            calls(&body, "js_native_language_call").len(),
            expected,
            "{label}: {body}"
        );
        assert!(
            calls(&body, "js_reflect_apply").is_empty(),
            "{label}: {body}"
        );
        let arrays = array_builds(&body);
        assert!(arrays.is_empty(), "{label}: {arrays:?}");
    }
    let body = ir(FIXED[0].1);
    assert!(
        calls(&body, "js_native_language_call")[0].contains("ptr null, i64 0"),
        "arity 0 passes no buffer: {body}"
    );
    let body = ir(FIXED[3].1);
    assert!(
        calls(&body, "js_native_language_call")[0].contains("i64 7)"),
        "arity 7 passes seven values: {body}"
    );
}

/// GetValue (`js_dyn_index_get`) precedes the arguments' own calls: a getter
/// on the global member runs before any argument is evaluated.
#[test]
fn global_call_reads_the_callee_before_the_arguments() {
    let body = ir("export function go(a: any) { return Math.min(Math.abs(a), 1); }");
    let lines: Vec<&str> = body.lines().collect();
    let position = |symbol: &str| {
        lines
            .iter()
            .position(|line| line.contains("call ") && line.contains(&format!("@{symbol}(")))
            .unwrap_or_else(|| panic!("no {symbol}: {body}"))
    };
    let first_get = position("js_dyn_index_get");
    let first_call = position("js_native_language_call");
    // The outer `Math.min` read, the inner `Math.abs` read and call, then the
    // outer call.
    assert_eq!(calls(&body, "js_dyn_index_get").len(), 2, "{body}");
    assert!(first_get < first_call, "{body}");
    let gets: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains("call ") && l.contains("@js_dyn_index_get("))
        .map(|(i, _)| i)
        .collect();
    let invokes: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains("call ") && l.contains("@js_native_language_call("))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(invokes.len(), 2, "{body}");
    assert!(
        gets[0] < gets[1] && gets[1] < invokes[0] && invokes[0] < invokes[1],
        "{body}"
    );
}

#[test]
fn spread_global_calls_keep_the_argument_array() {
    let body = ir("export function go(a: any, xs: any) { return Math.max(a, ...xs); }");
    assert_eq!(calls(&body, "js_reflect_apply").len(), 1, "{body}");
    assert!(calls(&body, "js_native_language_call").is_empty(), "{body}");
}
