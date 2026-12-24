//! A private static field of a class evaluated in a function
//! (`Expr::ClassExprFresh::named_statics`) is stored under the key its reads
//! use, the class's private key (ECMA-262 DefineField: a Private Name goes to
//! PrivateFieldAdd). Stored under the public key `#x`, no read found it: the
//! read was claimed to give no value and what it calls was claimed never to run.
use super::*;

fn hit_runs(src: &str) -> bool {
    let src = format!("function hit() {{ return 1; }}\n{src}");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(pf.body_reach.complete, "activated");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

#[test]
fn a_private_static_of_an_evaluated_class_is_read() {
    let missed = [
        (
            "declaration",
            "const f = (n: number) => { class H { static #q = { go: () => hit() + n }; static p() { return H.#q.go(); } } return H; };\nconsole.log(f(1).p(), f(2).p());",
        ),
        (
            "expression",
            "const f = (n: number) => { const K = class { static #q = { go: () => hit() + n }; static p() { return K.#q.go(); } }; return K; };\nconsole.log(f(1).p(), f(2).p());",
        ),
        (
            "through this",
            "const f = (n: number) => { class H { static #q = { go: () => hit() + n }; static p() { return this.#q.go(); } } return H; };\nconsole.log(f(1).p(), f(2).p());",
        ),
        (
            "nested",
            "const f = (n: number) => { class O { static mk() { class I { static #q = { go: () => hit() + n }; static p() { return I.#q.go(); } } return I; } } return O; };\nconsole.log(f(1).mk().p(), f(2).mk().p());",
        ),
        (
            "static block",
            "const f = (n: number) => { class H { static #q = { go: () => hit() + n }; static out: any; static { H.out = H.#q.go(); } } return H; };\nconsole.log(f(1).out, f(2).out);",
        ),
        (
            "private static accessor",
            "const f = (n: number) => { class H { static #q = { go: () => hit() + n }; static get #a() { return H.#q; } static p() { return H.#a.go(); } } return H; };\nconsole.log(f(1).p(), f(2).p());",
        ),
        (
            "public static, control",
            "const f = (n: number) => { class H { static q = { go: () => hit() + n }; static p() { return H.q.go(); } } return H; };\nconsole.log(f(1).p(), f(2).p());",
        ),
    ]
    .into_iter()
    .filter(|(_, src)| !hit_runs(src))
    .map(|(what, _)| what)
    .collect::<Vec<_>>();
    assert!(missed.is_empty(), "{missed:?}");
}

/// Control: a public static `"#q"` is another key, a read of `#q` misses it.
#[test]
fn a_public_static_of_that_spelling_is_another_key() {
    assert!(!hit_runs(
        "const f = (n: number) => { class H { static #q: any = { go: () => n }; static [\"#q\"] = { go: () => hit() }; static p() { return H.#q.go(); } } return H; };\nconsole.log(f(1).p(), f(2).p());"
    ));
}
