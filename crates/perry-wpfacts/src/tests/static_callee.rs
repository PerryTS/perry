//! Rule R-STATIC-CALLEE: `A.fn(...)` with `fn` a declared static field
//! calls the field's value with `this` = `A` (ECMA-262 13.3.6.1
//! EvaluateCall step 1.b: a property reference gives its base as `this`).
//! `PERRY_FACTS_SABOTAGE=staticcallee`: `this` is undefined in the callee.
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

const FORMS: [&str; 5] = [
    // The initializer.
    "class A { static tag = \"A\"; static fn = function (this: any) { const v = this.tag; return v; }; }\nconst o = { made: A.fn() };\n",
    // Assigned later.
    "class A { static tag = \"A\"; static fn: any; }\nA.fn = function (this: any) { const v = this.tag; return v; };\nconst o = { made: A.fn() };\n",
    // Made by a call.
    "function mk(): any { return function (this: any) { const v = this.tag; return v; }; }\nclass A { static tag = \"A\"; static fn = mk(); }\nconst o = { made: A.fn() };\n",
    // Called from an arrow.
    "class A { static tag = \"A\"; static fn = function (this: any) { const v = this.tag; return v; }; }\nconst run = () => A.fn();\nconst o = { made: run() };\n",
    // With arguments.
    "class A { static tag = \"A\"; static fn = function (this: any, x: any) { const v = this.tag; return v + x; }; }\nconst o = { made: A.fn(\"s\") };\n",
];
const READ: &str = "const r = o.made;\nconsole.log(r);\n";

#[test]
fn this_of_a_static_field_callee_is_the_class() {
    for form in FORMS {
        let src = format!("{form}{READ}");
        let k = kinds(&src, "tag");
        assert_ne!(k & K::STRING, 0, "{form}: tag {k:#x}");
        let k = kinds(&src, "made");
        assert_ne!(k & K::STRING, 0, "{form}: result {k:#x}");
    }
}

/// `this` inside the callee is the class object itself: its static members.
#[test]
fn the_callee_reaches_the_class_statics_through_this() {
    let src = "class A { static n = 1; static inc = function (this: any) { const v = this.n; return v; }; }\nA.inc();\n";
    let k = kinds(src, "n");
    assert_ne!(k & K::NUMBER, 0, "{k:#x}");
}

/// The control: without the rule `this.tag` is never the class's String.
#[test]
fn sabotage_runs_the_callee_without_the_class() {
    let src = format!("{}{READ}", FORMS[0]);
    for o in ORDERS {
        let k = kinds_in(&src, "tag", Some("staticcallee"), o);
        assert_eq!(k & K::STRING, 0, "{o:?}: {k:#x}");
    }
}
