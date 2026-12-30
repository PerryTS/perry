//! R-PROTO-CALL (`derive::site::proto_call`): `SiteFacts::proto_body` names the
//! one function expression a call through a prototype object runs.
use super::*;

/// Per call of `key`: whether it names a body.
fn named(src: &str, sabotage: &str, key: &str) -> Vec<bool> {
    let vars = [("PERRY_FACTS_SABOTAGE", sabotage)];
    crate::provenance::with_env(&vars, || {
        let ast = perry_parser::parse_typescript(src, "a.ts").expect("parses");
        let hir = perry_hir::lower_module(&ast, "a.ts", "a.ts").expect("lowers");
        let cfg = FactsConfig::default();
        let pf = crate::compute(&[("a.ts".to_string(), &hir)], &cfg);
        let v: Vec<bool> = (pf.sites.iter())
            .filter(|s| s.key == key && s.is_call)
            .map(|s| s.proto_body.is_some())
            .collect();
        assert!(!v.is_empty(), "no call of .{key} in\n{src}");
        v
    })
}

#[track_caller]
fn check(src: &str, key: &str, want: bool) {
    let got = named(src, "", key);
    assert!(
        got.iter().all(|&b| b == want),
        "{got:?} for .{key} in\n{src}"
    );
}

const HEAD: &str = "function P(n) { this.n = n; }\n";

#[test]
fn one_function_expression_on_a_prototype() {
    for (body, call) in [
        (
            "P.prototype.m = function (a) { return a };",
            "new P(1).m(2);",
        ),
        ("P.prototype.m = () => 1;", "new P(1).m();"),
        ("P.prototype.m = async function () { };", "new P(1).m();"),
        (
            "P.prototype = { m: function () { return 1 } };",
            "new P(1).m();",
        ),
    ] {
        check(&format!("{HEAD}{body}\n{call}"), "m", true);
    }
    // `undefined` beside the objects throws at the read.
    check(
        &format!(
            "{HEAD}P.prototype.m = function () {{ }};\nfor (const o of [new P(1), undefined]) o.m();"
        ),
        "m",
        true,
    );
    check(
        "class C { n = 1 }\nC.prototype.m = function () { return this.n };\nnew C().m();",
        "m",
        true,
    );
    check(
        "class C { n = 1 }\nC.prototype.m = function () { return this.n };\n\
         class D extends C { }\nfor (const o of [new C(), new D()]) o.m();",
        "m",
        true,
    );
}

#[test]
fn a_call_that_may_run_something_else_names_none() {
    let m = "P.prototype.m = function (a) { return 1 };\n";
    for rest in [
        // Another function under the key, stored by an argument.
        "const p = new P(1); p.m((P.prototype.m = function () { return 2 }, 1));",
        // An own key on the receiver.
        "const p = new P(1); p.m((p.m = function () { return 2 }, 1));",
        // No key any more, an accessor, another prototype.
        "const p = new P(1); p.m(delete P.prototype.m);",
        "const p = new P(1); p.m(Object.defineProperty(P.prototype, \"m\", { get() { return () => 2 } }));",
        "const p = new P(1); Object.setPrototypeOf(p, { m() { return 2 } }); p.m(1);",
        // Receivers that hold no object, or one of another kind.
        "for (const o of [new P(1), 5]) o.m(1);",
        "for (const o of [new P(1), { m() { return 2 } }]) o.m(1);",
    ] {
        check(&format!("{HEAD}{m}{rest}"), "m", false);
    }
    // The store may not have run.
    check(
        &format!("{HEAD}if (process.argv.length > 9) {m}new P(1).m(1);"),
        "m",
        false,
    );
}

#[test]
fn a_body_that_takes_more_names_none() {
    for f in [
        "function (...r) { return r }",
        "function () { return arguments.length }",
        "declared",
    ] {
        let src = format!(
            "{HEAD}function declared() {{ return 1 }}\nP.prototype.m = {f};\nnew P(1).m(1);"
        );
        check(&src, "m", false);
    }
    // The class body's own method, and an own data property.
    check("class C { m() { return 1 } }\nnew C().m();", "m", false);
    check(
        "function P() { this.m = function () { return 1 } }\nnew P().m();",
        "m",
        false,
    );
}

#[test]
fn a_call_before_the_store() {
    let src = format!(
        "{HEAD}const p = new P(1);\nconst early = () => p.m();\ntry {{ early() }} catch {{ }}\n\
         P.prototype.m = function () {{ return 1 }};\nearly();"
    );
    check(&src, "m", false);
    assert_eq!(named(&src, "protofill-close", "m"), [true]);
}
