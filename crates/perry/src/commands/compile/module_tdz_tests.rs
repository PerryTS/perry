use super::relax;
use std::collections::HashMap;
use std::path::PathBuf;

fn lower(path: &str, source: &str) -> perry_hir::Module {
    let ast = perry_parser::parse_typescript(source, path).unwrap();
    perry_hir::lower_module(&ast, path, path).unwrap()
}

/// `(path, source, load edges or None when unknown)`; returns whether each
/// module's function `f` still checks a binding, and whether its init does.
fn relaxed(program: &[(&str, &str, Option<&[&str]>)]) -> HashMap<String, (bool, bool)> {
    let mut modules = perry_hir::ModuleMap::new();
    let mut edges = HashMap::new();
    for (path, source, targets) in program {
        modules.insert(PathBuf::from(path), lower(path, source));
        edges.insert(
            PathBuf::from(path),
            targets.map(|t| t.iter().map(PathBuf::from).collect::<Vec<_>>()),
        );
    }
    relax(&Default::default(), &mut modules, &edges);
    let check = perry_hir::tdz_check::TDZ_CHECK;
    modules
        .iter()
        .map(|(path, module)| {
            let f = module
                .functions
                .iter()
                .filter(|f| f.name == "f")
                .any(|f| format!("{:?}", f.body).contains(check));
            let init = format!("{:?}", module.init).contains(check);
            (path.to_string_lossy().into_owned(), (f, init))
        })
        .collect()
}

const EXPORTER: &str = "import { g } from './c';\n\
    export function f() { return K[0] + g(); }\n\
    export const K = [1];\n";

/// R-TDZ-DONE: outside every cycle an exported function reached by no
/// statement of its module runs after the body: no check, no export check.
#[test]
fn a_module_outside_every_cycle_drops_the_importer_checks() {
    let out = relaxed(&[
        ("/p/a.ts", EXPORTER, Some(&["/p/c.ts"])),
        (
            "/p/b.ts",
            "import { f } from './a';\nf();\n",
            Some(&["/p/a.ts"]),
        ),
        ("/p/c.ts", "export function g() { return 1; }\n", Some(&[])),
    ]);
    assert_eq!(out["/p/a.ts"], (false, false), "{out:?}");
}

/// In a cycle an importer can call `f` before `K`'s declarator: the check
/// and the export check stay.
#[test]
fn a_module_in_a_cycle_keeps_them() {
    let out = relaxed(&[
        ("/p/a.ts", EXPORTER, Some(&["/p/c.ts"])),
        (
            "/p/c.ts",
            "import './a';\nexport function g() { return 1; }\n",
            Some(&["/p/a.ts"]),
        ),
    ]);
    assert_eq!(out["/p/a.ts"], (true, true), "{out:?}");
}

/// A hoisted function called by the body before the declarator keeps its
/// check outside a cycle too: its reach position is the call's statement.
#[test]
fn a_call_before_the_declarator_keeps_the_check() {
    let early = "import { g } from './c';\n\
        f();\n\
        export function f() { return K[0] + g(); }\n\
        export const K = [1];\n";
    let out = relaxed(&[
        ("/p/a.ts", early, Some(&["/p/c.ts"])),
        ("/p/c.ts", "export function g() { return 1; }\n", Some(&[])),
    ]);
    assert!(out["/p/a.ts"].0, "{out:?}");
}

/// An edge whose far end this compile does not see may close a cycle: the
/// module, and every module that reaches it, keeps what lowering gave it.
#[test]
fn an_unknown_edge_keeps_them() {
    let out = relaxed(&[
        ("/p/a.ts", EXPORTER, Some(&["/p/c.ts"])),
        ("/p/c.ts", "export function g() { return 1; }\n", None),
    ]);
    assert_eq!(out["/p/a.ts"], (true, true), "{out:?}");
    let out = relaxed(&[("/p/a.ts", EXPORTER, None)]);
    assert_eq!(out["/p/a.ts"], (true, true), "{out:?}");
}
