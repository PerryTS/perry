//! A class parent is Node's native `AsyncResource` only when its binding is
//! the export of `node:async_hooks` (an import, or a destructuring of
//! `require("async_hooks")`). A program class or stub that happens to be
//! called `AsyncResource` is an ordinary parent: before, the heritage arms
//! matched the bare name and recorded `native_extends` for it, so the
//! program class was ignored.

fn lower(source: &str) -> crate::ir::Module {
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    super::lower_module(&module, "t", "t.ts").expect("source lowers")
}

fn class<'a>(hir: &'a crate::ir::Module, name: &str) -> &'a crate::ir::Class {
    hir.classes
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("{name} is lowered"))
}

fn native() -> Option<(String, String)> {
    Some(("async_hooks".to_string(), "AsyncResource".to_string()))
}

#[test]
fn program_class_named_async_resource_is_a_program_parent() {
    let hir = lower(
        r#"
        class AsyncResource { tag: string; constructor(t: string) { this.tag = t; } }
        class Handler extends AsyncResource { constructor() { super("h"); } }
        const h = new Handler();
        "#,
    );
    let c = class(&hir, "Handler");
    assert!(
        c.native_extends.is_none(),
        "a program class is not the native parent: {c:#?}"
    );
    assert!(
        c.extends.is_some(),
        "the program class is the static parent: {c:#?}"
    );
}

#[test]
fn program_class_named_async_resource_class_expression() {
    let hir = lower(
        r#"
        class AsyncResource { tag = "mine"; }
        const Handler = class Handler extends AsyncResource {};
        const h = new Handler();
        "#,
    );
    let c = class(&hir, "Handler");
    assert!(
        c.native_extends.is_none(),
        "a program class is not the native parent: {c:#?}"
    );
}

#[test]
fn cjs_program_class_named_async_resource_is_a_program_parent() {
    let hir = lower(
        r#"
        function require(specifier: string): any { return undefined; }
        class AsyncResource { runInAsyncScope(fn: any) { return fn(); } }
        class Handler extends AsyncResource {}
        const h = new Handler();
        "#,
    );
    let c = class(&hir, "Handler");
    assert!(
        c.native_extends.is_none(),
        "a program class is not the native parent: {c:#?}"
    );
}

#[test]
fn imported_async_resource_stays_native() {
    for import in [
        r#"import { AsyncResource } from "node:async_hooks";"#,
        r#"import { AsyncResource } from "async_hooks";"#,
        r#"import { AsyncResource as AR } from "node:async_hooks"; const AsyncResourceAlias = 0;"#,
    ] {
        let parent = if import.contains(" as AR") {
            "AR"
        } else {
            "AsyncResource"
        };
        let hir = lower(&format!(
            "{import}\nclass Handler extends {parent} {{ constructor() {{ super(\"h\"); }} }}\nconst h = new Handler();\n"
        ));
        let c = class(&hir, "Handler");
        assert_eq!(
            c.native_extends,
            native(),
            "{import}: the import is the native parent: {c:#?}"
        );
    }
}

#[test]
fn required_async_resource_stays_native() {
    let hir = lower(
        r#"
        const { AsyncResource } = require("node:async_hooks");
        class Handler extends AsyncResource { constructor() { super("h"); } }
        const h = new Handler();
        "#,
    );
    let c = class(&hir, "Handler");
    assert_eq!(
        c.native_extends,
        native(),
        "the require() export is the native parent: {c:#?}"
    );
}
