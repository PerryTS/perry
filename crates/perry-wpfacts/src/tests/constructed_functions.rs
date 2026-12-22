//! `ModuleBindings::constructed`: the functions the program's `new` sites
//! reach, reported to the module that declares them (#15161).
use super::*;

/// Per module, the names of its constructed functions.
fn constructed(mods: &[(&str, &str)]) -> Vec<Vec<String>> {
    let hirs: Vec<(String, perry_hir::Module)> = mods
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let parsed = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&parsed, name, &path).expect("lowers");
            for imp in &mut hir.imports {
                if let Some(n) = imp.source.strip_prefix("./") {
                    imp.resolved_path = Some(format!("{n}.ts"));
                }
            }
            (path, hir)
        })
        .collect();
    let list: Vec<(String, &perry_hir::Module)> =
        hirs.iter().map(|(p, h)| (p.clone(), h)).collect();
    let pf = crate::compute(
        &list,
        &FactsConfig {
            max_work: Some(50_000_000),
            ..Default::default()
        },
    );
    hirs.iter()
        .zip(&pf.bindings)
        .map(|((_, hir), mb)| {
            let mut names: Vec<String> = mb
                .constructed
                .iter()
                .map(|id| {
                    hir.functions
                        .iter()
                        .find(|f| f.id == *id)
                        .map_or_else(|| "closure".to_string(), |f| f.name.clone())
                })
                .collect();
            names.sort();
            names
        })
        .collect()
}

const LIB: &str = "export function Far(i) { this.a = i; }
    export function Called(i) { this.a = i; }
    export const Expr = function (i) { this.a = i; };
    export function Passed(i) { this.a = i; }";

#[test]
fn a_new_in_another_module_names_the_function_in_its_own() {
    let main = "import { Far, Called, Expr, Passed } from './lib';
        const o = {}; Called.call(o, 1);
        function make(C) { return new C(2); }
        console.log(new Far(1).a, o.a, new Expr(3).a, make(Passed).a);";
    let names = constructed(&[("lib", LIB), ("main", main)]);
    assert_eq!(names[0], ["Far", "Passed", "closure"]);
    assert!(names[1].is_empty(), "{names:?}");
}

#[test]
fn a_spread_new_counts_and_an_unknown_callee_names_nothing() {
    let main = "import { Far } from './lib';
        const args = [1];
        console.log(new Far(...args).a);
        try { new (globalThis as any)[String(args)](); } catch {}";
    let names = constructed(&[("lib", LIB), ("main", main)]);
    assert_eq!(names[0], ["Far"]);
}
