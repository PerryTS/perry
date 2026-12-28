//! An exported class or function declaration is a mutable binding (ECMA-262
//! 15.7.15, 13.15.2) and importers read that binding (16.2.1.6.3
//! ResolveExport). A declaration its module assigns is therefore exported as
//! its mutable module local, a variable export, and not as the declaration.

use perry_hir::{Export, Expr, Module, Stmt, lower_module};
use perry_parser::parse_typescript;

fn lower(source: &str) -> Module {
    let parsed = parse_typescript(source, "exports.ts").expect("parse");
    lower_module(&parsed, "exports", "exports.ts").expect("lower")
}

/// The mutable module local named `name` and what seeds it.
fn binding<'a>(module: &'a Module, name: &str) -> Option<&'a Expr> {
    module.init.iter().find_map(|stmt| match stmt {
        Stmt::Let {
            name: n,
            mutable: true,
            init: Some(init),
            ..
        } if n == name => Some(init),
        _ => None,
    })
}

fn exports(module: &Module, local: &str, exported: &str) -> bool {
    module.exports.iter().any(
        |e| matches!(e, Export::Named { local: l, exported: x } if l == local && x == exported),
    )
}

fn class_is_exported(module: &Module, name: &str) -> bool {
    module
        .classes
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("class {name}"))
        .is_exported
}

fn function_is_exported(module: &Module, name: &str) -> bool {
    module
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("function {name}"))
        .is_exported
}

fn variable(module: &Module, name: &str) -> bool {
    module.exported_objects.iter().any(|n| n == name)
}

fn function_export(module: &Module, name: &str) -> bool {
    module.exported_functions.iter().any(|(n, _)| n == name)
}

#[test]
fn an_assigned_export_class_is_a_variable_export() {
    let m =
        lower("export class Ev {}\nexport class Ot {}\nexport const swap = () => { Ev = Ot; };");
    assert!(matches!(binding(&m, "Ev"), Some(Expr::ClassRef(c)) if c == "Ev"));
    assert!(!class_is_exported(&m, "Ev"));
    assert!(exports(&m, "Ev", "Ev") && variable(&m, "Ev"));
    // The class nothing assigns stays a class export.
    assert!(binding(&m, "Ot").is_none());
    assert!(class_is_exported(&m, "Ot") && !variable(&m, "Ot"));
}

#[test]
fn an_assigned_export_function_is_a_variable_export() {
    let m = lower("export function f() { return 1; }\nexport function g() { return 2; }\nf = g;");
    assert!(matches!(binding(&m, "f"), Some(Expr::FuncRef(_))));
    assert!(!function_is_exported(&m, "f") && !function_export(&m, "f"));
    assert!(exports(&m, "f", "f") && variable(&m, "f"));
    assert!(binding(&m, "g").is_none());
    assert!(function_is_exported(&m, "g") && function_export(&m, "g") && !variable(&m, "g"));
}

#[test]
fn an_export_clause_names_the_assigned_binding() {
    for source in [
        "class Ev {}\nfunction f() {}\nexport { Ev as Base, f as g };\nEv = null; f = null;",
        "export { Ev as Base, f as g };\nclass Ev {}\nfunction f() {}\nconst w = () => { Ev = null; f = null; };",
    ] {
        let m = lower(source);
        assert!(!class_is_exported(&m, "Ev"), "{source}");
        assert!(
            !function_is_exported(&m, "f") && !function_export(&m, "g"),
            "{source}"
        );
        assert!(
            exports(&m, "Ev", "Base") && exports(&m, "f", "g"),
            "{source}"
        );
        for name in ["Ev", "Base", "f", "g"] {
            assert!(variable(&m, name), "{name}: {source}");
        }
    }
}

#[test]
fn a_named_default_declaration_exports_its_binding() {
    let m = lower("export default class Ev {}\nEv = null;");
    assert!(matches!(binding(&m, "Ev"), Some(Expr::ClassRef(c)) if c == "Ev"));
    assert!(!class_is_exported(&m, "Ev"));
    assert!(exports(&m, "Ev", "default") && variable(&m, "default"));

    let m = lower("export default function f() {}\nf = null;");
    assert!(matches!(binding(&m, "f"), Some(Expr::FuncRef(_))));
    assert!(!function_is_exported(&m, "f") && !function_export(&m, "default"));
    assert!(exports(&m, "f", "default") && variable(&m, "default"));
}

#[test]
fn a_declaration_nothing_assigns_is_exported_itself() {
    let m = lower(
        "export class Ev {}\nexport function f() {}\nexport default class D {}\n\
         function g(Ev, f, D) { Ev = 1; f = 2; D = 3; }",
    );
    for name in ["Ev", "f", "D"] {
        assert!(binding(&m, name).is_none(), "{name}");
        assert!(!variable(&m, name), "{name}");
    }
    assert!(class_is_exported(&m, "Ev") && class_is_exported(&m, "D"));
    assert!(function_is_exported(&m, "f") && function_export(&m, "f"));
}

/// 16.2.1.7.3.1 InitializeEnvironment: the binding of a function declaration
/// holds its function before any module is evaluated. An assigned exported
/// one has storage, and the module names it.
#[test]
fn an_assigned_exported_function_is_bound_at_link_time() {
    for source in [
        "export function f() {} f = null;",
        "function f() {} f = null; export { f as g };",
        "export default function f() {} f = null;",
        "export async function f() {} f = null;",
        "export function* f() {} f = null;",
    ] {
        let module = lower(source);
        let function = module
            .functions
            .iter()
            .find(|f| f.name == "f")
            .expect(source);
        let linked = module.link_time_function_bindings();
        assert_eq!(linked.len(), 1, "{source}");
        assert_eq!(linked[0].1, function.id, "{source}");
        assert!(
            matches!(binding(&module, "f"), Some(Expr::FuncRef(id)) if *id == function.id),
            "{source}"
        );
    }
}

/// Nothing else is: an unassigned or unexported function declaration, a
/// class (15.7.15: initialized when its statement runs), a variable that
/// holds a function.
#[test]
fn other_bindings_are_not_bound_at_link_time() {
    for source in [
        "export function f() {}",
        "function f() {} f = null;",
        "export class C {} C = null;",
        "function g() {} export let f = g; f = null;",
        "function g() {} export var f = g; f = null;",
    ] {
        assert!(
            lower(source).link_time_function_bindings().is_empty(),
            "{source}"
        );
    }
}
