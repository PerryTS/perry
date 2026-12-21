//! R-STATICNAME: a class's static members are own properties of the class
//! object (ECMA-262 15.7.14 ClassDefinitionEvaluation: static elements are
//! defined on F, instance methods and accessors on F.prototype). An
//! instance's keys and the class object's keys are two key spaces: a static
//! named like an instance field leaves the instance layout exactly as the
//! same class without the static. (AWFY DeltaBlue `class Variable { static
//! value(..) .. constructor() { this.value = .. } }` had no definite field:
//! the HIR took the static for an instance method the store overrides.)

use super::*;

/// The fields of `name` as (key, slot, definite), and the layout flag.
fn layout(pf: &ProgramFacts, name: &str) -> (bool, Vec<(String, Option<u32>, bool)>) {
    let t = tmpl(pf, name);
    (
        t.fixed_layout,
        t.fields
            .iter()
            .map(|f| (f.key.clone(), f.slot, f.definite))
            .collect(),
    )
}

fn all_definite(pf: &ProgramFacts, name: &str, keys: &[&str]) {
    let t = tmpl(pf, name);
    assert!(t.fixed_layout, "{name} not fixed:\n{}", pf.dump_text());
    for (i, k) in keys.iter().enumerate() {
        let f = field(t, k);
        assert!(
            f.definite && f.slot == Some(i as u32),
            "{name}.{k} slot {:?} definite {}:\n{}",
            f.slot,
            f.definite,
            pf.dump_text()
        );
    }
}

const BODY: &str = "constructor() { this.value = 0; this.mark = 0; }";
const USE: &str = "let s = 0; for (let i = 0; i < 4; i++) { const v = new V(); v.value = i; s += v.value + v.mark; } console.log(s);";

/// The HOTPROBE1 fixture: renaming the static changes nothing on the instance.
#[test]
fn static_method_named_like_a_field_leaves_the_instance_layout() {
    let with = facts(&format!(
        "class V {{ {BODY} static value(a: number) {{ const v = new V(); v.value = a; return v; }} }}\n{USE} console.log(V.value(3).value);"
    ));
    let without = facts(&format!(
        "class V {{ {BODY} static mk(a: number) {{ const v = new V(); v.value = a; return v; }} }}\n{USE} console.log(V.mk(3).value);"
    ));
    assert_eq!(
        layout(&with, "V"),
        layout(&without, "V"),
        "{}",
        with.dump_text()
    );
    all_definite(&with, "V", &["value", "mark"]);
    // The class object still holds its static.
    assert!(
        tmpl(&with, "V").statics.iter().any(|s| s == "value"),
        "{}",
        with.dump_text()
    );
}

/// A static getter, setter, field, private static method or a static
/// block's store on the class object does not touch the instance either.
#[test]
fn static_accessor_field_and_block_leave_the_instance_layout() {
    for member in [
        "static get value() { return 1; }",
        "static set value(x: number) { (V as any).seen = x; }",
        "static get value() { return 1; } static set value(x: number) {}",
        "static value = 7;",
        "static { (this as any).value = 9; }",
        "static #value() { return 1; } static peek() { return V.#value(); }",
    ] {
        let pf = facts(&format!(
            "class V {{ {BODY} {member} }}\n{USE} console.log((V as any).value);"
        ));
        all_definite(&pf, "V", &["value", "mark"]);
    }
}

/// Static methods named like the class object's own builtin keys (`name`,
/// `length`) beside instance fields of those names.
#[test]
fn static_named_like_a_class_object_builtin_key() {
    let pf = facts(
        "class V { constructor(n: string) { this.name = n; this.length = 2; } static name() { return 1; } static length() { return 2; } }\n\
         const v = new V(\"a\"); console.log(v.name, v.length, (V as any).name(), (V as any).length());",
    );
    all_definite(&pf, "V", &["name", "length"]);
}

/// A static named like a prototype method: each lookup finds its own one.
#[test]
fn static_named_like_a_prototype_method() {
    let pf = facts(
        "class V { x = 1; run() { return this.x; } static run() { return 2; } }\n\
         function f(v: V) { return v.run(); } console.log(f(new V()), V.run());",
    );
    all_definite(&pf, "V", &["x"]);
    // The instance call `v.run()` resolves to the prototype's `run` (the
    // static call `V.run()` lowers as a direct static call, no site).
    let calls: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "run" && s.is_call)
        .collect();
    assert!(!calls.is_empty(), "{}", pf.dump_text());
    for s in &calls {
        let inst = s.receivers.iter().any(|r| r.ends_with(":V"));
        assert!(
            s.targets.len() == 1
                && s.targets[0].contains("V::run")
                && inst != s.targets[0].contains("static"),
            "site {} recv {:?} targets {:?}:\n{}",
            s.byte_offset,
            s.receivers,
            s.targets,
            pf.dump_text()
        );
    }
}

