//! Rule JSON-TOJSON (`Cons::JsonOwn`, `Protocol::JsonValue`): ECMA-262
//! 25.5.2.2 SerializeJSONProperty step 2: `toJSON = GetV(value, "toJSON")`;
//! where it is callable the call's result replaces the value, so nothing of
//! the value itself is read. The own values are read once the lookup may give
//! a value that is not callable, `undefined` included. The result is not
//! asked for `toJSON` again; each value inside it is.
//! Seen through `mark`, run by the getter `z` of `I`, which JSON runs exactly
//! when it serializes `I`. `PERRY_FACTS_SABOTAGE=jsonown`: the own reads are
//! never made.
use super::*;
use crate::model::WlOrder;

const PRE: &str = "function mark() { return 0; }\n\
     const I: any = { get z() { mark(); return 1; } };\n\
     class N { inner: any = I; v = 1; toJSON(k?: any): any { return { v: this.v }; } }\n\
     class P { inner: any = I; v = 1; }\n";

fn orders() -> [WlOrder; 4] {
    [
        WlOrder::Fifo,
        WlOrder::Lifo,
        WlOrder::Shuffle(1),
        WlOrder::Shuffle(7),
    ]
}

fn runs_mark(body: &str, cfg: FactsConfig) -> bool {
    let src = format!("{PRE}{body}\n");
    let m = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&m, "t", "t.ts").expect("lowers");
    let id = hir.functions.iter().find(|f| f.name == "mark").unwrap().id;
    let pf = facts_with(&src, cfg);
    assert!(pf.body_reach.complete, "solve completes");
    !pf.body_reach
        .inactive(&("t.ts".to_string(), id, String::new()))
}

/// The values below the object are read (`want`), in every worklist order.
fn reads(body: &str, want: bool) {
    for order in orders() {
        let cfg = FactsConfig {
            wl_order: Some(order),
            ..Default::default()
        };
        assert_eq!(runs_mark(body, cfg), want, "{order:?}\n{body}");
    }
}

const CALLABLE: [&str; 5] = [
    "console.log(JSON.stringify(new N()));",
    "class M extends N {} console.log(JSON.stringify(new M()));",
    "console.log(JSON.stringify({ a: new N(), b: [new N()] }));",
    "console.log(JSON.stringify({ inner: I, toJSON() { return 1; } }));",
    "const n: any = new N(); n.toJSON = () => 2; console.log(JSON.stringify(n));",
];

const MAY_NOT_BE: [&str; 14] = [
    "console.log(JSON.stringify(new P()));",
    "console.log(JSON.stringify([I]));",
    "const n: any = new N(); n.toJSON = 5; console.log(JSON.stringify(n));",
    "const n: any = new N(); if (process.argv.length > 9) n.toJSON = 5; console.log(JSON.stringify(n));",
    "const n: any = new N(); console.log(JSON.stringify(n)); n.toJSON = undefined; ",
    "class M extends N { toJSON: any = undefined; } console.log(JSON.stringify(new M()));",
    "delete (N.prototype as any).toJSON; console.log(JSON.stringify(new N()));",
    "const n: any = { inner: I, toJSON() { return 1; } }; delete n.toJSON; console.log(JSON.stringify(n));",
    "const p: any = new P(); console.log(JSON.stringify(p)); p.toJSON = () => 1;",
    "const n: any = new N(); n.toJSON = {}; console.log(JSON.stringify(n));",
    "const n: any = new N(); n.toJSON = JSON.parse(process.argv[9] ?? '1'); console.log(JSON.stringify(n));",
    "const n: any = { inner: I, get toJSON() { return 5; } }; console.log(JSON.stringify(n));",
    "const n: any = new N(); n[process.argv[9]] = 5; console.log(JSON.stringify(n));",
    "class B { inner: any = I; } (B.prototype as any).toJSON = 5; console.log(JSON.stringify(new B()));",
];

#[test]
fn a_callable_tojson_leaves_the_own_values_unread() {
    for b in CALLABLE {
        reads(b, false);
    }
}

#[test]
fn a_tojson_that_may_be_not_callable_reads_the_own_values() {
    for b in MAY_NOT_BE {
        reads(b, true);
    }
}

/// Each value inside the result is a property of its own: serialized, its
/// `toJSON` looked up.
#[test]
fn the_values_of_the_result_are_serialized() {
    reads(
        "console.log(JSON.stringify({ toJSON() { return { a: I }; } }));",
        true,
    );
    reads(
        "console.log(JSON.stringify({ toJSON() { return { a: { toJSON() { mark(); return 1; } } }; } }));",
        true,
    );
}

/// Step 2 runs once: the result's own `toJSON` is not called, and its own
/// values are read although it is callable.
#[test]
fn the_result_is_not_asked_for_tojson_again() {
    reads(
        "console.log(JSON.stringify({ toJSON() { return { a: 2, toJSON() { mark(); return 1; } }; } }));",
        false,
    );
    reads(
        "console.log(JSON.stringify({ toJSON() { return { a: I, toJSON() { return 1; } }; } }));",
        true,
    );
    reads(
        "const n: any = { inner: I, toJSON() { return this; } }; console.log(JSON.stringify(n));",
        true,
    );
}

/// Step 3 follows step 2: what a replacer function returns is not asked for
/// `toJSON`, its own values are read.
#[test]
fn a_replacer_result_is_not_asked_for_tojson() {
    reads(
        "console.log(JSON.stringify({ a: 1 }, (k: string, v: any) => k === 'a' ? new N() : v));",
        true,
    );
}

/// A Proxy: its `get` trap answers the lookup, the own reads are kept.
#[test]
fn a_proxy_keeps_its_own_reads() {
    reads(
        "const p: any = new Proxy({ inner: I } as any, {}); console.log(JSON.stringify(p));",
        true,
    );
    reads(
        "console.log(JSON.stringify({ toJSON() { return new Proxy({ inner: I } as any, {}); } }));",
        true,
    );
}

/// Negative control: without the constraint the own values are never read.
#[test]
fn sabotage_never_reads_the_own_values() {
    for b in MAY_NOT_BE {
        let cfg = FactsConfig {
            sabotage: Some("jsonown".into()),
            ..Default::default()
        };
        assert!(!runs_mark(b, cfg), "{b}");
    }
}

/// Step 2 asks a BigInt too: `BigInt.prototype.toJSON` is called on the
/// primitive, and what it returns is serialized.
#[test]
fn a_bigint_is_asked_for_tojson() {
    for value in ["1n", "{ b: 1n }", "[1n]", "Object(1n)"] {
        reads(
            &format!(
                "(BigInt.prototype as any).toJSON = function () {{ mark(); return 1; }};\n\
                 console.log(JSON.stringify({value} as any));"
            ),
            true,
        );
        reads(
            &format!(
                "(BigInt.prototype as any).toJSON = function () {{ return I; }};\n\
                 console.log(JSON.stringify({value} as any));"
            ),
            true,
        );
    }
}

/// A superset: the method of an Array subclass is not proven to be there, so
/// the elements stay read.
#[test]
fn an_array_subclass_keeps_its_own_reads() {
    reads(
        "class A extends Array { toJSON() { return 1; } } const a: any = new A(); a.push(I);\n\
         console.log(JSON.stringify(a));",
        true,
    );
}
