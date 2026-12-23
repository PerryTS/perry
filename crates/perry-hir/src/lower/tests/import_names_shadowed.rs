//! A class, enum, function or local nearer than an import of the same name is
//! what a reference reads, and once it leaves scope the import is again. The
//! class and enum tables are module-wide, so both directions need checking.

use crate::ir::Module;

fn lower(source: &str) -> Module {
    let ast = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    super::lower_module(&ast, "t", "t.ts").expect("source lowers")
}

fn init(source: &str) -> String {
    format!("{:?}", lower(source).init)
}

const IMPORTS: &str = r#"
    import { EventEmitter } from "node:events";
    import * as path from "node:path";
    import { Dep } from "./dep";
"#;

#[test]
fn a_block_class_hides_a_native_import() {
    let inside = init(&format!(
        "{IMPORTS} {{ class EventEmitter {{}} new EventEmitter(); }}"
    ));
    assert!(
        inside.contains(r#"class_name: "EventEmitter$0""#),
        "{inside}"
    );
    assert!(!inside.contains(r#"NativeModuleRef("events")"#), "{inside}");

    let after = init(&format!(
        "{IMPORTS} {{ class EventEmitter {{}} }} new EventEmitter();"
    ));
    assert!(after.contains(r#"NativeModuleRef("events")"#), "{after}");
    assert!(!after.contains("EventEmitter$0"), "{after}");
}

#[test]
fn a_block_class_expression_does_not_take_the_import_name() {
    for name in ["Dep", "EventEmitter"] {
        let module = lower(&format!("{IMPORTS} {{ const {name} = class {{}}; }}"));
        assert!(
            module.classes.iter().all(|class| class.name != name),
            "the class is registered under the import's name {name}"
        );
        // The control: a name no import binds stays the registration key.
        let module = lower(&format!("{IMPORTS} {{ const Free = class {{}}; }}"));
        assert!(module.classes.iter().any(|class| class.name == "Free"));
    }
}

#[test]
fn a_block_enum_is_the_binding_only_in_its_block() {
    let source = format!("{IMPORTS} {{ enum Dep {{ tag = 7 }} Dep.tag; }}");
    let inside = init(&source);
    assert!(inside.contains("EnumMember"), "{inside}");

    let after = init(&format!("{IMPORTS} {{ enum Dep {{ tag = 7 }} }} Dep.tag;"));
    assert!(!after.contains("EnumMember"), "{after}");
}

#[test]
fn a_local_hides_a_native_namespace_import() {
    for shadowed in [
        "((path: any) => path.sep)({});",
        "try {} catch (path: any) { path.sep; }",
        "{ class path { static sep = 1; } path.sep; }",
        "{ function path() {} (path as any).sep; }",
    ] {
        let hir = init(&format!("{IMPORTS} {shadowed}"));
        assert!(!hir.contains("PathSep"), "{shadowed}: {hir}");
        let hir = init(&format!("{IMPORTS} {shadowed} path.sep;"));
        assert!(hir.contains("PathSep"), "after {shadowed}: {hir}");
    }
}

#[test]
fn a_nearer_binding_hides_an_enum() {
    let body = |source: &str| format!("{:?}", lower(source).functions);
    for shadowed in [
        "enum E { A = 1 } function f(E: any) { return E.A; }",
        "enum E { A = 1 } function f(E: any) { return E[0]; }",
        "enum E { A = 1 } function f() { const E: any = {}; return E.A; }",
        "{ enum E { A = 1 } } function f(E: any) { return E.A; }",
    ] {
        let hir = body(shadowed);
        assert!(
            !hir.contains("EnumMember") && !hir.contains("String(\"A\")"),
            "{shadowed}: {hir}"
        );
    }
    for read in [
        "enum E { A = 1 } function f() { return E.A; }",
        "function f() { return E.A; } enum E { A = 1 }",
        "function f() { enum E { A = 1 } return E.A; }",
        "declare enum E { A = 1 } function f() { return E.A; }",
        "enum E { A = 1 } namespace E { export const b = 2; } function f() { return E.A; }",
        "namespace E { export const b = 2; } enum E { A = 1 } function f() { return E.A; }",
    ] {
        assert!(body(read).contains("EnumMember"), "{read}");
    }
}

#[test]
fn a_value_binding_does_not_hide_an_imported_class_type() {
    let hir = format!(
        "{:?}",
        lower(
            "import { Stack } from './stack'; \
             function f(Stack: any, value: Stack) { return [value.find('key'), value.push('key')]; }"
        )
        .functions
    );
    assert!(
        !hir.contains("ArrayFind") && !hir.contains("ArrayPush"),
        "{hir}"
    );
}
