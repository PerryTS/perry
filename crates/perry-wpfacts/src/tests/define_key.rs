//! Rule R-DEFKEY-CONV (ECMA-262 20.1.2.4 Object.defineProperty step 2,
//! B.2.2.2 `__defineGetter__` / B.2.2.3 `__defineSetter__` step 3 ->
//! 7.1.19 ToPropertyKey): a define under a computed key defines under the
//! names the converted key has. Rule R-ANNEXB-CALLABLE (step 2 of the
//! latter two): without a callable it defines nothing. Each `never` has a
//! twin that runs; each clause has a sabotage that breaks a `runs`.
use super::prim_eq::{hit_of, never, runs, src};
use super::*;

/// Does the arm that stores into `holder.hit` run under sabotage `s`?
fn hit_under(head: &str, s: &str) -> bool {
    let cfg = FactsConfig {
        sabotage: Some(s.into()),
        ..FactsConfig::default()
    };
    let (top, n) = hit_of(&facts_with(&src(head), cfg));
    top || n > 0
}

const HEAD: &str = r#"
class Key { z = 1; }
class N { a: any = 1; }
const n: any = new N();
const b: any = new Key();
let rj: any;
new Promise((_res: any, rej: any) => { rj = rej; });
"#;

/// `body`, then: may `n[name]` be a String?
fn string_at(body: &str, name: &str) -> String {
    format!("{HEAD}{body}\nif (typeof n[{name:?}] === \"string\") {{ holder.hit = {{ h: 1 }}; }}")
}

/// The define takes effect at every name of `at` and at none of `not`.
fn defines(body: &str, at: &[&str], not: &[&str]) {
    for name in at {
        runs(&string_at(body, name));
    }
    for name in not {
        never(&string_at(body, name));
    }
}

const TAG: &str = "[object Object]";
const NATIVE: &str = "function () { [native code] }";

#[test]
fn an_object_key_defines_its_one_name() {
    for body in [
        r#"Object.defineProperty(n, b, { value: "s" });"#,
        r#"Object.defineProperty(n, b, { get: () => "s" });"#,
        r#"n.__defineGetter__(b, () => "s");"#,
    ] {
        defines(body, &[TAG], &["a", "other", NATIVE]);
    }
}

/// A String beside the object: both names are defined.
#[test]
fn a_string_or_object_key_defines_both_names() {
    for body in [
        r#"Object.defineProperty(n, process.argv.length > 3 ? "x" : b, { value: "s" });"#,
        r#"Object.defineProperty(n, process.argv.length > 3 ? b : "x", { get: () => "s" });"#,
        r#"n.__defineGetter__(process.argv.length > 3 ? "x" : b, () => "s");"#,
        r#"const d: any = [Object.defineProperty][process.argv.length - 2]; d(n, process.argv.length > 3 ? "x" : b, { value: "s" });"#,
    ] {
        runs(&string_at(body, TAG));
        runs(&string_at(body, "x"));
    }
    defines(
        r#"Object.defineProperty(n, process.argv.length > 3 ? "x" : b, { value: "s" });"#,
        &[TAG, "x"],
        &["a", "other"],
    );
    // The converted name left out: the value under it is not seen.
    let head = string_at(
        r#"Object.defineProperty(n, process.argv.length > 3 ? "x" : b, { value: "s" });"#,
        TAG,
    );
    assert!(!hit_under(&head, "defkey-noname"));
    // With the original key the result depends on which part of the key
    // arrives first: the default order shows the missing name.
    if crate::model::WlOrder::test_override().is_none() {
        assert!(!hit_under(&head, "defkey-original"));
    }
}

#[test]
fn null_and_symbols_beside_an_object_keep_their_names() {
    defines(
        r#"Object.defineProperty(n, process.argv.length > 3 ? null : b, { value: "s" });"#,
        &[TAG, "null"],
        &["a", "undefined"],
    );
    defines(
        r#"Object.defineProperty(n, process.argv.length > 3 ? Symbol.iterator : b, { value: "s" });"#,
        &[TAG],
        &["a"],
    );
}

#[test]
fn an_object_with_its_own_conversion_defines_any_name() {
    for body in [
        r#"const o: any = { toString() { return "a"; } }; n.__defineGetter__(o, () => "s");"#,
        r#"const o: any = { [Symbol.toPrimitive]: () => "a" }; n.__defineGetter__(o, () => "s");"#,
        r#"n.__defineGetter__(["a"], () => "s");"#,
        r#"Object.defineProperty(n, ["a"] as any, { value: "s" });"#,
        r#"Object.defineProperty(n, new Proxy(b, {}), { value: "s" });"#,
    ] {
        runs(&string_at(body, "a"));
    }
}

