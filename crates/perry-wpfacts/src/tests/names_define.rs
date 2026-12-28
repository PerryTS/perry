//! R-NAMES-DEFINE: a definition under a NAMED key creates or changes that
//! one property (ECMA-262 20.1.2.4 -> 7.3.8 -> 10.1.6.3) and removes none,
//! so a class prototype made HARD by such definitions alone keeps its known
//! own names (10.1.11.1): `Object.getOwnPropertyDescriptors(P)` stays a map
//! per key and a for-in over it runs per key. A definition under an unknown
//! key, a delete, any other HARD mark and an escape end that.
//! `PERRY_FACTS_SABOTAGE=namesdefine`: a defined name is not listed (wrong).
use super::*;

/// A String the solver does not know (a number's text would name no member).
const UNKNOWN: &str = "String(process.env.KEY)";

/// `ops` run on `P` (its accessors `a`, `b` and method `m` are members)
/// before its descriptors are read, `mid` after; the loop gives `T` the
/// accessors and `seen[key]` a `Seen` under every key it visits.
fn program(decl: &str, ops: &str, mid: &str, post: &str) -> String {
    format!(
        r#"class AA {{ ax = 1; }}
class BB {{ bx = 2; }}
class CC {{ cx = 3; }}
class Seen {{ sx = 4; }}
class Yes {{ yn = 5; }}
class No {{ yn = 6; }}
{decl}
class T {{ own = 1; }}
const Q: any = P.prototype;
{ops}
const ds: any = Object.getOwnPropertyDescriptors(Q);
{mid}
const seen: any = {{}};
for (const key in ds) {{
  seen[key] = new Seen();
  if (ds[key].get !== undefined) Object.defineProperty(T.prototype, key, ds[key]);
}}
const t: any = new T();
console.log(t.a.ax, t.b.bx, t.own);
{post}
"#
    )
}

const CLASS: &str =
    "class P { get a() { return new AA(); } get b() { return new BB(); } m() { return 1; } }";
const FUNCTION: &str = "function P(this: any) {}
Object.defineProperty(P.prototype, 'a', { get() { return new AA(); }, configurable: true });
Object.defineProperty(P.prototype, 'b', { get() { return new BB(); }, configurable: true });";

fn receivers(pf: &ProgramFacts, key: &str) -> Vec<String> {
    let mut v: Vec<String> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .flat_map(|s| {
            let mut r = objects_of(&s.receivers);
            if s.top {
                r.push("TOP".into());
            }
            r
        })
        .map(|r| r.rsplit(':').next().unwrap_or(&r).to_string())
        .collect();
    v.sort();
    v.dedup();
    v
}

fn keyed(pf: &ProgramFacts) -> bool {
    receivers(pf, "ax") == ["AA"] && receivers(pf, "bx") == ["BB"]
}

fn after(ops: &str) -> ProgramFacts {
    let pf = facts(&program(CLASS, ops, "", ""));
    eprintln!(
        "NAMESDEF keyed={} ax={:?} <- {ops}",
        keyed(&pf),
        receivers(&pf, "ax")
    );
    pf
}

fn holds(pf: &ProgramFacts, key: &str, name: &str) -> bool {
    receivers(pf, key).iter().any(|r| r == name || r == "TOP")
}

#[test]
fn a_named_definition_keeps_the_names() {
    for ops in [
        "",
        "Object.defineProperty(Q, 'm', { value() { return 2; } });",
        "Object.defineProperty(Q, 'm', { value: undefined });",
        "Object.defineProperty(Q, 'm', { enumerable: true });",
        "Object.defineProperty(Q, 'm', { get() { return 7; }, configurable: true });",
        "Object.defineProperty(Q, 'a', { get() { return new AA(); }, configurable: true });",
        "Object.defineProperty(Q, 'constructor', { value: T });",
        "Object.defineProperty(Q, 'm', { value: 1, configurable: true }); Object.defineProperty(Q, Symbol.toStringTag, { value: 'x' });",
    ] {
        assert!(keyed(&after(ops)), "{ops}");
    }
}

#[test]
fn an_old_style_function_keeps_the_names() {
    let pf = facts(&program(
        FUNCTION,
        "Object.defineProperty(Q, 'constructor', { value: T });",
        "",
        "console.log(seen.constructor.sx);",
    ));
    assert!(holds(&pf, "sx", "Seen"), "{}", pf.dump_text());
    assert!(holds(&pf, "ax", "AA") && holds(&pf, "bx", "BB"));
}

