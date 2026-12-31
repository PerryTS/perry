//! R-FORIN-SELF (`gen/forin_self.rs`): in `for (k in X) X[k] = f(X[k])` what
//! `f` hands back of its argument goes back under the key it was read from
//! (ECMA-262 13.15.2, 10.2.1.3), never under another key of `X` or into
//! another object the loop runs over.
use super::*;

const HEAD: &str = "class R { v: any; constructor(v: any) { this.v = v; } }
class M { m = 1; } class N { n = 1; } class P { p = 1; }
const w = (v: any): any => v;
";

fn kind(src: &str, sabotage: Option<&str>) -> crate::derive::KindFact {
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_owned),
        ..Default::default()
    };
    let pf = facts_with(&format!("{HEAD}{src}"), cfg);
    field(tmpl(&pf, "R"), "v").kind.clone()
}

/// The program's classes `e` holds after `src`, as letters; `top` last.
fn held_with(src: &str, e: &str, sabotage: Option<&str>) -> String {
    let k = kind(
        &format!("{src}\nconst r = new R({e});\nconsole.log(r.v);\n"),
        sabotage,
    );
    let mut s: String = ["M", "N", "P"]
        .into_iter()
        .filter(|c| {
            k.objs
                .iter()
                .any(|o| o.ends_with(c) || o.contains(&format!("{c}@")))
        })
        .collect();
    if k.top {
        s.push_str("+top");
    }
    s
}

fn held(src: &str, e: &str) -> String {
    held_with(src, e, None)
}

/// `e` may hold class `c`.
fn may(src: &str, e: &str, c: &str) {
    let h = held(src, e);
    assert!(
        h.contains(c) || h.contains("top"),
        "{e} holds {h:?}, not {c}\n{src}"
    );
}

/// The loop with body `body` over a parameter `o`.
fn all(body: &str) -> String {
    format!("function all(o: any): any {{ for (const k in o) {{ {body} }} return o; }}\n")
}

/// Keys of the object and of its prototype: no run of the loop per key.
const X: &str = "const x: any = Object.create({ a: new M(), c: new P() }); x.b = new N(); all(x);";

#[test]
fn red_each_key_keeps_its_own_value() {
    let src = all("o[k] = w(o[k]);") + X;
    assert_eq!(held(&src, "x.a"), "M");
    assert_eq!(held(&src, "x.b"), "N");
}

#[test]
fn red_a_callee_known_before_and_after_the_loop() {
    for (pre, post) in [
        ("", "function late(v: any): any { return v; }\n"),
        ("function late(v: any): any { return v; }\n", ""),
    ] {
        let src = format!("{pre}{}{X}\n{post}", all("o[k] = late(o[k]);"));
        assert_eq!(held(&src, "x.a"), "M", "{src}");
    }
}

#[test]
fn red_the_rest_goes_under_every_key_and_no_more() {
    let src = "const f = (v: any): any => typeof v === 'number' ? new P() : v;\n".to_owned()
        + &all("o[k] = f(o[k]);")
        + "const x: any = Object.create({ a: new M(), c: 1 }); x.b = new N(); all(x);";
    assert_eq!(held(&src, "x.a"), "MP");
    assert_eq!(held(&src, "x.b"), "NP");
    assert_eq!(held(&src, "x.c"), "P");
}

#[test]
fn red_two_objects_through_one_loop() {
    let src = all("o[k] = w(o[k]);")
        + "const x: any = Object.create({ a: new M() }); all(x);
             const y: any = Object.create({ a: new N() }); y.b = new P(); all(y);";
    assert_eq!(held(&src, "x.a"), "M");
    assert_eq!(held(&src, "y.a"), "N");
    assert_eq!(held(&src, "y.b"), "P");
}

#[test]
fn red_several_arguments_are_the_read() {
    let src = "const f = (n: any, p: any, q: any): any => n ? p : q;\n".to_owned()
        + &all("o[k] = f(process.argv.length, o[k], o[k]);")
        + X;
    assert_eq!(held(&src, "x.a"), "M");
}

#[test]
fn sabotage_the_next_key_turns_the_red_tests_red() {
    let src = all("o[k] = w(o[k]);") + X;
    assert_ne!(held_with(&src, "x.a", Some("forinself")), "M");
}

