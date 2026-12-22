//! Every expected text is what Node 26.12.1 prints before " is not a function".

fn hir(src: &str) -> String {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&src, "call_site.ts", &mut cache)
                    .expect("parse should succeed");
            let module = crate::lower_module(&parsed.module, "test", "call_site.ts")
                .expect("lower should succeed");
            format!("{module:?}")
        })
        .expect("spawn lower thread")
        .join()
        .expect("lower thread panicked")
}

fn renders(call: &str, expected: &str) -> bool {
    let module = hir(&format!(
        "const o: any = {{}}; const i: any = 1; const k = \"x\"; let z: any;\n\
         export function f(this: any) {{ return {call}; }}"
    ));
    module.contains(&format!("callee_text: Some({expected:?})"))
}

#[test]
fn a_method_callee_renders_as_v8_prints_it() {
    for (call, expected) in [
        ("o.foo()", "o.foo"),
        ("o.a.b.c()", "o.a.b.c"),
        ("o[\"foo\"]()", "o.foo"),
        ("o[\"a-b\"]()", "o.a-b"),
        ("o[k]()", "o[k]"),
        ("o[1]()", "o[1]"),
        ("o[1.5]()", "o[1.5]"),
        ("o[k + \"y\"]()", "o[(k + \"y\")]"),
        ("(o.foo as any)(1)", "o.foo"),
        ("o.foo!()", "o.foo"),
        ("(o.foo)()", "o.foo"),
        ("o.foo(...[1])", "o.foo"),
        ("this.nope()", "this.nope"),
        ("o?.foo()", "o?.foo"),
        ("o.foo?.()", "o.foo"),
        ("o.a?.[\"b\"].foo()", "o.a?.b.foo"),
        ("o.g().foo()", "o.g(...).foo"),
        ("(0, o.foo)()", "(0 , o.foo)"),
        ("(o.foo || o.bar)()", "(o.foo || o.bar)"),
        ("((o.a || o.b) || o.c)()", "(o.a || o.b || o.c)"),
        ("(o.a || (o.b || o.c))()", "(o.a || (o.b || o.c))"),
        ("(o.a ?? o.b ?? o.c)()", "(o.a ?? o.b ?? o.c)"),
        ("((o.a ?? o.b) ?? o.c)()", "((o.a ?? o.b) ?? o.c)"),
        ("((o.a < o.b) < o.c)()", "((o.a < o.b) < o.c)"),
        ("(o.a == o.b == o.c)()", "((o.a == o.b) == o.c)"),
        ("(o.a in o.b in o.c)()", "((o.a in o.b) in o.c)"),
        (
            "(i ? o.foo : o.bar)()",
            "(intermediate value)(intermediate value)(intermediate value)",
        ),
        ("(z = o.foo)()", "z"),
        ("(\"ab\" as any).foo()", "\"ab\".foo"),
        ("(5 as any).foo()", "5.foo"),
        ("([1, 2] as any).foo()", "[1,2].foo"),
        ("({ q: 1 } as any).foo()", "{(intermediate value)}.foo"),
        ("((() => 1) as any).foo()", "(intermediate value).foo"),
        ("(new Map() as any).foo()", "(intermediate value).foo"),
        ("(!o as any).foo()", "(!o).foo"),
        ("(typeof o as any).foo()", "(typeof o).foo"),
        ("(/x/g as any).foo()", "/x/g.foo"),
    ] {
        assert!(
            renders(call, expected),
            "{call} should render as {expected}"
        );
    }
}

#[test]
fn a_patched_namespace_call_renders_on_both_arms() {
    let module = hir("export function f() { return (Math as any).parseInt(\"1\"); }");
    assert!(
        module.contains("callee_text: Some(\"Math.parseInt\")"),
        "{module}"
    );
}

#[test]
fn a_private_and_a_super_callee_render_as_v8_prints_them() {
    let module = hir(
        "class B { m() { return 1; } }\n\
         export class C extends B { #x: any = 1; p() { return this.#x(); } s() { return (super.m as any).foo(); } }",
    );
    assert!(
        module.contains("callee_text: Some(\"this[#x]\")"),
        "{module}"
    );
    assert!(
        module.contains("callee_text: Some(\"(intermediate value).m.foo\")"),
        "{module}"
    );
}

#[test]
fn a_direct_call_to_a_known_function_carries_no_text() {
    let module = hir("function g() { return 1; }\nexport const r = g();");
    assert!(!module.contains("callee_text: Some(\"g\")"), "{module}");
}

#[test]
fn a_plain_call_and_a_dynamic_new_render_their_callee() {
    for (expr, expected) in [
        ("z()", "z"),
        ("o.g()()", "o.g(...)"),
        ("new o.a()", "o.a"),
        ("new z()", "z"),
        ("new o.a.b(...[1])", "o.a.b"),
        (
            "new (i ? o.a : z)()",
            "(intermediate value)(intermediate value)(intermediate value)",
        ),
    ] {
        assert!(renders(expr, expected), "{expr} should render {expected:?}");
    }
}
