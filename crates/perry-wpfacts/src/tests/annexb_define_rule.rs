//! `__defineGetter__` / `__defineSetter__` define as `Object.defineProperty`
//! with an accessor descriptor does (ECMA-262 B.2.2.2 / B.2.2.3 step 5:
//! DefinePropertyOrThrow, 7.3.8 -> 10.1.6.3): a key the receiver holds as
//! data from birth is an accessor afterwards. RED: a read of such a key was
//! proven a plain data slot holding the birth value alone, and a method call
//! on it bound to the birth value's class. KEEP: a receiver no define meets,
//! and a key the receiver does not hold.
use super::*;

const CLASSES: &str = r#"
    class X { hi() { return "X"; } }
    class Y { hi() { return "Y"; } }
"#;

/// The verdict of the one read of `witness`, then of the one call of `hi`.
fn verdicts(body: &str) -> [(Verdict, Vec<String>); 2] {
    let pf = facts(&format!("{CLASSES}{body}"));
    ["witness", "hi"].map(|key| {
        let s: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
        assert_eq!(s.len(), 1, "{key}: {s:?}");
        (s[0].verdict.clone(), s[0].receivers.clone())
    })
}

/// The read is no data slot, and the call's receivers hold the getter's `Y`.
fn accessor(body: &str) {
    let [(read, _), (call, recv)] = verdicts(body);
    assert!(matches!(read, Verdict::No(_)), "read: {read:?}");
    assert!(
        matches!(call, Verdict::No(_)) || recv.iter().any(|r| r.contains('Y')),
        "call: {call:?} on {recv:?}"
    );
}

#[test]
fn a_getter_replaces_a_literal_birth_key() {
    accessor(
        r#"const o: any = { witness: new X(), b: 1 };
        o.__defineGetter__("witness", () => new Y());
        console.log(o.witness.hi());"#,
    );
}

#[test]
fn a_getter_replaces_a_class_field() {
    accessor(
        r#"class C { witness: any = new X(); }
        const o: any = new C();
        o.__defineGetter__("witness", () => new Y());
        console.log(o.witness.hi());"#,
    );
}

#[test]
fn a_getter_under_a_run_time_key_replaces_the_key_it_names() {
    accessor(
        r#"const o: any = { witness: new X(), b: 1 };
        for (const k of ["witness", "b"]) o.__defineGetter__(k, () => new Y());
        console.log(o.witness.hi());"#,
    );
}

#[test]
fn a_borrowed_definer_defines_on_its_receiver() {
    accessor(
        r#"const o: any = { witness: new X() };
        Object.prototype.__defineGetter__.call(o, "witness", () => new Y());
        console.log(o.witness.hi());"#,
    );
}

#[test]
fn a_getter_from_a_spread_replaces_a_birth_key() {
    accessor(
        r#"const o: any = { witness: new X() };
        const as: any[] = ["witness", () => new Y()];
        o.__defineGetter__(...as);
        console.log(o.witness.hi());"#,
    );
}

#[test]
fn a_setter_replaces_a_literal_birth_key() {
    let [(read, _), _] = verdicts(
        r#"const o: any = { witness: new X() };
        o.__defineSetter__("witness", (v: any) => {});
        console.log(o.witness.hi());"#,
    );
    assert!(matches!(read, Verdict::No(_)), "read: {read:?}");
}

#[test]
fn an_object_no_define_meets_keeps_its_data_key() {
    let [(read, _), (call, _)] = verdicts(
        r#"const o: any = { witness: new X() };
        const p: any = { b: 1 };
        p.__defineGetter__("c", () => new Y());
        console.log(o.witness.hi(), p.c);"#,
    );
    assert!(!matches!(read, Verdict::No(_)), "read: {read:?}");
    assert!(!matches!(call, Verdict::No(_)), "call: {call:?}");
}