#[test]
fn control_the_assignment_is_the_whole_result() {
    let src = "let last: any = null;\n".to_owned() + &all("last = (o[k] = w(o[k]));") + X;
    may(&src, "last", "M");
    may(&src, "last", "N");
}

#[test]
fn control_the_key_or_the_object_changes() {
    let x = "const x: any = all({ a: new M(), b: new N() });";
    let src = "function all(o: any): any { for (let k in o) { k = k === 'a' ? 'b' : 'a'; o[k] = w(o[k]); k = 'a'; o[k] = w(new P()); } return o; }\n".to_owned() + x;
    may(&src, "x.a", "P");
    let src = "function all(o: any): any { const q = o; for (const k in o) { o = { a: new P(), b: 1 }; o[k] = w(o[k]); q[k] = o[k]; } return q; }\n".to_owned() + x;
    may(&src, "x.a", "P");
}

#[test]
fn control_another_object_or_key_is_read() {
    let src =
        "const p: any = { a: new P(), b: new P() };\n".to_owned() + &all("o[k] = w(p[k]);") + X;
    may(&src, "x.a", "P");
    let src = "const j: any = process.argv[2];\n".to_owned() + &all("o[k] = w(o[j]);") + X;
    may(&src, "x.a", "N");
    let src = "const p: any = { b: new P() };\n".to_owned()
        + &all("p[k] = w(o[k]);")
        + "all({ a: new M(), b: new N() });";
    may(&src, "p.a", "M");
}

#[test]
fn control_spread_reassigned_parameter_and_arguments() {
    let src = all("o[k] = w(...[o[k]]);") + X;
    may(&src, "x.a", "M");
    let src = "function f(v: any): any { if (process.argv.length > 9) v = new P(); return v; }\n"
        .to_owned()
        + &all("o[k] = f(o[k]);")
        + X;
    may(&src, "x.a", "M");
    may(&src, "x.a", "P");
    let src =
        "const f: any = function (v: any): any { arguments[0] = new P(); return arguments[0]; };\n"
            .to_owned()
            + &all("o[k] = f(o[k]);")
            + X;
    may(&src, "x.a", "P");
}

#[test]
fn control_the_callee_returns_another_keys_value() {
    let src = "let o2: any = null; const f = (v: any): any => o2 ? o2.b : v;\n".to_owned()
        + &all("o2 = o; o[k] = f(o[k]);")
        + X;
    may(&src, "x.a", "N");
    may(&src, "x.a", "M");
}

#[test]
fn control_bound_call_and_apply_shift_positions() {
    let g = "function f(p: any, q: any): any { return q; }\n";
    for call in [
        "f.call(null, new P(), o[k])",
        "f.apply(null, [new P(), o[k]])",
        "h(o[k])",
        "h2(o[k], new P())",
    ] {
        let src = format!(
            "{g}const h: any = f.bind(null, 1); const h2: any = f.bind(null, 1);\n{}const x: any = all({{ a: new M(), b: new N() }});",
            all(&format!("last = o[k] = {call};"))
        );
        may(&format!("let last: any = null;\n{src}"), "last", "M");
    }
    // The bound value of position 0 comes back, not the read.
    let src =
        "function f(p: any, q: any): any { return p; } const h: any = f.bind(null, new P());\n"
            .to_owned()
            + &all("o[k] = h(o[k]);")
            + X;
    may(&src, "x.a", "P");
}

#[test]
fn control_native_callees_keep_their_result() {
    let src = all("o[k] = Object.freeze(o[k]);") + X;
    may(&src, "x.a", "M");
    let src = "const id: any = Object;\n".to_owned() + &all("o[k] = id(o[k]);") + X;
    may(&src, "x.a", "M");
}

#[test]
fn control_accessors() {
    // The setter stores what the getter gave.
    let src = "let got: any = null; const o0: any = Object.create({ get a() { return new P(); }, set a(v: any) { got = v; } });\n"
        .to_owned()
        + &all("o[k] = w(o[k]);")
        + "all(o0);";
    may(&src, "got", "P");
    let h = held_with(&src, "got", Some("forinself-drop"));
    assert!(!h.contains('P') && !h.contains("top"), "{h}");
}

#[test]
fn control_an_inherited_key_becomes_an_own_one() {
    let src =
        "const proto: any = { a: new M(), b: new N() }; const c: any = Object.create(proto);\n"
            .to_owned()
            + &all("o[k] = w(o[k]);")
            + "all(c); proto.a = new P(); const d: any = Object.assign({}, c);";
    may(&src, "d.a", "M");
    may(&src, "c.a", "M");
}

