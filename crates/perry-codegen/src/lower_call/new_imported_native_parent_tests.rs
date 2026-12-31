//! `new C(...)` of an imported class below a native parent runs the symbol of
//! `C`'s constructor. This module has no body for it: a site that initializes
//! the native parent itself skips the body and the field initializers.
use crate::{CompileOptions, ImportedClass, compile_module};

fn ir(parent: &str) -> String {
    let source = r#"
        import { C } from "./c.ts";
        export const made = new C("t");
    "#;
    let ast = perry_parser::parse_typescript(source, "main.ts").unwrap();
    let module = perry_hir::lower_module(&ast, "main", "main.ts").unwrap();
    let class = ImportedClass {
        constructor_param_count: 1,
        has_own_constructor: true,
        has_instance_fields: true,
        parent_name: Some(parent.to_string()),
        ..crate::expr::super_constructor::no_heritage_tests::same_named_import("C")
    };
    let options = CompileOptions {
        emit_ir_only: true,
        imported_classes: vec![class],
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, options).unwrap()).unwrap()
}

#[test]
fn the_imported_constructor_owns_the_native_parent() {
    for parent in [
        "Readable",
        "Writable",
        "Duplex",
        "Transform",
        "PassThrough",
        "EventEmitter",
        "AsyncResource",
        "Gzip",
        "Map",
        "Array",
        "Error",
        "Promise",
        "Uint8Array",
        "URL",
        "URLSearchParams",
        "Request",
        "ReadableStream",
    ] {
        let ir = ir(parent);
        let calls = |name: &str| {
            ir.lines()
                .filter(|line| line.contains(" call ") && line.contains(name))
                .count()
        };
        assert_eq!(calls("@unit_ts__C_constructor("), 1, "{parent}:\n{ir}");
        assert_eq!(calls("_subclass_init"), 0, "{parent}:\n{ir}");
    }
}
