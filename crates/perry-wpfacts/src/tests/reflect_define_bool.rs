//! Rule R-REFLECT-DEFINE-BOOL: `Reflect.defineProperty(o, k, d)` gives the
//! Boolean of [[DefineOwnProperty]] (ECMA-262 28.1.3 step 4), never its
//! target; `Object.defineProperty` gives the target (20.1.2.4 step 6).
//! `PERRY_FACTS_SABOTAGE=reflectdefine`: the result is the target.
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
        .map(|&o| kinds_in(src, "made", None, o))
        .collect();
    assert!(all.iter().all(|&k| k == all[0]), "{src}: {all:x?}");
    all[0]
}

const READ: &str = "const r = o.made;\nconsole.log(r);\n";

#[test]
fn reflect_define_property_gives_a_boolean_and_no_object() {
    for define in [
        "Reflect.defineProperty({}, \"x\", { value: 1 })",
        "Reflect.defineProperty(Object.freeze({}), \"x\", { value: 1 })",
        "Reflect.defineProperty({}, \"x\", { get() { return 1; } })",
        "Reflect.defineProperty([], 0, { value: 1 })",
    ] {
        let src = format!("const o = {{ made: {define} }};\n{READ}");
        let k = kinds(&src);
        assert_eq!(k & !(K::TRUE | K::FALSE), 0, "{define}: {k:#x}");
        assert_ne!(k, 0, "{define}");
    }
}

#[test]
fn control_object_define_property_gives_its_target() {
    let src = format!(
        "const o = {{ made: Object.defineProperty({{}}, \"x\", {{ value: 1 }}) }};\n{READ}"
    );
    let k = kinds(&src);
    assert_eq!(k & !K::OBJECTS, 0, "{k:#x}");
    assert_ne!(k & K::OBJECTS, 0, "{k:#x}");
}

/// The control: without the rule the result is the target object.
#[test]
fn sabotage_gives_the_target() {
    let src = format!(
        "const o = {{ made: Reflect.defineProperty({{}}, \"x\", {{ value: 1 }}) }};\n{READ}"
    );
    for o in ORDERS {
        let k = kinds_in(&src, "made", Some("reflectdefine"), o);
        assert_ne!(k & K::OBJECTS, 0, "{o:?}: {k:#x}");
    }
}