/// A name defined with the value `undefined`, with no value or as an
/// accessor is a key of the map like any other.
#[test]
fn every_defined_name_is_listed() {
    for desc in [
        "{ value: undefined }",
        "{ enumerable: true }",
        "{ value: 1 }",
        "{ get() { return 1; } }",
        "{ set(v: any) {} }",
        "{ get: undefined }",
    ] {
        for key in ["fresh", "m"] {
            let pf = facts(&program(
                CLASS,
                &format!(
                    "Object.defineProperty(Q, 'm', {{ value: 1, configurable: true }}); Object.defineProperty(Q, '{key}', {desc});"
                ),
                "",
                &format!("console.log(seen.{key}.sx);"),
            ));
            assert!(keyed(&pf), "{key} {desc}");
            assert!(holds(&pf, "sx", "Seen"), "{key} {desc}\n{}", pf.dump_text());
        }
    }
}

#[test]
fn a_number_key_is_visited() {
    let pf = facts(&program(
        CLASS,
        "Object.defineProperty(Q, 'm', { value: 1 }); for (let i = 0; i < 3; i++) Object.defineProperty(Q, i, { get() { return new CC(); } });",
        "",
        "console.log(t[1].cx, seen[1].sx, seen['1'].sx);",
    ));
    assert!(holds(&pf, "cx", "CC"), "{}", pf.dump_text());
    assert!(holds(&pf, "sx", "Seen"), "{}", pf.dump_text());
}

#[test]
fn an_unknown_key_ends_the_names() {
    let named = "Object.defineProperty(Q, 'm', { value: 1, configurable: true });";
    for desc in ["{ get() { return new CC(); } }", "{ value: new CC() }"] {
        let any = format!("Object.defineProperty(Q, {UNKNOWN}, {desc});");
        for ops in [
            any.clone(),
            format!("{named} {any}"),
            format!("{any} {named}"),
        ] {
            let pf = facts(&program(
                CLASS,
                &ops,
                "",
                "console.log(seen[String(process.env.KEY)].sx, t.late.cx, ds.late.value.cx);",
            ));
            assert!(!keyed(&pf), "{ops}");
            assert!(holds(&pf, "cx", "CC"), "{ops}\n{}", pf.dump_text());
            assert!(holds(&pf, "sx", "Seen"), "{ops}");
        }
    }
}

#[test]
fn a_delete_a_freeze_or_a_new_chain_ends_the_names() {
    let def = "Object.defineProperty(Q, 'm', { value: 1, configurable: true });";
    for op in [
        "delete Q.m;",
        "delete Q[String(process.env.KEY)];",
        "Reflect.deleteProperty(Q, 'm');",
        "Object.setPrototypeOf(Q, T.prototype);",
        "Object.freeze(Q);",
    ] {
        for ops in [format!("{def} {op}"), format!("{op} {def}")] {
            assert!(!keyed(&after(&ops)), "{ops}");
        }
    }
}

#[test]
fn an_escape_ends_the_names() {
    let def = "Object.defineProperty(Q, 'm', { value: 1, configurable: true });";
    let esc = "(globalThis as any)[String(process.env.KEY)](Q);";
    for ops in [format!("{def} {esc}"), format!("{esc} {def}")] {
        assert!(!keyed(&after(&ops)), "{ops}");
    }
}

/// A definition without a value or an accessor still makes a key.
#[test]
fn an_unknown_key_without_a_value_ends_the_names() {
    for desc in ["{ enumerable: true }", "{ set(v: any) {} }", "{}"] {
        let pf = facts(&program(
            CLASS,
            &format!("Object.defineProperty(Q, {UNKNOWN}, {desc});"),
            "",
            "console.log(seen.late.sx);",
        ));
        assert!(!keyed(&pf), "{desc}");
        assert!(holds(&pf, "sx", "Seen"), "{desc}\n{}", pf.dump_text());
    }
}

/// The control's list lacks the defined name, and the loop misses it.
#[test]
fn the_control_misses_a_defined_name() {
    let src = program(
        CLASS,
        "Object.defineProperty(Q, 'm', { value: 1 }); Object.defineProperty(Q, 'fresh', { get() { return 1; } });",
        "",
        "console.log(seen.fresh.sx);",
    );
    assert!(holds(&facts(&src), "sx", "Seen"));
    let wrong = facts_with(
        &src,
        FactsConfig {
            sabotage: Some("namesdefine".into()),
            ..Default::default()
        },
    );
    assert!(!holds(&wrong, "sx", "Seen"), "{}", wrong.dump_text());
}

/// The list is a superset: the map is made before `late` is defined, so
/// `ds.late` may be absent, and both arms of the test stay.
#[test]
fn a_name_defined_after_the_map_is_no_promise() {
    let pf = facts(&program(
        CLASS,
        "Object.defineProperty(Q, 'm', { value: 1, configurable: true });",
        "Object.defineProperty(Q, 'late', { value: 1, configurable: true }); Object.defineProperty(Q, 'm', { value: 2 });",
        "const y: any = ds.late === undefined ? new Yes() : new No(); console.log(y.yn);",
    ));
    assert!(keyed(&pf), "{}", pf.dump_text());
    assert!(holds(&pf, "yn", "Yes"), "{}", pf.dump_text());
}
