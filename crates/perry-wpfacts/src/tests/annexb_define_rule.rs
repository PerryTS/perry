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
