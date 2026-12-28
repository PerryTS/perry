//! Rule PXNT-ARRAY (ECMA-262 23.1.3): an `Array.prototype` method whose
//! `this` is a Proxy runs its algorithm on the Proxy. Each step that touches
//! `this` is an internal method of the Proxy with the algorithm's own key:
//! Get of "length" (7.3.19 LengthOfArrayLike) and of an index String
//! (10.5.8), Set of an index and of "length" (10.5.9), HasProperty of an
//! index (10.5.7), Get of "constructor" (10.4.2.4 ArraySpeciesCreate) and
//! Invoke of "join" (23.1.3.36). No trap is asked any other key, and the
//! Proxy reaches no other code.
use super::px_key_num::{all, get_if, site, site_with};
use super::*;

fn call(method: &str, args: &str) -> String {
    format!("console.log(Array.prototype.{method}.call(px{args}));")
}

const READERS: [(&str, &str); 4] = [
    ("at", ", i"),
    ("includes", ", i"),
    ("join", ""),
    ("indexOf", ", i"),
];
const WALKERS: [(&str, &str); 3] = [
    ("forEach", ", (v: any) => { console.log(v); }"),
    ("map", ", (v: any) => v"),
    ("slice", ", i"),
];
const HAS_OUT: &str = "has(t: any, k: any) { external(payload); return true; }";
const SET_OUT: &str = "set(t: any, k: any, v: any, r: any) { external(payload); return true; }";

/// LengthOfArrayLike and the index reads are the get trap's, under "length"
/// and an index String; the trap is asked no member name and no Symbol.
#[test]
fn array_method_gets_length_and_indices_through_the_trap() {
    let mut cases = Vec::new();
    for (m, a) in READERS.iter().chain(&WALKERS) {
        let op = call(m, a);
        cases.push((*m, site("[1, 2]", &get_if("k === \"length\""), &op, false)));
        cases.push((
            *m,
            site(
                "[1, 2]",
                &get_if("typeof k === \"string\" && k !== \"length\" && k !== \"constructor\""),
                &op,
                false,
            ),
        ));
        cases.push((*m, site("[1, 2]", &get_if("k === \"join\""), &op, true)));
        cases.push((*m, site("[1, 2]", &get_if("k === \"toString\""), &op, true)));
        cases.push((
            *m,
            site("[1, 2]", &get_if("typeof k === \"symbol\""), &op, true),
        ));
    }
    all(cases);
}

/// `at`, `includes`, `join` only Get (23.1.3.1, 23.1.3.16, 23.1.3.18):
/// neither the has trap nor the set trap runs. `indexOf`, `forEach`, `map`
/// and `slice` test `kPresent` first (23.1.3.17, 23.1.3.15, 23.1.3.21,
/// 23.1.3.28): the has trap runs; none of them Sets `this`.
#[test]
fn array_method_runs_the_has_trap_only_where_its_algorithm_tests_presence() {
    let mut cases = Vec::new();
    for (m, a) in &READERS {
        let op = call(m, a);
        cases.push((*m, site("[1, 2]", HAS_OUT, &op, *m != "indexOf")));
        cases.push((*m, site("[1, 2]", SET_OUT, &op, true)));
    }
    for (m, a) in &WALKERS {
        let op = call(m, a);
        cases.push((*m, site("[1, 2]", HAS_OUT, &op, false)));
        cases.push((*m, site("[1, 2]", SET_OUT, &op, true)));
    }
    all(cases);
}

/// ArraySpeciesCreate (10.4.2.4) reads "constructor" off the Proxy (IsArray
/// of a Proxy is its target's, 7.2.2): `map` and `slice` ask the get trap
/// for it, `at`, `includes`, `join`, `indexOf` and `forEach` never do.
#[test]
fn array_method_reads_constructor_only_to_create_its_result() {
    let mut cases = Vec::new();
    let ctor = get_if("k === \"constructor\"");
    for (m, a) in READERS.iter().chain(&WALKERS) {
        let creates = matches!(*m, "map" | "slice");
        cases.push((*m, site("[1, 2]", &ctor, &call(m, a), !creates)));
    }
    all(cases);
}