#[test]
fn control_a_delete_by_an_earlier_argument() {
    let src = "function del(o: any): any { delete o.a; return 1; } const f = (n: any, v: any): any => v;\n"
        .to_owned()
        + &all("o[k] = f(del(o), o[k]);")
        + "const c: any = { a: new M(), b: 1 }; Object.setPrototypeOf(c, { a: new P() }); all(c);";
    may(&src, "c.a", "P");
}

#[test]
fn control_a_write_by_an_earlier_argument() {
    let src = "function put(o: any): any { o.a = new P(); return 1; } const f = (n: any, v: any): any => v;\n"
        .to_owned()
        + &all("o[k] = f(put(o), o[k]);")
        + X;
    may(&src, "x.a", "P");
}

#[test]
fn control_array_proxy_and_unknown_subjects() {
    let src = all("o[k] = w(o[k]);") + "const x: any = all([new M(), new N()]);";
    may(&src, "x[0]", "M");
    let src = "let got: any = null;\n".to_owned()
        + &all("o[k] = w(o[k]);")
        + "all(new Proxy({ a: 1 }, { get() { return new P(); }, set(t: any, k: any, v: any) { got = v; return true; } }));";
    may(&src, "got", "P");
    let src = all("o[k] = w(o[k]);")
        + "const u: any = JSON.parse(process.argv[2]); u.z = new M(); all(u);";
    may(&src, "u.z", "M");
}

#[test]
fn control_nested_forms() {
    let src = all("o[k] = w(w(o[k]));") + X;
    may(&src, "x.a", "M");
    let src = "const f = (v: any, n: any): any => v;\n".to_owned()
        + &all("o[k] = f(o[k], f(new P(), o[k]));")
        + X;
    assert_eq!(held(&src, "x.a"), "M");
    let src = "const mk = (v: any): any => (u: any): any => v;\n".to_owned()
        + &all("o[k] = mk(new P())(o[k]);")
        + X;
    may(&src, "x.a", "P");
}

/// The rule never gives a key more than the store of the whole result: what
/// `f` does not hand back does not come back through the copy. The setter
/// holds what a plain call of `f` with the getter's value holds.
#[test]
fn red_only_what_the_callee_hands_back() {
    let acc = "let got: any = null;
const x: any = Object.create({ get a() { return new P(); }, set a(v: any) { got = v; } });
";
    for (f, want) in [
        ("(v: any): any => 1", ""),
        ("(v: any): any => new M()", "M"),
        ("(v: any): any => v === null ? v : 1", ""),
        ("(v: any): any => typeof v === \"undefined\" ? v : 1", ""),
        (
            "(v: any): any => typeof v === \"number\" ? v : new M()",
            "M",
        ),
        ("(v: any): any => v", "P"),
    ] {
        let src = format!("const f = {f};\n{}{acc}all(x);", all("o[k] = f(o[k]);"));
        assert_eq!(held(&src, "got"), want, "{src}");
    }
    // `f` hands back no object here (ECMA-262 7.2.16 IsStrictlyEqual), but no
    // guard narrows to `undefined` alone by `=== undefined`: the call itself
    // holds its argument. The rule adds nothing to that.
    for f in [
        "(v: any): any => v === undefined ? v : 1",
        "(v: any): any => { if (v === undefined) return v; return 1; }",
    ] {
        let [rule, call] = ["o[k] = f(o[k]);", "got = f(o[k]);"].map(|b| {
            let acc = "const x: any = Object.create({ get a() { return new P(); }, set a(v: any) { got = v; } });";
            held(&format!("let got: any = null;\nconst f = {f};\n{}{acc}all(x);", all(b)), "got")
        });
        assert_eq!(rule, call, "{f}");
    }
}

/// A callee that hands nothing back makes no unknown value of the subject's.
#[test]
fn red_an_unknown_subject_stores_no_value_of_its_own() {
    let src = "const f = (v: any): any => 1;\n".to_owned()
        + &all("o[k] = f(o[k]);")
        + "const y: any = Object.create({ a: new N() }); all(y); all(JSON.parse(process.argv[2]));";
    assert_eq!(held(&src, "y.a"), "N");
}

