//! Which member keys a constant of the statement list names.

use crate::ir::Class;
use swc_ecma_ast as ast;

fn classes(source: &str) -> Vec<Class> {
    let ast = perry_parser::parse_typescript(source, "keys.ts").expect("parses");
    crate::lower_module(&ast, "keys", "keys.ts")
        .expect("lowers")
        .classes
}

fn evaluated(source: &str) -> bool {
    let classes = classes(source);
    let class = classes.iter().find(|c| c.name == "C").expect("class C");
    class.has_evaluated_members() || class.fields.iter().any(|f| f.key_expr.is_some())
}

#[test]
fn a_constant_of_the_list_names_the_member() {
    for source in [
        "const K = 'k'; class C { get [K]() { return 1 } } new C();",
        "export const K = 'k'; export class C { [K]() { return 1 } }",
        "const K = 'k' as const; export default class C { get [K]() { return 1 } }",
        "function f() { const K = 'k'; class C { get [K]() { return 1 } } return new C() } f();",
    ] {
        assert!(!evaluated(source), "{source}");
    }
}

#[test]
fn the_getter_is_the_named_one() {
    let classes = classes("const K = 'k'; class C { get [K]() { return 1 } } new C();");
    let class = classes.iter().find(|c| c.name == "C").expect("class C");
    assert!(class.getters.iter().any(|(name, _)| name == "k"));
    assert!(!class.has_evaluated_accessor());
}

#[test]
fn any_other_key_stays_evaluated() {
    for source in [
        // Not a constant.
        "let K = 'k'; class C { get [K]() { return 1 } } new C();",
        "const K = String('k'); class C { get [K]() { return 1 } } new C();",
        // Read in its dead zone.
        "class C { get [K]() { return 1 } } const K = 'k'; new C();",
        "function f() { class C { get [K]() { return 1 } } return new C() } const K = 'k'; f();",
        // Another scope: the key may be read before the constant has a value.
        "const K = 'k'; { let K = 'j'; class C { get [K]() { return 1 } } new C() }",
        "const K = 'k'; function f(K: string) { class C { get [K]() { return 1 } } return new C() } f('j');",
        // Names that brackets change.
        "const K = 'constructor'; class C { [K]() { return 1 } } new C();",
    ] {
        assert!(evaluated(source), "{source}");
    }
}

#[test]
fn a_name_that_brackets_change_stays_evaluated() {
    for key in [
        "#k",
        "",
        "__proto__",
        "prototype",
        "01",
        "7",
        "-0",
        "+1",
        ".5",
    ] {
        let source = format!("const K = '{key}'; class C {{ [K]() {{ return 1 }} }} new C();");
        assert!(evaluated(&source), "{source}");
    }
    for key in ["name", "length"] {
        let source = |form: &str| {
            format!("const K = '{key}'; class C {{ {form}() {{ return 1 }} }} new C();")
        };
        assert!(evaluated(&source("static [K]")), "static {key}");
        assert!(evaluated(&source("static get [K]")), "static get {key}");
        assert!(!evaluated(&source("[K]")), "{key}");
    }
}

#[test]
fn a_static_member_stays_behind_an_evaluated_one() {
    // The keys that are still names after the rewrite.
    let left = |members: &str| {
        let source = format!("const K = 'k', D = String('d'); class C {{ {members} }}");
        let ast = perry_parser::parse_typescript(&source, "keys.ts").expect("parses");
        let module = super::name_constant_member_keys(&ast).unwrap_or(ast);
        let Some(ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Class(c)))) = module.body.last()
        else {
            panic!("class C is last");
        };
        c.class.body.iter().filter_map(super::member_key).count()
    };
    assert_eq!(left("static [K]() {}"), 0);
    assert_eq!(left("static [D]() {} static [K]() {}"), 2);
    assert_eq!(left("static [K]() {} static [D]() {}"), 1);
    assert_eq!(left("static get [D]() {} static get [K]() {}"), 2);
    assert_eq!(left("[D]() {} static [K]() {} [K]() {}"), 1);
}
