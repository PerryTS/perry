//! Rule R-ERR-KIND-PROTO: the [[Prototype]] of an error object may be a
//! NativeError's or AggregateError's prototype (ECMA-262 20.5.6.1.1,
//! 20.5.7.1.1), whose [[Prototype]] is `%Error.prototype%` (20.5.6.2,
//! 20.5.7.2): two `Object.getPrototypeOf` steps from a `new TypeError()`
//! reach `Error.prototype` and its `name` and `message`.
//! `PERRY_FACTS_SABOTAGE=errproto`: the first step gives `Error.prototype`.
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

const READ: &str = "const ep: any = Object.getPrototypeOf(Object.getPrototypeOf(e));\nconst n = ep.name;\nconst m = ep.message;\nconsole.log(n, m);\n";

#[test]
fn two_steps_from_a_native_error_reach_error_prototype() {
    for birth in [
        "const e: any = new TypeError(\"x\");",
        "const e: any = new RangeError(\"x\");",
        "const e: any = new AggregateError([], \"x\");",
        "let e: any;\ntry { (null as any).x; } catch (c) { e = c; }",
    ] {
        let src = format!("{birth}\n{READ}");
        for key in ["name", "message"] {
            let k = kinds(&src, key);
            assert_ne!(k & K::STRING, 0, "{birth} {key}: {k:#x}");
        }
    }
}

#[test]
fn control_the_direct_chain_reads_the_strings() {
    let src = "const ep: any = Object.getPrototypeOf(TypeError.prototype);\nconst n = ep.name;\nconsole.log(n);\n";
    let k = kinds(src, "name");
    assert_ne!(k & K::STRING, 0, "{k:#x}");
}

/// The control: without the rule the second step ends at
/// `%Object.prototype%`, which has no `name`.
#[test]
fn sabotage_ends_at_object_prototype() {
    let src = format!("const e: any = new TypeError(\"x\");\n{READ}");
    for o in ORDERS {
        let k = kinds_in(&src, "name", Some("errproto"), o);
        assert_eq!(k & K::STRING, 0, "{o:?}: {k:#x}");
    }
}
