//! HASOWN7 PURE-READ: a named read of an own data property of the realm's
//! global object, a builtin namespace or `Object.prototype`, no store
//! reaching it, runs no code and completes normally (`SiteFacts::pure_read`).

use super::*;

fn reads<'a>(pf: &'a ProgramFacts, key: &str) -> Vec<&'a crate::SiteFacts> {
    let v: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .collect();
    assert!(!v.is_empty(), "no read {key} in\n{}", pf.dump_text());
    v
}

fn pure(pf: &ProgramFacts, key: &str) -> bool {
    reads(pf, key).iter().all(|s| s.pure_read)
}

#[test]
fn the_has_own_receiver_path_is_pure() {
    let pf = facts(
        r#"
        const o: any = { a: 1 };
        console.log(Object.prototype.hasOwnProperty.call(o, "a"));
        "#,
    );
    for key in ["Object", "prototype", "hasOwnProperty"] {
        assert!(pure(&pf, key), "{key}\n{}", pf.dump_text());
    }
}

#[test]
fn a_getter_on_the_global_binding_is_not_pure() {
    let pf = facts(
        r#"
        const O = Object;
        let n = 0;
        Object.defineProperty(globalThis, "Object", { get() { n++; return O; } });
        const o: any = { a: 1 };
        console.log(Object.prototype.hasOwnProperty.call(o, "a"), n);
        "#,
    );
    assert!(!pure(&pf, "Object"), "{}", pf.dump_text());
}

#[test]
fn a_replaced_global_binding_is_not_pure() {
    let pf = facts(
        r#"
        const O = Object;
        let n = 0;
        (globalThis as any).Object = new Proxy(O, { get(t: any, k: any) { n++; return t[k]; } });
        const o: any = { a: 1 };
        console.log(Object.prototype.hasOwnProperty.call(o, "a"), n);
        "#,
    );
    assert!(!pure(&pf, "Object"), "{}", pf.dump_text());
    assert!(!pure(&pf, "prototype"), "{}", pf.dump_text());
}

#[test]
fn a_proxy_receiver_and_an_accessor_member_are_not_pure() {
    let pf = facts(
        r#"
        const P: any = new Proxy(Object.prototype, {});
        const o: any = { a: 1 };
        console.log(P.hasOwnProperty.call(o, "a"), Object.prototype.__proto__);
        "#,
    );
    // A read through a Proxy is no named-read site at all: none is pure.
    assert!(
        !pf.sites
            .iter()
            .any(|s| s.key == "hasOwnProperty" && s.pure_read),
        "{}",
        pf.dump_text()
    );
    assert!(!pure(&pf, "__proto__"), "{}", pf.dump_text());
}