#[test]
fn a_define_on_a_proxy_reaches_its_target() {
    accessor(
        r#"const p: any = { witness: new X() };
        const o: any = new Proxy(p, {});
        o.__defineGetter__("witness", () => new Y());
        console.log(p.witness.hi());"#,
    );
}

/// `body` runs on `o`, an instance of a class with the field `witness`.
fn on_instance(define: &str) -> Verdict {
    let [(read, _), _] = verdicts(&format!(
        r#"class C {{ witness: any = new X(); m() {{ return 1; }} }}
        const o: any = new C();
        {define}
        console.log(o.witness.hi());"#
    ));
    read
}

/// ToPropertyKey of a numeric constant is its String (7.1.19): the define
/// creates that one key. Every define writes no other key.
#[test]
fn a_define_of_an_absent_key_keeps_the_fields_of_an_instance() {
    for define in [
        "o.__defineGetter__(1, () => 0);",
        "o.__defineGetter__('k', () => 0);",
        "o.__defineSetter__(1, (v: any) => {});",
        "Object.defineProperty(o, 1, { get: () => 0 });",
        "Object.defineProperty(o, 'k', { get: () => 0 });",
        "Reflect.defineProperty(o, 1, { get: () => 0 });",
        "Object.defineProperties(o, { 1: { get: () => 0 } });",
        "Object.defineProperties(o, { k: { get: () => 0 } });",
        "Object.defineProperties(o, { k: { set: (v: any) => {} } });",
        "Object.defineProperties(o, { 1: { get: () => 0 }, k: { value: 2 } });",
        "const d = { get: () => 0 }; Object.defineProperties(o, { 1: d, k: d });",
    ] {
        let v = on_instance(define);
        assert!(!matches!(v, Verdict::No(_)), "{define}: {v:?}");
    }
}

/// The key the define names is the field itself.
#[test]
fn a_define_of_a_field_ends_its_data_slot() {
    for define in [
        "o.__defineGetter__('witness', () => new Y());",
        "Object.defineProperty(o, 'witness', { get: () => new Y() });",
        "Reflect.defineProperty(o, 'witness', { get: () => new Y() });",
        "Object.defineProperties(o, { witness: { get: () => new Y() } });",
    ] {
        let v = on_instance(define);
        assert!(matches!(v, Verdict::No(_)), "{define}: {v:?}");
    }
}

/// A numeric key a program store gives the instance is no data slot once an
/// accessor is defined under it.
#[test]
fn a_define_of_a_stored_key_leaves_the_layout() {
    let v = on_instance("o.witness2 = 1; o.__defineGetter__('witness2', () => 0);");
    assert!(matches!(v, Verdict::No(_)), "{v:?}");
}

/// Under a key of unknown value the values stay named: the getter's result
/// is all a key of `o` may gain; the object itself keeps no layout.
#[test]
fn a_define_under_an_unknown_key_writes_the_values_it_names() {
    for define in [
        "o.__defineGetter__(k, () => new Y());",
        "Object.defineProperty(o, k, { get: () => new Y() });",
    ] {
        let [(read, _), (call, recv)] = verdicts(&format!(
            r#"declare const k: string;
            const o: any = {{ witness: new X() }};
            {define}
            console.log(o.witness.hi());"#
        ));
        assert!(matches!(read, Verdict::No(_)), "{define}: {read:?}");
        assert!(!matches!(call, Verdict::No(_)), "{define}: {call:?}");
        assert!(recv.iter().any(|r| r.contains('Y')), "{define}: {recv:?}");
    }
}

/// A setter alone reads `undefined` (10.1.8.1 step 6), and a later mark of
/// unknown code still writes every field.
#[test]
fn a_computed_define_then_unknown_code_writes_every_field() {
    let [_, (call, _)] = verdicts(
        r#"import { outside } from "unseen-host";
        declare const k: string;
        const o: any = { witness: new X() };
        o.__defineGetter__(k, () => new Y());
        outside(o);
        console.log(o.witness.hi());"#,
    );
    assert!(matches!(call, Verdict::No(_)), "{call:?}");
}
