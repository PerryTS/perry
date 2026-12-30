//! What a fact says about `this` inside a sloppy function: the value
//! OrdinaryCallBindThis bound (ECMA-262 10.2.1.2 steps 5-7), where a
//! nullish this-value a caller passed is the realm's global object, not the
//! value as passed. The files are `t.cts` (see `sloppy_this_wrapper`).

use super::*;
use crate::bindings::BindingFacts;

fn whole(src: &str, sabotage: Option<&str>) -> (perry_hir::Module, ProgramFacts) {
    let path = "t.cts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_owned),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[(path, &hir)], &cfg);
    (hir, pf)
}

/// The fact about `this` in the function declaration `name`.
fn this_in(src: &str, name: &str, sabotage: Option<&str>) -> BindingFacts {
    let (hir, pf) = whole(src, sabotage);
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == name)
        .expect("the function")
        .id;
    pf.bindings
        .iter()
        .flat_map(|b| &b.this_of)
        .find(|(i, _)| *i == id)
        .unwrap_or_else(|| panic!("no `this` of {name}"))
        .1
        .clone()
}

/// The global object is among the values beside the class, and is not with
/// the fact taken from what the callers pass.
fn holds_the_global(src: &str, name: &str) {
    let b = this_in(src, name, None);
    assert_eq!(b.class_ids.len(), 1, "{b:?}");
    assert!(b.other, "{b:?}");
    let b = this_in(src, name, Some("passedthis"));
    assert_eq!(b.class_ids.len(), 1, "{b:?}");
    assert!(!b.other, "the control finds nothing: {b:?}");
}

#[test]
fn a_nullish_this_value_is_the_global_object() {
    for nullish in ["undefined", "null"] {
        holds_the_global(
            &format!(
                "function get(this: any) {{ return this.val; }}
                 console.log(get.call({nullish}), get.call({{ val: 7 }}));"
            ),
            "get",
        );
    }
}

#[test]
fn a_bare_call_binds_the_global_object() {
    holds_the_global(
        "function get(this: any) { return this.val; }
         console.log(get(), get.call({ val: 7 }));",
        "get",
    );
}

#[test]
fn a_callback_without_a_this_argument_has_the_global_object() {
    holds_the_global(
        "function get(this: any, x: any) { return this.val; }
         console.log([1].map(get), [1].map(get, { val: 7 }));",
        "get",
    );
}

/// The function's parameter defaults read the bound `this` too (10.2.11
/// step 24), with no `this` in the body.
#[test]
fn a_parameter_default_reads_the_bound_this() {
    holds_the_global(
        "function get(this: any, a = this.val) { return a; }
         console.log(get.call(undefined), get.call({ val: 7 }));",
        "get",
    );
}

/// Control: no caller passes a nullish this-value, so nothing joins.
#[test]
fn a_function_always_called_on_an_object_keeps_its_class() {
    let b = this_in(
        "function get(this: any) { return this.val; }
         console.log(get.call({ val: 6 }), get.call({ val: 7 }));",
        "get",
        None,
    );
    assert_eq!(b.class_ids.len(), 1, "{b:?}");
    assert!(!b.other && b.prims == 0, "{b:?}");
}

/// Control: a strict function's `this` is the value as passed (step 5).
#[test]
fn a_strict_function_has_the_value_as_passed() {
    let b = this_in(
        "function get(this: any) { 'use strict'; return this ? this.val : 0; }
         console.log(get.call(undefined), get.call({ val: 7 }));",
        "get",
        None,
    );
    assert_eq!(b.class_ids.len(), 1, "{b:?}");
    assert!(!b.other && b.prims != 0, "{b:?}");
}

/// Control: a member call on `undefined` throws before it calls (13.3.6.1,
/// 7.3.2 GetV), so a receiver that may be nullish binds no global object.
#[test]
fn a_member_call_on_a_nullish_value_binds_nothing() {
    let b = this_in(
        "function read(this: any) { return this.v; }
         function mk(v: any): any { return v > 0 ? { v, m: read } : undefined; }
         for (const x of [1, 0, 2]) {
             const o = mk(x);
             try { console.log(o.m()); } catch (e) { console.log('throws'); }
         }",
        "read",
        None,
    );
    assert_eq!(b.class_ids.len(), 1, "{b:?}");
    assert!(!b.other && b.prims == 0, "{b:?}");
}
