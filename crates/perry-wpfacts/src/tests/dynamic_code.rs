//! DECISIONS 213: dynamic code is a call whose callee may be the intrinsic
//! Function constructor (or `eval`, `node:vm`) itself. A read finds it as
//! the `constructor` of `Function.prototype`, which only a function's
//! prototype chain reaches: a computed read off an object literal's chain
//! finds `Object` and `Object.prototype`'s methods, no dynamic code.

use super::*;

const PRELUDE: &str = r#"
    class D { y = 2; }
    const d = new D();
    const k = String(process.argv[2]);
"#;

fn d_escape(body: &str) -> Option<String> {
    let pf = facts(&format!("{PRELUDE}{body}\nconsole.log(d.y);"));
    tmpl(&pf, "D").escape.clone()
}

/// The facts conclude that the Function constructor may run.
fn dynamic(body: &str) -> bool {
    let pf = facts_with(&format!("{PRELUDE}{body}\nconsole.log(d.y);"), interp_cfg());
    pf.interp
        .as_deref()
        .is_some_and(|g| g.contains("Function(...)"))
}

#[test]
fn dispatch_table_read_is_no_dynamic_code() {
    // `forEachChildTable[node.kind](...)`: the table's functions, or what
    // `Object.prototype` holds under the key.
    let table = "const table: any = { a(o: any) { return o.y; }, b(o: any) { return o.y; } };";
    assert_eq!(
        d_escape(&format!(
            "{table} const fn = table[k]; if (fn !== undefined) fn(d);"
        )),
        None
    );
    assert!(!dynamic(&format!(
        "{table} const fn = table[k]; if (fn !== undefined) fn(d);"
    )));
    // As a method: `Object.prototype`'s methods run on the table.
    assert_eq!(d_escape(&format!("{table} table[k](d);")), None);
    assert!(!dynamic(&format!("{table} table[k](d);")));
    // An array's `constructor` is `Array`.
    assert!(!dynamic(
        "const a: any = [1]; const C = a.constructor; C(d);"
    ));
    assert!(!dynamic("const a: any = [1]; a.constructor(d);"));
    // Under a computed key: `Array.prototype`'s members, no Function.
    assert!(!dynamic("const a: any = [1]; const g = a[k]; g(d);"));
    assert!(!dynamic("const a: any = [1]; a[k](d);"));
}

#[test]
fn function_constructor_is_dynamic_code() {
    assert!(dynamic(
        "new Function('o', 'o.x = 1')(d); const F: any = Function; F(d);"
    ));
    assert!(dynamic("const F: any = Function; F(d);"));
    // A function's `constructor`, also under a computed key.
    assert!(dynamic("const g: any = function () {}; g.constructor(d);"));
    assert!(dynamic(
        "const g: any = function () {}; const h = g[k]; h(d);"
    ));
    // Closed world (owner 2026-11-14): without interpreted code the
    // Function constructor runs no program text; the other members a
    // function holds under the key (`call`, `apply`, `bind`,
    // `Object.prototype`'s) keep nothing of `d` with `this` = `g`.
    assert_eq!(d_escape("const g: any = function () {}; g[k](d);"), None);
    assert!(dynamic("class A {} (A as any)[k](d);"));
    // A builtin constructor is a function: its `constructor` is Function.
    assert!(dynamic("const O: any = Object; O.constructor(d);"));
    assert!(dynamic(
        "const O: any = Object; const c = O.constructor; c(d);"
    ));
    assert!(dynamic("const O: any = Object; O[k](d);"));
    // PXCHAIN: the value read is the same set as the method form's callee;
    // closed world, a bare call of each keeps `d` (Function.prototype's
    // members throw on `this` = undefined, 20.2.3).
    assert!(dynamic("const O: any = Object; const h = O[k]; h(d);"));
    assert_eq!(
        d_escape("const O: any = Object; const h = O[k]; h(d);"),
        None
    );
    assert_eq!(
        d_escape("const g: any = function () {}; const h = g[k]; h(d);"),
        None
    );
    assert_eq!(d_escape("class A {} const h = (A as any)[k]; h(d);"), None);
    assert!(dynamic(
        "const t: any = { a: 1 }; const c = t[k]; const f = c[k]; f(d);"
    ));
}