/// What the get trap answers for an index is the element the method reads:
/// `at` returns it, `forEach` and `map` pass it to the callback, with the
/// Proxy as the callback's third argument.
#[test]
fn array_method_reads_the_trap_answer_as_its_element() {
    let answer = "get(t: any, k: any) { return k === \"length\" ? 1 : payload; }";
    let plain = "get(t: any, k: any) { return k === \"length\" ? 1 : 7; }";
    let mut cases = Vec::new();
    for op in [
        "external(Array.prototype.at.call(px, i));",
        "Array.prototype.forEach.call(px, (v: any) => { external(v); });",
        "external(Array.prototype.map.call(px, (v: any) => v)[0]);",
    ] {
        cases.push((op, site("[1, 2]", answer, op, false)));
        cases.push((op, site("[1, 2]", plain, op, true)));
    }
    let third = "Array.prototype.forEach.call(px, (v: any, k: any, o: any) => { external(o.q); });";
    let q = "get(t: any, k: any) { return k === \"q\" ? payload : 1; }";
    cases.push(("third argument", site("[1, 2]", q, third, false)));
    all(cases);
}

/// `push` (23.1.3.23) Sets each item under an index String, then "length";
/// it Gets only "length". `toString` (23.1.3.36) Invokes "join" off the
/// Proxy: the get trap's answer is called with `this` = the Proxy.
#[test]
fn array_push_sets_and_array_to_string_invokes_join() {
    let push = "Array.prototype.push.call(px, 7, ...[8]);";
    let set_if = |test: &str| {
        format!(
            "set(t: any, k: any, v: any, r: any) {{ if ({test}) {{ external(payload); }} return true; }}"
        )
    };
    let to_string = "console.log(Array.prototype.toString.call(px));";
    let join_this = "get(t: any, k: any) { return function (this: any) { external(this.q !== 1 ? payload : 0); return \"\"; }; }";
    all(vec![
        (
            "push: index",
            site("[1, 2]", &set_if("k !== \"length\""), push, false),
        ),
        (
            "push: length",
            site("[1, 2]", &set_if("k === \"length\""), push, false),
        ),
        (
            "push: no symbol",
            site("[1, 2]", &set_if("typeof k === \"symbol\""), push, true),
        ),
        (
            "push: get length",
            site("[1, 2]", &get_if("k === \"length\""), push, false),
        ),
        (
            "push: no index get",
            site("[1, 2]", &get_if("k !== \"length\""), push, true),
        ),
        ("push: no has", site("[1, 2]", HAS_OUT, push, true)),
        (
            "toString: join",
            site("[1, 2]", &get_if("k === \"join\""), to_string, false),
        ),
        (
            "toString: this",
            site("[1, 2]", join_this, to_string, false),
        ),
    ]);
}

/// The receiver reaches the method through a value, not a `.call`: a
/// function that holds `Array.prototype.at` as a field of the object it is
/// called on, and the positional `next` of an array pattern's Proxy.
#[test]
fn array_method_as_a_value_runs_on_the_proxy() {
    let op = "function run(q: any, f: any) { q.m = f; return q.m(i); }\nconsole.log(run(px, Array.prototype.at));";
    let h = |test: &str| {
        format!(
            "get(t: any, k: any, r: any) {{ if ({test}) {{ external(payload); }} return Reflect.get(t, k, r); }}"
        )
    };
    all(vec![
        ("join", site("[1, 2]", &h("k === \"join\""), op, true)),
        (
            "symbol",
            site("[1, 2]", &h("typeof k === \"symbol\""), op, true),
        ),
        ("length", site("[1, 2]", &h("k === \"length\""), op, false)),
    ]);
}

/// Negative control `PERRY_FACTS_SABOTAGE=px_native_this`: the method on a
/// Proxy `this` is the escape again: every trap runs with unknown operands.
#[test]
fn array_method_on_a_proxy_sabotage() {
    let cfg = || FactsConfig {
        sabotage: Some("px_native_this".into()),
        ..FactsConfig::default()
    };
    let mut cases = Vec::new();
    for (m, a) in &READERS {
        let op = call(m, a);
        cases.push((
            *m,
            site_with("[1, 2]", &get_if("k === \"join\""), &op, false, cfg()),
        ));
        cases.push((*m, site_with("[1, 2]", SET_OUT, &op, false, cfg())));
    }
    all(cases);
}
