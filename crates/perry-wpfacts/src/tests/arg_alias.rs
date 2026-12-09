//! Rule ARGALIAS (`gen::narrow::scope_locals`): a sloppy function with a
//! simple parameter list that references `arguments` gets a mapped
//! arguments object (ECMA-262 10.4.4.7 CreateMappedArgumentsObject): its
//! indices below the formals count are bound to the parameter bindings, so
//! a write of `arguments[i]` (10.4.4.2 [[DefineOwnProperty]], 10.4.4.4
//! [[Set]]) writes the parameter at no write of it in the text, directly,
//! through a callee handed `arguments`, or through a holder it escaped to.
//! No narrowing of such a parameter (a guard, an assignment version, the
//! in-bounds proof) may survive a point where the object can be written.
//! Strict code (10.4.4.6, unmapped), a non-simple parameter list and an
//! arrow (no own `arguments`) keep their narrowings.
use super::*;

const SRC: &str = r#"
class Foo { k = "foo"; }
class Obj { k = "obj"; }
function poke(args: any) { args[0] = new Obj(); }
let held: any = null;
function pokeHeld() { held[0] = new Obj(); }
function t1(a: any) { if (typeof a === "string") { arguments[0] = new Obj(); return a.k; } return "-"; } // t1
function t2(a: any) { if (typeof a === "string") { poke(arguments); return a.k; } return "-"; } // t2
function t3(a: any) { held = arguments; if (typeof a === "string") { pokeHeld(); return a.k; } return "-"; } // t3
function i1(a: any) { if (a instanceof Foo) { arguments[0] = new Obj(); return a.k; } return "-"; } // i1
function i2(a: any) { if (a instanceof Foo) { poke(arguments); return a.k; } return "-"; } // i2
function i3(a: any) { held = arguments; if (a instanceof Foo) { pokeHeld(); return a.k; } return "-"; } // i3
function b1(a: any) { if (a) { arguments[0] = undefined; return a.k; } return "-"; } // b1
function e1(a: any) { if (!(a instanceof Error)) { arguments[0] = new Error("e"); return a.k; } return "-"; } // e1
function b2(a: any) { if (!a) { arguments[0] = new Obj(); return a ? a.k : "falsy"; } return "-"; } // b2
function b3(a: any) { held = arguments; if (!a) { pokeHeld(); return a ? a.k : "falsy"; } return "-"; } // b3
function a1(a: any) { a = new Foo(); arguments[0] = new Obj(); return a.k; } // a1
function a2(a: any) { a = new Foo(); poke(arguments); return a.k; } // a2
function a3(a: any) { held = arguments; a = new Foo(); pokeHeld(); return a.k; } // a3
function s1(a: any) { "use strict"; if (typeof a === "string") { arguments[0] = new Obj(); return a.k; } return "-"; } // s1
function n1(a: any = 0) { if (typeof a === "string") { arguments[0] = new Obj(); return a.k; } return "-"; } // n1
function n2(a: any, ...r: any[]) { if (typeof a === "string") { arguments[0] = new Obj(); return a.k; } return "-"; } // n2
function n3(a: any = 0) { arguments[0] = new Obj(); return a.k; } // n3
function r1(a: any) {
  const g = (b: any) => {
    if (typeof b === "string") {
      arguments[0] = new Obj();
      return b.k // r1b
        + a.k; // r1a
    }
    return "-";
  };
  return g("s");
}
console.log(t1("s"), t2("s"), t3("s"), i1(new Foo()), i2(new Foo()), i3(new Foo()), b1(new Foo()), e1(new Foo()), b2(0), b3(""),
  a1(1), a2(1), a3(1), s1("s"), n1("s"), n2("s"), n3(new Foo()), r1(new Foo()));
"#;

/// A sloppy script (CommonJS by its extension, whatever the cwd).
fn sloppy(src: &str, cfg: FactsConfig) -> ProgramFacts {
    let path = "t.cts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = foreign_code(perry_hir::lower_module(&module, "t", &path).expect("lowers"));
    crate::compute(&[(path, &hir)], &cfg)
}

/// The receivers of the `k` read on the line marked `// <tag>`.
fn receivers(pf: &ProgramFacts, tag: &str) -> Vec<String> {
    let m = SRC.find(&format!("// {tag}\n")).expect("marker");
    let start = SRC[..m].rfind('\n').map_or(0, |i| i + 1) as u32;
    let s: Vec<_> = (pf.sites.iter())
        .filter(|s| !s.is_call && s.key == "k" && (start..m as u32).contains(&s.byte_offset))
        .collect();
    assert!(!s.is_empty(), "no `k` read on the line of {tag}");
    s.iter().flat_map(|s| s.receivers.iter().cloned()).collect()
}

