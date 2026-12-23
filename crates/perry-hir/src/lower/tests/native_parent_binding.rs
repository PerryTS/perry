//! A class parent is a node module's native class only when its binding is
//! that module's export of the name, or the default import of `node:events`,
//! which is `EventEmitter` itself. A package's or the program's own class of
//! the same name is read at the class definition instead.

fn lower(source: &str) -> crate::ir::Module {
    let module = perry_parser::parse_typescript(source, "t.ts").expect("source parses");
    super::lower_module(&module, "t", "t.ts").expect("source lowers")
}

/// The class `Q` of `source`.
fn q(source: &str) -> crate::ir::Class {
    lower(source)
        .classes
        .into_iter()
        .find(|c| c.name == "Q")
        .unwrap_or_else(|| panic!("Q is lowered: {source}"))
}

/// The two forms reach separate heritage arms (`lower_class_decl`,
/// `lower_class_from_ast`).
fn forms(parent: &str) -> [String; 2] {
    [
        format!("class Q extends {parent} {{}}\nnew Q();"),
        format!("const Q = class Q extends {parent} {{}};\nnew Q();"),
    ]
}

#[test]
fn a_module_export_is_the_native_parent() {
    for (import, local, tag) in [
        (
            "import { EventEmitter } from \"node:events\";",
            "EventEmitter",
            ("events", "EventEmitter"),
        ),
        (
            "import { EventEmitter as E } from \"events\";",
            "E",
            ("events", "EventEmitter"),
        ),
        (
            "import { EventEmitterAsyncResource } from \"events\";",
            "EventEmitterAsyncResource",
            ("events", "EventEmitterAsyncResource"),
        ),
        (
            "import { ReadableStream } from \"node:stream/web\";",
            "ReadableStream",
            ("readable_stream", "ReadableStream"),
        ),
        ("", "WritableStream", ("writable_stream", "WritableStream")),
        (
            "import { Readable } from \"stream\";",
            "Readable",
            ("node_stream", "Readable"),
        ),
    ] {
        for form in forms(local) {
            let c = q(&format!("{import}\n{form}"));
            assert_eq!(
                c.native_extends,
                Some((tag.0.to_string(), tag.1.to_string())),
                "{import} {form}: {c:#?}"
            );
        }
    }
}

/// The default export of `node:events` is `EventEmitter`, under any local name.
/// Its export cell is read ahead of the class, as a named import's is.
#[test]
fn the_events_default_import_is_the_native_event_emitter() {
    for name in ["EventEmitter", "E", "ReadableStream"] {
        for source in ["node:events", "events"] {
            for form in forms(name) {
                let program = format!("import {name} from \"{source}\";\n{form}");
                let native = Some(("events".to_string(), "EventEmitter".to_string()));
                assert_eq!(q(&program).native_extends, native, "{program}");
                let init = format!("{:?}", lower(&program).init);
                assert!(
                    init.contains("js_native_module_named_esm_export_value"),
                    "{program}: {init}"
                );
            }
        }
    }
    let unused = lower("import E from \"events\";\nnew E();");
    let init = format!("{:?}", unused.init);
    assert!(!init.contains("named_esm_export_value"), "{init}");
}

/// Codegen finds the native parent by its export's name, which a class of the
/// program may hold: the parent is then the evaluated binding.
#[test]
fn a_program_class_with_the_export_name_leaves_the_parent_to_its_binding() {
    let imports = [
        ("import E from \"node:events\";", "EventEmitter"),
        (
            "import { EventEmitter as E } from \"events\";",
            "EventEmitter",
        ),
        (
            "import { AsyncResource as E } from \"async_hooks\";",
            "AsyncResource",
        ),
        ("import { Readable as E } from \"node:stream\";", "Readable"),
    ];
    for (import, export) in imports {
        for own in [
            format!("class {export} {{}}"),
            format!("const {export} = class {{}};"),
            format!("const table = {{ {export}: class {{}} }};"),
            format!("function f() {{ class {export} {{}} return {export}; }}"),
            format!("import {{ {export} }} from \"./own\";"),
            format!("import {{ {export} as Own }} from \"./own\";"),
        ] {
            for form in forms("E") {
                for body in [format!("{own}\n{form}"), format!("{form}\n{own}")] {
                    let program = format!("{import}\n{body}");
                    let c = q(&program);
                    assert!(c.native_extends.is_none(), "{program}: {c:#?}");
                    assert_ne!(c.extends_name.as_deref(), Some(export), "{program}: {c:#?}");
                    assert!(c.extends_expr.is_some(), "{program}: {c:#?}");
                }
            }
        }
        for form in forms("E") {
            for types in [
                format!("import type {{ {export} }} from \"./own\";"),
                format!("import {{ type {export}, own }} from \"./own\";"),
                format!("import {{ type {export} as Own, own }} from \"./own\";"),
            ] {
                let program = format!("{import}\n{types}\nclass Other {{}}\n{form}");
                assert!(q(&program).native_extends.is_some(), "{program}");
            }
        }
    }
}

#[test]
fn a_default_import_is_an_evaluated_parent() {
    for name in [
        "EventEmitter",
        "EventEmitterAsyncResource",
        "ReadableStream",
        "WritableStream",
        "TransformStream",
    ] {
        for source in ["./my-class", "some-package"] {
            for form in forms(name) {
                let program = format!("import {name} from \"{source}\";\n{form}");
                let c = q(&program);
                assert!(c.native_extends.is_none(), "{program}: {c:#?}");
                assert!(c.extends_expr.is_some(), "{program}: {c:#?}");
            }
        }
    }
}

/// Codegen finds a native base by `extends_name`: an events name that binds
/// something else leaves none.
#[test]
fn an_events_name_with_another_binding_leaves_no_static_parent_name() {
    for form in forms("EventEmitter") {
        let c = q(&format!(
            "import EventEmitter from \"some-package\";\n{form}"
        ));
        assert_eq!(c.extends_name, None, "{c:#?}");
    }
}

#[test]
fn a_program_class_with_a_native_name_is_the_static_parent() {
    for name in ["EventEmitter", "ReadableStream", "Readable"] {
        let c = q(&format!(
            "class {name} {{}}\nclass Q extends {name} {{}}\nnew Q();"
        ));
        assert!(c.native_extends.is_none(), "{name}: {c:#?}");
        assert!(c.extends.is_some(), "{name}: {c:#?}");
    }
}