/// The constructor of each other function kind (`%AsyncFunction%` 27.7.1.1,
/// `%GeneratorFunction%` 27.3.1.1, `%AsyncGeneratorFunction%` 27.4.1.1) runs
/// CreateDynamicFunction as `Function` does, however it is reached and
/// called. Each body reads the constructor off the kind's intrinsic
/// prototype, a known value since rule FN-KIND-PROTO (before it, off ⊤).
#[test]
fn the_constructor_of_every_function_kind_is_dynamic_code() {
    let kinds = [
        "async function t() {}",
        "const t: any = async () => 1;",
        "function* t() {}",
        "async function* t() {}",
    ];
    let forms = [
        "(Object.getPrototypeOf(t) as any).constructor(k);",
        "const C: any = Object.getPrototypeOf(t).constructor; C(k);",
        "const C: any = Object.getPrototypeOf(t).constructor; new C(k);",
        "const C: any = (t as any).constructor; C(k);",
        "new (t as any).constructor(k);",
        "const p: any = (t as any).__proto__; const c = 'constructor'; p[c](k);",
        "const C: any = Object.getPrototypeOf(t).constructor; C.call(null, k);",
        "const C: any = Object.getPrototypeOf(t).constructor; C.apply(null, [k]);",
        "const C: any = Object.getPrototypeOf(t).constructor; C.bind(null, 'a')(k);",
        "const C: any = Object.getPrototypeOf(t).constructor; new (C.bind(null, 'a'))(k);",
        "const C: any = Object.getPrototypeOf(t).constructor; Reflect.apply(C, null, [k]);",
        "const C: any = Object.getPrototypeOf(t).constructor; Reflect.construct(C, [k]);",
        "const C: any = Object.getPrototypeOf(t).constructor; [k].map(C);",
        "const C: any = Object.getPrototypeOf(t).constructor; class X extends C {} new X(k);",
        "const pick = (o: any) => Object.getPrototypeOf(o); pick({}); new (pick(t).constructor)(k);",
    ];
    let mut missed = Vec::new();
    for kind in kinds {
        for form in forms {
            if !dynamic(&format!("{kind} {form}")) {
                missed.push(format!("{kind} {form}"));
            }
        }
        // Control: the constructor read and not called is no dynamic code.
        assert!(
            !dynamic(&format!(
                "{kind} console.log(Object.getPrototypeOf(t).constructor === Function);"
            )),
            "{kind}"
        );
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn prototype_given_as_a_value_may_be_function_prototype() {
    assert!(dynamic(
        "const p: any = { __proto__: Function.prototype }; p.constructor(d);"
    ));
    assert!(dynamic(
        "const q: any = {}; Object.setPrototypeOf(q, Function.prototype); q.constructor(d);"
    ));
    assert!(dynamic(
        "const c: any = Object.create(Function.prototype); c.constructor(d);"
    ));
    assert!(dynamic(
        "function F(this: any) {} F.prototype = Function.prototype; const f: any = new (F as any)(); f.constructor(d);"
    ));
}

#[test]
fn object_prototype_method_value_runs_on_its_receiver() {
    // The value may be `__defineGetter__`: called on `h` it installs an
    // accessor there.
    let pf = facts(
        r#"
        class H { z = 1; }
        const k = String(process.argv[2]);
        const h = new H();
        const m: any = ({} as any)[k];
        (h as any).m = m;
        (h as any).m("y", () => 1);
        console.log(h.z);
        "#,
    );
    assert!(tmpl(&pf, "H").escape.is_none(), "{}", pf.dump_text());
    assert!(matches!(
        site(&pf, "z").verdict,
        Verdict::T0Mono | Verdict::T0Set
    ));
    // Installing does not hand the accessor or its result to unknown code.
    assert_eq!(d_escape("const t: any = {}; t[k](d);"), None);
    assert_eq!(d_escape("const t: any = {}; t[k]('y', () => d);"), None);
    // `external` is the unseen module's code.
    let pf = facts(&unseen(&format!(
        "{PRELUDE}const t: any = {{}}; t[k]('y', () => d); external(t.y);\nconsole.log(d.y);"
    )));
    assert!(tmpl(&pf, "D").escape.is_some(), "{}", pf.dump_text());
}

/// DEC 250 leaves the intrinsic constructor writable. A real unseen module
/// can replace it before any program store. A class prototype supplies its
/// own constructor instead (OrdinaryGet, 10.1.8.1).
#[test]
fn a_store_into_top_reaches_the_seeded_chains() {
    let f = "function (o: any) { o.y = 'x'; }";
    let named = format!("t.constructor = {f};");
    let computed = format!("declare const kk: string; t[kk] = {f};");
    let elsewhere = format!("t.unrelated = {f};");
    for (recv, inherited) in [
        ("[1]", true),
        ("{ a: 1 }", true),
        ("{}", true),
        ("{ f() { return 1; } }", true),
        ("new (class P {})()", false),
    ] {
        for read in [
            "o.constructor(d);",
            "const C = o.constructor; C(d);",
            "o[key](d);",
            "const C = o[key]; C(d);",
        ] {
            let r = format!("const o: any = {recv}; {read}");
            let start = format!("{TOP}{CTOR_OR_FINAL}");
            let check = |body: String| {
                assert_eq!(d_escape(&body).is_some(), inherited, "{body}");
            };
            check(format!("{start}{r}"));
            for write in [&named, &computed, &elsewhere] {
                check(format!("{start}{write}{r}"));
                check(format!("{start}{r}{write}"));
            }
        }
    }
}

/// `t` is a value an unseen module's code supplies.
const TOP: &str =
    "import \"unseen-host\"; declare const unknown: any; const t: any = unknown.reach(0);";

/// BFI census (6,450 sites in the all-knobs-off arm): a key whose values
/// are all numbers names no `Object.prototype` method (no intrinsic
/// prototype has a numeric member), so `table[n](...)` cannot run
/// `__defineGetter__` and sink its accessor argument. The call carries its
/// key node (`Cons::IdxMCall`, DECISIONS 217): its values decide, not its
/// type.
#[test]
fn a_numeric_key_names_no_object_prototype_method() {
    let table =
        "const table: any = { 0(a: any, b: any) { return 1; }, 1(a: any, b: any) { return 2; } };";
    let n = "const n = Math.random() > 0.5 ? 0 : 1;";
    assert_eq!(
        d_escape(&format!("{table} {n} table[n]('y', () => d);")),
        None
    );
}

/// Soundness (DECISIONS 217): a literal's prototype is `Object.prototype`,
/// where every object's `y` lookup finds a store, also when the prototype
/// comes as a value: under `__proto__` or from `Object.getPrototypeOf`
/// (the literal's shape class prototype is a layout, no object). A
/// computed key is never taken to be `"__proto__"` (owner). More forms in
/// `tests/proto_value.rs`.
#[test]
fn a_store_through_a_literals_prototype_reaches_every_object() {
    let sees_e = |get: &str, key: &str| {
        let pf = facts(&format!(
            "class E {{ z = 3; }}
            const k = String(process.argv[2]);
            const o: any = {{ a: 1 }};
            const p: any = {get};
            try {{ p.{key} = new E(); }} catch (e) {{}}
            const q: any = {{}};
            const r = q.{key};
            if (r) console.log(r.z);"
        ));
        let s: Vec<_> = pf.sites.iter().filter(|s| s.key == "z").collect();
        assert_eq!(s.len(), 1, "{}", pf.dump_text());
        s[0].top || s[0].receivers.iter().any(|r| r.ends_with(":E"))
    };
    // DEC 250 refuses a new y; constructor is exempt and keeps the prototype-value mechanism live.
    assert!(!sees_e("Object.prototype", "y"));
    assert!(sees_e("Object.prototype", "constructor"));
    for get in ["o.__proto__", "o['__proto__']", "Object.getPrototypeOf(o)"] {
        assert!(sees_e(get, "constructor"), "{get}");
    }
}

const OPEN_CTOR_REALM: &str = r#"import "unseen-host";"#;
const CTOR_OR_FINAL: &str = r#"const key = Math.random() < 0.5 ? "constructor" : "toString";"#;

#[test]
fn an_extracted_array_member_observes_its_writable_holder() {
    for name in ["constructor", "extension"] {
        for call in [
            format!("o.{name}(d);"),
            format!("const C = o.{name}; C(d);"),
        ] {
            for (realm, want) in [(OPEN_CTOR_REALM, true), ("", false)] {
                let body = format!("{realm} const o: any = [1]; {call}");
                assert_eq!(d_escape(&body).is_some(), want, "{body}");
            }
        }
    }
}

fn check_computed_array_read(call: &str) {
    for array in ["[1]", "Object.keys({ a: 1 })"] {
        for (name, writable) in [
            ("constructor", true),
            ("extension", true),
            ("values", false),
        ] {
            for (realm, want) in [(OPEN_CTOR_REALM, writable), ("", false)] {
                let body = format!(
                    r#"{realm} const o: any = {array}; const key = Math.random() < 0.5 ? "{name}" : "toString"; {call}"#
                );
                assert_eq!(d_escape(&body).is_some(), want, "{body}");
            }
        }
        let body = format!(
            "{OPEN_CTOR_REALM} declare function supply(): string;
            const key = supply(); const o: any = {array}; {call}"
        );
        assert!(d_escape(&body).is_some(), "{body}");
    }
}

#[test]
fn computed_array_calls_consult_only_possible_member_names() {
    check_computed_array_read("o[key](d);");
}

#[test]
fn extracted_computed_array_members_consult_only_possible_names() {
    check_computed_array_read("const C = o[key]; C(d);");
}

#[test]
fn a_class_constructor_stops_only_its_own_computed_alternative() {
    for call in ["o[key](d);", "const C = o[key]; C(d);"] {
        for key in [
            CTOR_OR_FINAL,
            "declare function sourceKey(): string; const key = sourceKey();",
            "declare function sourceKey(): string; const key = 'con' + sourceKey();",
        ] {
            let body =
                format!("{OPEN_CTOR_REALM} class P {{}} const o: any = new P(); {key} {call}");
            assert_eq!(d_escape(&body), None, "{body}");
        }
        // A known retaining value stored on the parent reaches an ordinary
        // literal through the same key. The class's nearer descriptor stops it.
        for (object, inherited) in [("{}", true), ("new P()", false)] {
            let body = format!(
                "declare function hand(x: any): void; class P {{}}
                Object.prototype.constructor = function(x: any) {{ hand(x); }};
                const o: any = {object}; {CTOR_OR_FINAL} {call}"
            );
            assert_eq!(d_escape(&body).is_some(), inherited, "{body}");
        }
        let other = r#"const key = Math.random() < 0.5 ? "constructor" : "handoff";"#;
        let body = format!(
            "{OPEN_CTOR_REALM} declare function hand(x: any): void;
            class Parent {{ handoff(x: any) {{ hand(x); }} }} class P extends Parent {{}}
            const o: any = new P(); {other} {call}"
        );
        assert!(d_escape(&body).is_some(), "{body}");
    }
}

#[test]
fn removing_the_class_descriptor_reopens_the_constructor_lookup() {
    for change_first in [true, false] {
        let start =
            format!("{OPEN_CTOR_REALM} class P {{}} const o: any = new P(); {CTOR_OR_FINAL}");
        let change = "delete (P.prototype as any).constructor;";
        let read = "const C = o[key]; C(d);";
        let body = if change_first {
            format!("{start}{change}{read}")
        } else {
            format!("{start}{read}{change}")
        };
        assert!(d_escape(&body).is_some(), "{body}");
    }
}

#[test]
fn calling_a_stored_array_constructor_runs_the_known_body() {
    for recv in [
        "o.constructor(d);",
        "const C = o.constructor; C(d);",
        "o[key](d);",
        "const C = o[key]; C(d);",
    ] {
        for (effect, want) in [("x.y = 'x';", false), ("hand(x);", true)] {
            let store = format!(
                "Array.prototype.constructor = function(x: any) {{ x.reached; {effect} }};"
            );
            for after in [true, false] {
                let mut body = format!(
                    "declare function hand(x: any): void; const o: any = [1]; {CTOR_OR_FINAL}"
                );
                for part in if after {
                    [recv, &store]
                } else {
                    [&store, recv]
                } {
                    body.push_str(part);
                }
                let pf = facts(&format!("{PRELUDE}{body} console.log(d.y);"));
                let reached = site(&pf, "reached");
                assert!(
                    reached.receivers.iter().any(|r| r == "t.ts:D"),
                    "{body}: {reached:?}"
                );
                assert_eq!(tmpl(&pf, "D").escape.is_some(), want, "{body}");
            }
        }
    }
}
