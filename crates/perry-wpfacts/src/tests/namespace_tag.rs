//! Rule R-NS-TAG: a module namespace is born with the own data key
//! `%Symbol.toStringTag%` holding the String "Module", not writable, not
//! enumerable, not configurable (ECMA-262 28.3.1; 10.4.6.8 step 2: a Symbol
//! key is OrdinaryGet). A read of it is that String alone; a read under a
//! computed key and the own descriptor's `value` hold it too.
//! `PERRY_FACTS_SABOTAGE=nstag`: the namespace is born without the key and
//! the read is claimed `undefined`.
use super::*;
use perry_hir::ValueKinds as K;

const DEP: &str = "export const a = 1;\nexport function f() { return 2; }\n";

/// The driver hands every `import("./a")` over with its path and the module's
/// dynamic import entry (`collect_modules`); without them the site names no
/// module and what follows its `await` never runs.
fn dynamic_imports(hir: &mut perry_hir::Module) {
    let mut sites = 0;
    perry_hir::for_each_dynamic_import_mut(hir, &mut |e| {
        if let perry_hir::Expr::DynamicImport { paths, .. } = e {
            *paths = vec!["./a".to_string()];
            sites += 1;
        }
    });
    if sites > 0 {
        hir.imports.push(perry_hir::Import {
            source: "./a".to_string(),
            specifiers: Vec::new(),
            is_native: false,
            module_kind: Default::default(),
            resolved_path: None,
            type_only: false,
            runtime_erased: false,
            is_dynamic: true,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
    }
}

/// The kinds claimed at the sites named `key` of module `main`, which
/// imports `./a` (`DEP`).
fn kinds_under(main: &str, key: &str, sabotage: Option<&str>) -> u16 {
    let cfg = FactsConfig {
        verify_facts: true,
        sabotage: sabotage.map(str::to_owned),
        max_work: Some(50_000_000),
        ..Default::default()
    };
    let hirs: Vec<(String, perry_hir::Module)> = [("a", DEP), ("main", main)]
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            dynamic_imports(&mut hir);
            super::resolve_siblings(&mut hir);
            (path, hir)
        })
        .collect();
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    let pf = crate::compute(&list, &cfg);
    assert!(!pf.stats.aborted);
    let at: Vec<u16> = pf
        .bindings
        .iter()
        .flat_map(|b| &b.value_kinds)
        .filter(|(_, k, _)| k == key)
        .map(|(_, _, kinds)| *kinds)
        .collect();
    at.iter().copied().reduce(|a, b| a | b).unwrap_or(K::ALL)
}

fn kinds(main: &str, key: &str) -> u16 {
    kinds_under(main, key, None)
}

#[test]
fn the_tag_of_a_namespace_is_a_string_alone() {
    let main = "import * as ns from \"./a\";\nconst t = ns[Symbol.toStringTag];\nconsole.log(t);\n";
    assert_eq!(kinds(main, "[]"), K::STRING);
}

#[test]
fn the_tag_of_a_dynamic_import_is_a_string_alone() {
    let main = "async function run() {\n  const ns: any = await import(\"./a\");\n  \
                const t = ns[Symbol.toStringTag];\n  console.log(t);\n}\nrun();\n";
    assert_eq!(kinds(main, "[]"), K::STRING);
}

#[test]
fn a_computed_key_read_of_a_namespace_may_be_the_tag() {
    let main = "import * as ns from \"./a\";\nconst s: any = Symbol.toStringTag;\n\
                const t = (ns as any)[s];\nconsole.log(t);\n";
    let k = kinds(main, "[]");
    assert_ne!(k & K::STRING, 0, "{k:#x}");
    assert_ne!(k & K::NUMBER, 0, "{k:#x}");
}

#[test]
fn the_tags_descriptor_value_is_the_string() {
    let main = "import * as ns from \"./a\";\n\
                const d: any = Object.getOwnPropertyDescriptor(ns, Symbol.toStringTag);\n\
                const v = d.value;\nconsole.log(v);\n";
    let k = kinds(main, "value");
    assert_ne!(k & K::STRING, 0, "{k:#x}");
}

#[test]
fn control_a_named_export_read_is_its_binding() {
    let main = "import * as ns from \"./a\";\nconst v = ns.a;\nconsole.log(v);\n";
    assert_eq!(kinds(main, "a"), K::NUMBER);
}

#[test]
fn a_builtin_modules_namespace_may_hold_the_tag() {
    let main = "import * as fs from \"node:fs\";\nconst t = (fs as any)[Symbol.toStringTag];\nconsole.log(t);\n";
    let k = kinds(main, "[]");
    assert_ne!(k & K::STRING, 0, "{k:#x}");
}

/// The control: without the birth key the read is claimed without a String.
/// (Not for `node:fs`: this harness links no realm declaration of it, so any
/// key read off it is claimed with every kind; the compiled program is the
/// control there.)
#[test]
fn sabotage_claims_no_string() {
    let main = "import * as ns from \"./a\";\nconst t = ns[Symbol.toStringTag];\nconsole.log(t);\n";
    assert_eq!(kinds_under(main, "[]", Some("nstag")) & K::STRING, 0);
}
