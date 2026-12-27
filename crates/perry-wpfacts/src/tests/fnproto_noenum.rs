//! R-FNPROTO-NOENUM: an enumeration of a function born with `prototype`
//! never yields the key "prototype".
//!
//! ECMA-262 10.2.5 MakeConstructor step 5 (function declarations and
//! expressions), 15.5.x / 15.6.x (generator and async generator functions)
//! and 15.7.14 (classes) define the own `prototype` with [[Enumerable]]:
//! false and [[Configurable]]: false. 10.1.6.3 step 5 keeps a
//! non-configurable property's [[Enumerable]] for the object's life and
//! 10.1.10 refuses its delete. 14.7.5.10 (for-in), 7.3.23 (Object.keys /
//! values / entries), 7.3.26 (spread, rest) and 20.1.2.1 (Object.assign)
//! read own enumerable keys only, and a for-in hides an inherited key behind
//! an own non-enumerable one of its name.
//!
//! So (a) the birth definition of the key marks nothing enumerable, (b) a
//! store `X[k] = v` in `for (k in X)` writes each object only under the
//! keys its own enumeration yields (the pairing), never the `prototype` of a
//! function born with it, (c) unknown code that holds the function cannot
//! open that key, (d) no enumerating reader lists it.
//!
//! Not covered, as before: arrows, methods, accessors, async functions and
//! bound functions have no own `prototype` until a store makes an
//! enumerable one; a key "prototype" another object's enumeration yields
//! still writes it; so does an unknown key that is no enumerated key.
use super::*;

fn v_with(src: &str, sabotage: Option<&str>) -> crate::derive::KindFact {
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_owned),
        ..Default::default()
    };
    let pf = facts_with(src, cfg);
    field(tmpl(&pf, "R"), "v").kind.clone()
}

fn v(src: &str) -> crate::derive::KindFact {
    v_with(src, None)
}

const R: &str = "class R { v: any; constructor(v: any) { this.v = v; } }\nclass Mk { x = 1; }\n";
const EXT: &str = "import \"unseen-host\";\ndeclare const ext: any;\n";
const OBJS: &str = "function objs(objects: any): any { for (const name in objects) { objects[name] = new Mk(); } return objects; }\n";

fn has_mk(k: &crate::derive::KindFact) -> bool {
    k.objs.iter().any(|o| o.contains("Mk"))
}

/// The kinds born with an own `prototype`, each bound to `F`.
const BORN: [(&str, &str); 5] = [
    (
        "declaration",
        "function F0(this: any) { this.q = 1; }\nconst F: any = F0;\n",
    ),
    (
        "expression",
        "const F: any = function (this: any) { this.q = 1; };\n",
    ),
    (
        "generator",
        "function* F0() { yield 1; }\nconst F: any = F0;\n",
    ),
    (
        "async generator",
        "async function* F0() { yield 1; }\nconst F: any = F0;\n",
    ),
    ("class", "class F0 { q = 1; }\nconst F: any = F0;\n"),
];

/// The kinds without one.
const NOT_BORN: [(&str, &str); 5] = [
    ("arrow", "const F: any = () => 1;\n"),
    (
        "method",
        "const H: any = { m() { return 1; } };\nconst F: any = H.m;\n",
    ),
    (
        "getter",
        "const H: any = { get g() { return 1; } };\nconst F: any = Object.getOwnPropertyDescriptor(H, \"g\")!.get;\n",
    ),
    (
        "async function",
        "const F: any = async function () { return 1; };\n",
    ),
    (
        "bound",
        "const F: any = (function (this: any) { return 1; }).bind(null);\n",
    ),
];

