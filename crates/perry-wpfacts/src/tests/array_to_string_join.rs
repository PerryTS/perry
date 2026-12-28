//! `Array.prototype.toString` (ECMA-262 23.1.3.36) reads `join` off its
//! receiver, Get(array, "join"), and calls it: on an array too, whose own
//! property or program prototype hides the built-in one. Every ToString of
//! an array runs it (7.1.17 ToString, 7.1.1 ToPrimitive), and so does an
//! outer `join` of an array that holds it (23.1.3.18 step 7.c).

use super::*;

fn facts(src: &str) -> (perry_hir::Module, crate::ProgramFacts) {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(pf.body_reach.complete, "activated");
    (hir, pf)
}

/// Whether `hit` is an active body in `src`.
fn hit_runs(src: &str) -> bool {
    let (hir, pf) = facts(src);
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

/// The ways a program turns an array `a` into a string.
const USES: &[(&str, &str)] = &[
    ("String", "String(a)"),
    ("template", "`${a}`"),
    ("sum", "a + \"\""),
    ("method", "a.toString()"),
    ("borrowed method", "Array.prototype.toString.call(a)"),
    ("concat", "\"x\".concat(a)"),
    ("property key", "({ k: 1 } as any)[a]"),
    ("in", "a in ({ k: 1 } as any)"),
    ("nested join", "[a].join()"),
    ("nested ToString", "String([[a]])"),
    ("equality", "a == \"x\""),
];

/// The ways a program puts `hit` under an array's `join`.
const PUTS: &[(&str, &str)] = &[
    ("assignment", "const a: any = [1]; a.join = hit;"),
    ("typed receiver", "const a = [1]; (a as any).join = hit;"),
    (
        "defineProperty",
        "const a: any = [1]; Object.defineProperty(a, \"join\", { value: hit });",
    ),
    (
        "getter",
        "const a: any = [1]; Object.defineProperty(a, \"join\", { get() { return hit; } });",
    ),
    (
        "computed key",
        "const k: any = [\"jo\", \"in\"].reduce((x, y) => x + y); const a: any = [1]; a[k] = hit;",
    ),
    (
        "Object.assign",
        "const a: any = [1]; Object.assign(a, { join: hit });",
    ),
    (
        "setPrototypeOf",
        "const P: any = Object.create(Array.prototype); P.join = hit; const a: any = [1]; Object.setPrototypeOf(a, P);",
    ),
    (
        "Reflect.construct",
        "function F() {} F.prototype = Object.create(Array.prototype); F.prototype.join = hit; const a: any = Reflect.construct(Array, [], F);",
    ),
    (
        "class",
        "class X extends Array { join(): string { return hit(); } } const a: any = new X();",
    ),
    (
        "Object.keys result",
        "const a: any = Object.keys({ p: 1 }); a.join = hit;",
    ),
];

#[test]
fn every_string_conversion_of_an_array_runs_its_join() {
    let mut missed = Vec::new();
    for (put, setup) in PUTS {
        for (name, e) in USES {
            let src = format!("function hit() {{ return \"j\"; }}\n{setup}\nconsole.log({e});\n");
            if !hit_runs(&src) {
                missed.push(format!("{put} / {name}"));
            }
        }
    }
    assert!(missed.is_empty(), "hit inactive, Node runs it: {missed:?}");
}

#[test]
fn a_join_put_after_the_conversion_was_solved_runs() {
    // The store is met only once the conversion ran a program function.
    assert!(hit_runs(
        r#"
function hit() { return "j"; }
const a: any = [1];
const e: any = { toString() { a.join = hit; return "e"; } };
a.push(e);
console.log(String(a), String(a));
"#
    ));
}

#[test]
fn a_join_no_conversion_reads_stays_inactive() {
    for (name, e) in [
        ("no conversion", "a.length"),
        ("JSON", "JSON.stringify(a)"),
        ("another array", "String([2])"),
    ] {
        let src = format!(
            "function hit() {{ return \"j\"; }}\nconst a: any = [1]; a.join = hit;\nconsole.log({e});\n"
        );
        assert!(!hit_runs(&src), "{name}: hit active, Node never runs it");
    }
    // Another key of the array.
    assert!(!hit_runs(
        "function hit() { return \"j\"; }\nconst a: any = [1]; a.joined = hit;\nconsole.log(String(a));\n"
    ));
}