/// Red without the rule (`PERRY_FACTS_ARGALIAS=0`): each guard or
/// assignment version keeps the parameter's value before the write, so
/// `a.k` misses what the arguments object wrote (t1-t3 typeof, b1
/// truthiness, e1 `!(a instanceof Error)` (rule NOT-ERROR), a1-a3
/// assignment). A positive `instanceof` (i1-i3) and a falsy test (b2, b3)
/// narrow nothing an object write could miss; they stay as controls.
#[test]
fn a_mapped_arguments_write_reaches_every_narrowed_read() {
    let pf = sloppy(SRC, FactsConfig::default());
    let mut missing = Vec::new();
    for (tag, want) in [
        ("t1", "t.cts:Obj"),
        ("t2", "t.cts:Obj"),
        ("t3", "t.cts:Obj"),
        ("b1", "primitive:undefined"),
        ("e1", "Error"),
        ("i1", "t.cts:Obj"),
        ("i2", "t.cts:Obj"),
        ("i3", "t.cts:Obj"),
        ("b2", "t.cts:Obj"),
        ("b3", "t.cts:Obj"),
        ("a1", "t.cts:Obj"),
        ("a2", "t.cts:Obj"),
        ("a3", "t.cts:Obj"),
        ("r1a", "t.cts:Obj"),
    ] {
        let r = receivers(&pf, tag);
        eprintln!("{tag}: {r:?}");
        if !r.iter().any(|x| x.contains(want)) {
            missing.push(tag);
        }
    }
    assert!(
        missing.is_empty(),
        "the written value is missing at {missing:?}"
    );
}

/// Strict code, a non-simple parameter list and an arrow's own parameter
/// have no mapped binding: the guard keeps the string alone.
#[test]
fn unmapped_parameters_stay_narrowed() {
    let pf = sloppy(SRC, FactsConfig::default());
    for tag in ["s1", "n1", "n2", "r1b"] {
        let r = receivers(&pf, tag);
        eprintln!("{tag}: {r:?}");
        assert!(
            r.iter().all(|x| x == "primitive:string"),
            "{tag}: receivers {r:?}"
        );
    }
}

const BOUNDS: &str = r#"
function sink(m: number): number { return m & 7; }
function sl(rows: number[]) { let s = 0; for (let i = 0; i < rows.length; i++) { arguments[0] = []; s += sink(rows[i]); } return s; }
function st(rows: number[]) { "use strict"; let s = 0; for (let i = 0; i < rows.length; i++) { arguments[0] = []; s += sink(rows[i]); } return s; }
const xs: number[] = [];
for (let k = 0; k < 4; k++) xs.push(k);
console.log(sl(xs), st(xs));
"#;

/// The in-bounds read proof (`gen/in_bounds.rs`) needs the Array local
/// unwritten since the guard: in the sloppy body `arguments[0] = []`
/// rebinds `rows` to an empty Array after `i < rows.length`, so only the
/// strict body's read is kept.
#[test]
fn a_mapped_write_withdraws_the_in_bounds_read() {
    let cfg = FactsConfig {
        diagnostics: true,
        ..Default::default()
    };
    let d = sloppy(BOUNDS, cfg).dump_text();
    let lines: Vec<&str> = d
        .lines()
        .filter(|l| l.starts_with("# inbounds_read "))
        .collect();
    eprintln!("{lines:#?}");
    let kept = lines.iter().filter(|l| l.contains(" kept=1")).count();
    assert_eq!(kept, 1, "{lines:#?}");
}

/// A non-simple parameter list gets an unmapped `arguments` object
/// (10.4.4.7 maps only for simple lists): its writes never reach a
/// parameter, so the parameter takes neither the written value nor the
/// object's `callee` (the default `0` is its own number).
#[test]
fn an_unmapped_arguments_write_does_not_reach_the_parameter() {
    let pf = sloppy(SRC, FactsConfig::default());
    let r = receivers(&pf, "n3");
    eprintln!("n3: {r:?}");
    assert!(
        r.iter().any(|x| x.contains("t.cts:Foo")),
        "n3: receivers {r:?}"
    );
    assert!(
        !r.iter()
            .any(|x| x.contains("t.cts:Obj") || x.starts_with("fn:")),
        "n3: receivers {r:?}"
    );
}
