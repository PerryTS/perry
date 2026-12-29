//! Rule R-HOLDER-WRITTEN: a member a host object inherits from its
//! interface prototype (`performance.timeOrigin`, `performance.now`,
//! `navigator.hardwareConcurrency`, `crypto.subtle`) is answered from the
//! object's declaration only while the program wrote the key neither onto
//! the object nor onto that prototype (ECMA-262 10.1.8.1 step 3, 10.1.6.3),
//! whenever in the solve the write arrives.
//! `PERRY_FACTS_SABOTAGE=holderwritten`: the read keeps its claim.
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
fn kinds(src: &str, key: &str) -> u16 {
    let all: Vec<u16> = ORDERS
        .iter()
        .map(|&o| kinds_in(src, key, None, o))
        .collect();
    assert!(all.iter().all(|&k| k == all[0]), "{src}: {all:x?}");
    all[0]
}

/// What the declaration of `Performance.prototype.timeOrigin` answers with
/// and without the rule: a Number, or `undefined` (a member of the interface
/// prototype is not claimed present on the object).
const DECLARED: u16 = K::NUMBER | K::UNDEFINED;
const READ: &str = "const v = performance.timeOrigin;\nconsole.log(v);\n";
const CALL: &str = "const o = { made: performance.now() };\nconst r = o.made;\nconsole.log(r);\n";

#[test]
fn control_the_declaration_answers() {
    assert_eq!(kinds(READ, "timeOrigin"), DECLARED);
    assert_eq!(kinds(CALL, "made"), K::NUMBER);
    let other = format!(
        "Object.defineProperty(Performance.prototype, \"other\", {{ value: \"s\", configurable: true }});\n{READ}"
    );
    assert_eq!(kinds(&other, "timeOrigin"), DECLARED);
}

#[test]
fn a_define_on_the_interface_prototype_before_the_read() {
    for define in [
        "Object.defineProperty(Performance.prototype, \"timeOrigin\", { get() { return \"p\"; }, configurable: true });",
        "Object.defineProperty(Performance.prototype, \"timeOrigin\", { value: \"p\", configurable: true });",
        "const k = \"timeOrigin\";\nObject.defineProperty(Performance.prototype, k, { get() { return \"p\"; }, configurable: true });",
    ] {
        let src = format!("{define}\n{READ}");
        let k = kinds(&src, "timeOrigin");
        assert_ne!(k & K::STRING, 0, "{define}: {k:#x}");
    }
}

/// The define arrives after the read was answered: in a later statement
/// and in a function the solve reaches late.
#[test]
fn a_define_on_the_interface_prototype_after_the_read() {
    for src in [
        format!(
            "{READ}Object.defineProperty(Performance.prototype, \"timeOrigin\", {{ value: \"p\", configurable: true }});\n"
        ),
        format!(
            "function id(x: any): any {{ return x; }}\n\
             function cut(p: any) {{ Object.defineProperty(id(id(id(p))), \"timeOrigin\", {{ get() {{ return \"p\"; }}, configurable: true }}); }}\n\
             {READ}cut(Performance.prototype);\n"
        ),
    ] {
        let k = kinds(&src, "timeOrigin");
        assert_ne!(k & K::STRING, 0, "{src}: {k:#x}");
    }
}

#[test]
fn a_replaced_method_is_what_the_call_runs() {
    for src in [
        format!(
            "Object.defineProperty(Performance.prototype, \"now\", {{ value: () => \"n\", configurable: true }});\n{CALL}"
        ),
        format!(
            "{CALL}Object.defineProperty(Performance.prototype, \"now\", {{ value: () => \"n\", configurable: true }});\n"
        ),
    ] {
        let k = kinds(&src, "made");
        assert_ne!(k & K::STRING, 0, "{src}: {k:#x}");
    }
}

/// The control: without the rule the read keeps the declared Number.
#[test]
fn sabotage_keeps_the_declared_answer() {
    let src = format!(
        "Object.defineProperty(Performance.prototype, \"timeOrigin\", {{ get() {{ return \"p\"; }}, configurable: true }});\n{READ}"
    );
    for o in ORDERS {
        let k = kinds_in(&src, "timeOrigin", Some("holderwritten"), o);
        assert_eq!(k, DECLARED, "{o:?}: {k:#x}");
    }
}
