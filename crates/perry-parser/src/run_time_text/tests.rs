use super::*;

/// The message of the SyntaxError of a function body.
fn error_in(params: &str, body: &str) -> Option<String> {
    let source = format!("(function anonymous({params}\n) {{\n{body}\n}})");
    parse_run_time_text(&source, TextPlace::Global).err()
}

#[test]
fn an_early_error_refuses_the_text() {
    let twice = |name: &str| format!("Identifier '{name}' has already been declared");
    let doubled = "Duplicate parameter name not allowed in this context";
    let illegal_super = "'super' keyword unexpected here";
    let strict = |code: &str| format!("'use strict'; {code}");
    for (params, body, message) in [
        ("a, a", strict("return a"), doubled.to_string()),
        ("a, {a}", String::new(), doubled.to_string()),
        ("", "(a, a) => 1".into(), doubled.to_string()),
        ("", "({ m(a, a) {} })".into(), doubled.to_string()),
        (
            "",
            "function f(a, a) { 'use strict' }".into(),
            doubled.to_string(),
        ),
        ("", strict("arguments = 1"), RESTRICTED.to_string()),
        ("", strict("eval++"), RESTRICTED.to_string()),
        ("", strict("for (eval of []);"), RESTRICTED.to_string()),
        ("eval", strict(""), RESTRICTED.to_string()),
        (
            "",
            "function arguments() { 'use strict' }".into(),
            RESTRICTED.to_string(),
        ),
        (
            "",
            "class A { m() { arguments = 1 } }".into(),
            RESTRICTED.to_string(),
        ),
        ("a", "let a = 1".into(), twice("a")),
        ("[a]", "class a {}".into(), twice("a")),
        ("", "let a; { var a }".into(), twice("a")),
        ("", "const a = 1; function a() {}".into(), twice("a")),
        (
            "",
            strict("{ function a() {} function a() {} }"),
            twice("a"),
        ),
        (
            "",
            "switch (1) { case 1: let a; case 2: let a }".into(),
            twice("a"),
        ),
        ("", "for (let a of []) { var a }".into(), twice("a")),
        ("", "try {} catch (e) { let e }".into(), twice("e")),
        ("", "try {} catch ([e]) { var e }".into(), twice("e")),
        ("", "class A { #x; #x }".into(), twice("#x")),
        (
            "",
            "class A { static get #x() {} set #x(v) {} }".into(),
            twice("#x"),
        ),
        (
            "",
            "class A { #y; m() { this.#x } }".into(),
            "Private field '#x' must be declared in an enclosing class".into(),
        ),
        (
            "",
            "class A { #x; m() { delete this.#x } }".into(),
            "Private fields can not be deleted".into(),
        ),
        ("", "super()".into(), illegal_super.to_string()),
        (
            "",
            "class A { constructor() { super() } }".into(),
            illegal_super.to_string(),
        ),
        (
            "",
            "class A extends B { x = super() }".into(),
            illegal_super.to_string(),
        ),
        ("", "() => super.x".into(), illegal_super.to_string()),
        (
            "",
            strict("if (1) function f() {}"),
            NESTED_FUNCTION.to_string(),
        ),
        (
            "",
            strict("with ({}) {}"),
            "Strict mode code may not include a with statement".into(),
        ),
        (
            "",
            "class A { static prototype() {} }".into(),
            "Classes may not have a static property named 'prototype'".into(),
        ),
        (
            "",
            "import.meta".into(),
            "Cannot use 'import.meta' outside a module".into(),
        ),
    ] {
        assert_eq!(error_in(params, &body), Some(message), "({params}) {body}");
    }
    // No TypeScript, no JSX, and nothing SWC only warns about.
    for body in [
        "a as b",
        "var a: number",
        "enum A {}",
        "<a/>",
        "1++",
        "break",
        "const a",
        "010; 'use strict'; function f() { 'use strict'; 010 }",
    ] {
        assert!(error_in("", body).is_some(), "{body}");
    }
}

#[test]
fn a_text_node_takes_is_taken() {
    for (params, body) in [
        ("a, a", "return a"),
        ("eval", "arguments = eval"),
        ("a", "var a; { let a } function a() {}"),
        ("", "{ function a() {} function a() {} }"),
        ("", "if (1) function f() {} else function f() {}"),
        ("", "for (let a of []) { let a }"),
        ("", "try {} catch (e) { var e }"),
        (
            "",
            "class A { get #x() {} set #x(v) {} m() { return class { f(o) { return o.#x } } } }",
        ),
        (
            "",
            "class A extends B { constructor() { (() => super())() } }",
        ),
        ("", "({ m() { return super.x } })"),
        ("", "return () => new.target"),
        ("", "'use\\x20strict'; with ({}) {}"),
    ] {
        assert_eq!(error_in(params, body), None, "({params}) {body}");
    }
    let own = |place| parse_run_time_text("this.#x; super(); super.x; super[1] = 2", place).is_ok();
    assert!(own(TextPlace::DirectEval) && !own(TextPlace::Global));
}