/// Unit 1: the minimal program. `for (k in F) F[k] = g; new F()`: the
/// instance's `constructor` is F alone, and nothing stored is its prototype.
#[test]
fn u1_a_for_in_store_into_the_function_leaves_its_prototype() {
    let head = format!(
        "{R}const F: any = function (this: any) {{ this.q = 1; }};\nF.a = 1;\nfor (const k in F) {{ F[k] = new Mk(); }}\n"
    );
    let p = v(&format!(
        "{head}const r = new R(F.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(!p.top && !has_mk(&p), "F.prototype {p:?}");
    let a = v(&format!("{head}const r = new R(F.a);\nconsole.log(r.v);\n"));
    assert!(has_mk(&a), "F.a {a:?}");
    let c = v(&format!(
        "{head}const o = new F();\nconst r = new R(o.constructor);\nconsole.log(r.v);\n"
    ));
    assert!(!c.top && !has_mk(&c), "o.constructor {c:?}");
    // A function object born per run of its enclosing body: the default
    // prototype object's `constructor` is that function.
    let c = v(&format!(
        "{R}function mk(): any {{ return function (this: any) {{ this.q = 1; }}; }}\nconst F: any = mk();\nF.a = 1;\nfor (const k in F) {{ F[k] = new Mk(); }}\nconst o = new F();\nconst r = new R(o.constructor);\nconsole.log(r.v);\n"
    ));
    assert!(
        !c.top && c.funcs == 1 && !has_mk(&c),
        "o.constructor of a per-run function {c:?}"
    );
    let x = v(&format!(
        "{head}const o = new F();\nconst r = new R(o.x);\nconsole.log(r.v);\n"
    ));
    assert!(
        !x.top && x.prims & crate::model::prim::NUM == 0,
        "o.x {x:?}"
    );
}

/// Unit 2: one per kind born with it; a named store keeps it non-enumerable.
#[test]
fn u2_each_kind_born_with_prototype_keeps_it() {
    for (kind, def) in BORN {
        let k = v(&format!(
            "{R}{def}F.a = 1;\nfor (const k in F) {{ F[k] = new Mk(); }}\nconst r = new R(F.prototype);\nconsole.log(r.v);\n"
        ));
        eprintln!("{kind} {k:?}");
        assert!(!k.top && !has_mk(&k), "{kind}: F.prototype {k:?}");
    }
    for (kind, def) in &BORN[..4] {
        let k = v(&format!(
            "{R}{def}F.prototype = {{ z: 1 }};\nF.a = 1;\nfor (const k in F) {{ F[k] = new Mk(); }}\nconst r = new R(F.prototype);\nconsole.log(r.v);\n"
        ));
        eprintln!("stored {kind} {k:?}");
        assert!(
            !k.top && !has_mk(&k),
            "{kind}, after a named store: F.prototype {k:?}"
        );
    }
}

/// Unit 3: one per kind without it: `F.prototype = x` makes an enumerable
/// key, which the for-in yields and the store writes.
#[test]
fn u3_a_kind_without_prototype_has_an_enumerable_one_once_stored() {
    for (kind, def) in NOT_BORN {
        let k = v(&format!(
            "{R}{def}F.prototype = {{ z: 1 }};\nfor (const k in F) {{ F[k] = new Mk(); }}\nconst r = new R(F.prototype);\nconsole.log(r.v);\n"
        ));
        eprintln!("{kind} {k:?}");
        assert!(k.top || has_mk(&k), "{kind}: F.prototype {k:?}");
    }
}

/// S1: an arrow counted as born with `prototype` loses the stored value.
#[test]
fn s1_sabotage_an_arrow_counted_as_born_with_prototype() {
    let (_, def) = NOT_BORN[0];
    let src = format!(
        "{R}{def}F.prototype = {{ z: 1 }};\nfor (const k in F) {{ F[k] = new Mk(); }}\nconst r = new R(F.prototype);\nconsole.log(r.v);\n"
    );
    let ok = v(&src);
    assert!(ok.top || has_mk(&ok), "{ok:?}");
    let k = v_with(&src, Some("fnprotoarrow"));
    assert!(!k.top && !has_mk(&k), "{k:?}");
}

const P11: &str = "const F: any = function (this: any) { this.q = 1; };\nconst other: any = { a: 1, prototype: 2 };\nfor (const k in other) { F[k] = new Mk(); }\nconst r = new R(F.prototype);\nconsole.log(r.v);\n";

/// Unit 4: a key "prototype" ANOTHER object's enumeration yields writes
/// it; so does `Object.assign(F, { prototype: x })`.
#[test]
fn u4_a_prototype_key_of_another_subject_writes_it() {
    let k = v(&format!("{R}{P11}"));
    assert!(has_mk(&k), "for-in over another object: {k:?}");
    let k = v(&format!(
        "{R}const F: any = function (this: any) {{ this.q = 1; }};\nObject.assign(F, {{ prototype: new Mk() }});\nconst r = new R(F.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(has_mk(&k), "Object.assign: {k:?}");
    // Two values of one binding: the record's key "prototype" is a key of
    // the record, written into the record alone.
    let k = v(&format!(
        "{R}{OBJS}const F: any = function (this: any) {{ this.q = 1; }};\nF.a = 1;\nconst rec: any = {{ a: 1, prototype: 2 }};\nobjs(F); objs(rec);\nconst r = new R(rec.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(has_mk(&k), "the record's own key: {k:?}");
}

/// The same with a key set no rule names beside the "prototype" key.
const P11_OPEN: &str = "const F: any = function (this: any) { this.q = 1; };\nconst other: any = { a: 1, prototype: 2 };\nother[\"k\" + String(Math.random())] = 1;\nfor (const k in other) { F[k] = new Mk(); }\nconst r = new R(F.prototype);\nconsole.log(r.v);\n";

/// S2: the rule applied by the RECEIVER of the store loses p11's value.
#[test]
fn s2_sabotage_the_rule_by_the_receiver() {
    let ok = v(&format!("{R}{P11_OPEN}"));
    assert!(ok.top || has_mk(&ok), "{ok:?}");
    let k = v_with(&format!("{R}{P11_OPEN}"), Some("fnprotorecv"));
    assert!(!k.top && !has_mk(&k), "{k:?}");
}

/// Unit 5: an unknown String key that is no enumerated key writes it.
#[test]
fn u5_an_unknown_key_writes_prototype() {
    let k = v(&format!(
        "{R}const F: any = function (this: any) {{ this.q = 1; }};\nconst key: string = String(Math.random());\nF[key] = new Mk();\nconst r = new R(F.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(k.top || has_mk(&k), "{k:?}");
    // The loop's binding written in the body: the receiver is no longer the
    // enumerated object.
    let k = v(&format!(
        "{R}function objs(objects: any, other: any): any {{ for (const name in objects) {{ objects[name] = new Mk(); objects = other; }} return objects; }}\nconst F: any = function (this: any) {{ this.q = 1; }};\nobjs({{ a: 1, prototype: 2 }}, F);\nconst r = new R(F.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(k.top || has_mk(&k), "binding written in the loop: {k:?}");
    // The key changed before the store.
    let k = v(&format!(
        "{R}function objs(objects: any): any {{ for (let name in objects) {{ name = \"p\" + \"rototype\".slice(0); objects[name] = new Mk(); }} return objects; }}\nconst F: any = function (this: any) {{ this.q = 1; }};\nF.a = 1;\nobjs(F);\nconst r = new R(F.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(k.top || has_mk(&k), "key written in the loop: {k:?}");
}

/// Unit 6: the enumerating readers of a function born with it do not carry
/// `prototype`; the listing ones do.
#[test]
fn u6_enumerating_readers_do_not_list_prototype() {
    let head = format!(
        "{R}const F: any = function (this: any) {{ this.q = 1; }};\nF.prototype = new Mk();\nF.a = 1;\n"
    );
    for (what, read) in [
        (
            "spread",
            "const c: any = { ...F };\nconst r = new R(c.prototype);\n",
        ),
        (
            "assign",
            "const c: any = Object.assign({}, F);\nconst r = new R(c.prototype);\n",
        ),
        (
            "for-in read",
            "let r: any = null;\nfor (const k in F) { r = new R(F[k]); }\n",
        ),
    ] {
        let k = v(&format!("{head}{read}console.log(r.v);\n"));
        eprintln!("{what} {k:?}");
        assert!(!k.top && !has_mk(&k), "{what}: {k:?}");
    }
    let k = v(&format!(
        "{head}const d: any = Object.getOwnPropertyDescriptors(F);\nconst r = new R(d.prototype.value);\nconsole.log(r.v);\n"
    ));
    assert!(k.top || has_mk(&k), "descriptors: {k:?}");
    let k = v(&format!(
        "{head}const r = new R(F.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(has_mk(&k), "the named read: {k:?}");
}

const ESC_NAME: &str = "const F: any = function (this: any) { this.q = 1; };\nObject.defineProperty(F, \"name\", { value: new Mk(), configurable: true });\next(F);\nconst c: any = { ...F };\nconst r = new R(c.name);\nconsole.log(r.v);\n";

/// Unit 7: in unknown code's hands `prototype` stays closed; `name`
/// (configurable) may be redefined enumerable.
#[test]
fn u7_escape_does_not_open_prototype() {
    let k = v(&format!(
        "{EXT}{R}const F: any = function (this: any) {{ this.q = 1; }};\nF.prototype = new Mk();\next(F);\nconst c: any = {{ ...F }};\nconst r = new R(c.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(!has_mk(&k), "spread of an escaped function: {k:?}");
    let k = v(&format!(
        "{EXT}{R}class Other {{ y = 1; }}\nconst F: any = function (this: any) {{ this.q = 1; }};\nF.prototype = new Other();\next(F);\nfor (const k in F) {{ F[k] = new Mk(); }}\nconst o = new F();\nconst r = new R(Object.getPrototypeOf(o));\nconsole.log(r.v);\n"
    ));
    assert!(!has_mk(&k), "for-in store into an escaped function: {k:?}");
    let k = v(&format!("{EXT}{R}{ESC_NAME}"));
    assert!(k.top || has_mk(&k), "name after escape: {k:?}");
}

/// Unit 8, edge 2: the receiver set holds the function next to a record
/// with an open key set (computed keys). The record's keys are stored into
/// the record, the function's into the function.
#[test]
fn u8_an_open_record_beside_the_function_writes_no_prototype() {
    let head = format!(
        "{R}{OBJS}const F: any = function (this: any) {{ this.q = 1; }};\nF.a = 1;\nconst rec: any = {{}};\nfor (let n = 0; n < 3; n++) {{ rec[\"k\" + String(n * 7)] = n; }}\nobjs(F); objs(rec);\n"
    );
    let k = v(&format!(
        "{head}const r = new R(F.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(!k.top && !has_mk(&k), "F.prototype {k:?}");
    let k = v(&format!(
        "{head}const o = new F();\nconst r = new R(o.constructor);\nconsole.log(r.v);\n"
    ));
    assert!(!k.top && !has_mk(&k), "o.constructor {k:?}");
    let k = v(&format!("{head}const r = new R(F.a);\nconsole.log(r.v);\n"));
    assert!(has_mk(&k), "F.a {k:?}");
    let k = v(&format!(
        "{head}const r = new R(rec.k7);\nconsole.log(r.v);\n"
    ));
    assert!(has_mk(&k), "rec.k7 {k:?}");
    // The function written under an unknown key of its own: every String
    // but `prototype`.
    let k = v(&format!(
        "{R}{OBJS}const F: any = function (this: any) {{ this.q = 1; }};\nconst fa: any = function () {{ return 1; }};\nfa[\"k\" + String(Math.random())] = 1;\nobjs(fa); objs(F);\nconst r = new R(fa.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(!k.top && !has_mk(&k), "open function: prototype {k:?}");
    let k = v(&format!(
        "{R}{OBJS}const fa: any = function () {{ return 1; }};\nfa[\"k\" + String(Math.random())] = 1;\nobjs(fa);\nconst r = new R(fa.k1);\nconsole.log(r.v);\n"
    ));
    assert!(has_mk(&k), "open function: another key {k:?}");
}

/// Unit 8b: a Proxy among the values of the binding yields any key (its
/// ownKeys trap), into itself alone.
#[test]
fn u8_a_proxy_beside_the_function_writes_itself() {
    let head = format!(
        "{R}{OBJS}const F: any = function (this: any) {{ this.q = 1; }};\nF.a = 1;\nlet seen: any = null;\nconst p: any = new Proxy({{}}, {{ ownKeys() {{ return [\"prototype\"]; }}, getOwnPropertyDescriptor() {{ return {{ value: 1, enumerable: true, configurable: true }}; }}, set(t: any, k: any, val: any) {{ seen = val; return true; }} }});\nobjs(F); objs(p);\n"
    );
    let k = v(&format!(
        "{head}const r = new R(F.prototype);\nconsole.log(r.v);\n"
    ));
    assert!(!k.top && !has_mk(&k), "F.prototype {k:?}");
    let k = v(&format!(
        "{head}const r = new R(seen);\nconsole.log(r.v);\n"
    ));
    assert!(k.top || has_mk(&k), "the set trap's value {k:?}");
}

const ESC_CTOR: &str = "const F: any = function (this: any) { this.q = 1; };\nconst P: any = F.prototype;\next(P);\nconst c: any = { ...P };\nconst r = new R(c.constructor);\nconsole.log(r.v);\n";

/// Unit 9: the `constructor` of the default prototype object is born
/// non-enumerable but configurable: no enumeration yields it until unknown
/// code holds the object.
#[test]
fn u9_default_prototype_constructor() {
    let k = v(&format!(
        "{R}const F: any = function (this: any) {{ this.q = 1; }};\nconst P: any = F.prototype;\nconst c: any = {{ ...P }};\nconst r = new R(c.constructor);\nconsole.log(r.v);\n"
    ));
    assert!(
        !k.top && k.funcs == 0,
        "spread of the prototype object: {k:?}"
    );
    let k = v(&format!(
        "{R}const F: any = function (this: any) {{ this.q = 1; }};\nconst P: any = F.prototype;\nfor (const k in P) {{ P[k] = new Mk(); }}\nconst r = new R(P.constructor);\nconsole.log(r.v);\n"
    ));
    assert!(
        !k.top && !has_mk(&k),
        "for-in store into the prototype object: {k:?}"
    );
    let k = v(&format!("{EXT}{R}{ESC_CTOR}"));
    assert!(k.top || k.funcs >= 1, "after escape: {k:?}");
}
