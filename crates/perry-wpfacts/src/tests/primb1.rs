//! PRIMB1: a call of a bound function (ECMA-262 10.4.1.1 [[Call]]) calls
//! its target with the bound `this` and the argument list
//! `boundArgs ++ argumentsList`: the bound arguments are always a prefix,
//! so every argument of the call lands at its own position, shifted by the
//! bound count. The target's parameters hold what the call passes there
//! and nothing else: not the bound function's own `name`/`length`, not the
//! members of `Function.prototype` (the bound value is no array of its
//! arguments), not every primitive kind.
use super::*;

fn one(src: &str) -> ProgramFacts {
    let path = "t.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    crate::compute(&[(path, &hir)], &FactsConfig::default())
}

/// The verdicts and receivers of the reads of `key`, in source order.
fn reads(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut s: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .collect();
    s.sort_by_key(|s| (s.module, s.byte_offset));
    let v: Vec<String> = s
        .iter()
        .map(|s| format!("{:?} {:?}", s.verdict, s.receivers))
        .collect();
    eprintln!("PRIMB1 {key}: {v:?}");
    v
}

fn proven(v: &[String]) -> bool {
    !v.is_empty()
        && v.iter()
            .all(|v| v.starts_with("T0Mono") || v.starts_with("T0Set"))
}

const CLS: &str = "class P { k = 1; j = 3; }\nclass Q { k = 2; j = 4; }\nconst p = new P();\n";

/// The OrbitControls shape: `this.onDown = onDown.bind(this)` as a
/// listener the program's dispatcher calls with its event.
#[test]
fn primb1_bound_listener_param_holds_only_the_passed_event() {
    let src = format!(
        "{CLS}function onDown(this: any, e: any): number {{ return e.k; }}\nconst g = onDown.bind(p);\nconsole.log(g(new Q()));\n"
    );
    let v = reads(&one(&src), "k");
    assert!(proven(&v), "e holds only Q: {v:?}");
}

/// The dispatcher calls the listener through `Function.prototype.call`.
#[test]
fn primb1_bound_listener_called_through_call() {
    let src = format!(
        "{CLS}function onDown(this: any, e: any): number {{ return e.k; }}\nconst g: any = onDown.bind(p);\nconsole.log(g.call(null, new Q()));\n"
    );
    let v = reads(&one(&src), "k");
    assert!(proven(&v), "e holds only Q: {v:?}");
}

/// Bound arguments are a prefix: `a` holds the bound P only, `b` the
/// passed Q only (both proven; each a single class).
#[test]
fn primb1_bound_args_are_a_prefix() {
    let src = format!(
        "{CLS}function h(a: any, b: any): number {{ return a.j + b.k; }}\nconst g = h.bind(null, p);\nconsole.log(g(new Q()));\n"
    );
    let pf = one(&src);
    let (j, k) = (reads(&pf, "j"), reads(&pf, "k"));
    assert!(proven(&j) && proven(&k), "a=P b=Q: {j:?} {k:?}");
    assert!(j.iter().all(|v| !v.contains("Q")), "a never holds Q: {j:?}");
    assert!(k.iter().all(|v| !v.contains("P")), "b never holds P: {k:?}");
}

/// Soundness: a spread argument of the bound call may land at any
/// position past the bound ones: `b` holds what the spread array holds.
#[test]
fn primb1_spread_into_bound_call_keeps_its_elements() {
    let src = format!(
        "{CLS}function h(a: any, b: any): number {{ return b.k; }}\nconst g = h.bind(null, p);\nconst xs: any[] = [new Q(), 5];\nconsole.log(g(...xs));\n"
    );
    let v = reads(&one(&src), "k");
    assert!(
        v.iter().any(|v| v.contains("Q")),
        "b may hold the spread's Q: {v:?}"
    );
}

/// Soundness: the target's `arguments` object sees the bound and the
/// passed arguments.
#[test]
fn primb1_arguments_of_bound_target_sees_every_argument() {
    let src = format!(
        "{CLS}function h(this: any): number {{ return arguments[1].k; }}\nconst g: any = h.bind(null, p);\nconsole.log(g(new Q()));\n"
    );
    let v = reads(&one(&src), "k");
    assert!(
        v.iter().any(|v| v.contains("Q")),
        "arguments[1] is Q: {v:?}"
    );
}
