//! Rule R-DESC-CLASS-PROTO: a class constructor has the own data property
//! `prototype` (ECMA-262 15.7.14 ClassDefinitionEvaluation, 10.2.5
//! MakeConstructor), so `Object.getOwnPropertyDescriptors(K).prototype.value`
//! is that prototype object, under every reading of the map.
//! `PERRY_FACTS_SABOTAGE=descclassproto`: the merged descriptor lacks it.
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

/// The kinds claimed at the reads named `key` of `src`.
fn kinds_in(src: &str, key: &str, sabotage: Option<&str>, order: Option<WlOrder>) -> u16 {
    let cfg = FactsConfig {
        verify_facts: true,
        sabotage: sabotage.map(str::to_owned),
        max_work: Some(50_000_000),
        wl_order: order,
        ..Default::default()
    };
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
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

/// In every worklist order.
fn kinds(src: &str) -> u16 {
    let all: Vec<u16> = ORDERS
        .iter()
        .map(|&o| kinds_in(src, "value", None, o))
        .collect();
    assert!(all.iter().all(|&k| k == all[0]), "{src}: {all:x?}");
    all[0]
}

const READS: [&str; 4] = [
    "const d: any = Object.getOwnPropertyDescriptors(K);\nconst v = d.prototype.value;\nconsole.log(typeof v);\n",
    "const d: any = Object.getOwnPropertyDescriptors(K);\nconst k = \"prototype\";\nconst v = d[k].value;\nconsole.log(typeof v);\n",
    "const e: any = Object.getOwnPropertyDescriptors(K).prototype;\nconst v = e.value;\nconsole.log(typeof v);\n",
    "const d: any = Object.getOwnPropertyDescriptors(K);\nfor (const k of Object.keys(d)) {\n  const v = d[k].value;\n  console.log(typeof v);\n}\n",
];

#[test]
fn a_class_descriptor_map_holds_the_prototype_object() {
    for class in [
        "class K {}",
        "class K { m() { return 1; } static s = 1; }",
        "class B {}\nclass K extends B {}",
    ] {
        for read in READS {
            let src = format!("{class}\n{read}");
            let k = kinds(&src);
            assert_ne!(k & K::OTHER, 0, "{src}: {k:#x}");
        }
    }
}

#[test]
fn control_a_function_descriptor_map_holds_it_too() {
    for read in READS {
        let src = format!("function K() {{}}\n{read}");
        let k = kinds(&src);
        assert_ne!(k & K::OTHER, 0, "{src}: {k:#x}");
    }
}

/// The control: without the rule the value under `prototype` is no object.
#[test]
fn sabotage_loses_the_prototype_object() {
    let src = format!("class K {{}}\n{}", READS[0]);
    for o in ORDERS {
        let k = kinds_in(&src, "value", Some("descclassproto"), o);
        assert_eq!(k & K::OBJECTS, 0, "{o:?}: {k:#x}");
    }
}
