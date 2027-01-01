//! Rule R-NS-RECORD: the record binding the CJS-to-ESM wrap gives a CommonJS
//! module is an export only for the importer that names it. The module's
//! namespace object has no such key (ECMA-262 10.4.6), nor has one that takes
//! the module's names by `export *` (16.2.1.6.2), so unknown code that gets
//! the namespace does not get the record. The module is known by the wrap's
//! own import, not by the name: an ES module may export the same name, and
//! then it is a member as any other.
//! `PERRY_FACTS_SABOTAGE=nsrecord`: the name alone hides an export.
use super::*;
use crate::model::WlOrder;
use perry_hir::Module;

const ORDERS: [Option<WlOrder>; 4] = [
    None,
    Some(WlOrder::Fifo),
    Some(WlOrder::Lifo),
    Some(WlOrder::Shuffle(1)),
];

const WRAP: &str = "import { cache as __perry_cjs_cache } from 'perry:cjs';\n";
const RECORD: &str = "class Left { x = 1; }\nexport var __perry_cjs_record: any;\n(function () { __perry_cjs_record = { exports: new Left(), loaded: false }; })();\nexport const v = 7;\n";
/// The requiring module reads the record through its import binding; the
/// namespace goes to unknown code.
const READ: &str =
    "import { __perry_cjs_record as rec } from './left';\nconst left = rec.exports;\n";
const PLAIN: &str = "declare function unknown(): any;\nunknown()(ns);\nconsole.log(left.x);\n";
const FN_EXPR: &str = "declare function unknown(): any;\nconst give = function (n: any) { unknown()(n); };\ngive(ns);\nconsole.log(left.x);\n";

fn hirs(mods: &[(&str, &str)]) -> Vec<(String, Module)> {
    mods.iter()
        .map(|(name, src)| {
            let path = format!("{name}.ts");
            let module = perry_parser::parse_typescript(src, &path).expect("parses");
            let mut hir = perry_hir::lower_module(&module, name, &path).expect("lowers");
            super::resolve_siblings(&mut hir);
            (path, hir)
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Rule {
    On,
    Off,
    Sabotage,
}

/// Is `name` a key of the namespace of the one module `src`?
fn own(src: &str, name: &str, rule: Rule) -> bool {
    let h = hirs(&[("e", src)]);
    let mut g = crate::r#gen::Gen::new(vec![("e.ts", &h[0].1)], false, false);
    g.m.ns_record_off = rule == Rule::Off;
    g.m.ns_record_sabotage = rule == Rule::Sabotage;
    g.register_all();
    g.link_exports();
    let ns = g.mods[0].ns_tok;
    let a = g.m.atom(name);
    g.m.ns_own.contains(&(ns, a))
}

fn solve(mods: &[(&str, &str)], order: Option<WlOrder>, sabotage: Option<&str>) -> ProgramFacts {
    let h = hirs(mods);
    let list: Vec<(String, &Module)> = h.iter().map(|(p, m)| (p.clone(), m)).collect();
    let cfg = FactsConfig {
        verify_facts: true,
        max_work: Some(50_000_000),
        wl_order: order,
        sabotage: sabotage.map(str::to_owned),
        ..Default::default()
    };
    let pf = crate::compute(&list, &cfg);
    assert!(!pf.stats.aborted);
    pf
}

/// The verdict and receivers of the program's one read of `x`.
fn x(pf: &ProgramFacts) -> (Verdict, Vec<String>) {
    let s: Vec<_> = pf.sites.iter().filter(|s| s.key == "x").collect();
    assert_eq!(s.len(), 1, "{}", pf.dump_text());
    (s[0].verdict.clone(), s[0].receivers.clone())
}

#[test]
fn the_record_of_a_wrapped_module_is_no_namespace_key() {
    let src = format!("{WRAP}{RECORD}");
    assert!(!own(&src, "__perry_cjs_record", Rule::On));
    assert!(own(&src, "v", Rule::On));
    assert!(own(&src, "__perry_cjs_record", Rule::Off));
}

#[test]
fn control_the_same_name_in_an_es_module_is_a_key() {
    assert!(own(RECORD, "__perry_cjs_record", Rule::On));
    assert!(!own(RECORD, "__perry_cjs_record", Rule::Sabotage));
}

/// The namespace, taken directly or through `export *`, reaches unknown code;
/// the record's `exports` stays exact for the module that requires it.
#[test]
fn unknown_code_with_the_namespace_has_no_record() {
    let left = format!("{WRAP}{RECORD}");
    let star = "import './left';\nexport * from './left';\nexport const w = 8;\n";
    for from in ["left", "star"] {
        for tail in [PLAIN, FN_EXPR] {
            let main = format!("import * as ns from './{from}';\n{READ}{tail}");
            let mods = [("left", left.as_str()), ("star", star), ("main", &main)];
            for order in ORDERS {
                let (verdict, receivers) = x(&solve(&mods, order, None));
                assert_eq!(verdict, Verdict::T0Mono, "{from} {order:?} {receivers:?}");
                assert!(
                    receivers.iter().all(|r| r.ends_with(":Left")),
                    "{from} {order:?} {receivers:?}"
                );
            }
        }
    }
}

/// An ES module that exports the name hands its value over with the
/// namespace: unknown code may replace `exports`.
#[test]
fn control_the_same_name_in_an_es_module_reaches_unknown_code() {
    for tail in [PLAIN, FN_EXPR] {
        let main = format!("import * as ns from './left';\n{READ}{tail}");
        let mods = [("left", RECORD), ("main", main.as_str())];
        for order in ORDERS {
            assert_ne!(
                x(&solve(&mods, order, None)).0,
                Verdict::T0Mono,
                "{order:?}"
            );
        }
        let hidden = x(&solve(&mods, None, Some("nsrecord")));
        assert_eq!(hidden.0, Verdict::T0Mono, "the sabotage is seen here");
    }
}
