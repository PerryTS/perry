//! R-NUM-KEY: a Number used as a property key is the name it converts to
//! (ECMA-262 7.1.19 ToPropertyKey, 6.1.6.1.20 Number::toString: 3 -> "3",
//! -0 -> "0", 1.5 -> "1.5", NaN -> "NaN", 1e21 -> "1e+21") on every key path
//! (store, read, `defineProperty`, `in`, `Object.hasOwn`, `delete`), the
//! receiver deciding as it does for that name written as a String: an
//! Array, a typed array, a String wrapper and an arguments object keep their
//! element handling. `PERRY_FACTS_SABOTAGE=numkey`: off.
use super::*;

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("numkey".into()),
        ..Default::default()
    }
}

/// What the facts say, by template and by site: the same for two programs
/// that differ only in how a key is written.
fn shape(pf: &ProgramFacts) -> Vec<String> {
    let mut out: Vec<String> = pf
        .templates
        .iter()
        .map(|t| {
            let fields: Vec<String> = t
                .fields
                .iter()
                .map(|f| {
                    format!(
                        "{}:{}{}:{}",
                        f.key,
                        f.readonly as u8,
                        f.definite as u8,
                        f.kind.desc()
                    )
                })
                .collect();
            format!(
                "T {} hard={:?} escape={:?} chain={:?} stable={} fixed={} [{}]",
                t.display,
                t.hard,
                t.escape,
                t.chain,
                t.prefix_stable,
                t.fixed_layout,
                fields.join(" ")
            )
        })
        .collect();
    out.extend(pf.sites.iter().map(|s| {
        format!(
            "S {} {} {:?} {:?}",
            s.byte_offset, s.key, s.verdict, s.receivers
        )
    }));
    out.sort();
    out
}

/// The key written as Number `num` or as String `str`, padded to one width
/// so that the two programs keep every other offset.
const KEYS: &[(&str, &str)] = &[
    ("3", "\"3\""),
    ("-0", "\"0\""),
    ("1.5", "\"1.5\""),
    ("NaN", "\"NaN\""),
    ("1e21", "\"1e+21\""),
    ("-1", "\"-1\""),
    ("4294967295", "\"4294967295\""),
];

/// The receivers: an ordinary object (class instance, literal) and the
/// exotic ones whose element handling stays.
const RECEIVERS: &[(&str, &str)] = &[
    ("instance", "new P()"),
    ("literal", "{ x: 1, y: \"s\" }"),
    ("array", "[1, 2, 3]"),
    ("typed array", "new Uint8Array(4)"),
    ("string wrapper", "new String(\"ab\")"),
    (
        "arguments",
        "(function (a: any, b: any) { return arguments; } as any)(1, 2)",
    ),
];

fn program(key: &str, recv: &str) -> String {
    format!(
        r#"const K: any = {key:>14};
class P {{ x = 1; y = "s"; }}
function mk(): any {{ return {recv}; }}
const o: any = mk();
o[K] = 7;
const r1 = o[K];
Object.defineProperty(o, K, {{ value: 8, writable: true, enumerable: true, configurable: true }});
const r2 = K in o;
const r3 = Object.hasOwn(o, K);
const r4 = o.x;
delete o[K];
console.log(r1, r2, r3, r4, o.y, o.length);
"#
    )
}

#[test]
fn a_number_key_is_the_name_it_converts_to_on_every_path() {
    let mut bad = Vec::new();
    for (what, recv) in RECEIVERS {
        for (num, s) in KEYS {
            let a = shape(&facts(&program(num, recv)));
            let b = shape(&facts(&program(s, recv)));
            if a != b {
                let diff: Vec<String> = a
                    .iter()
                    .filter(|l| !b.contains(l))
                    .map(|l| format!("num: {l}"))
                    .chain(
                        b.iter()
                            .filter(|l| !a.contains(l))
                            .map(|l| format!("str: {l}")),
                    )
                    .collect();
                bad.push(format!("{what} {num} vs {s}:\n  {}", diff.join("\n  ")));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `Object.defineProperty(p, 3, d)` defines the one key "3" (D2, no E5
/// HARD), as `defineProperty(p, "3", d)` does.
fn define_src(key: &str) -> String {
    format!(
        r#"class P {{ x = 1; }}
const p: any = new P();
Object.defineProperty(p, {key}, {{ value: 5, writable: true, enumerable: true, configurable: true }});
console.log(p.x, p[3], p["3"], 3 in p);
"#
    )
}

#[test]
fn a_number_define_is_a_named_define() {
    let pf = facts(&define_src("3"));
    let p = tmpl(&pf, "P");
    assert!(p.hard.is_none(), "{}", pf.dump_text());
    assert_eq!(
        site(&pf, "x").verdict,
        Verdict::T0Mono,
        "{}",
        pf.dump_text()
    );
    // The sabotage control: a Number key is any key (E5 HARD).
    let pf = facts_with(&define_src("3"), sabotage());
    assert!(tmpl(&pf, "P").hard.is_some(), "{}", pf.dump_text());
}

/// `o["3"] = v` is the store `o[3] = v` is: on an ordinary object the own
/// property "3" (no unknown-key writer), on an Array its elements.
#[test]
fn a_digit_string_store_names_its_index() {
    let src = r#"class P { x = 1; }
function put(o: any, k: string) { o[k] = 7; }
const p: any = new P();
put(p, "3");
const a: any = [1, 2];
put(a, "3");
console.log(p.x, p[3], a[3], a.length);
"#;
    let named = |pf: &ProgramFacts| {
        tmpl(pf, "P")
            .fields
            .iter()
            .any(|f| f.key == "3" && f.writers_post > 0)
    };
    let pf = facts(src);
    assert!(named(&pf), "{}", pf.dump_text());
    let pf = facts_with(src, sabotage());
    assert!(!named(&pf), "{}", pf.dump_text());
}

/// A Number of more than one value is a numeric name: a store under a loop
/// counter writes no non-numeric key of an ordinary object.
#[test]
fn a_ranged_number_key_writes_no_named_key() {
    let src = r#"class P { x = 1; }
const p: any = new P();
for (let i = 0; i < 4; i++) p[i] = "s";
console.log(p.x * 2);
"#;
    let pf = facts(src);
    let p = tmpl(&pf, "P");
    assert!(field(p, "x").readonly, "{}", pf.dump_text());
    assert_eq!(field(p, "x").kind.desc(), "num", "{}", pf.dump_text());
}

/// A Proxy's traps get the key as a String (10.5.x: the property key), for
/// a Number written by the program too: `typeof k` is "string".
#[test]
fn a_proxy_trap_gets_a_string_key() {
    let src = r#"const seen: any[] = [];
const p: any = new Proxy({} as any, {
  deleteProperty(t: any, k: any) { seen.push(k.length); return true; },
  has(t: any, k: any) { seen.push(k.length); return true; },
  defineProperty(t: any, k: any, d: any) { seen.push(k.length); return true; },
});
delete p[3];
const i: any = Math.random() > 2 ? 1 : 2;
delete p[i];
console.log(3 in p, i in p, seen);
Object.defineProperty(p, 3, { value: 1 });
"#;
    let pf = facts(src);
    for s in pf.sites.iter().filter(|s| s.key == "length") {
        assert!(
            s.receiver_prims & !(crate::model::prim::STR | crate::model::prim::SYMBOL) == 0,
            "a trap key that may be no String: {:?}\n{}",
            s.receiver_prims,
            pf.dump_text()
        );
    }
}
