//! R-MAP-KEYS: `Object.defineProperties(o, map)` and `Object.create(p,
//! map)` (ECMA-262 20.1.2.3.1, 20.1.2.2) define the keys the map can hold:
//! its literal keys, the keys stored into it by name and, for stores under
//! a Number key, the numeric class (`NUM_KEY`: accessors met by numeric-name
//! lookups only). A key stored after the call is defined too, as one that
//! may be absent (a definition never ends a lookup). Any other map (a
//! String key of unknown value, an escape) defines under a computed key.
//! `PERRY_FACTS_SABOTAGE=mapkeys`: off.
use super::*;

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("mapkeys".into()),
        ..Default::default()
    }
}

/// three.js's Node prototype setup, small: swizzle getters stored by name
/// (`setSwz`), index getters stored under a loop counter, then one
/// `defineProperties` of the map onto `Node.prototype`. `before`: code
/// before the map is built; `after`: code after the call.
fn three(before: &str, extra: &str, after: &str) -> String {
    format!(
        r#"{before}
class Node {{ nodeType: string; constructor(t: string) {{ this.nodeType = t; }} }}
class SwzV {{ sw = 1; }}
class IdxV {{ ix = 2; }}
const proto: any = {{}};
function setSwz(property: string) {{
  proto[property] = {{ get(this: any) {{ return new SwzV(); }}, set(v: any) {{}} }};
}}
setSwz("x"); setSwz("y"); setSwz("xy");
for (let i = 0; i < 4; i++) {{ proto[i] = {{ get(this: any) {{ return new IdxV(); }}, set(v: any) {{}} }}; }}
{extra}
Object.defineProperties(Node.prototype, proto);
class C extends Node {{ constructor() {{ super("c"); }} }}
const c: any = new C();
const a = c.x;
const b = c[2];
console.log(a.sw, b.ix, c.nodeType);
{after}
"#
    )
}

fn clean(t: &crate::TemplateFacts) -> bool {
    t.escape.is_none() && t.chain.is_none()
}

fn receivers(pf: &ProgramFacts, key: &str) -> Vec<String> {
    site(pf, key).receivers.clone()
}

#[test]
fn a_map_of_named_and_number_keyed_stores_defines_its_keys() {
    let pf = facts(&three("", "", ""));
    assert!(clean(tmpl(&pf, "C")), "{}", pf.dump_text());
    for k in ["sw", "ix", "nodeType"] {
        let v = &site(&pf, k).verdict;
        assert!(
            !matches!(v, Verdict::No(_) | Verdict::Throws | Verdict::Dead),
            ".{k}: {v:?}\n{}",
            pf.dump_text()
        );
    }
    // A non-numeric name never runs the numeric class's getter, a numeric
    // name never a named one.
    // (`undefined` beside: a defined key may be absent.)
    let sw = receivers(&pf, "sw");
    assert!(
        sw.iter()
            .all(|r| r.contains("SwzV") || r.starts_with("primitive:")),
        "{sw:?}"
    );
    let ix = receivers(&pf, "ix");
    assert!(
        ix.iter()
            .all(|r| r.contains("IdxV") || r.starts_with("primitive:")),
        "{ix:?}"
    );
    // The sabotage control: the map defines under a computed key.
    let pf = facts_with(&three("", "", ""), sabotage());
    assert!(!clean(tmpl(&pf, "C")), "{}", pf.dump_text());
}

/// A numeric read registered before any accessor of the numeric class is
/// installed walks it once it is (`deferred_walks`).
#[test]
fn a_numeric_read_before_the_define_runs_the_class_getter() {
    let pf = facts(&three(
        "function early(n: any) { return n[1]; }",
        "",
        "console.log(early(c).ix, early(c)[\"x\"]);",
    ));
    let ix: Vec<_> = pf.sites.iter().filter(|s| s.key == "ix").collect();
    assert!(ix.len() >= 2, "{}", pf.dump_text());
    for s in ix {
        assert!(
            s.receivers.iter().any(|r| r.contains("IdxV")),
            "{:?}\n{}",
            s.receivers,
            pf.dump_text()
        );
    }
}

/// A key stored into the map after the call is defined as one that may be
/// absent: its read may give `undefined` (Node: the key was not own at the
/// call, so no accessor).
#[test]
fn a_late_key_may_be_absent() {
    let pf = facts(&three(
        "",
        "",
        "proto.late = { get(this: any) { return new SwzV(); } };\nconst l = c.late;\nconsole.log(l === undefined ? 0 : l.sw);",
    ));
    assert!(clean(tmpl(&pf, "C")), "{}", pf.dump_text());
    let s = site(&pf, "sw");
    assert!(!matches!(s.verdict, Verdict::No(_)), "{}", pf.dump_text());
}

/// A String key of unknown value stored into the map: any key may be
/// defined (the computed-key define, as before the rule).
#[test]
fn an_unknown_string_key_defines_any_key() {
    let pf = facts(&three(
        "",
        "proto[String(Math.random())] = { get() { return 0; } };",
        "",
    ));
    assert!(!clean(tmpl(&pf, "C")), "{}", pf.dump_text());
}

/// `Object.create(p, map)` defines the map's keys on the new object, by the
/// same rule.
#[test]
fn object_create_defines_the_map_keys() {
    let src = three(
        "",
        "",
        "const o2: any = Object.create(Node.prototype, proto);\nconsole.log(o2.x.sw, o2[3].ix);",
    );
    let pf = facts(&src);
    assert!(clean(tmpl(&pf, "C")), "{}", pf.dump_text());
    let sws: Vec<_> = pf.sites.iter().filter(|s| s.key == "sw").collect();
    for s in sws {
        assert!(
            s.receivers
                .iter()
                .all(|r| r.contains("SwzV") || r.starts_with("primitive:")),
            "{:?}",
            s.receivers
        );
    }
}

/// A map copied from one with unnamed keys (`Object.getOwnPropertyDescriptors`
/// of a literal, a getter's result) or numeric ones holds them: the copy
/// writes the any-key field, no store names them. Each defines on `a`.
#[test]
fn a_copied_map_defines_the_keys_it_copied() {
    for map in [
        "{ ...Object.getOwnPropertyDescriptors(lit) }",
        "Object.assign({}, Object.getOwnPropertyDescriptors(lit))",
        "(({ length, ...r }: any) => r)(Object.getOwnPropertyDescriptors(lit))",
        "{ ...{ get slice() { return { get() { return () => 0; } }; } } }",
    ] {
        let src = format!(
            r#"const lit = {{ get slice() {{ return () => 0; }} }};
const a: any = [1, 2];
const map: any = {map};
Object.defineProperties(a, map);
console.log(a.slice(1));
"#
        );
        let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
        let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
        let pf = compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
        let member = pf.bindings[0]
            .method_sites
            .iter()
            .any(|(_, k, f)| k == "slice" && f & perry_hir::folded_call::SITE_ARRAY_MEMBER != 0);
        assert!(!member, "{map}: `a.slice` is the map's");
    }
}
