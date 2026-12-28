//! R-FORIN-INST: a for-in over a class instance runs once per key: the
//! instance's own keys and what the program added to its class chain
//! (ECMA-262 14.7.5.9 EnumerateObjectProperties). The members a class
//! definition makes are not enumerable (15.7.14), so `constructor` and the
//! methods are no keys, until a definition or a delete changes that.
//! `PERRY_FACTS_SABOTAGE=forininst`: such a member stays no key whatever
//! was done to its prototype.
use super::*;

const CLASS: &str = "class Base { bf = 1; bm() { return 1; } }
class P extends Base { f1 = 1; f2: any; #priv = 1; constructor() { super(); this.f2 = 2; }
  m() { return this.#priv; } get g() { return 1; } }";

/// The keys asked after; `zzz` is no name of the program, so it is visited
/// only by a loop over every key.
const KEYS: [&str; 10] = [
    "bf",
    "f1",
    "f2",
    "g",
    "m",
    "bm",
    "constructor",
    "late",
    "#priv",
    "zzz",
];

/// `body` runs in the loop, `before` and `after` around it.
fn program(decl: &str, before: &str, body: &str, after: &str) -> String {
    let probes: String = KEYS
        .iter()
        .map(|k| {
            format!(
                "{{ const v: any = seen['{k}']; if (v) console.log(v.sx_{}); }}\n",
                k.replace('#', "")
            )
        })
        .collect();
    format!(
        r#"class Seen {{ sx = 4; }}
class D {{ static cs = 1; dm() {{ return 1; }} }}
{decl}
const i: any = new P();
const seen: any = {{}};
const dst: any = new D();
function walk(o: any) {{
  for (const k in o) {{
    seen[`${{k}}`] = new Seen();
    dst[k] = o[k];
    {body}
  }}
}}
{before}
walk(i);
{after}
walk(i);
{probes}
console.log(dst.constructor.cs);
"#
    )
}

fn read_of(pf: &ProgramFacts, key: &str) -> Vec<String> {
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
        .collect();
    v.sort();
    v.dedup();
    v
}

fn visited(pf: &ProgramFacts) -> Vec<&'static str> {
    KEYS.into_iter()
        .filter(|k| {
            let r = read_of(pf, &format!("sx_{}", k.replace('#', "")));
            r.iter().any(|x| x.contains("Seen") || x == "TOP")
        })
        .collect()
}

fn run(src: &str, sabotage: Option<&str>) -> (Vec<&'static str>, Vec<String>) {
    let pf = match sabotage {
        None => facts(src),
        Some(s) => facts_with(
            src,
            FactsConfig {
                sabotage: Some(s.into()),
                ..Default::default()
            },
        ),
    };
    (visited(&pf), read_of(&pf, "cs"))
}

/// `event`, before the loop and after it, adds exactly `added` to the
/// instance's own keys (`None`: the loop runs with every key).
fn check(decl: &str, event: &str, added: Option<&[&str]>) {
    for (before, after) in [(event, ""), ("", event)] {
        let (keys, ctor) = run(&program(decl, before, "", after), None);
        eprintln!("FORININST {keys:?} ctor={ctor:?} <- {event}");
        match added {
            None => assert!(keys.contains(&"zzz"), "{event}: {keys:?}"),
            Some(a) => {
                let want: Vec<&str> = KEYS
                    .into_iter()
                    .filter(|k| ["bf", "f1", "f2"].contains(k) || a.contains(k))
                    .collect();
                assert_eq!(keys, want, "{event}");
                if !a.contains(&"constructor") {
                    assert!(
                        ctor.len() == 1 && ctor[0].contains('D'),
                        "{event}: {ctor:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn own_fields_are_the_keys() {
    check(CLASS, "", Some(&[]));
}

/// An own property under a member's name is a key like any other.
#[test]
fn an_own_property_named_as_a_member_is_a_key() {
    check(
        CLASS,
        "i.m = 5; i.constructor = 5;",
        Some(&["m", "constructor"]),
    );
}

#[test]
fn a_property_defined_on_the_instance_is_a_key() {
    for d in [
        "{ enumerable: true, value: 1 }",
        "{ enumerable: true, get() { return 1; } }",
    ] {
        for op in [
            format!("Object.defineProperty(i, 'late', {d});"),
            format!("Object.defineProperties(i, {{ late: {d} }});"),
        ] {
            let (keys, _) = run(&program(CLASS, &op, "", ""), None);
            assert!(keys.contains(&"late"), "{op}: {keys:?}");
        }
    }
}

#[test]
fn a_member_deleted_and_stored_again_ends_the_rule() {
    for op in [
        "delete (P.prototype as any).m; (P.prototype as any).m = () => 2;",
        "Reflect.deleteProperty(Base.prototype, 'bm'); (Base.prototype as any).bm = () => 2;",
        "delete (P.prototype as any)[String(process.env.KEY)];",
    ] {
        check(CLASS, op, None);
    }
}

/// 10.1.2.1 OrdinarySetPrototypeOf: the new chain's keys are visited.
#[test]
fn a_literal_as_the_instances_prototype_gives_its_keys() {
    for op in [
        "Object.setPrototypeOf(i, { late: 1 });",
        "Object.setPrototypeOf(i, { __proto__: { late: 1 } });",
    ] {
        for (before, after) in [(op, ""), ("", op)] {
            let (keys, _) = run(&program(CLASS, before, "", after), None);
            assert!(keys.contains(&"late"), "{op}: {keys:?}");
        }
    }
}

#[test]
fn another_prototype_ends_the_rule() {
    for op in [
        "Object.setPrototypeOf(P.prototype, { late: 1 });",
        "Object.setPrototypeOf(Base.prototype, { late: 1 });",
        "i.__proto__ = { late: 1 };",
    ] {
        check(CLASS, op, None);
    }
}

#[test]
fn a_computed_member_name_ends_the_rule() {
    check(
        "class P { bf = 1; f1 = 1; f2 = 1; [String(process.env.KEY)]() { return 1; } }",
        "",
        None,
    );
}

#[test]
fn a_built_in_parent_ends_the_rule() {
    check("class P extends Map { f1 = 1; }", "", None);
}

/// A function's prototype gets its methods by assignment: they are keys.
#[test]
fn members_assigned_to_a_functions_prototype_are_keys() {
    for body in [
        "F.prototype.late = function () { return 1; };",
        "F.prototype = { late() { return 1; } };",
        "F.prototype = { late: 1 };",
        "Object.assign(F.prototype, { late: 1 });",
        "Object.defineProperty(F.prototype, 'late', { enumerable: true, get() { return 1; } });",
    ] {
        let decl = format!(
            "const F: any = function (this: any) {{ this.bf = 1; }};\n{body}
class P extends F {{ f1 = 1; f2 = 1; m() {{ return 1; }} }}"
        );
        let (keys, ctor) = run(&program(&decl, "", "", ""), None);
        eprintln!("FORININST fn {keys:?} ctor={ctor:?} <- {body}");
        assert!(
            keys.contains(&"late") && keys.contains(&"bf"),
            "{body}: {keys:?}"
        );
        assert!(
            keys.contains(&"zzz") || !keys.contains(&"m"),
            "{body}: {keys:?}"
        );
    }
}

#[test]
fn a_key_added_in_the_loop_gets_its_run() {
    let (keys, _) = run(&program(CLASS, "", "o.late = 1;", ""), None);
    assert_eq!(keys, ["bf", "f1", "f2", "late"]);
}

/// A [[Set]] of a present property keeps its attributes.
#[test]
fn a_member_assigned_stays_no_key() {
    check(
        CLASS,
        "(P.prototype as any).m = () => 2; (Base.prototype as any).bm = () => 3;",
        Some(&[]),
    );
}

#[test]
fn a_property_added_to_a_link_is_a_key() {
    for q in ["P", "Base"] {
        for op in [
            format!("({q}.prototype as any).late = 1;"),
            format!(
                "Object.defineProperty({q}.prototype, 'late', {{ enumerable: true, get() {{ return 1; }} }});"
            ),
            format!(
                "Object.defineProperty({q}.prototype, 'late', {{ enumerable: true, value: undefined }});"
            ),
        ] {
            check(CLASS, &op, Some(&["late"]));
        }
    }
}

const ENUMERABLE: [&str; 14] = [
    "Object.defineProperty(P.prototype, 'm', { enumerable: true });",
    "Object.defineProperty(P.prototype, 'm', { value: 1, enumerable: !!process.env.KEY });",
    "const e: any = { value: 1 }; e.enumerable = true; Object.defineProperty(P.prototype, 'm', e);",
    "const e: any = { value: 1, enumerable: false }; Object.defineProperty(P.prototype, 'm', e); e.enumerable = 1; Object.defineProperty(P.prototype, 'm', e);",
    "Object.defineProperty(P.prototype, 'm', { enumerable: false, configurable: true }); Object.defineProperty(P.prototype, 'm', { enumerable: true });",
    "Object.defineProperty(P.prototype, 'm', Object.create({ enumerable: true }));",
    "Object.defineProperty(P.prototype, 'm', { get enumerable() { return true; } });",
    "Object.defineProperties(P.prototype, { m: { enumerable: true } });",
    "Object.defineProperty(P.prototype, 'm', { value: 1, configurable: true }); Object.defineProperties(P.prototype, { m: { enumerable: true } });",
    "for (const n of ['m']) Object.defineProperty(P.prototype, n, { value: 1, enumerable: true });",
    "const es: any = { m: { value: 1, enumerable: true } }; for (const n in es) Object.defineProperty(P.prototype, n, es[n]);",
    "Reflect.defineProperty(P.prototype, 'm', { enumerable: true });",
    "(P.prototype as any).__defineGetter__('m', () => 1);",
    "function def(o: any, n: string, e: any) { Object.defineProperty(o, n, e); } def(D.prototype, 'dm', { value: 1 }); def(P.prototype, 'm', { value: 1, enumerable: true });",
];

/// 10.1.6.3: a definition gives a present property the descriptor's
/// [[Enumerable]].
#[test]
fn a_member_made_enumerable_is_a_key() {
    for op in ENUMERABLE {
        for (before, after) in [(op, ""), ("", op)] {
            let (keys, ctor) = run(&program(CLASS, before, "", after), None);
            eprintln!("FORININST {keys:?} ctor={ctor:?} <- {op}");
            assert!(keys.contains(&"m"), "{op}: {keys:?}");
        }
    }
    for (op, key) in [
        (
            "Object.defineProperty(Base.prototype, 'bm', { enumerable: true });",
            "bm",
        ),
        (
            "Object.defineProperty(P.prototype, 'g', { enumerable: true });",
            "g",
        ),
        (
            "Object.defineProperty(P.prototype, 'm', { enumerable: true });",
            "m",
        ),
    ] {
        check(CLASS, op, Some(&[key]));
    }
}

/// A field the descriptor lacks keeps the attribute.
#[test]
fn a_definition_that_does_not_say_enumerable_adds_no_key() {
    for op in [
        "Object.defineProperty(P.prototype, 'm', { value: 1 });",
        "Object.defineProperty(P.prototype, 'm', { value: 1, enumerable: false });",
        "Object.defineProperty(P.prototype, 'm', { value: 1, enumerable: undefined });",
        "Object.defineProperty(P.prototype, 'constructor', { value: 1 });",
        "Object.defineProperty(P.prototype, 'g', { get() { return 2; } });",
        "Object.defineProperties(P.prototype, { m: { value: 1 } });",
        "Object.defineProperty(P.prototype, Symbol.toStringTag, { value: 'x', enumerable: true });",
    ] {
        check(CLASS, op, Some(&[]));
    }
}

/// The descriptor of a member says what the member is (6.2.6.4).
#[test]
fn copied_descriptors_keep_the_attribute() {
    let copy = "const ds: any = Object.getOwnPropertyDescriptors(Base.prototype);
for (const n in ds) Object.defineProperty(P.prototype, n, ds[n]);";
    let (keys, ctor) = run(&program(CLASS, copy, "", ""), None);
    assert!(
        !keys.contains(&"constructor") && !keys.contains(&"zzz"),
        "{keys:?}"
    );
    assert!(ctor.len() == 1, "{ctor:?}");
    let shown = "Object.defineProperty(Base.prototype, 'bm', { enumerable: true });";
    let (keys, _) = run(&program(CLASS, copy, "", shown), None);
    assert!(keys.contains(&"bm") && !keys.contains(&"zzz"), "{keys:?}");
    let read = "class Yes { yn = 1; } class No { yn = 2; }
const e: any = Object.getOwnPropertyDescriptors(Base.prototype).bm;
const y: any = e.enumerable ? new Yes() : new No(); console.log(y.yn);";
    let pf = facts(&program(CLASS, "", "", &format!("{read} {shown}")));
    let r = read_of(&pf, "yn");
    assert!(r.iter().any(|x| x.contains("Yes")), "{r:?}");
}

#[test]
fn a_definition_under_an_unknown_key_ends_the_rule() {
    for desc in ["{ enumerable: true }", "{ enumerable: true, value: 1 }"] {
        for q in ["P", "Base"] {
            let op =
                format!("Object.defineProperty({q}.prototype, String(process.env.KEY), {desc});");
            check(CLASS, &op, None);
        }
    }
}

#[test]
fn an_escape_ends_the_rule() {
    for x in ["i", "P.prototype", "Base.prototype"] {
        check(
            CLASS,
            &format!("(globalThis as any)[String(process.env.KEY)]({x});"),
            None,
        );
    }
}

#[test]
fn a_store_under_an_unknown_key_ends_the_rule() {
    for x in ["i", "P.prototype", "Base.prototype"] {
        check(
            CLASS,
            &format!("({x} as any)[String(process.env.KEY)] = 1;"),
            None,
        );
    }
}

/// `Object.keys` lists own properties only (7.3.23).
#[test]
fn own_key_lists_leave_the_chain_out() {
    let src = format!(
        "{}\nclass K {{ kx = 1; }}\nconst ks: any = {{}};
for (const n of Object.keys(i)) ks[n] = new K();
if (ks.f1) console.log(ks.f1.kx_f1); if (ks.m) console.log(ks.m.kx_m); if (ks.late) console.log(ks.late.kx_late);",
        program(CLASS, "(P.prototype as any).late = 1;", "", "")
    );
    let pf = facts(&src);
    assert!(!read_of(&pf, "kx_f1").is_empty());
    assert!(read_of(&pf, "kx_m").is_empty() && read_of(&pf, "kx_late").is_empty());
}

/// The wrong-fact control: the key a changed prototype has is not visited.
#[test]
fn the_control_misses_the_keys() {
    for (op, key) in [
        (
            "Object.defineProperty(P.prototype, 'm', { enumerable: true });",
            "m",
        ),
        (
            "Object.defineProperty(P.prototype, 'late', { enumerable: true, get() { return 1; } });",
            "late",
        ),
    ] {
        let src = program(CLASS, op, "", "");
        let (keys, _) = run(&src, Some("forininst"));
        assert!(!keys.contains(&key), "{op}: {keys:?}");
        assert!(run(&src, None).0.contains(&key), "{op}");
    }
}