/// Inherited statics: `B.value` resolves through the constructor chain to
/// A's static; B's instances keep their own `value` field definite, and a
/// static only in the subclass (D over C) changes nothing either.
#[test]
fn inherited_statics_and_subclass_statics() {
    let pf = facts(
        "class A { static value() { return 1; } }\n\
         class B extends A { constructor() { super(); this.value = 2; this.mark = 0; } }\n\
         class C { constructor() { this.value = 3; this.mark = 0; } }\n\
         class D extends C { static value() { return 4; } }\n\
         const b = new B(); const d = new D(); console.log(b.value + b.mark, B.value(), d.value + d.mark, D.value());",
    );
    all_definite(&pf, "B", &["value", "mark"]);
    all_definite(&pf, "C", &["value", "mark"]);
    all_definite(&pf, "D", &["value", "mark"]);
    // `B.value()` and `D.value()` call the class objects' statics, never an
    // instance member.
    for s in pf.sites.iter().filter(|s| s.key == "value" && s.is_call) {
        assert!(
            s.targets.iter().all(|t| t.contains("static")),
            "site {} targets {:?}:\n{}",
            s.byte_offset,
            s.targets,
            pf.dump_text()
        );
    }
}

/// A static setter named like a constructor store is no setter of the
/// instance: the store makes the own key, and rule S (the one setter a
/// store meets on the chain) never follows the static's body, whose `this`
/// is the class object.
#[test]
fn static_setter_is_never_followed_by_a_constructor_store() {
    let pf = facts(
        "class V { constructor() { this.value = 1; this.mark = 0; } static set value(x: number) { (this as any).leak = x; } }\n\
         const v = new V(); (V as any).value = 3; console.log(v.value, v.mark, (v as any).leak, (V as any).leak);",
    );
    all_definite(&pf, "V", &["value", "mark"]);
    let t = tmpl(&pf, "V");
    assert!(
        t.fields.iter().all(|f| f.key != "leak" || !f.definite),
        "{}",
        pf.dump_text()
    );
}

/// A prototype accessor pair named like a key the constructor stores: the
/// store runs the setter (10.1.9.2 OrdinarySetWithOwnDescriptor step 3:
/// the setter found on the chain is called), no own key is made: never a
/// definite own field.
#[test]
fn prototype_setter_named_like_a_constructor_store_is_no_own_field() {
    let pf = facts(
        "class V { constructor() { this.value = 1; this.mark = 0; } get value() { return (this as any)._v; } set value(x: number) { (this as any)._v = x; } }\n\
         const v = new V(); console.log(v.value, v.mark);",
    );
    let t = tmpl(&pf, "V");
    assert!(
        t.fields
            .iter()
            .all(|f| f.key != "value" || (!f.definite && f.slot.is_none())),
        "{}",
        pf.dump_text()
    );
    // (`mark` is not asserted: the setter runs program code with the
    // instance before `mark` is stored.)
}

/// A PROTOTYPE method named like a key the constructor stores does share
/// the key with the instance: the store makes an own data property that
/// shadows the method (10.1.9.2: the method is a writable data property on
/// the prototype, so the [[Set]] creates the own key on the receiver).
/// Whatever the layout says of `value`, it may not claim the key definite
/// without the stored number.
#[test]
fn prototype_method_named_like_a_constructor_store() {
    let pf = facts(
        "class V { constructor() { this.value = 1; this.mark = 0; } value() { return 5; } }\n\
         const v = new V(); const r = v.value; console.log(r, v.mark);",
    );
    eprintln!("{}", pf.dump_text());
    let t = tmpl(&pf, "V");
    if let Some(f) = t.fields.iter().find(|f| f.key == "value") {
        assert!(
            !f.definite || (f.kind.top || f.kind.prims & crate::model::prim::NUM != 0),
            "value definite without its number:\n{}",
            pf.dump_text()
        );
    }
}
