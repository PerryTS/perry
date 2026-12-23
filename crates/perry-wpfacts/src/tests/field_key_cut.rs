//! R-FIELD-KEY-CUT (`Template::birth_cut`): a class field whose computed key
//! is not one known string ends the known birth order at its place
//! (ECMA-262 7.3.34: fields are defined in class body order, before the
//! constructor body). Keys before it keep slot and presence; no key at or
//! after it has a slot. A constant string key is named by the driver before
//! the facts, so its rows are in `perry` (`program_facts::field_key_tests`).

use super::*;

const PRE: &str = r#"
    declare const process: any;
    const kf = (): any => process.argv.length > 99 ? "zz" : "ck";
    const unk: any = process.argv.length > 99 ? "zz" : "ck";
    const num: any = process.argv.length + 1000;
    const c = "c"; const sy = Symbol("s"); const mk = () => Symbol("t");
    enum E { A = "ck" }
"#;

/// The keys that are not one known string: a call, an unknown string, a
/// template or sum with a binding in it, an enum member, Symbols, index and
/// other numeric keys, `__proto__`.
const KEYS: &[&str] = &[
    "kf()",
    "unk",
    "`${c}k`",
    "unk + \"2\"",
    "E.A",
    "num",
    "1",
    "\"1\"",
    "-1",
    "1.5",
    "\"__proto__\"",
    "Symbol.iterator",
    "Symbol.for(\"s\")",
    "sy",
    "mk()",
];

fn slots(src: &str, class: &str, key: &str, before: &[(&str, u32)], after: &[&str]) {
    let pf = facts(&format!("{PRE}{src}"));
    let t = tmpl(&pf, class);
    let dump = || format!("[{key}]\n{}", pf.dump_text());
    assert!(t.birth_cut && !t.fixed_layout, "{}", dump());
    for (k, slot) in before {
        let f = field(t, k);
        assert_eq!(f.slot, Some(*slot), "{k} {}", dump());
        assert!(f.definite, "{k} {}", dump());
    }
    for k in after {
        let f = field(t, k);
        assert!(f.slot.is_none() && !f.definite, "{k} {}", dump());
    }
}

#[test]
fn keys_after_the_field_have_no_slot() {
    for k in KEYS {
        slots(
            &format!(
                "class A {{ a: any = 1; [{k}]: any = 5; b: any = 2;
                   constructor() {{ this.x = 1; this.y = 2; }} }}
                 const n = new A(); console.log(n.a, n.b, n.x, n.y);"
            ),
            "A",
            k,
            &[("a", 0)],
            &["b", "x", "y"],
        );
    }
}

#[test]
fn a_first_field_leaves_no_slot() {
    for k in KEYS {
        slots(
            &format!(
                "class A {{ [{k}]: any; a: any = 1; constructor() {{ this.x = 1; }} }}
                 const n = new A(); console.log(n.a, n.x);"
            ),
            "A",
            k,
            &[],
            &["a", "x"],
        );
    }
}

#[test]
fn a_parents_field_cuts_every_key_of_the_subclass() {
    for k in KEYS {
        slots(
            &format!(
                "class P {{ p: any = 1; [{k}]: any = 5; }}
                 class M extends P {{ m: any = 2; }}
                 class C extends M {{ q: any = 3; constructor() {{ super(); this.x = 1; }} }}
                 const n = new C(); console.log(n.p, n.m, n.q, n.x);"
            ),
            "C",
            k,
            &[("p", 0)],
            &["m", "q", "x"],
        );
    }
}

#[test]
fn a_subclass_field_keeps_the_parents_keys() {
    for k in KEYS {
        slots(
            &format!(
                "class P {{ p: any = 1; constructor() {{ this.pc = 2; }} }}
                 class C extends P {{ [{k}]: any = 5; q: any = 3;
                   constructor() {{ super(); this.x = 1; }} }}
                 const n = new C(); console.log(n.p, n.pc, n.q, n.x);"
            ),
            "C",
            k,
            &[("p", 0), ("pc", 1)],
            &["q", "x"],
        );
        // The parent alone has no cut.
        let pf = facts(&format!(
            "{PRE} class P {{ p: any = 1; constructor() {{ this.pc = 2; }} }}
             class C extends P {{ [{k}]: any = 5; }}
             const n = new C(); const o = new P(); console.log(n.p, o.pc);"
        ));
        let p = tmpl(&pf, "P");
        assert!(!p.birth_cut && p.fixed_layout, "[{k}] {}", pf.dump_text());
    }
}

/// `x: T;` stored by the constructor is a reservation: it holds its place
/// when the instance is allocated. Before the field it keeps the slot, after
/// it has none.
#[test]
fn a_reservation_keeps_its_slot_only_before_the_field() {
    for k in KEYS {
        slots(
            &format!(
                "class A {{ x: number; [{k}]: any = 5; y: number;
                   constructor() {{ this.y = 2; this.x = 1; }} }}
                 const n = new A(); console.log(n.x, n.y);"
            ),
            "A",
            k,
            &[("x", 0)],
            &["y"],
        );
    }
}

/// One class evaluated twice with two keys: no order of the later keys is
/// that of both. A class evaluated more than once has reserved birth keys
/// only (`Template::per_evaluation`): the key before keeps its slot.
#[test]
fn one_class_with_two_keys_has_no_later_slot() {
    let pf = facts(&format!(
        "{PRE} const make = (k: any) => {{ class A {{ a: any = 0; [k]: any = 5; b: any = 1;
           constructor() {{ this.x = 1; }} }} return new A(); }};
         const n = make(\"a\"); const o = make(\"z\"); console.log(n.b, n.x, o.b, o.x);"
    ));
    let t = tmpl(&pf, "A");
    assert!(t.birth_cut && !t.fixed_layout, "{}", pf.dump_text());
    assert_eq!(field(t, "a").slot, Some(0), "{}", pf.dump_text());
    for k in ["b", "x"] {
        assert!(field(t, k).slot.is_none(), "{k} {}", pf.dump_text());
    }
}

/// A static computed field and a computed method are not on the instance.
#[test]
fn a_static_field_and_a_method_do_not_cut() {
    for k in KEYS {
        for member in [format!("static [{k}]: any = 5;"), format!("[{k}]() {{}}")] {
            if member.starts_with("static") && k.contains("__proto__") {
                continue;
            }
            let pf = facts(&format!(
                "{PRE} class A {{ {member} a: any = 1; constructor() {{ this.x = 1; }} }}
                 const n = new A(); console.log(n.a, n.x);"
            ));
            let t = tmpl(&pf, "A");
            assert!(!t.birth_cut, "{member} {}", pf.dump_text());
            assert_eq!(field(t, "x").slot, Some(1), "{member} {}", pf.dump_text());
        }
    }
}

/// Negative control: without the rule the later keys are claimed one slot
/// too low.
#[test]
fn without_the_rule_later_keys_take_the_fields_slot() {
    let src = format!(
        "{PRE} class A {{ a: any = 1; [kf()]: any = 5; constructor() {{ this.x = 1; }} }}
         console.log(new A().x);"
    );
    let pf = facts_with(
        &src,
        FactsConfig {
            sabotage: Some("fieldkeycut".into()),
            ..FactsConfig::default()
        },
    );
    assert_eq!(
        field(tmpl(&pf, "A"), "x").slot,
        Some(1),
        "{}",
        pf.dump_text()
    );
}
