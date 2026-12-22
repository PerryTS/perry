use crate::ir::*;

fn lower(statements: &str) -> Vec<Stmt> {
    let source = format!("let n: any, r: any, obj: any, k: any, f: any; {statements}");
    let parsed = perry_parser::parse_typescript(&source, "source_text.ts").unwrap();
    crate::lower_module(&parsed, "source_text", "source_text.ts")
        .unwrap()
        .init
}

/// The text of every nullish check, outermost pattern first.
fn texts(statements: &str) -> Vec<String> {
    let mut texts = Vec::new();
    crate::tdz_check::for_each_stmts_expr(&lower(statements), &mut |expr| {
        if let Expr::NativeMethodCall { method, args, .. } = expr {
            if method == "requireObjectCoercible" {
                let Some(Expr::String(text)) = args.get(2) else {
                    panic!("a check without its text: {args:?}");
                };
                texts.push(text.replace('\x01', "|"));
            }
        }
    });
    texts
}

/// Each expected text is what makes the runtime print Node 26's message.
#[test]
fn a_check_carries_the_words_of_its_message() {
    for (statement, expected) in [
        ("const { a } = null;", "a|null"),
        ("const { a: b, c } = obj.x;", "a|obj.x"),
        ("const { 'a b': b } = obj['x'];", "a b|obj.x"),
        ("const { 1e21: b } = obj[k];", "1e+21|obj[k]"),
        ("const { a } = f(1);", "a|f(...)"),
        ("const { a } = obj[-1];", "a|obj[-1]"),
        ("const { a } = obj?.x;", "a|(intermediate value)"),
        ("const { a } = (obj as any)!;", "a|obj"),
        ("const { a } = n || r;", "a|(n || r)"),
        ("const { '': a } = obj;", "\x02|obj"),
        ("const { '': a = 1 } = obj;", "\x02"),
        (
            "const { 'a\\0\\x01\\x02b': c } = obj;",
            "a\x020\x021\x022b|obj",
        ),
        ("const { a } = obj['\\0'];", "a|obj.\x020"),
        ("const {} = obj.x;", "|obj.x"),
        ("const { ...a } = obj;", "|obj"),
        ("const { [k]: a } = obj;", "|obj"),
        ("const { a = 1 } = obj;", "a"),
        ("const { a: b = 1 } = obj;", "a"),
        ("for (let { a } = obj.x; ;) break;", "a|obj.x"),
        ("for (const { a } of obj) ;", "a|.for"),
        ("try {} catch ({ a }) {}", "a|.catch"),
        ("f(({ a }: any) => a);", "a|"),
        ("f(({}: any) => 1);", "|"),
        (
            "f(({ a }: any = null) => a);",
            "a|(intermediate value)(intermediate value)(intermediate value)",
        ),
        ("({ n } = null as any);", "n|null"),
        ("({ a: n } = obj.x);", "a|obj.x"),
        ("({ ...n } = obj);", "|obj"),
        ("({ [k]: n } = obj);", "|obj"),
        ("({} = obj);", "|obj"),
        ("f(({ n } = obj.x));", "n|obj.x"),
    ] {
        assert_eq!(texts(statement), [expected], "{statement}");
    }
}

#[test]
fn a_nested_pattern_names_its_default_or_its_property() {
    for (statement, expected) in [
        ("const { a: { b } } = obj;", vec!["a|obj", "b"]),
        ("const { a: { b } = n } = obj;", vec!["a|n", "b|n"]),
        ("const { a: {} } = obj;", vec!["a|obj", "a|obj"]),
        ("const { a: { [k]: b } } = obj;", vec!["a|obj", "a|obj"]),
        ("const { a: { ...b } } = obj;", vec!["a|obj", ""]),
        ("const { a: { b: {} } } = obj;", vec!["a|obj", "b", ""]),
        ("const [{ a }] = obj;", vec!["a"]),
        ("const [{}] = obj;", vec![""]),
        ("const [{ a } = n] = obj;", vec!["a|n"]),
        ("({ a: { b: n } = r } = obj);", vec!["a|r", "b|r"]),
        ("({ a: {} } = {});", vec!["a|{}"]),
    ] {
        assert_eq!(texts(statement), expected, "{statement}");
    }
}

/// An assignment's first read throws the same message by itself where V8 words
/// it as a read, and a source that creates its value is never nullish.
#[test]
fn an_assignment_checks_only_what_a_read_does_not_say() {
    for statement in [
        "({ n = 1 } = obj);",
        "({ a: obj.p } = obj);",
        "({ a: n } = { a: 1 });",
        "({ n, r } = { n: r, r: n });",
        "f(({ n } = { n: 1 }));",
        "[{ a: n }] = obj;",
    ] {
        assert!(texts(statement).is_empty(), "{statement}");
    }
}

/// A nested assignment pattern takes its value apart from one temp, so its
/// default runs once however many properties the pattern reads.
#[test]
fn a_nested_assignment_default_is_evaluated_once() {
    let mut calls = 0;
    let stmts = lower("({ a: { n, r } = f() } = {} as any);");
    crate::tdz_check::for_each_stmts_expr(&stmts, &mut |expr| {
        calls += usize::from(matches!(expr, Expr::Call { .. }));
    });
    assert_eq!(calls, 1, "{stmts:#?}");
}
