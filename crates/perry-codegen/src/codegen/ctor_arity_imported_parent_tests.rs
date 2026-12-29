//! A class without a constructor below an imported one: its constructor hands
//! that parent the lists it takes and installs every field below it.
use crate::{CompileOptions, ImportedClass, compile_module};

fn ir(has_rest: bool, has_arguments: bool) -> String {
    let source = r#"
        import { Base } from "./base.ts";
        function mark(n: any) { return [n]; }
        class Mid extends Base { m = mark(1); }
        export class Leaf extends Mid { l = mark(2); again() { return new (Leaf as any)(3, 4); } }
        export const made = new Leaf();
    "#;
    let ast = perry_parser::parse_typescript(source, "leaf.ts").unwrap();
    let module = perry_hir::lower_module(&ast, "leaf", "leaf.ts").unwrap();
    let base = ImportedClass {
        constructor_param_count: 1 + usize::from(has_rest) + usize::from(has_arguments),
        has_own_constructor: true,
        constructor_has_rest: has_rest,
        constructor_has_synthetic_arguments: has_arguments,
        constructor_reads_new_target: true,
        ..crate::expr::super_constructor::no_heritage_tests::same_named_import("Base")
    };
    let options = CompileOptions {
        emit_ir_only: true,
        imported_classes: vec![base],
        ..Default::default()
    };
    String::from_utf8(compile_module(&module, options).unwrap()).unwrap()
}

fn body<'a>(ir: &'a str, name: &str) -> &'a str {
    let head = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains(name))
        .unwrap_or_else(|| panic!("no {name} in\n{ir}"));
    let start = ir.find(head).unwrap();
    &ir[start..start + ir[start..].find("\n}").unwrap()]
}

#[test]
fn every_field_below_the_imported_constructor_is_installed_after_it() {
    let ir = ir(false, false);
    let leaf = body(&ir, "__Leaf_constructor(");
    let parent = leaf.find("@unit_ts__Base_constructor(").expect(leaf);
    assert!(!leaf[..parent].contains("__mark("), "{leaf}");
    assert_eq!(leaf[parent..].matches("__mark(").count(), 2, "{leaf}");
}

#[test]
fn the_caller_packs_the_lists_the_imported_constructor_takes() {
    for (has_rest, has_arguments) in [(false, false), (true, false), (false, true), (true, true)] {
        let ir = ir(has_rest, has_arguments);
        let lists = usize::from(has_rest) + usize::from(has_arguments);
        let again = body(&ir, "__again(");
        let call = again.find("__Leaf_constructor(").expect(again);
        assert_eq!(
            again[..call].matches("@js_array_alloc(").count(),
            lists,
            "{again}"
        );
        // Mid and Leaf take the same lists when the runtime constructs them.
        let flags = "call void @js_register_class_constructor_flags(";
        assert_eq!(ir.matches(flags).count(), 2 * usize::from(lists > 0));
    }
}
