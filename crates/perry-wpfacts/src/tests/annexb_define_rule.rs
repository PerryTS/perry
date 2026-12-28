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
    let define = "Object.defineProperty(o, k, { get: () => new Y() });";
    let [(read, _), (call, recv)] = verdicts(&format!(
        r#"declare const k: string;
        const o: any = {{ witness: new X() }};
        {define}
        console.log(o.witness.hi());"#
    ));
    assert!(matches!(read, Verdict::No(_)), "{read:?}");
    assert!(!matches!(call, Verdict::No(_)), "{call:?}");
    assert!(recv.iter().any(|r| r.contains('Y')), "{recv:?}");
}

/// The one site with key `key`.
fn site(pf: &crate::ProgramFacts, key: &str) -> (Verdict, Vec<String>) {
    let s: Vec<_> = pf.sites.iter().filter(|s| s.key == key).collect();
    assert_eq!(s.len(), 1, "{key}: {s:?}");
    (s[0].verdict.clone(), s[0].receivers.clone())
}

/// Rule R-ANNEXB-ANY: under a key of unknown value the receiver has one
/// accessor of unknown code under any key: every read of it answers
/// unknown, what is stored on it is that code's, and so is what an access
/// of it throws.
#[test]
fn an_annexb_define_under_an_unknown_key_is_an_unknown_accessor() {
    let mut known = Vec::new();
    for (define, body) in [
        (
            "o.__defineGetter__(k, () => new Y());",
            "console.log(o.witness.hi());",
        ),
        (
            "o.__defineGetter__(k, () => new Y());",
            "console.log(o.other.hi());",
        ),
        (
            "o.__defineGetter__(k, () => new Y());",
            "for (const n in o) console.log(o[n].hi());",
        ),
        ("o[m](k, () => new Y());", "console.log(o.witness.hi());"),
        (
            "o.__defineGetter__(k, () => { throw new Y(); });",
            "try { o.witness; } catch (e: any) { console.log(e.hi()); }",
        ),
        (
            "o.__defineSetter__(k, (v: any) => { throw new Y(); });",
            "try { o.witness = 1; } catch (e: any) { console.log(e.hi()); }",
        ),
        (
            "o.__defineGetter__(k, () => new Y());",
            "console.log(o.__lookupGetter__('witness')().hi());",
        ),
        (
            "o.__defineGetter__(k, () => new Y());",
            "console.log((Object.getOwnPropertyDescriptor(o, 'witness') as any).get().hi());",
        ),
        (
            "o.__defineSetter__(k, (v: any) => { v.f = new Y(); });",
            "const x: any = { f: new X() }; o.witness = x; console.log(x.f.hi());",
        ),
        (
            "o.__defineGetter__(k, function (this: any) { this.p.f = new Y(); });",
            "const x: any = { f: new X() }; o.p = x; o.witness; console.log(x.f.hi());",
        ),
        (
            "const c = Object.create(o); o.__defineGetter__(k, () => new Y());",
            "console.log(c.other.hi());",
        ),
    ] {
        let pf = facts(&format!(
            r#"{CLASSES}
            const k: string = JSON.parse('"witness"');
            const m: string = JSON.parse('"__defineGetter__"');
            const o: any = {{ witness: new X(), p: null }};
            {define}
            {body}"#
        ));
        let (call, recv) = site(&pf, "hi");
        if !matches!(call, Verdict::No(_)) {
            known.push(format!("{define} {body}: {call:?} {recv:?}"));
        }
    }
    assert!(known.is_empty(), "{known:#?}");
}

/// The functions of the second argument run with any `this` and arguments.
#[test]
fn an_annexb_define_under_an_unknown_key_lets_its_function_go() {
    for name in ["__defineGetter__", "__defineSetter__"] {
        for define in [
            format!("o.{name}(k, f);"),
            // The definer is not read from the receiver.
            format!("(Object.prototype as any).{name}.call(o, k, f);"),
        ] {
            let pf = facts(&format!(
                r#"{CLASSES}
            const k: string = JSON.parse('"z"');
            const f: any = function (this: any, v: any) {{ v.arg; return this.self; }};
            f({{ arg: 1 }});
            const o: any = {{ a: 1 }};
            {define}
            console.log(o.a);"#
            ));
            for key in ["arg", "self"] {
                let (v, _) = site(&pf, key);
                assert!(matches!(v, Verdict::No(_)), "{define} {key}: {v:?}");
            }
        }
    }
}

/// B.2.2.2 step 2: what is no function is not defined (a TypeError) and
/// goes nowhere.
#[test]
fn an_annexb_define_hands_out_functions_only() {
    let pf = facts(&format!(
        r#"{CLASSES}
        const k: string = JSON.parse('"z"');
        const z: any = {{ w: new X() }};
        const o: any = {{ a: 1 }};
        try {{ o.__defineGetter__(k, z); }} catch (e) {{}}
        console.log(z.w.hi(), o.a);"#
    ));
    let (v, _) = site(&pf, "hi");
    assert!(!matches!(v, Verdict::No(_)), "{v:?}");
}

/// A key the solve knows is that key: each constant takes the function by
/// name, the other fields keep their values.
#[test]
fn an_annexb_define_under_known_keys_stays_exact() {
    for define in [
        "o.__defineGetter__('witness', () => new Y());",
        "const k = 'witness'; o.__defineGetter__(k, () => new Y());",
        "for (const k of ['witness', 'q']) o.__defineGetter__(k, () => new Y());",
        "const d = (k: string) => o.__defineGetter__(k, () => new Y()); d('witness'); d('q');",
    ] {
        let pf = facts(&format!(
            r#"{CLASSES}
            class Z {{ ho() {{ return "Z"; }} }}
            const o: any = {{ witness: new X(), kept: new Z() }};
            {define}
            console.log(o.witness.hi(), o.kept.ho());"#
        ));
        let (v, recv) = site(&pf, "hi");
        assert!(!matches!(v, Verdict::No(_)), "{define}: {v:?}");
        assert!(recv.iter().any(|r| r.contains('Y')), "{define}: {recv:?}");
        let (v, recv) = site(&pf, "ho");
        assert!(!matches!(v, Verdict::No(_)), "{define}: {v:?}");
        assert!(!recv.iter().any(|r| r.contains('Y')), "{define}: {recv:?}");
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

/// The same on a receiver whose keys the define does not split (a
/// function): the function stays named.
#[test]
fn an_annexb_define_under_known_keys_of_a_function_names_its_result() {
    let pf = facts(&format!(
        r#"{CLASSES}
        const f: any = function () {{ return 1; }};
        for (const k of ['witness', 'q']) f.__defineGetter__(k, () => new Y());
        console.log(f.witness.hi());"#
    ));
    let (v, recv) = site(&pf, "hi");
    assert!(recv.iter().any(|r| r.contains('Y')), "{v:?} {recv:?}");
    assert!(
        !matches!(&v, Verdict::No(why) if why.contains("TOP")),
        "{v:?}"
    );
}
