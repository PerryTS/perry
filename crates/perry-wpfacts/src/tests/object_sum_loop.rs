//! Rule OBJECT-TO-STRING under rule M5b's bound (ECMA-262 13.15.3, 7.1.1):
//! a sum of constant texts beside an object's "[object Object]" is spelled
//! out exactly, but not when it is fed its own earlier results, or every
//! round of the solve spells one longer text and the solve never ends.
//! The bound is one of work, not of time.

/// (was the work bound passed, the solve's work)
fn work(src: &str) -> (bool, u64) {
    let src: &'static str = Box::leak(src.to_string().into_boxed_str());
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 200_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    (g.m.work_exceeded(), g.m.work_total())
}

const SUMS: [&str; 6] = [
    "m + \" u\"",
    "\"u \" + m",
    "\"<\" + m + \">\"",
    "m + \" \" + undefined",
    "m + (process.argv.length > 2 ? \"a\" : \"b\")",
    "m + m",
];

/// The loop body `to = <sum>` with `m` an object: `m` is fed its own
/// results (`to` is `m`), or never changes (`to` is `q`).
fn sum_loop(to: &str, sum: &str) -> (bool, u64) {
    work(&format!(
        "let m: any = {{}};\nlet q: any = 0;\nfor (const a of process.argv) {to} = {sum};\nconsole.log(m, q);\n"
    ))
}

#[test]
fn a_sum_fed_its_own_results_beside_an_object_ends() {
    for sum in SUMS {
        let (over, fed) = sum_loop("m", sum);
        assert!(!over, "m = {sum}: the solve passed its bound (work {fed})");
        let (_, once) = sum_loop("q", sum);
        assert!(fed < 2 * once, "m = {sum}: work {fed}, not fed back {once}");
    }
}
