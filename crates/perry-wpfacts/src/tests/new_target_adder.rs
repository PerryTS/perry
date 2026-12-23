//! `Reflect.construct` of Map, Set, WeakMap or WeakSet with another new target
//! fills the object it made through the `set` / `add` its prototype, read from
//! the new target, has (ECMA-262 24.1.1.1 steps 5-7, 24.2.1.1, 24.3.1.1,
//! 24.4.1.1; 10.1.14 GetPrototypeFromConstructor).

use super::*;

/// Whether `hit` may run.
fn hits(src: &str, sabotage: Option<&str>) -> bool {
    let src = format!("function hit(...a: any[]): any {{ return 1; }}\n{src}");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(pf.body_reach.complete, "activated");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

const KINDS: [(&str, &str, &str); 4] = [
    ("Map", "set", "[[{}, 2]]"),
    ("WeakMap", "set", "[[{}, 2]]"),
    ("Set", "add", "[{}]"),
    ("WeakSet", "add", "[{}]"),
];

/// A function, a class and a Proxy new target whose prototype has `adder`.
fn new_targets(adder: &str) -> [String; 3] {
    [
        format!("function NT() {{}} NT.prototype = {{ {adder}() {{ return hit(); }} }};"),
        format!("class NT {{ {adder}() {{ return hit(); }} }}"),
        format!(
            "const p = {{ {adder}() {{ return hit(); }} }}; const NT: any = new Proxy(function () {{}}, {{ get(t: any, k: any) {{ return k === 'prototype' ? p : t[k]; }} }});"
        ),
    ]
}

#[test]
fn the_new_targets_adder_runs() {
    for (kind, adder, items) in KINDS {
        for nt in new_targets(adder) {
            let src = format!("{nt} Reflect.construct({kind}, [{items}], NT as any);");
            assert!(hits(&src, None), "{src}");
            assert!(!hits(&src, Some("nonewtargetadder")), "sabotage: {src}");
        }
    }
}

#[test]
fn no_iterable_calls_no_adder() {
    for (kind, adder, _) in KINDS {
        for nt in new_targets(adder) {
            for args in ["[]", "[undefined]", "[null]"] {
                let src = format!("{nt} Reflect.construct({kind}, {args}, NT as any);");
                assert!(!hits(&src, None), "{src}");
            }
        }
    }
}

#[test]
fn what_the_adder_throws_the_constructor_throws() {
    let src = "function NT() {} NT.prototype = { add() { throw { run: hit }; } };
        try { Reflect.construct(Set, [[1]], NT as any); } catch (e: any) { e.run(); }";
    assert!(hits(src, None));
}

#[test]
fn an_adder_that_throws_closes_the_iterator() {
    let src = "function NT() {} NT.prototype = { add() { throw 1; } };
        const it = { [Symbol.iterator]() { return { next() { return { value: 1, done: false }; }, return() { hit(); return {}; } }; } };
        try { Reflect.construct(Set, [it], NT as any); } catch (e) {}";
    assert!(hits(src, None));
}

#[test]
fn the_adder_gets_the_entry_and_the_object() {
    let src = "function NT() {} NT.prototype = { set(k: any, v: any) { k.run(); return this; } };
        Reflect.construct(Map, [[[{ run: hit }, 2]]], NT as any);";
    assert!(hits(src, None), "key");
    let src = "function NT() {} NT.prototype = { set(k: any, v: any) { v.run(); return this; } };
        Reflect.construct(Map, [[[1, { run: hit }]]], NT as any);";
    assert!(hits(src, None), "value");
    let src = "function NT() {} NT.prototype = { add(v: any) { (this as any).run(); return this; }, run: hit };
        Reflect.construct(Set, [[1]], NT as any);";
    assert!(hits(src, None), "this");
}
