//! Which definitions of a repeated key a class keeps, and where.

use super::with_last_definitions;
use swc_ecma_ast as ast;

/// Every member as the number its body returns, or `None` when the class is
/// left as it is.
fn kept(body: &str) -> Option<String> {
    let source = format!("class C {{ {body} }}");
    let module = perry_parser::parse_typescript(&source, "keys.ts").expect("parses");
    let ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Class(class))) = &module.body[0] else {
        panic!("a class declaration");
    };
    let text = |member: &ast::ClassMember| {
        let ast::ClassMember::Method(method) = member else {
            panic!("a method");
        };
        // SWC offsets are 1-based.
        let span = method.span;
        let text = &source[span.lo.0 as usize - 1..span.hi.0 as usize - 1];
        text.chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
    };
    let class = with_last_definitions(&class.class)?;
    Some(class.body.iter().map(text).collect::<Vec<_>>().join(" "))
}

#[test]
fn the_last_definition_takes_the_first_place() {
    for (body, order) in [
        ("k(){1} a(){2} k(){3}", "3 2"),
        ("k(){1} a(){2} ['k'](){3} k(){4}", "4 2"),
        ("get k(){1} a(){2} k(){3}", "3 2"),
        ("k(){1} a(){2} get k(){3}", "3 2"),
        ("get k(){1} set k(v){2} a(){3} k(){4}", "4 3"),
        ("set k(v){1} a(){2} get k(){3} get k(){4}", "1 2 4"),
        ("k(){1} a(){2} set k(v){3} get k(){4}", "3 2 4"),
        ("static k(){1} k(){2} static get k(){3}", "3 2"),
        ("k(){1} [Symbol.iterator](){2} k(){3}", "3 2"),
        ("k(){1} static [f()](){2} k(){3}", "3 2"),
        ("static get k(){1} static [f()](){2} static k(){3}", "2 3"),
        ("@d k(){1} a(){2} get b(){3} b(){4} k(){5}", "1 2 4 5"),
    ] {
        assert_eq!(kept(body).as_deref(), Some(order), "{body}");
    }
}

#[test]
fn other_classes_stay_as_they_are() {
    for body in [
        "k(){1} a(){2}",
        "get k(){1} set k(v){2}",
        "k(){1} static k(){2}",
        "k(a: string): void; k(a: any){1}",
        // `f()` may answer `k`.
        "k(){1} [f()](){2} k(){3}",
        // The decorator of a replaced definition runs.
        "@d k(){1} k(){2}",
        "k(){1} @d k(){2}",
    ] {
        assert_eq!(kept(body), None, "{body}");
    }
}