#[test]
fn control_a_narrowed_return_keeps_its_values() {
    for f in [
        "(v: any): any => v === undefined ? new P() : v",
        "(v: any): any => v ? v : new P()",
        "(v: any): any => { if (v == null) return new P(); return v; }",
    ] {
        let src = format!("const f = {f};\n{}{X}", all("o[k] = f(o[k]);"));
        may(&src, "x.a", "M");
        may(&src, "x.b", "N");
        may(&src, "x.a", "P");
    }
}

/// Two objects with the same listed keys through one loop: a run per key,
/// both objects in it.
const XY: &str = "const x: any = { a: new M(), b: 1 }; const y: any = { a: new N(), c: new P() };
for (const o of [x, y]) for (const k in o) o[k] = f(o[k]);";

#[test]
fn red_listed_keys_stay_in_their_own_object() {
    let src = "const f = (v: any): any => v;\n".to_owned() + XY;
    assert_eq!(held(&src, "x.a"), "M");
    assert_eq!(held(&src, "y.a"), "N");
    assert_eq!(held(&src, "y.c"), "P");
}

#[test]
fn red_listed_keys_the_rest_goes_into_every_object() {
    let src = "class Q { q = 1; }
const f = (v: any): any => process.argv.length > 9 ? new P() : v;\n"
        .to_owned()
        + XY;
    assert_eq!(held(&src, "x.a"), "MP");
    assert_eq!(held(&src, "x.b"), "P");
    assert_eq!(held(&src, "y.a"), "NP");
}

#[test]
fn red_listed_keys_a_narrowed_return() {
    let src = "const f = (v: any): any => typeof v === 'object' ? v : null;\n".to_owned() + XY;
    assert_eq!(held(&src, "x.a"), "M");
    assert_eq!(held(&src, "y.a"), "N");
}

#[test]
fn red_listed_keys_two_spread_copies() {
    let src = all("o[k] = w(o[k]);")
        + "const rest = (...p: any[]): any => ({ ...p[0] });
const x: any = all({ a: new M(), b: new N() });
const y: any = all(rest({ a: new N(), r: 1 }));";
    assert_eq!(held(&src, "x.a"), "M");
    assert_eq!(held(&src, "y.a"), "N");
}

#[test]
fn listed_keys_values_under_unknown_keys_are_kept() {
    // `y` is also written under a key the program's text does not name.
    let src = "const f = (v: any): any => v;
const z: any = {}; z[process.argv[2]] = new P();\n"
        .to_owned()
        + "const x: any = { a: new M() };
for (const o of [x, z]) for (const k in o) o[k] = f(o[k]);";
    may(&src, "z.a", "P");
    may(&src, "z.b", "P");
    may(&src, "x.a", "M");
}

#[test]
fn listed_keys_a_getter_of_the_object_or_its_prototype() {
    let src = "const f = (v: any): any => v;
const x: any = { got: null, get a() { return new M(); }, set a(v: any) { this.got = v; } };
const y: any = Object.create({ get a() { return new N(); }, set a(v: any) { this.got = v; } });
for (const o of [x, y]) for (const k in o) o[k] = f(o[k]);";
    may(src, "x.got", "M");
    may(src, "y.got", "N");
}

#[test]
fn sabotage_no_copy_loses_a_listed_key() {
    let src = "const f = (v: any): any => v;
const x: any = { get a() { return new M(); }, set a(v: any) { this.got = v; } };
for (const k in x) x[k] = f(x[k]);";
    may(src, "x.got", "M");
    assert_eq!(held_with(src, "x.got", Some("forinself-drop")), "");
}

/// A getter the walk finds on the prototype runs with the enumerated object
/// as `this` (ECMA-262 10.1.8.1 step 7), never with the prototype.
#[test]
fn red_an_inherited_getter_has_the_subject_as_this() {
    let acc = "let got: any = null;
const pr: any = new M();
Object.defineProperty(pr, \"p\", { enumerable: true, get(this: any) { got = this; return 1; }, set(v: any) {} });
const x: any = Object.create(pr); x.b = new N(); all(x);";
    for body in [
        "o[k] = w(o[k]);",
        "const t = o[k]; o[k] = w(t);",
        "o[k] = o[k];",
    ] {
        assert_eq!(held(&(all(body) + acc), "got"), "", "{body}");
    }
}