/// The conversion changes after the define ran, and the define runs again.
#[test]
fn a_later_conversion_of_an_object_key_defines_any_name() {
    for later in [
        r#"b.toString = () => "a";"#,
        r#"(Key.prototype as any).toString = () => "a";"#,
        r#"(Key.prototype as any)[Symbol.toPrimitive] = () => "a";"#,
    ] {
        for define in [
            r#"n.__defineGetter__(k, () => "s")"#,
            r#"Object.defineProperty(n, k, { value: "s", configurable: true })"#,
        ] {
            let head = string_at(
                &format!("const def = (k: any) => {{ {define}; }}; def(b); {later} def(b);"),
                "a",
            );
            runs(&head);
            assert!(!hit_under(&head, "defkey-nowiden"), "{later} {define}");
        }
    }
}

/// 20.2.3.5: a resolve or reject function is its NativeFunction text.
#[test]
fn a_reject_function_key_defines_its_text() {
    for body in [
        r#"n.__defineGetter__(rj, () => "s");"#,
        r#"Object.defineProperty(n, rj, { value: "s" });"#,
    ] {
        runs(&string_at(body, NATIVE));
    }
    let inside = |f: &str| format!(r#"new Promise((_r: any, rej: any) => {{ {f} }});"#);
    defines(
        &inside(r#"n.__defineGetter__(rej, () => "s");"#),
        &[NATIVE],
        &["a", TAG],
    );
    defines(
        &inside(r#"Object.defineProperty(n, process.argv.length > 3 ? b : rej, { value: "s" });"#),
        &[NATIVE, TAG],
        &["a"],
    );
}

#[test]
fn a_reject_function_with_another_conversion_defines_any_name() {
    for change in [
        r#"rej.toString = () => "a";"#,
        r#"rej[Symbol.toPrimitive] = () => "a";"#,
        r#"Object.setPrototypeOf(rej, { toString() { return "a"; } });"#,
        r#"Function.prototype.toString = () => "a";"#,
    ] {
        let head = string_at(
            &format!(
                r#"const def = (k: any) => {{ n.__defineGetter__(k, () => "s"); }};
new Promise((_r: any, rej: any) => {{ def(rej); {change} def(rej); }});"#
            ),
            "a",
        );
        runs(&head);
    }
}

/// 20.1.3.6: %Object.prototype.toString% stored on the function itself gives
/// "[object Function]", whichever way it gets there and also after a define.
#[test]
fn a_reject_function_that_owns_the_object_to_string_defines_any_name() {
    for change in [
        "rej.toString = Object.prototype.toString;",
        r#"rej[["to", "String"].join("")] = Object.prototype.toString;"#,
        "Object.assign(rej, { toString: Object.prototype.toString });",
        r#"Object.defineProperty(rej, "toString", { value: Object.prototype.toString });"#,
        r#"Object.defineProperty(rej, "toString", { get: () => Object.prototype.toString });"#,
        "rej.__defineGetter__(\"toString\", () => Object.prototype.toString);",
    ] {
        for define in [
            r#"n.__defineGetter__(k, () => "s")"#,
            r#"Object.defineProperty(n, k, { value: "s", configurable: true })"#,
        ] {
            for first in ["", "def(rej);"] {
                runs(&string_at(
                    &format!(
                        "const def = (k: any) => {{ {define}; }};
new Promise((_r: any, rej: any) => {{ {first} {change} def(rej); }});"
                    ),
                    "[object Function]",
                ));
            }
        }
    }
}

/// Another built-in function has its name in its text: any name.
#[test]
fn another_builtin_function_key_defines_any_name() {
    runs(&string_at(r#"n.__defineGetter__(Object, () => "s");"#, "a"));
    runs(&string_at(
        r#"n.__defineGetter__(Math.max, () => "s");"#,
        "function max() { [native code] }",
    ));
}

/// A name spelled at run time reads what the object key defined.
#[test]
fn a_run_time_name_reads_the_converted_name() {
    runs(&format!(
        r#"{HEAD}
n.__defineGetter__(b, () => "s");
const k = ["[object", "Object]"].join(" ");
if (typeof n[k] === "string") {{ holder.hit = {{ h: 1 }}; }}"#
    ));
}

/// B.2.2.2 step 2: no callable, no define; one that arrives later defines.
#[test]
fn an_annexb_define_needs_a_callable() {
    let with = |f: &str| {
        string_at(
            &format!(
                r#"const k = JSON.parse('"a"');
const def = (f: any) => {{ try {{ n.__defineGetter__(k, f); }} catch (e) {{}} }};
def(1); def({{}}); {f}"#
            ),
            "other",
        )
    };
    never(&with(""));
    let head = with(r#"def(() => "s");"#);
    runs(&head);
    assert!(!hit_under(&head, "defkey-never"));
}

/// The define that throws marks nothing: the other sites stay proven.
#[test]
fn an_annexb_define_without_a_callable_costs_no_site() {
    let proven = |sabotage: Option<&str>| {
        let cfg = FactsConfig {
            sabotage: sabotage.map(Into::into),
            ..FactsConfig::default()
        };
        let program = r#"
class N { a: any = 1; }
const n: any = new N();
const k = String(process.argv[2]);
try { n.__defineGetter__(k, "s"); } catch (e) {}
console.log(n.a);
"#;
        let pf = facts_with(program, cfg);
        let sites = pf.sites.iter().filter(|s| s.key == "a");
        sites
            .map(|s| !matches!(s.verdict, Verdict::No(_)))
            .collect::<Vec<_>>()
    };
    assert_eq!(proven(None), [true]);
    assert_eq!(proven(Some("defkey-throws")), [false]);
}

/// A method of `Object.prototype` read under an unknown key may be the
/// setter form (a store to the converted name runs the function) or the
/// setter lookup.
#[test]
fn an_unknown_method_defines_and_finds_setters() {
    let head = format!(
        r#"{HEAD}
const m = JSON.parse('"__defineSetter__"');
n[m](b, (v: any) => {{ if (v === "stored") holder.hit = {{ h: 1 }}; }});
n["[object Object]"] = "stored";"#
    );
    runs(&head);
    assert!(!hit_under(&head, "defkey-nosetter"));
    let head = format!(
        r#"{HEAD}
const m = JSON.parse('"__lookupSetter__"');
n.__defineSetter__("x", (v: any) => {{ if (v === "stored") holder.hit = {{ h: 1 }}; }});
const s = n[m]("x");
if (typeof s === "function") s.call(n, "stored");"#
    );
    runs(&head);
    assert!(!hit_under(&head, "defkey-nosetter"));
}

/// The define's receiver, key and function arrive in any order.
#[test]
fn the_nodes_of_a_define_arrive_in_any_order() {
    for calls in [
        r#"def(n, b, 1); def(n, b, () => "s"); def({}, "x", () => 1);"#,
        r#"def(n, "x", 1); def({}, "x", () => 1); def(n, b, () => "s");"#,
    ] {
        let body = format!(
            r#"function def(o: any, k: any, f: any) {{ try {{ o.__defineGetter__(k, f); }} catch (e) {{}} }}
{calls}"#
        );
        runs(&string_at(&body, TAG));
        never(&string_at(&body, "other"));
    }
}

/// Two defines under one key node (a parameter), whose key converts to
/// another name later: `(defines, later change)`.
fn shared_key_programs() -> Vec<String> {
    let forms = [
        r#"o.__defineGetter__(k, () => "s");"#,
        r#"o.__defineSetter__(k, (v: any) => {}); Object.defineProperty(o, k, { value: "s" });"#,
        r#"Object.defineProperty(o, k, { value: "s" });"#,
        r#"Object.defineProperty(o, k, { get: () => "s" });"#,
    ];
    let later = [
        r#"rj.toString = () => "other";"#,
        r#"Object.setPrototypeOf(rj, { toString() { return "other"; } });"#,
        // Reaches the solve after both defines have read the first name.
        r#"const h = [(v: any) => v]; const g = (v: any) => h[0]([h[0](v)][0]); const f = (v: any) => g({ v: g(v) }.v); f(rj).toString = f(() => "other");"#,
    ];
    let mut out = Vec::new();
    for (i, a) in forms.iter().enumerate() {
        for b in [a, &forms[(i + 1) % forms.len()]] {
            for l in later {
                out.push(format!(
                    "const m: any = new N();\nfunction def(k: any) {{ {} {} }}\n\
                     def(process.argv.length > 5 ? \"x\" : rj);\n\
                     function change() {{ {l} }}\nchange();\n\
                     def(process.argv.length > 6 ? \"x\" : rj);",
                    a.replace("o.", "n.").replace("(o,", "(n,"),
                    b.replace("o.", "m.").replace("(o,", "(m,"),
                ));
            }
        }
    }
    out
}

/// `string_at` for the second object.
fn string_at_m(body: &str, name: &str) -> String {
    string_at(body, name).replace("typeof n[", "typeof m[")
}

#[test]
fn a_shared_key_that_converts_anew_reaches_every_define() {
    for body in shared_key_programs() {
        for name in ["other", "x", NATIVE] {
            runs(&string_at(&body, name));
            runs(&string_at_m(&body, name));
        }
        // Without the change neither object has the other name.
        let body: Vec<&str> = body.lines().filter(|l| !l.contains("change()")).collect();
        let body = body.join("\n");
        // An accessor installed under a function as key may still be any name.
        if !body.contains("__define") && !body.contains("get:") {
            never(&string_at(&body, "other"));
            never(&string_at_m(&body, "other"));
        }
    }
}

#[test]
fn a_shared_key_with_one_rule_misses_a_define() {
    if super::key_replay::one_at_a_time() {
        return;
    }
    let missed = shared_key_programs()
        .iter()
        .filter(|b| {
            !hit_under(&string_at(b, "other"), "defkey-onerule")
                || !hit_under(&string_at_m(b, "other"), "defkey-onerule")
        })
        .count();
    assert!(missed > 0, "the control misses nothing");
}

/// Rule R-DEFKEY-REALM: `body`, then: may `Object[name]` be a String?
fn realm_string_at(body: &str, name: &str) -> String {
    format!(
        "{HEAD}{body}\nconst R: any = Object, S: any = Math;\n\
         if (typeof R[{name:?}] === \"string\") {{ holder.hit = {{ h: 1 }}; }}"
    )
}

#[test]
fn a_built_in_receiver_defines_under_the_converted_key() {
    let at = |k: &str| format!(r#"(Object as any).__defineGetter__({k}, () => "s");"#);
    runs(&realm_string_at(&at("b"), TAG));
    never(&realm_string_at(&at("b"), "other"));
    assert!(hit_under(
        &realm_string_at(&at("b"), "other"),
        "defkey-realm"
    ));
    // A String beside the object, `null`, a resolve function.
    let two = at(r#"process.argv.length > 5 ? b : "x""#);
    for name in [TAG, "x"] {
        runs(&realm_string_at(&two, name));
    }
    never(&realm_string_at(&two, "other"));
    runs(&realm_string_at(&at("null"), "null"));
    runs(&realm_string_at(&at("rj"), NATIVE));
    // A name that is not known, and a conversion of the object's own.
    runs(&realm_string_at(&at("process.argv[0]"), "other"));
    for class in [
        r#"class T { toString() { return "other"; } }"#,
        r#"class T { valueOf() { return "x"; } } (T.prototype as any).toString = () => "other";"#,
        r#"class T { [Symbol.toPrimitive]() { return "other"; } }"#,
    ] {
        runs(&realm_string_at(
            &format!("{class}\n{}", at("new T()")),
            "other",
        ));
    }
}

/// One key and one function in two defines: each receiver has the name,
/// whichever define converted the key first.
#[test]
fn a_shared_key_defines_on_every_receiver() {
    let defs = [
        "(Object as any).__defineGetter__(k, f);",
        "(Math as any).__defineGetter__(k, f);",
        "n.__defineGetter__(k, f);",
    ];
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let lines: Vec<&str> = order.iter().map(|&i| defs[i]).collect();
        let body = format!(
            "function def(k: any, f: any) {{ {} }}\ndef(b, () => \"s\"); def(\"late\", () => \"s\");",
            lines.join(" ")
        );
        for name in [TAG, "late"] {
            for o in ["R", "S", "n"] {
                let read = realm_string_at(&body, name).replace("typeof R", &format!("typeof {o}"));
                runs(&read);
            }
        }
        never(&realm_string_at(&body, "other"));
    }
}

/// The object's conversion changes after the define: any name from then on.
#[test]
fn a_built_in_receiver_sees_a_later_conversion() {
    let body = r#"
(Object as any).__defineGetter__(b, () => "s");
function late(o: any, f: any) { o.toString = f; }
late(Key.prototype, () => "other");
(Object as any).__defineGetter__(b, () => "s");"#;
    runs(&realm_string_at(body, "other"));
    if !super::key_replay::one_at_a_time() {
        assert!(!hit_under(
            &realm_string_at(body, "other"),
            "defkey-nowiden"
        ));
    }
}
