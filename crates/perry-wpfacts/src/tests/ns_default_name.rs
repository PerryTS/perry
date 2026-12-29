//! Rule R-NS-DEFAULT-NAME: a declaration's own name is a key of its
//! module's namespace only when the module exports it under that name
//! (ECMA-262 16.2.1.7.1 ParseModule, 16.2.1.6.2 GetExportedNames, 10.4.6).
//! `class C {} export default C`, `export default class C {}`,
//! `export default function f() {}` and `export { C as D }` give `default`
//! or `D`, never `C`.
//! `PERRY_FACTS_SABOTAGE=nsdefaultname`: the declaration's name is a key.
use super::*;
use crate::model::WlOrder;
use perry_hir::ValueKinds as K;

const ORDERS: [Option<WlOrder>; 5] = [
    None,
    Some(WlOrder::Fifo),
    Some(WlOrder::Lifo),
    Some(WlOrder::Shuffle(1)),
    Some(WlOrder::Shuffle(2)),
];

/// Is `name` an own key of the namespace of the module `src`?
fn own(src: &str, name: &str, sabotage: bool) -> bool {
    let module = perry_parser::parse_typescript(src, "e.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "e", "e.ts").expect("lowers");
    let mut g = crate::r#gen::Gen::new(vec![("e.ts", &hir)], false, false);
    g.m.ns_default_name_sabotage = sabotage;
    g.register_all();
    g.link_exports();
    let ns = g.mods[0].ns_tok;
    let a = g.m.atom(name);
    g.m.ns_own.contains(&(ns, a))
}

/// (module, the declaration's name, the names it is exported under)
const RENAMED: [(&str, &str, &[&str]); 5] = [
    (
        "class Solo { m() { return 5; } }\nexport default Solo;\n",
        "Solo",
        &["default"],
    ),
    (
        "export default class Solo2 { m() { return 5; } }\n",
        "Solo2",
        &["default"],
    ),
    (
        "export default function helper() { return 1; }\n",
        "helper",
        &["default"],
    ),
    (
        "function helper() { return 1; }\nexport default helper;\n",
        "helper",
        &["default"],
    ),
    (
        "class Inner {}\nfunction inner() { return 3; }\nexport { Inner as Outer, inner as outer };\n",
        "Inner",
        &["Outer", "outer"],
    ),
];

#[test]
fn a_declaration_exported_under_another_name_gives_that_name_only() {
    for (src, name, exported) in RENAMED {
        assert!(!own(src, name, false), "{src}: {name} is a namespace key");
        for e in exported {
            assert!(own(src, e, false), "{src}: {e} is no namespace key");
        }
    }
    assert!(!own(RENAMED[4].0, "inner", false));
}

#[test]
fn control_a_declaration_exported_under_its_name_is_a_key() {
    for (src, names) in [
        ("export class C {}\n", &["C"][..]),
        ("class C {}\nexport { C };\n", &["C"]),
        ("export function f() {}\n", &["f"]),
        ("function f() {}\nexport { f };\n", &["f"]),
        ("export class C {}\nexport default C;\n", &["C", "default"]),
        ("class C {}\nexport { C, C as D };\n", &["C", "D"]),
        (
            "export function f() {}\nexport default f;\n",
            &["f", "default"],
        ),
    ] {
        for n in names {
            assert!(own(src, n, false), "{src}: {n} is no namespace key");
        }
    }
}

#[test]
fn sabotage_keeps_the_declaration_name() {
    let (src, name, _) = RENAMED[0];
    assert!(own(src, name, true));
}

/// The kinds claimed at the reads named `key` of the program.
fn kinds_in(mods: &[(&str, &str)], key: &str, order: Option<WlOrder>) -> u16 {
    let hirs: Vec<(String, perry_hir::Module)> = mods
        .iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            super::resolve_siblings(&mut hir);
            (path, hir)
        })
        .collect();
    let cfg = FactsConfig {
        verify_facts: true,
        max_work: Some(50_000_000),
        wl_order: order,
        ..Default::default()
    };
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

/// The read of the declaration's name on the namespace finds no function,
/// in every worklist order.
#[test]
fn the_namespace_read_of_the_declaration_name_is_no_function() {
    for (dep, name, _) in &RENAMED[..3] {
        let main = format!(
            "import * as ns from './e';\nconst a: any = ns;\nconst v = a.{name};\nconsole.log(typeof v);\n"
        );
        let all: Vec<u16> = ORDERS
            .iter()
            .map(|&o| kinds_in(&[("e", dep), ("main", &main)], name, o))
            .collect();
        assert!(all.iter().all(|&k| k == all[0]), "{dep}: {all:x?}");
        assert_eq!(all[0] & K::FUNCTION, 0, "{dep}: {:#x}", all[0]);
        assert_ne!(all[0] & K::UNDEFINED, 0, "{dep}: {:#x}", all[0]);
    }
}

/// A wrapped CommonJS module's namespace holds its `module.exports` under
/// that name too (Node's namespace of a CommonJS module).
#[test]
fn a_cjs_namespace_holds_module_exports() {
    let dep = "function solo() { return 5; }\nconst _cjs: any = solo;\nexport default _cjs;\n";
    let main = "import * as ns from './e';\nconst a: any = ns;\nconst v = a[\"module.exports\"];\nconsole.log(typeof v);\n";
    for o in ORDERS {
        let k = kinds_in(&[("e", dep), ("main", main)], "module.exports", o);
        assert_ne!(k & K::FUNCTION, 0, "{o:?}: {k:#x}");
    }
}
