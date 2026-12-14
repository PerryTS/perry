//! R-FREEZE-OBJPROTO: `Object.freeze`, `Object.seal`,
//! `Object.preventExtensions` and `Reflect.preventExtensions` of a value
//! that may be `Object.prototype` write no value and add or remove no key
//! (SetIntegrityLevel, ECMA-262 7.3.15). Later writes fail instead: a store
//! onto it, and a [[Set]] on an object inheriting a data key it owns
//! (OrdinarySet 10.1.9.2 step 2.a), which then creates no own key. Before,
//! the mark made `Object.prototype` HARD: every primitive was seeded into
//! it and every template on it lost its chain.
use super::*;

const FREEZES: [&str; 4] = [
    "Object.freeze(Object.prototype);",
    "Object.seal(Object.prototype);",
    "Object.preventExtensions(Object.prototype);",
    "Reflect.preventExtensions(Object.prototype);",
];

/// Whether `Object.prototype` is frozen or not, a constructor's `this.a =`
/// of a key it does not own creates the key: the template keeps its layout
/// and the read stays exact.
#[test]
fn freezing_object_prototype_keeps_template_layouts() {
    for freeze in FREEZES {
        let pf = facts(&format!(
            r#"
            class A {{ x = 1; }}
            class C {{ a: any; constructor() {{ this.a = new A(); }} }}
            {freeze}
            function get(c: C) {{ return c.a; }}
            console.log(get(new C()).x);
        "#
        ));
        let c = tmpl(&pf, "C");
        assert!(
            c.prefix_stable && c.fixed_layout,
            "{freeze}\n{}",
            pf.dump_text()
        );
        let a = pf.sites.iter().find(|s| s.key == "a").expect("site .a");
        assert_eq!(a.verdict, Verdict::T0Mono, "{freeze}\n{}", pf.dump_text());
    }
}

/// The freeze operand is a set that may hold `Object.prototype` (undici
/// events.js:60 shape): the program object in it is HARD as before, the
/// templates of other objects keep their chain.
#[test]
fn freezing_a_set_that_may_hold_object_prototype() {
    let pf = facts(
        r#"
        class A { x = 1; }
        class C { a: any; constructor() { this.a = new A(); } }
        class P { k = 1; }
        const v: any = Math.random() > 0.5 ? new P() : Object.prototype;
        Object.freeze(v);
        function get(c: C) { return c.a; }
        console.log(get(new C()).x);
    "#,
    );
    let c = tmpl(&pf, "C");
    assert!(c.prefix_stable && c.fixed_layout, "{}", pf.dump_text());
}

/// A constructor's [[Set]] of a data key `Object.prototype` owns fails
/// once it is frozen (OrdinarySet: the inherited key is non-writable): the
/// instance gets no own key, so a read of the key finds the intrinsic
/// member, not the value the constructor stored.
#[test]
fn set_born_key_object_prototype_owns_keeps_the_obligation() {
    for freeze in FREEZES {
        for key in ["toString", "valueOf", "hasOwnProperty"] {
            for ctor in [
                format!("class C {{ constructor() {{ this.{key} = new A(); this.b = 1; }} }}"),
                format!("function C(this: any) {{ this.{key} = new A(); this.b = 1; }}"),
            ] {
                let pf = facts(&format!(
                    r#"
                    class A {{ x = 1; }}
                    {ctor}
                    {freeze}
                    const c: any = new (C as any)();
                    console.log(c.{key}.x);
                "#
                ));
                let s = pf.sites.iter().find(|s| s.key == "x").expect("site .x");
                assert!(
                    s.top || s.receivers.iter().any(|r| !r.ends_with(":A")),
                    "{freeze} {ctor}: a failed [[Set]] creates no key: {s:?}\n{}",
                    pf.dump_text()
                );
            }
        }
    }
}

/// A literal's keys are defined (CreateDataProperty), not set: a frozen
/// `Object.prototype` refuses none, so the literal keeps its layout.
#[test]
fn literal_keys_object_prototype_owns_stay_defined() {
    let pf = facts(
        r#"
        class A { x = 1; }
        Object.freeze(Object.prototype);
        function make() { return { toString: new A(), b: new A() }; }
        const o: any = make();
        console.log(o.b.x);
    "#,
    );
    let b = pf.sites.iter().find(|s| s.key == "b").expect("site .b");
    assert!(!b.top, "{}", pf.dump_text());
}

/// A store onto a frozen `Object.prototype` fails (in perry it fails
/// frozen or not: the runtime refuses every new member of a builtin
/// prototype): a plain object never reads the stored value.
#[test]
fn store_onto_frozen_object_prototype_is_never_read() {
    let pf = facts(
        r#"
        class A { x = 1; }
        Object.freeze(Object.prototype);
        (Object.prototype as any).mine = new A();
        const o: any = {};
        console.log(o.mine.x);
    "#,
    );
    let s = pf.sites.iter().find(|s| s.key == "x").expect("site .x");
    assert!(
        s.top || !s.receivers.iter().any(|r| r.ends_with(":A")),
        "{s:?}\n{}",
        pf.dump_text()
    );
}
